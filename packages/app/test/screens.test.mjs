import assert from "node:assert/strict";
import test from "node:test";
import { planTimeframe } from "../src/data.ts";
import { chosen, exchangesOf, instrumentsOf, PRESETS, requestFor, seriesFor, sorted } from "../src/screens.ts";

const stored = (source, instrument, timeframe, exchange = "NSE") => ({ source, instrument, timeframe, exchange, utcOffsetSecs: 19_800, bars: 9, first: 1, last: 2 });
const entry = (symbol, store, more = {}) => ({ symbol, file: "", bars: 9, store, ...more });
const entries = [
  entry("TCS · 1m", stored("kite", "TCS", "1m")),
  entry("TCS", stored("kite", "TCS", "1d")),
  entry("TCS · 1d · nse", stored("nse", "TCS", "1d")),
  entry("INFY", stored("kite", "INFY", "15m")),
  entry("AAPL", stored("yahoo", "AAPL", "1w", "NMS")),
  entry("NIFTY26DECFUT", stored("nse", "NIFTY26DECFUT", "1d", "NFO")),
  entry("NIFTY continuous futures", stored("nse", "NIFTY continuous", "1d", "NFO"), { contracts: [] }),
  entry("BTCUSDT · recorded", stored("recorded", "BTCUSDT", "1s", ""), { recording: {} }),
];
const all = instrumentsOf(entries);
const screen = { condition: "close > 1", show: "", timeframe: "1d", where: "all" };

test("each instrument once, named by what opens it", () => {
  assert.deepEqual([...all.keys()], ["kite/TCS", "nse/TCS", "kite/INFY", "yahoo/AAPL", "nse/NIFTY26DECFUT"]);
  assert.deepEqual([all.get("kite/TCS").symbol, all.get("kite/TCS").label, all.get("nse/TCS").label], ["TCS", "TCS · kite", "TCS · nse"]);
  assert.deepEqual(exchangesOf(all), [["NFO", 1], ["NMS", 1], ["NSE", 3]]);
});

test("where: everything but futures contracts, an exchange, a watchlist", () => {
  assert.deepEqual(chosen(entries, all, "all", {}), ["kite/TCS", "nse/TCS", "kite/INFY", "yahoo/AAPL"]);
  assert.deepEqual(chosen(entries, all, "exchange:NFO", {}), ["nse/NIFTY26DECFUT"]);
  assert.deepEqual(chosen(entries, all, "list:Mine", { Mine: ["TCS", "TCS · 1m", "GONE", "NIFTY continuous futures"] }), ["kite/TCS"]);
});

test("the stored series is the one the chart would use", () => {
  for (const i of all.values()) {
    for (const tf of ["1m", "5m", "15m", "1h", "1d", "1w", "1M"]) {
      const plan = planTimeframe(entries, i.symbol, tf);
      assert.equal(seriesFor(i, tf), plan ? entries.find((e) => e.symbol === plan.symbol).store : null, `${i.label} ${tf}`);
    }
  }
});

test("the request: split adjustment for as-traded prices only, and named symbols", () => {
  const keys = chosen(entries, all, "all", {});
  const { request, without } = requestFor(entries, all, keys, screen, ["INFY"], true, false);
  assert.deepEqual(request.series.map((s) => [s.id, s.timeframe, s.adjust]), [["kite/TCS", "1d", false], ["nse/TCS", "1d", true], ["kite/INFY", "15m", false]]);
  assert.equal(without, 1); // weekly AAPL has no daily bars
  assert.deepEqual([request.symbols[0].id, request.symbols[0].timeframe], ["INFY", "15m"]);
  assert.equal(requestFor(entries, all, keys, screen, [], false, false).request.series[1].adjust, false);
  assert.throws(() => requestFor(entries, all, keys, screen, ["BINANCE:SOLUSDT"], true, false), /stored symbols only/);
  assert.throws(() => requestFor(entries, all, keys, screen, ["AAPL"], true, false), /AAPL has no bars/);
});

test("sorting puts unknown values last either way", () => {
  const m = [["b", 1, null], ["a", 3, 5], ["c", 2, 7]].map(([id, close, v]) => ({ id, close, change: close, time: 0, values: [v] }));
  const ids = (c, d) => sorted(m, (x) => x, c, d).map((x) => x.id).join("");
  assert.deepEqual([ids(-2, false), ids(-1, true), ids(1, true), ids(1, false)], ["abc", "acb", "cab", "acb"]);
  assert.ok(PRESETS.length > 3);
});
