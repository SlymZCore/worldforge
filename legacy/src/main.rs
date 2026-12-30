mod model;
mod noise;
mod render;
mod worldgen;

use std::fs;
use std::path::Path;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tiny_http::{Header, Method, Response, Server, StatusCode};

use crate::model::{
    DisplayLayer, MapMarker, MapProjection, PlacedWonder, RenderOptions, SavedProject, WonderKind, WorldDataSheet,
    WorldPalette, WorldParams,
};
use crate::noise::SeededRng;
use crate::render::render_map_png;
use crate::worldgen::WorldGenerator;

struct StudioState {
    params: WorldParams,
    render_opts: RenderOptions,
    generator: WorldGenerator,
    wonders: Vec<PlacedWonder>,
    markers: Vec<MapMarker>,
    sheet: WorldDataSheet,
    cached_png: Vec<u8>,
    next_id: u64,
    seed_seq: u64,
}

impl StudioState {
    fn new() -> Self {
        let params = WorldParams::default();
        let render_opts = RenderOptions::default();
        let mut generator = WorldGenerator::new(params.width, params.height);
        let wonders = Vec::new();
        let markers = Vec::new();
        let sheet = generator.generate(&params, &wonders);
        let cached_png = render_map_png(&generator, &params, &render_opts);

        Self {
            params,
            render_opts,
            generator,
            wonders,
            markers,
            sheet,
            cached_png,
            next_id: 1,
            seed_seq: 1,
        }
    }

    fn rebuild(&mut self, preview_fast: bool) {
        if preview_fast {
            let mut fast_p = self.params.clone();
            fast_p.simulated_hd = false;
            self.sheet = self.generator.generate(&fast_p, &self.wonders);
            self.cached_png = render_map_png(&self.generator, &fast_p, &self.render_opts);
        } else {
            self.sheet = self.generator.generate(&self.params, &self.wonders);
            self.cached_png = render_map_png(&self.generator, &self.params, &self.render_opts);
        }
    }

    fn rerender_only(&mut self) {
        self.cached_png = render_map_png(&self.generator, &self.params, &self.render_opts);
    }

    fn fresh_seed(&mut self) -> String {
        self.seed_seq = self.seed_seq.wrapping_add(1);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(99);
        let mut rng = SeededRng::from_str(&format!("{}_{}", nanos, self.seed_seq));
        format!("{:08X}", (rng.next_u64() & 0xFFFF_FFFF) as u32)
    }

    fn reroll_palette(&mut self) {
        let code = self.fresh_seed();
        let mut rng = SeededRng::from_str(&format!("pal_{}", code));
        let jit = |rng: &mut SeededRng, base: u8, span: f32| -> u8 {
            (base as f32 + (rng.next_f32() - 0.5) * 2.0 * span).clamp(4.0, 252.0) as u8
        };
        let def = WorldPalette::default();
        self.params.palette = WorldPalette {
            shallow_sea: [jit(&mut rng, def.shallow_sea[0], 32.0), jit(&mut rng, def.shallow_sea[1], 40.0), jit(&mut rng, def.shallow_sea[2], 35.0)],
            deep_sea: [jit(&mut rng, def.deep_sea[0], 18.0), jit(&mut rng, def.deep_sea[1], 24.0), jit(&mut rng, def.deep_sea[2], 32.0)],
            beach: [jit(&mut rng, def.beach[0], 24.0), jit(&mut rng, def.beach[1], 24.0), jit(&mut rng, def.beach[2], 28.0)],
            lowland_dry: [jit(&mut rng, def.lowland_dry[0], 36.0), jit(&mut rng, def.lowland_dry[1], 34.0), jit(&mut rng, def.lowland_dry[2], 32.0)],
            lowland_wet: [jit(&mut rng, def.lowland_wet[0], 34.0), jit(&mut rng, def.lowland_wet[1], 38.0), jit(&mut rng, def.lowland_wet[2], 32.0)],
            tropical: [jit(&mut rng, def.tropical[0], 28.0), jit(&mut rng, def.tropical[1], 34.0), jit(&mut rng, def.tropical[2], 30.0)],
            desert: [jit(&mut rng, def.desert[0], 30.0), jit(&mut rng, def.desert[1], 36.0), jit(&mut rng, def.desert[2], 36.0)],
            highland: [jit(&mut rng, def.highland[0], 28.0), jit(&mut rng, def.highland[1], 28.0), jit(&mut rng, def.highland[2], 28.0)],
            rock: [jit(&mut rng, def.rock[0], 26.0), jit(&mut rng, def.rock[1], 26.0), jit(&mut rng, def.rock[2], 26.0)],
            snow: def.snow,
        };
    }

    fn sample_wind_grid(&self) -> Vec<[f32; 4]> {
        // Returns sparse normalized [x, y, u, v] wind vectors for canvas streamline rendering
        let cols = 22usize;
        let rows = 11usize;
        let mut out = Vec::with_capacity(cols * rows);
        let w = self.generator.width;
        let h = self.generator.height;
        for r in 0..rows {
            let ny = (r as f32 + 0.5) / rows as f32;
            let py = ((ny * h as f32) as usize).min(h - 1);
            for c in 0..cols {
                let nx = (c as f32 + 0.5) / cols as f32;
                let px = ((nx * w as f32) as usize).min(w - 1);
                let idx = py * w + px;
                out.push([nx, ny, self.generator.wind_u[idx], self.generator.wind_v[idx]]);
            }
        }
        out
    }
}

#[derive(Serialize)]
struct StateResponse<'a> {
    params: &'a WorldParams,
    render_opts: &'a RenderOptions,
    wonders: &'a [PlacedWonder],
    markers: &'a [MapMarker],
    sheet: &'a WorldDataSheet,
    wind_vectors: Vec<[f32; 4]>,
}

#[derive(Deserialize)]
struct GenerateReq {
    params: Option<WorldParams>,
    archetype: Option<String>,
    random_seed: Option<bool>,
    reroll_colors: Option<bool>,
    reset_edits: Option<bool>,
    preview_fast: Option<bool>,
}

#[derive(Deserialize)]
struct RenderOptsReq {
    layer: String,
    layer_opacity: f32,
    projection: String,
    hillshade: bool,
    graticule: bool,
    coast_outline: bool,
    contours: bool,
    show_plates_overlay: bool,
}

#[derive(Deserialize)]
struct StrokeReq {
    kind: String, // "sculpt" | "fantasy"
    mode: Option<String>,
    region_code: Option<u8>,
    radius: f32,
    strength: Option<f32>,
    hardness: Option<f32>,
    points: Vec<[f32; 2]>,
    push_undo: bool,
    preview_fast: bool,
}

#[derive(Deserialize)]
struct AddWonderReq {
    kind: String,
    x: f32,
    y: f32,
    radius: f32,
    intensity: f32,
}

#[derive(Deserialize)]
struct IdReq {
    id: u64,
}

#[derive(Deserialize)]
struct AddMarkerReq {
    name: String,
    category: String,
    x: f32,
    y: f32,
}

fn json_header() -> Header {
    Header::from_bytes(&b"Content-Type"[..], &b"application/json; charset=utf-8"[..]).unwrap()
}

fn no_cache_header() -> Header {
    Header::from_bytes(&b"Cache-Control"[..], &b"no-store, max-age=0"[..]).unwrap()
}

fn serve_static_file(rel: &str, content_type: &str) -> Response<std::io::Cursor<Vec<u8>>> {
    let bytes = fs::read(Path::new("static").join(rel)).unwrap_or_else(|_| b"Not found".to_vec());
    Response::from_data(bytes)
        .with_header(Header::from_bytes(&b"Content-Type"[..], content_type.as_bytes()).unwrap())
        .with_header(no_cache_header())
}

fn read_body(req: &mut tiny_http::Request) -> String {
    let mut buf = String::new();
    let _ = req.as_reader().read_to_string(&mut buf);
    buf
}

fn parse_query_param(url: &str, key: &str) -> Option<String> {
    let q = url.split_once('?')?.1;
    for pair in q.split('&') {
        let (k, v) = pair.split_once('=')?;
        if k == key {
            return Some(v.to_string());
        }
    }
    None
}

fn main() {
    // Support `--self-test` headless verification mode
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--self-test") {
        let st = StudioState::new();
        if let Some(idx) = args.iter().position(|a| a == "--out") {
            if let Some(p) = args.get(idx + 1) {
                fs::write(p, &st.cached_png).expect("Failed to write test PNG");
            }
        }
        println!(
            "SELF_TEST_OK code={} continents={} land={:.1}% peak={}m elapsed={}ms",
            st.sheet.world_code,
            st.sheet.continent_count,
            st.sheet.land_pct,
            st.sheet.highest_peak_m,
            st.sheet.elapsed_ms
        );
        return;
    }

    let port = std::env::var("PORT").unwrap_or_else(|_| "8787".to_string());
    let bind_addr = format!("127.0.0.1:{}", port);
    let server = Server::http(&bind_addr).expect("Impossible de démarrer le serveur Rust sur 127.0.0.1:8787");
    println!("AethelForge Studio (Moteur Rust Multi-Coeurs Rayon) actif sur http://{}", bind_addr);

    let studio = Mutex::new(StudioState::new());

    for mut req in server.incoming_requests() {
        let url = req.url().to_string();
        let path = url.split('?').next().unwrap_or("/");
        let method = req.method().clone();

        match (method, path) {
            (Method::Get, "/") | (Method::Get, "/index.html") => {
                let _ = req.respond(serve_static_file("index.html", "text/html; charset=utf-8"));
            }
            (Method::Get, "/style.css") => {
                let _ = req.respond(serve_static_file("style.css", "text/css; charset=utf-8"));
            }
            (Method::Get, "/app.js") => {
                let _ = req.respond(serve_static_file("app.js", "application/javascript; charset=utf-8"));
            }
            (Method::Get, "/api/map.png") => {
                let png = {
                    let st = studio.lock().unwrap();
                    st.cached_png.clone()
                };
                let resp = Response::from_data(png)
                    .with_header(Header::from_bytes(&b"Content-Type"[..], &b"image/png"[..]).unwrap())
                    .with_header(no_cache_header());
                let _ = req.respond(resp);
            }
            (Method::Get, "/api/state") => {
                let json = {
                    let st = studio.lock().unwrap();
                    let payload = StateResponse {
                        params: &st.params,
                        render_opts: &st.render_opts,
                        wonders: &st.wonders,
                        markers: &st.markers,
                        sheet: &st.sheet,
                        wind_vectors: st.sample_wind_grid(),
                    };
                    serde_json::to_string(&payload).unwrap()
                };
                let _ = req.respond(Response::from_string(json).with_header(json_header()).with_header(no_cache_header()));
            }
            (Method::Get, "/api/probe") => {
                let nx: f32 = parse_query_param(&url, "x").and_then(|s| s.parse().ok()).unwrap_or(0.5);
                let ny: f32 = parse_query_param(&url, "y").and_then(|s| s.parse().ok()).unwrap_or(0.5);
                let json = {
                    let st = studio.lock().unwrap();
                    serde_json::to_string(&st.generator.probe_at(nx, ny)).unwrap()
                };
                let _ = req.respond(Response::from_string(json).with_header(json_header()).with_header(no_cache_header()));
            }
            (Method::Post, "/api/generate") => {
                let body = read_body(&mut req);
                let json = {
                    let mut st = studio.lock().unwrap();
                    if let Ok(greq) = serde_json::from_str::<GenerateReq>(&body) {
                        if let Some(p) = greq.params {
                            st.params = p;
                        }
                        if greq.reset_edits.unwrap_or(false) {
                            st.generator.clear_sculpt();
                            st.generator.clear_fantasy_regions();
                            st.wonders.clear();
                            st.markers.clear();
                        }
                        if greq.random_seed.unwrap_or(false) {
                            st.params.seed = st.fresh_seed();
                        }
                        if let Some(arch) = greq.archetype {
                            st.params.apply_archetype(&arch);
                        }
                        if greq.reroll_colors.unwrap_or(false) {
                            st.reroll_palette();
                        }
                        st.rebuild(greq.preview_fast.unwrap_or(false));
                    }
                    let payload = StateResponse {
                        params: &st.params,
                        render_opts: &st.render_opts,
                        wonders: &st.wonders,
                        markers: &st.markers,
                        sheet: &st.sheet,
                        wind_vectors: st.sample_wind_grid(),
                    };
                    serde_json::to_string(&payload).unwrap()
                };
                let _ = req.respond(Response::from_string(json).with_header(json_header()));
            }
            (Method::Post, "/api/render_opts") => {
                let body = read_body(&mut req);
                let json = {
                    let mut st = studio.lock().unwrap();
                    if let Ok(ro) = serde_json::from_str::<RenderOptsReq>(&body) {
                        st.render_opts = RenderOptions {
                            layer: DisplayLayer::from_str(&ro.layer),
                            layer_opacity: ro.layer_opacity,
                            projection: if ro.projection == "mercator" {
                                MapProjection::Mercator
                            } else {
                                MapProjection::Equirectangular
                            },
                            hillshade: ro.hillshade,
                            graticule: ro.graticule,
                            coast_outline: ro.coast_outline,
                            contours: ro.contours,
                            show_plates_overlay: ro.show_plates_overlay,
                        };
                        st.rerender_only();
                    }
                    serde_json::to_string(&st.sheet).unwrap()
                };
                let _ = req.respond(Response::from_string(json).with_header(json_header()));
            }
            (Method::Post, "/api/stroke") => {
                let body = read_body(&mut req);
                let json = {
                    let mut st = studio.lock().unwrap();
                    if let Ok(sreq) = serde_json::from_str::<StrokeReq>(&body) {
                        if sreq.push_undo {
                            st.generator.push_undo();
                        }
                        let pts: Vec<(f32, f32)> = sreq.points.into_iter().map(|p| (p[0], p[1])).collect();
                        if sreq.kind == "fantasy" {
                            st.generator
                                .apply_fantasy_stroke(&pts, sreq.radius, sreq.region_code.unwrap_or(0));
                        } else {
                            st.generator.apply_sculpt_stroke(
                                &pts,
                                sreq.radius,
                                sreq.strength.unwrap_or(0.65),
                                sreq.hardness.unwrap_or(0.5),
                                sreq.mode.as_deref().unwrap_or("land"),
                            );
                        }
                        st.rebuild(sreq.preview_fast);
                    }
                    let payload = StateResponse {
                        params: &st.params,
                        render_opts: &st.render_opts,
                        wonders: &st.wonders,
                        markers: &st.markers,
                        sheet: &st.sheet,
                        wind_vectors: st.sample_wind_grid(),
                    };
                    serde_json::to_string(&payload).unwrap()
                };
                let _ = req.respond(Response::from_string(json).with_header(json_header()));
            }
            (Method::Post, "/api/undo") => {
                let json = {
                    let mut st = studio.lock().unwrap();
                    if st.generator.undo() {
                        st.rebuild(false);
                    }
                    let payload = StateResponse {
                        params: &st.params,
                        render_opts: &st.render_opts,
                        wonders: &st.wonders,
                        markers: &st.markers,
                        sheet: &st.sheet,
                        wind_vectors: st.sample_wind_grid(),
                    };
                    serde_json::to_string(&payload).unwrap()
                };
                let _ = req.respond(Response::from_string(json).with_header(json_header()));
            }
            (Method::Post, "/api/clear_sculpt") => {
                let json = {
                    let mut st = studio.lock().unwrap();
                    st.generator.clear_sculpt();
                    st.rebuild(false);
                    serde_json::to_string(&st.sheet).unwrap()
                };
                let _ = req.respond(Response::from_string(json).with_header(json_header()));
            }
            (Method::Post, "/api/clear_regions") => {
                let json = {
                    let mut st = studio.lock().unwrap();
                    st.generator.clear_fantasy_regions();
                    st.rebuild(false);
                    serde_json::to_string(&st.sheet).unwrap()
                };
                let _ = req.respond(Response::from_string(json).with_header(json_header()));
            }
            (Method::Post, "/api/wonder") => {
                let body = read_body(&mut req);
                let json = {
                    let mut st = studio.lock().unwrap();
                    if let Ok(wreq) = serde_json::from_str::<AddWonderReq>(&body) {
                        let id = st.next_id;
                        st.next_id += 1;
                        st.wonders.push(PlacedWonder {
                            id,
                            kind: WonderKind::from_str(&wreq.kind),
                            x: wreq.x,
                            y: wreq.y,
                            radius: wreq.radius,
                            intensity: wreq.intensity,
                            enabled: true,
                        });
                        st.rebuild(false);
                    }
                    let payload = StateResponse {
                        params: &st.params,
                        render_opts: &st.render_opts,
                        wonders: &st.wonders,
                        markers: &st.markers,
                        sheet: &st.sheet,
                        wind_vectors: st.sample_wind_grid(),
                    };
                    serde_json::to_string(&payload).unwrap()
                };
                let _ = req.respond(Response::from_string(json).with_header(json_header()));
            }
            (Method::Post, "/api/wonder/delete") => {
                let body = read_body(&mut req);
                let json = {
                    let mut st = studio.lock().unwrap();
                    if let Ok(ireq) = serde_json::from_str::<IdReq>(&body) {
                        st.wonders.retain(|w| w.id != ireq.id);
                        st.rebuild(false);
                    }
                    let payload = StateResponse {
                        params: &st.params,
                        render_opts: &st.render_opts,
                        wonders: &st.wonders,
                        markers: &st.markers,
                        sheet: &st.sheet,
                        wind_vectors: st.sample_wind_grid(),
                    };
                    serde_json::to_string(&payload).unwrap()
                };
                let _ = req.respond(Response::from_string(json).with_header(json_header()));
            }
            (Method::Post, "/api/marker") => {
                let body = read_body(&mut req);
                let json = {
                    let mut st = studio.lock().unwrap();
                    if let Ok(mreq) = serde_json::from_str::<AddMarkerReq>(&body) {
                        let id = st.next_id;
                        st.next_id += 1;
                        st.markers.push(MapMarker {
                            id,
                            name: mreq.name,
                            category: mreq.category,
                            x: mreq.x,
                            y: mreq.y,
                        });
                    }
                    serde_json::to_string(&st.markers).unwrap()
                };
                let _ = req.respond(Response::from_string(json).with_header(json_header()));
            }
            (Method::Post, "/api/marker/delete") => {
                let body = read_body(&mut req);
                let json = {
                    let mut st = studio.lock().unwrap();
                    if let Ok(ireq) = serde_json::from_str::<IdReq>(&body) {
                        st.markers.retain(|m| m.id != ireq.id);
                    }
                    serde_json::to_string(&st.markers).unwrap()
                };
                let _ = req.respond(Response::from_string(json).with_header(json_header()));
            }
            (Method::Get, "/api/export_png") => {
                let req_w: usize = parse_query_param(&url, "width")
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(2048)
                    .clamp(512, 4096);
                let (png, filename) = {
                    let st = studio.lock().unwrap();
                    if req_w == st.generator.width {
                        (st.cached_png.clone(), format!("{}.png", st.sheet.world_code))
                    } else {
                        let mut hi_params = st.params.clone();
                        hi_params.width = req_w;
                        hi_params.height = req_w / 2;
                        let mut hi_gen = st.generator.clone_for_export(hi_params.width, hi_params.height);
                        let _ = hi_gen.generate(&hi_params, &st.wonders);
                        let bytes = render_map_png(&hi_gen, &hi_params, &st.render_opts);
                        (bytes, format!("{}-{}px.png", st.sheet.world_code, req_w))
                    }
                };
                let disp = format!("attachment; filename=\"{}\"", filename);
                let resp = Response::from_data(png)
                    .with_header(Header::from_bytes(&b"Content-Type"[..], &b"image/png"[..]).unwrap())
                    .with_header(Header::from_bytes(&b"Content-Disposition"[..], disp.as_bytes()).unwrap());
                let _ = req.respond(resp);
            }
            (Method::Get, "/api/project.json") => {
                let (json, filename) = {
                    let st = studio.lock().unwrap();
                    let mut sculpt_sparse = Vec::new();
                    let mut region_sparse = Vec::new();
                    for i in 0..st.generator.user_sculpt.len() {
                        if st.generator.user_sculpt[i].abs() > 0.003 {
                            sculpt_sparse.push((i, st.generator.user_sculpt[i]));
                        }
                        if st.generator.fantasy_region_mask[i] > 0 {
                            region_sparse.push((
                                i,
                                st.generator.fantasy_region_mask[i],
                                st.generator.fantasy_region_strength[i],
                            ));
                        }
                    }
                    let proj = SavedProject {
                        width: st.generator.width,
                        height: st.generator.height,
                        params: st.params.clone(),
                        wonders: st.wonders.clone(),
                        markers: st.markers.clone(),
                        sculpt_sparse,
                        region_sparse,
                    };
                    (
                        serde_json::to_string_pretty(&proj).unwrap(),
                        format!("{}.json", st.sheet.world_code),
                    )
                };
                let disp = format!("attachment; filename=\"{}\"", filename);
                let resp = Response::from_string(json)
                    .with_header(json_header())
                    .with_header(Header::from_bytes(&b"Content-Disposition"[..], disp.as_bytes()).unwrap());
                let _ = req.respond(resp);
            }
            (Method::Post, "/api/project.json") => {
                let body = read_body(&mut req);
                let json = {
                    let mut st = studio.lock().unwrap();
                    if let Ok(proj) = serde_json::from_str::<SavedProject>(&body) {
                        st.params = proj.params;
                        let (pw, ph) = (st.params.width, st.params.height);
                        st.generator.resize(pw, ph);
                        st.generator.clear_sculpt();
                        st.generator.clear_fantasy_regions();
                        if proj.width == st.generator.width && proj.height == st.generator.height {
                            for (idx, val) in proj.sculpt_sparse {
                                if idx < st.generator.user_sculpt.len() {
                                    st.generator.user_sculpt[idx] = val;
                                }
                            }
                            for (idx, code, str_val) in proj.region_sparse {
                                if idx < st.generator.fantasy_region_mask.len() {
                                    st.generator.fantasy_region_mask[idx] = code;
                                    st.generator.fantasy_region_strength[idx] = str_val;
                                }
                            }
                        }
                        st.wonders = proj.wonders;
                        st.markers = proj.markers;
                        st.rebuild(false);
                    }
                    let payload = StateResponse {
                        params: &st.params,
                        render_opts: &st.render_opts,
                        wonders: &st.wonders,
                        markers: &st.markers,
                        sheet: &st.sheet,
                        wind_vectors: st.sample_wind_grid(),
                    };
                    serde_json::to_string(&payload).unwrap()
                };
                let _ = req.respond(Response::from_string(json).with_header(json_header()));
            }
            _ => {
                let _ = req.respond(Response::from_string("404").with_status_code(StatusCode(404)));
            }
        }
    }
}
