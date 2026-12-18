// Loading bar data for the app.
//
// In development, bar files live in <repo>/data/bars (git-ignored) and are served by
// the dev server at /__data/bars. Format: index.json lists files; each file holds
// { symbol, exchange, interval, source, time[], open[], high[], low[], close[], volume[] },
// with time in seconds since the Unix epoch (UTC). Without files, the app shows a
// synthetic series.
import type { BarData } from "@speedycharts/chart";

export interface DataEntry {
  symbol: string;
  file: string;
  bars: number;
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
