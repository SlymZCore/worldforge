// Frontend Controller for AethelForge Studio (Rust + Rayon Geophysical Backend)

(function () {
  const mapImage = document.getElementById("mapImage");
  const overlayCanvas = document.getElementById("overlayCanvas");
  const octx = overlayCanvas.getContext("2d");
  const mapTransform = document.getElementById("mapTransform");
  const viewportCenter = document.getElementById("viewportCenter");

  const state = {
    params: null,
    sheet: null,
    wonders: [],
    markers: [],
    windVectors: [],
    activeTool: "navigate",
    selectedRegionCode: 2,
    selectedWonderKind: "sky_islands",
    zoom: 1,
    panX: 0,
    panY: 0,
    isPointerDown: false,
    lastClientX: 0,
    lastClientY: 0,
    hoverNx: -1,
    hoverNy: -1,
    strokeBatch: [],
    strokeNeedsUndo: false,
    strokeInFlight: false,
    genInFlight: false,
    queuedGen: null,
    probeInFlight: false,
    playingAges: false,
    ageTimer: null
  };

  // Format French numbers like planetgen info.rs (`6 371`, `5,51`)
  function fmtNum(val, dec = 0) {
    if (val === null || val === undefined || Number.isNaN(val)) return "--";
    return Number(val).toLocaleString("fr-FR", {
      minimumFractionDigits: dec,
      maximumFractionDigits: dec
    });
  }

  function rgbToHex(arr) {
    return "#" + arr.map((v) => Math.max(0, Math.min(255, v | 0)).toString(16).padStart(2, "0")).join("");
  }

  function hexToRgb(hex) {
    const m = /^#?([a-f\d]{2})([a-f\d]{2})([a-f\d]{2})$/i.exec(hex);
    return m ? [parseInt(m[1], 16), parseInt(m[2], 16), parseInt(m[3], 16)] : [128, 128, 128];
  }

  function eraName(age) {
    if (age < 60) return "Ère Primordiale";
    if (age < 150) return "Fracture des Cratons";
    if (age < 270) return "Âge des Collisions";
    if (age < 390) return "Maturité Fluviale";
    return "Massifs Anciens Érodés";
  }

  async function refreshMapImage() {
    return new Promise((resolve) => {
      const nextSrc = `/api/map.png?t=${Date.now()}_${Math.random()}`;
      mapImage.onload = () => {
        if (overlayCanvas.width !== mapImage.naturalWidth || overlayCanvas.height !== mapImage.naturalHeight) {
          overlayCanvas.width = mapImage.naturalWidth;
          overlayCanvas.height = mapImage.naturalHeight;
        }
        drawOverlays();
        updateScaleBar();
        resolve();
      };
      mapImage.src = nextSrc;
    });
  }

  function syncUIFromParams(p) {
    state.params = p;
    document.getElementById("inputSeed").value = p.seed;
    document.getElementById("selectArchetype").value = p.archetype || "terrestre";
    document.getElementById("archetypeTag").textContent =
      document.querySelector(`#selectArchetype option[value="${p.archetype}"]`)?.textContent.split("(")[0].trim() || p.archetype;

    document.getElementById("p_radius_km").value = p.radius_km;
    document.getElementById("p_density").value = p.density_gcm3;
    document.getElementById("p_simulated_hd").checked = p.simulated_hd;
    document.getElementById("p_carve_faults").checked = p.carve_faults;
    document.getElementById("p_continent_count").value = String(p.continent_count);
    document.getElementById("p_world_age").value = p.world_age_myr;
    document.getElementById("p_continents_share").value = p.continents_share;

    document.getElementById("p_frequency").value = p.frequency;
    document.getElementById("p_octaves").value = p.octaves;
    document.getElementById("p_warp").value = p.warp;
    document.getElementById("p_ridged").value = p.ridged;
    document.getElementById("p_mountain_height").value = p.mountain_height;
    document.getElementById("p_bump").value = p.bump;
    document.getElementById("p_tectonics").value = p.tectonics;
    document.getElementById("p_plate_count").value = p.plate_count;
    document.getElementById("p_sim_strength").value = p.simulation_strength;
    document.getElementById("p_calanques").value = p.calanques;
    document.getElementById("p_canyons").value = p.canyons;
    document.getElementById("p_volcanoes").value = p.volcanoes;
    document.getElementById("p_craters").value = p.craters;

    document.getElementById("p_sea_level").value = p.sea_level;
    document.getElementById("p_river_density").value = p.river_density;
    document.getElementById("p_lake_abundance").value = p.lake_abundance;
    document.getElementById("p_reefs").value = p.reefs_atolls;
    document.getElementById("p_depth_fade").value = p.depth_fade;
    document.getElementById("p_molten_seas").checked = p.molten_seas;

    document.getElementById("p_eq_temp").value = p.equator_temp_c;
    document.getElementById("p_pole_temp").value = p.pole_temp_c;
    document.getElementById("p_lapse_rate").value = p.lapse_rate;
    document.getElementById("p_rain_shadow").value = p.rain_shadow;
    document.getElementById("p_moisture").value = p.moisture_level;
    document.getElementById("p_seasonality").value = p.seasonality;
    document.getElementById("p_regional").value = p.regional_variety;
    document.getElementById("p_biolum").value = p.bioluminescence;
    document.getElementById("p_urban").value = p.urbanization;
    document.getElementById("p_ice_caps").checked = p.ice_caps;

    const pal = p.palette;
    document.getElementById("c_shallow_sea").value = rgbToHex(pal.shallow_sea);
    document.getElementById("c_deep_sea").value = rgbToHex(pal.deep_sea);
    document.getElementById("c_beach").value = rgbToHex(pal.beach);
    document.getElementById("c_lowland_dry").value = rgbToHex(pal.lowland_dry);
    document.getElementById("c_lowland_wet").value = rgbToHex(pal.lowland_wet);
    document.getElementById("c_tropical").value = rgbToHex(pal.tropical);
    document.getElementById("c_desert").value = rgbToHex(pal.desert);
    document.getElementById("c_highland").value = rgbToHex(pal.highland);
    document.getElementById("c_rock").value = rgbToHex(pal.rock);
    document.getElementById("c_snow").value = rgbToHex(pal.snow);

    updateSliderReadouts();
  }

  function collectParamsFromUI() {
    return {
      seed: document.getElementById("inputSeed").value.trim() || "TER-004F9A2C",
      archetype: document.getElementById("selectArchetype").value,
      radius_km: Number(document.getElementById("p_radius_km").value),
      density_gcm3: Number(document.getElementById("p_density").value),
      continent_count: Number(document.getElementById("p_continent_count").value),
      world_age_myr: Number(document.getElementById("p_world_age").value),
      plate_count: Number(document.getElementById("p_plate_count").value),
      tectonics: Number(document.getElementById("p_tectonics").value),
      continents_share: Number(document.getElementById("p_continents_share").value),
      frequency: Number(document.getElementById("p_frequency").value),
      octaves: Number(document.getElementById("p_octaves").value),
      warp: Number(document.getElementById("p_warp").value),
      ridged: Number(document.getElementById("p_ridged").value),
      mountain_height: Number(document.getElementById("p_mountain_height").value),
      simulated_hd: document.getElementById("p_simulated_hd").checked,
      simulation_strength: Number(document.getElementById("p_sim_strength").value),
      carve_faults: document.getElementById("p_carve_faults").checked,
      canyons: Number(document.getElementById("p_canyons").value),
      craters: Number(document.getElementById("p_craters").value),
      volcanoes: Number(document.getElementById("p_volcanoes").value),
      calanques: Number(document.getElementById("p_calanques").value),
      bump: Number(document.getElementById("p_bump").value),
      sea_level: Number(document.getElementById("p_sea_level").value),
      river_density: Number(document.getElementById("p_river_density").value),
      lake_abundance: Number(document.getElementById("p_lake_abundance").value),
      reefs_atolls: Number(document.getElementById("p_reefs").value),
      depth_fade: Number(document.getElementById("p_depth_fade").value),
      molten_seas: document.getElementById("p_molten_seas").checked,
      equator_temp_c: Number(document.getElementById("p_eq_temp").value),
      pole_temp_c: Number(document.getElementById("p_pole_temp").value),
      lapse_rate: Number(document.getElementById("p_lapse_rate").value),
      rain_shadow: Number(document.getElementById("p_rain_shadow").value),
      moisture_level: Number(document.getElementById("p_moisture").value),
      seasonality: Number(document.getElementById("p_seasonality").value),
      regional_variety: Number(document.getElementById("p_regional").value),
      ice_caps: document.getElementById("p_ice_caps").checked,
      bioluminescence: Number(document.getElementById("p_biolum").value),
      urbanization: Number(document.getElementById("p_urban").value),
      width: state.params ? state.params.width : 1080,
      height: state.params ? state.params.height : 540,
      palette: {
        shallow_sea: hexToRgb(document.getElementById("c_shallow_sea").value),
        deep_sea: hexToRgb(document.getElementById("c_deep_sea").value),
        beach: hexToRgb(document.getElementById("c_beach").value),
        lowland_dry: hexToRgb(document.getElementById("c_lowland_dry").value),
        lowland_wet: hexToRgb(document.getElementById("c_lowland_wet").value),
        tropical: hexToRgb(document.getElementById("c_tropical").value),
        desert: hexToRgb(document.getElementById("c_desert").value),
        highland: hexToRgb(document.getElementById("c_highland").value),
        rock: hexToRgb(document.getElementById("c_rock").value),
        snow: hexToRgb(document.getElementById("c_snow").value)
      }
    };
  }

  function updateSliderReadouts() {
    document.getElementById("v_radius_km").textContent = fmtNum(document.getElementById("p_radius_km").value, 0);
    document.getElementById("v_density").textContent = fmtNum(document.getElementById("p_density").value, 2);
    const age = Number(document.getElementById("p_world_age").value);
    document.getElementById("v_world_age").textContent = `${age} Ma`;
    document.getElementById("eraLabel").textContent = eraName(age);

    const pairs2 = [
      ["p_continents_share", "v_continents_share"],
      ["p_frequency", "v_frequency"],
      ["p_warp", "v_warp"],
      ["p_ridged", "v_ridged"],
      ["p_mountain_height", "v_mountain_height"],
      ["p_bump", "v_bump"],
      ["p_tectonics", "v_tectonics"],
      ["p_sim_strength", "v_sim_strength"],
      ["p_calanques", "v_calanques"],
      ["p_canyons", "v_canyons"],
      ["p_volcanoes", "v_volcanoes"],
      ["p_craters", "v_craters"],
      ["p_sea_level", "v_sea_level"],
      ["p_river_density", "v_river_density"],
      ["p_lake_abundance", "v_lake_abundance"],
      ["p_reefs", "v_reefs"],
      ["p_depth_fade", "v_depth_fade"],
      ["p_rain_shadow", "v_rain_shadow"],
      ["p_moisture", "v_moisture"],
      ["p_seasonality", "v_seasonality"],
      ["p_regional", "v_regional"],
      ["p_biolum", "v_biolum"],
      ["p_urban", "v_urban"],
      ["b_strength", "v_b_strength"],
      ["b_hardness", "v_b_hardness"]
    ];
    for (const [inp, out] of pairs2) {
      document.getElementById(out).textContent = fmtNum(document.getElementById(inp).value, 2);
    }
    document.getElementById("v_octaves").textContent = document.getElementById("p_octaves").value;
    document.getElementById("v_plate_count").textContent = document.getElementById("p_plate_count").value;
    document.getElementById("v_eq_temp").textContent = `${document.getElementById("p_eq_temp").value} °C`;
    document.getElementById("v_pole_temp").textContent = `${document.getElementById("p_pole_temp").value} °C`;
    document.getElementById("v_lapse_rate").textContent = fmtNum(document.getElementById("p_lapse_rate").value, 1);
    document.getElementById("v_b_radius").textContent = `${fmtNum(Number(document.getElementById("b_radius").value) * 100, 1)}%`;
    document.getElementById("v_w_radius").textContent = `${Math.round(Number(document.getElementById("w_radius").value) * 100)}%`;
  }

  function applyStatePayload(data) {
    if (data.params) syncUIFromParams(data.params);
    if (data.wonders) {
      state.wonders = data.wonders;
      renderWonderList();
    }
    if (data.markers) {
      state.markers = data.markers;
      renderMarkerList();
    }
    if (data.wind_vectors) {
      state.windVectors = data.wind_vectors;
    }
    if (data.sheet) {
      updateDataSheet(data.sheet);
    }
  }

  function updateDataSheet(sh) {
    state.sheet = sh;
    document.getElementById("rustPerfBadge").textContent = `${sh.elapsed_ms} ms`;
    document.getElementById("sh_code").textContent = sh.world_code;
    document.getElementById("sh_summary").textContent = sh.summary_text;
    document.getElementById("sh_habitability").textContent = `Habitabilité : ${sh.habitability_verdict}`;

    document.getElementById("sh_ocean").textContent = `${fmtNum(sh.ocean_pct, 1)} %`;
    document.getElementById("sh_land").textContent = `${fmtNum(sh.land_pct, 1)} %`;
    document.getElementById("sh_ice").textContent = `${fmtNum(sh.ice_pct, 1)} %`;
    document.getElementById("sh_lakes").textContent = `${fmtNum(sh.lake_pct, 2)} %`;
    document.getElementById("sh_continents").textContent = String(sh.continent_count);
    document.getElementById("sh_plates").textContent = `${sh.plate_count} (dont ${sh.continental_plates} cont.)`;
    document.getElementById("sh_peak").textContent = `+${fmtNum(sh.highest_peak_m, 0)} m`;
    document.getElementById("sh_trench").textContent = `−${fmtNum(sh.deepest_trench_m, 0)} m`;

    const rEarth = sh.radius_km / 6371.0;
    document.getElementById("sh_radius").textContent = `${fmtNum(sh.radius_km, 0)} km (${fmtNum(rEarth, 2)} R⊕)`;
    document.getElementById("sh_circ").textContent = `${fmtNum(sh.circumference_km, 0)} km`;
    document.getElementById("sh_area").textContent = `${fmtNum(sh.surface_million_km2, 1)} M km²`;
    document.getElementById("sh_grav").textContent = `${fmtNum(sh.gravity_g, 2)} g (${fmtNum(sh.gravity_g * 9.81, 1)} m/s²)`;
    document.getElementById("sh_scale").textContent = `${fmtNum(sh.km_per_pixel, 1)} km/px`;

    document.getElementById("sh_teq").textContent = `${fmtNum(sh.temp_equator_c, 0)} °C (${fmtNum(sh.temp_equator_c + 273.15, 0)} K)`;
    document.getElementById("sh_tpole").textContent = `${fmtNum(sh.temp_poles_c, 0)} °C (${fmtNum(sh.temp_poles_c + 273.15, 0)} K)`;
    document.getElementById("sh_tmean").textContent = `${fmtNum(sh.temp_mean_c, 1)} °C (${fmtNum(sh.temp_mean_c + 273.15, 0)} K)`;
  }

  async function requestGenerate(opts = {}) {
    if (state.genInFlight) {
      state.queuedGen = opts;
      return;
    }
    state.genInFlight = true;
    try {
      const payload = {
        params: opts.skipParams ? null : collectParamsFromUI(),
        archetype: opts.archetype || null,
        random_seed: Boolean(opts.randomSeed),
        reroll_colors: Boolean(opts.rerollColors),
        reset_edits: Boolean(opts.resetEdits),
        preview_fast: Boolean(opts.previewFast)
      };
      const res = await fetch("/api/generate", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(payload)
      });
      const data = await res.json();
      applyStatePayload(data);
      await refreshMapImage();
    } finally {
      state.genInFlight = false;
      if (state.queuedGen) {
        const next = state.queuedGen;
        state.queuedGen = null;
        requestGenerate(next);
      }
    }
  }

  async function requestRenderOpts() {
    const layer = document.getElementById("selLayer").value;
    updateLegendUI(layer);
    const payload = {
      layer,
      layer_opacity: Number(document.getElementById("optLayerOpacity").value),
      projection: document.getElementById("selProjection").value,
      hillshade: document.getElementById("optHillshade").checked,
      graticule: document.getElementById("optGraticule").checked,
      coast_outline: false,
      contours: document.getElementById("optContours").checked,
      show_plates_overlay: document.getElementById("optPlatesOverlay").checked
    };
    await fetch("/api/render_opts", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(payload)
    });
    await refreshMapImage();
  }

  function updateLegendUI(layer) {
    const box = document.getElementById("layerLegend");
    if (layer === "temp") {
      box.classList.remove("hidden");
      box.style.background = "linear-gradient(90deg, #d8ecff, #3888e8, #30c498, #eed44a, #ee6c2a, #9c1626)";
      box.innerHTML = "<span>−40 °C</span><span>0 °C</span><span>+45 °C</span>";
    } else if (layer === "rain") {
      box.classList.remove("hidden");
      box.style.background = "linear-gradient(90deg, #d69c58, #e0d07c, #6ac07a, #2694c6, #4c3aba)";
      box.innerHTML = "<span>Aride (0 mm)</span><span>Tempéré</span><span>3 200 mm/an</span>";
    } else if (layer === "plates") {
      box.classList.remove("hidden");
      box.style.background = "#1e1e24";
      box.innerHTML = "<span style='color:#ff4433'>▬ Collision</span><span style='color:#26ccff'>▬ Rift/Dorsale</span><span style='color:#ffd834'>▬ Faille</span>";
    } else {
      box.classList.add("hidden");
    }
  }

  // Fit & Zoom Transform
  function fitViewport() {
    const rect = viewportCenter.getBoundingClientRect();
    const w = mapImage.naturalWidth || 1080;
    const h = mapImage.naturalHeight || 540;
    const s = Math.min((rect.width - 36) / w, (rect.height - 48) / h);
    state.zoom = Math.max(0.25, s);
    state.panX = 0;
    state.panY = 0;
    applyTransform();
  }

  function applyTransform() {
    mapTransform.style.transform = `translate(${state.panX}px, ${state.panY}px) scale(${state.zoom})`;
    document.getElementById("zoomPct").textContent = `${Math.round(state.zoom * 100)}%`;
    updateScaleBar();
  }

  function updateScaleBar() {
    if (!state.sheet) return;
    const kmPerScreenPx = state.sheet.km_per_pixel / state.zoom;
    const targetKm = kmPerScreenPx * 90;
    const niceSteps = [50, 100, 200, 500, 1000, 2000, 5000, 10000];
    let best = niceSteps[0];
    for (const st of niceSteps) {
      if (Math.abs(st - targetKm) < Math.abs(best - targetKm)) best = st;
    }
    const barPx = Math.max(36, Math.min(150, Math.round(best / kmPerScreenPx)));
    document.getElementById("scaleBarLine").style.width = `${barPx}px`;
    document.getElementById("scaleBarText").textContent = `${fmtNum(best, 0)} km`;
  }

  // Draw Vector Overlays (Tectonic Drift Arrows, Wind Streamlines, Worldbuilding Labels & Brush Cursor!)
  function drawOverlays() {
    const w = overlayCanvas.width;
    const h = overlayCanvas.height;
    if (!w || !h) return;
    octx.clearRect(0, 0, w, h);

    const layer = document.getElementById("selLayer").value;

    // 1. Wind Streamlines
    if (document.getElementById("optWindArrows").checked || layer === "rain") {
      octx.save();
      octx.strokeStyle = "rgba(224, 242, 254, 0.58)";
      octx.fillStyle = "rgba(224, 242, 254, 0.72)";
      octx.lineWidth = 1.3;
      for (const [nx, ny, u, v] of state.windVectors) {
        const px = nx * w;
        const py = ny * h;
        const ex = px + u * 18;
        const ey = py + v * 18;
        octx.beginPath();
        octx.moveTo(px, py);
        octx.lineTo(ex, ey);
        octx.stroke();

        const ang = Math.atan2(ey - py, ex - px);
        octx.beginPath();
        octx.moveTo(ex, ey);
        octx.lineTo(ex - 5 * Math.cos(ang - 0.5), ey - 5 * Math.sin(ang - 0.5));
        octx.lineTo(ex - 5 * Math.cos(ang + 0.5), ey - 5 * Math.sin(ang + 0.5));
        octx.closePath();
        octx.fill();
      }
      octx.restore();
    }

    // 2. Tectonic Plate Drift Vectors
    if ((document.getElementById("optPlatesOverlay").checked || layer === "plates") && state.sheet?.plates) {
      octx.save();
      for (const pl of state.sheet.plates) {
        const px = pl.x * w;
        const py = pl.y * h;
        const ex = px + pl.vx * 24;
        const ey = py + pl.vy * 24;

        octx.beginPath();
        octx.arc(px, py, 3.5, 0, Math.PI * 2);
        octx.fillStyle = pl.is_continental ? "#fde047" : "#38bdf8";
        octx.fill();
        octx.strokeStyle = "#000";
        octx.lineWidth = 1;
        octx.stroke();

        octx.beginPath();
        octx.moveTo(px, py);
        octx.lineTo(ex, ey);
        octx.strokeStyle = "rgba(255,255,255,0.9)";
        octx.lineWidth = 1.8;
        octx.stroke();

        const ang = Math.atan2(ey - py, ex - px);
        octx.beginPath();
        octx.moveTo(ex, ey);
        octx.lineTo(ex - 6.5 * Math.cos(ang - 0.45), ey - 6.5 * Math.sin(ang - 0.45));
        octx.lineTo(ex - 6.5 * Math.cos(ang + 0.45), ey - 6.5 * Math.sin(ang + 0.45));
        octx.closePath();
        octx.fillStyle = "#fff";
        octx.fill();
      }
      octx.restore();
    }

    // 3. Worldbuilding Map Labels
    if (document.getElementById("optShowLabels").checked && state.markers.length > 0) {
      octx.save();
      octx.textAlign = "center";
      octx.textBaseline = "middle";
      for (const m of state.markers) {
        const mx = m.x * w;
        const my = m.y * h;
        if (m.category === "region" || m.category === "sea") {
          octx.font = m.category === "sea"
            ? 'italic 600 15px Georgia, "Times New Roman", serif'
            : '600 18px Georgia, "Times New Roman", serif';
          octx.lineWidth = 3.5;
          octx.strokeStyle = "rgba(8, 12, 20, 0.85)";
          octx.strokeText(m.name, mx, my);
          octx.fillStyle = m.category === "sea" ? "#bae6fd" : "#f8fafc";
          octx.fillText(m.name, mx, my);
        } else {
          octx.beginPath();
          octx.arc(mx, my, 3.8, 0, Math.PI * 2);
          octx.fillStyle = m.category === "magic" ? "#e879f9" : "#facc15";
          octx.fill();
          octx.lineWidth = 1.3;
          octx.strokeStyle = "#111";
          octx.stroke();

          octx.font = '600 12.5px "Segoe UI", sans-serif';
          octx.lineWidth = 3;
          octx.strokeStyle = "rgba(8, 12, 20, 0.88)";
          octx.strokeText(m.name, mx, my - 11);
          octx.fillStyle = m.category === "magic" ? "#f5d0fe" : "#ffffff";
          octx.fillText(m.name, mx, my - 11);
        }
      }
      octx.restore();
    }

    // 4. Live Brush / Wonder Placement Circle
    if (state.hoverNx >= 0 && state.hoverNy >= 0 && state.activeTool !== "navigate") {
      const cx = state.hoverNx * w;
      const cy = state.hoverNy * h;
      const minSide = Math.min(w, h);
      octx.save();
      if (state.activeTool.startsWith("sculpt_") || state.activeTool === "paint_fantasy") {
        const r = Number(document.getElementById("b_radius").value) * minSide;
        octx.beginPath();
        octx.arc(cx, cy, r, 0, Math.PI * 2);
        octx.strokeStyle = state.activeTool === "paint_fantasy" ? "#e879f9" : "#facc15";
        octx.lineWidth = 1.8;
        octx.stroke();
      } else if (state.activeTool === "place_wonder") {
        const r = Number(document.getElementById("w_radius").value) * minSide;
        octx.beginPath();
        octx.arc(cx, cy, r, 0, Math.PI * 2);
        octx.setLineDash([6, 4]);
        octx.strokeStyle = "#38bdf8";
        octx.lineWidth = 2;
        octx.stroke();
      }
      octx.restore();
    }
  }

  // Tool Selection
  function setActiveTool(tool) {
    state.activeTool = tool;
    document.querySelectorAll("[data-tool]").forEach((el) => {
      el.classList.toggle("active", el.dataset.tool === tool);
    });
    viewportCenter.classList.toggle("editing", tool !== "navigate");

    const pill = document.getElementById("toolStatusPill");
    if (tool === "navigate") {
      pill.classList.add("hidden");
    } else {
      pill.classList.remove("hidden");
      const names = {
        sculpt_land: "🏝 Pinceau Continent — Cliquez-glissez pour émerger des terres",
        sculpt_ocean: "🌊 Pinceau Mer — Cliquez-glissez pour creuser détroits et mers",
        sculpt_mountain: "⛰ Pinceau Montagnes — Cliquez-glissez pour élever une cordillère",
        sculpt_canyon: "⛏ Pinceau Rift / Canyon — Cliquez-glissez pour entailler le relief",
        sculpt_flatten: "〰 Pinceau Plaine — Cliquez-glissez pour aplanir en bassin",
        sculpt_erase: "🧽 Gomme Relief — Restaure le relief tectonique naturel",
        paint_fantasy: "✨ Pinceau Région Fantasy — Cliquez-glissez sur les continents",
        place_wonder: "☁ Merveille / Îles Volantes — Cliquez à l'emplacement souhaité",
        place_marker: "📍 Toponyme — Cliquez sur la carte pour poser le nom"
      };
      pill.textContent = names[tool] || "Mode Édition";
    }
    drawOverlays();
  }

  function eventToMapNorm(e) {
    const rect = mapImage.getBoundingClientRect();
    if (!rect.width || !rect.height) return { nx: 0, ny: 0, inside: false };
    const nx = (e.clientX - rect.left) / rect.width;
    const ny = (e.clientY - rect.top) / rect.height;
    return { nx, ny, inside: nx >= 0 && nx <= 1 && ny >= 0 && ny <= 1 };
  }

  async function flushStrokeBatch(previewFast) {
    if (state.strokeInFlight || state.strokeBatch.length === 0) return;
    state.strokeInFlight = true;
    const pts = state.strokeBatch.splice(0, state.strokeBatch.length);
    const pushUndo = state.strokeNeedsUndo;
    state.strokeNeedsUndo = false;

    const isFantasy = state.activeTool === "paint_fantasy";
    const modeMap = {
      sculpt_land: "land",
      sculpt_ocean: "ocean",
      sculpt_mountain: "mountain",
      sculpt_canyon: "canyon",
      sculpt_flatten: "flatten",
      sculpt_erase: "erase"
    };

    try {
      const res = await fetch("/api/stroke", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          kind: isFantasy ? "fantasy" : "sculpt",
          mode: modeMap[state.activeTool] || "land",
          region_code: state.selectedRegionCode,
          radius: Number(document.getElementById("b_radius").value),
          strength: Number(document.getElementById("b_strength").value),
          hardness: Number(document.getElementById("b_hardness").value),
          points: pts,
          push_undo: pushUndo,
          preview_fast: previewFast
        })
      });
      const data = await res.json();
      applyStatePayload(data);
      await refreshMapImage();
    } finally {
      state.strokeInFlight = false;
      if (state.strokeBatch.length > 0) {
        flushStrokeBatch(state.isPointerDown);
      }
    }
  }

  // Viewport Pointer Events
  viewportCenter.addEventListener("mousedown", async (e) => {
    if (e.button === 1 || (e.button === 0 && state.activeTool === "navigate")) {
      state.isPointerDown = true;
      state.lastClientX = e.clientX;
      state.lastClientY = e.clientY;
      viewportCenter.classList.add("panning");
      return;
    }
    if (e.button !== 0) return;

    const { nx, ny, inside } = eventToMapNorm(e);
    if (!inside) return;

    if (state.activeTool.startsWith("sculpt_") || state.activeTool === "paint_fantasy") {
      state.isPointerDown = true;
      state.strokeNeedsUndo = true;
      state.strokeBatch.push([nx, ny]);
      flushStrokeBatch(true);
    } else if (state.activeTool === "place_wonder") {
      const res = await fetch("/api/wonder", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          kind: state.selectedWonderKind,
          x: nx,
          y: ny,
          radius: Number(document.getElementById("w_radius").value),
          intensity: 88
        })
      });
      const data = await res.json();
      applyStatePayload(data);
      await refreshMapImage();
    } else if (state.activeTool === "place_marker") {
      const name = document.getElementById("markerName").value.trim();
      if (!name) return;
      const res = await fetch("/api/marker", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          name,
          category: document.getElementById("markerCat").value,
          x: nx,
          y: ny
        })
      });
      state.markers = await res.json();
      renderMarkerList();
      drawOverlays();
    }
  });

  window.addEventListener("mousemove", (e) => {
    const { nx, ny, inside } = eventToMapNorm(e);
    state.hoverNx = inside ? nx : -1;
    state.hoverNy = inside ? ny : -1;

    if (state.activeTool !== "navigate") {
      drawOverlays();
    }

    if (inside && !state.isPointerDown) {
      probeHoverCell(nx, ny);
    }

    if (!state.isPointerDown) return;

    if (viewportCenter.classList.contains("panning")) {
      state.panX += e.clientX - state.lastClientX;
      state.panY += e.clientY - state.lastClientY;
      state.lastClientX = e.clientX;
      state.lastClientY = e.clientY;
      applyTransform();
    } else if (inside && (state.activeTool.startsWith("sculpt_") || state.activeTool === "paint_fantasy")) {
      state.strokeBatch.push([nx, ny]);
      flushStrokeBatch(true);
    }
  });

  window.addEventListener("mouseup", () => {
    const wasSculpting =
      state.isPointerDown &&
      !viewportCenter.classList.contains("panning") &&
      (state.activeTool.startsWith("sculpt_") || state.activeTool === "paint_fantasy");

    state.isPointerDown = false;
    viewportCenter.classList.remove("panning");

    if (wasSculpting) {
      // Settle full HD FastScape erosion once brush stroke finishes (planetgen preview->HD pattern!)
      requestGenerate({ previewFast: false });
    }
  });

  viewportCenter.addEventListener("wheel", (e) => {
    e.preventDefault();
    const factor = e.deltaY < 0 ? 1.13 : 0.885;
    state.zoom = Math.max(0.25, Math.min(10.0, state.zoom * factor));
    applyTransform();
  }, { passive: false });

  async function probeHoverCell(nx, ny) {
    if (state.probeInFlight) return;
    state.probeInFlight = true;
    try {
      const res = await fetch(`/api/probe?x=${nx.toFixed(4)}&y=${ny.toFixed(4)}`);
      const pr = await res.json();
      const ns = pr.lat_deg >= 0 ? "N" : "S";
      const ew = pr.lon_deg >= 0 ? "E" : "O";
      document.getElementById("pr_coords").textContent = `${fmtNum(Math.abs(pr.lat_deg), 1)}° ${ns}, ${fmtNum(Math.abs(pr.lon_deg), 1)}° ${ew}`;
      document.getElementById("pr_biome").textContent = pr.biome_name;
      document.getElementById("pr_alt").textContent = `${pr.altitude_m >= 0 ? "+" : "−"}${fmtNum(Math.abs(pr.altitude_m), 0)} m`;
      document.getElementById("pr_slope").textContent = `${fmtNum(pr.slope_deg, 1)} °`;
      document.getElementById("pr_temp").textContent = `${fmtNum(pr.temperature_c, 1)} °C`;
      document.getElementById("pr_rain").textContent = pr.is_ocean ? "Océan" : `${fmtNum(pr.rainfall_mm, 0)} mm/an`;
      document.getElementById("pr_plate").textContent = `#${pr.plate_id} (${pr.plate_continental ? "Cont." : "Océan."})`;
    } finally {
      state.probeInFlight = false;
    }
  }

  function renderWonderList() {
    const box = document.getElementById("wonderList");
    box.innerHTML = "";
    const labels = {
      SkyIslands: "☁ Îles Volantes",
      ShatteredLands: "⚡ Terres Brisées",
      ArcaneMaelstrom: "🌀 Maelström",
      CelestialSpire: "🏔 Pic Céleste",
      ImpactCrater: "☄ Cratère Géant"
    };
    for (const w of state.wonders) {
      const div = document.createElement("div");
      div.className = "mini-item";
      div.innerHTML = `<span>${labels[w.kind] || w.kind}</span><button title="Supprimer">✕</button>`;
      div.querySelector("button").addEventListener("click", async () => {
        const res = await fetch("/api/wonder/delete", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ id: w.id })
        });
        const data = await res.json();
        applyStatePayload(data);
        await refreshMapImage();
      });
      box.appendChild(div);
    }
  }

  function renderMarkerList() {
    const box = document.getElementById("markerList");
    box.innerHTML = "";
    for (const m of state.markers) {
      const div = document.createElement("div");
      div.className = "mini-item";
      div.innerHTML = `<span>📍 ${m.name}</span><button title="Supprimer">✕</button>`;
      div.querySelector("button").addEventListener("click", async () => {
        const res = await fetch("/api/marker/delete", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ id: m.id })
        });
        state.markers = await res.json();
        renderMarkerList();
        drawOverlays();
      });
      box.appendChild(div);
    }
  }

  // Bind UI Controls
  document.querySelectorAll("[data-tool]").forEach((btn) => {
    btn.addEventListener("click", () => setActiveTool(btn.dataset.tool));
  });

  document.querySelectorAll(".mode-tab").forEach((tab) => {
    tab.addEventListener("click", () => {
      document.querySelectorAll(".mode-tab").forEach((t) => t.classList.remove("active"));
      tab.classList.add("active");
      const sec = document.getElementById(tab.dataset.focusSection);
      if (sec) {
        sec.open = true;
        sec.scrollIntoView({ behavior: "smooth", block: "start" });
      }
      if (tab.dataset.focusSection === "sec-manual") setActiveTool("sculpt_land");
      else if (tab.dataset.focusSection === "sec-fantasy") setActiveTool("paint_fantasy");
      else setActiveTool("navigate");
    });
  });

  document.querySelectorAll("#fantasyRegionBtns .f-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      document.querySelectorAll("#fantasyRegionBtns .f-btn").forEach((b) => b.classList.remove("active"));
      btn.classList.add("active");
      state.selectedRegionCode = Number(btn.dataset.region);
      setActiveTool("paint_fantasy");
    });
  });

  document.querySelectorAll("#wonderBtns .w-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      document.querySelectorAll("#wonderBtns .w-btn").forEach((b) => b.classList.remove("active"));
      btn.classList.add("active");
      state.selectedWonderKind = btn.dataset.wonder;
      setActiveTool("place_wonder");
    });
  });

  // Live preview while dragging sliders, full HD FastScape simulation on release!
  const paramSliders = [
    "p_radius_km", "p_density", "p_world_age", "p_continents_share",
    "p_frequency", "p_octaves", "p_warp", "p_ridged", "p_mountain_height", "p_bump",
    "p_tectonics", "p_plate_count", "p_sim_strength", "p_calanques", "p_canyons", "p_volcanoes", "p_craters",
    "p_sea_level", "p_river_density", "p_lake_abundance", "p_reefs", "p_depth_fade",
    "p_eq_temp", "p_pole_temp", "p_lapse_rate", "p_rain_shadow", "p_moisture", "p_seasonality",
    "p_regional", "p_biolum", "p_urban"
  ];
  for (const id of paramSliders) {
    const el = document.getElementById(id);
    el.addEventListener("input", () => {
      updateSliderReadouts();
      requestGenerate({ previewFast: true });
    });
    el.addEventListener("change", () => {
      updateSliderReadouts();
      requestGenerate({ previewFast: false });
    });
  }

  ["b_radius", "b_strength", "b_hardness", "w_radius"].forEach((id) => {
    document.getElementById(id).addEventListener("input", () => {
      updateSliderReadouts();
      drawOverlays();
    });
  });

  const paramChecksAndColors = [
    "p_simulated_hd", "p_carve_faults", "p_continent_count", "p_molten_seas", "p_ice_caps",
    "c_shallow_sea", "c_deep_sea", "c_beach", "c_lowland_dry", "c_lowland_wet",
    "c_tropical", "c_desert", "c_highland", "c_rock", "c_snow"
  ];
  for (const id of paramChecksAndColors) {
    document.getElementById(id).addEventListener("change", (e) => {
      if (id === "p_continent_count" && e.target.value === "0") {
        setActiveTool("sculpt_land");
      }
      requestGenerate({ previewFast: false });
    });
  }

  // Archetype Catalogue selector
  document.getElementById("selectArchetype").addEventListener("change", (e) => {
    const arch = e.target.value;
    if (arch === "vierge") setActiveTool("sculpt_land");
    requestGenerate({ skipParams: true, archetype: arch, resetEdits: arch === "vierge" });
  });

  document.getElementById("btnRandomWorld").addEventListener("click", () => {
    const opts = Array.from(document.querySelectorAll("#selectArchetype option"))
      .map((o) => o.value)
      .filter((v) => v !== "vierge" && v !== "volcanique");
    const pick = opts[Math.floor(Math.random() * opts.length)];
    document.getElementById("selectArchetype").value = pick;
    requestGenerate({ skipParams: true, archetype: pick, randomSeed: true, resetEdits: true });
  });

  document.getElementById("btnRegenSameType").addEventListener("click", () => {
    requestGenerate({ randomSeed: true, resetEdits: true });
  });

  document.getElementById("btnRerollColors").addEventListener("click", () => {
    requestGenerate({ rerollColors: true });
  });

  document.getElementById("btnLoadSeed").addEventListener("click", () => requestGenerate({ previewFast: false }));
  document.getElementById("inputSeed").addEventListener("keydown", (e) => {
    if (e.key === "Enter") requestGenerate({ previewFast: false });
  });
  document.getElementById("btnCopySeed").addEventListener("click", () => {
    navigator.clipboard?.writeText(document.getElementById("sh_code").textContent);
  });

  // Undo & Clear Edits
  async function triggerUndo() {
    const res = await fetch("/api/undo", { method: "POST" });
    const data = await res.json();
    applyStatePayload(data);
    await refreshMapImage();
  }
  document.getElementById("btnUndo").addEventListener("click", triggerUndo);
  window.addEventListener("keydown", (e) => {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "z") {
      e.preventDefault();
      triggerUndo();
    }
  });

  document.getElementById("btnClearSculpt").addEventListener("click", async () => {
    await fetch("/api/clear_sculpt", { method: "POST" });
    await requestGenerate({ skipParams: true });
  });

  document.getElementById("btnClearRegions").addEventListener("click", async () => {
    await fetch("/api/clear_regions", { method: "POST" });
    await requestGenerate({ skipParams: true });
  });

  // Geological Age Evolution Player
  document.getElementById("btnPlayAges").addEventListener("click", () => {
    const btn = document.getElementById("btnPlayAges");
    if (state.playingAges) {
      state.playingAges = false;
      clearTimeout(state.ageTimer);
      btn.textContent = "▶ Évoluer";
      requestGenerate({ previewFast: false });
      return;
    }
    state.playingAges = true;
    btn.textContent = "⏸ Pause";
    const slider = document.getElementById("p_world_age");
    if (Number(slider.value) >= 490) slider.value = 0;

    async function tick() {
      if (!state.playingAges) return;
      let next = Number(slider.value) + 15;
      if (next >= 500) {
        slider.value = 500;
        updateSliderReadouts();
        state.playingAges = false;
        btn.textContent = "▶ Évoluer";
        await requestGenerate({ previewFast: false });
        return;
      }
      slider.value = next;
      updateSliderReadouts();
      await requestGenerate({ previewFast: true });
      if (state.playingAges) {
        state.ageTimer = setTimeout(tick, 40);
      }
    }
    tick();
  });

  // View & Layer Options (instant multi-core Rust rerender!)
  ["selLayer", "optLayerOpacity", "selProjection", "optHillshade", "optGraticule", "optPlatesOverlay", "optContours"].forEach((id) => {
    document.getElementById(id).addEventListener("input", () => requestRenderOpts());
  });
  ["optWindArrows", "optShowLabels"].forEach((id) => {
    document.getElementById(id).addEventListener("change", () => drawOverlays());
  });

  // Zoom Buttons
  document.getElementById("btnZoomIn").addEventListener("click", () => {
    state.zoom = Math.min(10, state.zoom * 1.22);
    applyTransform();
  });
  document.getElementById("btnZoomOut").addEventListener("click", () => {
    state.zoom = Math.max(0.25, state.zoom / 1.22);
    applyTransform();
  });
  document.getElementById("btnZoomFit").addEventListener("click", fitViewport);
  window.addEventListener("resize", fitViewport);

  // Export PNG & Save/Load JSON
  function exportHighResPNG() {
    const w = document.getElementById("selExportWidth").value || "2048";
    window.location.href = `/api/export_png?width=${w}`;
  }
  document.getElementById("btnExportPNG").addEventListener("click", exportHighResPNG);
  document.getElementById("btnQuickExport").addEventListener("click", exportHighResPNG);

  document.getElementById("btnSaveJSON").addEventListener("click", () => {
    window.location.href = "/api/project.json";
  });
  document.getElementById("btnLoadJSON").addEventListener("click", () => {
    document.getElementById("fileLoadJSON").click();
  });
  document.getElementById("fileLoadJSON").addEventListener("change", async (e) => {
    const f = e.target.files[0];
    if (!f) return;
    const txt = await f.text();
    const res = await fetch("/api/project.json", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: txt
    });
    const data = await res.json();
    applyStatePayload(data);
    await refreshMapImage();
    e.target.value = "";
  });

  // Initial Boot
  (async function boot() {
    const res = await fetch("/api/state");
    const data = await res.json();
    applyStatePayload(data);
    await refreshMapImage();
    fitViewport();
  })();
})();
