// No console in window mode. As a server, the program writes to that of its parent, see `window.rs`.
#![cfg_attr(not(test), windows_subsystem = "windows")]

mod assets;
mod reload;
mod saves;
mod window;

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use tiny_http::{Header, Method, Request, Response, Server, StatusCode};
use world_core::math::Vec3;
use world_core::{Permafrost, Rock, Stroke, WorldParams, WorldSeed};
use world_render::blocks::Making;
use world_render::lod::gpu::{self, Card, CardWorld};
use world_render::section::{self, Under};
use world_render::{
    compute_vertex_colors, compute_vertex_heights, extreme, inspect, render_flat_map_png, render_lod_tile_binary,
    Projection, RenderLayer, Terrain,
};
use world_sim::ocean::{sea_ice_cover, sea_surface_c};
use world_sim::stop::{Stopped, Stopper};
use world_sim::{WorldPipeline, WorldSnapshot};

/// Lays out what is sent to the graphics card.
#[global_allocator]
static MEMORY: gpu::Arena = gpu::Arena;
/// Code of the graphics card, see `build.rs`.
const CARD_CODE: &str = include_str!(concat!(env!("OUT_DIR"), "/kernel.ptx"));

/// The port listened to, which "Recharger" hands to the next program.
static PORT: AtomicU16 = AtomicU16::new(0);
static RELOADING: AtomicBool = AtomicBool::new(false);

/// Everything the request handlers share.
struct App {
    /// Held during a whole generation. Always locked before `state`.
    pipeline: Mutex<WorldPipeline>,
    /// The current world, only locked for an instant: tiles keep streaming during a generation.
    state: Mutex<AppState>,
    tile_cache: Mutex<TileCache>,
    /// Threads that draw the tiles on screen, as important as any other program.
    tile_pool: rayon::ThreadPool,
    /// One is held while drawing with all threads: more tiles at once would delay each other.
    tile_turns: [Mutex<()>; 2],
    next_turn: AtomicUsize,
    /// Held while drawing the first of several tiles that inherit the same relief, which would otherwise be
    /// eroded once for each.
    families: [Mutex<()>; 64],
    /// The single one, of low priority, used instead during a generation, which would otherwise take 30% longer.
    quiet_tile_pool: rayon::ThreadPool,
    /// The graphics card, once ready to draw tiles
    card: Arc<OnceLock<Arc<Card>>>,
    /// Generations running or waiting, except those that refine a draft: any other world goes before these.
    generating: AtomicUsize,
    /// Whether the one that runs refines a draft.
    refining: AtomicBool,
    /// Held while the world on screen gives way to another one. Always locked after `pipeline` & before `state`.
    editing: Mutex<()>,
    stopper: Stopper,
    /// Whether the last world is kept for the next start. A plain server, used for tests, leaves that of the user alone.
    windowed: bool,
}

struct AppState {
    /// Its rivers may have yet to follow what was changed by hand, see `WorldSnapshot::water_is_late`.
    snapshot: Arc<WorldSnapshot>,
    /// Eroded relief of that world, computed as tiles need it.
    terrain: Arc<Terrain>,
    /// That world on the graphics card, which then draws the tiles
    on_card: Option<Arc<CardWorld>>,
    /// Whether it only shows, on wide cells or with former rivers, what a better world will look like: the page then asks
    /// for that one.
    draft: bool,
    /// Lowest & highest altitudes drawn, once known. Held while they are searched.
    extremes: Arc<Mutex<Option<ExtremesResponse>>>,
    version: u64,
}

impl App {
    fn new(mut pipeline: WorldPipeline, snapshot: Arc<WorldSnapshot>, draft: bool, windowed: bool) -> Self {
        // 0 = one thread per processor
        let tile_pool = |threads: usize| {
            rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                // Tiles of one level may have to compute the ground of coarser ones.
                .stack_size(16 << 20)
                .thread_name(|i| format!("tile-{i}"))
                .start_handler(move |_| {
                    if threads == 1 {
                        lower_thread_priority();
                    }
                })
                .build()
                .expect("tile threads")
        };
        let card: Arc<OnceLock<Arc<Card>>> = Arc::default();
        let there = Arc::clone(&card);
        pipeline.ready = Some(Box::new(move |parts| if let Some(card) = there.get() { card.send_ahead(parts) }));
        Self {
            stopper: pipeline.stopper.clone(),
            pipeline: Mutex::new(pipeline),
            state: Mutex::new(AppState {
                terrain: Arc::new(Terrain::new(&snapshot)),
                snapshot,
                on_card: None,
                draft,
                extremes: Arc::default(),
                version: 1,
            }),
            tile_cache: Mutex::new(TileCache::new(1)),
            tile_pool: tile_pool(0),
            tile_turns: Default::default(),
            next_turn: AtomicUsize::new(0),
            families: std::array::from_fn(|_| Mutex::new(())),
            quiet_tile_pool: tile_pool(1),
            generating: AtomicUsize::new(0),
            refining: AtomicBool::new(false),
            editing: Mutex::new(()),
            windowed,
            card,
        }
    }

    /// Copies a world to the graphics card, if there is one that can draw. `former` is the same world before the last stroke.
    fn send(&self, snapshot: &WorldSnapshot, terrain: &Terrain, former: Option<&CardWorld>) -> Option<Arc<CardWorld>> {
        let card = self.card.get()?;
        let send = || former.map_or_else(|| CardWorld::new(card, snapshot, terrain), |w| w.again(snapshot, terrain));
        let sent = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Arc::new(send()))).ok()?;
        gpu::lend(terrain, &sent);
        Some(sent)
    }

    /// Draws a tile, with the card if it can.
    #[allow(clippy::too_many_arguments)]
    fn draw(&self, snap: &WorldSnapshot, terrain: &Terrain, on_card: Option<Arc<CardWorld>>, face: u8, level: u8, x: u32, y: u32, layer: RenderLayer) -> Vec<u8> {
        let quiet = self.generating.load(Ordering::Relaxed) > 0;
        let draw = || render_lod_tile_binary(snap, terrain, face, level, x, y, layer);
        let by_card = on_card.and_then(|w| {
            let tile = || w.tile(snap, terrain, face, level, x, y, layer);
            let drawn = std::panic::catch_unwind(std::panic::AssertUnwindSafe(tile));
            if drawn.is_err() {
                // A card that failed once with a world is left alone.
                let mut state = self.state.lock().unwrap();
                state.on_card.take_if(|now| Arc::ptr_eq(now, &w));
            }
            drawn.ok().flatten()
        });
        if let Some(tile) = by_card {
            tile
        } else if quiet {
            self.quiet_tile_pool.install(draw)
        } else {
            // Siblings wait here for the first one, without taking the turn of another tile.
            let family = (x >> 2).wrapping_mul(31).wrapping_add(y >> 2).wrapping_mul(7).wrapping_add(face.into());
            let orphan = || !terrain.has_parent(level.min(17), face.min(5), x, y);
            let first = orphan().then(|| self.families[family as usize % self.families.len()].lock().unwrap_or_else(|e| e.into_inner()));
            // Once the first is done, the others go on together.
            let _family = first.filter(|_| orphan());
            let turn = self.next_turn.fetch_add(1, Ordering::Relaxed) % self.tile_turns.len();
            let _turn = self.tile_turns[turn].lock().unwrap_or_else(|e| e.into_inner());
            self.tile_pool.install(draw)
        }
    }

    /// Keeps a world for the next start.
    fn keep(&self, snapshot: &WorldSnapshot) {
        if self.windowed {
            if let Err(e) = saves::write(&saves_dir(), saves::LAST, &snapshot.params) {
                println!("The last world is not kept: {e}");
            }
        }
    }

    /// Gets the card ready, which takes a while the first time: the driver compiles its code.
    fn open_card(&self) {
        if CARD_CODE.is_empty() || std::env::var_os("WORLDFORGE_NO_CARD").is_some() {
            return;
        }
        match Card::open(CARD_CODE) {
            Ok(card) => {
                let _ = self.card.set(Arc::new(card));
                // The next worlds are sent by those who make them, but another one may slip in meanwhile.
                loop {
                    let (snapshot, terrain, version) = {
                        let s = self.state.lock().unwrap();
                        if s.on_card.is_some() {
                            break;
                        }
                        (Arc::clone(&s.snapshot), Arc::clone(&s.terrain), s.version)
                    };
                    let on_card = self.send(&snapshot, &terrain, None);
                    let mut s = self.state.lock().unwrap();
                    if s.version == version {
                        s.on_card = on_card;
                        break;
                    }
                }
                println!("Tiles are drawn by the graphics card");
            }
            Err(why) => println!("Tiles are drawn by the processor ({why})"),
        }
    }
}

/// What the page tells of the world to keep.
#[derive(Deserialize)]
struct SaveRequest {
    name: String,
    layer: String,
    view: serde_json::Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct TileCacheKey {
    version: u64,
    layer: u8,
    face: u8,
    level: u8,
    x: u32,
    y: u32,
}

struct TileCache {
    version: u64,
    tick: u64,
    entries: HashMap<TileCacheKey, (u64, Arc<Vec<u8>>)>,
}

const MAX_SERVER_TILE_CACHE: usize = 512;

impl TileCache {
    fn new(version: u64) -> Self {
        Self {
            version,
            tick: 0,
            entries: HashMap::with_capacity(MAX_SERVER_TILE_CACHE),
        }
    }

    fn get(&mut self, key: TileCacheKey) -> Option<Arc<Vec<u8>>> {
        if self.version != key.version {
            self.entries.clear();
            self.version = key.version;
            return None;
        }
        self.tick += 1;
        let t = self.tick;
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.0 = t;
            return Some(Arc::clone(&entry.1));
        }
        None
    }

    fn insert(&mut self, key: TileCacheKey, data: Arc<Vec<u8>>) {
        if self.version != key.version {
            self.entries.clear();
            self.version = key.version;
        }
        self.tick += 1;
        if self.entries.len() >= MAX_SERVER_TILE_CACHE && !self.entries.contains_key(&key) {
            // Evict the oldest 64 entries in one batch
            let mut ages: Vec<(u64, TileCacheKey)> = self
                .entries
                .iter()
                .map(|(&k, &(ts, _))| (ts, k))
                .collect();
            ages.sort_unstable_by_key(|&(ts, _)| ts);
            for &(_, k) in ages.iter().take(64) {
                self.entries.remove(&k);
            }
        }
        self.entries.insert(key, (self.tick, data));
    }
}

fn layer_to_u8(layer: RenderLayer) -> u8 {
    match layer {
        RenderLayer::Physical => 0,
        RenderLayer::Elevation => 1,
        RenderLayer::Plates => 2,
        RenderLayer::Winds => 3,
        RenderLayer::Pressure => 4,
        RenderLayer::Temperature => 5,
        RenderLayer::Moisture => 6,
        RenderLayer::Biomes => 7,
        RenderLayer::Currents => 8,
        RenderLayer::SeaSurface => 9,
        RenderLayer::Precipitation => 10,
        RenderLayer::ThermalRange => 11,
        RenderLayer::Hydrology => 12,
        RenderLayer::Erosion => 13,
        RenderLayer::Koppen => 14,
        RenderLayer::Soils => 15,
        RenderLayer::Vegetation => 16,
        RenderLayer::Cryosphere => 17,
        RenderLayer::Reefs => 18,
        RenderLayer::Geology => 19,
    }
}

#[derive(Serialize)]
struct StateResponse<'a> {
    version: u64,
    draft: bool,
    params: &'a WorldParams,
    stats: &'a world_core::WorldStats,
}

#[derive(Serialize)]
struct ExtremesResponse {
    version: u64,
    min_elevation_m: f32,
    max_elevation_m: f32,
}

/// What covers a point of land.
#[derive(Serialize)]
struct GroundResponse {
    koppen: String,
    koppen_label: &'static str,
    soil: &'static str,
    trees: f32,
    grass: f32,
    productivity_g_m2: f32,
    humidity: f32,
    snowline_m: f32,
    permanent_snow: bool,
    /// Absent where the ground never freezes for good.
    permafrost: Option<&'static str>,
    active_layer_m: f32,
}

/// Beds under a point, down to the center of the planet.
#[derive(Serialize)]
struct RockResponse {
    label: &'static str,
    family: &'static str,
    looks: &'static str,
    landforms: &'static str,
    province: &'static str,
    /// 1 for an ordinary sandstone; more wears faster.
    erodibility: f32,
    solubility: f32,
    /// Rock under loose deposits, if any.
    under: Option<&'static str>,
    crust_km: f32,
    layers: Vec<LayerResponse>,
}

#[derive(Serialize)]
struct LayerResponse {
    label: &'static str,
    family: &'static str,
    color: [u8; 3],
    top_m: f32,
    bottom_m: f32,
}

fn rock_response(u: &Under, radius_km: f32) -> RockResponse {
    let rock = u.at(0.0, radius_km);
    let info = rock.info();
    let layers = u.layers(radius_km * 1000.0, radius_km);
    RockResponse {
        label: info.label,
        family: info.family.label_fr(),
        looks: info.looks,
        landforms: info.landforms,
        province: u.rock.suite.label_fr(),
        erodibility: info.erodibility,
        solubility: info.solubility,
        under: u.rock.cover.map(|_| u.rock.bedrock().info().label),
        crust_km: u.crust_km,
        layers: layers
            .into_iter()
            .map(|(r, top_m, bottom_m)| LayerResponse { label: r.info().label, family: r.info().family.label_fr(), color: r.info().color, top_m, bottom_m })
            .collect(),
    }
}

#[derive(Serialize)]
struct SliceResponse {
    width: usize,
    rows: usize,
    top_m: f32,
    bottom_m: f32,
    length_km: f64,
    /// Label, family & color of each rock number.
    rocks: Vec<(&'static str, &'static str, [u8; 3])>,
    provinces: Vec<&'static str>,
}

#[derive(Serialize)]
struct CoralResponse {
    reef: f32,
    suitable: f32,
    sediment_mg_l: f32,
}

#[derive(Serialize)]
struct LegendResponse {
    layer: &'static str,
    title: &'static str,
    columns: u8,
    items: Vec<([u8; 3], String)>,
}

#[derive(Serialize)]
struct ProbeResponse {
    cell_id: usize,
    lat_deg: f64,
    lon_deg: f64,
    /// Exactly as drawn at the point.
    elevation_m: f32,
    slope_deg: f32,
    /// Height change caused by erosion (negative = carved, positive = sediment).
    erosion_m: f32,
    plate_id: u16,
    is_continental: bool,
    boundary_type: &'static str,
    boundary_stress: f32,
    crust_thickness_km: f32,
    crust_age_myr: f32,
    hotspot_lift_m: f32,
    trench_depth_m: f32,
    pressure_hpa: f32,
    wind_speed_ms: f32,
    wind_dir_label: &'static str,
    wind_zone: &'static str,
    orographic_precip: f32,
    temperature_c: f32,
    moisture: f32,
    biome: &'static str,
    ground: Option<GroundResponse>,
    corals: Option<CoralResponse>,
    /// Yearly means & seasonal contrast.
    precipitation_mm: f32,
    annual_temperature_c: f32,
    thermal_range_c: f32,
    discharge_m3s: f32,
    strahler: u8,
    landform: Option<&'static str>,
    rock: RockResponse,
    /// Kind of lake covering part of the cell, if any.
    lake: Option<&'static str>,
    lake_level_m: f32,
    /// Heat brought by the sea, on the water or carried inland by the wind.
    sea_heat_c: f32,
    fog: f32,
    // Meaningful at sea only.
    sst_c: f32,
    current_ms: f32,
    current_dir_label: &'static str,
    upwelling: f32,
    sea_ice: f32,
}

fn wind_compass_label(u_east: f32, v_north: f32) -> &'static str {
    if u_east * u_east + v_north * v_north < 0.25 {
        return "Calme";
    }
    // Direction the wind blows TOWARD (angle from North clockwise)
    let angle = u_east.atan2(v_north).to_degrees().rem_euclid(360.0);
    match ((angle + 22.5) / 45.0) as u32 % 8 {
        0 => "→ Nord",
        1 => "→ Nord-Est",
        2 => "→ Est",
        3 => "→ Sud-Est",
        4 => "→ Sud",
        5 => "→ Sud-Ouest",
        6 => "→ Ouest",
        _ => "→ Nord-Ouest",
    }
}

fn parse_query(url: &str) -> (&str, HashMap<String, String>) {
    let mut map = HashMap::new();
    let Some((path, q)) = url.split_once('?') else {
        return (url, map);
    };
    for pair in q.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            map.insert(k.to_string(), v.to_string());
        }
    }
    (path, map)
}

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name.as_bytes(), value.as_bytes()).unwrap()
}

fn send_json<T: Serialize>(req: Request, value: &T) {
    let body = serde_json::to_vec(value).unwrap_or_else(|_| b"{}".to_vec());
    let resp = Response::from_data(body)
        .with_header(header("Content-Type", "application/json; charset=utf-8"))
        .with_header(header("Cache-Control", "no-store"));
    let _ = req.respond(resp);
}

fn send_bytes(req: Request, body: Vec<u8>) {
    let resp = Response::from_data(body)
        .with_header(header("Content-Type", "application/octet-stream"))
        .with_header(header("Cache-Control", "no-store"));
    let _ = req.respond(resp);
}

fn send_error(req: Request, status: u16, msg: &str) {
    let body = serde_json::json!({ "error": msg }).to_string();
    let resp = Response::from_string(body)
        .with_status_code(StatusCode(status))
        .with_header(header("Content-Type", "application/json; charset=utf-8"));
    let _ = req.respond(resp);
}

fn static_dir() -> PathBuf {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let direct = cwd.join("static");
    if direct.exists() {
        return direct;
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(root) = exe.parent().and_then(|p| p.parent()).and_then(|p| p.parent()) {
            let candidate = root.join("static");
            if candidate.exists() {
                return candidate;
            }
        }
    }
    direct
}

/// Where the worlds of the user are kept, see `saves.rs`.
fn saves_dir() -> PathBuf {
    static_dir().with_file_name("mondes")
}

fn serve_static(req: Request, rel_path: &str, mime: &str) {
    match assets::read(&static_dir(), rel_path) {
        Some(bytes) => {
            let resp = Response::from_data(bytes)
                .with_header(header("Content-Type", mime))
                .with_header(header("Cache-Control", "no-store"));
            let _ = req.respond(resp);
        }
        None => send_error(req, 404, &format!("Asset not found: {rel_path}")),
    }
}

/// Makes the current thread yield to those of normal priority.
fn lower_thread_priority() {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentThread() -> *mut std::ffi::c_void;
            fn SetThreadPriority(thread: *mut std::ffi::c_void, priority: i32) -> i32;
        }
        const THREAD_PRIORITY_BELOW_NORMAL: i32 = -1;
        // SAFETY: plain Win32 calls on the pseudo-handle of the current thread. On failure the
        // thread keeps its normal priority.
        unsafe {
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
        }
    }
}

fn handle_request(mut req: Request, app: &App) {
    let App { pipeline, state, tile_cache, .. } = app;
    let method = req.method().clone();
    let url = req.url().to_string();
    let (path, query) = parse_query(&url);

    match (method, path) {
        (Method::Get, "/") | (Method::Get, "/index.html") => {
            serve_static(req, "index.html", "text/html; charset=utf-8");
        }
        (Method::Get, "/style.css") => {
            serve_static(req, "style.css", "text/css; charset=utf-8");
        }
        (Method::Get, path) if path.ends_with(".js") && assets::has(&path[1..]) => {
            serve_static(req, &path[1..], "application/javascript; charset=utf-8");
        }
        (Method::Get, "/favicon.ico") => {
            serve_static(req, "favicon.ico", "image/x-icon");
        }
        (Method::Get, "/api/presets") => {
            send_json(req, &WorldParams::presets());
        }
        (Method::Get, "/api/strata") => {
            // Beds of each rock, as laid down in this world: number of columns & of cells (u32), height of
            // a cell (f32), rock of each column (u32), then the cells, 4 bytes each, from the top down.
            use world_core::stratigraphy::{columns, CELLS, CELL_M};
            let seed = WorldSeed::from_str(&state.lock().unwrap().snapshot.params.seed);
            let all = columns(seed);
            let mut buf = Vec::with_capacity(12 + all.len() * (4 + CELLS * 4));
            buf.extend_from_slice(&(all.len() as u32).to_le_bytes());
            buf.extend_from_slice(&(CELLS as u32).to_le_bytes());
            buf.extend_from_slice(&CELL_M.to_le_bytes());
            for (rock, _) in &all {
                buf.extend_from_slice(&(*rock as u32).to_le_bytes());
            }
            for (_, cells) in &all {
                buf.extend_from_slice(cells);
            }
            send_bytes(req, buf);
        }
        (Method::Get, "/api/legends") => {
            let legends: Vec<LegendResponse> = world_render::palette::legends()
                .into_iter()
                .map(|l| LegendResponse { layer: l.layer, title: l.title, columns: l.columns, items: l.items })
                .collect();
            send_json(req, &legends);
        }
        (Method::Get, "/api/instance") => send_json(req, &std::process::id()),
        (Method::Post, "/api/reload") => {
            // A page of another site cannot send this header.
            if !req.headers().iter().any(|h| h.field.equiv("X-WorldForge")) {
                send_error(req, 403, "Forbidden");
            } else if RELOADING.swap(true, Ordering::SeqCst) {
                send_error(req, 409, "Rechargement déjà en cours");
            } else {
                match reload::restart_if_changed(PORT.load(Ordering::Relaxed)) {
                    Ok(restart) => {
                        send_json(req, &restart);
                        if restart {
                            // Time for the answer to leave.
                            std::thread::sleep(std::time::Duration::from_millis(200));
                            std::process::exit(0);
                        }
                    }
                    Err(e) => send_error(req, 500, &e),
                }
                RELOADING.store(false, Ordering::SeqCst);
            }
        }
        (Method::Get, "/api/state") => {
            let guard = state.lock().unwrap();
            let payload = StateResponse {
                version: guard.version,
                draft: guard.draft,
                params: &guard.snapshot.params,
                stats: &guard.snapshot.stats,
            };
            send_json(req, &payload);
        }
        (Method::Get, "/api/sketch") => {
            // The current world as a sketch, to draw from.
            let snap = Arc::clone(&state.lock().unwrap().snapshot);
            send_json(req, &world_sim::drawing::trace(&snap, 4096, 2048));
        }
        (Method::Get, "/api/saves") => send_json(req, &saves::list(&saves_dir())),
        (Method::Get, "/api/save") => {
            let id: u64 = query.get("id").and_then(|s| s.parse().ok()).unwrap_or(0);
            match saves::read(&saves_dir(), id) {
                Ok(save) => send_bytes(req, save),
                Err(e) => send_error(req, 404, &e.to_string()),
            }
        }
        // Browsers do not let a page of another site send PUT nor DELETE.
        (Method::Put, "/api/save") => {
            let asked: SaveRequest = match serde_json::from_reader(req.as_reader()) {
                Ok(asked) => asked,
                Err(e) => {
                    send_error(req, 400, &format!("Invalid save: {e}"));
                    return;
                }
            };
            let (snap, ver) = {
                let guard = state.lock().unwrap();
                (Arc::clone(&guard.snapshot), guard.version)
            };
            if query.get("ver").and_then(|s| s.parse().ok()) != Some(ver) {
                send_error(req, 409, "Un autre monde vient d'être généré : réessaie quand il est affiché.");
                return;
            }
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
            // That of the save to replace, if any
            let id = query.get("id").and_then(|s| s.parse().ok()).unwrap_or(now);
            let save = serde_json::json!({
                "name": asked.name,
                "saved_at": now,
                "layer": asked.layer,
                "view": asked.view,
                "params": snap.params,
            });
            match saves::write(&saves_dir(), id, &save) {
                Ok(()) => send_json(req, &id),
                Err(e) => send_error(req, 500, &e.to_string()),
            }
        }
        (Method::Delete, "/api/save") => {
            let id = query.get("id").and_then(|s| s.parse().ok()).unwrap_or(0);
            match saves::remove(&saves_dir(), id) {
                Ok(()) => send_json(req, &true),
                Err(e) => send_error(req, 404, &e.to_string()),
            }
        }
        (Method::Post, "/api/edit") => {
            let edits: Vec<Stroke> = match serde_json::from_reader(req.as_reader()) {
                Ok(edits) => edits,
                Err(e) => {
                    send_error(req, 400, &format!("Invalid edits: {e}"));
                    return;
                }
            };
            let wanted = query.get("ver").and_then(|s| s.parse().ok());
            // Nobody else changes the world meanwhile.
            let _turn = app.editing.lock().unwrap_or_else(|e| e.into_inner());
            let (old, terrain, former) = {
                let s = state.lock().unwrap();
                if wanted != Some(s.version) {
                    drop(s);
                    send_error(req, 409, "Un autre monde vient d'être généré : réessaie quand il est affiché.");
                    return;
                }
                (Arc::clone(&s.snapshot), Arc::clone(&s.terrain), s.on_card.clone())
            };
            let snap = Arc::new(old.with_edits(edits));
            app.keep(&snap);
            let terrain = Arc::new(terrain.again());
            let on_card = app.send(&snap, &terrain, former.as_deref());
            let mut guard = state.lock().unwrap();
            guard.draft = snap.water_is_late() || snap.is_draft();
            let former = (std::mem::replace(&mut guard.on_card, on_card), std::mem::replace(&mut guard.terrain, terrain));
            guard.snapshot = snap;
            guard.extremes = Arc::default();
            guard.version += 1;
            // The rivers being worked out are those of the former relief.
            if app.refining.load(Ordering::SeqCst) {
                app.stopper.stop();
            }
            send_json(req, &StateResponse { version: guard.version, draft: guard.draft, params: &guard.snapshot.params, stats: &guard.snapshot.stats });
            drop(guard);
            drop(former);
        }
        (Method::Post, "/api/generate") => {
            let mut body = String::new();
            if req.as_reader().read_to_string(&mut body).is_err() {
                send_error(req, 400, "Invalid request body");
                return;
            }
            let params: WorldParams = match serde_json::from_str(&body) {
                Ok(p) => p,
                Err(e) => {
                    send_error(req, 400, &format!("Invalid JSON params: {e}"));
                    return;
                }
            };
            let quick = query.contains_key("draft");
            // Version of the draft to refine
            let refined: Option<u64> = query.get("of").map(|v| v.parse().unwrap_or(0));
            if refined.is_none() {
                app.generating.fetch_add(1, Ordering::SeqCst);
                if app.refining.load(Ordering::SeqCst) {
                    app.stopper.stop();
                }
            }
            let mut pipeline = pipeline.lock().unwrap_or_else(|e| e.into_inner());
            app.stopper.reset();
            if let Some(version) = refined {
                app.refining.store(true, Ordering::SeqCst);
                let current = {
                    let s = state.lock().unwrap();
                    s.version == version && s.draft
                };
                // Whoever comes from now on sees that this one refines, and stops it.
                if !current || app.generating.load(Ordering::SeqCst) > 0 {
                    app.refining.store(false, Ordering::SeqCst);
                    send_error(req, 409, "Another world is wanted");
                    return;
                }
            }
            let making = Making::new();
            let made = catch_unwind(AssertUnwindSafe(|| if quick { pipeline.draft(params) } else { (pipeline.generate(params), false) }));
            drop(making);
            app.refining.store(false, Ordering::SeqCst);
            if refined.is_none() {
                app.generating.fetch_sub(1, Ordering::SeqCst);
            }
            let forget = || app.card.get().into_iter().for_each(|card| card.forget());
            if made.is_err() {
                forget();
            }
            let (snap, draft) = match made {
                Ok((snap, draft)) => (Arc::new(snap), draft),
                Err(why) if why.is::<Stopped>() => {
                    send_error(req, 409, "Another world is wanted");
                    return;
                }
                Err(_) => {
                    // Its caches may be half made.
                    let ready = pipeline.ready.take();
                    *pipeline = WorldPipeline::new();
                    (pipeline.stopper, pipeline.ready) = (app.stopper.clone(), ready);
                    send_error(req, 500, "La simulation s'est arrêtée sur une erreur.");
                    return;
                }
            };
            // Strokes painted meanwhile are not in this world; the next ones wait until it is there.
            let _turn = app.editing.lock().unwrap_or_else(|e| e.into_inner());
            if refined.is_some_and(|v| state.lock().unwrap().version != v) {
                forget();
                send_error(req, 409, "Another world is wanted");
                return;
            }
            app.keep(&snap);
            let terrain = Arc::new(Terrain::new(&snap));
            let on_card = app.send(&snap, &terrain, None).or_else(|| {
                // A world on cells of 10 km takes 6 GB of the card: two of them may not fit. The tiles that are being
                // drawn hold the former one a little longer.
                let old = state.lock().unwrap().on_card.take()?;
                for _ in 0..100 {
                    if Arc::strong_count(&old) == 1 {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                drop(old);
                app.send(&snap, &terrain, None)
            });
            let mut guard = state.lock().unwrap();
            let old = (std::mem::replace(&mut guard.on_card, on_card), std::mem::replace(&mut guard.terrain, terrain), std::mem::replace(&mut guard.snapshot, snap));
            guard.extremes = Arc::default();
            guard.draft = draft;
            guard.version += 1;
            let payload = StateResponse {
                version: guard.version,
                draft,
                params: &guard.snapshot.params,
                stats: &guard.snapshot.stats,
            };
            send_json(req, &payload);
            drop(guard);
            // Giving back the memory of a fine world takes a while: nobody waits for it.
            std::thread::spawn(move || drop(old));
        }
        (Method::Get, "/api/tile") => {
            let face: u8 = query.get("face").and_then(|s| s.parse().ok()).unwrap_or(0);
            let level: u8 = query.get("level").and_then(|s| s.parse().ok()).unwrap_or(0);
            let x: u32 = query.get("x").and_then(|s| s.parse().ok()).unwrap_or(0);
            let y: u32 = query.get("y").and_then(|s| s.parse().ok()).unwrap_or(0);
            let layer = RenderLayer::from_str(
                query.get("layer").map(String::as_str).unwrap_or("physical"),
            );
            let wanted_ver: Option<u64> = query.get("ver").and_then(|s| s.parse().ok());

            // Release AppState lock immediately while checking cache or rendering tile!
            let (snap, terrain, on_card, ver) = {
                let guard = state.lock().unwrap();
                (Arc::clone(&guard.snapshot), Arc::clone(&guard.terrain), guard.on_card.clone(), guard.version)
            };
            if wanted_ver.is_some_and(|v| v != ver) {
                send_error(req, 409, "Another world has been generated");
                return;
            }
            let cache_key = TileCacheKey {
                version: ver,
                layer: layer_to_u8(layer),
                face: face.min(5),
                level: level.min(17),
                x,
                y,
            };
            let cached = { tile_cache.lock().unwrap().get(cache_key) };
            let buf: Vec<u8> = if let Some(cached) = cached {
                (*cached).clone()
            } else {
                let arc = Arc::new(app.draw(&snap, &terrain, on_card, face, level, x, y, layer));
                let copy = (*arc).clone();
                tile_cache.lock().unwrap().insert(cache_key, arc);
                copy
            };
            let resp = Response::from_data(buf)
                .with_header(header("Content-Type", "application/octet-stream"))
                // Versions restart at 1 with the server: a browser cache would mix worlds up.
                .with_header(header("Cache-Control", "no-store"));
            let _ = req.respond(resp);
        }
        (Method::Get, "/api/extremes") => {
            let (snap, terrain, extremes, ver) = {
                let guard = state.lock().unwrap();
                (Arc::clone(&guard.snapshot), Arc::clone(&guard.terrain), Arc::clone(&guard.extremes), guard.version)
            };
            let mut known = extremes.lock().unwrap_or_else(|e| e.into_inner());
            if known.is_none() {
                let tile = |face: u8, level: u8, x: u32, y: u32| {
                    // The card may get ready meanwhile, and the search is pointless once another world is there.
                    let on_card = {
                        let guard = state.lock().unwrap();
                        (guard.version == ver).then(|| guard.on_card.clone())?
                    };
                    Some(app.draw(&snap, &terrain, on_card, face, level, x, y, RenderLayer::Elevation))
                };
                let found = |highest: bool| extreme(&snap, &terrain, highest, tile);
                *known = found(false).zip(found(true)).map(|(min_elevation_m, max_elevation_m)| ExtremesResponse { version: ver, min_elevation_m, max_elevation_m });
            }
            match &*known {
                Some(found) => send_json(req, found),
                None => send_error(req, 409, "Another world has been generated"),
            }
        }
        (Method::Get, "/api/mesh/geometry") => {
            let mesh = {
                let guard = state.lock().unwrap();
                Arc::clone(&guard.snapshot.mesh)
            };
            let v_count = mesh.positions.len() as u32;
            let i_count = (mesh.triangles.len() * 3) as u32;
            let mut buf = Vec::with_capacity(8 + (v_count as usize) * 12 + (i_count as usize) * 4);
            buf.extend_from_slice(&v_count.to_le_bytes());
            buf.extend_from_slice(&i_count.to_le_bytes());
            for p in &mesh.positions {
                buf.extend_from_slice(&p.x.to_le_bytes());
                buf.extend_from_slice(&p.y.to_le_bytes());
                buf.extend_from_slice(&p.z.to_le_bytes());
            }
            for tri in &mesh.triangles {
                buf.extend_from_slice(&tri[0].to_le_bytes());
                buf.extend_from_slice(&tri[1].to_le_bytes());
                buf.extend_from_slice(&tri[2].to_le_bytes());
            }
            let resp = Response::from_data(buf)
                .with_header(header("Content-Type", "application/octet-stream"))
                .with_header(header("Cache-Control", "no-store"));
            let _ = req.respond(resp);
        }
        (Method::Get, "/api/mesh/surface") => {
            let layer = RenderLayer::from_str(
                query.get("layer").map(String::as_str).unwrap_or("physical"),
            );
            let snap = {
                let guard = state.lock().unwrap();
                Arc::clone(&guard.snapshot)
            };
            let heights = compute_vertex_heights(&snap);
            let colors = compute_vertex_colors(&snap, layer);
            let mut buf = Vec::with_capacity(heights.len() * 4 + colors.len());
            for h in &heights {
                buf.extend_from_slice(&h.to_le_bytes());
            }
            buf.extend_from_slice(&colors);
            let resp = Response::from_data(buf)
                .with_header(header("Content-Type", "application/octet-stream"))
                .with_header(header("Cache-Control", "no-store"));
            let _ = req.respond(resp);
        }
        (Method::Get, "/api/probe") => {
            let angle = |name: &str, max: f64| {
                let v = query.get(name).and_then(|s| s.parse::<f64>().ok()).filter(|v| v.is_finite()).unwrap_or(0.0);
                v.clamp(-max, max)
            };
            let (lat_deg, lon_deg) = (angle("lat", 90.0), angle("lon", 180.0));
            let ((slat, clat), (slon, clon)) = (lat_deg.to_radians().sin_cos(), lon_deg.to_radians().sin_cos());
            let (snap, terrain) = {
                let guard = state.lock().unwrap();
                (Arc::clone(&guard.snapshot), Arc::clone(&guard.terrain))
            };
            let here = inspect(&snap, &terrain, [clat * clon, slat, clat * slon]);
            // Fields that vary slowly are read between the cells of the simulation.
            let mix = |f: &dyn Fn(usize) -> f32| here.weights.iter().map(|&(i, w)| f(i) * w).sum::<f32>();
            let mix_vec = |v: &[Vec3]| here.weights.iter().fold(Vec3::ZERO, |sum, &(i, w)| sum + v[i] * w);
            let i = here.nearest_cell;
            let plate = here.plate_cell;
            let dir = Vec3::from_lat_lon(lat_deg.to_radians() as f32, lon_deg.to_radians() as f32);
            let (east, north) = dir.tangent_basis();
            let wind = mix_vec(&snap.atmo_ocean.wind_vec);
            let current = mix_vec(&snap.ocean.current);
            let (tec, air) = (&snap.tectonics, &snap.atmo_ocean);
            let resp = ProbeResponse {
                cell_id: i,
                lat_deg,
                lon_deg,
                elevation_m: here.elevation_m,
                slope_deg: here.slope_deg,
                erosion_m: mix(&|i| snap.elevation.elevation_m[i] - snap.raw_elevation.elevation_m[i]),
                plate_id: tec.plate_id[plate],
                is_continental: tec.is_continental[plate],
                boundary_type: tec.boundary_type[plate].label_fr(),
                boundary_stress: mix(&|i| tec.boundary_stress[i]),
                crust_thickness_km: mix(&|i| tec.crust_thickness_km[i]),
                crust_age_myr: mix(&|i| tec.crust_age_myr[i]),
                hotspot_lift_m: mix(&|i| tec.hotspot_lift_m[i]),
                trench_depth_m: mix(&|i| tec.trench_depth_m[i]),
                pressure_hpa: mix(&|i| air.pressure_hpa[i]),
                wind_speed_ms: wind.length(),
                wind_dir_label: wind_compass_label(wind.dot(east), wind.dot(north)),
                wind_zone: air.wind_zone[i].label_fr(),
                orographic_precip: mix(&|i| air.orographic_precip[i]),
                temperature_c: here.season_temperature_c,
                moisture: here.season_moisture,
                biome: here.biome.label_fr(),
                ground: here.surface.map(|(s, snowline_m)| GroundResponse {
                    koppen: format!("{:?}", s.koppen),
                    koppen_label: s.koppen.label_fr(),
                    soil: s.soil.label_fr(),
                    trees: s.trees,
                    grass: s.grass,
                    productivity_g_m2: s.productivity,
                    humidity: s.humidity,
                    snowline_m,
                    permanent_snow: s.permanent_snow,
                    permafrost: (s.permafrost != Permafrost::None).then(|| s.permafrost.label_fr()),
                    active_layer_m: s.active_layer_m,
                }),
                corals: here.sea.map(|(reef, suitable, sediment_mg_l)| CoralResponse { reef, suitable, sediment_mg_l }),
                precipitation_mm: world_core::state::precipitation_mm(here.annual_moisture),
                annual_temperature_c: here.annual_temperature_c,
                thermal_range_c: mix(&|i| snap.annual_climate.thermal_range_c[i]),
                discharge_m3s: here.river_m3s,
                strahler: here.river_order,
                landform: here.landform,
                rock: rock_response(
                    &section::under(&snap, &terrain, [clat * clon, slat, clat * slon]),
                    snap.params.planet.radius_km,
                ),
                lake: here.lake.map(|(_, salty)| if salty { "Salé (fermé)" } else { "Eau douce" }),
                lake_level_m: here.lake.map_or(0.0, |(level, _)| level),
                sea_heat_c: mix(&|i| air.ocean_temp_anomaly_c[i]),
                fog: mix(&|i| air.coastal_fog[i]),
                sst_c: sea_surface_c(here.season_temperature_c),
                current_ms: current.length(),
                // The label function calls anything under 0.5 calm: compare in cm/s.
                current_dir_label: wind_compass_label(current.dot(east) * 100.0, current.dot(north) * 100.0),
                upwelling: mix(&|i| snap.ocean.upwelling[i]),
                sea_ice: sea_ice_cover(here.season_temperature_c),
            };
            send_json(req, &resp);
        }
        (Method::Get, "/api/section") => {
            // JSON header, padded to 4 bytes & preceded by its length; then altitudes (f32) and rocks (u8).
            let number = |name: &str, default: f64| query.get(name).and_then(|s| s.parse::<f64>().ok()).filter(|v| v.is_finite()).unwrap_or(default);
            let (lat, lon, heading) = (number("lat", 0.0).clamp(-90.0, 90.0).to_radians(), number("lon", 0.0).to_radians(), number("heading", 0.0));
            let (snap, terrain) = {
                let guard = state.lock().unwrap();
                (Arc::clone(&guard.snapshot), Arc::clone(&guard.terrain))
            };
            let radius_km = f64::from(snap.params.planet.radius_km);
            let length_km = number("km", 40.0).clamp(0.5, 3.1 * radius_km);
            let depth_km = query.get("depth").and_then(|s| s.parse::<f32>().ok()).filter(|d| d.is_finite()).map(|d| d.clamp(0.05, 0.99 * radius_km as f32));
            // To the right of the screen for a camera of this heading, as in app.js
            let up = [lat.cos() * lon.cos(), lat.sin(), lat.cos() * lon.sin()];
            let north = [-lat.sin() * lon.cos(), lat.cos(), -lat.sin() * lon.sin()];
            let east = [north[1] * up[2] - north[2] * up[1], north[2] * up[0] - north[0] * up[2], north[0] * up[1] - north[1] * up[0]];
            let right = [0, 1, 2].map(|k| east[k] * heading.cos() - north[k] * heading.sin());
            const WIDTH: usize = 720;
            const ROWS: usize = 360;
            let cut = app.tile_pool.install(|| section::slice(&snap, &terrain, up, right, length_km, depth_km, WIDTH, ROWS));
            let head = SliceResponse {
                width: WIDTH,
                rows: ROWS,
                top_m: cut.top_m,
                bottom_m: cut.bottom_m,
                length_km,
                rocks: Rock::ALL.iter().map(|r| (r.info().label, r.info().family.label_fr(), r.info().color)).collect(),
                provinces: cut.columns.iter().map(|c| c.rock.suite.label_fr()).collect(),
            };
            let mut json = serde_json::to_vec(&head).unwrap_or_default();
            json.resize(json.len().div_ceil(4) * 4, b' ');
            let mut buf = (json.len() as u32).to_le_bytes().to_vec();
            buf.extend_from_slice(&json);
            for c in &cut.columns {
                buf.extend_from_slice(&c.elevation_m.to_le_bytes());
            }
            buf.extend_from_slice(&cut.rocks);
            send_bytes(req, buf);
        }
        (Method::Get, "/api/shell") => {
            // Crust & top of the mantle along the meridian of `lon`, from the south to the north pole:
            // size (2 x u32), altitudes (f32), then colors by rows of growing depth.
            let lon = query.get("lon").and_then(|s| s.parse::<f64>().ok()).filter(|v| v.is_finite()).unwrap_or(0.0);
            let (snap, terrain) = {
                let guard = state.lock().unwrap();
                (Arc::clone(&guard.snapshot), Arc::clone(&guard.terrain))
            };
            const WIDTH: usize = 1024;
            const ROWS: usize = 192;
            let (columns, colors) = app.tile_pool.install(|| section::shell(&snap, &terrain, lon, WIDTH, ROWS));
            let mut buf = Vec::with_capacity(8 + 4 * WIDTH + colors.len());
            buf.extend_from_slice(&(WIDTH as u32).to_le_bytes());
            buf.extend_from_slice(&(ROWS as u32).to_le_bytes());
            for c in &columns {
                buf.extend_from_slice(&c.elevation_m.to_le_bytes());
            }
            buf.extend_from_slice(&colors);
            send_bytes(req, buf);
        }
        (Method::Get, "/api/wind-field") | (Method::Get, "/api/current-field") => {
            // Equirectangular grid of (u_east, v_north) f32 in m/s for 3D WebGL2 streamlines.
            // Boundary currents are far narrower than winds and need a finer grid.
            let is_current = path == "/api/current-field";
            let snap = {
                let guard = state.lock().unwrap();
                Arc::clone(&guard.snapshot)
            };
            let (w, h): (u32, u32) = if is_current { (720, 360) } else { (180, 90) };
            let field = if is_current { &snap.ocean.current } else { &snap.atmo_ocean.wind_vec };
            let mut buf = Vec::with_capacity(8 + (w as usize) * (h as usize) * 8);
            buf.extend_from_slice(&w.to_le_bytes());
            buf.extend_from_slice(&h.to_le_bytes());
            let mut hint = 0usize;
            for py in 0..h {
                let lat = std::f32::consts::FRAC_PI_2
                    - ((py as f32 + 0.5) / h as f32) * std::f32::consts::PI;
                for px in 0..w {
                    let lon = ((px as f32 + 0.5) / w as f32) * 2.0 * std::f32::consts::PI
                        - std::f32::consts::PI;
                    let dir = Vec3::from_lat_lon(lat, lon);
                    let (nearest, weights) = snap.mesh.sample_weights_from(dir, hint);
                    hint = nearest;
                    let mut wv = Vec3::ZERO;
                    for &(ci, wt) in &weights {
                        wv = wv + field[ci] * wt;
                    }
                    let (east, north) = dir.tangent_basis();
                    buf.extend_from_slice(&wv.dot(east).to_le_bytes());
                    buf.extend_from_slice(&wv.dot(north).to_le_bytes());
                }
            }
            let resp = Response::from_data(buf)
                .with_header(header("Content-Type", "application/octet-stream"))
                .with_header(header("Cache-Control", "no-store"));
            let _ = req.respond(resp);
        }
        (Method::Get, "/api/weather") => {
            // What clouds, fog & gases depend on, see clouds.js. Size of an equirectangular grid & number of
            // volcanoes (u32); 4 bytes per point: humidity, fog of cold coasts, temperature (-50 to 50 deg C),
            // altitude (0 to 8000 m); then the volcanoes, 5 x f32 each.
            let (snap, terrain) = {
                let guard = state.lock().unwrap();
                (Arc::clone(&guard.snapshot), Arc::clone(&guard.terrain))
            };
            const WIDTH: usize = 512;
            const HEIGHT: usize = 256;
            let fuming = terrain.volcanoes.fuming();
            let mut buf = Vec::with_capacity(12 + 4 * WIDTH * HEIGHT + 20 * fuming.len());
            for n in [WIDTH, HEIGHT, fuming.len()] {
                buf.extend_from_slice(&(n as u32).to_le_bytes());
            }
            let mut hint = 0usize;
            for y in 0..HEIGHT {
                let lat = std::f32::consts::PI * (0.5 - (y as f32 + 0.5) / HEIGHT as f32);
                for x in 0..WIDTH {
                    let lon = std::f32::consts::PI * (2.0 * (x as f32 + 0.5) / WIDTH as f32 - 1.0);
                    let (nearest, weights) = snap.mesh.sample_weights_from(Vec3::from_lat_lon(lat, lon), hint);
                    hint = nearest;
                    let mix = |v: &[f32]| weights.iter().map(|&(i, w)| v[i] * w).sum::<f32>();
                    let here = [mix(&snap.climate.moisture), mix(&snap.atmo_ocean.coastal_fog), mix(&snap.climate.temperature_c) / 100.0 + 0.5, mix(&snap.elevation.elevation_m) / 8000.0];
                    buf.extend(here.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8));
                }
            }
            for (pos, crater, strength) in fuming {
                for v in [pos.x, pos.y, pos.z, crater, strength] {
                    buf.extend_from_slice(&v.to_le_bytes());
                }
            }
            send_bytes(req, buf);
        }
        (Method::Get, "/api/flat-map") => {
            let proj = Projection::from_str(
                query
                    .get("projection")
                    .map(String::as_str)
                    .unwrap_or("robinson"),
            );
            let layer = RenderLayer::from_str(
                query.get("layer").map(String::as_str).unwrap_or("physical"),
            );
            let width: u32 = query
                .get("width")
                .and_then(|s| s.parse().ok())
                .unwrap_or(2048);
            let height: u32 = query
                .get("height")
                .and_then(|s| s.parse().ok())
                .unwrap_or(1024);

            let (snap, terrain) = {
                let guard = state.lock().unwrap();
                (Arc::clone(&guard.snapshot), Arc::clone(&guard.terrain))
            };
            match render_flat_map_png(&snap, &terrain, proj, layer, width, height) {
                Ok(png) => {
                    let resp = Response::from_data(png)
                        .with_header(header("Content-Type", "image/png"))
                        .with_header(header("Cache-Control", "no-store"));
                    let _ = req.respond(resp);
                }
                Err(e) => send_error(req, 500, &e),
            }
        }
        _ => send_error(req, 404, "Endpoint not found"),
    }
}

/// Answers requests one after the other. A panic only concerns one of them, which gets an error 500 as it is dropped.
fn serve(server: &Server, answer: impl Fn(Request)) {
    for req in server.incoming_requests() {
        let _ = catch_unwind(AssertUnwindSafe(|| answer(req)));
    }
}

/// The last world shown, if it can still be made.
fn last_world(dir: &Path, pipeline: &mut WorldPipeline) -> Option<(WorldSnapshot, bool)> {
    let params: WorldParams = serde_json::from_slice(&saves::read(dir, saves::LAST).ok()?).ok()?;
    // Otherwise a panic would end the program, now and at each start.
    window::STARTED.store(true, Ordering::Relaxed);
    let made = catch_unwind(AssertUnwindSafe(|| pipeline.draft(params))).ok();
    window::STARTED.store(false, Ordering::Relaxed);
    if made.is_none() {
        // Its caches may be half made.
        *pipeline = WorldPipeline::new();
    }
    made
}

fn main() {
    let opening = window::start();
    // The mesh of 10 km cells is the same for all worlds: the first one need not wait for it.
    std::thread::spawn(|| { world_sim::refine::fine_mesh(); });
    let windowed = opening.is_some();
    let mut pipeline = WorldPipeline::new();
    let last = if windowed { last_world(&saves_dir(), &mut pipeline) } else { None };
    let (initial_snapshot, draft) = last.unwrap_or_else(|| pipeline.draft(WorldParams::presets().swap_remove(0).params));
    let initial_snapshot = Arc::new(initial_snapshot);
    println!(
        "WorldForge ready — {} cells ({} tris) generated in {:.1} ms",
        initial_snapshot.stats.cell_count,
        initial_snapshot.stats.triangle_count,
        initial_snapshot.stats.total_ms
    );

    let app = Arc::new(App::new(pipeline, initial_snapshot, draft, windowed));
    {
        let app = Arc::clone(&app);
        std::thread::spawn(move || app.open_card());
    }

    let mut servers = Vec::new();
    let (port, v4) = opening.map(window::Opening::ready).unwrap_or_else(|| {
        // Another port allows a second instance, for instance to compare two versions.
        let asked = std::env::var("WORLDFORGE_PORT").ok().and_then(|p| p.parse().ok());
        let port: u16 = reload::resumed_port().or(asked).unwrap_or(8088);
        let server = match reload::resumed_port() {
            Some(port) => Server::from_listener(window::rebind(port), None),
            None => Server::http(("127.0.0.1", port)),
        };
        let server = server.unwrap_or_else(|e| panic!("Port {port} indisponible : {e}"));
        (port, Arc::new(server))
    });
    PORT.store(port, Ordering::Relaxed);
    window::STARTED.store(true, Ordering::Relaxed);
    servers.push(v4);
    if let Ok(v6) = Server::http(("::1", port)) {
        servers.push(Arc::new(v6));
    }
    println!("Listening on http://127.0.0.1:{port} and http://localhost:{port}");

    // 6 worker threads per listener so browser LoD tile requests stream concurrently.
    let mut workers = Vec::new();
    for server in servers {
        for _ in 0..6 {
            let srv = Arc::clone(&server);
            let app = Arc::clone(&app);
            workers.push(std::thread::spawn(move || serve(&srv, |req| handle_request(req, &app))));
        }
    }
    for w in workers {
        let _ = w.join();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_core::Tool;

    #[test]
    fn edits_show_at_once_and_rivers_follow() {
        use std::io::{Read, Write};
        let mut pipeline = WorldPipeline::new();
        let mut params = WorldParams::default();
        params.mesh.subdivision = 5;
        let world = Arc::new(pipeline.generate(params));
        let app = Arc::new(App::new(pipeline, world, false, false));
        let server = Arc::new(Server::http("127.0.0.1:0").unwrap());
        let address = server.server_addr().to_ip().unwrap();
        let worker = std::thread::spawn({
            let (server, app) = (Arc::clone(&server), Arc::clone(&app));
            move || serve(&server, |req| handle_request(req, &app))
        });
        let post = |path: &str, body: String| -> (u16, serde_json::Value) {
            let mut stream = std::net::TcpStream::connect(address).unwrap();
            stream.set_read_timeout(Some(std::time::Duration::from_secs(60))).unwrap();
            write!(stream, "POST {path} HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).unwrap();
            let (head, body) = answer.split_once("\r\n\r\n").unwrap();
            let body = &body[body.find('{').unwrap()..=body.rfind('}').unwrap()];
            (head.split(' ').nth(1).unwrap().parse().unwrap(), serde_json::from_str(body).unwrap())
        };
        let hill = r#"{"tool":"raise","radius_km":400,"hardness":0.5,"amount":2000,"path":[[10,20]]}"#;
        let trees = r#"{"tool":"trees","radius_km":400,"hardness":0.5,"amount":1,"path":[[10,20]]}"#;

        let (status, shown) = post("/api/edit?ver=1", format!("[{trees}]"));
        assert!(status == 200 && shown["version"] == 2 && shown["draft"] == false, "plants move no water: {shown}");
        let (status, shown) = post("/api/edit?ver=2", format!("[{trees},{hill}]"));
        assert!(status == 200 && shown["version"] == 3 && shown["draft"] == true, "{shown}");
        assert_eq!(shown["params"]["edits"].as_array().unwrap().len(), 2);
        let params = shown["params"].to_string();
        assert_eq!(post("/api/edit?ver=2", "[]".into()).0, 409, "strokes of another world");
        assert_eq!(post("/api/edit?ver=3", format!("[{}]", hill.replace("raise", "explode"))).0, 400);
        assert_eq!(post("/api/generate?of=2", params.clone()).0, 409, "rivers of a former relief");
        let (status, followed) = post("/api/generate?of=3", params);
        assert!(status == 200 && followed["version"] == 4 && followed["draft"] == false && followed["params"] == shown["params"], "{followed}");
        assert!(!app.state.lock().unwrap().snapshot.water_is_late());
        server.unblock();
        worker.join().unwrap();
    }

    #[test]
    fn a_panic_only_concerns_its_request() {
        use std::io::{Read, Write};
        let server = Arc::new(Server::http("127.0.0.1:0").unwrap());
        let address = server.server_addr().to_ip().unwrap();
        let worker = std::thread::spawn({
            let server = Arc::clone(&server);
            move || {
                serve(&server, |req| {
                    assert_ne!(req.url(), "/panic");
                    send_json(req, &true);
                })
            }
        });
        for (path, status) in [("/panic", "500"), ("/panic", "500"), ("/", "200")] {
            let mut stream = std::net::TcpStream::connect(address).unwrap();
            stream.set_read_timeout(Some(std::time::Duration::from_secs(10))).unwrap();
            write!(stream, "GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).unwrap();
            assert_eq!(answer.split(' ').nth(1), Some(status), "{path}: {answer}");
        }
        server.unblock();
        worker.join().unwrap();
    }

    #[test]
    fn the_last_world_comes_back() {
        let dir = std::env::temp_dir().join(format!("worldforge-last-{}", std::process::id()));
        let mut pipeline = WorldPipeline::new();
        assert!(last_world(&dir, &mut pipeline).is_none());
        let mut params = WorldParams::default();
        params.seed = "autre".into();
        params.mesh.subdivision = 4;
        saves::write(&dir, saves::LAST, &params).unwrap();
        assert!(saves::list(&dir).is_empty());
        let (world, draft) = last_world(&dir, &mut pipeline).unwrap();
        assert!(!draft);
        assert_eq!(serde_json::to_string(&world.params).unwrap(), serde_json::to_string(&params).unwrap());
        assert!(!window::STARTED.load(Ordering::Relaxed));
        std::fs::write(dir.join("dernier.json"), "{").unwrap();
        assert!(last_world(&dir, &mut pipeline).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Both run the same functions: only the rounding of a few mathematics may differ.
    /// On 4/9/362/424, some pixels lie as near to two cells.
    #[test]
    fn the_card_draws_like_the_processor() {
        let Some(card) = card() else { return };
        let world = WorldPipeline::new().generate(WorldParams::default());
        let tiles = [(2u8, 0u8, 0u32, 0u32), (4, 3, 2, 2), (0, 6, 0, 25), (2, 9, 98, 196), (1, 10, 440, 440), (4, 9, 362, 424), (2, 14, 3155, 6295), (2, 16, 12620, 25180)];
        let terrain = Terrain::new(&world);
        same_tiles(&CardWorld::new(&card, &world, &terrain), &world, &terrain, &tiles);
    }

    /// The same under the brush, before & after rivers have followed it.
    #[test]
    fn the_card_draws_what_was_changed_by_hand() {
        let Some(card) = card() else { return };
        let mut pipeline = WorldPipeline::new();
        let ahead = Arc::clone(&card);
        pipeline.ready = Some(Box::new(move |parts| ahead.send_ahead(parts)));
        let mut params = WorldParams::default();
        let world = pipeline.generate(params.clone());
        // Around the middle of 2/9/98/196, a land of the world of these tests
        let stroke = |tool, radius_km, amount, east: f64| Stroke { tool, radius_km, hardness: 0.5, amount, biome: (tool == Tool::Biome).then_some(world_core::Biome::Savanna), path: vec![[47.5, 60.0 + east], [47.6, 60.1 + east]] };
        let tools = [(Tool::Raise, 30.0, 900.0), (Tool::Rough, 20.0, 0.8), (Tool::Smooth, 12.0, 0.7), (Tool::Raise, 5.0, -200.0), (Tool::Trees, 15.0, 1.0), (Tool::Grass, 15.0, -1.0), (Tool::Rocks, 15.0, 0.8), (Tool::Snow, 15.0, 0.6), (Tool::Sand, 15.0, 0.9), (Tool::Lake, 8.0, 1.0), (Tool::Biome, 25.0, 0.9)];
        params.edits = tools.iter().zip([0.0, 0.2, 0.1, -0.1, 0.3, -0.3, 0.15, -0.2, 0.4, -0.35, 0.35]).map(|(&(tool, km, amount), east)| stroke(tool, km, amount, east)).collect();
        let at = |level: u8| {
            let (x, y, z) = { let p = Vec3::from_lat_lon(47.5f32.to_radians(), 60f32.to_radians()); (p.x, p.y, p.z) };
            let to = |v: f32| ((v / y + 1.0) * 0.5 * (1u32 << level) as f32) as u32;
            assert!(y > x.abs() && y > z.abs());
            (2u8, level, to(x), to(-z))
        };
        let tiles = [at(6), at(9), at(11), at(14)];
        let late = world.with_edits(params.edits.clone());
        assert!(late.water_is_late());
        // On a card that has already drawn the world as it was: its relief serves again.
        let terrain = Terrain::new(&world);
        let before = CardWorld::new(&card, &world, &terrain);
        tiles.iter().for_each(|&(face, level, x, y)| assert!(before.tile(&world, &terrain, face, level, x, y, RenderLayer::Physical).is_some()));
        let terrain = terrain.again();
        same_tiles(&before.again(&late, &terrain), &late, &terrain, &tiles);
        let settled = pipeline.generate(params);
        let terrain = Terrain::new(&settled);
        same_tiles(&CardWorld::new(&card, &settled, &terrain), &settled, &terrain, &tiles);
    }

    fn card() -> Option<Arc<Card>> {
        match Card::open(CARD_CODE) {
            Ok(card) if !CARD_CODE.is_empty() => Some(Arc::new(card)),
            _ => {
                println!("no graphics card to test");
                None
            }
        }
    }

    fn same_tiles(on_card: &CardWorld, world: &WorldSnapshot, terrain: &Terrain, tiles: &[(u8, u8, u32, u32)]) {
        let own = terrain.again();
        for &(face, level, x, y) in tiles {
            for layer in [RenderLayer::Physical, RenderLayer::Biomes] {
                let theirs = on_card.tile(world, terrain, face, level, x, y, layer).expect("drawn by the card");
                let ours = render_lod_tile_binary(world, &own, face, level, x, y, layer);
                assert_eq!(ours.len(), theirs.len(), "{face}/{level}/{x}/{y}");
                let far = ours.iter().zip(&theirs).filter(|(a, b)| a != b).count() as f64 / ours.len() as f64;
                println!("{face}/{level}/{x}/{y} {layer:?}: {:.4} % of the bytes differ", 100.0 * far);
                assert!(far < 0.01, "{face}/{level}/{x}/{y} {layer:?}: {:.2} % of the bytes differ", 100.0 * far);
            }
        }
    }
}
