// Order-flow settings, and recordings of trades and order books (desktop app).
import type { BarData, FlowConfig, FlowData } from "@speedycharts/chart";
import { invoke, isTauri } from "@tauri-apps/api/core";

export const FLOW_OFF: FlowConfig = {
  footprint: "off",
  row: 0,
  ratio: 3,
  stack: 3,
  cvd: "off",
  cvdReset: true,
  delta: false,
  spread: false,
  big: 0,
  heatmap: false,
  profile: "off",
};

/** Whether a config draws anything, so trades are worth fetching. */
export const flowOn = (f: FlowConfig) => f.footprint !== "off" || f.cvd !== "off" || f.delta || f.spread || f.big !== 0 || f.heatmap || f.profile !== "off";

/** A saved config with anything missing or wrong replaced; the engine clamps the numbers. */
export function parseFlow(v: unknown): FlowConfig {
  if (!v || typeof v !== "object") return FLOW_OFF;
  const out: Record<string, unknown> = { ...FLOW_OFF };
  const allowed: Record<string, string[]> = {
    footprint: ["off", "pair", "delta", "total"],
    cvd: ["off", "line", "candles"],
    profile: ["off", "split", "delta"],
  };
  for (const [k, was] of Object.entries(FLOW_OFF)) {
    const x = (v as Record<string, unknown>)[k];
    if (typeof x !== typeof was) continue;
    if (allowed[k] ? allowed[k]!.includes(x as string) : typeof x !== "number" || Number.isFinite(x)) out[k] = x;
  }
  return out as unknown as FlowConfig;
}

/** Bars closed by what traded, not by the clock, are kept as a timeframe like "delta:50". */
export const RULES = ["trades", "volume", "range", "delta", "imbalance"] as const;
export type RuleKind = (typeof RULES)[number];

export function parseRule(timeframe: string): { kind: RuleKind; size: number } | null {
  const [kind, n, more] = timeframe.split(":");
  const size = Number(n);
  return more === undefined && RULES.includes(kind as RuleKind) && Number.isFinite(size) && size > 0 ? { kind: kind as RuleKind, size } : null;
}

/** A recorded instrument; times are UTC ms. */
export interface Recording {
  source: "kite" | "binance";
  instrument: string;
  from: number;
  to: number;
}

export async function listRecordings(): Promise<Recording[]> {
  if (!isTauri()) return [];
  try {
    return await invoke<Recording[]>("flow_list");
  } catch {
    return []; // the charts work without
  }
}

/** The shell's binary recording (see `flow_load` in the desktop shell). */
export function decodeFlow(buf: ArrayBuffer): FlowData & { trades: NonNullable<FlowData["trades"]> } {
  const v = new Float64Array(buf);
  const [n, m, g, estimated] = [v[0]!, v[1]!, v[2]!, v[3]!];
  let at = 4;
  const col = (len: number) => v.slice(at, (at += len));
  const trades = { time: col(n), price: col(n), size: col(n), buy: col(n) };
  const [time, bid, price, size] = [col(m), col(m), col(m), col(m)];
  const books: NonNullable<FlowData["books"]> = [];
  // Each book lists its bids, then its asks.
  for (let i = 0; i < m; ) {
    const t = time[i]!;
    const from = i;
    while (i < m && time[i] === t && bid[i] === 1) i++;
    const mid = i;
    while (i < m && time[i] === t && bid[i] === 0) i++;
    books.push({ time: t, bidPrice: price.slice(from, mid), bidSize: size.slice(from, mid), askPrice: price.slice(mid, i), askSize: size.slice(mid, i) });
  }
  const gaps: Array<[number, number]> = [];
  for (let i = 0; i < g; i++) gaps.push([v[at + i * 2]!, v[at + i * 2 + 1]!]);
  return { trades, books, gaps, estimated: estimated === 1 };
}

export async function loadRecording(source: string, instrument: string, from: number, to: number) {
  return decodeFlow(await invoke<ArrayBuffer>("flow_load", { source, instrument, from: Math.round(from), to: Math.round(to) }));
}

/** Bars of `stepMs` from trades in time order. */
export function barsOf(t: NonNullable<FlowData["trades"]>, stepMs: number): Pick<BarData, "time" | "open" | "high" | "low" | "close" | "volume"> {
  const rows: number[][] = [];
  let bar: number[] | null = null;
  for (let i = 0; i < t.time.length; i++) {
    const at = (Math.floor(t.time[i]! / stepMs) * stepMs) / 1000;
    const p = t.price[i]!;
    if (!bar || at > bar[0]!) rows.push((bar = [at, p, p, p, p, 0]));
    bar[2] = Math.max(bar[2]!, p);
    bar[3] = Math.min(bar[3]!, p);
    bar[4] = p;
    bar[5]! += t.size[i]!;
  }
  const col = (c: number) => Float64Array.from(rows, (r) => r[c]!);
  return { time: col(0), open: col(1), high: col(2), low: col(3), close: col(4), volume: col(5) };
}

/** What the desktop app is recording now. */
export async function recordingNow(): Promise<{ kite: string[]; binance: string[] }> {
  return invoke("flow_recording");
}

export async function setRecording(source: "kite" | "binance", key: string, on: boolean): Promise<void> {
  await invoke("flow_record", { source, key, on });
}
