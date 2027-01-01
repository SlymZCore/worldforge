# Graph Report - map generator  (2027-01-01)

## Corpus Check
- 105 files · ~374,801 words
- Verdict: corpus is large enough that graph structure adds value.
- Unclassified: 5 file(s) not represented in the graph (top: .bat 2, .toml 1, (none) 1)

## Summary
- 3225 nodes · 9027 edges · 129 communities (109 shown, 20 thin omitted)
- Extraction: 93% EXTRACTED · 7% INFERRED · 0% AMBIGUOUS · INFERRED: 654 edges (avg confidence: 0.83)
- Token cost: 0 input · 0 output

## Graph Freshness
- Built from commit: `7bb9a68f`
- Run `git rev-parse HEAD` and compare to check if the graph is stale.
- Run `graphify update .` after code changes (no API cost).

## Community Hubs (Navigation)
- Vec3
- .lerp
- atmosphere.rs
- rock.rs
- lakes.rs
- terrain.rs
- rivers.rs
- streams.rs
- flora.rs
- Kind
- static/app.js
- drawing.rs
- RiverNetwork
- Plant
- erosion.rs
- lod.rs
- trace.js
- stratigraphy.rs
- Surface
- gpu.rs
- .build
- trees.js
- blocks.rs
- worldgen.rs
- tectonics.rs
- Ground
- woods.rs
- sketch.js
- legacy/static/app.js
- WorldSnapshot
- pipeline.rs
- legacy/src/main.rs
- saves.js
- noise_simd.rs
- brush.js
- sphere.rs
- WorldGenerator
- ocean.rs
- window.rs
- Shore<'a>
- geology.js
- mouths.rs
- WorldParams
- buildFreeCamera
- generateWorld
- color_for_sample
- .free
- DisplayLayer
- FantasyRegion
- SeededRng
- cubeToSphere
- world-app/src/main.rs
- pumpTileQueue
- saves.rs
- materials.js
- kernel.c
- world-app
- ponds.rs
- CLAUDE.md
- aethelforge
- hand.rs
- section.rs
- K
- light.rs
- Sketch
- SampledPoint
- build.rs
- inspect
- archipelago.rs
- SampledPoint
- palette.rs
- Card
- Suite
- drawWhole
- Flood<'a>
- Noises
- blend_faces
- reload.rs
- lay_foundation
- generateWorld
- Refiner
- pools.rs
- visit
- mouths.rs
- WorldSeed
- grove
- painted.rs
- clamp01
- displace.js
- render.js
- water.js
- clouds.js
- air.js
- occlusion.js
- shadows.js
- WorldPipeline
- stop.rs
- WorldParams
- retouch.rs
- HeapNode
- sketch.rs
- world-render/src/geology.rs
- ruler.js
- world-sim/src/surface.rs
- .default
- strata.rs
- sortPlants
- groundAtClientPos
- Twig
- .attempt
- init
- Coast
- settleDetail
- .at
- Reading
- Field
- Exposure
- erode
- .basins
- Trees
- RockFamily
- Rills
- smoothstep
- treegen.js
- Arena
- .build
- Places<'_, T>

## God Nodes (most connected - your core abstractions)
1. `Vec3` - 298 edges
2. `SphereMesh` - 205 edges
3. `WorldSnapshot` - 108 edges
4. `Noise3D` - 104 edges
5. `WorldParams` - 83 edges
6. `smoothstep()` - 68 edges
7. `Terrain` - 67 edges
8. `WorldSeed` - 60 edges
9. `RiverNetwork` - 56 edges
10. `Kind` - 51 edges

## Surprising Connections (you probably didn't know these)
- `the_last_biome_painted_wins()` --references--> `paint`  [INFERRED]
  crates/world-core/src/hand.rs → crates/world-render/src/kernel.rs
- `answer_waiting()` --calls--> `header()`  [INFERRED]
  crates/world-app/src/window.rs → crates/world-app/src/main.rs
- `handle_request()` --calls--> `columns()`  [INFERRED]
  crates/world-app/src/main.rs → crates/world-core/src/stratigraphy.rs
- `handle_request()` --calls--> `render_flat_map_png()`  [INFERRED]
  crates/world-app/src/main.rs → crates/world-render/src/flat_map.rs
- `handle_request()` --calls--> `compute_vertex_colors()`  [INFERRED]
  crates/world-app/src/main.rs → crates/world-render/src/globe.rs

## Import Cycles
- 2-file cycle: `crates/world-render/src/lod.rs -> crates/world-render/src/terrain.rs -> crates/world-render/src/lod.rs`
- 2-file cycle: `crates/world-render/src/lod.rs -> crates/world-render/src/mantle.rs -> crates/world-render/src/lod.rs`
- 2-file cycle: `crates/world-render/src/lod.rs -> crates/world-render/src/satellite.rs -> crates/world-render/src/lod.rs`
- 2-file cycle: `crates/world-render/src/lod.rs -> crates/world-render/src/section.rs -> crates/world-render/src/lod.rs`
- 2-file cycle: `crates/world-render/src/lod.rs -> crates/world-render/src/woods.rs -> crates/world-render/src/lod.rs`
- 2-file cycle: `crates/world-sim/src/ocean.rs -> crates/world-sim/src/pipeline.rs -> crates/world-sim/src/ocean.rs`
- 2-file cycle: `crates/world-sim/src/pipeline.rs -> crates/world-sim/src/retouch.rs -> crates/world-sim/src/pipeline.rs`
- 2-file cycle: `crates/world-sim/src/pipeline.rs -> crates/world-sim/src/rivers.rs -> crates/world-sim/src/pipeline.rs`
- 2-file cycle: `crates/world-sim/src/pipeline.rs -> crates/world-sim/src/surface.rs -> crates/world-sim/src/pipeline.rs`
- 2-file cycle: `crates/world-core/src/noise.rs -> crates/world-core/src/noise_simd.rs -> crates/world-core/src/noise.rs`
- 2-file cycle: `crates/world-sim/src/mouths.rs -> crates/world-sim/src/pools.rs -> crates/world-sim/src/mouths.rs`
- 2-file cycle: `crates/world-sim/src/mouths.rs -> crates/world-sim/src/refine.rs -> crates/world-sim/src/mouths.rs`
- 2-file cycle: `crates/world-core/src/lib.rs -> crates/world-core/src/sketch.rs -> crates/world-core/src/lib.rs`
- 2-file cycle: `crates/world-core/src/lib.rs -> crates/world-core/src/sphere.rs -> crates/world-core/src/lib.rs`
- 2-file cycle: `crates/world-core/src/lib.rs -> crates/world-core/src/surface.rs -> crates/world-core/src/lib.rs`
- 2-file cycle: `crates/world-sim/src/rivers.rs -> crates/world-sim/src/streams.rs -> crates/world-sim/src/rivers.rs`
- 2-file cycle: `crates/world-render/src/flora.rs -> crates/world-render/src/lod.rs -> crates/world-render/src/flora.rs`
- 2-file cycle: `crates/world-render/src/geology.rs -> crates/world-render/src/mantle.rs -> crates/world-render/src/geology.rs`
- 2-file cycle: `crates/world-sim/src/drawing.rs -> crates/world-sim/src/refine.rs -> crates/world-sim/src/drawing.rs`
- 2-file cycle: `crates/world-sim/src/drawing.rs -> crates/world-sim/src/tectonics.rs -> crates/world-sim/src/drawing.rs`

## Communities (129 total, 20 thin omitted)

### Community 0 - "Vec3"
Cohesion: 0.07
Nodes (16): Vec3, .Y, .ZERO, fine_noise_matches_the_plain_formula(), Noise3D, points_together_have_the_noise_of_each_one(), simd_noise_matches_the_scalar_code(), wrap() (+8 more)

### Community 1 - ".lerp"
Cohesion: 0.06
Nodes (43): PlumeVolcano, hash01(), CONCAVITY, CONE_SLOPE, cones(), Flow, most_volcanoes_are_modest_and_a_few_are_giants(), turned() (+35 more)

### Community 2 - "atmosphere.rs"
Cohesion: 0.12
Nodes (31): WindZone, ItczDoldrums, Monsoon, PolarEasterlies, PolarFront, SubtropicalHigh, TradeWinds, Westerlies (+23 more)

### Community 3 - "rock.rs"
Cohesion: 0.18
Nodes (15): bed_at(), blends_match_the_beds_they_cover(), build_pile(), card_tables(), COVER_M, deep_rock(), every_rock_of_the_crust_is_found_somewhere(), rocks! (+7 more)

### Community 4 - "lakes.rs"
Cohesion: 0.07
Nodes (43): drained(), evaporation_capacity_mm(), land_evaporation_mm(), runoff(), balance_water(), down_rivers(), Drainage, evaporation() (+35 more)

### Community 5 - "terrain.rs"
Cohesion: 0.05
Nodes (40): corner_neighbor(), CREEP, CREST_LEVEL, CREST_SHARE, DRIFT, FACE, FACE_REACH, FACES_FROM (+32 more)

### Community 6 - "rivers.rs"
Cohesion: 0.02
Nodes (90): beds_do_not_depend_on_the_zoom(), bend_and(), BEND, bend_freqs(), BLOCK, BROOK_BITE_M, BROOK_NYQUIST, BROOK_PIXEL (+82 more)

### Community 7 - "streams.rs"
Cohesion: 0.09
Nodes (32): calm_rad(), APART, away(), Bank, between(), bin(), BINS, cross() (+24 more)

### Community 8 - "flora.rs"
Cohesion: 0.12
Nodes (29): blade(), climate_colors(), colors_change_little_by_little_with_the_climate(), Cover, Dice, draw(), Flora, flora_of() (+21 more)

### Community 9 - "Kind"
Cohesion: 0.05
Nodes (42): draw_tree(), Kind, Acacia, Bamboo, Baobab, Beech, Birch, Block (+34 more)

### Community 10 - "static/app.js"
Cohesion: 0.06
Nodes (32): axisBuf, axisLoc, axisVao, beds, btnDownloadFlat, canvas, flatLoading, flatModal (+24 more)

### Community 11 - "drawing.rs"
Cohesion: 0.07
Nodes (45): SphereMesh, archipelagos_hold_few_large_islands_and_many_small_ones(), cell_km2(), isles_of(), sow_shoals(), a_coast_held_twice_stays_the_same(), a_world_follows_its_sketch(), ARC_KM (+37 more)

### Community 12 - "RiverNetwork"
Cohesion: 0.08
Nodes (14): bend(), beyond(), brooks_run_on_the_drawn_ground(), divide_m(), flow_m3s(), graded_slope(), ragged_edge(), RillSource (+6 more)

### Community 13 - "Plant"
Cohesion: 0.32
Nodes (3): MODELS, Plant, randomFrom()

### Community 14 - "erosion.rs"
Cohesion: 0.09
Nodes (22): Climb, CUT_OFF, DELTA_TOP_M, DEPOSITION, HIGHLAND_BASINS, HIGHLAND_DEPTH_M, HIGHLAND_M, HIGHLAND_SPACING (+14 more)

### Community 15 - "lod.rs"
Cohesion: 0.06
Nodes (31): beaches_line_some_shores_and_bear_no_tree(), bench_lod_tiles_default_world(), check_joins(), cube_to_sphere_f64(), DISPLAY_8KM, drawn_elevation(), drawn_rivers_never_climb(), eroded_tiles_join_without_cracks() (+23 more)

### Community 16 - "trace.js"
Cohesion: 0.18
Nodes (34): blueness(), blurred(), cellsOf(), cutMargins(), digTrenches(), dropDecor(), dropLookalikes(), eachBox() (+26 more)

### Community 17 - "stratigraphy.rs"
Cohesion: 0.11
Nodes (23): Rng64, splitmix64(), Bed, beds_of_a_pile_are_not_all_alike(), beds_range_from_centimeters_to_tens_of_meters(), bell(), CELL_M, CELLS (+15 more)

### Community 18 - "Surface"
Cohesion: 0.11
Nodes (19): Biome, .PAINTED, biomes_are_at_home_in_their_climate(), corals_need_warm_clear_shallow_water(), DAYS_PER_MONTH, HOLDRIDGE_PET_MM, Home, classes! (+11 more)

### Community 19 - "gpu.rs"
Cohesion: 0.06
Nodes (28): lower_thread_priority(), BANK, BANK_ROOM, BASE, BENCHES, commit(), GetCurrentThread(), GetProcAddress() (+20 more)

### Community 20 - ".build"
Cohesion: 0.08
Nodes (33): turn(), arms_of_deltas_part_at_the_level_of_their_river(), bend_at(), Bounds, brooks_do_not_run_beside_the_river_they_join(), Channel, confluences(), cuts() (+25 more)

### Community 21 - "trees.js"
Cohesion: 0.03
Nodes (66): albumFinish, albumShape, BARK_NAMES, barkAlbum, barkOf, barkPainter(), barkPainters, BARKS (+58 more)

### Community 22 - "blocks.rs"
Cohesion: 0.16
Nodes (16): again(), Blocks, blocks_serve_again_and_zeros_are_zeros(), fresh(), give_back(), Kept, KEPT, large() (+8 more)

### Community 23 - "worldgen.rs"
Cohesion: 0.13
Nodes (17): StateResponse, BIOME_NAMES, CellProbe, MapMarker, PlacedWonder, PlateSummary, SavedProject, WonderKind (+9 more)

### Community 24 - "tectonics.rs"
Cohesion: 0.09
Nodes (32): arcs_of_the_open_ocean_are_strings_of_islands(), crust_share(), flood_levels(), hollows_out_of_reach_of_the_sea_stay_dry(), hops_from(), inland_seas_are_exceptions(), lay_out(), patches_are_found_from_all_threads() (+24 more)

### Community 25 - "Ground"
Cohesion: 0.17
Nodes (11): crumble_slopes(), Ground, hash01(), hills(), hop(), Places<'a, T>, rivers_carry_the_same_on_all_threads(), silt_spreads_the_same_on_all_threads() (+3 more)

### Community 26 - "woods.rs"
Cohesion: 0.10
Nodes (21): BROAD, EARTH_M, EVENTS, FINEST_M, forests_are_a_mosaic_of_ages(), HOLLOW_M, Land, land() (+13 more)

### Community 27 - "sketch.js"
Cohesion: 0.06
Nodes (54): ARROWS, arrowsDown, biomeInks, BIOMES, brushRadius(), brushTo(), closeSketch(), decodeBiomes() (+46 more)

### Community 28 - "legacy/static/app.js"
Cohesion: 0.16
Nodes (24): applyStatePayload(), applyTransform(), collectParamsFromUI(), drawOverlays(), eraName(), fitViewport(), flushStrokeBatch(), fmtNum() (+16 more)

### Community 29 - "WorldSnapshot"
Cohesion: 0.08
Nodes (29): same_tiles(), blend_pixel(), draw_flat_arrows(), draw_line(), inverse_project(), layers_show_plain_areas(), Projection, Equirectangular (+21 more)

### Community 30 - "pipeline.rs"
Cohesion: 0.10
Nodes (39): arcs_of_archipelagos_bear_volcanoes_along_a_trench(), great_hot_deserts_lie_in_the_subtropics(), a_traced_world_comes_out_alike(), any_sketch_makes_a_world(), cells(), drawn_continents_can_drift(), the_sea_floor_sinks_under_coastal_chains(), trace() (+31 more)

### Community 31 - "legacy/src/main.rs"
Cohesion: 0.12
Nodes (12): AddMarkerReq, AddWonderReq, IdReq, json_header(), main(), no_cache_header(), parse_query_param(), read_body() (+4 more)

### Community 32 - "saves.js"
Cohesion: 0.30
Nodes (11): askSaves(), closeSaves(), deleteSave(), openSave(), orAlert(), refreshSaves(), saveList, saveName (+3 more)

### Community 33 - "noise_simd.rs"
Cohesion: 0.06
Nodes (36): f32, Lanes, each!, Number, LANES, PERM_LEN, blend(), Cells (+28 more)

### Community 34 - "brush.js"
Cohesion: 0.08
Nodes (47): apart(), brush, BRUSH_KM, BRUSH_M, BRUSH_TOOLS, brushAmount, brushBiome, brushCanvas (+39 more)

### Community 35 - "sphere.rs"
Cohesion: 0.20
Nodes (11): cells_know_their_triangles_in_order(), cut_meshes_are_whole(), FACES, FINE_CUTS, geodesic_euler_characteristic_and_nearest_walk(), lats_lons(), RUN, share_out() (+3 more)

### Community 37 - "ocean.rs"
Cohesion: 0.13
Nodes (19): AIR_RESTORING, BOUNDARY_WIDTH_M, circulation_stays_stable_on_extreme_planets(), cold_foggy_coasts_are_dry(), EDDY_MIXING, FREEZING_C, GYRE_DEPTH_M, GYRE_SWEEPS (+11 more)

### Community 38 - "window.rs"
Cohesion: 0.07
Nodes (38): answer_waiting(), attach_console(), AttachConsole(), Browser, CreateFileW(), DEFAULT_PORT, GetFileType(), GetStdHandle() (+30 more)

### Community 39 - "Shore<'a>"
Cohesion: 0.14
Nodes (14): around(), chance(), Ground, Land, Pool, Sea, Unknown, plain() (+6 more)

### Community 40 - "geology.js"
Cohesion: 0.17
Nodes (17): cutaway, cutGrid, cutProgram, drawCutaway(), drawnHeight(), formatDepth(), hardnessLabel(), inCut() (+9 more)

### Community 41 - "mouths.rs"
Cohesion: 0.23
Nodes (7): find(), Found, Grid, look(), Pools, the_grid_covers_the_planet_once(), the_sea_does_not_stand_behind_the_coast()

### Community 42 - "WorldParams"
Cohesion: 0.19
Nodes (15): GenerateReq, MapProjection, Equirectangular, Mercator, RenderOptions, WorldPalette, WorldParams, blend_rgb() (+7 more)

### Community 43 - "buildFreeCamera"
Cohesion: 0.14
Nodes (21): axialTilt(), buildFreeCamera(), drawAxis(), drawnSteepness(), highestTilt(), loadBeds(), mat4Mul(), mat4Perspective() (+13 more)

### Community 44 - "generateWorld"
Cohesion: 0.15
Nodes (15): adoptWorld(), askWorld(), fetchExtremes(), fetchFlowField(), fetchFlowFields(), followWorld(), formatRadius(), formatSeason() (+7 more)

### Community 45 - "color_for_sample"
Cohesion: 0.10
Nodes (28): reef_light(), blend_cells(), color_for_sample(), outline_coast(), Paint, Pixel, rock_color(), sea_at() (+20 more)

### Community 47 - "DisplayLayer"
Cohesion: 0.18
Nodes (10): DisplayLayer, BiomesAndFantasy, FantasyParchment, HeightmapGrayscale, PrecipitationWinds, ReliefHypsometric, Satellite, TectonicPlates (+2 more)

### Community 48 - "FantasyRegion"
Cohesion: 0.18
Nodes (10): FantasyRegion, BlessedPlains, CrystalDesert, CursedSwamp, DeadLands, EnchantedForest, Erase, EternalFrost (+2 more)

### Community 49 - "SeededRng"
Cohesion: 0.21
Nodes (3): GRAD2, SeededRng, Simplex2D

### Community 50 - "cubeToSphere"
Cohesion: 0.33
Nodes (6): axisProgram, compileShader(), cubeToSphere(), drawSight(), linkProgram(), waves

### Community 51 - "world-app/src/main.rs"
Cohesion: 0.06
Nodes (38): a_panic_only_concerns_its_request(), App, AppState, card(), CARD_CODE, CoralResponse, edits_show_at_once_and_rivers_follow(), ExtremesResponse (+30 more)

### Community 52 - "pumpTileQueue"
Cohesion: 0.22
Nodes (10): abortStaleFetches(), buildReliefAttributes(), evictOldTiles(), freeTile(), kindTexture(), pumpTileQueue(), stitchedHeights(), stitchTiles() (+2 more)

### Community 53 - "saves.rs"
Cohesion: 0.12
Nodes (11): EMBEDDED, has(), embedded!, the_last_world_comes_back(), file(), LAST, list(), read() (+3 more)

### Community 54 - "materials.js"
Cohesion: 0.25
Nodes (5): LARGE_LAYERS, MATERIALS, PLAIN, ROCK_TEXTURES, ROUGHNESS

### Community 55 - "kernel.c"
Cohesion: 0.14
Nodes (29): atn(), bitsd(), dbits(), explike(), fl(), fma_(), loglike(), sc() (+21 more)

### Community 56 - "world-app"
Cohesion: 0.70
Nodes (5): world-app, world-core, world-kernel, world-render, world-sim

### Community 57 - "ponds.rs"
Cohesion: 0.15
Nodes (11): LakeSample, DRY, FINENESS, groups(), LEAST_M, MOST, Pond, Ponds (+3 more)

### Community 61 - "hand.rs"
Cohesion: 0.07
Nodes (33): a_stroke_fades_from_its_core_to_its_edge_and_acts_once(), by_hand(), elements_are_added_and_removed(), Hand, hand(), Knot, Laid, north() (+25 more)

### Community 62 - "section.rs"
Cohesion: 0.28
Nodes (7): AIR, crust_lies_over_the_mantle_and_the_core(), SHELL_KM, Slice, Under, under(), WATER

### Community 63 - "K"
Cohesion: 0.10
Nodes (21): K, beds, cliffs, dense, falls, ground, heights, land (+13 more)

### Community 64 - "light.rs"
Cohesion: 0.09
Nodes (23): AROUND, AROUND_IT, AROUND_SKY, axes(), BYTES, CLOSE, COARSER, FAR_M (+15 more)

### Community 65 - "Sketch"
Cohesion: 0.13
Nodes (13): a_sketch_survives_its_journey(), biomes_travel_with_the_sketch_and_old_sketches_have_none(), column(), Sketch, .MAX_WIDTH, what_lies_around_a_point_is_seen_whole(), Zone, Islands (+5 more)

### Community 66 - "SampledPoint"
Cohesion: 0.08
Nodes (24): layer_to_u8(), mesh_disp(), mesh_point(), RenderLayer, Biomes, Cryosphere, Currents, Elevation (+16 more)

### Community 67 - "build.rs"
Cohesion: 0.16
Nodes (11): clean(), compile(), find(), embed_icon(), is_name(), kept(), main(), MATHS (+3 more)

### Community 68 - "inspect"
Cohesion: 0.28
Nodes (26): brooks_of_low_country_have_no_canyons(), brooks_of_mountains_have_no_trench_of_their_own(), brooks_run_down_the_bottom_of_valleys(), climbs_of(), cut_cliffs(), evaluate_point_fast(), extreme(), fine_worlds_are_drawn_as_well() (+18 more)

### Community 69 - "archipelago.rs"
Cohesion: 0.07
Nodes (37): Arc, ARC_KM, areas(), BEHIND_KM, FIRST, FIRST_KM2, GULFS, islands_look_like_those_of_indonesia() (+29 more)

### Community 70 - "SampledPoint"
Cohesion: 0.13
Nodes (20): Surface, CoverGrid, Node, Spot, entries!, NAMES, OutlookJob, PAD (+12 more)

### Community 71 - "palette.rs"
Cohesion: 0.08
Nodes (46): Permafrost, compute_vertex_colors(), ALLUVIAL_COLOR, BARE_GROUND_COLOR, basin_color(), biome_color(), cell_color(), classes_of_a_legend_can_be_told_apart() (+38 more)

### Community 72 - "Card"
Cohesion: 0.14
Nodes (11): Bench, Block, Card, Handle, inside(), Kept, lend(), ok() (+3 more)

### Community 73 - "Suite"
Cohesion: 0.10
Nodes (17): Suite, .ALL, Batholith, CarbonatePlatform, ChalkBasin, CoalBasin, EvaporiteBasin, FloodBasalt (+9 more)

### Community 74 - "drawWhole"
Cohesion: 0.29
Nodes (18): bindTo(), castPlants(), drawModels(), drawPlants(), drawPlantsFar(), drawScatter(), drawStonesFar(), isGrass() (+10 more)

### Community 75 - "Flood<'a>"
Cohesion: 0.20
Nodes (8): accumulate(), Drainage, Flood<'a>, flooded_one_by_one(), least_drop(), Rising, route_drainage(), water_finds_the_same_ways_on_all_threads()

### Community 76 - "Noises"
Cohesion: 0.21
Nodes (15): GroundJob, PointsJob, dense_ground(), ground_before_rills(), ground_parts(), Noises, prepare_rills(), rills_around() (+7 more)

### Community 77 - "blend_faces"
Cohesion: 0.18
Nodes (15): FALLS, falls(), FIELD, KEPT, rocks(), ROCKS_EVERY, SIDE_MOST, Slope (+7 more)

### Community 78 - "reload.rs"
Cohesion: 0.29
Nodes (7): build(), leave_build_folder(), newer(), restart_if_changed(), RESUME, root_of(), stage()

### Community 79 - "lay_foundation"
Cohesion: 0.17
Nodes (10): Coast, cover_of(), filled(), Foundation, lay_foundation(), levee(), Volcanic, rolling() (+2 more)

### Community 80 - "generateWorld"
Cohesion: 0.22
Nodes (10): currentView(), generateWorld(), makeWorld(), readParamsFromControls(), reloadApp(), scheduleGenerate(), setGeologicalTime(), setToast() (+2 more)

### Community 82 - "pools.rs"
Cohesion: 0.14
Nodes (14): AREA, AROUND, BAR_M, BLOCK, BRIM, FINENESS, FLOOR_M, FULL (+6 more)

### Community 83 - "visit"
Cohesion: 0.31
Nodes (9): isHidden(), requestTile(), seaIsDrawn(), selectQuadtreeNodes(), evalPatch(), visit(), tileKey(), v3Dot() (+1 more)

### Community 84 - "mouths.rs"
Cohesion: 0.09
Nodes (21): BITE_FREQ, BITE_STEP, BITES, CALM_RAD, COVES, FARTHEST, GULFS, HALF (+13 more)

### Community 85 - "WorldSeed"
Cohesion: 0.09
Nodes (34): WorldSeed, TectonicState, fine_zones(), seas_have_the_same_zones_when_seen_whole(), spread_silt(), each_run(), pick(), Province (+26 more)

### Community 86 - "grove"
Cohesion: 0.29
Nodes (5): album(), drawStrokes(), grove, linear(), viewsAround()

### Community 87 - "painted.rs"
Cohesion: 0.18
Nodes (12): water, at_phase(), biome(), EDGE, paint(), painted_biomes_are_there_and_leave_the_relief_alone(), RAGGED, seasons_swing_around_the_painted_year() (+4 more)

### Community 88 - "clamp01"
Cohesion: 0.24
Nodes (8): clamp01(), columns(), isoSphere, lumps(), mix(), skyNow(), Spray, stone()

### Community 89 - "displace.js"
Cohesion: 0.67
Nodes (3): heightIn(), LIFT_UNITS, lifts

### Community 90 - "render.js"
Cohesion: 0.50
Nodes (3): camera, frame, quality

### Community 97 - "WorldPipeline"
Cohesion: 0.11
Nodes (15): BoundaryType, Collision, ContinentalRift, MidOceanRidge, None, SubductionContinental, SubductionOceanic, Transform (+7 more)

### Community 99 - "WorldParams"
Cohesion: 0.08
Nodes (41): missing(), wf_missing(), PresetInfo, WorldParams, SUITES, AtmoOceanState, ClimateState, ElevationState (+33 more)

### Community 100 - "retouch.rs"
Cohesion: 0.17
Nodes (12): Flood, a_lake_dug_in_a_plain_does_not_drown_it(), dry_flats(), even_out(), PASSES, PIT_M, pits_only_let_the_sea_in_where_they_open_on_it(), raise_pits() (+4 more)

### Community 102 - "sketch.rs"
Cohesion: 0.14
Nodes (4): NO_BIOME, read_runs(), Text, write_runs()

### Community 103 - "world-render/src/geology.rs"
Cohesion: 0.31
Nodes (12): band_fade(), crests(), fine_band(), prevailing_wind(), rough_bumps(), sculpt(), Sculpted, Site (+4 more)

### Community 104 - "ruler.js"
Cohesion: 0.27
Nodes (8): drawRulers(), globeRuler, globeScale, planetKm(), showKm(), showScale(), sketchRuler, sketchScale

### Community 105 - "world-sim/src/surface.rs"
Cohesion: 0.09
Nodes (30): HydroState, Landform, AlluvialPlain, Delta, Fjord, GlacialValley, None, SaltFlat (+22 more)

### Community 106 - ".default"
Cohesion: 0.11
Nodes (12): AtmosphereParams, ClimateParams, default_coupling_passes(), default_drift_myr(), default_hotspot_count(), default_supercontinent_cycle(), ErosionParams, FINEST (+4 more)

### Community 107 - "strata.rs"
Cohesion: 0.15
Nodes (7): Patches, albedo(), fault_m(), FOLD_KM, KARST_COLOR, KARST_ROOT_M, weathered_rocks_reflect_as_much_light_as_real_ones()

### Community 108 - "sortPlants"
Cohesion: 0.24
Nodes (10): closeTwigs(), piecesAbove(), pixelsPerHeight(), sortPlants(), spotsOf(), stepEnd(), stepOf(), takeItem() (+2 more)

### Community 109 - "groundAtClientPos"
Cohesion: 0.29
Nodes (7): flyToClientPos(), getReliefExag(), groundAtClientPos(), probeAtClientPos(), sampleSurfaceDisp(), setAutoRotate(), sphereToCube()

### Community 111 - ".attempt"
Cohesion: 0.34
Nodes (6): bytes_of(), CardWorld, Plan, State, step(), there()

### Community 112 - "init"
Cohesion: 0.50
Nodes (5): init(), refineOldWorld(), remakeWorld(), restoreAfterReload(), showView()

### Community 113 - "Coast"
Cohesion: 0.17
Nodes (12): bites_m(), Coast, cove_m(), crag(), frequencies(), gulf_m(), held_share(), known() (+4 more)

### Community 114 - "settleDetail"
Cohesion: 0.22
Nodes (9): binOf(), choose(), crowd(), followGround(), glide(), placesOf(), settleDetail(), tilesAround() (+1 more)

### Community 115 - ".at"
Cohesion: 0.24
Nodes (8): blend_nodes(), bspline_weights(), CoarseFlags, CoarseGrid, CoarseNode, cut_cliff(), evaluate_coarse_node(), wander()

### Community 116 - "Reading"
Cohesion: 0.18
Nodes (9): blend_faces(), Field, Key, place_in(), relief_among(), relief_at(), wanted(), cube_point() (+1 more)

### Community 117 - "Field"
Cohesion: 0.27
Nodes (8): Cache, cubic(), face_at(), Field, GroundFn, inside(), Key, start_at()

### Community 118 - "Exposure"
Cohesion: 0.30
Nodes (3): Blend, light, Exposure

### Community 119 - "erode"
Cohesion: 0.33
Nodes (7): creep(), erode(), gathering(), idle_water(), rock_at(), slump(), walls_at()

### Community 120 - ".basins"
Cohesion: 0.32
Nodes (6): Carve, Climb<'_, K, R, G>, Places, Reach, Stretch, .CELLS

### Community 122 - "RockFamily"
Cohesion: 0.20
Nodes (9): RockFamily, Chemical, Detrital, Loose, Mantle, Metamorphic, Plutonic, Volcanic (+1 more)

### Community 123 - "Rills"
Cohesion: 0.31
Nodes (4): grow, RillTable, .EMPTY, Rills

### Community 124 - "smoothstep"
Cohesion: 0.13
Nodes (19): smoothstep(), at(), BAY, Beach, beaches_rise_gently_and_bear_no_plant(), color(), profile_m(), Shore (+11 more)

## Knowledge Gaps
- **188 isolated node(s):** `Sea`, `Land`, `Mountains`, `Islands`, `Trench` (+183 more)
  These have ≤1 connection - possible missing edges or undocumented components. (Counts symbols only; 965 node(s) total have ≤1 connection when file, concept and rationale nodes are included.)
- **20 thin communities (<3 nodes) omitted from report** — run `graphify query` to explore isolated nodes.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `Vec3` connect `Vec3` to `.lerp`, `atmosphere.rs`, `lakes.rs`, `terrain.rs`, `rivers.rs`, `streams.rs`, `flora.rs`, `drawing.rs`, `RiverNetwork`, `lod.rs`, `stratigraphy.rs`, `.build`, `tectonics.rs`, `woods.rs`, `WorldSnapshot`, `pipeline.rs`, `noise_simd.rs`, `sphere.rs`, `ocean.rs`, `Shore<'a>`, `mouths.rs`, `color_for_sample`, `world-app/src/main.rs`, `ponds.rs`, `hand.rs`, `light.rs`, `Sketch`, `inspect`, `archipelago.rs`, `SampledPoint`, `Noises`, `lay_foundation`, `Refiner`, `pools.rs`, `mouths.rs`, `WorldSeed`, `painted.rs`, `WorldPipeline`, `WorldParams`, `sketch.rs`, `world-render/src/geology.rs`, `world-sim/src/surface.rs`, `strata.rs`, `Coast`, `.at`, `Trees`, `Rills`, `.build`?**
  _High betweenness centrality (0.179) - this node is a cross-community bridge._
- **What connects `Sea`, `Land`, `Mountains` to the rest of the system?**
  _188 weakly-connected nodes found - possible documentation gaps or missing edges._
- **Should `Vec3` be split into smaller, more focused modules?**
  _Cohesion score 0.06892010535557506 - nodes in this community are weakly interconnected._
- **Why does `SphereMesh` connect `drawing.rs` to `Vec3`, `.lerp`, `atmosphere.rs`, `lakes.rs`, `rivers.rs`, `RiverNetwork`, `erosion.rs`, `gpu.rs`, `.build`, `tectonics.rs`, `Ground`, `WorldSnapshot`, `pipeline.rs`, `sphere.rs`, `ocean.rs`, `Shore<'a>`, `mouths.rs`, `.free`, `ponds.rs`, `archipelago.rs`, `Flood<'a>`, `Refiner`, `pools.rs`, `mouths.rs`, `WorldSeed`, `painted.rs`, `WorldPipeline`, `WorldParams`, `retouch.rs`, `world-sim/src/surface.rs`, `Coast`?**
  _High betweenness centrality (0.081) - this node is a cross-community bridge._
- **Should `.lerp` be split into smaller, more focused modules?**
  _Cohesion score 0.06057692307692308 - nodes in this community are weakly interconnected._
- **Why does `WorldSnapshot` connect `WorldSnapshot` to `.lerp`, `lakes.rs`, `terrain.rs`, `rivers.rs`, `drawing.rs`, `RiverNetwork`, `lod.rs`, `pipeline.rs`, `ocean.rs`, `color_for_sample`, `world-app/src/main.rs`, `ponds.rs`, `hand.rs`, `section.rs`, `inspect`, `SampledPoint`, `palette.rs`, `Noises`, `lay_foundation`, `WorldSeed`, `painted.rs`, `WorldParams`, `retouch.rs`, `world-sim/src/surface.rs`, `.at`?**
  _High betweenness centrality (0.040) - this node is a cross-community bridge._
- **Should `atmosphere.rs` be split into smaller, more focused modules?**
  _Cohesion score 0.11561561561561562 - nodes in this community are weakly interconnected._