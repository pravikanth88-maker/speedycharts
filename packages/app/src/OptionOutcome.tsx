// What happened to an option plan: its P&L along the prices that really followed it.
import { useEffect, useState } from "react";
import type { OptionsApi } from "@speedycharts/chart";
import { loadSeries, type DataEntry } from "./data";
import { BLUE, DOWN, Figures, fmt, Lines, UP } from "./OptionCharts";
import { engineLegs, planPath, type OptionPlan } from "./plan";

interface Props {
  api: OptionsApi;
  plan: OptionPlan;
  entry?: DataEntry;
  symbol: string;
}

export function Outcome({ api, plan, entry, symbol }: Props) {
  const [state, setState] = useState<{ days: Float64Array; prices: Float64Array; pnl: number[] } | string>("Loading…");
  useEffect(() => {
    if (plan.underlying && plan.underlying !== symbol) return setState(`This plan is on ${plan.underlying}. Open that chart to see what happened to it.`);
    if (!entry) return setState("This needs a stored series on the chart.");
    let cancelled = false;
    loadSeries(entry).then(
      ({ data }) => {
        if (cancelled) return;
        const n = data.time.length;
        const gap = n > 1 ? (data.time[n - 1]! - data.time[0]!) / n : 86_400;
        const path = planPath(plan, data.time, data.close, gap >= 40_000);
        if (!path.days.length) return setState("The chart has no bars since this plan was made.");
        setState({ ...path, pnl: api.path(engineLegs(plan, Date.parse(plan.created)), plan.ratePct, path.days, path.prices) });
      },
      (e: unknown) => {
        if (!cancelled) setState(String(e));
      },
    );
    return () => {
      cancelled = true;
    };
  }, [api, plan, entry, symbol]);
  if (typeof state === "string") return <div className="opt-note">{state}</div>;
  const last = state.pnl[state.pnl.length - 1]!;
  const day = (d: number) => d.toFixed(0);
  return (
    <>
      <Figures
        items={[
          ["P&L at the last bar", fmt(last)],
          ["Best", fmt(state.pnl.reduce((a, b) => Math.max(a, b)))],
          ["Worst", fmt(state.pnl.reduce((a, b) => Math.min(a, b)))],
          ["Underlying", `${fmt(plan.forward, 2)} → ${fmt(state.prices[state.prices.length - 1]!, 2)}`],
        ]}
      />
      <figure className="opt-fig">
        <figcaption>
          P&amp;L of {plan.name} since {plan.created.slice(0, 10)}
        </figcaption>
        <Lines xName="Day" xText={day} curves={[{ name: "P&L", xs: state.days, ys: state.pnl, color: last >= 0 ? UP : DOWN }]} />
      </figure>
      <figure className="opt-fig">
        <figcaption>Underlying</figcaption>
        <Lines height={130} zero={false} xName="Day" xText={day} curves={[{ name: "Close", xs: state.days, ys: state.prices, color: BLUE }]} />
      </figure>
      <div className="opt-note">Valued by the model with each leg's IV as it was at entry; real option prices moved with volatility too.</div>
    </>
  );
}
