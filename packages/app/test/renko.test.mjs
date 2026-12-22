import assert from "node:assert/strict";
import { test } from "node:test";
import { asRenko, autoBrick, baseTimeframe, parseRenko, renkoBars, renkoTimeframe } from "../src/renko";

const bars = (closes, step = 86400) => {
  const f = (g) => Float64Array.from(closes, g);
  return { symbol: "X", detail: "NSE", utcOffsetSecs: 0, time: f((_, i) => i * step), open: f((c) => c), high: f((c) => c + 1), low: f((c) => c - 1), close: f((c) => c), volume: f(() => 100) };
};

test("bricks follow whole moves and need two to turn", () => {
  const r = renkoBars(bars([100, 104, 109, 110, 131, 121, 110, 109]), 10);
  // 110; then 120 and 130 on one bar; 121 is not enough to turn, 110 is, by one brick.
  assert.deepEqual([...r.open], [100, 110, 120, 120]);
  assert.deepEqual([...r.close], [110, 120, 130, 110]);
  assert.deepEqual([...r.time], [3, 4, 4 + 1 / 86400, 6].map((x) => Math.round(x * 86400)));
  assert.deepEqual([...r.volume], [400, 50, 50, 200]);
  assert.deepEqual([...r.high], [110, 120, 130, 120]);
});

test("small bricks do not drift, and each has its own time", () => {
  const closes = Array.from({ length: 3000 }, (_, i) => 50 + Math.sin(i / 9) * 3 + i / 500);
  const r = renkoBars(bars(closes), 0.1);
  for (let i = 1; i < r.time.length; i++) {
    assert.ok(r.time[i] > r.time[i - 1]);
    const same = r.close[i] > r.open[i] === r.close[i - 1] > r.open[i - 1];
    assert.ok(Math.abs(r.open[i] - (same ? r.close[i - 1] : r.open[i - 1])) < 1e-9);
    assert.ok(Math.abs(r.close[i] * 10 - Math.round(r.close[i] * 10)) < 1e-9);
  }
  // A gap worth more bricks than the seconds in a bar runs on into the next one.
  const gap = renkoBars(bars([100, 110, 111], 60), 0.1).time;
  assert.deepEqual([gap.length, gap[0], gap[99], gap[100]], [110, 60, 159, 160]);
  assert.throws(() => renkoBars(bars([100, 200], 60), 0.00001), /too small/);
  assert.equal(renkoBars(bars([]), 1).time.length, 0);
});

test("the timeframe text", () => {
  assert.deepEqual(parseRenko("renko:auto:1d"), { size: null, base: "1d" });
  assert.deepEqual(parseRenko("renko:2.5:"), { size: 2.5, base: "" });
  for (const bad of ["1d", "", "renko:0:1d", "renko:x:1d", "range:5"]) assert.equal(parseRenko(bad), null);
  assert.equal(renkoTimeframe({ size: 25, base: "15m" }), "renko:25:15m");
  assert.equal(baseTimeframe("renko:25:15m"), "15m");
  assert.equal(baseTimeframe("range:5"), "range:5");
  const flat = bars(Array(20).fill(100));
  assert.equal(autoBrick(flat), 2);
  assert.equal(asRenko(flat, "1d"), flat);
});
