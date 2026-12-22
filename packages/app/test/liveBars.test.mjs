import assert from "node:assert/strict";
import test from "node:test";
import { LiveBars, recentBars } from "../src/liveBars.ts";
import { resampleBars } from "../src/timeframe.ts";

const IST = 19_800;
const DAY = 86_400;
const TODAY = Date.UTC(2026, 11, 22) / 1000; // a Tuesday
const at = (h, m, s = 0, day = TODAY) => day + h * 3600 + m * 60 + s - IST;
const FIELDS = ["time", "open", "high", "low", "close", "volume"];
const bars = (rows) => ({
  symbol: "X",
  detail: "",
  utcOffsetSecs: IST,
  ...Object.fromEntries(FIELDS.map((f, i) => [f, Float64Array.from(rows, (r) => r[i])])),
});
const rows = (c) => c && Array.from(c.time, (_, i) => FIELDS.map((f) => c[f][i]));
const quote = (t, last, volume, open = 100, high = 110, low = 90) => ({ last, volume, open, high, low, prevClose: 99, tradeTime: t, time: t });

test("bars from quotes equal bars from every trade", () => {
  let seed = 7;
  const rand = () => (seed = (seed * 16_807) % 2_147_483_647) / 2_147_483_647;
  const live = new LiveBars(bars([[at(15, 29, 0, TODAY - DAY), 99, 99, 99, 99, 1]]), "5m", "NSE");
  live.quote(quote(at(15, 29, 50, TODAY - DAY), 99, 500));
  const minutes = new Map();
  const got = new Map();
  let price = 100;
  let volume = 0;
  let high = 0;
  let low = Infinity;
  for (let t = at(9, 15); t < at(10, 0); t++) {
    price = Math.round((price + rand() - 0.5) * 100) / 100;
    const size = 1 + Math.floor(rand() * 9);
    volume += size;
    high = Math.max(high, price);
    low = Math.min(low, price);
    const m = Math.floor(t / 60) * 60;
    const b = minutes.get(m);
    if (!b) minutes.set(m, [m, price, price, price, price, size]);
    else minutes.set(m, [m, b[1], Math.max(b[2], price), Math.min(b[3], price), price, b[5] + size]);
    for (const r of rows(live.quote(quote(t, price, volume, 100, high, low))) ?? []) got.set(r[0], r);
  }
  assert.deepEqual([...got.values()], rows(resampleBars(bars([...minutes.values()]), "5m", "NSE")));
});

test("quotes outside the session, late quotes and depth-only changes are ignored", () => {
  const live = new LiveBars(bars([[at(9, 15), 1, 1, 1, 1, 1]]), "1m", "NSE");
  assert.equal(live.quote(quote(at(9, 7), 5, 1)), null);
  assert.equal(live.quote(quote(at(15, 30), 5, 1)), null);
  assert.ok(live.quote(quote(at(9, 16), 5, 1)));
  assert.equal(live.quote({ ...quote(at(9, 16), 5, 1), time: at(9, 17) }), null);
  assert.equal(live.quote(quote(at(9, 15, 30), 7, 9)), null);
});

test("a day high between two snapshots reaches the bar; the first quote adds no volume", () => {
  const live = new LiveBars(bars([[at(9, 15), 100, 100, 100, 100, 50]]), "1m", "NSE");
  assert.deepEqual(rows(live.quote(quote(at(9, 15, 30), 101, 70))), [[at(9, 15), 100, 101, 100, 101, 50]]);
  assert.deepEqual(rows(live.quote(quote(at(9, 15, 31), 102, 75, 100, 115))), [[at(9, 15), 100, 115, 100, 102, 55]]);
});

test("Kite's candles replace built bars and newer ones stay", () => {
  const live = new LiveBars(bars([[at(9, 15), 100, 100, 100, 100, 50]]), "1m", "NSE");
  live.quote(quote(at(9, 16, 5), 101, 60));
  live.quote(quote(at(9, 17, 5), 103, 65));
  const kite = [
    [at(9, 15), 100, 105, 95, 100, 55],
    [at(9, 16), 100.5, 102, 100, 102, 8],
  ];
  assert.deepEqual(rows(live.merge(bars(kite))), [...kite, [at(9, 17), 103, 103, 103, 103, 5]]);
  assert.deepEqual(rows(live.quote(quote(at(9, 17, 9), 104, 66))), [[at(9, 17), 103, 104, 103, 104, 6]]);
});

test("day, week and month bars take the day's own figures", () => {
  const nov30 = Date.UTC(2026, 10, 30) / 1000;
  const dec1 = Date.UTC(2026, 11, 1) / 1000;
  const monday = TODAY - DAY;
  const days = bars([
    [nov30, 1, 999, 1, 1, 1000],
    [dec1, 80, 200, 70, 85, 10],
    [monday, 95, 120, 85, 96, 20],
  ]);
  const q = quote(at(11, 0), 105, 7);
  assert.deepEqual(rows(new LiveBars(days, "1d", "NSE").quote(q)), [[TODAY, 100, 110, 90, 105, 7]]);
  assert.deepEqual(rows(new LiveBars(days, "1w", "NSE").quote(q)), [[monday, 95, 120, 85, 105, 27]]);
  const month = new LiveBars(days, "1M", "NSE");
  assert.deepEqual(rows(month.quote(q)), [[dec1, 80, 200, 70, 105, 37]]);
  // Kite's candle for today arrives: today must not count twice.
  month.merge(bars([[monday, 95, 120, 85, 96, 20], [TODAY, 100, 110, 90, 105, 7]]));
  assert.deepEqual(rows(month.quote(quote(at(11, 1), 106, 8))), [[dec1, 80, 200, 70, 106, 38]]);
});

test("a month of minutes survives keeping only recent bars", () => {
  const list = [];
  for (let d = -60; d < 0; d++) for (const m of [15, 16]) list.push([at(9, m, 0, TODAY + d * DAY), ...Array(4).fill(100 + d), 1]);
  const all = bars(list);
  const live = new LiveBars(recentBars(all), "1M", "NSE");
  assert.deepEqual(rows(live.merge(bars(list.slice(-2)))).at(-1), rows(resampleBars(all, "1M", "NSE")).at(-1));
});
