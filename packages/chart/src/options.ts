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

/** A leg of a general plan. Futures (and stock) ignore strike, IV and days. */
export interface PlanLeg {
  kind: "call" | "put" | "future";
  strike: number;
  /** Units; negative when sold. */
  qty: number;
  entryPrice: number;
  /** A fraction: 0.15 is 15%. */
  iv: number;
  /** Days to its expiry. */
  days: number;
}

export interface PlanRequest {
  legs: PlanLeg[];
  forward: number;
  ratePct: number;
  ivShiftPct?: number;
  /** Days from now the "now" curves are valued at. */
  ahead?: number;
  lo?: number;
  hi?: number;
  points?: number;
  gridRows?: number;
  gridCols?: number;
}

export interface PlanAnalysis {
  /** Days to the first option expiry. */
  horizon: number;
  /** False when later legs are still alive then: their value is the model's. */
  exact: boolean;
  lo: number;
  hi: number;
  xs: number[];
  expiryPnl: number[];
  nowPnl: number[];
  delta: number[];
  gamma: number[];
  /** Per day. */
  theta: number[];
  /** Per volatility point. */
  vega: number[];
  now: OptionGreeks;
  netCredit: number;
  /** null: unlimited. */
  maxProfit: number | null;
  maxLoss: number | null;
  breakevens: number[];
  profitProbability: number | null;
  sigma: number;
  expectedMove: number;
  /** Edges: one more than the grid has rows and columns. */
  gridPrices: number[];
  gridDays: number[];
  grid: number[][];
}

export type StrikePick = { by: "offset" } | { by: "delta"; value: number } | { by: "premium"; value: number };

export interface TemplateRequest {
  template: string;
  forward: number;
  days: number;
  farDays?: number;
  ivPct: number;
  ratePct: number;
  lot: number;
  width: number;
  strikeStep: number;
  pick?: StrikePick;
  strikes?: Array<{ strike: number; call: number | null; put: number | null; callIv: number | null; putIv: number | null }>;
}

export interface ChainQuote {
  strike: number;
  call: boolean;
  last?: number;
  bid?: number;
  ask?: number;
  volume?: number;
  oi?: number;
  oiChange?: number | null;
}

export interface ChainSide {
  price: number | null;
  iv: number | null;
  delta: number | null;
  gamma: number | null;
  volume: number;
  oi: number;
  oiChange: number | null;
}

export interface ChainRow {
  strike: number;
  call: ChainSide;
  put: ChainSide;
  iv: number | null;
  gex: number;
}

export interface ChainAnalysis {
  forward: number;
  forwardFrom: "future" | "parity" | "spot";
  atmStrike: number;
  atmIv: number | null;
  pcrOi: number | null;
  pcrVolume: number | null;
  maxPain: number | null;
  totalGex: number;
  rows: ChainRow[];
}

export interface OptionsApi {
  plan(q: PlanRequest): PlanAnalysis;
  /** Template ids and names. */
  templates(): Array<[string, string]>;
  template(q: TemplateRequest): PlanLeg[];
  chain(q: { spot: number; future?: number | null; days: number; ratePct: number; quotes: ChainQuote[] }): ChainAnalysis;
  /** P&L of a plan along a price path (days since entry, price). */
  path(legs: PlanLeg[], ratePct: number, days: Float64Array, prices: Float64Array): number[];
  ivRank(history: Float64Array, now: number): { rank: number; percentile: number } | null;
  /** American-style price; `q` is the dividend yield (use `r` for an option on a future). */
  american(isCall: boolean, spot: number, strike: number, t: number, r: number, q: number, sigma: number): number;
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
    const checked = <T>(json: string): T => {
      const out = JSON.parse(json) as T | { error: string };
      if (out && typeof out === "object" && "error" in out) throw new Error(out.error as string);
      return out as T;
    };
    return {
      plan: (q) => checked<PlanAnalysis>(m.optionsPlan(JSON.stringify(q))),
      templates: () => JSON.parse(m.optionsTemplates()) as Array<[string, string]>,
      template: (q) => checked<PlanLeg[]>(m.optionsTemplate(JSON.stringify(q))),
      chain: (q) => checked<ChainAnalysis>(m.optionsChain(JSON.stringify(q))),
      path: (legs, rate, days, prices) => checked<number[]>(m.optionsPath(JSON.stringify(legs), rate, days, prices)),
      ivRank: (h, now) => {
        const [rank, percentile] = m.optionsIvRank(h, now);
        return rank === undefined || percentile === undefined ? null : { rank, percentile };
      },
      american: (c, s, k, t, r, q, v) => m.optionsAmerican(c, s, k, t, r, q, v),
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
