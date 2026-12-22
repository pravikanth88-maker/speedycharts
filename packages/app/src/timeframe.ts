// Timeframes: which ones a chart can show, and building them from finer bars.
//
// Stored series keep the timeframe they were fetched in ("1m", "1d", ...). A chart can
// show any longer timeframe made of whole bars of the finest stored one: 1-minute bars
// give 5m, 15m, 1h, 4h, D, W and M. Binance live feeds switch to Binance's own interval.

import type { BarData } from "@speedycharts/chart";

/** Timeframes offered, shortest first, with their buttons' labels. */
export const TIMEFRAMES: Array<{ tf: string; label: string; title: string }> = [
  { tf: "1s", label: "1s", title: "1 second" },
  { tf: "1m", label: "1m", title: "1 minute" },
  { tf: "3m", label: "3m", title: "3 minutes" },
  { tf: "5m", label: "5m", title: "5 minutes" },
  { tf: "15m", label: "15m", title: "15 minutes" },
  { tf: "30m", label: "30m", title: "30 minutes" },
  { tf: "1h", label: "1h", title: "1 hour" },
  { tf: "2h", label: "2h", title: "2 hours" },
  { tf: "4h", label: "4h", title: "4 hours" },
  { tf: "1d", label: "D", title: "1 day" },
  { tf: "1w", label: "W", title: "1 week" },
  { tf: "1M", label: "M", title: "1 month" },
];

const DAY = 86_400;

/** Seconds in a timeframe; months are about 30.44 days (for ordering only). */
export function tfSeconds(tf: string): number | null {
  const m = /^(\d+)([smhdwM])$/.exec(tf.trim());
  if (!m) {
    const t = tf.trim().toLowerCase();
    return t === "day" ? DAY : null;
  }
  const n = Number(m[1]);
  const unit: Record<string, number> = { s: 1, m: 60, h: 3600, d: DAY, w: 7 * DAY, M: Math.round(30.44 * DAY) };
  return n * unit[m[2]!]!;
}

/** "1D", "day" and "1d" are the same timeframe. */
export function normTf(tf: string): string {
  const t = tf.trim();
  if (/^\d+[DdHhWw]$/.test(t)) return t.toLowerCase();
  if (t.toLowerCase() === "day") return "1d";
  return t;
}

/** The timeframe of bars, from their usual spacing. */
export function inferTf(time: ArrayLike<number>): string | null {
  const n = time.length;
  if (n < 3) return null;
  const d: number[] = [];
  for (let i = Math.max(1, n - 500); i < n; i++) {
    const x = time[i]! - time[i - 1]!;
    if (x > 0) d.push(x);
  }
  d.sort((a, b) => a - b);
  const step = d[Math.floor(d.length / 2)];
  if (!step) return null;
  if (step >= 27 * DAY) return "1M";
  if (step >= 7 * DAY) return "1w";
  if (step >= DAY) return "1d";
  const best = TIMEFRAMES.filter((t) => (tfSeconds(t.tf) ?? 0) <= step).pop();
  return best?.tf ?? null;
}

/** Can `target` bars be built from whole `base` bars? */
export function canBuild(base: string, target: string): boolean {
  const b = tfSeconds(base);
  const t = tfSeconds(target);
  if (!b || !t || t < b) return false;
  if (normTf(base) === normTf(target)) return true;
  // Days, weeks and months are built from any intraday or daily bars.
  if (t >= DAY) return b <= DAY;
  return t % b === 0;
}

/** Session open (seconds after local midnight) intraday bars are counted from. */
function sessionOpen(exchange: string): number {
  // NSE and BSE open at 09:15; their hourly bars run 09:15, 10:15, ...
  return ["NSE", "BSE", "NFO", "BFO", "CDS", "INDICES"].includes(exchange.toUpperCase()) ? 9 * 3600 + 15 * 60 : 0;
}

/**
 * The start of the `target` bar that holds a time (UTC seconds). Intraday bars start at
 * the session open (09:15 on NSE); daily bars are stamped 00:00 UTC of the local date,
 * weeks start on Monday.
 */
export function barStarter(target: string, utcOffsetSecs: number, exchange = ""): (t: number) => number {
  const off = utcOffsetSecs;
  const secs = tfSeconds(target) ?? DAY;
  const open = sessionOpen(exchange);
  return (t) => {
    const local = t + off;
    const day = Math.floor(local / DAY);
    if (secs < DAY) {
      const sod = local - day * DAY;
      const anchor = sod >= open ? open : 0;
      return day * DAY + anchor + Math.floor((sod - anchor) / secs) * secs - off;
    }
    if (target === "1M") {
      const dt = new Date(day * DAY * 1000);
      return Date.UTC(dt.getUTCFullYear(), dt.getUTCMonth(), 1) / 1000;
    }
    if (secs >= 7 * DAY) {
      // 1970-01-01 was a Thursday: Monday is 3 days before it.
      const monday = day - ((((day + 3) % 7) + 7) % 7);
      return monday * DAY;
    }
    return day * DAY;
  };
}

/**
 * Aggregate bars into `target` bars (see `barStarter`): open of the first, highest high,
 * lowest low, close of the last, summed volume.
 */
export function resampleBars(d: BarData, target: string, exchange = ""): BarData {
  const start = barStarter(target, d.utcOffsetSecs, exchange);
  const n = d.time.length;
  const time = new Float64Array(n);
  const o = new Float64Array(n);
  const h = new Float64Array(n);
  const l = new Float64Array(n);
  const c = new Float64Array(n);
  const v = new Float64Array(n);
  let m = 0;
  for (let i = 0; i < n; i++) {
    const s = start(d.time[i]!);
    if (m > 0 && time[m - 1] === s) {
      h[m - 1] = Math.max(h[m - 1]!, d.high[i]!);
      l[m - 1] = Math.min(l[m - 1]!, d.low[i]!);
      c[m - 1] = d.close[i]!;
      v[m - 1] = v[m - 1]! + d.volume[i]!;
    } else {
      time[m] = s;
      o[m] = d.open[i]!;
      h[m] = d.high[i]!;
      l[m] = d.low[i]!;
      c[m] = d.close[i]!;
      v[m] = d.volume[i]!;
      m++;
    }
  }
  const label = TIMEFRAMES.find((t) => t.tf === target)?.label ?? target;
  return {
    ...d,
    detail: d.detail.replace(/\b(\d+[smhdwM]|[0-9]*[DWM])\b/i, tfText(label)),
    time: time.slice(0, m),
    open: o.slice(0, m),
    high: h.slice(0, m),
    low: l.slice(0, m),
    close: c.slice(0, m),
    volume: v.slice(0, m),
  };
}

/** "1d" reads "1D", but "1m" stays: "1M" is a month. */
export const tfText = (tf: string) => (/[smh]$/.test(tf) ? tf : tf.toUpperCase());

/** Binance kline intervals. */
export const BINANCE_INTERVALS = ["1s", "1m", "3m", "5m", "15m", "30m", "1h", "2h", "4h", "1d", "1w", "1M"];
