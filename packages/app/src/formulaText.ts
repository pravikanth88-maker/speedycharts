// Names and text in formulas: whose bars a name stands for, and what is a formula at all.
import type { DataEntry } from "./data";
import { DEMOS, FEEDS } from "./sources";

export const isFormula = (symbol: string) => symbol.startsWith("=");
export const formulaOf = (symbol: string) => symbol.slice(1).trim();

export type Source = { entry: DataEntry } | { binance: string };

/** Whose bars a name in a formula stands for, or null: there is none. */
export function sourceOf(entries: DataEntry[], name: string): Source | null {
  const want = name.trim().toUpperCase();
  const feed = FEEDS[name];
  if (feed) return feed.spec.kind === "binance" ? { binance: feed.spec.symbol } : null;
  const [, exchange, rest] = /^([A-Z]+):(.+)$/.exec(want) ?? [];
  if (exchange === "BINANCE" && /^[A-Z0-9]{5,20}$/.test(rest!)) return { binance: rest! };
  const entry =
    entries.find((e) => e.symbol.toUpperCase() === want) ??
    entries.find((e) => e.store?.instrument.toUpperCase() === want) ??
    (exchange ? entries.find((e) => e.store?.exchange.toUpperCase() === exchange && e.store.instrument.toUpperCase() === rest) : undefined);
  if (entry) return { entry };
  const live = Object.values(FEEDS).find((f) => f.spec.kind === "binance" && f.spec.symbol === want);
  return live ? { binance: want } : null;
}

/** How a symbol of the picker is written in a formula. */
export function nameOf(symbol: string): string {
  const feed = FEEDS[symbol];
  return JSON.stringify(feed?.spec.kind === "binance" ? feed.spec.symbol : symbol);
}

/** Whether typed text is meant as a formula rather than a symbol's name. */
export function looksLikeFormula(text: string): boolean {
  const t = text.trim();
  // Names have hyphens, ampersands and spaces of their own (BAJAJ-AUTO, M&M).
  return /^[="]/.test(t) || /^binance:\w{5,}$/i.test(t) || /[+*/^<>;]|\s-\s*\S|\w\s*\(|\[\d/.test(t);
}

/** Demos are made inside the chart, so other charts cannot read them. */
export const comparable = (symbol: string) => !DEMOS[symbol] && !symbol.startsWith("replay:");
