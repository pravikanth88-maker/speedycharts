// Formulas and comparisons: which symbols they name, their bars, and keeping those current.
//
// A chart can show a formula of symbols instead of a symbol: its "symbol" is then the
// formula with `=` before it (`="NIFTY BANK" / "NIFTY 50"`).
import { loadFormulas, type BarColumns, type BarData, type ChartHandle, type FormulaError, type FormulaInfo, type FormulasApi, type IndicatorSpec } from "@speedycharts/chart";
import { isTauri } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import { followBinance } from "./binance";
import { loadShown, nativeTimeframe, timeframeChoices, type DataEntry } from "./data";
import { followLive, liveKey } from "./live";
import { recentBars } from "./liveBars";
import { formulaOf, isFormula, sourceOf } from "./formulaText";
import { BINANCE_INTERVALS, tfSeconds, tfText } from "./timeframe";

export * from "./formulaText";

let api: FormulasApi | null = null;
const known = new Map<string, FormulaInfo | FormulaError>();

/** What a formula is; null until the module that reads formulas has loaded. */
export function checkFormula(text: string): FormulaInfo | FormulaError | null {
  if (!api) return null;
  let r = known.get(text);
  if (!r) {
    if (known.size > 500) known.clear();
    known.set(text, (r = api.check(text)));
  }
  return r;
}

export const formulaFunctions = () => api?.functions ?? [];

/** The symbols a formula reads (none if it is wrong, or not known yet). */
export function symbolsIn(text: string): string[] {
  const r = checkFormula(text);
  return r && "symbols" in r ? r.symbols : [];
}

/** Loads what reads formulas. */
export const formulasReady = () => loadFormulas().then((a) => void (api = a));

/** Loads what reads formulas when `wanted`; true once it is there. */
export function useFormulas(wanted: boolean): boolean {
  const [ready, setReady] = useState(api !== null);
  useEffect(() => {
    if (ready || !wanted) return;
    let live = true;
    formulasReady().then(
      () => live && setReady(true),
      (e: unknown) => console.warn("SpeedyCharts: formulas are not available:", e),
    );
    return () => {
      live = false;
    };
  }, [ready, wanted]);
  return ready;
}

/** What stops a formula from being used, in words, or null. */
export function problemWith(entries: DataEntry[], text: string): string | null {
  const r = checkFormula(text);
  if (!r) return null;
  if ("error" in r) return `${r.error} (at character ${r.at + 1})`;
  const gone = r.symbols.find((s) => !sourceOf(entries, s));
  if (gone === undefined) return null;
  const want = gone.toUpperCase();
  const near = entries.filter((e) => e.symbol.toUpperCase().includes(want)).slice(0, 4).map((e) => e.symbol);
  return `there is no symbol or price called '${gone}'${near.length ? `; similar: ${near.join(", ")}` : ""}`;
}

const choicesOf = (entries: DataEntry[], name: string): string[] => {
  const s = sourceOf(entries, name);
  return !s ? [] : "binance" in s ? BINANCE_INTERVALS : timeframeChoices(entries, s.entry.symbol);
};

/** Timeframes a chart of `symbol`, or of a formula, can be shown in. */
export function choicesFor(entries: DataEntry[], symbol: string): string[] {
  if (!isFormula(symbol)) return timeframeChoices(entries, symbol);
  const all = symbolsIn(formulaOf(symbol)).map((s) => choicesOf(entries, s));
  return (all[0] ?? []).filter((tf) => all.every((c) => c.includes(tf)));
}

/** The timeframe a chart of `symbol`, or of a formula, opens in. */
export function nativeFor(entries: DataEntry[], symbol: string): string | null {
  if (!isFormula(symbol)) return nativeTimeframe(entries, symbol);
  const choices = choicesFor(entries, symbol);
  const own = symbolsIn(formulaOf(symbol)).map((name) => {
    const s = sourceOf(entries, name);
    return s && ("binance" in s ? "1m" : nativeTimeframe(entries, s.entry.symbol));
  });
  const longest = own.reduce((a, b) => ((tfSeconds(b ?? "") ?? 0) > (tfSeconds(a ?? "") ?? 0) ? b : a), null);
  return longest && choices.includes(longest) ? longest : (choices[0] ?? null);
}

export interface Following {
  /** All bars, when they have loaded. */
  onBars(bars: BarData): void;
  /** Newer bars: they replace what there was from their first time on. */
  onTail(bars: BarColumns): void;
  onError(message: string): void;
}

/** A named symbol's bars in `tf`, now and as they change. Returns the stop function. */
export function followSymbol(entries: DataEntry[], name: string, tf: string, live: boolean, to: Following): () => void {
  const source = sourceOf(entries, name);
  if (!source) {
    to.onError(`There is no symbol '${name}'`);
    return () => {};
  }
  if ("binance" in source) return followBinance(source.binance, tf, to);
  const { entry } = source;
  if (!choicesOf(entries, name).includes(tf)) {
    to.onError(`${name} has no bars for ${tf}: choose a longer timeframe, or fetch finer bars`);
    return () => {};
  }
  let stopped = false;
  let stopLive: (() => void) | null = null;
  const seed = live && isTauri() && entry.store && liveKey(entry) ? entry.store : null;
  loadShown(entries, entry.symbol, tf).then(
    ({ data }) => {
      if (stopped) return;
      const recent = seed && recentBars(data);
      to.onBars(data);
      if (!seed || !recent) return;
      const sink: Pick<ChartHandle, "ready" | "updateLive" | "pushFlow"> = {
        ready: Promise.resolve(null as never),
        updateLive: (u) => u?.bars && to.onTail(u.bars),
        pushFlow: () => {},
      };
      stopLive = followLive(sink, { store: seed, recent, timeframe: tf }, to.onError);
    },
    (e: unknown) => !stopped && to.onError(`${name}: ${e instanceof Error ? e.message : String(e)}`),
  );
  return () => {
    stopped = true;
    stopLive?.();
  };
}

const copy = (b: BarColumns): BarColumns => ({ time: b.time.slice(), open: b.open.slice(), high: b.high.slice(), low: b.low.slice(), close: b.close.slice(), volume: b.volume.slice() });

/** The bars from the first time `t` or later on. */
function since(b: BarColumns, t: number): BarColumns {
  let i = b.time.length;
  while (i > 0 && b.time[i - 1]! >= t) i--;
  return { time: b.time.slice(i), open: b.open.slice(i), high: b.high.slice(i), low: b.low.slice(i), close: b.close.slice(i), volume: b.volume.slice(i) };
}

/** The bars of a formula of symbols in `tf`, now and as they change. */
export function followFormula(entries: DataEntry[], text: string, tf: string, live: boolean, to: Following): () => void {
  const wrong = problemWith(entries, text);
  const names = symbolsIn(text);
  if (wrong || !api || !names.length) {
    to.onError(wrong ?? "The formula names no symbol");
    return () => {};
  }
  const book = api.book();
  let missing = names.length;
  let stopped = false;
  let offset = 0;
  let changed = Infinity;
  let timer: ReturnType<typeof setTimeout> | null = null;
  const all = (): BarColumns | null => {
    try {
      return book.combine(text);
    } catch (e) {
      to.onError(e instanceof Error ? e.message : String(e));
      return null;
    }
  };
  const stops = names.map((name, i) =>
    followSymbol(entries, name, tf, live, {
      onBars: (bars) => {
        if (stopped) return;
        book.set(name, bars);
        if (i === 0) offset = bars.utcOffsetSecs;
        if (--missing) return;
        const b = all();
        if (b) to.onBars({ symbol: text.replace(/"/g, ""), detail: `Formula · ${tfText(tf)}`, utcOffsetSecs: offset, ...b });
      },
      onTail: (bars) => {
        if (stopped || !bars.time.length) return;
        book.set(name, copy(bars), true);
        changed = Math.min(changed, bars.time[0]!);
        // Worked out from the start each time, so a second's changes go together.
        timer ??= setTimeout(() => {
          timer = null;
          if (stopped || missing) return;
          const b = all();
          const tail = b && since(b, changed - (tfSeconds(tf) ?? 0));
          changed = Infinity;
          if (tail?.time.length) to.onTail(tail);
        }, 1000);
      },
      onError: (m) => !stopped && to.onError(m),
    }),
  );
  return () => {
    stopped = true;
    if (timer) clearTimeout(timer);
    for (const s of stops) s();
    book.free();
  };
}

/** The symbols a chart's indicators read. */
export function symbolsOf(specs: IndicatorSpec[]): string[] {
  return [...new Set(specs.flatMap((s) => (s.formula ? symbolsIn(s.formula) : [])))].sort();
}
