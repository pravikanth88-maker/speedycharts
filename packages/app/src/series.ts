// Series built from stored ones: split-adjusted prices, and continuous futures.
//
// Exchange files hold prices as traded. A split or bonus then shows as a jump, and each
// futures contract is a short series of its own. Both are repaired here by scaling (or
// shifting) the older bars; the newest prices are always the real ones. `Basis` records
// what was done, so drawings can be kept in traded prices.
import type { BarData, ChartMark } from "@speedycharts/chart";

/** How bars before `until` (UTC seconds) were changed: shown = traded × mul + add. */
export interface BasisStep {
  until: number;
  mul: number;
  add: number;
}

/** By `until`, oldest first; bars after the last step are as traded. */
export type Basis = BasisStep[];

export interface BuiltSeries {
  data: BarData;
  basis: Basis;
  marks: ChartMark[];
}

function stepAt(basis: Basis, time: number): BasisStep | null {
  for (const s of basis) if (time < s.until) return s;
  return null;
}

export function toShown(basis: Basis, time: number, price: number): number {
  const s = stepAt(basis, time);
  return s ? price * s.mul + s.add : price;
}

export function toTraded(basis: Basis, time: number, price: number): number {
  const s = stepAt(basis, time);
  return s ? (price - s.add) / s.mul : price;
}

interface DrawingDoc {
  drawings: Array<{ points: Array<{ time: number; price: number }> }>;
}

/** Drawings with every anchor's price passed through `f` (`toShown` or `toTraded`). */
export function convertDrawings<T extends DrawingDoc>(doc: T, basis: Basis, f: typeof toShown): T {
  if (!basis.length) return doc;
  return {
    ...doc,
    drawings: doc.drawings.map((d) => ({ ...d, points: d.points.map((p) => ({ ...p, price: f(basis, p.time, p.price) })) })),
  };
}

const SPLIT = "#ab47bc";
const ROLL = "#ff9800";

/**
 * Split and bonus ratios (new price / old price), as data health looks for. The 1:4 bonus
 * (0.8) is left out: an ordinary crash can look like it, and this changes prices.
 */
const RATIOS: Array<[number, string]> = [
  [1 / 2, "1:2"],
  [1 / 3, "1:3"],
  [1 / 4, "1:4"],
  [1 / 5, "1:5"],
  [1 / 10, "1:10"],
  [2 / 3, "2:3"],
  [2, "2:1"],
  [5, "5:1"],
  [10, "10:1"],
];
const TOLERANCE = 0.03;

/** Splits and bonuses found as jumps: the bar's index and the price ratio. */
export function findSplits(d: BarData): Array<{ index: number; ratio: number; name: string }> {
  const out = [];
  for (let i = 1; i < d.time.length; i++) {
    const prev = d.close[i - 1]!;
    if (!(prev > 0)) continue;
    // The open must jump, and the day must stay there: a bad open alone is not a split.
    const jump = d.open[i]! / prev;
    if (jump > 0.72 && jump < 1.8) continue;
    const hit = RATIOS.find(([r]) => Math.abs(jump / r - 1) < TOLERANCE && Math.abs(d.close[i]! / prev / r - 1) < 0.2);
    if (hit) out.push({ index: i, ratio: hit[0], name: hit[1] });
  }
  return out;
}

/** Scale the bars before each split so the series runs through it; volume the other way. */
export function adjustSplits(d: BarData): BuiltSeries {
  const splits = findSplits(d);
  if (!splits.length) return { data: d, basis: [], marks: [] };
  const col = (c: Float64Array) => c.slice();
  const data = { ...d, open: col(d.open), high: col(d.high), low: col(d.low), close: col(d.close), volume: col(d.volume) };
  const basis: Basis = [];
  let mul = 1;
  let end = d.time.length;
  for (const s of [...splits].reverse()) {
    for (let i = s.index; i < end; i++) scale(data, i, mul);
    end = s.index;
    mul *= s.ratio;
    basis.unshift({ until: d.time[s.index]!, mul, add: 0 });
  }
  for (let i = 0; i < end; i++) scale(data, i, mul);
  return {
    data: { ...data, detail: `${d.detail} · split-adjusted` },
    basis,
    marks: splits.map((s) => ({ time: d.time[s.index]!, text: `Split ${s.name}`, color: SPLIT })),
  };
}

function scale(d: BarData, i: number, mul: number) {
  if (mul === 1) return;
  for (const c of [d.open, d.high, d.low, d.close]) c[i] = c[i]! * mul;
  d.volume[i] = d.volume[i]! / mul;
}

// Continuous futures.

const MONTHS = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];

/** "NIFTY26DECFUT" → its underlying and a sortable month; null for anything else. */
export function futuresName(name: string): { root: string; month: number } | null {
  const m = /^(.+?)(\d\d)([A-Z]{3})FUT$/.exec(name);
  const month = m ? MONTHS.indexOf(m[3]!) : -1;
  if (!m || month < 0) return null;
  // Exchange files start in 2000.
  return { root: m[1]!, month: (2000 + Number(m[2])) * 12 + month };
}

export type RollMethod = "ratio" | "difference" | "none";

export interface Contract {
  name: string;
  data: BarData;
}

/** The last index at or before `t`, or -1. */
function indexAt(time: Float64Array, t: number): number {
  let lo = 0;
  let hi = time.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (time[mid]! <= t) lo = mid + 1;
    else hi = mid;
  }
  return lo - 1;
}

/**
 * One series from consecutive contracts (nearest expiry first): each is used until
 * `daysBefore` of its bars' days are left, then the next one takes over. The older part is
 * scaled ("ratio") or shifted ("difference") by the price gap on the day of the roll.
 */
export function continuousFutures(contracts: Contract[], method: RollMethod, daysBefore: number, label: string): BuiltSeries | null {
  const list = contracts.filter((c) => c.data.time.length > 0);
  if (!list.length) return null;
  const newest = Math.max(...list.map((c) => c.data.time.at(-1)!));
  const off = list[0]!.data.utcOffsetSecs;
  const day = (t: number) => Math.floor((t + off) / 86_400);

  interface Part {
    c: Contract;
    from: number;
    to: number; // exclusive
  }
  const parts: Part[] = [];
  let after = -Infinity;
  for (let k = 0; k < list.length; k++) {
    const c = list[k]!;
    const time = c.data.time;
    const from = indexAt(time, after) + 1;
    let to = time.length;
    const next = list[k + 1];
    // A contract that still trades on the newest day has not rolled yet.
    const expired = day(time.at(-1)!) < day(newest);
    if (expired && next && daysBefore > 0) {
      const days = [...new Set(Array.from(time.subarray(Math.max(0, time.length - 5000)), day))];
      const lastDay = days[days.length - 1 - daysBefore];
      if (lastDay !== undefined) while (to > from && day(time[to - 1]!) > lastDay) to--;
    }
    if (to > from) {
      parts.push({ c, from, to });
      after = time[to - 1]!;
    }
    if (!expired) break;
  }
  if (!parts.length) return null;

  // From the newest contract back, collect the change each older one needs.
  const change: Array<{ mul: number; add: number }> = parts.map(() => ({ mul: 1, add: 0 }));
  const marks: ChartMark[] = [];
  const basis: Basis = [];
  for (let k = parts.length - 2; k >= 0; k--) {
    const cur = parts[k]!;
    const next = parts[k + 1]!;
    const t = cur.c.data.time[cur.to - 1]!;
    const a = cur.c.data.close[cur.to - 1]!;
    // Both contracts' prices at the same moment; without an overlap the gap is unknown.
    const j = indexAt(next.c.data.time, t);
    const b = j >= 0 && day(next.c.data.time[j]!) === day(t) ? next.c.data.close[j]! : a;
    const later = change[k + 1]!;
    // shown = later(b) where the older contract stood at a.
    if (method === "ratio" && a > 0 && b > 0) change[k] = { mul: (later.mul * b) / a, add: later.add };
    else if (method === "difference") change[k] = { mul: later.mul, add: later.add + (b - a) * later.mul };
    else change[k] = { ...later };
    const until = next.c.data.time[next.from]!;
    marks.unshift({ time: until, text: `Roll to ${next.c.name} (${b >= a ? "+" : ""}${(b - a).toFixed(2)})`, color: ROLL });
    if (change[k]!.mul !== 1 || change[k]!.add !== 0) basis.unshift({ until, ...change[k]! });
  }

  const n = parts.reduce((s, p) => s + p.to - p.from, 0);
  const out = { time: new Float64Array(n), open: new Float64Array(n), high: new Float64Array(n), low: new Float64Array(n), close: new Float64Array(n), volume: new Float64Array(n) };
  let at = 0;
  parts.forEach((p, k) => {
    const { mul, add } = change[k]!;
    for (let i = p.from; i < p.to; i++, at++) {
      out.time[at] = p.c.data.time[i]!;
      for (const f of ["open", "high", "low", "close"] as const) out[f][at] = p.c.data[f][i]! * mul + add;
      out.volume[at] = p.c.data.volume[i]!;
    }
  });
  const how = method === "none" ? "not adjusted" : `${method}-adjusted`;
  return { data: { ...list[0]!.data, ...out, symbol: label, detail: `${list[0]!.data.detail} · ${how}` }, basis, marks };
}
