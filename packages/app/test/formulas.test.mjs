import assert from "node:assert/strict";
import test from "node:test";
import { looksLikeFormula, nameOf, sourceOf } from "../src/formulaText.ts";

const store = (instrument, exchange, timeframe = "1d") => ({ source: "kite", instrument, exchange, timeframe, utcOffsetSecs: 19800, bars: 10, first: 0, last: 1 });
const entries = [
  { symbol: "TCS", file: "", bars: 10, store: store("TCS", "NSE") },
  { symbol: "TCS · 1m", file: "", bars: 10, store: store("TCS", "NSE", "1m") },
  { symbol: "NIFTY 50", file: "", bars: 10, store: store("NIFTY 50", "NSE") },
];

test("formulas are told from symbol names", () => {
  for (const t of ["=TCS", "TCS / INFY", "ema(9)", '"NIFTY 50"', "close[1]", "BINANCE:SOLUSDT", "TCS - INFY"]) assert.ok(looksLikeFormula(t), t);
  for (const t of ["TCS", "NIFTY 50", "BAJAJ-AUTO", "M&M", "NSE:TCS", "live"]) assert.ok(!looksLikeFormula(t), t);
});

test("names in formulas find their bars", () => {
  assert.equal(sourceOf(entries, "tcs").entry.symbol, "TCS");
  assert.equal(sourceOf(entries, "NSE:TCS").entry.symbol, "TCS");
  assert.equal(sourceOf(entries, "Nifty 50").entry.symbol, "NIFTY 50");
  assert.deepEqual(sourceOf(entries, "BINANCE:solusdt"), { binance: "SOLUSDT" });
  assert.deepEqual(sourceOf(entries, "BTCUSDT"), { binance: "BTCUSDT" });
  assert.equal(sourceOf(entries, "BSE:TCS"), null);
  assert.equal(sourceOf(entries, "CLSOE"), null);
  assert.equal(nameOf("live:BTCUSDT:1m"), '"BTCUSDT"');
  assert.equal(nameOf("NIFTY 50"), '"NIFTY 50"');
});
