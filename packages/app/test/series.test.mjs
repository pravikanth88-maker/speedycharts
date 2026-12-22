import assert from "node:assert/strict";
import test from "node:test";
import { adjustSplits, continuousFutures, convertDrawings, futuresName, toShown, toTraded } from "../src/series.ts";

const DAY = 86_400;
const T0 = Date.UTC(2026, 0, 5) / 1000;
const daily = (closes, first = 0) => {
  const f = (g) => Float64Array.from(closes, g);
  return {
    symbol: "X",
    detail: "NFO · 1D",
    utcOffsetSecs: 19_800,
    time: f((_, i) => T0 + (first + i) * DAY),
    open: f((c) => c),
    high: f((c) => c * 1.01),
    low: f((c) => c * 0.99),
    close: f((c) => c),
    volume: f(() => 100),
  };
};
const near = (a, b) => assert.ok(Math.abs(a - b) < 1e-9 * Math.max(1, Math.abs(b)), `${a} is not ${b}`);

test("two splits: older bars are scaled through both, the newest stay as traded", () => {
  const { data, basis, marks } = adjustSplits(daily([1000, 1010, 505, 500, 100, 101]));
  assert.deepEqual([...data.close].map((v) => Math.round(v * 100) / 100), [100, 101, 101, 100, 100, 101]);
  assert.deepEqual([...data.volume].map(Math.round), [1000, 1000, 500, 500, 100, 100]);
  assert.deepEqual(marks.map((m) => m.text), ["Split 1:2", "Split 1:5"]);
  near(toShown(basis, T0, 1000), 100);
  near(toTraded(basis, T0 + 2 * DAY, 101), 505);
  near(toShown(basis, T0 + 9 * DAY, 7), 7);
});

test("a crash or one bad open is not a split", () => {
  assert.equal(adjustSplits(daily([100, 80, 79])).basis.length, 0);
  const bad = daily([100, 100, 100]);
  bad.open[1] = 50;
  assert.equal(adjustSplits(bad).basis.length, 0);
});

test("futures names", () => {
  assert.deepEqual(futuresName("NIFTY26DECFUT"), { root: "NIFTY", month: 2026 * 12 + 11 });
  assert.equal(futuresName("CRUDEOIL27JANFUT").root, "CRUDEOIL");
  assert.equal(futuresName("RELIANCE"), null);
  assert.equal(futuresName("X26ABCFUT"), null);
});

const contracts = () => [
  { name: "A", data: daily([100, 101, 102]) }, // days 0-2
  { name: "B", data: daily([111, 112, 113, 114, 115], 1) }, // days 1-5, 112 when A ends at 102
  { name: "C", data: daily([125, 126, 127], 5) }, // days 5-7, 125 when B ends at 115
  { name: "D", data: daily([140], 7) }, // also trading on the newest day: not reached
];

test("continuous futures roll at expiry and close the gaps", () => {
  const diff = continuousFutures(contracts(), "difference", 0, "X");
  assert.deepEqual([...diff.data.time].map((t) => (t - T0) / DAY), [0, 1, 2, 3, 4, 5, 6, 7]);
  assert.deepEqual([...diff.data.close], [120, 121, 122, 123, 124, 125, 126, 127]);
  assert.deepEqual(diff.marks.map((m) => [(m.time - T0) / DAY, m.text]), [[3, "Roll to B (+10.00)"], [6, "Roll to C (+10.00)"]]);
  const ratio = continuousFutures(contracts(), "ratio", 0, "X");
  near(ratio.data.close[2], (102 * (112 / 102) * 125) / 115);
  near(ratio.data.close[7], 127);
  const raw = continuousFutures(contracts(), "none", 0, "X");
  assert.deepEqual([...raw.data.close], [100, 101, 102, 113, 114, 115, 126, 127]);
  assert.equal(raw.basis.length, 0);
});

test("rolling a day early uses the next contract from that day on", () => {
  const r = continuousFutures(contracts(), "none", 1, "X");
  assert.deepEqual([...r.data.close], [100, 101, 112, 113, 114, 125, 126, 127]);
});

test("drawings go to shown prices and back", () => {
  const { basis } = continuousFutures(contracts(), "ratio", 0, "X");
  const doc = { version: 1, drawings: [{ id: 1, points: [{ time: T0, price: 100 }, { time: T0 + 7 * DAY, price: 127 }] }] };
  const shown = convertDrawings(doc, basis, toShown);
  assert.notEqual(shown.drawings[0].points[0].price, 100);
  assert.equal(shown.drawings[0].points[1].price, 127);
  near(convertDrawings(shown, basis, toTraded).drawings[0].points[0].price, 100);
});
