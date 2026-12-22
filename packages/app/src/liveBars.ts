// Turns Kite's live quotes into bars of the shown timeframe, continuing a stored series.
//
// Kite sends snapshots (about one a second), not every trade. Kite's own candles are
// fetched now and then and replace what the snapshots built (`merge`). Daily and longer
// bars use the day's open, high, low and volume from the quote, which are exact.
import type { BarData } from "@speedycharts/chart";
import type { Columns } from "./data";
import { barStarter, resampleBars, tfSeconds } from "./timeframe";

export interface Quote {
  last: number;
  /** Traded today. */
  volume: number;
  open: number;
  high: number;
  low: number;
  prevClose: number;
  /** UTC seconds of the last trade and of this snapshot (0: not sent). */
  tradeTime: number;
  time: number;
  /** The best five levels of the book, price and quantity; zeros where there is none. */
  bids?: Array<[number, number]>;
  asks?: Array<[number, number]>;
}

interface Bar {
  time: number;
  open: number;
  high: number;
  low: number;
  close: number;
  volume: number;
}

const DAY = 86_400;
/** Enough to rebuild the current month from its days. */
const KEEP = 45 * DAY;

const FIELDS = ["time", "open", "high", "low", "close", "volume"] as const;

function slice(c: Columns, from: number, to?: number): Columns {
  return Object.fromEntries(FIELDS.map((f) => [f, c[f].slice(from, to)])) as unknown as Columns;
}

function columns(bars: Bar[]): Columns {
  return Object.fromEntries(FIELDS.map((f) => [f, Float64Array.from(bars, (b) => b[f])])) as unknown as Columns;
}

function row(c: Columns, i: number): Bar {
  return Object.fromEntries(FIELDS.map((f) => [f, c[f][i]!])) as unknown as Bar;
}

/** The first index whose time is `t` or later. */
function lowerBound(time: Float64Array, t: number): number {
  let lo = 0;
  let hi = time.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (time[mid]! < t) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

/** The newest part of a series: what `LiveBars` needs of it. Copies. */
export function recentBars(d: BarData): BarData {
  const n = d.time.length;
  return { ...d, ...slice(d, n ? lowerBound(d.time, d.time[n - 1]! - KEEP) : 0) };
}

/** Trading hours, seconds after local midnight; null: any time. Quotes from outside
 *  (pre-open auction, closing session) belong to no intraday candle. */
function hours(exchange: string): [number, number] | null {
  if (["NSE", "BSE", "NFO", "BFO"].includes(exchange)) return [9.25 * 3600, 15.5 * 3600];
  if (["CDS", "BCD"].includes(exchange)) return [9 * 3600, 17 * 3600];
  return null;
}

export class LiveBars {
  private base: BarData;
  private readonly tf: string;
  private readonly exchange: string;
  private readonly start: (t: number) => number;
  private readonly intraday: boolean;
  /** The newest bar shown, and the bars built here since Kite's last candles. */
  private cur: Bar | null = null;
  private made: Bar[] = [];
  private prev: Quote | null = null;
  /** Daily and longer: this period before today, for day `day`. */
  private prior: { day: number; bar: Bar | null } | null = null;

  /** `recent` is the end of the stored series (`recentBars`); `tf` is what is shown. */
  constructor(recent: BarData, tf: string, exchange: string) {
    this.base = recent;
    this.tf = tf;
    this.exchange = exchange;
    this.start = barStarter(tf, recent.utcOffsetSecs, exchange);
    this.intraday = (tfSeconds(tf) ?? DAY) < DAY;
    const shown = resampleBars(recent, tf, exchange);
    if (shown.time.length) this.cur = row(shown, shown.time.length - 1);
  }

  private day(t: number): number {
    return Math.floor((t + this.base.utcOffsetSecs) / DAY);
  }

  /** The newest bar's start (UTC seconds). */
  get lastTime(): number {
    return this.cur?.time ?? 0;
  }

  /** Kite's own candles, in the stored timeframe: returns the shown bars to replace. */
  merge(tail: Columns): Columns | null {
    if (!tail.time.length) return null;
    const first = tail.time[0]!;
    const cut = lowerBound(this.base.time, first);
    const joined = Object.fromEntries(
      FIELDS.map((f) => {
        const out = new Float64Array(cut + tail[f].length);
        out.set(this.base[f].subarray(0, cut));
        out.set(tail[f], cut);
        return [f, out];
      }),
    ) as unknown as Columns;
    this.base = recentBars({ ...this.base, ...joined });
    this.prior = null;
    const all = resampleBars(this.base, this.tf, this.exchange);
    const shown = slice(all, lowerBound(all.time, this.start(first)));
    const bars = Array.from({ length: shown.time.length }, (_, i) => row(shown, i));
    const newest = bars[bars.length - 1]!;
    // Quotes may be ahead of Kite's candles: keep what is newer. A bar with a newer one
    // after it is finished, so Kite's version of it stands.
    const ahead = this.made.filter((b) => b.time > newest.time);
    const live = ahead.length ? undefined : this.made.find((b) => b.time === newest.time);
    if (live) {
      newest.high = Math.max(newest.high, live.high);
      newest.low = Math.min(newest.low, live.low);
      newest.close = live.close;
      newest.volume = Math.max(newest.volume, live.volume);
    }
    bars.push(...ahead);
    this.cur = bars[bars.length - 1]!;
    this.made = [...ahead];
    if (!ahead.length) this.made.push(this.cur);
    return columns(bars);
  }

  /** A quote: returns the bar it changed or opened, if any. */
  quote(q: Quote): Columns | null {
    const prev = this.prev;
    this.prev = q;
    if (!q.tradeTime || !(q.last > 0)) return null;
    // Only the order book moved.
    if (prev && prev.tradeTime === q.tradeTime && prev.last === q.last && prev.volume === q.volume) return null;
    const bar = this.intraday ? this.intradayBar(q, prev) : this.dayBar(q);
    if (!bar) return null;
    if (this.cur?.time !== bar.time || this.made[this.made.length - 1]?.time !== bar.time) this.made.push(bar);
    else this.made[this.made.length - 1] = bar;
    this.cur = bar;
    return columns([bar]);
  }

  private intradayBar(q: Quote, prev: Quote | null): Bar | null {
    const h = hours(this.exchange);
    const day = this.day(q.tradeTime);
    const sod = q.tradeTime + this.base.utcOffsetSecs - day * DAY;
    if (h && (sod < h[0] || sod >= h[1])) return null;
    const time = this.start(q.tradeTime);
    if (this.cur && time < this.cur.time) return null;
    const today = prev !== null && this.day(prev.tradeTime) === day;
    // The first quote only tells where the day's volume stands.
    const volume = today ? Math.max(0, q.volume - prev.volume) : prev ? q.volume : 0;
    // A new high or low of the day between two snapshots was traded in between.
    const high = today && q.high > prev.high ? Math.max(q.high, q.last) : q.last;
    const low = today && q.low > 0 && q.low < prev.low ? Math.min(q.low, q.last) : q.last;
    const c = this.cur;
    if (c && c.time === time) {
      return { time, open: c.open, high: Math.max(c.high, high), low: Math.min(c.low, low), close: q.last, volume: c.volume + volume };
    }
    return { time, open: q.last, high, low, close: q.last, volume };
  }

  private dayBar(q: Quote): Bar | null {
    if (!(q.open > 0 && q.high > 0 && q.low > 0)) return null;
    const time = this.start(q.tradeTime);
    if (this.cur && time < this.cur.time) return null;
    const day = this.day(q.tradeTime);
    if (this.prior?.day !== day) this.prior = { day, bar: this.periodBefore(time, day) };
    const p = this.prior.bar;
    return {
      time,
      open: p?.open ?? q.open,
      high: Math.max(p?.high ?? 0, q.high, q.last),
      low: Math.min(p?.low ?? Infinity, q.low, q.last),
      close: q.last,
      volume: (p?.volume ?? 0) + q.volume,
    };
  }

  /** The bar starting at `time`, from its days before `day`. */
  private periodBefore(time: number, day: number): Bar | null {
    const t = this.base.time;
    let from = t.length;
    while (from > 0 && this.start(t[from - 1]!) >= time) from--;
    let to = t.length;
    while (to > from && this.day(t[to - 1]!) >= day) to--;
    if (to <= from) return null;
    return row(resampleBars({ ...this.base, ...slice(this.base, from, to) }, this.tf, this.exchange), 0);
  }
}
