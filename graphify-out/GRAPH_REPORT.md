# Graph Report - map generator  (2026-12-30)

## Corpus Check
- 88 files · ~274,487 words
- Verdict: corpus is large enough that graph structure adds value.
- Unclassified: 5 file(s) not represented in the graph (top: .bat 2, .toml 1, (none) 1)

## Summary
- 2354 nodes · 6245 edges · 100 communities (84 shown, 16 thin omitted)
- Extraction: 92% EXTRACTED · 8% INFERRED · 0% AMBIGUOUS · INFERRED: 511 edges (avg confidence: 0.83)
- Token cost: 0 input · 0 output

## Graph Freshness
- Built from commit: `7868de3f`
- Run `git rev-parse HEAD` and compare to check if the graph is stale.
- Run `graphify update .` after code changes (no API cost).

## Community Hubs (Navigation)
- Noise3D
- volcanism.rs
- RenderLayer
- rock.rs
- drawn_elevation
- terrain.rs
- rivers.rs
- streams.rs
- flora.rs
- Kind
- static/app.js
- mouths.rs
- RiverNetwork
- Plant
- erosion.rs
- lod.rs
- hashmap
- stratigraphy.rs
- Surface
- CoverGrid
- .build
- trees.js
- params.rs
- worldgen.rs
- SphereMesh
- open
- woods.rs
- sketch.js
- legacy/static/app.js
- pixel_dir
- pipeline.rs
- legacy/src/main.rs
- section.rs
- noise_simd.rs
- palette.rs
- flat_map.rs
- WorldGenerator
- ocean.rs
- window.rs
- world-core/src/lib.rs
- geology.js
- WorldParams
- buildFreeCamera
- generateWorld
- SphereMesh
- gpu.rs
- DisplayLayer
- FantasyRegion
- SeededRng
- renderLoop
- world-app/src/main.rs
- pumpTileQueue
- assets.rs
- materials.js
- kernel.c
- world-app
- Suite
- CLAUDE.md
- aethelforge
- start
- Terrain
- K
- light.rs
- world-sim/src/surface.rs
- kernel.rs
- build.rs
- terrain_card.rs
- strata.rs
- smoothstep
- color_for_sample
- Opening
- Key
- drawWhole
- lerp_rgb
- Eroded
- Cover
- reload.rs
- erode
- generateWorld
- evaluate_point_fast
- isoSphere
- visit
- Vec3
- MODELS
- Exposure
- Spray
- displace.js
- render.js
- water.js
- clouds.js
- air.js
- occlusion.js
- shadows.js
- smoothstep
- RockFamily
- pools.rs
- HeapNode

## God Nodes (most connected - your core abstractions)
1. `Vec3` - 230 edges
2. `SphereMesh` - 116 edges
3. `smoothstep()` - 112 edges
4. `Noise3D` - 90 edges
5. `WorldSnapshot` - 88 edges
6. `Terrain` - 58 edges
7. `WorldParams` - 54 edges
8. `Kind` - 51 edges
9. `RiverNetwork` - 48 edges
10. `SampledPoint` - 47 edges

## Surprising Connections (you probably didn't know these)
- `the_card_draws_like_the_processor()` --calls--> `render_lod_tile_binary()`  [INFERRED]
  crates/world-app/src/main.rs → crates/world-render/src/lod.rs
- `fire()` --calls--> `smoothstep()`  [INFERRED]
  crates/world-render/src/woods.rs → crates/world-core/src/math.rs
- `rivers_never_come_back_from_the_sea()` --references--> `ground`  [INFERRED]
  crates/world-sim/src/rivers.rs → crates/world-render/src/kernel.rs
- `answer_waiting()` --calls--> `header()`  [INFERRED]
  crates/world-app/src/window.rs → crates/world-app/src/main.rs
- `handle_request()` --calls--> `columns()`  [INFERRED]
  crates/world-app/src/main.rs → crates/world-core/src/stratigraphy.rs

## Import Cycles
- 1-file cycle: `crates/world-render/src/kernel.rs -> crates/world-render/src/kernel.rs`
- 2-file cycle: `crates/world-sim/src/pipeline.rs -> crates/world-sim/src/rivers.rs -> crates/world-sim/src/pipeline.rs`
- 2-file cycle: `crates/world-sim/src/pipeline.rs -> crates/world-sim/src/surface.rs -> crates/world-sim/src/pipeline.rs`
- 2-file cycle: `crates/world-app/src/reload.rs -> crates/world-app/src/window.rs -> crates/world-app/src/reload.rs`
- 2-file cycle: `crates/world-render/src/flora.rs -> crates/world-render/src/lod.rs -> crates/world-render/src/flora.rs`
- 2-file cycle: `crates/world-render/src/light.rs -> crates/world-render/src/terrain.rs -> crates/world-render/src/light.rs`
- 2-file cycle: `crates/world-render/src/light.rs -> crates/world-render/src/lod.rs -> crates/world-render/src/light.rs`
- 2-file cycle: `crates/world-sim/src/rivers.rs -> crates/world-sim/src/streams.rs -> crates/world-sim/src/rivers.rs`
- 2-file cycle: `crates/world-render/src/lod.rs -> crates/world-render/src/terrain.rs -> crates/world-render/src/lod.rs`
- 2-file cycle: `crates/world-render/src/lod.rs -> crates/world-render/src/mantle.rs -> crates/world-render/src/lod.rs`
- 2-file cycle: `crates/world-render/src/lod.rs -> crates/world-render/src/woods.rs -> crates/world-render/src/lod.rs`
- 2-file cycle: `crates/world-render/src/lod.rs -> crates/world-render/src/section.rs -> crates/world-render/src/lod.rs`
- 2-file cycle: `crates/world-render/src/lod.rs -> crates/world-render/src/satellite.rs -> crates/world-render/src/lod.rs`
- 2-file cycle: `crates/world-sim/src/drawing.rs -> crates/world-sim/src/tectonics.rs -> crates/world-sim/src/drawing.rs`
- 2-file cycle: `crates/world-sim/src/faults.rs -> crates/world-sim/src/pipeline.rs -> crates/world-sim/src/faults.rs`
- 2-file cycle: `crates/world-sim/src/geology.rs -> crates/world-sim/src/pipeline.rs -> crates/world-sim/src/geology.rs`
- 2-file cycle: `crates/world-sim/src/lakes.rs -> crates/world-sim/src/pipeline.rs -> crates/world-sim/src/lakes.rs`
- 2-file cycle: `crates/world-sim/src/mouths.rs -> crates/world-sim/src/pools.rs -> crates/world-sim/src/mouths.rs`
- 2-file cycle: `crates/world-core/src/lib.rs -> crates/world-core/src/surface.rs -> crates/world-core/src/lib.rs`
- 2-file cycle: `crates/world-core/src/lib.rs -> crates/world-core/src/sketch.rs -> crates/world-core/src/lib.rs`

## Communities (100 total, 16 thin omitted)

### Community 0 - "Noise3D"
Cohesion: 0.10
Nodes (8): fine_noise_matches_the_plain_formula(), LANES, Noise3D, PERM_LEN, simd_noise_matches_the_scalar_code(), wrap(), bend(), bend_and()

### Community 1 - "volcanism.rs"
Cohesion: 0.06
Nodes (43): hash01(), beside_rivers(), CONCAVITY, CONE_SLOPE, cones(), Flow, most_volcanoes_are_modest_and_a_few_are_giants(), turned() (+35 more)

### Community 2 - "RenderLayer"
Cohesion: 0.08
Nodes (23): compute_vertex_colors(), compute_vertex_heights(), RenderLayer, Biomes, Cryosphere, Currents, Elevation, Erosion (+15 more)

### Community 3 - "rock.rs"
Cohesion: 0.18
Nodes (15): bed_at(), blends_match_the_beds_they_cover(), build_pile(), card_tables(), COVER_M, deep_rock(), every_rock_of_the_crust_is_found_somewhere(), rocks! (+7 more)

### Community 4 - "drawn_elevation"
Cohesion: 0.24
Nodes (8): beaches_line_some_shores_and_bear_no_tree(), CoarseFlags, drawn_elevation(), evaluate_coarse_node(), rivers_flow_into_the_drawn_sea(), rivers_know_the_drawn_coast(), wander(), bend_m()

### Community 5 - "terrain.rs"
Cohesion: 0.05
Nodes (38): corner_neighbor(), CREEP, DRIFT, FACE, FACE_REACH, FACES_FROM, FINE_TALUS, FIRST_STEPS (+30 more)

### Community 6 - "rivers.rs"
Cohesion: 0.03
Nodes (68): evaporation_capacity_mm(), BROOK_BITE_M, BROOK_NYQUIST, BROOK_PIXEL, brought(), CALM_WIDTHS, CELL_ORDER, COURSE_NYQUIST (+60 more)

### Community 7 - "streams.rs"
Cohesion: 0.09
Nodes (31): calm_rad(), APART, away(), between(), bin(), BINS, cross(), crosses() (+23 more)

### Community 8 - "flora.rs"
Cohesion: 0.12
Nodes (26): blade(), climate_colors(), colors_change_little_by_little_with_the_climate(), Dice, draw(), draw_tree(), Flora, flora_of() (+18 more)

### Community 9 - "Kind"
Cohesion: 0.05
Nodes (41): Kind, Acacia, Bamboo, Baobab, Beech, Birch, Block, Boulder (+33 more)

### Community 10 - "static/app.js"
Cohesion: 0.06
Nodes (37): axisBuf, axisLoc, axisProgram, axisVao, beds, btnDownloadFlat, canvas, compileShader() (+29 more)

### Community 11 - "mouths.rs"
Cohesion: 0.09
Nodes (26): angle_of(), away(), BITE_FREQ, BITE_STEP, BITES, bites_m(), Coast, cove_m() (+18 more)

### Community 12 - "RiverNetwork"
Cohesion: 0.08
Nodes (23): beds_do_not_depend_on_the_zoom(), beyond(), Bounds, brooks_do_not_run_beside_the_river_they_join(), brooks_run_on_the_drawn_ground(), deltas_and_fjords_are_drawn_at_the_shore(), drawn_at(), dry_plains_have_no_furrows() (+15 more)

### Community 13 - "Plant"
Cohesion: 0.29
Nodes (6): clamp01(), columns(), mix(), mix3(), Plant, smoothCourse()

### Community 14 - "erosion.rs"
Cohesion: 0.05
Nodes (70): ClimateState, ErosionTraces, precipitation_mm(), YearCycle, .EVEN, .PHASES, accumulate(), crumble_slopes() (+62 more)

### Community 15 - "lod.rs"
Cohesion: 0.05
Nodes (39): bench_lod_tiles_default_world(), blend_cells(), bspline_weights(), Canvas, Coast, cube_to_sphere(), cube_to_sphere_f64(), cut_cliff() (+31 more)

### Community 17 - "stratigraphy.rs"
Cohesion: 0.09
Nodes (32): Rng64, splitmix64(), Bed, beds_of_a_pile_are_not_all_alike(), beds_range_from_centimeters_to_tens_of_meters(), bell(), CELL_M, CELLS (+24 more)

### Community 18 - "Surface"
Cohesion: 0.15
Nodes (15): corals_need_warm_clear_shallow_water(), DAYS_PER_MONTH, HOLDRIDGE_PET_MM, classes!, MELT_MM_PER_DEGREE_DAY, real_places_get_their_climate_and_biome(), reef_light(), reef_suitability() (+7 more)

### Community 19 - "CoverGrid"
Cohesion: 0.42
Nodes (3): CoverGrid, Node, Spot

### Community 20 - ".build"
Cohesion: 0.11
Nodes (24): WaterBalance, bend_at(), Channel, confluences(), cuts(), end_at_the_shore(), gathered(), grade_beds() (+16 more)

### Community 21 - "trees.js"
Cohesion: 0.06
Nodes (31): albumFinish(), BARK_PAINTER(), barkPainters, BARKS, compile(), compiling, FOLIAGE, grassProgram (+23 more)

### Community 22 - "params.rs"
Cohesion: 0.06
Nodes (23): AtmosphereParams, ClimateParams, default_coupling_passes(), default_drift_myr(), default_hotspot_count(), default_supercontinent_cycle(), ErosionParams, hash_f32() (+15 more)

### Community 23 - "worldgen.rs"
Cohesion: 0.12
Nodes (17): StateResponse, BIOME_NAMES, CellProbe, MapMarker, PlacedWonder, PlateSummary, SavedProject, WonderKind (+9 more)

### Community 24 - "SphereMesh"
Cohesion: 0.19
Nodes (21): PresetInfo, WorldParams, AtmoOceanState, ElevationState, carry_sea_heat(), evaporating_sea_c(), gather(), Inflow (+13 more)

### Community 25 - "open"
Cohesion: 0.24
Nodes (8): Browser, GetSystemMetrics(), in_use(), installed_browsers(), open(), profile_of(), screen_size(), wait_window_closed()

### Community 26 - "woods.rs"
Cohesion: 0.12
Nodes (16): BROAD, EARTH_M, EVENTS, FINEST_M, fire(), forests_are_a_mosaic_of_ages(), HOLLOW_M, MARGIN (+8 more)

### Community 27 - "sketch.js"
Cohesion: 0.11
Nodes (34): brushRadius(), brushTo(), closeSketch(), decodeZones(), discHalfWidth(), drawSketchOverlay(), encodeZones(), endStroke() (+26 more)

### Community 28 - "legacy/static/app.js"
Cohesion: 0.16
Nodes (24): applyStatePayload(), applyTransform(), collectParamsFromUI(), drawOverlays(), eraName(), fitViewport(), flushStrokeBatch(), fmtNum() (+16 more)

### Community 29 - "pixel_dir"
Cohesion: 0.25
Nodes (22): blend_nodes(), brooks_of_low_country_have_no_canyons(), brooks_of_mountains_have_no_trench_of_their_own(), brooks_run_down_the_bottom_of_valleys(), CoarseGrid, CoarseNode, cut_cliffs(), drawn_rivers_never_climb() (+14 more)

### Community 30 - "pipeline.rs"
Cohesion: 0.12
Nodes (26): FaultMap, faults_are_narrow_continuous_and_deep(), GROOVE, Kind, RIDGE, RIFT, Segment, SMOOTHING (+18 more)

### Community 31 - "legacy/src/main.rs"
Cohesion: 0.12
Nodes (13): AddMarkerReq, AddWonderReq, IdReq, json_header(), main(), no_cache_header(), parse_query_param(), read_body() (+5 more)

### Community 32 - "section.rs"
Cohesion: 0.27
Nodes (9): AIR, crust_lies_over_the_mantle_and_the_core(), shell(), SHELL_KM, Slice, slice(), Under, under() (+1 more)

### Community 33 - "noise_simd.rs"
Cohesion: 0.28
Nodes (17): Corners, corners(), fade(), gather(), grad(), lattice8(), lerp(), low_byte() (+9 more)

### Community 34 - "palette.rs"
Cohesion: 0.09
Nodes (26): Permafrost, ALLUVIAL_COLOR, BARE_GROUND_COLOR, biome_color(), classes_of_a_legend_can_be_told_apart(), cryosphere_color(), DELTA_COLOR, DELTA_MAP_COLOR (+18 more)

### Community 35 - "flat_map.rs"
Cohesion: 0.13
Nodes (17): blend_pixel(), draw_flat_arrows(), draw_line(), inverse_project(), layers_show_plain_areas(), Projection, Equirectangular, Mollweide (+9 more)

### Community 37 - "ocean.rs"
Cohesion: 0.13
Nodes (19): AIR_RESTORING, BOUNDARY_WIDTH_M, circulation_stays_stable_on_extreme_planets(), cold_foggy_coasts_are_dry(), EDDY_MIXING, FREEZING_C, GYRE_DEPTH_M, GYRE_SWEEPS (+11 more)

### Community 38 - "window.rs"
Cohesion: 0.10
Nodes (22): attach_console(), AttachConsole(), CreateFileW(), DEFAULT_PORT, GetFileType(), GetStdHandle(), Handle, has_stderr() (+14 more)

### Community 39 - "world-core/src/lib.rs"
Cohesion: 0.06
Nodes (31): missing(), wf_missing(), SUITES, BoundaryType, Collision, ContinentalRift, MidOceanRidge, None (+23 more)

### Community 40 - "geology.js"
Cohesion: 0.17
Nodes (17): cutaway, cutGrid, cutProgram, drawCutaway(), drawnHeight(), formatDepth(), hardnessLabel(), inCut() (+9 more)

### Community 42 - "WorldParams"
Cohesion: 0.19
Nodes (14): GenerateReq, MapProjection, Equirectangular, Mercator, RenderOptions, WorldPalette, WorldParams, blend_rgb() (+6 more)

### Community 43 - "buildFreeCamera"
Cohesion: 0.29
Nodes (8): axialTilt(), buildFreeCamera(), drawAxis(), highestTilt(), sampleSurfaceDisp(), sphereToCube(), sunDirection(), v3Cross()

### Community 44 - "generateWorld"
Cohesion: 0.15
Nodes (16): adoptWorld(), fetchFlowField(), fetchFlowFields(), followWorld(), formatRadius(), formatSeason(), init(), makeWorld() (+8 more)

### Community 45 - "SphereMesh"
Cohesion: 0.05
Nodes (59): WorldSeed, SphereMesh, crust_share(), flood_levels(), hollows_out_of_reach_of_the_sea_stay_dry(), hops_from(), inland_seas_are_exceptions(), lay_out() (+51 more)

### Community 46 - "gpu.rs"
Cohesion: 0.06
Nodes (38): Arena, BASE, Bench, BENCHES, Block, bytes_of(), Card, CardWorld (+30 more)

### Community 47 - "DisplayLayer"
Cohesion: 0.18
Nodes (10): DisplayLayer, BiomesAndFantasy, FantasyParchment, HeightmapGrayscale, PrecipitationWinds, ReliefHypsometric, Satellite, TectonicPlates (+2 more)

### Community 48 - "FantasyRegion"
Cohesion: 0.18
Nodes (10): FantasyRegion, BlessedPlains, CrystalDesert, CursedSwamp, DeadLands, EnchantedForest, Erase, EternalFrost (+2 more)

### Community 49 - "SeededRng"
Cohesion: 0.21
Nodes (3): GRAD2, SeededRng, Simplex2D

### Community 50 - "renderLoop"
Cohesion: 0.14
Nodes (20): cubeToSphere(), drawnSteepness(), drawSight(), getReliefExag(), groundAtClientPos(), loadBeds(), mat4Mul(), mat4Perspective() (+12 more)

### Community 51 - "world-app/src/main.rs"
Cohesion: 0.06
Nodes (32): a_panic_only_concerns_its_request(), App, CARD_CODE, CoralResponse, GroundResponse, handle_request(), header(), layer_to_u8() (+24 more)

### Community 52 - "pumpTileQueue"
Cohesion: 0.25
Nodes (8): abortStaleFetches(), buildReliefAttributes(), evictOldTiles(), kindTexture(), pumpTileQueue(), stitchedHeights(), stitchTiles(), updateTiles()

### Community 53 - "assets.rs"
Cohesion: 0.22
Nodes (3): EMBEDDED, has(), embedded!

### Community 54 - "materials.js"
Cohesion: 0.25
Nodes (5): LARGE_LAYERS, MATERIALS, PLAIN, ROCK_TEXTURES, ROUGHNESS

### Community 55 - "kernel.c"
Cohesion: 0.14
Nodes (29): atn(), bitsd(), dbits(), explike(), fl(), fma_(), loglike(), sc() (+21 more)

### Community 56 - "world-app"
Cohesion: 0.70
Nodes (5): world-app, world-core, world-kernel, world-render, world-sim

### Community 57 - "Suite"
Cohesion: 0.10
Nodes (17): Suite, .ALL, Batholith, CarbonatePlatform, ChalkBasin, CoalBasin, EvaporiteBasin, FloodBasalt (+9 more)

### Community 61 - "start"
Cohesion: 0.28
Nodes (7): answer_waiting(), is_worldforge(), listen(), live_with_window(), rebind(), start(), url()

### Community 62 - "Terrain"
Cohesion: 0.13
Nodes (22): AppState, GroundJob, PointsJob, dense_ground(), ground_before_rills(), ground_parts(), land_around(), Noises (+14 more)

### Community 63 - "K"
Cohesion: 0.09
Nodes (23): K, beds, cliffs, dense, falls, ground, grow, heights (+15 more)

### Community 64 - "light.rs"
Cohesion: 0.09
Nodes (21): AROUND, AROUND_IT, AROUND_SKY, axes(), BYTES, CLOSE, COARSER, FAR_M (+13 more)

### Community 65 - "world-sim/src/surface.rs"
Cohesion: 0.16
Nodes (16): sea_surface_c(), a_planet_without_tilt_has_no_dry_season(), cold_lands_are_dry_but_not_rainless(), Inputs, land(), PLUME_DEPTH_M, PLUME_MIXING, PLUME_SWEEPS (+8 more)

### Community 66 - "kernel.rs"
Cohesion: 0.13
Nodes (15): Item, entries!, NAMES, PAD, Parts, SIZES, SizesJob, TileJob (+7 more)

### Community 67 - "build.rs"
Cohesion: 0.18
Nodes (11): clean(), compile(), find(), embed_icon(), is_name(), kept(), main(), MATHS (+3 more)

### Community 68 - "terrain_card.rs"
Cohesion: 0.17
Nodes (13): FALLS, falls(), FIELD, KEPT, rocks(), ROCKS_EVERY, SIDE_MOST, Slope (+5 more)

### Community 69 - "strata.rs"
Cohesion: 0.15
Nodes (10): rock_color(), Patches, albedo(), crumple_m(), fault_m(), FOLD_KM, KARST_COLOR, KARST_ROOT_M (+2 more)

### Community 70 - "smoothstep"
Cohesion: 0.15
Nodes (12): at(), Lie, Mantle, scree_color(), scree_rests_below_bare_walls(), snow_lies_on_gentle_ground_and_leaves_walls_bare(), color(), DEEP_SEA (+4 more)

### Community 71 - "color_for_sample"
Cohesion: 0.17
Nodes (26): color_for_sample(), outline_coast(), Paint, sea_floor_color(), smooth_land_color(), basin_color(), cell_color(), current_color() (+18 more)

### Community 73 - "Key"
Cohesion: 0.21
Nodes (9): wanted(), Cache, cubic(), face_at(), Field, GroundFn, inside(), Key (+1 more)

### Community 74 - "drawWhole"
Cohesion: 0.25
Nodes (17): bindTo(), castPlants(), crowd(), drawPictured(), drawScatter(), drawWhole(), isGrass(), isStone() (+9 more)

### Community 75 - "lerp_rgb"
Cohesion: 0.22
Nodes (7): at(), BAY, Beach, beaches_rise_gently_and_bear_no_plant(), color(), profile_m(), Shore

### Community 76 - "Eroded"
Cohesion: 0.19
Nodes (11): OutlookJob, blend_faces(), Field, Key, place_in(), Reading, relief_among(), relief_at() (+3 more)

### Community 78 - "reload.rs"
Cohesion: 0.29
Nodes (7): build(), leave_build_folder(), newer(), restart_if_changed(), RESUME, root_of(), stage()

### Community 79 - "erode"
Cohesion: 0.19
Nodes (16): blank_ground(), start(), water(), creep(), erode(), gathering(), Ground, idle_water() (+8 more)

### Community 80 - "generateWorld"
Cohesion: 0.67
Nodes (4): generateWorld(), scheduleGenerate(), setGeologicalTime(), stepTimelineLoop()

### Community 81 - "evaluate_point_fast"
Cohesion: 0.16
Nodes (22): band_fade(), fine_band(), prevailing_wind(), rough_bumps(), sculpt(), Sculpted, Site, stairs() (+14 more)

### Community 82 - "isoSphere"
Cohesion: 0.67
Nodes (3): isoSphere, lumps(), stone()

### Community 83 - "visit"
Cohesion: 0.31
Nodes (9): isHidden(), requestTile(), seaIsDrawn(), selectQuadtreeNodes(), evalPatch(), visit(), tileKey(), v3Dot() (+1 more)

### Community 84 - "Vec3"
Cohesion: 0.11
Nodes (10): Vec3, .Y, .ZERO, Block, around(), chance(), Delta, Shore<'a> (+2 more)

### Community 86 - "MODELS"
Cohesion: 0.25
Nodes (6): album(), leafAlbum, linear(), MODELS, randomFrom(), shots

### Community 87 - "Exposure"
Cohesion: 0.30
Nodes (3): Blend, light, Exposure

### Community 89 - "displace.js"
Cohesion: 0.67
Nodes (3): heightIn(), LIFT_UNITS, lifts

### Community 90 - "render.js"
Cohesion: 0.50
Nodes (3): camera, frame, quality

### Community 97 - "smoothstep"
Cohesion: 0.21
Nodes (12): smoothstep(), TectonicState, continents_hold_many_rock_provinces(), GeologyState, pick(), run_geology(), shares(), soft_rocks_lose_more_height_than_hard_ones() (+4 more)

### Community 98 - "RockFamily"
Cohesion: 0.20
Nodes (9): RockFamily, Chemical, Detrital, Loose, Mantle, Metamorphic, Plutonic, Volcanic (+1 more)

### Community 99 - "pools.rs"
Cohesion: 0.14
Nodes (15): AROUND, BAR_M, BRIM, find(), FINENESS, FLOOR_M, Found, FULL (+7 more)

## Knowledge Gaps
- **174 isolated node(s):** `Atoll`, `Caldera`, `CinderField`, `Guyot`, `Shield` (+169 more)
  These have ≤1 connection - possible missing edges or undocumented components. (Counts symbols only; 758 node(s) total have ≤1 connection when file, concept and rationale nodes are included.)
- **16 thin communities (<3 nodes) omitted from report** — run `graphify query` to explore isolated nodes.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `Vec3` connect `Vec3` to `Noise3D`, `volcanism.rs`, `drawn_elevation`, `terrain.rs`, `rivers.rs`, `streams.rs`, `flora.rs`, `mouths.rs`, `RiverNetwork`, `erosion.rs`, `lod.rs`, `hashmap`, `stratigraphy.rs`, `Surface`, `CoverGrid`, `.build`, `params.rs`, `SphereMesh`, `woods.rs`, `pixel_dir`, `pipeline.rs`, `noise_simd.rs`, `flat_map.rs`, `ocean.rs`, `world-core/src/lib.rs`, `math.rs`, `SphereMesh`, `Terrain`, `light.rs`, `kernel.rs`, `strata.rs`, `color_for_sample`, `evaluate_point_fast`, `smoothstep`, `pools.rs`?**
  _High betweenness centrality (0.190) - this node is a cross-community bridge._
- **Are the 107 inferred relationships involving `smoothstep()` (e.g. with `reef_light()` and `reef_suitability()`) actually correct?**
  _`smoothstep()` has 107 INFERRED edges - model-reasoned connections that need verification._
- **What connects `Atoll`, `Caldera`, `CinderField` to the rest of the system?**
  _174 weakly-connected nodes found - possible documentation gaps or missing edges._
- **Should `Noise3D` be split into smaller, more focused modules?**
  _Cohesion score 0.10121457489878542 - nodes in this community are weakly interconnected._
- **Why does `WorldSnapshot` connect `Terrain` to `volcanism.rs`, `RenderLayer`, `drawn_elevation`, `terrain.rs`, `rivers.rs`, `RiverNetwork`, `erosion.rs`, `lod.rs`, `SphereMesh`, `pixel_dir`, `pipeline.rs`, `section.rs`, `palette.rs`, `flat_map.rs`, `ocean.rs`, `world-core/src/lib.rs`, `SphereMesh`, `world-app/src/main.rs`, `world-sim/src/surface.rs`, `color_for_sample`, `evaluate_point_fast`, `smoothstep`?**
  _High betweenness centrality (0.055) - this node is a cross-community bridge._
- **Should `volcanism.rs` be split into smaller, more focused modules?**
  _Cohesion score 0.06448412698412699 - nodes in this community are weakly interconnected._
- **Why does `Noise3D` connect `Noise3D` to `volcanism.rs`, `drawn_elevation`, `rivers.rs`, `flora.rs`, `mouths.rs`, `RiverNetwork`, `erosion.rs`, `lod.rs`, `stratigraphy.rs`, `CoverGrid`, `pixel_dir`, `pipeline.rs`, `SphereMesh`, `Terrain`, `strata.rs`, `smoothstep`, `color_for_sample`, `evaluate_point_fast`, `smoothstep`?**
  _High betweenness centrality (0.038) - this node is a cross-community bridge._