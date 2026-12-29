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
import { getPrefs } from "./prefs";
import { adjustSplits, continuousFutures, futuresName, type Basis, type BuiltSeries, type Contract } from "./series";
import { barsOf, listRecordings, loadRecording, type Recording } from "./orderflow";
import { FEEDS } from "./sources";
import { asRenko, baseTimeframe } from "./renko";
import { BINANCE_INTERVALS, canBuild, normTf, resampleBars, TIMEFRAMES, tfSeconds, tfText } from "./timeframe";

export interface DataEntry {
  /** Unique label, also the picker's value. */
  symbol: string;
  /** Dev server file (browser). */
  file: string;
  bars: number;
  /** A series in the desktop app's store. */
  store?: StoreSeries;
  /** Built from these futures contracts, nearest expiry first; `store` then only names it. */
  contracts?: StoreSeries[];
  /** Trades recorded from a stream; its bars are made from them. */
  recording?: Recording;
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
  const entries: DataEntry[] = list.map((s) => ({
    symbol:
      plain.get(s.instrument) === s
        ? s.instrument
        : [s.instrument, s.timeframe, ...(sources.get(s.instrument)!.size > 1 ? [s.source] : [])].join(" · "),
    file: "",
    bars: s.bars,
    store: s,
  }));
  return [...entries, ...continuousEntries(list), ...recordedEntries(await listRecordings())];
}

/** Recordings that are series of their own. Kite's belong to the stored series. */
function recordedEntries(list: Recording[]): DataEntry[] {
  return list
    .filter((r) => r.source === "binance")
    .map((r) => {
      const [first, last] = [Math.floor(r.from / 1000), Math.floor(r.to / 1000)];
      const store = { source: "recorded", instrument: r.instrument, timeframe: "1s", exchange: "", utcOffsetSecs: 0, bars: last - first, first, last };
      return { symbol: `${r.instrument} · recorded`, file: "", bars: store.bars, store, recording: r };
    });
}

/** The most of a recording shown at once: its last day. */
const RECORDED_MS = 86_400_000;
let loaded: { of: Recording; flow: ReturnType<typeof loadRecording> } | null = null;

/** A recorded entry's trades and books; the last one asked for is kept. */
export function recordedFlow(r: Recording): ReturnType<typeof loadRecording> {
  if (loaded?.of !== r) {
    const flow = loadRecording(r.source, r.instrument, Math.max(r.from, r.to - RECORDED_MS), r.to);
    loaded = { of: r, flow };
    flow.catch(() => (loaded = null));
  }
  return loaded!.flow;
}

/** A continuous series for every underlying with two or more stored futures contracts. */
function continuousEntries(list: StoreSeries[]): DataEntry[] {
  const groups = new Map<string, Array<{ month: number; s: StoreSeries }>>();
  for (const s of list) {
    const f = futuresName(s.instrument);
    if (!f) continue;
    const key = [f.root, s.timeframe, s.source].join("|");
    groups.set(key, [...(groups.get(key) ?? []), { month: f.month, s }]);
  }
  const names = new Set<string>();
  return [...groups].flatMap(([key, group]) => {
    if (group.length < 2) return [];
    const [root, timeframe, source] = key.split("|") as [string, string, string];
    const contracts = group.sort((a, b) => a.month - b.month).map((g) => g.s);
    let symbol = `${root} continuous futures`;
    if (timeframe !== "1d") symbol += ` · ${timeframe}`;
    if (names.has(symbol)) symbol += ` · ${source}`;
    names.add(symbol);
    const store: StoreSeries = {
      ...contracts[0]!,
      instrument: `${root} continuous`,
      bars: contracts.reduce((n, c) => n + c.bars, 0),
      first: Math.min(...contracts.map((c) => c.first)),
      last: Math.max(...contracts.map((c) => c.last)),
    };
    return [{ symbol, file: "", bars: store.bars, store, contracts }];
  });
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

/** A stored series, or in the desktop app only its bars since `from` (UTC seconds). */
async function loadStore(s: StoreSeries, from?: number): Promise<BarData> {
  const q = { source: s.source, instrument: s.instrument, timeframe: s.timeframe };
  let buf: ArrayBuffer;
  if (isTauri()) {
    buf = await invoke<ArrayBuffer>("store_load", { ...q, from });
  } else {
    const res = await fetch(`/__store/load?${new URLSearchParams(q)}`);
    if (!res.ok) throw new Error(`could not load ${s.instrument} ${s.timeframe}: HTTP ${res.status}`);
    buf = await res.arrayBuffer();
  }
  const detail = [s.exchange, tfText(s.timeframe), `${s.source} data`].filter(Boolean).join(" · ");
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

/** Sources whose stock prices are as traded, not adjusted for splits and bonuses. */
export const AS_TRADED = new Set(["nse"]);

/** The last price and its change from the bar before, reading no more of the series than that takes. */
export async function loadQuote(entry: DataEntry): Promise<{ last: number; change: number } | null> {
  const s = entry.store;
  const step = s ? (tfSeconds(normTf(s.timeframe)) ?? 86_400) : 0;
  // Far enough back for two bars over any holiday.
  const from = s && !entry.recording ? s.last - Math.max(20 * 86_400, 3 * step) : undefined;
  const near = entry.contracts ? { ...entry, contracts: entry.contracts.filter((c) => c.last >= from!) } : entry;
  let { data } = await loadSeries(near, from);
  if (data.close.length < 2 && from !== undefined) ({ data } = await loadSeries(entry));
  const last = data.close.at(-1);
  const prev = data.close.at(-2);
  return last === undefined ? null : { last, change: prev ? (last / prev - 1) * 100 : 0 };
}

/** An entry's bars as the user wants them: futures joined, splits adjusted. */
export async function loadSeries(entry: DataEntry, from?: number): Promise<BuiltSeries> {
  const prefs = getPrefs();
  if (entry.contracts) {
    const contracts: Contract[] = [];
    // A few at a time: a long history is a few hundred contracts.
    for (let i = 0; i < entry.contracts.length; i += 8) {
      const part = entry.contracts.slice(i, i + 8);
      contracts.push(...(await Promise.all(part.map(async (s) => ({ name: s.instrument, data: await loadStore(s, from) })))));
    }
    const built = continuousFutures(contracts, prefs.adjusted ? prefs.rollMethod : "none", prefs.rollDays, entry.symbol);
    if (!built) throw new Error(`${entry.symbol} has no bars`);
    return built;
  }
  const data = await loadLocalBars(entry, from);
  if (prefs.adjusted && entry.store && AS_TRADED.has(entry.store.source)) return adjustSplits(data);
  return { data, basis: [], marks: [] };
}

export async function loadLocalBars(entry: DataEntry, from?: number): Promise<BarData> {
  if (entry.contracts) return (await loadSeries(entry)).data;
  if (entry.recording) {
    const { trades } = await recordedFlow(entry.recording);
    return { symbol: entry.recording.instrument, detail: "Recorded from Binance · UTC", utcOffsetSecs: 0, ...barsOf(trades, 1000) };
  }
  if (entry.store) return loadStore(entry.store, from);
  const res = await fetch(`/__data/bars/${encodeURIComponent(entry.file)}`);
  if (!res.ok) throw new Error(`could not load ${entry.file}: HTTP ${res.status}`);
  const f = (await res.json()) as BarFile;
  const exchange = f.exchange ?? "";
  const detail = [exchange, tfText(f.interval ?? ""), f.source ? `${f.source} data` : ""]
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
  if (entry?.recording) return `${entry.recording.source}/${entry.recording.instrument}`;
  if (entry?.store) return `${entry.store.source}/${entry.store.instrument}`;
  if (entry) return `dev/${entry.symbol}`;
  return fallback;
}

// Documents (drawings, layouts, watchlists, the workspace) live in the desktop app's
// SQLite app store, or in localStorage in the browser.
export type DocKind = "drawings" | "workspace" | "layouts" | "watchlists" | "settings" | "plans" | "ivhistory" | "analyses" | "templates" | "apis" | "screens";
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

/** Asks every chart to save drawings it is still holding back. */
export const FLUSH_EVENT = "speedycharts:flush-drawings";
let lastSave: Promise<unknown> = Promise.resolve();

/** The instrument's drawings, including changes made a moment ago. */
export async function currentDrawings(key: string): Promise<string | null> {
  window.dispatchEvent(new Event(FLUSH_EVENT));
  await lastSave;
  return loadDrawings(key);
}

export async function saveDrawings(key: string, json: string, from = ""): Promise<void> {
  const put = docPut("drawings", key, json);
  lastSave = put.catch(() => {});
  await put;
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

export function saveFile(name: string, data: BlobPart, type: string) {
  download(safeName(name), data, type);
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
    if (!entry.store || entry.contracts || entry.recording) throw new Error("Parquet export needs a stored series; use CSV");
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

/** The finest stored intraday series of the same instrument, if finer than the one shown. */
export function finerEntry(entries: DataEntry[], symbol: string, shown: string): DataEntry | null {
  const s = seriesOf(entries.find((e) => e.symbol === symbol));
  if (!s) return null;
  let best: { entry: DataEntry; secs: number } | null = null;
  for (const e of entries) {
    const o = seriesOf(e);
    if (o?.instrument !== s.instrument) continue;
    const secs = tfSeconds(normTf(o.timeframe)) ?? Infinity;
    if (secs < 86_400 && secs < (tfSeconds(normTf(shown)) ?? Infinity) && (!best || secs < best.secs)) best = { entry: e, secs };
  }
  return best && best.entry;
}

/** What to load to show `symbol` in `tf`: a stored series, maybe resampled. */
export function planTimeframe(entries: DataEntry[], symbol: string, tf: string): { symbol: string; resample: string | null } | null {
  tf = baseTimeframe(tf);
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

/** The bars a chart of `symbol` in `tf` shows, and how their prices were adjusted. */
export async function loadShown(entries: DataEntry[], symbol: string, tf: string): Promise<{ data: BarData; basis: Basis }> {
  const plan = planTimeframe(entries, symbol, tf);
  const entry = plan && entries.find((e) => e.symbol === plan.symbol);
  if (!plan || !entry) throw new Error("This needs a stored series on the chart, not a live or demo one");
  const { data, basis } = await loadSeries(entry);
  return { data: asRenko(plan.resample ? resampleBars(data, plan.resample, entry.store?.exchange ?? "") : data, tf), basis };
}

/** Timeframes a symbol can be shown in. */
export function timeframeChoices(entries: DataEntry[], symbol: string): string[] {
  const feed = FEEDS[symbol];
  if (feed) return feed.spec.kind === "binance" ? BINANCE_INTERVALS : [];
  return TIMEFRAMES.map((t) => t.tf).filter((tf) => planTimeframe(entries, symbol, tf) !== null);
}
