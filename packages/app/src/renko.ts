// Renko: bricks of one height, made from the closes of stored bars. A chart shows them as
// the timeframe "renko:SIZE:BASE", e.g. "renko:auto:1d" or "renko:25:15m".

import type { BarData } from "@speedycharts/chart";

export interface Renko {
  /** Brick height in price; null picks one from the usual range of a bar. */
  size: number | null;
  /** The timeframe whose closes make the bricks; "" is the stored one. */
  base: string;
}

export function parseRenko(timeframe: string): Renko | null {
  const [kind, size, base = "", more] = timeframe.split(":");
  if (kind !== "renko" || more !== undefined) return null;
  if (size === "auto") return { size: null, base };
  const n = Number(size);
  return n > 0 && Number.isFinite(n) ? { size: n, base } : null;
}

export const renkoTimeframe = (r: Renko) => `renko:${r.size ?? "auto"}:${r.base}`;

/** The timeframe under a Renko one; others are returned as they are. */
export const baseTimeframe = (timeframe: string) => parseRenko(timeframe)?.base ?? timeframe;

/** About the average range of the last 14 bars, as 1, 2 or 5 times a power of ten. */
export function autoBrick(d: BarData): number {
  const n = d.time.length;
  const from = Math.max(1, n - 14);
  let sum = 0;
  for (let i = from; i < n; i++) sum += Math.max(d.high[i]!, d.close[i - 1]!) - Math.min(d.low[i]!, d.close[i - 1]!);
  const range = sum / Math.max(1, n - from) || Math.abs(d.close[n - 1] ?? 1) / 100 || 1;
  const ten = 10 ** Math.floor(Math.log10(range));
  const lead = range / ten;
  return Number(((lead < 1.5 ? 1 : lead < 3.5 ? 2 : lead < 7.5 ? 5 : 10) * ten).toPrecision(1));
}

/**
 * Bricks from closes: one more each time the close is a whole brick beyond the last one,
 * and two brick heights to turn around. A bar's volume, with that of the bars before it
 * that made no brick, is shared by the bricks it makes. Those bricks are a second apart,
 * so that every brick has its own time; after a big gap they can run past the next bar.
 */
export function renkoBars(d: BarData, size: number): BarData {
  const time: number[] = [];
  const open: number[] = [];
  const close: number[] = [];
  const volume: number[] = [];
  const n = d.time.length;
  // Counted in bricks from zero: adding the size up again and again would drift.
  let edge = n ? Math.round(d.close[0]! / size) : 0;
  let dir = 0;
  let waiting = 0;
  for (let i = 0; i < n; i++) {
    waiting += d.volume[i]!;
    // The small allowance keeps a close exactly on the edge from rounding below it.
    const at = d.close[i]! / size;
    const up = Math.floor(at + 1e-9) - edge;
    const down = edge - Math.ceil(at - 1e-9);
    const move = up >= (dir < 0 ? 2 : 1) ? 1 : down >= (dir > 0 ? 2 : 1) ? -1 : 0;
    if (!move) continue;
    // Turning around starts from the other side of the last brick.
    const turned = dir !== 0 && move !== dir;
    const count = (move > 0 ? up : down) - (turned ? 1 : 0);
    if (turned) edge += move;
    if (time.length + count > 2_000_000) throw new Error(`A brick of ${size} is too small for these prices`);
    for (let k = 0; k < count; k++) {
      time.push(Math.max(d.time[i]!, (time[time.length - 1] ?? -Infinity) + 1));
      open.push(edge * size);
      edge += move;
      close.push(edge * size);
      volume.push(waiting / count);
    }
    dir = move;
    waiting = 0;
  }
  const tidy = (v: number[]) => Float64Array.from(v, (x) => Number(x.toPrecision(12)));
  const o = tidy(open);
  const c = tidy(close);
  return {
    ...d,
    detail: `${d.detail} · Renko ${size}`,
    time: Float64Array.from(time),
    open: o,
    high: o.map((x, i) => Math.max(x, c[i]!)),
    low: o.map((x, i) => Math.min(x, c[i]!)),
    close: c,
    volume: Float64Array.from(volume),
  };
}

/** `d` as the timeframe asks: bricks, or unchanged. */
export function asRenko(d: BarData, timeframe: string): BarData {
  const r = parseRenko(timeframe);
  return r ? renkoBars(d, r.size ?? autoBrick(d)) : d;
}
