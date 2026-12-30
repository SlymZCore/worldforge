# Graph Report - map generator  (2026-12-30)

## Corpus Check
- 88 files · ~274,134 words
- Verdict: corpus is large enough that graph structure adds value.
- Unclassified: 12 file(s) not represented in the graph (top: .zip 7, .bat 2, .toml 1)

## Summary
- 2344 nodes · 6229 edges · 103 communities (89 shown, 14 thin omitted)
- Extraction: 92% EXTRACTED · 8% INFERRED · 0% AMBIGUOUS · INFERRED: 512 edges (avg confidence: 0.83)
- Token cost: 0 input · 0 output

## Community Hubs (Navigation)
- Noise3D
- volcanism.rs
- RenderLayer
- rock.rs
- WorldSnapshot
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
- faults.rs
- stratigraphy.rs
- Surface
- SphereMesh
- .build
- trees.js
- params.rs
- worldgen.rs
- SphereMesh
- drawn_at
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
- App
- WorldParams
- buildFreeCamera
- generateWorld
- drawing.rs
- gpu.rs
- DisplayLayer
- FantasyRegion
- SeededRng
- renderLoop
- world-app/src/main.rs
- pumpTileQueue
- lay_foundation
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
- render_lod_tile_binary
- attach_console
- Key
- drawWhole
- lerp_rgb
- Eroded
- Cover
- reload.rs
- erode
- handle_request
- world-render/src/geology.rs
- micro.rs
- visit
- Vec3
- Landform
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
- world-sim/src/geology.rs
- RockFamily
- pools.rs
- Ground
- Lie
- HeapNode

## God Nodes (most connected - your core abstractions)
1. `Vec3` - 231 edges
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
- `rivers_never_come_back_from_the_sea()` --references--> `ground`  [INFERRED]
  crates/world-sim/src/rivers.rs → crates/world-render/src/kernel.rs
- `fire()` --calls--> `smoothstep()`  [INFERRED]
  crates/world-render/src/woods.rs → crates/world-core/src/math.rs
- `the_card_draws_like_the_processor()` --calls--> `render_lod_tile_binary()`  [INFERRED]
  crates/world-app/src/main.rs → crates/world-render/src/lod.rs
- `hold_coast()` --calls--> `smoothstep()`  [INFERRED]
  crates/world-sim/src/drawing.rs → crates/world-core/src/math.rs
- `glaciers_and_rockfalls_shape_the_relief()` --calls--> `world()`  [INFERRED]
  crates/world-sim/src/pipeline.rs → crates/world-sim/src/drawing.rs

## Import Cycles
- 1-file cycle: `crates/world-render/src/kernel.rs -> crates/world-render/src/kernel.rs`
- 2-file cycle: `crates/world-sim/src/drawing.rs -> crates/world-sim/src/tectonics.rs -> crates/world-sim/src/drawing.rs`
- 2-file cycle: `crates/world-sim/src/continents.rs -> crates/world-sim/src/tectonics.rs -> crates/world-sim/src/continents.rs`
- 2-file cycle: `crates/world-sim/src/pipeline.rs -> crates/world-sim/src/rivers.rs -> crates/world-sim/src/pipeline.rs`
- 2-file cycle: `crates/world-sim/src/pipeline.rs -> crates/world-sim/src/surface.rs -> crates/world-sim/src/pipeline.rs`
- 2-file cycle: `crates/world-render/src/flora.rs -> crates/world-render/src/lod.rs -> crates/world-render/src/flora.rs`
- 2-file cycle: `crates/world-render/src/lod.rs -> crates/world-render/src/terrain.rs -> crates/world-render/src/lod.rs`
- 2-file cycle: `crates/world-render/src/lod.rs -> crates/world-render/src/section.rs -> crates/world-render/src/lod.rs`
- 2-file cycle: `crates/world-render/src/lod.rs -> crates/world-render/src/woods.rs -> crates/world-render/src/lod.rs`
- 2-file cycle: `crates/world-render/src/lod.rs -> crates/world-render/src/mantle.rs -> crates/world-render/src/lod.rs`
- 2-file cycle: `crates/world-render/src/lod.rs -> crates/world-render/src/satellite.rs -> crates/world-render/src/lod.rs`
- 2-file cycle: `crates/world-sim/src/faults.rs -> crates/world-sim/src/pipeline.rs -> crates/world-sim/src/faults.rs`
- 2-file cycle: `crates/world-sim/src/geology.rs -> crates/world-sim/src/pipeline.rs -> crates/world-sim/src/geology.rs`
- 2-file cycle: `crates/world-sim/src/lakes.rs -> crates/world-sim/src/pipeline.rs -> crates/world-sim/src/lakes.rs`
- 2-file cycle: `crates/world-sim/src/mouths.rs -> crates/world-sim/src/pools.rs -> crates/world-sim/src/mouths.rs`
- 2-file cycle: `crates/world-sim/src/rivers.rs -> crates/world-sim/src/streams.rs -> crates/world-sim/src/rivers.rs`
- 2-file cycle: `crates/world-core/src/lib.rs -> crates/world-core/src/surface.rs -> crates/world-core/src/lib.rs`
- 2-file cycle: `crates/world-core/src/lib.rs -> crates/world-core/src/sketch.rs -> crates/world-core/src/lib.rs`
- 2-file cycle: `crates/world-sim/src/ocean.rs -> crates/world-sim/src/pipeline.rs -> crates/world-sim/src/ocean.rs`
- 2-file cycle: `crates/world-render/src/lib.rs -> crates/world-render/src/palette.rs -> crates/world-render/src/lib.rs`

## Communities (103 total, 14 thin omitted)

### Community 0 - "Noise3D"
Cohesion: 0.11
Nodes (8): fine_noise_matches_the_plain_formula(), LANES, Noise3D, PERM_LEN, simd_noise_matches_the_scalar_code(), wrap(), bend(), bend_and()

### Community 1 - "volcanism.rs"
Cohesion: 0.06
Nodes (43): hash01(), beside_rivers(), CONCAVITY, CONE_SLOPE, cones(), Flow, most_volcanoes_are_modest_and_a_few_are_giants(), turned() (+35 more)

### Community 2 - "RenderLayer"
Cohesion: 0.08
Nodes (22): layer_to_u8(), RenderLayer, Biomes, Cryosphere, Currents, Elevation, Erosion, Geology (+14 more)

### Community 3 - "rock.rs"
Cohesion: 0.18
Nodes (15): bed_at(), blends_match_the_beds_they_cover(), build_pile(), card_tables(), COVER_M, deep_rock(), every_rock_of_the_crust_is_found_somewhere(), rocks! (+7 more)

### Community 4 - "WorldSnapshot"
Cohesion: 0.21
Nodes (20): blend_cells(), CoarseFlags, drawn_elevation(), evaluate_coarse_node(), evaluate_point_fast(), ground_before_rills(), Noises, outlook_at() (+12 more)

### Community 5 - "terrain.rs"
Cohesion: 0.05
Nodes (39): blank_ground(), corner_neighbor(), CREEP, DRIFT, FACE, FACE_REACH, FACES_FROM, FINE_TALUS (+31 more)

### Community 6 - "rivers.rs"
Cohesion: 0.03
Nodes (70): BROOK_BITE_M, BROOK_NYQUIST, BROOK_PIXEL, brought(), CALM_WIDTHS, CELL_ORDER, Channel, COURSE_NYQUIST (+62 more)

### Community 7 - "streams.rs"
Cohesion: 0.09
Nodes (30): calm_rad(), APART, away(), between(), bin(), BINS, cross(), crosses() (+22 more)

### Community 8 - "flora.rs"
Cohesion: 0.12
Nodes (27): has(), blade(), climate_colors(), colors_change_little_by_little_with_the_climate(), Dice, draw(), Flora, flora_of() (+19 more)

### Community 9 - "Kind"
Cohesion: 0.05
Nodes (42): draw_tree(), Kind, Acacia, Bamboo, Baobab, Beech, Birch, Block (+34 more)

### Community 10 - "static/app.js"
Cohesion: 0.06
Nodes (35): axisBuf, axisLoc, axisProgram, axisVao, beds, btnDownloadFlat, canvas, compileShader() (+27 more)

### Community 11 - "mouths.rs"
Cohesion: 0.07
Nodes (30): angle_of(), around(), away(), BITE_FREQ, BITE_STEP, BITES, bites_m(), chance() (+22 more)

### Community 12 - "RiverNetwork"
Cohesion: 0.09
Nodes (13): beyond(), Bounds, divide_m(), graded_slope(), ragged_edge(), RillSource, RiverNetwork, sag() (+5 more)

### Community 13 - "Plant"
Cohesion: 0.25
Nodes (8): clamp01(), columns(), lumps(), mix(), mix3(), Plant, smoothCourse(), stone()

### Community 14 - "erosion.rs"
Cohesion: 0.06
Nodes (62): smoothstep(), ClimateState, precipitation_mm(), accumulate(), crumble_slopes(), DELTA_TOP_M, DEPOSITION, dig_hollows() (+54 more)

### Community 15 - "lod.rs"
Cohesion: 0.05
Nodes (32): Beach, bench_lod_tiles_default_world(), Canvas, Coast, cube_to_sphere_f64(), DISPLAY_8KM, eroded_tiles_join_without_cracks(), FAR_FROM_SHORE_M (+24 more)

### Community 16 - "faults.rs"
Cohesion: 0.19
Nodes (8): FaultMap, GROOVE, Kind, RIDGE, RIFT, Segment, SMOOTHING, TRENCH

### Community 17 - "stratigraphy.rs"
Cohesion: 0.12
Nodes (22): Rng64, splitmix64(), Bed, beds_of_a_pile_are_not_all_alike(), beds_range_from_centimeters_to_tens_of_meters(), bell(), CELL_M, CELLS (+14 more)

### Community 18 - "Surface"
Cohesion: 0.14
Nodes (15): corals_need_warm_clear_shallow_water(), DAYS_PER_MONTH, HOLDRIDGE_PET_MM, classes!, MELT_MM_PER_DEGREE_DAY, Permafrost, real_places_get_their_climate_and_biome(), reef_suitability() (+7 more)

### Community 19 - "SphereMesh"
Cohesion: 0.08
Nodes (25): crust_share(), flood_levels(), hollows_out_of_reach_of_the_sea_stay_dry(), hops_from(), inland_seas_are_exceptions(), POCKET, hold_coast(), highest_summits_are_not_cut_flat() (+17 more)

### Community 20 - ".build"
Cohesion: 0.17
Nodes (12): bend_at(), brooks_do_not_run_beside_the_river_they_join(), confluences(), cuts(), Joining, Reach, spread(), Station (+4 more)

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
Cohesion: 0.12
Nodes (31): PresetInfo, WorldParams, WorldSeed, geodesic_euler_characteristic_and_nearest_walk(), SphereMesh, the_nearest_cell_does_not_depend_on_where_the_walk_starts(), AtmoOceanState, ElevationState (+23 more)

### Community 25 - "drawn_at"
Cohesion: 0.13
Nodes (18): beds_do_not_depend_on_the_zoom(), brooks_run_on_the_drawn_ground(), deltas_and_fjords_are_drawn_at_the_shore(), drawn_at(), dry_plains_have_no_furrows(), flow_m3s(), near_cells(), rivers_come_down_to_low_shores() (+10 more)

### Community 26 - "woods.rs"
Cohesion: 0.10
Nodes (22): BROAD, EARTH_M, EVENTS, FINEST_M, fire(), forests_are_a_mosaic_of_ages(), HOLLOW_M, Land (+14 more)

### Community 27 - "sketch.js"
Cohesion: 0.11
Nodes (34): brushRadius(), brushTo(), closeSketch(), decodeZones(), discHalfWidth(), drawSketchOverlay(), encodeZones(), endStroke() (+26 more)

### Community 28 - "legacy/static/app.js"
Cohesion: 0.16
Nodes (24): applyStatePayload(), applyTransform(), collectParamsFromUI(), drawOverlays(), eraName(), fitViewport(), flushStrokeBatch(), fmtNum() (+16 more)

### Community 29 - "pixel_dir"
Cohesion: 0.33
Nodes (20): beaches_line_some_shores_and_bear_no_tree(), brooks_of_low_country_have_no_canyons(), brooks_of_mountains_have_no_trench_of_their_own(), brooks_run_down_the_bottom_of_valleys(), cut_cliffs(), drawn_rivers_never_climb(), ground_parts(), ground_square() (+12 more)

### Community 30 - "pipeline.rs"
Cohesion: 0.22
Nodes (17): faults_are_narrow_continuous_and_deep(), at(), biomes_do_not_depend_on_displayed_season(), compute_hash(), eroded_m(), erosion_carves_land_but_keeps_coastlines(), every_river_reaches_the_sea(), generation_is_deterministic() (+9 more)

### Community 31 - "legacy/src/main.rs"
Cohesion: 0.13
Nodes (13): AddMarkerReq, AddWonderReq, IdReq, json_header(), main(), no_cache_header(), parse_query_param(), read_body() (+5 more)

### Community 32 - "section.rs"
Cohesion: 0.22
Nodes (11): ground_line(), AIR, crust_lies_over_the_mantle_and_the_core(), shell(), SHELL_KM, Slice, slice(), Under (+3 more)

### Community 33 - "noise_simd.rs"
Cohesion: 0.28
Nodes (17): Corners, corners(), fade(), gather(), grad(), lattice8(), lerp(), low_byte() (+9 more)

### Community 34 - "palette.rs"
Cohesion: 0.09
Nodes (40): ALLUVIAL_COLOR, BARE_GROUND_COLOR, basin_color(), biome_color(), cell_color(), classes_of_a_legend_can_be_told_apart(), cryosphere_color(), current_color() (+32 more)

### Community 35 - "flat_map.rs"
Cohesion: 0.13
Nodes (18): blend_pixel(), draw_flat_arrows(), draw_line(), inverse_project(), layers_show_plain_areas(), Projection, Equirectangular, Mollweide (+10 more)

### Community 37 - "ocean.rs"
Cohesion: 0.13
Nodes (19): AIR_RESTORING, BOUNDARY_WIDTH_M, circulation_stays_stable_on_extreme_planets(), cold_foggy_coasts_are_dry(), EDDY_MIXING, FREEZING_C, GYRE_DEPTH_M, GYRE_SWEEPS (+11 more)

### Community 38 - "window.rs"
Cohesion: 0.09
Nodes (15): Browser, DEFAULT_PORT, GetSystemMetrics(), in_use(), installed_browsers(), LOADING_PAGE, open(), Opening (+7 more)

### Community 39 - "world-core/src/lib.rs"
Cohesion: 0.07
Nodes (26): missing(), wf_missing(), SUITES, BoundaryType, Collision, ContinentalRift, MidOceanRidge, None (+18 more)

### Community 40 - "geology.js"
Cohesion: 0.17
Nodes (17): cutaway, cutGrid, cutProgram, drawCutaway(), drawnHeight(), formatDepth(), hardnessLabel(), inCut() (+9 more)

### Community 41 - "App"
Cohesion: 0.18
Nodes (6): App, lower_thread_priority(), main(), parse_query(), TileCache, TileCacheKey

### Community 42 - "WorldParams"
Cohesion: 0.19
Nodes (14): GenerateReq, MapProjection, Equirectangular, Mercator, RenderOptions, WorldPalette, WorldParams, blend_rgb() (+6 more)

### Community 43 - "buildFreeCamera"
Cohesion: 0.15
Nodes (19): axialTilt(), buildFreeCamera(), drawAxis(), flyToClientPos(), getReliefExag(), groundAtClientPos(), highestTilt(), probeAtClientPos() (+11 more)

### Community 44 - "generateWorld"
Cohesion: 0.15
Nodes (17): fetchFlowField(), fetchFlowFields(), formatRadius(), formatSeason(), generateWorld(), init(), readParamsFromControls(), reloadApp() (+9 more)

### Community 45 - "drawing.rs"
Cohesion: 0.08
Nodes (30): a_traced_world_comes_out_alike(), a_world_follows_its_sketch(), BARRIER, cells(), COASTAL_KM, Drawing, drawn_continents_can_drift(), EARTH_KM (+22 more)

### Community 46 - "gpu.rs"
Cohesion: 0.06
Nodes (39): Arena, BASE, Bench, BENCHES, Block, bytes_of(), Card, CardWorld (+31 more)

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
Cohesion: 0.18
Nodes (12): cubeToSphere(), drawnSteepness(), drawSight(), loadBeds(), mat4Mul(), mat4Perspective(), mayRest(), readSight() (+4 more)

### Community 51 - "world-app/src/main.rs"
Cohesion: 0.09
Nodes (15): CARD_CODE, CoralResponse, GroundResponse, LayerResponse, LegendResponse, MAX_SERVER_TILE_CACHE, MEMORY, PORT (+7 more)

### Community 52 - "pumpTileQueue"
Cohesion: 0.25
Nodes (8): abortStaleFetches(), buildReliefAttributes(), evictOldTiles(), kindTexture(), pumpTileQueue(), stitchedHeights(), stitchTiles(), updateTiles()

### Community 53 - "lay_foundation"
Cohesion: 0.15
Nodes (15): blend_nodes(), bspline_weights(), CoarseGrid, CoarseNode, cover_of(), cut_cliff(), filled(), Foundation (+7 more)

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
Cohesion: 0.16
Nodes (7): AppState, GroundJob, PointsJob, RillTable, .EMPTY, Terrain, Rills

### Community 63 - "K"
Cohesion: 0.09
Nodes (23): K, beds, cliffs, dense, falls, ground, grow, heights (+15 more)

### Community 64 - "light.rs"
Cohesion: 0.09
Nodes (22): AROUND, AROUND_IT, AROUND_SKY, axes(), BYTES, CLOSE, COARSER, FAR_M (+14 more)

### Community 65 - "world-sim/src/surface.rs"
Cohesion: 0.09
Nodes (28): ErosionTraces, HydroState, TectonicState, sea_biome(), glacial_lakes_have_all_sizes_and_gather_in_districts(), LakeMap, sea_surface_c(), WorldPipeline (+20 more)

### Community 66 - "kernel.rs"
Cohesion: 0.16
Nodes (12): CoverGrid, Node, Spot, entries!, NAMES, OutlookJob, PAD, Parts (+4 more)

### Community 67 - "build.rs"
Cohesion: 0.18
Nodes (11): clean(), compile(), find(), embed_icon(), is_name(), kept(), main(), MATHS (+3 more)

### Community 68 - "terrain_card.rs"
Cohesion: 0.16
Nodes (17): FALLS, falls(), FIELD, KEPT, rocks(), ROCKS_EVERY, SIDE_MOST, Slope (+9 more)

### Community 69 - "strata.rs"
Cohesion: 0.15
Nodes (11): sparse_ground(), Patches, albedo(), crumple_m(), fault_m(), FOLD_KM, KARST_COLOR, KARST_ROOT_M (+3 more)

### Community 70 - "smoothstep"
Cohesion: 0.17
Nodes (14): Woods, compute_vertex_colors(), at(), Mantle, scree_color(), scree_rests_below_bare_walls(), snow_lies_on_gentle_ground_and_leaves_walls_bare(), scale_rgb() (+6 more)

### Community 71 - "render_lod_tile_binary"
Cohesion: 0.21
Nodes (10): reef_light(), color_for_sample(), cube_to_sphere(), Paint, Pixel, sea_at(), sea_floor_color(), SeaPoint (+2 more)

### Community 72 - "attach_console"
Cohesion: 0.18
Nodes (16): attach_console(), AttachConsole(), CreateFileW(), GetFileType(), GetStdHandle(), Handle, has_stderr(), is_open() (+8 more)

### Community 73 - "Key"
Cohesion: 0.21
Nodes (7): Cache, cubic(), face_at(), Field, GroundFn, inside(), zone()

### Community 74 - "drawWhole"
Cohesion: 0.25
Nodes (17): bindTo(), castPlants(), crowd(), drawPictured(), drawScatter(), drawWhole(), isGrass(), isStone() (+9 more)

### Community 75 - "lerp_rgb"
Cohesion: 0.15
Nodes (11): at(), BAY, beaches_rise_gently_and_bear_no_plant(), color(), profile_m(), Shore, outline_coast(), smooth_land_color() (+3 more)

### Community 76 - "Eroded"
Cohesion: 0.21
Nodes (10): blend_faces(), Field, Key, place_in(), Reading, relief_among(), relief_at(), wanted() (+2 more)

### Community 78 - "reload.rs"
Cohesion: 0.15
Nodes (10): EMBEDDED, embedded!, read(), build(), leave_build_folder(), newer(), restart_if_changed(), RESUME (+2 more)

### Community 79 - "erode"
Cohesion: 0.27
Nodes (9): creep(), erode(), gathering(), idle_water(), recycle_ground(), rock_at(), slump(), start_at() (+1 more)

### Community 80 - "handle_request"
Cohesion: 0.47
Nodes (8): handle_request(), header(), send_bytes(), send_error(), send_json(), serve_static(), static_dir(), wind_compass_label()

### Community 81 - "world-render/src/geology.rs"
Cohesion: 0.34
Nodes (11): band_fade(), fine_band(), prevailing_wind(), rough_bumps(), sculpt(), Sculpted, Site, stairs() (+3 more)

### Community 82 - "micro.rs"
Cohesion: 0.36
Nodes (10): Bed, ground(), hills(), HILLS_M, Micro, Place, river_bed(), seen() (+2 more)

### Community 83 - "visit"
Cohesion: 0.31
Nodes (9): isHidden(), requestTile(), seaIsDrawn(), selectQuadtreeNodes(), evalPatch(), visit(), tileKey(), v3Dot() (+1 more)

### Community 84 - "Vec3"
Cohesion: 0.12
Nodes (6): Vec3, .Y, .ZERO, Block, Bank, Soil

### Community 85 - "Landform"
Cohesion: 0.25
Nodes (7): Landform, AlluvialPlain, Delta, Fjord, GlacialValley, None, SaltFlat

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

### Community 97 - "world-sim/src/geology.rs"
Cohesion: 0.39
Nodes (7): continents_hold_many_rock_provinces(), GeologyState, shares(), soft_rocks_lose_more_height_than_hard_ones(), Wear, wear(), world()

### Community 98 - "RockFamily"
Cohesion: 0.20
Nodes (9): RockFamily, Chemical, Detrital, Loose, Mantle, Metamorphic, Plutonic, Volcanic (+1 more)

### Community 99 - "pools.rs"
Cohesion: 0.14
Nodes (15): AROUND, BAR_M, BRIM, find(), FINENESS, FLOOR_M, Found, FULL (+7 more)

### Community 100 - "Ground"
Cohesion: 0.40
Nodes (3): dense_ground(), Ground, Walls

## Knowledge Gaps
- **174 isolated node(s):** `Atoll`, `Caldera`, `CinderField`, `Guyot`, `Shield` (+169 more)
  These have ≤1 connection - possible missing edges or undocumented components. (Counts symbols only; 755 node(s) total have ≤1 connection when file, concept and rationale nodes are included.)
- **14 thin communities (<3 nodes) omitted from report** — run `graphify query` to explore isolated nodes.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `Vec3` connect `Vec3` to `Noise3D`, `volcanism.rs`, `WorldSnapshot`, `terrain.rs`, `rivers.rs`, `streams.rs`, `flora.rs`, `mouths.rs`, `RiverNetwork`, `erosion.rs`, `lod.rs`, `faults.rs`, `stratigraphy.rs`, `SphereMesh`, `.build`, `params.rs`, `SphereMesh`, `drawn_at`, `woods.rs`, `pixel_dir`, `pipeline.rs`, `noise_simd.rs`, `flat_map.rs`, `ocean.rs`, `world-core/src/lib.rs`, `drawing.rs`, `world-app/src/main.rs`, `lay_foundation`, `light.rs`, `world-sim/src/surface.rs`, `kernel.rs`, `strata.rs`, `render_lod_tile_binary`, `world-render/src/geology.rs`, `world-sim/src/geology.rs`, `pools.rs`?**
  _High betweenness centrality (0.201) - this node is a cross-community bridge._
- **Are the 107 inferred relationships involving `smoothstep()` (e.g. with `reef_light()` and `reef_suitability()`) actually correct?**
  _`smoothstep()` has 107 INFERRED edges - model-reasoned connections that need verification._
- **What connects `Atoll`, `Caldera`, `CinderField` to the rest of the system?**
  _174 weakly-connected nodes found - possible documentation gaps or missing edges._
- **Should `Noise3D` be split into smaller, more focused modules?**
  _Cohesion score 0.1066066066066066 - nodes in this community are weakly interconnected._
- **Why does `SphereMesh` connect `SphereMesh` to `volcanism.rs`, `WorldSnapshot`, `rivers.rs`, `mouths.rs`, `RiverNetwork`, `erosion.rs`, `faults.rs`, `SphereMesh`, `.build`, `drawn_at`, `pipeline.rs`, `ocean.rs`, `world-core/src/lib.rs`, `drawing.rs`, `world-sim/src/surface.rs`, `Vec3`, `world-sim/src/geology.rs`, `pools.rs`?**
  _High betweenness centrality (0.046) - this node is a cross-community bridge._
- **Should `volcanism.rs` be split into smaller, more focused modules?**
  _Cohesion score 0.06448412698412699 - nodes in this community are weakly interconnected._
- **Why does `WorldSnapshot` connect `WorldSnapshot` to `volcanism.rs`, `terrain.rs`, `rivers.rs`, `RiverNetwork`, `erosion.rs`, `lod.rs`, `faults.rs`, `SphereMesh`, `drawn_at`, `pixel_dir`, `pipeline.rs`, `section.rs`, `palette.rs`, `flat_map.rs`, `ocean.rs`, `world-core/src/lib.rs`, `drawing.rs`, `world-app/src/main.rs`, `lay_foundation`, `Terrain`, `world-sim/src/surface.rs`, `strata.rs`, `smoothstep`, `render_lod_tile_binary`, `world-sim/src/geology.rs`?**
  _High betweenness centrality (0.040) - this node is a cross-community bridge._