# Graph Report - map generator  (2027-01-01)

## Corpus Check
- 113 files · ~398,631 words
- Verdict: corpus is large enough that graph structure adds value.
- Unclassified: 6 file(s) not represented in the graph (top: (none) 2, .bat 2, .toml 1)

## Summary
- 3311 nodes · 9186 edges · 131 communities (109 shown, 22 thin omitted)
- Extraction: 93% EXTRACTED · 7% INFERRED · 0% AMBIGUOUS · INFERRED: 608 edges (avg confidence: 0.83)
- Token cost: 0 input · 0 output

## Graph Freshness
- Built from commit: `468a11fd`
- Run `git rev-parse HEAD` and compare to check if the graph is stale.
- Run `graphify update .` after code changes (no API cost).

## Community Hubs (Navigation)
- Vec3
- .lerp
- atmosphere.rs
- Suite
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
- viewer.js
- lod.rs
- trace.js
- stratigraphy.rs
- Surface
- gpu.rs
- .build
- trees.js
- blocks.rs
- worldgen.rs
- Vec3
- erosion.rs
- mouths.rs
- sketch.js
- legacy/static/app.js
- Lanes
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
- SampledPoint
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
- flat_map.rs
- CLAUDE.md
- aethelforge
- hand.rs
- section.rs
- K
- light.rs
- Sketch
- RenderLayer
- build.rs
- WorldSnapshot
- archipelago.rs
- WorldSnapshot
- palette.rs
- Card
- kernel.rs
- drawWhole
- volcanism.rs
- lay_foundation
- blend_faces
- reload.rs
- worldforge.mjs
- generateWorld
- Zone
- export.js
- visit
- .lerp
- refine.rs
- grove
- .pixel
- clamp01
- displace.js
- render.js
- water.js
- clouds.js
- air.js
- occlusion.js
- shadows.js
- tectonics.rs
- stop.rs
- WorldParams
- WorldPipeline
- HeapNode
- beach.rs
- world-render/src/geology.rs
- ruler.js
- world-sim/src/surface.rs
- .default
- strata.rs
- sortPlants
- main
- Twig
- .attempt
- f32
- Coast
- settleDetail
- .tile
- package.json
- Field
- Générateur d'arbres
- erode
- Trees
- Ground
- Terrain
- .build
- treegen.js
- Arena
- groundAtClientPos
- Places<'_, T>
- lend
- worldforge

## God Nodes (most connected - your core abstractions)
1. `Vec3` - 299 edges
2. `SphereMesh` - 205 edges
3. `WorldSnapshot` - 108 edges
4. `Noise3D` - 104 edges
5. `WorldParams` - 86 edges
6. `Terrain` - 67 edges
7. `WorldSeed` - 62 edges
8. `RiverNetwork` - 56 edges
9. `Kind` - 51 edges
10. `SampledPoint` - 49 edges

## Surprising Connections (you probably didn't know these)
- `isoSphere` --indirect_call--> `v3Norm()`  [INFERRED]
  static/trees.js → static/app.js
- `touchedBy()` --indirect_call--> `v3Add()`  [INFERRED]
  static/brush.js → static/app.js
- `cells_side_by_side_get_what_each_would_alone()` --references--> `WorldSeed`  [INFERRED]
  crates/world-sim/src/ranges.rs → crates/world-core/src/rng.rs
- `RegionCaches` --references--> `TectonicSim`  [INFERRED]
  crates/world-sim/src/pipeline.rs → crates/world-sim/src/tectonics.rs
- `Plan` --references--> `K`  [INFERRED]
  crates/world-render/src/gpu.rs → crates/world-render/src/kernel.rs

## Import Cycles
- 2-file cycle: `crates/world-core/src/hand.rs -> crates/world-core/src/lib.rs -> crates/world-core/src/hand.rs`
- 2-file cycle: `crates/world-core/src/noise.rs -> crates/world-core/src/noise_simd.rs -> crates/world-core/src/noise.rs`
- 2-file cycle: `crates/world-render/src/flora.rs -> crates/world-render/src/lod.rs -> crates/world-render/src/flora.rs`
- 2-file cycle: `crates/world-render/src/geology.rs -> crates/world-render/src/mantle.rs -> crates/world-render/src/geology.rs`
- 2-file cycle: `crates/world-render/src/lod.rs -> crates/world-render/src/terrain.rs -> crates/world-render/src/lod.rs`
- 2-file cycle: `crates/world-render/src/lod.rs -> crates/world-render/src/mantle.rs -> crates/world-render/src/lod.rs`
- 2-file cycle: `crates/world-render/src/lod.rs -> crates/world-render/src/section.rs -> crates/world-render/src/lod.rs`
- 2-file cycle: `crates/world-render/src/lod.rs -> crates/world-render/src/woods.rs -> crates/world-render/src/lod.rs`
- 2-file cycle: `crates/world-render/src/lod.rs -> crates/world-render/src/satellite.rs -> crates/world-render/src/lod.rs`
- 2-file cycle: `crates/world-sim/src/drawing.rs -> crates/world-sim/src/refine.rs -> crates/world-sim/src/drawing.rs`
- 2-file cycle: `crates/world-sim/src/drawing.rs -> crates/world-sim/src/tectonics.rs -> crates/world-sim/src/drawing.rs`
- 2-file cycle: `crates/world-sim/src/faults.rs -> crates/world-sim/src/pipeline.rs -> crates/world-sim/src/faults.rs`
- 2-file cycle: `crates/world-sim/src/lakes.rs -> crates/world-sim/src/pipeline.rs -> crates/world-sim/src/lakes.rs`
- 2-file cycle: `crates/world-sim/src/mouths.rs -> crates/world-sim/src/pools.rs -> crates/world-sim/src/mouths.rs`
- 2-file cycle: `crates/world-sim/src/mouths.rs -> crates/world-sim/src/refine.rs -> crates/world-sim/src/mouths.rs`
- 2-file cycle: `crates/world-sim/src/painted.rs -> crates/world-sim/src/pipeline.rs -> crates/world-sim/src/painted.rs`
- 2-file cycle: `crates/world-sim/src/ranges.rs -> crates/world-sim/src/refine.rs -> crates/world-sim/src/ranges.rs`
- 2-file cycle: `crates/world-sim/src/rivers.rs -> crates/world-sim/src/streams.rs -> crates/world-sim/src/rivers.rs`
- 2-file cycle: `crates/world-sim/src/pipeline.rs -> crates/world-sim/src/retouch.rs -> crates/world-sim/src/pipeline.rs`
- 2-file cycle: `crates/world-sim/src/pipeline.rs -> crates/world-sim/src/surface.rs -> crates/world-sim/src/pipeline.rs`

## Communities (131 total, 22 thin omitted)

### Community 0 - "Vec3"
Cohesion: 0.08
Nodes (18): fine_noise_matches_the_plain_formula(), LANES, Noise3D, PERM_LEN, points_together_have_the_noise_of_each_one(), simd_noise_matches_the_scalar_code(), wrap(), Bed (+10 more)

### Community 1 - ".lerp"
Cohesion: 0.09
Nodes (30): hash01(), beside_rivers(), CONCAVITY, CONE_SLOPE, cones(), Flow, most_volcanoes_are_modest_and_a_few_are_giants(), turned() (+22 more)

### Community 2 - "atmosphere.rs"
Cohesion: 0.14
Nodes (29): WindZone, ItczDoldrums, Monsoon, PolarEasterlies, PolarFront, SubtropicalHigh, TradeWinds, Westerlies (+21 more)

### Community 3 - "Suite"
Cohesion: 0.06
Nodes (45): bed_at(), Blend, blends_match_the_beds_they_cover(), build_pile(), card_tables(), COVER_M, deep_rock(), every_rock_of_the_crust_is_found_somewhere() (+37 more)

### Community 4 - "lakes.rs"
Cohesion: 0.07
Nodes (38): evaporation_capacity_mm(), land_evaporation_mm(), balance_water(), down_rivers(), Drainage, evaporation(), every_path_ends_in_the_sea_or_a_closed_basin(), fill_closed_lake() (+30 more)

### Community 5 - "terrain.rs"
Cohesion: 0.05
Nodes (40): corner_neighbor(), CREEP, CREST_LEVEL, CREST_SHARE, DRIFT, FACE, FACE_REACH, FACES_FROM (+32 more)

### Community 6 - "rivers.rs"
Cohesion: 0.02
Nodes (79): BEND, BLOCK, Bounds, BROOK_BITE_M, BROOK_NYQUIST, BROOK_PIXEL, CALM_WIDTHS, CELL_ORDER (+71 more)

### Community 7 - "streams.rs"
Cohesion: 0.09
Nodes (33): calm_rad(), lines_cross_as_often_as_their_pieces_do(), APART, away(), Bank, between(), bin(), BINS (+25 more)

### Community 8 - "flora.rs"
Cohesion: 0.07
Nodes (35): climate_colors(), colors_change_little_by_little_with_the_climate(), Flora, flora_of(), ITEM, KINDS, lone_plants(), mesh_height() (+27 more)

### Community 9 - "Kind"
Cohesion: 0.05
Nodes (42): draw_tree(), Kind, Acacia, Bamboo, Baobab, Beech, Birch, Block (+34 more)

### Community 10 - "static/app.js"
Cohesion: 0.06
Nodes (35): axisBuf, axisLoc, axisVao, beds, btnDownloadFlat, canvas, currentView(), flatLoading (+27 more)

### Community 11 - "drawing.rs"
Cohesion: 0.05
Nodes (74): WorldSeed, SphereMesh, archipelagos_hold_few_large_islands_and_many_small_ones(), arcs_of_the_open_ocean_are_strings_of_islands(), cell_km2(), isle_of(), isles_of(), sow_shoals() (+66 more)

### Community 12 - "RiverNetwork"
Cohesion: 0.07
Nodes (24): arms_of_deltas_part_at_the_level_of_their_river(), beds_do_not_depend_on_the_zoom(), brooks_do_not_run_beside_the_river_they_join(), brooks_run_on_the_drawn_ground(), deltas_and_fjords_are_drawn_at_the_shore(), flow_m3s(), graded_slope(), near_cells() (+16 more)

### Community 13 - "Plant"
Cohesion: 0.32
Nodes (3): MODELS, Plant, randomFrom()

### Community 14 - "viewer.js"
Cohesion: 0.08
Nodes (33): around, canvas, caster, cross(), dot(), draw(), drawParts(), empty (+25 more)

### Community 15 - "lod.rs"
Cohesion: 0.05
Nodes (26): cube_to_sphere_f64(), DISPLAY_8KM, drawn_rivers_never_climb(), FAR_FROM_SHORE_M, Inspection, KARST_KIND, LAKE_COLOR, LAKE_SHORE_COLOR (+18 more)

### Community 16 - "trace.js"
Cohesion: 0.18
Nodes (34): blueness(), blurred(), cellsOf(), cutMargins(), digTrenches(), dropDecor(), dropLookalikes(), eachBox() (+26 more)

### Community 17 - "stratigraphy.rs"
Cohesion: 0.11
Nodes (23): Rng64, splitmix64(), Bed, beds_of_a_pile_are_not_all_alike(), beds_range_from_centimeters_to_tens_of_meters(), bell(), CELL_M, CELLS (+15 more)

### Community 18 - "Surface"
Cohesion: 0.11
Nodes (20): Biome, .PAINTED, biomes_are_at_home_in_their_climate(), corals_need_warm_clear_shallow_water(), DAYS_PER_MONTH, HOLDRIDGE_PET_MM, Home, classes! (+12 more)

### Community 19 - "gpu.rs"
Cohesion: 0.06
Nodes (28): lower_thread_priority(), BANK, BANK_ROOM, BASE, BENCHES, commit(), GetCurrentThread(), GetProcAddress() (+20 more)

### Community 20 - ".build"
Cohesion: 0.09
Nodes (27): WaterBalance, bend_at(), brought(), Channel, confluences(), cuts(), Donors, end_at_the_shore() (+19 more)

### Community 21 - "trees.js"
Cohesion: 0.03
Nodes (66): albumFinish, albumShape, BARK_NAMES, barkAlbum, barkOf, barkPainter(), barkPainters, BARKS (+58 more)

### Community 22 - "blocks.rs"
Cohesion: 0.16
Nodes (16): again(), Blocks, blocks_serve_again_and_zeros_are_zeros(), fresh(), give_back(), Kept, KEPT, large() (+8 more)

### Community 23 - "worldgen.rs"
Cohesion: 0.13
Nodes (17): StateResponse, BIOME_NAMES, CellProbe, MapMarker, PlacedWonder, PlateSummary, SavedProject, WonderKind (+9 more)

### Community 24 - "Vec3"
Cohesion: 0.09
Nodes (17): Vec3, .Y, .ZERO, Block, zone(), Lie, raised_m(), APART (+9 more)

### Community 25 - "erosion.rs"
Cohesion: 0.06
Nodes (57): accumulate(), Carve, Climb, Climb<'_, K, R, G>, crumble_slopes(), CUT_OFF, DELTA_TOP_M, DEPOSITION (+49 more)

### Community 26 - "mouths.rs"
Cohesion: 0.07
Nodes (29): BITE_FREQ, BITE_STEP, BITES, bites_m(), CALM_RAD, chance(), COVES, crag() (+21 more)

### Community 27 - "sketch.js"
Cohesion: 0.06
Nodes (54): ARROWS, arrowsDown, biomeInks, BIOMES, brushRadius(), brushTo(), closeSketch(), decodeBiomes() (+46 more)

### Community 28 - "legacy/static/app.js"
Cohesion: 0.16
Nodes (24): applyStatePayload(), applyTransform(), collectParamsFromUI(), drawOverlays(), eraName(), fitViewport(), flushStrokeBatch(), fmtNum() (+16 more)

### Community 29 - "Lanes"
Cohesion: 0.12
Nodes (3): Lanes, each!, Number

### Community 30 - "pipeline.rs"
Cohesion: 0.11
Nodes (34): arcs_of_archipelagos_bear_volcanoes_along_a_trench(), great_hot_deserts_lie_in_the_subtropics(), a_traced_world_comes_out_alike(), any_sketch_makes_a_world(), cells(), drawn_continents_can_drift(), the_sea_floor_sinks_under_coastal_chains(), trace() (+26 more)

### Community 31 - "legacy/src/main.rs"
Cohesion: 0.14
Nodes (9): AddMarkerReq, AddWonderReq, IdReq, json_header(), no_cache_header(), read_body(), RenderOptsReq, serve_static_file() (+1 more)

### Community 32 - "saves.js"
Cohesion: 0.30
Nodes (11): askSaves(), closeSaves(), deleteSave(), openSave(), orAlert(), refreshSaves(), saveList, saveName (+3 more)

### Community 33 - "noise_simd.rs"
Cohesion: 0.18
Nodes (30): blend(), Cells, Corners, corners(), corners_of(), fade(), fine8_near(), gather() (+22 more)

### Community 34 - "brush.js"
Cohesion: 0.08
Nodes (47): apart(), brush, BRUSH_KM, BRUSH_M, BRUSH_TOOLS, brushAmount, brushBiome, brushCanvas (+39 more)

### Community 35 - "sphere.rs"
Cohesion: 0.19
Nodes (12): cells_know_their_triangles_in_order(), cut_meshes_are_whole(), FACES, FINE_CUTS, geodesic_euler_characteristic_and_nearest_walk(), lats_lons(), RUN, share_out() (+4 more)

### Community 37 - "ocean.rs"
Cohesion: 0.11
Nodes (21): Winds<K>, AIR_RESTORING, BOUNDARY_WIDTH_M, circulation_stays_stable_on_extreme_planets(), cold_foggy_coasts_are_dry(), EDDY_MIXING, FREEZING_C, GYRE_DEPTH_M (+13 more)

### Community 38 - "window.rs"
Cohesion: 0.07
Nodes (40): main(), resumed_port(), answer_waiting(), attach_console(), AttachConsole(), Browser, CreateFileW(), DEFAULT_PORT (+32 more)

### Community 39 - "Shore<'a>"
Cohesion: 0.24
Nodes (4): around(), Seen, Shore<'a>, shores_looked_at_in_part_are_the_same_as_whole()

### Community 40 - "geology.js"
Cohesion: 0.17
Nodes (17): cutaway, cutGrid, cutProgram, drawCutaway(), drawnHeight(), formatDepth(), hardnessLabel(), inCut() (+9 more)

### Community 41 - "mouths.rs"
Cohesion: 0.11
Nodes (22): AREA, AROUND, BAR_M, BLOCK, BRIM, find(), FINENESS, FLOOR_M (+14 more)

### Community 42 - "WorldParams"
Cohesion: 0.20
Nodes (14): GenerateReq, MapProjection, Equirectangular, Mercator, RenderOptions, WorldPalette, WorldParams, blend_rgb() (+6 more)

### Community 43 - "buildFreeCamera"
Cohesion: 0.14
Nodes (21): axialTilt(), buildFreeCamera(), drawAxis(), drawnSteepness(), highestTilt(), loadBeds(), mat4Mul(), mat4Perspective() (+13 more)

### Community 44 - "generateWorld"
Cohesion: 0.12
Nodes (22): adoptWorld(), askWorld(), fetchExtremes(), fetchFlowField(), fetchFlowFields(), followWorld(), formatRadius(), formatSeason() (+14 more)

### Community 45 - "SampledPoint"
Cohesion: 0.16
Nodes (19): color(), Woods, rock_color(), SampledPoint, at(), Lie, Mantle, Patches (+11 more)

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
Nodes (37): a_panic_only_concerns_its_request(), App, AppState, card(), CARD_CODE, CoralResponse, edits_show_at_once_and_rivers_follow(), ExtremesResponse (+29 more)

### Community 52 - "pumpTileQueue"
Cohesion: 0.22
Nodes (10): abortStaleFetches(), buildReliefAttributes(), evictOldTiles(), freeTile(), kindTexture(), pumpTileQueue(), stitchedHeights(), stitchTiles() (+2 more)

### Community 53 - "saves.rs"
Cohesion: 0.20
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

### Community 57 - "flat_map.rs"
Cohesion: 0.14
Nodes (16): blend_pixel(), draw_flat_arrows(), draw_line(), inverse_project(), layers_show_plain_areas(), Projection, Equirectangular, Mollweide (+8 more)

### Community 61 - "hand.rs"
Cohesion: 0.05
Nodes (43): a_stroke_fades_from_its_core_to_its_edge_and_acts_once(), by_hand(), elements_are_added_and_removed(), Hand, hand(), Knot, Laid, north() (+35 more)

### Community 62 - "section.rs"
Cohesion: 0.28
Nodes (10): ground_line(), AIR, crust_lies_over_the_mantle_and_the_core(), shell(), SHELL_KM, Slice, slice(), Under (+2 more)

### Community 63 - "K"
Cohesion: 0.09
Nodes (23): K, beds, cliffs, dense, falls, ground, grow, heights (+15 more)

### Community 64 - "light.rs"
Cohesion: 0.08
Nodes (21): AROUND, AROUND_IT, AROUND_SKY, axes(), BYTES, CLOSE, COARSER, FAR_M (+13 more)

### Community 65 - "Sketch"
Cohesion: 0.11
Nodes (11): a_sketch_survives_its_journey(), biomes_travel_with_the_sketch_and_old_sketches_have_none(), column(), NO_BIOME, read_runs(), Sketch, .MAX_WIDTH, Text (+3 more)

### Community 66 - "RenderLayer"
Cohesion: 0.08
Nodes (24): layer_to_u8(), compute_vertex_colors(), compute_vertex_heights(), RenderLayer, Biomes, Cryosphere, Currents, Elevation (+16 more)

### Community 67 - "build.rs"
Cohesion: 0.18
Nodes (11): clean(), compile(), find(), embed_icon(), is_name(), kept(), main(), MATHS (+3 more)

### Community 68 - "WorldSnapshot"
Cohesion: 0.18
Nodes (36): beaches_line_some_shores_and_bear_no_tree(), brooks_of_low_country_have_no_canyons(), brooks_of_mountains_have_no_trench_of_their_own(), brooks_run_down_the_bottom_of_valleys(), bspline_weights(), climbs_of(), CoarseFlags, CoarseGrid (+28 more)

### Community 69 - "archipelago.rs"
Cohesion: 0.07
Nodes (37): Arc, ARC_KM, areas(), BEHIND_KM, FIRST, FIRST_KM2, GULFS, islands_look_like_those_of_indonesia() (+29 more)

### Community 70 - "WorldSnapshot"
Cohesion: 0.16
Nodes (16): same_tiles(), bench_lod_tiles_default_world(), blend_cells(), check_joins(), drawn_elevation(), eroded_tiles_join_without_cracks(), evaluate_coarse_node(), fine_worlds_are_drawn_as_well() (+8 more)

### Community 71 - "palette.rs"
Cohesion: 0.08
Nodes (50): Permafrost, color_for_sample(), outline_coast(), sea_floor_color(), smooth_land_color(), ALLUVIAL_COLOR, BARE_GROUND_COLOR, basin_color() (+42 more)

### Community 72 - "Card"
Cohesion: 0.15
Nodes (10): Bench, Block, Card, Handle, inside(), Kept, ok(), Part (+2 more)

### Community 73 - "kernel.rs"
Cohesion: 0.10
Nodes (23): CoverGrid, Item, Node, Spot, entries!, NAMES, OutlookJob, PAD (+15 more)

### Community 74 - "drawWhole"
Cohesion: 0.29
Nodes (18): bindTo(), castPlants(), drawModels(), drawPlants(), drawPlantsFar(), drawScatter(), drawStonesFar(), isGrass() (+10 more)

### Community 75 - "volcanism.rs"
Cohesion: 0.17
Nodes (12): PlumeVolcano, arc_distance_km(), boundary_line(), FLAT_DEG, follow(), FULL, Knot, MELT_DEPTH_KM (+4 more)

### Community 76 - "lay_foundation"
Cohesion: 0.16
Nodes (12): blend_nodes(), CoarseNode, Coast, cover_of(), filled(), Foundation, lay_foundation(), levee() (+4 more)

### Community 77 - "blend_faces"
Cohesion: 0.19
Nodes (12): FALLS, falls(), FIELD, KEPT, rocks(), ROCKS_EVERY, SIDE_MOST, Slope (+4 more)

### Community 78 - "reload.rs"
Cohesion: 0.14
Nodes (11): EMBEDDED, has(), embedded!, read(), build(), leave_build_folder(), newer(), restart_if_changed() (+3 more)

### Community 79 - "worldforge.mjs"
Cohesion: 0.15
Nodes (11): BIOMES, call(), edit(), json(), merge(), nextWorld(), refine(), save() (+3 more)

### Community 80 - "generateWorld"
Cohesion: 0.50
Nodes (5): generateWorld(), readParamsFromControls(), scheduleGenerate(), setGeologicalTime(), stepTimelineLoop()

### Community 81 - "Zone"
Cohesion: 0.22
Nodes (9): Zone, Islands, Land, Mountains, Sea, Trench, fine_zones(), Hand<'a> (+1 more)

### Community 82 - "export.js"
Cohesion: 0.17
Nodes (11): args, details, fs, names, number(), options, path, [seed, count, age] (+3 more)

### Community 83 - "visit"
Cohesion: 0.31
Nodes (9): isHidden(), requestTile(), seaIsDrawn(), selectQuadtreeNodes(), evalPatch(), visit(), tileKey(), v3Dot() (+1 more)

### Community 84 - ".lerp"
Cohesion: 0.25
Nodes (8): blade(), Cover, Dice, draw(), grow(), stone(), tree(), undergrowth()

### Community 85 - "refine.rs"
Cohesion: 0.10
Nodes (19): cells_side_by_side_get_what_each_would_alone(), FOLD_FREQ, FOLD_KM, Ranges, band_near(), Drawn, drops_within(), eight() (+11 more)

### Community 86 - "grove"
Cohesion: 0.29
Nodes (5): album(), drawStrokes(), grove, linear(), viewsAround()

### Community 87 - ".pixel"
Cohesion: 0.18
Nodes (7): reef_light(), cube_to_sphere(), Paint, Pixel, sea_at(), SeaPoint, shore_bytes()

### Community 88 - "clamp01"
Cohesion: 0.24
Nodes (8): clamp01(), columns(), isoSphere, lumps(), mix(), skyNow(), Spray, stone()

### Community 89 - "displace.js"
Cohesion: 0.67
Nodes (3): heightIn(), LIFT_UNITS, lifts

### Community 90 - "render.js"
Cohesion: 0.50
Nodes (3): camera, frame, quality

### Community 97 - "tectonics.rs"
Cohesion: 0.10
Nodes (28): smoothstep(), BoundaryType, Collision, ContinentalRift, MidOceanRidge, None, SubductionContinental, SubductionOceanic (+20 more)

### Community 99 - "WorldParams"
Cohesion: 0.07
Nodes (41): missing(), wf_missing(), PresetInfo, WorldParams, SUITES, AtmoOceanState, ClimateState, ElevationState (+33 more)

### Community 100 - "WorldPipeline"
Cohesion: 0.09
Nodes (28): at_phase(), biome(), EDGE, paint(), painted_biomes_are_there_and_leave_the_relief_alone(), RAGGED, seasons_swing_around_the_painted_year(), share() (+20 more)

### Community 102 - "beach.rs"
Cohesion: 0.24
Nodes (8): at(), BAY, Beach, beaches_rise_gently_and_bear_no_plant(), bed_m(), profile_m(), Shore, cut_cliff()

### Community 103 - "world-render/src/geology.rs"
Cohesion: 0.35
Nodes (12): band_fade(), crests(), fine_band(), prevailing_wind(), rough_bumps(), sculpt(), Sculpted, Site (+4 more)

### Community 104 - "ruler.js"
Cohesion: 0.27
Nodes (8): drawRulers(), globeRuler, globeScale, planetKm(), showKm(), showScale(), sketchRuler, sketchScale

### Community 105 - "world-sim/src/surface.rs"
Cohesion: 0.12
Nodes (24): HydroState, Landform, AlluvialPlain, Delta, Fjord, GlacialValley, None, SaltFlat (+16 more)

### Community 106 - ".default"
Cohesion: 0.10
Nodes (12): AtmosphereParams, ClimateParams, default_coupling_passes(), default_drift_myr(), default_hotspot_count(), default_supercontinent_cycle(), ErosionParams, FINEST (+4 more)

### Community 107 - "strata.rs"
Cohesion: 0.15
Nodes (10): light, albedo(), crumple_m(), Exposure, fault_m(), FOLD_KM, KARST_COLOR, KARST_ROOT_M (+2 more)

### Community 108 - "sortPlants"
Cohesion: 0.24
Nodes (10): closeTwigs(), piecesAbove(), pixelsPerHeight(), sortPlants(), spotsOf(), stepEnd(), stepOf(), takeItem() (+2 more)

### Community 109 - "main"
Cohesion: 0.35
Nodes (4): main(), parse_query_param(), StudioState, render_map_png()

### Community 111 - ".attempt"
Cohesion: 0.31
Nodes (6): bytes_of(), CardWorld, Plan, State, step(), there()

### Community 113 - "Coast"
Cohesion: 0.17
Nodes (13): Coast, cove_m(), frequencies(), gulf_m(), held_share(), known(), near_sea_m(), octaves() (+5 more)

### Community 114 - "settleDetail"
Cohesion: 0.22
Nodes (9): binOf(), choose(), crowd(), followGround(), glide(), placesOf(), settleDetail(), tilesAround() (+1 more)

### Community 115 - ".tile"
Cohesion: 0.21
Nodes (8): blend_faces(), Key, place_in(), relief_among(), relief_at(), wanted(), cube_point(), on_face()

### Community 116 - "package.json"
Cohesion: 0.29
Nodes (6): description, main, name, private, type, version

### Community 117 - "Field"
Cohesion: 0.25
Nodes (9): wanted(), Cache, cubic(), face_at(), Field, GroundFn, inside(), Key (+1 more)

### Community 118 - "Générateur d'arbres"
Cohesion: 0.22
Nodes (8): Ce qu'il y a dedans, Ce qui n'y est pas, Dans ton code, En ligne de commande (Node 18 ou plus), Essayer, Générateur d'arbres, Installer, Mettre un arbre dans ton logiciel

### Community 119 - "erode"
Cohesion: 0.33
Nodes (10): water(), creep(), erode(), gathering(), idle_water(), positive(), rock_at(), slump() (+2 more)

### Community 122 - "Ground"
Cohesion: 0.31
Nodes (8): dense_ground(), ground_parts(), land_around(), sparse_ground(), blank_ground(), Ground, recycle_ground(), Walls

### Community 123 - "Terrain"
Cohesion: 0.17
Nodes (7): GroundJob, PointsJob, trace_rills(), RillTable, .EMPTY, Terrain, Rills

### Community 124 - ".build"
Cohesion: 0.46
Nodes (3): angle_of(), away(), Delta

### Community 127 - "groundAtClientPos"
Cohesion: 0.29
Nodes (7): flyToClientPos(), getReliefExag(), groundAtClientPos(), probeAtClientPos(), sampleSurfaceDisp(), setAutoRotate(), sphereToCube()

## Knowledge Gaps
- **192 isolated node(s):** `node`, `Atoll`, `Caldera`, `CinderField`, `Guyot` (+187 more)
  These have ≤1 connection - possible missing edges or undocumented components. (Counts symbols only; 1004 node(s) total have ≤1 connection when file, concept and rationale nodes are included.)
- **22 thin communities (<3 nodes) omitted from report** — run `graphify query` to explore isolated nodes.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `Vec3` connect `Vec3` to `Vec3`, `.lerp`, `atmosphere.rs`, `lakes.rs`, `terrain.rs`, `rivers.rs`, `streams.rs`, `flora.rs`, `drawing.rs`, `RiverNetwork`, `lod.rs`, `stratigraphy.rs`, `.build`, `mouths.rs`, `pipeline.rs`, `noise_simd.rs`, `sphere.rs`, `ocean.rs`, `Shore<'a>`, `mouths.rs`, `world-app/src/main.rs`, `flat_map.rs`, `hand.rs`, `light.rs`, `Sketch`, `WorldSnapshot`, `archipelago.rs`, `WorldSnapshot`, `palette.rs`, `kernel.rs`, `volcanism.rs`, `lay_foundation`, `Zone`, `refine.rs`, `.pixel`, `tectonics.rs`, `WorldParams`, `WorldPipeline`, `world-render/src/geology.rs`, `strata.rs`, `Coast`, `Trees`, `.build`?**
  _High betweenness centrality (0.174) - this node is a cross-community bridge._
- **What connects `node`, `Atoll`, `Caldera` to the rest of the system?**
  _192 weakly-connected nodes found - possible documentation gaps or missing edges._
- **Should `Vec3` be split into smaller, more focused modules?**
  _Cohesion score 0.08246753246753247 - nodes in this community are weakly interconnected._
- **Why does `WorldSnapshot` connect `WorldSnapshot` to `.lerp`, `lakes.rs`, `terrain.rs`, `rivers.rs`, `drawing.rs`, `RiverNetwork`, `lod.rs`, `pipeline.rs`, `ocean.rs`, `world-app/src/main.rs`, `saves.rs`, `flat_map.rs`, `hand.rs`, `section.rs`, `RenderLayer`, `WorldSnapshot`, `palette.rs`, `kernel.rs`, `volcanism.rs`, `lay_foundation`, `.pixel`, `tectonics.rs`, `WorldParams`, `WorldPipeline`, `world-sim/src/surface.rs`, `Ground`, `Terrain`?**
  _High betweenness centrality (0.044) - this node is a cross-community bridge._
- **Should `.lerp` be split into smaller, more focused modules?**
  _Cohesion score 0.0851063829787234 - nodes in this community are weakly interconnected._
- **Why does `SphereMesh` connect `drawing.rs` to `atmosphere.rs`, `lakes.rs`, `rivers.rs`, `RiverNetwork`, `gpu.rs`, `.build`, `Vec3`, `erosion.rs`, `mouths.rs`, `pipeline.rs`, `sphere.rs`, `ocean.rs`, `Shore<'a>`, `mouths.rs`, `.free`, `hand.rs`, `archipelago.rs`, `WorldSnapshot`, `volcanism.rs`, `refine.rs`, `tectonics.rs`, `WorldParams`, `WorldPipeline`, `world-sim/src/surface.rs`, `Coast`?**
  _High betweenness centrality (0.039) - this node is a cross-community bridge._
- **Should `atmosphere.rs` be split into smaller, more focused modules?**
  _Cohesion score 0.14112903225806453 - nodes in this community are weakly interconnected._