import assert from "node:assert/strict";
import { test } from "node:test";
import { change, percentText, sentence } from "../src/base";
import { treemap } from "../src/board";
import { drawingsOf, indicatorsOf, intervalOf } from "../src/chart";
import { rangeOf } from "../src/light";
import { parseBars, parseQuote, providerFor, registerProvider } from "../src/provider";

test("the package can be imported without a DOM", async () => {
  await import("../src/index");
});

test("quotes from a server are checked", () => {
  const q = parseQuote({ symbol: "NSE:X", last: "101", prevClose: 100, time: 5, state: "nonsense", open: "x" }, "example.com");
  assert.deepEqual(q, { symbol: "NSE:X", last: 101, prevClose: 100, time: 5, state: "eod", source: "example.com", basis: "day" });
  for (const bad of [null, {}, { symbol: "X", last: "a", time: 1 }, { symbol: "X", last: 1 }]) assert.equal(parseQuote(bad, "s"), null);
  assert.equal(change(q).percent, 1);
  assert.equal(percentText(-0.5), "−0.50%");
  assert.match(sentence(q), /^NSE:X: 101\.00, up 1\.00 percent \(example\.com · end of day/);
});

test("bars must have whole columns", () => {
  const b = parseBars({ time: [1], open: [1], high: [2], low: [0], close: [1], state: "delayed" }, "s");
  assert.equal(b.state, "delayed");
  assert.throws(() => parseBars({ time: [1, 2], open: [1], high: [2], low: [0], close: [1] }, "s"));
  assert.throws(() => parseBars(null, "s"));
});

test("a symbol finds its provider", () => {
  const p = { getQuotes: async () => [], getBars: async () => null };
  registerProvider("mine", p);
  assert.equal(providerFor("X", "provider:mine"), p);
  assert.throws(() => providerFor("X", "provider:other"));
  assert.throws(() => providerFor("X", null));
});

test("chart attributes", () => {
  assert.deepEqual(intervalOf("1D"), { name: "1d", secs: 86_400 });
  assert.deepEqual(intervalOf("5m"), { name: "5m", secs: 300 });
  assert.deepEqual(intervalOf("1M"), { name: "1M", secs: 2_592_000 });
  assert.equal(intervalOf("junk").name, "1d");
  assert.deepEqual(indicatorsOf("EMA:20, rsi,macd:12:26:9"), [{ kind: "ema", params: [20] }, { kind: "rsi" }, { kind: "macd", params: [12, 26, 9] }]);
  assert.equal(rangeOf("nope").interval, rangeOf("1M").interval);
  const doc = drawingsOf(JSON.stringify({ type: "speedycharts.analysis", revisions: [{ drawings: { layers: [{ id: 1, locked: false }], drawings: [] } }] }));
  assert.equal(JSON.parse(doc).layers[0].locked, true);
  assert.throws(() => drawingsOf("{}"));
});

test("heatmap tiles fill the box and keep their shares", () => {
  const sizes = [6, 6, 4, 3, 2, 2, 1];
  const t = treemap(sizes, { x: 0, y: 0, w: 600, h: 400 });
  assert.equal(t.length, 7);
  t.forEach((r, i) => assert.ok(Math.abs(r.w * r.h - (sizes[i] / 24) * 240_000) < 1e-6));
  for (const r of t) assert.ok(r.x >= -1e-9 && r.y >= -1e-9 && r.x + r.w <= 600 + 1e-6 && r.y + r.h <= 400 + 1e-6 && Math.max(r.w / r.h, r.h / r.w) < 4);
  assert.deepEqual(treemap([], { x: 0, y: 0, w: 1, h: 1 }), []);
});
