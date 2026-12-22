// Loading bar data for the app.
//
// In the desktop app, bars come from the local store (Parquet files; see
// crates/speedycharts-store) through Tauri commands. In the browser:
//
// In development, bar files live in <repo>/data/bars (git-ignored) and are served by
// the dev server at /__data/bars. Format: index.json lists files; each file holds
// { symbol, exchange, interval, source, time[], open[], high[], low[], close[], volume[] },
// with time in seconds since the Unix epoch (UTC). Without files, the app shows a
// synthetic series.
import type { BarData } from "@speedycharts/chart";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { FEEDS } from "./sources";
import { BINANCE_INTERVALS, canBuild, normTf, TIMEFRAMES, tfSeconds } from "./timeframe";

export interface DataEntry {
  /** Unique label, also the picker's value. */
  symbol: string;
  /** Dev server file (browser). */
  file: string;
  bars: number;
  /** A series in the desktop app's store. */
  store?: StoreSeries;
}

export interface StoreSeries {
  source: string;
  instrument: string;
  timeframe: string;
  exchange: string;
  utcOffsetSecs: number;
  bars: number;
  first: number;
  last: number;
}

async function listStore(): Promise<DataEntry[]> {
  const list = isTauri() ? await invoke<StoreSeries[]>("store_list") : await webStoreList();
  // The plain name opens an instrument's daily series (or its only one); the timeframe
  // buttons reach the others, which also get a qualified label in the picker.
  const plain = new Map<string, StoreSeries>();
  const sources = new Map<string, Set<string>>();
  for (const s of list) {
    const p = plain.get(s.instrument);
    if (!p || (s.timeframe === "1d" && p.timeframe !== "1d")) plain.set(s.instrument, s);
    sources.set(s.instrument, (sources.get(s.instrument) ?? new Set()).add(s.source));
  }
  return list.map((s) => ({
    symbol:
      plain.get(s.instrument) === s
        ? s.instrument
        : [s.instrument, s.timeframe, ...(sources.get(s.instrument)!.size > 1 ? [s.source] : [])].join(" · "),
    file: "",
    bars: s.bars,
    store: s,
  }));
}

/** The dev server's view of the local store (see vite.config.ts); empty without it. */
async function webStoreList(): Promise<StoreSeries[]> {
  try {
    const res = await fetch("/__store/list");
    if (!res.ok) return [];
    const list = (await res.json()) as StoreSeries[];
    return Array.isArray(list) ? list : [];
  } catch {
    return [];
  }
}

export type Columns = Pick<BarData, "time" | "open" | "high" | "low" | "close" | "volume">;

/** The shell's binary bars: u64 count, then six f64 columns (time, open, high, low,
 *  close, volume), little-endian. */
export function decodeBars(buf: ArrayBuffer): Columns {
  const n = Number(new DataView(buf).getBigUint64(0, true));
  const col = (i: number) => new Float64Array(buf.slice(8 + i * n * 8, 8 + (i + 1) * n * 8));
  return { time: col(0), open: col(1), high: col(2), low: col(3), close: col(4), volume: col(5) };
}

async function loadStore(s: StoreSeries): Promise<BarData> {
  const q = { source: s.source, instrument: s.instrument, timeframe: s.timeframe };
  let buf: ArrayBuffer;
  if (isTauri()) {
    buf = await invoke<ArrayBuffer>("store_load", q);
  } else {
    const res = await fetch(`/__store/load?${new URLSearchParams(q)}`);
    if (!res.ok) throw new Error(`could not load ${s.instrument} ${s.timeframe}: HTTP ${res.status}`);
    buf = await res.arrayBuffer();
  }
  const detail = [s.exchange, s.timeframe.toUpperCase(), `${s.source} data`].filter(Boolean).join(" · ");
  return {
    symbol: s.instrument,
    detail,
    utcOffsetSecs: s.utcOffsetSecs,
    ...decodeBars(buf),
  };
}

interface BarFile {
  symbol: string;
  exchange?: string;
  interval?: string;
  source?: string;
  time: number[];
  open: number[];
  high: number[];
  low: number[];
  close: number[];
  volume: number[];
}

export async function listLocalData(): Promise<DataEntry[]> {
  if (isTauri()) {
    try {
      return await listStore();
    } catch (e) {
      console.warn("SpeedyCharts: could not list the store:", e);
      return [];
    }
  }
  // The store when the dev server can read it, plus bar files for anything it lacks.
  const stored = await listStore();
  let files: DataEntry[] = [];
  try {
    const res = await fetch("/__data/bars/index.json");
    if (res.ok) {
      const list = (await res.json()) as DataEntry[];
      if (Array.isArray(list)) files = list;
    }
  } catch {
    // No bar files.
  }
  const have = new Set(stored.map((e) => e.store!.instrument));
  return [...stored, ...files.filter((f) => !have.has(f.symbol.replace(/_/g, " ")) && !have.has(f.symbol))];
}

const OFFSETS: Record<string, number> = { NSE: 19_800, BSE: 19_800, MCX: 19_800 };

export async function loadLocalBars(entry: DataEntry): Promise<BarData> {
  if (entry.store) return loadStore(entry.store);
  const res = await fetch(`/__data/bars/${encodeURIComponent(entry.file)}`);
  if (!res.ok) throw new Error(`could not load ${entry.file}: HTTP ${res.status}`);
  const f = (await res.json()) as BarFile;
  const exchange = f.exchange ?? "";
  const detail = [exchange, (f.interval ?? "").toUpperCase(), f.source ? `${f.source} data` : ""]
    .filter(Boolean)
    .join(" · ");
  return {
    symbol: f.symbol,
    detail,
    utcOffsetSecs: OFFSETS[exchange] ?? 0,
    time: Float64Array.from(f.time),
    open: Float64Array.from(f.open),
    high: Float64Array.from(f.high),
    low: Float64Array.from(f.low),
    close: Float64Array.from(f.close),
    volume: Float64Array.from(f.volume),
  };
}

// Drawings are saved per instrument (not per timeframe: a drawing anchored in time
// and price belongs on every timeframe of it). The desktop app keeps them in its
// SQLite app store; the browser in localStorage.

/** Where an instrument's drawings are saved. */
export function drawingKey(entry: DataEntry | undefined, fallback: string): string {
  if (entry?.store) return `${entry.store.source}/${entry.store.instrument}`;
  if (entry) return `dev/${entry.symbol}`;
  return fallback;
}

// Documents (drawings, layouts, watchlists, the workspace) live in the desktop app's
// SQLite app store, or in localStorage in the browser.
export type DocKind = "drawings" | "workspace" | "layouts" | "watchlists" | "settings";
const local = (kind: DocKind, key: string) => `speedycharts.${kind}.${key}`;

export async function docGet(kind: DocKind, key: string): Promise<string | null> {
  if (isTauri()) return invoke<string | null>("doc_get", { kind, key });
  return localStorage.getItem(local(kind, key));
}

export async function docPut(kind: DocKind, key: string, json: string): Promise<void> {
  if (isTauri()) await invoke("doc_put", { kind, key, json });
  else localStorage.setItem(local(kind, key), json);
}

/** Every document of a kind: [key, json] pairs. */
export async function docList(kind: DocKind): Promise<Array<[string, string]>> {
  if (isTauri()) return invoke<Array<[string, string]>>("doc_list", { kind });
  const prefix = local(kind, "");
  const out: Array<[string, string]> = [];
  for (let i = 0; i < localStorage.length; i++) {
    const k = localStorage.key(i);
    if (k?.startsWith(prefix)) out.push([k.slice(prefix.length), localStorage.getItem(k) ?? ""]);
  }
  return out.sort((a, b) => a[0].localeCompare(b[0]));
}

export async function docDelete(kind: DocKind, key: string): Promise<void> {
  if (isTauri()) await invoke("doc_delete", { kind, key });
  else localStorage.removeItem(local(kind, key));
}

export async function loadDrawings(key: string): Promise<string | null> {
  return docGet("drawings", key);
}

type SavedListener = (key: string, from: string) => void;
const savedListeners = new Set<SavedListener>();

/** Called after any chart saves drawings (`from` names it), so other charts of the
 *  same instrument can show them. Returns the unsubscribe function. */
export function onDrawingsSaved(fn: SavedListener): () => void {
  savedListeners.add(fn);
  return () => savedListeners.delete(fn);
}

export async function saveDrawings(key: string, json: string, from = ""): Promise<void> {
  await docPut("drawings", key, json);
  for (const fn of savedListeners) fn(key, from);
}

/** The instrument and timeframe of a picker entry, for switching timeframe. */
export function seriesOf(entry: DataEntry | undefined): { instrument: string; timeframe: string } | null {
  if (!entry) return null;
  if (entry.store) return { instrument: `${entry.store.source}/${entry.store.instrument}`, timeframe: entry.store.timeframe };
  return { instrument: `dev/${entry.symbol}`, timeframe: "1d" };
}

/** The entry for `instrument` in `timeframe`, if the data has it. */
export function withTimeframe(entries: DataEntry[], symbol: string, timeframe: string): string | null {
  const s = seriesOf(entries.find((e) => e.symbol === symbol));
  if (!s) return null;
  if (s.timeframe === timeframe) return symbol;
  return entries.find((e) => {
    const o = seriesOf(e);
    return o?.instrument === s.instrument && o.timeframe === timeframe;
  })?.symbol ?? null;
}

/** Timeframes the data has for this symbol's instrument. */
export function timeframesOf(entries: DataEntry[], symbol: string): string[] {
  const s = seriesOf(entries.find((e) => e.symbol === symbol));
  if (!s) return [];
  const out = new Set<string>();
  for (const e of entries) {
    const o = seriesOf(e);
    if (o?.instrument === s.instrument) out.add(o.timeframe);
  }
  return [...out];
}

// Export.

function download(name: string, data: BlobPart, type: string) {
  const url = URL.createObjectURL(new Blob([data], { type }));
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 10_000);
}

const safeName = (s: string) => s.replace(/[^\w.-]+/g, "_");

/** Bars as CSV: time (ISO 8601, UTC), open, high, low, close, volume. */
export function barsCsv(d: BarData): string {
  const rows = ["time,open,high,low,close,volume"];
  for (let i = 0; i < d.time.length; i++) {
    rows.push(`${new Date(d.time[i]! * 1000).toISOString()},${d.open[i]},${d.high[i]},${d.low[i]},${d.close[i]},${d.volume[i]}`);
  }
  return rows.join("\n") + "\n";
}

/** Download a series' bars: CSV anywhere, Parquet from the desktop app's store. */
export async function exportBars(entry: DataEntry, format: "csv" | "parquet"): Promise<void> {
  const name = safeName(entry.store ? `${entry.store.instrument}_${entry.store.timeframe}` : entry.symbol);
  if (format === "parquet") {
    if (!entry.store) throw new Error("Parquet export needs the desktop app's store");
    const s = entry.store;
    const buf = await invoke<ArrayBuffer>("store_export_parquet", { source: s.source, instrument: s.instrument, timeframe: s.timeframe });
    download(`${name}.parquet`, buf, "application/vnd.apache.parquet");
    return;
  }
  download(`${name}.csv`, barsCsv(await loadLocalBars(entry)), "text/csv");
}

/** Download JSON (drawings, a layout). */
export function exportJson(name: string, json: string) {
  download(`${safeName(name)}.json`, json, "application/json");
}

// Timeframes beyond what is stored: built from finer bars (see timeframe.ts).

/** The timeframe a symbol shows when none is chosen. */
export function nativeTimeframe(entries: DataEntry[], symbol: string): string | null {
  const feed = FEEDS[symbol];
  if (feed) return feed.spec.kind === "binance" ? feed.spec.interval : null;
  const s = seriesOf(entries.find((e) => e.symbol === symbol));
  return s ? normTf(s.timeframe) : null;
}

/** What to load to show `symbol` in `tf`: a stored series, maybe resampled. */
export function planTimeframe(entries: DataEntry[], symbol: string, tf: string): { symbol: string; resample: string | null } | null {
  if (!tf) return { symbol, resample: null };
  const exact = withTimeframe(entries, symbol, tf) ?? withTimeframe(entries, symbol, tf.toUpperCase());
  if (exact) return { symbol: exact, resample: null };
  const s = seriesOf(entries.find((e) => e.symbol === symbol));
  if (!s) return null;
  // The coarsest stored series it can be built from (fewest bars to read).
  let best: { symbol: string; secs: number } | null = null;
  for (const e of entries) {
    const o = seriesOf(e);
    if (o?.instrument !== s.instrument || !canBuild(normTf(o.timeframe), tf)) continue;
    const secs = tfSeconds(normTf(o.timeframe)) ?? 0;
    if (!best || secs > best.secs) best = { symbol: e.symbol, secs };
  }
  return best && { symbol: best.symbol, resample: tf };
}

/** Timeframes a symbol can be shown in. */
export function timeframeChoices(entries: DataEntry[], symbol: string): string[] {
  const feed = FEEDS[symbol];
  if (feed) return feed.spec.kind === "binance" ? BINANCE_INTERVALS : [];
  return TIMEFRAMES.map((t) => t.tf).filter((tf) => planTimeframe(entries, symbol, tf) !== null);
}
