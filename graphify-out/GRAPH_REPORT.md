# Graph Report - map generator  (2026-12-31)

## Corpus Check
- 99 files · ~313,771 words
- Verdict: corpus is large enough that graph structure adds value.
- Unclassified: 5 file(s) not represented in the graph (top: .bat 2, .toml 1, (none) 1)

## Summary
- 2773 nodes · 7659 edges · 127 communities (109 shown, 18 thin omitted)
- Extraction: 92% EXTRACTED · 8% INFERRED · 0% AMBIGUOUS · INFERRED: 619 edges (avg confidence: 0.83)
- Token cost: 0 input · 0 output

## Graph Freshness
- Built from commit: `8405d8e8`
- Run `git rev-parse HEAD` and compare to check if the graph is stale.
- Run `graphify update .` after code changes (no API cost).

## Community Hubs (Navigation)
- Noise3D
- volcanoes.rs
- world-core/src/lib.rs
- rock.rs
- lakes.rs
- terrain.rs
- rivers.rs
- streams.rs
- flora.rs
- Kind
- static/app.js
- volcanism.rs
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
- params.rs
- worldgen.rs
- tectonics.rs
- SampledPoint
- woods.rs
- sketch.js
- legacy/static/app.js
- WorldSnapshot
- pipeline.rs
- legacy/src/main.rs
- saves.js
- noise_simd.rs
- brush.js
- Suite
- WorldGenerator
- ocean.rs
- window.rs
- Vec3
- geology.js
- mouths.rs
- WorldParams
- buildFreeCamera
- generateWorld
- world-render/src/geology.rs
- Card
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
- sketch.rs
- SampledPoint
- build.rs
- .sample_fine
- archipelago.rs
- CoverGrid
- palette.rs
- Hand
- smoothstep
- drawWhole
- strata.rs
- .build
- blend_faces
- reload.rs
- Rills
- generateWorld
- handle_request
- Exposure
- visit
- mouths.rs
- WorldParams
- MODELS
- Offer
- Spray
- displace.js
- render.js
- water.js
- clouds.js
- air.js
- occlusion.js
- shadows.js
- WorldPipeline
- stop.rs
- .lerp
- RockFamily
- HeapNode
- VolcanoKind
- drawing.rs
- WorldParams
- world-sim/src/surface.rs
- Tool
- isoSphere
- Stroke
- groundAtClientPos
- Trees
- .attempt
- init
- Coast
- sphere.rs
- Cover
- Reading
- Field
- pools.rs
- erode
- Rng64
- .build
- BoundaryType
- ranges.rs
- smoothstep
- Setting
- Arena

## God Nodes (most connected - your core abstractions)
1. `Vec3` - 266 edges
2. `SphereMesh` - 163 edges
3. `smoothstep()` - 132 edges
4. `WorldSnapshot` - 105 edges
5. `Noise3D` - 96 edges
6. `WorldParams` - 71 edges
7. `Terrain` - 64 edges
8. `WorldSeed` - 52 edges
9. `RiverNetwork` - 51 edges
10. `Kind` - 51 edges

## Surprising Connections (you probably didn't know these)
- `look()` --references--> `water`  [INFERRED]
  crates/world-sim/src/pools.rs → crates/world-render/src/kernel.rs
- `touchedBy()` --indirect_call--> `v3Add()`  [INFERRED]
  static/brush.js → static/app.js
- `isoSphere` --indirect_call--> `v3Norm()`  [INFERRED]
  static/trees.js → static/app.js
- `WorldPipeline` --references--> `TectonicSim`  [INFERRED]
  crates/world-sim/src/pipeline.rs → crates/world-sim/src/tectonics.rs
- `zone()` --references--> `Vec3`  [EXTRACTED]
  crates/world-sim/src/archipelago.rs → crates/world-core/src/math.rs

## Import Cycles
- 1-file cycle: `crates/world-render/src/kernel.rs -> crates/world-render/src/kernel.rs`
- 2-file cycle: `crates/world-core/src/hand.rs -> crates/world-core/src/lib.rs -> crates/world-core/src/hand.rs`
- 2-file cycle: `crates/world-render/src/flora.rs -> crates/world-render/src/lod.rs -> crates/world-render/src/flora.rs`
- 2-file cycle: `crates/world-render/src/geology.rs -> crates/world-render/src/mantle.rs -> crates/world-render/src/geology.rs`
- 2-file cycle: `crates/world-render/src/lod.rs -> crates/world-render/src/mantle.rs -> crates/world-render/src/lod.rs`
- 2-file cycle: `crates/world-render/src/lod.rs -> crates/world-render/src/woods.rs -> crates/world-render/src/lod.rs`
- 2-file cycle: `crates/world-render/src/lod.rs -> crates/world-render/src/terrain.rs -> crates/world-render/src/lod.rs`
- 2-file cycle: `crates/world-render/src/lod.rs -> crates/world-render/src/section.rs -> crates/world-render/src/lod.rs`
- 2-file cycle: `crates/world-render/src/lod.rs -> crates/world-render/src/satellite.rs -> crates/world-render/src/lod.rs`
- 2-file cycle: `crates/world-sim/src/drawing.rs -> crates/world-sim/src/refine.rs -> crates/world-sim/src/drawing.rs`
- 2-file cycle: `crates/world-sim/src/drawing.rs -> crates/world-sim/src/tectonics.rs -> crates/world-sim/src/drawing.rs`
- 2-file cycle: `crates/world-sim/src/faults.rs -> crates/world-sim/src/pipeline.rs -> crates/world-sim/src/faults.rs`
- 2-file cycle: `crates/world-sim/src/geology.rs -> crates/world-sim/src/pipeline.rs -> crates/world-sim/src/geology.rs`
- 2-file cycle: `crates/world-sim/src/lakes.rs -> crates/world-sim/src/pipeline.rs -> crates/world-sim/src/lakes.rs`
- 2-file cycle: `crates/world-sim/src/mouths.rs -> crates/world-sim/src/pools.rs -> crates/world-sim/src/mouths.rs`
- 2-file cycle: `crates/world-sim/src/mouths.rs -> crates/world-sim/src/refine.rs -> crates/world-sim/src/mouths.rs`
- 2-file cycle: `crates/world-sim/src/rivers.rs -> crates/world-sim/src/streams.rs -> crates/world-sim/src/rivers.rs`
- 2-file cycle: `crates/world-core/src/lib.rs -> crates/world-core/src/surface.rs -> crates/world-core/src/lib.rs`
- 2-file cycle: `crates/world-sim/src/archipelago.rs -> crates/world-sim/src/drawing.rs -> crates/world-sim/src/archipelago.rs`
- 2-file cycle: `crates/world-sim/src/archipelago.rs -> crates/world-sim/src/refine.rs -> crates/world-sim/src/archipelago.rs`

## Communities (127 total, 18 thin omitted)

### Community 0 - "Noise3D"
Cohesion: 0.14
Nodes (6): fine_noise_matches_the_plain_formula(), LANES, Noise3D, PERM_LEN, simd_noise_matches_the_scalar_code(), wrap()

### Community 1 - "volcanoes.rs"
Cohesion: 0.15
Nodes (13): hash01(), beside_rivers(), CONCAVITY, CONE_SLOPE, cones(), Flow, most_volcanoes_are_modest_and_a_few_are_giants(), turned() (+5 more)

### Community 2 - "world-core/src/lib.rs"
Cohesion: 0.08
Nodes (22): missing(), wf_missing(), SUITES, HydroState, Landform, AlluvialPlain, Delta, Fjord (+14 more)

### Community 3 - "rock.rs"
Cohesion: 0.18
Nodes (15): bed_at(), blends_match_the_beds_they_cover(), build_pile(), card_tables(), COVER_M, deep_rock(), every_rock_of_the_crust_is_found_somewhere(), rocks! (+7 more)

### Community 4 - "lakes.rs"
Cohesion: 0.11
Nodes (28): precipitation_mm(), evaporation_capacity_mm(), land_evaporation_mm(), runoff(), balance_water(), evaporation(), every_path_ends_in_the_sea_or_a_closed_basin(), fill_closed_lakes() (+20 more)

### Community 5 - "terrain.rs"
Cohesion: 0.05
Nodes (40): corner_neighbor(), CREEP, CREST_LEVEL, CREST_SHARE, DRIFT, FACE, FACE_REACH, FACES_FROM (+32 more)

### Community 6 - "rivers.rs"
Cohesion: 0.03
Nodes (67): WaterBalance, BROOK_BITE_M, BROOK_NYQUIST, BROOK_PIXEL, CALM_WIDTHS, CELL_ORDER, Channel, COURSE_NYQUIST (+59 more)

### Community 7 - "streams.rs"
Cohesion: 0.09
Nodes (32): calm_rad(), APART, away(), Bank, between(), bin(), BINS, cross() (+24 more)

### Community 8 - "flora.rs"
Cohesion: 0.14
Nodes (26): blade(), climate_colors(), colors_change_little_by_little_with_the_climate(), Dice, draw(), Flora, flora_of(), grow() (+18 more)

### Community 9 - "Kind"
Cohesion: 0.05
Nodes (42): draw_tree(), Kind, Acacia, Bamboo, Baobab, Beech, Birch, Block (+34 more)

### Community 10 - "static/app.js"
Cohesion: 0.06
Nodes (32): axisBuf, axisLoc, axisVao, beds, btnDownloadFlat, canvas, flatLoading, flatModal (+24 more)

### Community 11 - "volcanism.rs"
Cohesion: 0.16
Nodes (17): PlumeVolcano, arc_distance_km(), boundary_line(), FLAT_DEG, follow(), FULL, hash01(), Knot (+9 more)

### Community 12 - "RiverNetwork"
Cohesion: 0.09
Nodes (15): beyond(), Bounds, divide_m(), flow_m3s(), ragged_edge(), rill_spacing(), RillSource, RiverNetwork (+7 more)

### Community 13 - "Plant"
Cohesion: 0.29
Nodes (6): clamp01(), columns(), mix(), mix3(), Plant, smoothCourse()

### Community 14 - "erosion.rs"
Cohesion: 0.06
Nodes (50): ClimateState, accumulate(), by_basin(), crumble_slopes(), DELTA_TOP_M, DEPOSITION, dig_hollows(), Drainage (+42 more)

### Community 15 - "lod.rs"
Cohesion: 0.05
Nodes (32): Coast, cover_of(), cube_to_sphere_f64(), DISPLAY_8KM, drawn_rivers_never_climb(), eroded_tiles_join_without_cracks(), FAR_FROM_SHORE_M, filled() (+24 more)

### Community 16 - "trace.js"
Cohesion: 0.18
Nodes (34): blueness(), blurred(), cellsOf(), cutMargins(), digTrenches(), dropDecor(), dropLookalikes(), eachBox() (+26 more)

### Community 17 - "stratigraphy.rs"
Cohesion: 0.18
Nodes (20): Bed, beds_of_a_pile_are_not_all_alike(), beds_range_from_centimeters_to_tens_of_meters(), bell(), CELL_M, CELLS, CHANNELS, column() (+12 more)

### Community 18 - "Surface"
Cohesion: 0.13
Nodes (16): corals_need_warm_clear_shallow_water(), DAYS_PER_MONTH, HOLDRIDGE_PET_MM, classes!, MELT_MM_PER_DEGREE_DAY, Permafrost, real_places_get_their_climate_and_biome(), reef_suitability() (+8 more)

### Community 19 - "gpu.rs"
Cohesion: 0.06
Nodes (23): BANK, BANK_ROOM, BASE, BENCHES, commit(), GetProcAddress(), JOBS, LoadLibraryA() (+15 more)

### Community 20 - ".build"
Cohesion: 0.13
Nodes (20): bend(), bend_and(), bend_at(), brought(), confluences(), cuts(), fine_orders(), gathered() (+12 more)

### Community 21 - "trees.js"
Cohesion: 0.06
Nodes (31): albumFinish(), BARK_PAINTER(), barkPainters, BARKS, compile(), compiling, FOLIAGE, grassProgram (+23 more)

### Community 22 - "params.rs"
Cohesion: 0.10
Nodes (12): AtmosphereParams, ClimateParams, default_coupling_passes(), default_drift_myr(), default_hotspot_count(), default_supercontinent_cycle(), ErosionParams, FINEST (+4 more)

### Community 23 - "worldgen.rs"
Cohesion: 0.14
Nodes (17): StateResponse, BIOME_NAMES, CellProbe, MapMarker, PlacedWonder, PlateSummary, SavedProject, WonderKind (+9 more)

### Community 24 - "tectonics.rs"
Cohesion: 0.09
Nodes (34): WorldSeed, SphereMesh, TectonicState, arcs_of_the_open_ocean_are_strings_of_islands(), cell_km2(), isles_of(), sow_shoals(), crust_share() (+26 more)

### Community 25 - "SampledPoint"
Cohesion: 0.07
Nodes (36): reef_light(), at(), BAY, Beach, beaches_rise_gently_and_bear_no_plant(), color(), profile_m(), blend_cells() (+28 more)

### Community 26 - "woods.rs"
Cohesion: 0.09
Nodes (23): TILE_TEX_RES, BROAD, EARTH_M, EVENTS, FINEST_M, forests_are_a_mosaic_of_ages(), has_lay(), HOLLOW_M (+15 more)

### Community 27 - "sketch.js"
Cohesion: 0.07
Nodes (48): ARROWS, arrowsDown, brushRadius(), brushTo(), closeSketch(), decodeZones(), discHalfWidth(), drawSketchOverlay() (+40 more)

### Community 28 - "legacy/static/app.js"
Cohesion: 0.16
Nodes (24): applyStatePayload(), applyTransform(), collectParamsFromUI(), drawOverlays(), eraName(), fitViewport(), flushStrokeBatch(), fmtNum() (+16 more)

### Community 29 - "WorldSnapshot"
Cohesion: 0.10
Nodes (63): GroundJob, PointsJob, beaches_line_some_shores_and_bear_no_tree(), bench_lod_tiles_default_world(), blend_nodes(), brooks_of_low_country_have_no_canyons(), brooks_of_mountains_have_no_trench_of_their_own(), brooks_run_down_the_bottom_of_valleys() (+55 more)

### Community 30 - "pipeline.rs"
Cohesion: 0.13
Nodes (31): arcs_of_archipelagos_bear_volcanoes_along_a_trench(), a_traced_world_comes_out_alike(), any_sketch_makes_a_world(), cells(), drawn_continents_can_drift(), the_sea_floor_sinks_under_coastal_chains(), trace(), what_was_not_drawn_lives_like_any_world() (+23 more)

### Community 31 - "legacy/src/main.rs"
Cohesion: 0.12
Nodes (14): AddMarkerReq, AddWonderReq, GenerateReq, IdReq, json_header(), main(), no_cache_header(), parse_query_param() (+6 more)

### Community 32 - "saves.js"
Cohesion: 0.30
Nodes (11): askSaves(), closeSaves(), deleteSave(), openSave(), orAlert(), refreshSaves(), saveList, saveName (+3 more)

### Community 33 - "noise_simd.rs"
Cohesion: 0.28
Nodes (17): Corners, corners(), fade(), gather(), grad(), lattice8(), lerp(), low_byte() (+9 more)

### Community 34 - "brush.js"
Cohesion: 0.09
Nodes (43): apart(), brush, BRUSH_KM, BRUSH_M, BRUSH_TOOLS, brushAmount, brushCanvas, brushColor() (+35 more)

### Community 35 - "Suite"
Cohesion: 0.10
Nodes (17): Suite, .ALL, Batholith, CarbonatePlatform, ChalkBasin, CoalBasin, EvaporiteBasin, FloodBasalt (+9 more)

### Community 37 - "ocean.rs"
Cohesion: 0.12
Nodes (20): AIR_RESTORING, BOUNDARY_WIDTH_M, circulation_stays_stable_on_extreme_planets(), cold_foggy_coasts_are_dry(), EDDY_MIXING, FREEZING_C, GYRE_DEPTH_M, GYRE_SWEEPS (+12 more)

### Community 38 - "window.rs"
Cohesion: 0.07
Nodes (38): answer_waiting(), attach_console(), AttachConsole(), Browser, CreateFileW(), DEFAULT_PORT, GetFileType(), GetStdHandle() (+30 more)

### Community 39 - "Vec3"
Cohesion: 0.11
Nodes (4): Vec3, .Y, .ZERO, Block

### Community 40 - "geology.js"
Cohesion: 0.17
Nodes (17): cutaway, cutGrid, cutProgram, drawCutaway(), drawnHeight(), formatDepth(), hardnessLabel(), inCut() (+9 more)

### Community 41 - "mouths.rs"
Cohesion: 0.21
Nodes (7): find(), Found, Grid, look(), Pools, the_grid_covers_the_planet_once(), the_sea_does_not_stand_behind_the_coast()

### Community 42 - "WorldParams"
Cohesion: 0.20
Nodes (13): MapProjection, Equirectangular, Mercator, RenderOptions, WorldPalette, WorldParams, blend_rgb(), compute_satellite_pixel() (+5 more)

### Community 43 - "buildFreeCamera"
Cohesion: 0.14
Nodes (21): axialTilt(), buildFreeCamera(), drawAxis(), drawnSteepness(), highestTilt(), loadBeds(), mat4Mul(), mat4Perspective() (+13 more)

### Community 44 - "generateWorld"
Cohesion: 0.15
Nodes (15): adoptWorld(), askWorld(), fetchExtremes(), fetchFlowField(), fetchFlowFields(), followWorld(), formatRadius(), formatSeason() (+7 more)

### Community 45 - "world-render/src/geology.rs"
Cohesion: 0.23
Nodes (14): band_fade(), crests(), fine_band(), prevailing_wind(), rough_bumps(), sculpt(), Sculpted, Site (+6 more)

### Community 46 - "Card"
Cohesion: 0.13
Nodes (11): Bench, Block, Card, Handle, inside(), Kept, lend(), ok() (+3 more)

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
Cohesion: 0.07
Nodes (21): AppState, card(), CARD_CODE, CoralResponse, ExtremesResponse, GroundResponse, LayerResponse, LegendResponse (+13 more)

### Community 52 - "pumpTileQueue"
Cohesion: 0.22
Nodes (10): abortStaleFetches(), buildReliefAttributes(), evictOldTiles(), freeTile(), kindTexture(), pumpTileQueue(), stitchedHeights(), stitchTiles() (+2 more)

### Community 53 - "saves.rs"
Cohesion: 0.22
Nodes (9): last_world(), the_last_world_comes_back(), file(), LAST, list(), read(), remove(), saves_are_listed_replaced_and_removed() (+1 more)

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
Cohesion: 0.16
Nodes (10): spread(), LakeSample, DRY, FINENESS, LEAST_M, MOST, Pond, Ponds (+2 more)

### Community 61 - "hand.rs"
Cohesion: 0.18
Nodes (15): a_stroke_fades_from_its_core_to_its_edge_and_acts_once(), by_hand(), elements_are_added_and_removed(), hand(), Knot, north(), OCTAVES, PLANES (+7 more)

### Community 62 - "section.rs"
Cohesion: 0.27
Nodes (9): AIR, crust_lies_over_the_mantle_and_the_core(), shell(), SHELL_KM, Slice, slice(), Under, under() (+1 more)

### Community 63 - "K"
Cohesion: 0.09
Nodes (23): K, beds, cliffs, dense, falls, ground, grow, heights (+15 more)

### Community 64 - "light.rs"
Cohesion: 0.09
Nodes (22): AROUND, AROUND_IT, AROUND_SKY, axes(), BYTES, CLOSE, COARSER, FAR_M (+14 more)

### Community 65 - "sketch.rs"
Cohesion: 0.11
Nodes (12): a_sketch_survives_its_journey(), column(), Sketch, .MAX_WIDTH, Text, Zone, Islands, Land (+4 more)

### Community 66 - "SampledPoint"
Cohesion: 0.05
Nodes (41): layer_to_u8(), blend_pixel(), draw_flat_arrows(), draw_line(), inverse_project(), layers_show_plain_areas(), Projection, Equirectangular (+33 more)

### Community 67 - "build.rs"
Cohesion: 0.18
Nodes (11): clean(), compile(), find(), embed_icon(), is_name(), kept(), main(), MATHS (+3 more)

### Community 68 - ".sample_fine"
Cohesion: 0.19
Nodes (16): arms_of_deltas_part_at_the_level_of_their_river(), beds_do_not_depend_on_the_zoom(), brooks_do_not_run_beside_the_river_they_join(), brooks_run_on_the_drawn_ground(), deltas_and_fjords_are_drawn_at_the_shore(), drawn_at(), near_cells(), rivers_come_down_to_low_shores() (+8 more)

### Community 69 - "archipelago.rs"
Cohesion: 0.08
Nodes (35): Arc, ARC_KM, BEHIND_KM, FIRST, FIRST_KM2, grow(), GULFS, Isle (+27 more)

### Community 70 - "CoverGrid"
Cohesion: 0.17
Nodes (10): CoverGrid, Node, Spot, entries!, NAMES, PAD, Parts, SIZES (+2 more)

### Community 71 - "palette.rs"
Cohesion: 0.08
Nodes (49): color_for_sample(), outline_coast(), Paint, sea_floor_color(), smooth_land_color(), ALLUVIAL_COLOR, BARE_GROUND_COLOR, basin_color() (+41 more)

### Community 72 - "Hand"
Cohesion: 0.27
Nodes (4): Hand, Laid, square_of(), Touch

### Community 73 - "smoothstep"
Cohesion: 0.36
Nodes (10): Bed, ground(), hills(), HILLS_M, Micro, Place, river_bed(), seen() (+2 more)

### Community 74 - "drawWhole"
Cohesion: 0.25
Nodes (17): bindTo(), castPlants(), crowd(), drawPictured(), drawScatter(), drawWhole(), isGrass(), isStone() (+9 more)

### Community 75 - "strata.rs"
Cohesion: 0.22
Nodes (6): albedo(), fault_m(), FOLD_KM, KARST_COLOR, KARST_ROOT_M, weathered_rocks_reflect_as_much_light_as_real_ones()

### Community 76 - ".build"
Cohesion: 0.29
Nodes (3): around(), Shore<'a>, a_plain_ringed_by_mountains_stays_where_it_is()

### Community 77 - "blend_faces"
Cohesion: 0.19
Nodes (12): FALLS, falls(), FIELD, KEPT, rocks(), ROCKS_EVERY, SIDE_MOST, Slope (+4 more)

### Community 78 - "reload.rs"
Cohesion: 0.12
Nodes (12): EMBEDDED, has(), embedded!, read(), build(), leave_build_folder(), newer(), restart_if_changed() (+4 more)

### Community 79 - "Rills"
Cohesion: 0.36
Nodes (3): RillTable, .EMPTY, Rills

### Community 80 - "generateWorld"
Cohesion: 0.22
Nodes (10): currentView(), generateWorld(), makeWorld(), readParamsFromControls(), reloadApp(), scheduleGenerate(), setGeologicalTime(), setToast() (+2 more)

### Community 81 - "handle_request"
Cohesion: 0.13
Nodes (18): a_panic_only_concerns_its_request(), App, edits_show_at_once_and_rivers_follow(), handle_request(), header(), lower_thread_priority(), main(), parse_query() (+10 more)

### Community 82 - "Exposure"
Cohesion: 0.30
Nodes (3): Blend, light, Exposure

### Community 83 - "visit"
Cohesion: 0.31
Nodes (9): isHidden(), requestTile(), seaIsDrawn(), selectQuadtreeNodes(), evalPatch(), visit(), tileKey(), v3Dot() (+1 more)

### Community 84 - "mouths.rs"
Cohesion: 0.10
Nodes (21): BITE_FREQ, BITE_STEP, BITES, bites_m(), COVES, FARTHEST, Ground, Land (+13 more)

### Community 85 - "WorldParams"
Cohesion: 0.20
Nodes (7): drain_puddles(), fill_hollows(), Refiner, regional_drops(), smooth_floor(), undrifted(), STEP_MYR

### Community 86 - "MODELS"
Cohesion: 0.25
Nodes (6): album(), leafAlbum, linear(), MODELS, randomFrom(), shots

### Community 89 - "displace.js"
Cohesion: 0.67
Nodes (3): heightIn(), LIFT_UNITS, lifts

### Community 90 - "render.js"
Cohesion: 0.50
Nodes (3): camera, frame, quality

### Community 97 - "WorldPipeline"
Cohesion: 0.11
Nodes (19): ErosionTraces, FaultMap, GROOVE, Kind, RIDGE, RIFT, Segment, SMOOTHING (+11 more)

### Community 99 - ".lerp"
Cohesion: 0.17
Nodes (25): AtmoOceanState, ElevationState, carry_sea_heat(), evaporating_sea_c(), gather(), Inflow, inflow(), run_air_masses() (+17 more)

### Community 100 - "RockFamily"
Cohesion: 0.20
Nodes (9): RockFamily, Chemical, Detrital, Loose, Mantle, Metamorphic, Plutonic, Volcanic (+1 more)

### Community 102 - "VolcanoKind"
Cohesion: 0.29
Nodes (7): VolcanoKind, Atoll, Caldera, CinderField, Guyot, Shield, Strato

### Community 103 - "drawing.rs"
Cohesion: 0.07
Nodes (34): archipelagos_hold_few_large_islands_and_many_small_ones(), islands_look_like_those_of_indonesia(), a_coast_held_twice_stays_the_same(), a_world_follows_its_sketch(), ARC_KM, away_km(), BARRIER, COASTAL_KM (+26 more)

### Community 104 - "WorldParams"
Cohesion: 0.20
Nodes (10): PresetInfo, WorldParams, StageTiming, WorldStats, compute_hash(), compute_stats(), Kept<T>, Regions (+2 more)

### Community 105 - "world-sim/src/surface.rs"
Cohesion: 0.17
Nodes (16): sea_surface_c(), a_planet_without_tilt_has_no_dry_season(), cold_lands_are_dry_but_not_rainless(), Inputs, land(), PLUME_DEPTH_M, PLUME_MIXING, PLUME_SWEEPS (+8 more)

### Community 106 - "Tool"
Cohesion: 0.22
Nodes (9): Tool, Grass, Raise, Rocks, Rough, Sand, Smooth, Snow (+1 more)

### Community 107 - "isoSphere"
Cohesion: 0.67
Nodes (3): isoSphere, lumps(), stone()

### Community 109 - "groundAtClientPos"
Cohesion: 0.29
Nodes (7): flyToClientPos(), getReliefExag(), groundAtClientPos(), probeAtClientPos(), sampleSurfaceDisp(), setAutoRotate(), sphereToCube()

### Community 111 - ".attempt"
Cohesion: 0.38
Nodes (7): bytes_of(), CardWorld, Plan, State, step(), there(), Key

### Community 112 - "init"
Cohesion: 0.50
Nodes (5): init(), refineOldWorld(), remakeWorld(), restoreAfterReload(), showView()

### Community 113 - "Coast"
Cohesion: 0.23
Nodes (8): Coast, cove_m(), crag(), gulf_m(), held_share(), near_sea_m(), octaves(), shore_slope()

### Community 114 - "sphere.rs"
Cohesion: 0.27
Nodes (6): cut_meshes_are_whole(), FACES, FINE_CUTS, geodesic_euler_characteristic_and_nearest_walk(), the_nearest_cell_does_not_depend_on_where_the_walk_starts(), weights_find_a_point_again()

### Community 116 - "Reading"
Cohesion: 0.17
Nodes (11): OutlookJob, blend_faces(), Field, Key, place_in(), Reading, relief_among(), relief_at() (+3 more)

### Community 117 - "Field"
Cohesion: 0.25
Nodes (8): Cache, cubic(), face_at(), Field, GroundFn, inside(), start_at(), zone()

### Community 118 - "pools.rs"
Cohesion: 0.14
Nodes (13): AREA, AROUND, BAR_M, BLOCK, BRIM, FINENESS, FLOOR_M, FULL (+5 more)

### Community 119 - "erode"
Cohesion: 0.29
Nodes (10): water(), creep(), erode(), gathering(), idle_water(), positive(), rock_at(), slump() (+2 more)

### Community 120 - "Rng64"
Cohesion: 0.27
Nodes (3): Rng64, splitmix64(), areas()

### Community 121 - ".build"
Cohesion: 0.36
Nodes (4): angle_of(), away(), chance(), Delta

### Community 122 - "BoundaryType"
Cohesion: 0.22
Nodes (8): BoundaryType, Collision, ContinentalRift, MidOceanRidge, None, SubductionContinental, SubductionOceanic, Transform

### Community 123 - "ranges.rs"
Cohesion: 0.25
Nodes (5): FOLD_FREQ, FOLD_KM, Lie, raised_m(), Ranges

### Community 124 - "smoothstep"
Cohesion: 0.43
Nodes (4): smoothstep(), Shore, fire(), presence()

### Community 125 - "Setting"
Cohesion: 0.29
Nodes (7): Setting, Arc, BackArc, Plume, RiftAxis, RiftShoulder, SecondRow

## Knowledge Gaps
- **183 isolated node(s):** `Chemical`, `Detrital`, `Loose`, `Mantle`, `Metamorphic` (+178 more)
  These have ≤1 connection - possible missing edges or undocumented components. (Counts symbols only; 866 node(s) total have ≤1 connection when file, concept and rationale nodes are included.)
- **18 thin communities (<3 nodes) omitted from report** — run `graphify query` to explore isolated nodes.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `Vec3` connect `Vec3` to `Noise3D`, `volcanoes.rs`, `world-core/src/lib.rs`, `lakes.rs`, `terrain.rs`, `rivers.rs`, `streams.rs`, `flora.rs`, `volcanism.rs`, `RiverNetwork`, `erosion.rs`, `lod.rs`, `.build`, `tectonics.rs`, `SampledPoint`, `woods.rs`, `WorldSnapshot`, `pipeline.rs`, `noise_simd.rs`, `ocean.rs`, `mouths.rs`, `world-render/src/geology.rs`, `world-app/src/main.rs`, `ponds.rs`, `hand.rs`, `light.rs`, `sketch.rs`, `SampledPoint`, `.sample_fine`, `archipelago.rs`, `CoverGrid`, `palette.rs`, `Hand`, `strata.rs`, `.build`, `Rills`, `mouths.rs`, `WorldParams`, `WorldPipeline`, `.lerp`, `drawing.rs`, `Trees`, `Coast`, `sphere.rs`, `pools.rs`, `Rng64`, `.build`, `ranges.rs`?**
  _High betweenness centrality (0.185) - this node is a cross-community bridge._
- **Are the 117 inferred relationships involving `smoothstep()` (e.g. with `.apply()` and `.new()`) actually correct?**
  _`smoothstep()` has 117 INFERRED edges - model-reasoned connections that need verification._
- **What connects `Chemical`, `Detrital`, `Loose` to the rest of the system?**
  _183 weakly-connected nodes found - possible documentation gaps or missing edges._
- **Should `Noise3D` be split into smaller, more focused modules?**
  _Cohesion score 0.14039408866995073 - nodes in this community are weakly interconnected._
- **Why does `smoothstep()` connect `smoothstep` to `volcanoes.rs`, `lakes.rs`, `terrain.rs`, `rivers.rs`, `flora.rs`, `volcanism.rs`, `RiverNetwork`, `erosion.rs`, `lod.rs`, `Surface`, `.build`, `tectonics.rs`, `SampledPoint`, `woods.rs`, `WorldSnapshot`, `ocean.rs`, `Vec3`, `mouths.rs`, `world-render/src/geology.rs`, `ponds.rs`, `hand.rs`, `archipelago.rs`, `CoverGrid`, `palette.rs`, `Hand`, `smoothstep`, `Exposure`, `mouths.rs`, `WorldParams`, `WorldPipeline`, `.lerp`, `drawing.rs`, `world-sim/src/surface.rs`, `Coast`, `Cover`, `Field`, `erode`, `.build`, `ranges.rs`?**
  _High betweenness centrality (0.052) - this node is a cross-community bridge._
- **Should `world-core/src/lib.rs` be split into smaller, more focused modules?**
  _Cohesion score 0.07526881720430108 - nodes in this community are weakly interconnected._
- **Why does `WorldSnapshot` connect `WorldSnapshot` to `volcanoes.rs`, `world-core/src/lib.rs`, `lakes.rs`, `terrain.rs`, `rivers.rs`, `volcanism.rs`, `RiverNetwork`, `erosion.rs`, `lod.rs`, `tectonics.rs`, `SampledPoint`, `pipeline.rs`, `ocean.rs`, `world-app/src/main.rs`, `saves.rs`, `section.rs`, `SampledPoint`, `.sample_fine`, `palette.rs`, `Hand`, `handle_request`, `WorldPipeline`, `.lerp`, `drawing.rs`, `WorldParams`, `world-sim/src/surface.rs`, `Stroke`?**
  _High betweenness centrality (0.051) - this node is a cross-community bridge._