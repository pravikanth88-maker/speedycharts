// Option plans as the app keeps and shares them (docs/formats/option-plan.md).
import type { PlanAnalysis, PlanLeg, PlanOverlay } from "@speedycharts/chart";

export interface SavedLeg {
  kind: "call" | "put" | "future";
  strike: number;
  /** Units; negative when sold. */
  qty: number;
  entryPrice: number;
  ivPct: number;
  /** YYYY-MM-DD; empty for futures and stock. */
  expiry: string;
}

export interface OptionPlan {
  type: "speedycharts.option-plan";
  version: 1;
  name: string;
  underlying: string;
  /** When it was made, ISO 8601. */
  created: string;
  /** The underlying's (or its future's) price then. */
  forward: number;
  ratePct: number;
  /** Units per lot. */
  lot: number;
  legs: SavedLeg[];
}

const DAY = 86_400_000;

/** Expiry moment of a date: 15:30 in India (10:00 UTC), when NSE options stop trading. */
export const expiryTime = (date: string): number => Date.parse(`${date}T10:00:00Z`);

export function daysTo(date: string, now: number): number {
  return Math.max(0, (expiryTime(date) - now) / DAY);
}

/** The date `days` from now, for a new plan. */
export const dateIn = (days: number, now: number): string => new Date(now + days * DAY).toISOString().slice(0, 10);

export function engineLegs(plan: OptionPlan, now: number): PlanLeg[] {
  return plan.legs.map((l) => ({
    kind: l.kind,
    strike: l.strike,
    qty: l.qty,
    entryPrice: l.entryPrice,
    iv: l.ivPct / 100,
    days: l.kind === "future" ? 0 : daysTo(l.expiry, now),
  }));
}

const num = (v: unknown): v is number => typeof v === "number" && Number.isFinite(v);

/** A plan from JSON; throws with the reason when it isn't one. */
export function parsePlan(json: string): OptionPlan {
  let p: Partial<OptionPlan>;
  try {
    p = JSON.parse(json) as Partial<OptionPlan>;
  } catch {
    throw new Error("This file is not JSON");
  }
  if (!p || p.type !== "speedycharts.option-plan") throw new Error("This file is not a SpeedyCharts option plan");
  if (p.version !== 1) throw new Error(`This plan needs a newer SpeedyCharts (format ${String(p.version)})`);
  if (!num(p.forward) || p.forward <= 0 || !Array.isArray(p.legs) || !p.legs.length) throw new Error("The plan has no price or no legs");
  const legs = p.legs.map((l, i) => {
    const option = l?.kind === "call" || l?.kind === "put";
    const good =
      (option || l?.kind === "future") &&
      num(l.qty) &&
      l.qty !== 0 &&
      num(l.entryPrice) &&
      (!option || (num(l.strike) && l.strike > 0 && num(l.ivPct) && l.ivPct > 0 && /^\d{4}-\d\d-\d\d$/.test(l.expiry) && Number.isFinite(expiryTime(l.expiry))));
    if (!good) throw new Error(`Leg ${i + 1} of the plan is incomplete`);
    return { kind: l.kind, strike: option ? l.strike : 0, qty: l.qty, entryPrice: l.entryPrice, ivPct: option ? l.ivPct : 0, expiry: option ? l.expiry : "" };
  });
  return {
    type: "speedycharts.option-plan",
    version: 1,
    name: String(p.name ?? "Plan").slice(0, 80),
    underlying: String(p.underlying ?? "").slice(0, 80),
    created: Number.isFinite(Date.parse(p.created ?? "")) ? p.created! : new Date().toISOString(),
    forward: p.forward,
    ratePct: num(p.ratePct) ? p.ratePct : 6.5,
    lot: num(p.lot) && p.lot > 0 ? p.lot : 1,
    legs,
  };
}

/** The plan's grid placed on the chart, from `now` to the first expiry. */
export function overlayOf(plan: OptionPlan, a: PlanAnalysis, now: number, forward: number): PlanOverlay {
  return {
    name: plan.name,
    times: a.gridDays.map((d) => now / 1000 + d * 86_400),
    prices: a.gridPrices,
    pnl: a.grid,
    breakevens: a.breakevens,
    forward,
    sigma: a.sigma,
  };
}

/** The bars a plan lived through: days since it was made and closes, up to its first expiry. */
export function planPath(plan: OptionPlan, time: Float64Array, close: Float64Array, daily: boolean): { days: Float64Array; prices: Float64Array } {
  const start = Date.parse(plan.created);
  const ends = plan.legs.filter((l) => l.kind !== "future").map((l) => expiryTime(l.expiry));
  const end = ends.length ? Math.min(...ends) : Infinity;
  const days: number[] = [];
  const prices: number[] = [];
  for (let i = 0; i < time.length; i++) {
    // A daily bar is stamped at midnight but its close is the afternoon's.
    const t = time[i]! * 1000 + (daily ? 10 * 3_600_000 : 0);
    if (t < start || t > end) continue;
    days.push((t - start) / DAY);
    prices.push(close[i]!);
  }
  return { days: Float64Array.from(days), prices: Float64Array.from(prices) };
}
