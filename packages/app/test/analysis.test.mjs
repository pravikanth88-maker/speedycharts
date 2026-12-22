import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { addDrawings, addRevision, diffDocs, diffView, levelStatus, makePattern, parseAnalysis, placePattern, revisionAt, serializeAnalysis } from "../src/analysis.ts";

const doc = readFileSync(new URL("../../../docs/formats/fcanalysis.md", import.meta.url), "utf8");
const example = /```json\r?\n([\s\S]*?)```/.exec(doc)[1];

const line = (id, price, extra = {}) => ({ id, kind: "horizontal_line", points: [{ time: 100, price }], color: "#ffffff", width: 1, dashed: false, text: "", layer: 1, ...extra });
const layers = [{ id: 1, name: "Main", visible: true, locked: false, color: "#fff" }];
const drawings = (...d) => ({ version: 1, layers, drawings: d });
const rev = (day, time, close, levels, ...d) => ({ at: `2026-12-${day}T10:00:00Z`, note: "", text: "", view: { timeframe: "1d", from: 0, to: 1 }, lastBar: { time, close }, levels, drawings: drawings(...d) });
const make = (...revisions) => ({ type: "speedycharts.analysis", version: 1, id: "a", title: "T", author: "", tags: [], instrument: { exchange: "nse", symbol: "X" }, revisions });
/** Bars 100, 101, … from [high, low, close]. */
const bars = (rows) => ({ time: Float64Array.from(rows, (_, i) => 100 + i), high: Float64Array.from(rows, (r) => r[0]), low: Float64Array.from(rows, (r) => r[1]), close: Float64Array.from(rows, (r) => r[2]) });

test("the documented example opens and is written back the same", () => {
  const a = parseAnalysis(example);
  assert.equal(serializeAnalysis(a), `${JSON.stringify(JSON.parse(example), null, 2)}\n`);
  assert.throws(() => parseAnalysis(example.replace('"at": "', '"at": "x')), /Revision 1/);
  assert.throws(() => parseAnalysis("[]"), /not a SpeedyCharts/);
});

test("three revisions survive a file, and time finds the right one", () => {
  let a = make(rev("01", 100, 50, [], line(1, 60)));
  a = addRevision(a, rev("05", 104, 52, [], line(1, 61)));
  a = addRevision(a, rev("09", 108, 55, [], line(1, 61), line(2, 40)));
  assert.deepEqual(parseAnalysis(serializeAnalysis(a)), a);
  const at = (s) => revisionAt(a, Date.parse(s));
  assert.deepEqual([at("2026-11-01"), at("2026-12-05T09:00:00Z"), at("2026-12-06"), at("2027-01-01")], [0, 0, 1, 2]);
});

test("differences between revisions", () => {
  const from = drawings(line(1, 60), line(2, 40), line(3, 30));
  // Field order is not a difference; a colour is.
  const same = Object.fromEntries(Object.entries(line(1, 60)).reverse());
  const to = drawings(same, line(2, 41), line(4, 70));
  const d = diffDocs(from, to);
  assert.deepEqual([d.added.map((x) => x.id), d.removed.map((x) => x.id), d.moved.map((x) => x.to.id), d.changed.length], [[4], [3], [2], 0]);
  assert.equal(diffDocs(from, drawings(line(1, 60, { color: "#000000" }), line(2, 40), line(3, 30))).changed.length, 1);
  const v = diffView(from, to);
  assert.equal(v.drawings.length, 5);
  assert.equal(new Set(v.drawings.map((x) => x.id)).size, 5);
  assert.ok(v.layers.every((l) => l.locked));
});

test("targets, stops and what came first", () => {
  const levels = [
    { drawing: 1, kind: "target" },
    { drawing: 2, kind: "target" },
    { drawing: 3, kind: "stop" },
  ];
  const a = make(rev("01", 101, 50, levels, line(1, 55), line(2, 70), line(3, 45)));
  // Bar 100 passed 55 before the analysis: it does not count.
  const b = [[56, 49, 50], [51, 49, 50], [54, 49, 53], [56, 50, 55], [56, 44, 46], [75, 46, 74]];
  const states = (n) => levelStatus(a, 0, bars(b.slice(0, n)), []).map((s) => [s.state, s.when]);
  assert.deepEqual(states(3), [["open", null], ["open", null], ["open", null]]);
  assert.deepEqual(states(6), [["hit", 103], ["missed", 104], ["broken", 104]]);
  // A bar that reaches both: the stop counts.
  assert.deepEqual(levelStatus(a, 0, bars([b[0], b[1], [80, 40, 60]]), []).map((s) => s.state), ["missed", "missed", "broken"]);
});

test("a level counts from when it was last moved", () => {
  const t = [{ drawing: 1, kind: "target" }];
  const a = make(rev("01", 100, 50, t, line(1, 55)), rev("02", 102, 50, t, line(1, 60)), rev("03", 103, 50, t, line(1, 60)));
  const [s] = levelStatus(a, 2, bars([[50, 50, 50], [61, 50, 50], [50, 50, 50], [60, 50, 50]]), []);
  assert.deepEqual([s.since, s.state, s.when], [102, "hit", 103]);
});

test("a split after the analysis moves its levels with the prices", () => {
  const a = make(rev("01", 101, 1000, [{ drawing: 1, kind: "target" }], line(1, 1200)));
  // 1:5 split at bar 102: earlier bars are shown at a fifth.
  const [s] = levelStatus(a, 0, bars([[200, 200, 200], [200, 200, 200], [210, 200, 205], [241, 205, 240]]), [{ until: 102, mul: 0.2, add: 0 }]);
  assert.deepEqual([s.low, s.state, s.when], [240, "hit", 103]);
});

test("imported drawings land on their own layers", () => {
  const merged = addDrawings(drawings(line(1, 1), line(2, 2)), drawings(line(1, 9)), "Asha");
  assert.deepEqual(merged.drawings.map((d) => [d.id, d.layer]), [[1, 1], [2, 1], [3, 2]]);
  assert.equal(merged.layers[1].name, "Asha: Main");
});

test("a pattern keeps its shape in bars and percent", async () => {
  // An axis of 10 s bars, and another of 60 s bars.
  const axis = (step, last) => [async (t) => t.map((x) => (x ?? last) / step), async (i) => i.map((x) => x * step)];
  const [index] = axis(10, 0);
  const zone = { ...line(1, 0), kind: "rectangle", points: [{ time: 100, price: 50 }, { time: 130, price: 55 }] };
  const p = await makePattern("Zone", [zone], index);
  const [i2, t2] = axis(60, 600);
  const [d] = await placePattern(JSON.parse(JSON.stringify(p)), null, 200, i2, t2);
  assert.deepEqual(d.points.map((q) => [q.time, Math.round(q.price * 1e6) / 1e6]), [[600, 200], [780, 220]]);
  await assert.rejects(makePattern("Empty", [], index), /Draw or select/);
});
