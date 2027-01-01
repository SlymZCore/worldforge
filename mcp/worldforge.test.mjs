// node --test mcp/worldforge.test.mjs
import test from "node:test";
import assert from "node:assert/strict";
import { summary, merge, nextWorld } from "./worldforge.mjs";

test("the sketch & the strokes never reach Claude", () => {
  const out = summary({
    version: 2,
    params: { seed: "a", sketch: { runs: "m".repeat(9999) }, edits: [{}, {}] },
    stats: { cell_count: 1, stages: [{}] },
  });
  assert.deepEqual(out, { version: 2, params: { seed: "a" }, dessin: true, retouches: 2, stats: { cell_count: 1 } });
});

test("only the given settings change", () => {
  const base = { planet: { radius_km: 6371, land_fraction: 0.3 }, seed: "a" };
  assert.deepEqual(merge(base, { planet: { land_fraction: 0.5 } }), { planet: { radius_km: 6371, land_fraction: 0.5 }, seed: "a" });
  assert.equal(merge(base, undefined), base);
});

test("hand work about to be dropped is noticed", () => {
  const current = { seed: "a", edits: [{}], sketch: { runs: "m" } };
  assert.equal(nextWorld(current, current, { graine: "b" }).lost, true);
  assert.equal(current.edits.length, 1);
  assert.equal(nextWorld(current, { seed: "a" }, { prereglage: "x" }).lost, true);
  assert.equal(nextWorld(current, current, { params: { seed: "a" } }).lost, false);
});
