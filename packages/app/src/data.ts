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

export interface DataEntry {
  /** Unique label, also the picker's value. */
  symbol: string;
  /** Dev server file (browser). */
  file: string;
  bars: number;
  /** A series in the desktop app's store. */
  store?: StoreSeries;
}

interface StoreSeries {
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
  const list = await invoke<StoreSeries[]>("store_list");
  // One instrument in several timeframes or sources gets a qualified label.
  const count = new Map<string, number>();
  for (const s of list) count.set(s.instrument, (count.get(s.instrument) ?? 0) + 1);
  return list.map((s) => ({
    symbol: count.get(s.instrument)! > 1 ? `${s.instrument} · ${s.timeframe} · ${s.source}` : s.instrument,
    file: "",
    bars: s.bars,
    store: s,
  }));
}

async function loadStore(s: StoreSeries): Promise<BarData> {
  const buf = await invoke<ArrayBuffer>("store_load", {
    source: s.source,
    instrument: s.instrument,
    timeframe: s.timeframe,
  });
  // u64 count, then six f64 columns (time, open, high, low, close, volume), little-endian.
  const n = Number(new DataView(buf).getBigUint64(0, true));
  const col = (i: number) => new Float64Array(buf.slice(8 + i * n * 8, 8 + (i + 1) * n * 8));
  const detail = [s.exchange, s.timeframe.toUpperCase(), `${s.source} data`].filter(Boolean).join(" · ");
  return {
    symbol: s.instrument,
    detail,
    utcOffsetSecs: s.utcOffsetSecs,
    time: col(0),
    open: col(1),
    high: col(2),
    low: col(3),
    close: col(4),
    volume: col(5),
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
  try {
    const res = await fetch("/__data/bars/index.json");
    if (!res.ok) return [];
    const list = (await res.json()) as DataEntry[];
    return Array.isArray(list) ? list : [];
  } catch {
    return [];
  }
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

const LOCAL = "speedycharts.drawings.";

export async function loadDrawings(key: string): Promise<string | null> {
  if (isTauri()) return invoke<string | null>("drawings_get", { key });
  return localStorage.getItem(LOCAL + key);
}

export async function saveDrawings(key: string, json: string): Promise<void> {
  if (isTauri()) {
    await invoke("drawings_put", { key, json });
    return;
  }
  localStorage.setItem(LOCAL + key, json);
}
