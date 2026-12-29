// What the screener tests: which stored series, in which timeframe, with which formulas.
// The scan itself runs in the desktop shell (crates/speedycharts-screen).
import { AS_TRADED, docDelete, docList, docPut, type DataEntry, type StoreSeries } from "./data";
import { sourceOf } from "./formulaText";
import { futuresName } from "./series";
import { canBuild, normTf, tfSeconds } from "./timeframe";

export interface Screen {
  /** A formula that is 1 or 0. */
  condition: string;
  /** Values shown beside each match, split by ";". */
  show: string;
  timeframe: string;
  /** "all", "exchange:NSE" or "list:<watchlist>". */
  where: string;
}

/** Ready-made conditions. */
export const PRESETS: Array<{ name: string; condition: string; show: string }> = [
  { name: "RSI below 30, above the 200-day average", condition: "rsi(close, 14) < 30 and close > sma(close, 200)", show: "rsi(close, 14)" },
  { name: "RSI above 70", condition: "rsi(close, 14) > 70", show: "rsi(close, 14)" },
  { name: "50-day average crossed above the 200-day in the last 5 days", condition: "sum(crossover(sma(close, 50), sma(close, 200)), 5) > 0", show: "" },
  { name: "Highest price in a year", condition: "high >= highest(high, 252)", show: "roc(close, 252)" },
  { name: "Lowest price in a year", condition: "low <= lowest(low, 252)", show: "roc(close, 252)" },
  { name: "Volume over 3 times its 20-day average", condition: "volume > 3 * sma(volume, 20)[1]", show: "volume / sma(volume, 20)[1]" },
];

export interface ScanSeries extends Omit<StoreSeries, "bars" | "first"> {
  id: string;
  adjust: boolean;
}

/** A symbol to test, whichever timeframes it is stored in. */
export interface Instrument {
  /** The entry that opens it. */
  symbol: string;
  label: string;
  stored: StoreSeries[];
}

const keyOf = (s: StoreSeries) => `${s.source}/${s.instrument}`;

/** Every stored instrument, by `source/instrument`. Joined futures and recordings are not stored series. */
export function instrumentsOf(entries: DataEntry[]): Map<string, Instrument> {
  const out = new Map<string, Instrument>();
  const sources = new Map<string, number>();
  for (const e of entries) {
    if (!e.store || e.contracts || e.recording) continue;
    const key = keyOf(e.store);
    const had = out.get(key);
    if (had) {
      had.stored.push(e.store);
      if (e.symbol === e.store.instrument) had.symbol = e.symbol;
    } else {
      out.set(key, { symbol: e.symbol, label: e.store.instrument, stored: [e.store] });
      sources.set(e.store.instrument, (sources.get(e.store.instrument) ?? 0) + 1);
    }
  }
  for (const i of out.values()) if (sources.get(i.label)! > 1) i.label += ` · ${i.stored[0]!.source}`;
  return out;
}

const exchangeOf = (i: Instrument) => i.stored[0]!.exchange || i.stored[0]!.source;

/** The exchanges to choose from, with how many symbols each has. */
export function exchangesOf(all: Map<string, Instrument>): Array<[string, number]> {
  const n = new Map<string, number>();
  for (const i of all.values()) n.set(exchangeOf(i), (n.get(exchangeOf(i)) ?? 0) + 1);
  return [...n].sort((a, b) => a[0].localeCompare(b[0]));
}

/** The instruments (by key) a choice of `where` stands for. */
export function chosen(entries: DataEntry[], all: Map<string, Instrument>, where: string, lists: Record<string, string[]>): string[] {
  if (where.startsWith("list:")) {
    const names = new Set(lists[where.slice(5)] ?? []);
    const keys = entries.filter((e) => names.has(e.symbol) && e.store && all.has(keyOf(e.store)) && !e.contracts && !e.recording).map((e) => keyOf(e.store!));
    return [...new Set(keys)];
  }
  const exchange = where.startsWith("exchange:") ? where.slice(9) : null;
  // Hundreds of futures contracts would bury the rest; their own exchange still has them.
  return [...all].filter(([, i]) => (exchange === null ? !futuresName(i.stored[0]!.instrument) : exchangeOf(i) === exchange)).map(([k]) => k);
}

/** The stored series a chart in `tf` would be made from: that timeframe, else the longest it can be built from. */
export function seriesFor(i: Instrument, tf: string): StoreSeries | null {
  let best: StoreSeries | null = null;
  for (const s of i.stored) {
    const own = normTf(s.timeframe);
    if (own === tf) return s;
    if (canBuild(own, tf) && (!best || (tfSeconds(own) ?? 0) > (tfSeconds(normTf(best.timeframe)) ?? 0))) best = s;
  }
  return best;
}

const scan = (id: string, s: StoreSeries, adjusted: boolean): ScanSeries => ({
  id,
  source: s.source,
  instrument: s.instrument,
  timeframe: s.timeframe,
  exchange: s.exchange,
  utcOffsetSecs: s.utcOffsetSecs,
  last: s.last,
  adjust: adjusted && AS_TRADED.has(s.source),
});

export interface Request {
  condition: string;
  show: string;
  timeframe: string;
  series: ScanSeries[];
  symbols: ScanSeries[];
  includeOld: boolean;
}

/** What to ask the shell. `named` are the symbols the formulas read. Throws in words. */
export function requestFor(entries: DataEntry[], all: Map<string, Instrument>, keys: string[], screen: Screen, named: string[], adjusted: boolean, includeOld: boolean): { request: Request; without: number } {
  const tf = screen.timeframe;
  const series = keys.flatMap((k) => {
    const s = seriesFor(all.get(k)!, tf);
    return s ? [scan(k, s, adjusted)] : [];
  });
  const symbols = named.map((name) => {
    const src = sourceOf(entries, name);
    const of = src && "entry" in src && src.entry.store && !src.entry.contracts && !src.entry.recording ? all.get(keyOf(src.entry.store)) : undefined;
    if (!of) throw new Error(`The screener reads stored symbols only, and '${name}' is not one`);
    const s = seriesFor(of, tf);
    if (!s) throw new Error(`${name} has no bars short enough for this timeframe`);
    return scan(name, s, adjusted);
  });
  return { request: { condition: screen.condition, show: screen.show, timeframe: tf, series, symbols, includeOld }, without: keys.length - series.length };
}

export interface Match {
  id: string;
  close: number;
  change: number | null;
  time: number;
  values: Array<number | null>;
}

export interface Outcome {
  matches: Match[];
  names: string[];
  tested: number;
  unknown: number;
  old: number;
  failed: number;
  error: string | null;
  stopped: boolean;
}

/** By column: -2 the symbol, -1 the close, 0 the change, then the values. Unknown ones go last. */
export function sorted(matches: Match[], labels: (id: string) => string, column: number, down: boolean): Match[] {
  const sign = down ? -1 : 1;
  if (column === -2) return [...matches].sort((a, b) => sign * labels(a.id).localeCompare(labels(b.id), undefined, { numeric: true }));
  const v = (m: Match) => (column === -1 ? m.close : column === 0 ? m.change : m.values[column - 1]) ?? null;
  return [...matches].sort((a, b) => {
    const [x, y] = [v(a), v(b)];
    return x === null || y === null ? Number(x === null) - Number(y === null) : sign * (x - y);
  });
}

export async function listScreens(): Promise<Record<string, Screen>> {
  const out: Record<string, Screen> = {};
  for (const [name, json] of await docList("screens")) {
    try {
      const s = JSON.parse(json) as Partial<Screen>;
      if (typeof s.condition === "string") out[name] = { condition: s.condition, show: String(s.show ?? ""), timeframe: String(s.timeframe ?? "1d"), where: String(s.where ?? "all") };
    } catch {
      // a damaged one is skipped
    }
  }
  return out;
}

export const saveScreen = (name: string, s: Screen) => docPut("screens", name, JSON.stringify(s));
export const removeScreen = (name: string) => docDelete("screens", name);
