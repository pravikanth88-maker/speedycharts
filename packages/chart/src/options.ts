// Option maths for the host page, from the same Rust code the tests check
// (`speedycharts-options`, through WASM). The module loads on first use, on the
// page's own thread; charts keep theirs in their workers.

import type * as Wasm from "./wasm/speedycharts_wasm.js";

export type OptionStrategy =
  | "iron_condor"
  | "iron_fly"
  | "short_straddle"
  | "long_straddle"
  | "short_strangle"
  | "long_strangle"
  | "bull_call_spread"
  | "bear_put_spread"
  | "long_butterfly";

export interface OptionsRequest {
  strategy: OptionStrategy;
  forward: number;
  /** Days to expiry. */
  dte: number;
  ivPct: number;
  ivShiftPct?: number;
  ratePct: number;
  /** Units per lot. */
  lot: number;
  /** Distance between the legs' strikes. */
  width: number;
  /** Interval the at-the-money strike is rounded to (0: none). */
  strikeStep?: number;
  points?: number;
}

export interface OptionGreeks {
  price: number;
  delta: number;
  gamma: number;
  /** Per 1.00 of volatility. */
  vega: number;
  /** Per year. */
  theta: number;
  rho: number;
}

export interface OptionsAnalysis {
  atm: number;
  legs: { kind: "call" | "put"; strike: number; qty: number; entry_price: number; iv: number }[];
  lo: number;
  hi: number;
  xs: number[];
  expiryPnl: number[];
  nowPnl: number[];
  expiry: {
    netEntryCashflow: number;
    /** null: unlimited. */
    maxProfit: number | null;
    /** null: unlimited. */
    maxLoss: number | null;
    breakevens: number[];
  };
  greeks: OptionGreeks;
  heatPrices: number[];
  heatDays: number[];
  heat: number[][];
}

export interface OptionsApi {
  analyze(q: OptionsRequest): OptionsAnalysis;
  black76(isCall: boolean, forward: number, strike: number, t: number, r: number, sigma: number): OptionGreeks;
  impliedVol(isCall: boolean, forward: number, strike: number, t: number, r: number, price: number): number;
  strikeStep(price: number): number;
  defaultWidth(price: number): number;
}

let api: Promise<OptionsApi> | null = null;

/** The option maths, once the WASM module has loaded. */
export function loadOptions(): Promise<OptionsApi> {
  api ??= import("./wasm/speedycharts_wasm.js").then(async (m: typeof Wasm) => {
    await m.default();
    return {
      analyze: (q) => {
        const out = JSON.parse(m.optionsAnalyze(JSON.stringify(q))) as OptionsAnalysis | { error: string };
        if ("error" in out) throw new Error(out.error);
        return out;
      },
      black76: (c, f, k, t, r, s) => JSON.parse(m.optionsBlack76(c, f, k, t, r, s)) as OptionGreeks,
      impliedVol: (c, f, k, t, r, p) => m.optionsImpliedVol(c, f, k, t, r, p),
      strikeStep: (p) => m.optionsStrikeStep(p),
      defaultWidth: (p) => m.optionsDefaultWidth(p),
    };
  });
  return api;
}
