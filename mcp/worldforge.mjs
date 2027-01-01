// MCP server (stdio, no dependency) between Claude and a running WorldForge.
// The page's API sends back the whole sketch & all strokes: they are left out here, they would cost ~25k tokens a call.
import { createInterface } from "node:readline";
import { pathToFileURL } from "node:url";

const BASE = `http://127.0.0.1:${process.env.WORLDFORGE_PORT || 8088}`;

async function call(path, { method = "GET", body } = {}) {
  let res;
  try {
    res = await fetch(BASE + path, { method, body: body && JSON.stringify(body) });
  } catch {
    throw new Error(`WorldForge ne répond pas sur ${BASE} : lance-le, puis réessaie.`);
  }
  if (res.ok) return res;
  const { error } = await res.json().catch(() => ({}));
  throw Object.assign(new Error(error ?? `erreur ${res.status}`), { status: res.status });
}
const json = async (path, options) => (await call(path, options)).json();

export function summary({ version, params, stats }) {
  const { sketch, edits = [], ...rest } = params;
  const { stages, ...numbers } = stats;
  return { version, params: rest, dessin: Boolean(sketch), retouches: edits.length, stats: numbers };
}

export function merge(base, over) {
  if (!over || typeof over !== "object" || Array.isArray(over)) return over ?? base;
  const out = { ...base };
  for (const [key, value] of Object.entries(over)) out[key] = merge(base?.[key], value);
  return out;
}

// The settings to ask for, and whether the world on screen holds hand work that they drop.
export function nextWorld(current, base, { prereglage, graine, params }) {
  const wanted = { ...merge(base, params) }; // a copy: merge may hand back `current` itself
  if (graine) wanted.seed = graine;
  if (prereglage || graine) delete wanted.edits;
  const lost = Boolean((current.edits?.length && !wanted.edits?.length) || (current.sketch && !wanted.sketch));
  return { wanted, lost };
}

// Rivers & lakes of a changed ground are worked out by whoever asks for it; an open window may do so first.
async function refine(world) {
  if (!world.draft) return world;
  try {
    return await json(`/api/generate?of=${world.version}`, { method: "POST", body: world.params });
  } catch (error) {
    if (error.status !== 409) throw error;
    return json("/api/state");
  }
}

// The server takes the whole list of strokes: `change` starts from the current one, so that none is lost.
async function edit(change) {
  for (let refused = 0; ; refused++) {
    const world = await json("/api/state");
    const edits = change(world.params.edits ?? []);
    try {
      const after = await json(`/api/edit?ver=${world.version}`, { method: "POST", body: edits });
      return summary(await refine(after));
    } catch (error) {
      if (error.status !== 409 || refused >= 3) throw error;
    }
  }
}

async function save(name) {
  const { version } = await json("/api/state");
  const view = { lat: 0, lon: 0, altitude: 1.75, heading: 0, pitch: 0, roll: 0 };
  return json(`/api/save?ver=${version}`, { method: "PUT", body: { name, layer: "physical", view } });
}

const TOOL_NAMES = ["raise", "smooth", "rough", "trees", "grass", "rocks", "snow", "sand", "lake", "biome"];
const BIOMES = ["PolarIce", "Tundra", "BorealForest", "TemperateForest", "TemperateGrassland", "ColdDesert",
  "Mediterranean", "SubtropicalDesert", "XericShrubland", "Savanna", "TropicalSeasonalForest", "TropicalRainforest"];
const object = (properties, required = []) => ({ type: "object", properties, required });
const number = (description) => ({ type: "number", description });

const tools = {
  etat: {
    description: "Paramètres et statistiques du monde affiché.",
    inputSchema: object({}),
    run: async () => summary(await json("/api/state")),
  },
  prereglages: {
    description: "Préréglages disponibles pour generer.",
    inputSchema: object({}),
    run: async () => (await json("/api/presets")).map(({ id, name, description }) => ({ id, name, description })),
  },
  generer: {
    description: "Génère un monde. `prereglage` ou `graine` font une nouvelle planète, sans les retouches (et sans le dessin avec `prereglage`) : l'ancienne est d'abord sauvegardée s'il y a quelque chose à perdre. `params` change seulement les champs donnés, mêmes noms que dans etat.",
    inputSchema: object({
      prereglage: { type: "string" },
      graine: { type: "string" },
      params: { type: "object", description: 'Par ex. {"planet":{"land_fraction":0.4},"climate":{"temp_offset_c":-5}}' },
    }),
    run: async ({ prereglage, graine, params }) => {
      const current = (await json("/api/state")).params;
      let base = current;
      if (prereglage) {
        const presets = await json("/api/presets");
        const found = presets.find((p) => p.id === prereglage);
        if (!found) throw new Error(`Préréglage inconnu. Choix : ${presets.map((p) => p.id).join(", ")}`);
        base = { ...found.params, mesh: current.mesh };
      }
      const { wanted, lost } = nextWorld(current, base, { prereglage, graine, params });
      const backup = lost ? await save(`Avant Claude (${new Date().toLocaleString("fr-FR")})`) : undefined;
      const world = summary(await json("/api/generate", { method: "POST", body: wanted }));
      return { ...world, sauvegarde_de_l_ancien: backup };
    },
  },
  peindre: {
    description: "Ajoute des coups de pinceau au monde. amount : raise en mètres (-6000 à 6000) ; smooth et rough 0 à 1 ; les autres -1 (aucun) à 1 (maximum).",
    inputSchema: object({
      coups: {
        type: "array",
        items: object({
          tool: { type: "string", enum: TOOL_NAMES },
          radius_km: number("0.2 à 5000"),
          hardness: number("0 à 1 : part du rayon à plein effet"),
          amount: number(""),
          biome: { type: "string", enum: BIOMES, description: "Pour tool=biome" },
          path: { type: "array", description: "Points [latitude, longitude] en degrés", items: { type: "array", items: { type: "number" } } },
        }, ["tool", "radius_km", "hardness", "amount", "path"]),
      },
    }, ["coups"]),
    run: ({ coups }) => edit((edits) => [...edits, ...coups]),
  },
  annuler: {
    description: "Enlève les derniers coups de pinceau, qu'ils viennent de Claude ou de l'utilisateur.",
    inputSchema: object({ nombre: { type: "integer", minimum: 1 } }, ["nombre"]),
    run: ({ nombre }) => {
      if (!(Number.isInteger(nombre) && nombre > 0)) throw new Error("nombre doit être un entier positif");
      return edit((edits) => edits.slice(0, -nombre));
    },
  },
  sonder: {
    description: "Altitude, climat, biome et roches d'un point.",
    inputSchema: object({ lat: number("degrés"), lon: number("degrés") }, ["lat", "lon"]),
    run: async ({ lat, lon }) => {
      const here = await json(`/api/probe?lat=${Number(lat)}&lon=${Number(lon)}`);
      here.rock.layers = here.rock.layers.slice(0, 4).map(({ color, ...layer }) => layer);
      return here;
    },
  },
  voir_carte: {
    description: "Image de toute la planète en projection équirectangulaire : longitude -180 à 180 de gauche à droite, latitude 90 à -90 de haut en bas.",
    inputSchema: object({
      calque: { type: "string", description: "physical (défaut), elevation, biomes, temperature, precipitation, hydrology, plates, koppen…" },
      largeur: { type: "integer", description: "512 à 2048, défaut 1024 ; coûte plus de tokens en grand" },
    }),
    run: async ({ calque = "physical", largeur = 1024 }) => {
      const width = Math.min(2048, Math.max(512, Math.round(largeur) || 1024));
      const res = await call(`/api/flat-map?projection=equirectangular&layer=${encodeURIComponent(calque)}&width=${width}&height=${width / 2 | 0}`);
      return { image: Buffer.from(await res.arrayBuffer()).toString("base64") };
    },
  },
  sauvegarder: {
    description: "Garde le monde affiché dans les mondes de l'utilisateur.",
    inputSchema: object({ nom: { type: "string" } }, ["nom"]),
    run: async ({ nom }) => ({ id: await save(nom) }),
  },
};

async function answer(method, params) {
  if (method === "initialize") {
    return { protocolVersion: params.protocolVersion, capabilities: { tools: {} }, serverInfo: { name: "worldforge", version: "1.0.0" } };
  }
  if (method === "ping") return {};
  if (method === "tools/list") {
    return { tools: Object.entries(tools).map(([name, { description, inputSchema }]) => ({ name, description, inputSchema })) };
  }
  if (method === "tools/call") {
    try {
      const tool = Object.hasOwn(tools, params.name) && tools[params.name];
      if (!tool) throw new Error(`Outil inconnu : ${params.name}`);
      const result = await tool.run(params.arguments ?? {});
      const content = result.image
        ? { type: "image", data: result.image, mimeType: "image/png" }
        : { type: "text", text: JSON.stringify(result) };
      return { content: [content] };
    } catch (error) {
      return { content: [{ type: "text", text: error.message }], isError: true };
    }
  }
  throw Object.assign(new Error(`Method not found: ${method}`), { code: -32601 });
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  // One at a time: two strokes sent together would each miss the other.
  let turn = Promise.resolve();
  createInterface({ input: process.stdin }).on("line", (line) => {
    turn = turn.then(async () => {
      let message;
      try { message = JSON.parse(line); } catch { return; }
      const { id, method, params } = message;
      if (id === undefined) return; // notification
      let reply;
      try { reply = { result: await answer(method, params ?? {}) }; }
      catch (error) { reply = { error: { code: error.code ?? -32603, message: error.message } }; }
      process.stdout.write(JSON.stringify({ jsonrpc: "2.0", id, ...reply }) + "\n");
    });
  });
}
