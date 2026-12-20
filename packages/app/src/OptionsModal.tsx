// M10: options strategy payoff, Greeks and price × days grid. All numbers come
// from `speedycharts-options` (Rust, through WASM): this file only lays them out.
import { useEffect, useMemo, useState, type ChangeEvent } from "react";
import { loadOptions, type OptionsAnalysis, type OptionsApi, type OptionStrategy } from "@speedycharts/chart";

const STRATEGIES: { id: OptionStrategy; label: string }[] = [
  { id: "iron_condor", label: "Iron Condor" },
  { id: "iron_fly", label: "Iron Fly" },
  { id: "short_straddle", label: "Short Straddle" },
  { id: "long_straddle", label: "Long Straddle" },
  { id: "short_strangle", label: "Short Strangle" },
  { id: "long_strangle", label: "Long Strangle" },
  { id: "bull_call_spread", label: "Bull Call Spread" },
  { id: "bear_put_spread", label: "Bear Put Spread" },
  { id: "long_butterfly", label: "Long Call Butterfly" },
];

interface Props {
  onClose: () => void;
  /** The active chart's symbol and last price: the forward starts there. */
  symbol?: string;
  price?: number;
}

export function OptionsModal({ onClose, symbol, price }: Props) {
  const [api, setApi] = useState<OptionsApi | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  useEffect(() => {
    loadOptions().then(setApi, (e: unknown) => setLoadError(String(e)));
  }, []);

  const [strategy, setStrategy] = useState<OptionStrategy>("iron_condor");
  const [forward, setForward] = useState(() => (price && price > 0 ? Number(price.toFixed(2)) : 24000));
  const [dte, setDte] = useState(30);
  const [ivPct, setIvPct] = useState(15);
  const [ivShiftPct, setIvShiftPct] = useState(0);
  const [ratePct, setRatePct] = useState(6.5);
  // Units per lot: exchange lot sizes change, so P&L is per unit until one is entered.
  const [lot, setLot] = useState(1);
  const [width, setWidth] = useState<number | null>(null);
  const [step, setStep] = useState<number | null>(null);

  // Strike interval and leg width follow the forward until edited.
  const strikeStep = step ?? (api ? api.strikeStep(forward) : 0);
  const legWidth = width ?? (api ? api.defaultWidth(forward) : 0);

  const result = useMemo((): { a: OptionsAnalysis | null; error: string | null } => {
    if (!api || !(legWidth > 0)) return { a: null, error: null };
    try {
      return {
        a: api.analyze({ strategy, forward, dte, ivPct, ivShiftPct, ratePct, lot, width: legWidth, strikeStep }),
        error: null,
      };
    } catch (e) {
      return { a: null, error: e instanceof Error ? e.message : String(e) };
    }
  }, [api, strategy, forward, dte, ivPct, ivShiftPct, ratePct, lot, legWidth, strikeStep]);

  const a = result.a;
  const W = 620;
  const H = 220;
  const pad = 28;
  const fmt = (v: number) => v.toLocaleString("en-IN", { maximumFractionDigits: 1 });
  const num = (set: (v: number) => void, min = 0) => (e: ChangeEvent<HTMLInputElement>) => {
    const v = Number(e.target.value);
    if (e.target.value !== "" && Number.isFinite(v) && v >= min) set(v);
  };

  let chart = null;
  if (a) {
    const ys = [...a.expiryPnl, ...a.nowPnl];
    const minY = Math.min(-1, ...ys);
    const maxY = Math.max(1, ...ys);
    const sx = (x: number) => pad + ((x - a.lo) / (a.hi - a.lo)) * (W - pad * 2);
    const sy = (y: number) => H - pad - ((y - minY) / (maxY - minY)) * (H - pad * 2);
    const pathOf = (v: number[]) => v.map((y, i) => `${i === 0 ? "M" : "L"}${sx(a.xs[i]!).toFixed(1)},${sy(y).toFixed(1)}`).join(" ");
    chart = (
      <svg className="opt-svg" viewBox={`0 0 ${W} ${H}`}>
        <line x1={pad} x2={W - pad} y1={sy(0)} y2={sy(0)} stroke="#64748b" strokeDasharray="4 3" />
        <line x1={sx(forward)} x2={sx(forward)} y1={pad} y2={H - pad} stroke="#94a3b8" strokeDasharray="2 3" />
        {a.legs.map((l, i) => (
          <line key={i} x1={sx(l.strike)} x2={sx(l.strike)} y1={H - pad} y2={H - pad + 5} stroke={l.qty > 0 ? "#26a69a" : "#ef5350"} strokeWidth="2" />
        ))}
        <path d={pathOf(a.expiryPnl)} fill="none" stroke="#26a69a" strokeWidth="2.2" />
        <path d={pathOf(a.nowPnl)} fill="none" stroke="#2962ff" strokeWidth="1.6" strokeDasharray="5 3" />
        <text x={sx(forward) + 4} y={pad + 10} fill="#94a3b8" fontSize="10">
          F {fmt(forward)}
        </text>
        <text x={pad} y={H - 8} fill="#94a3b8" fontSize="10">
          {fmt(a.lo)}
        </text>
        <text x={W - pad} y={H - 8} fill="#94a3b8" fontSize="10" textAnchor="end">
          {fmt(a.hi)}
        </text>
      </svg>
    );
  }
  const heatMax = a ? Math.max(1, ...a.heat.flat().map(Math.abs)) : 1;

  return (
    <div className="modal-backdrop" onPointerDown={onClose}>
      <div className="options-modal" role="dialog" aria-label="Options payoff" onPointerDown={(e) => e.stopPropagation()}>
        <div className="opt-head">
          <strong>Options payoff &amp; Greeks (Black-76){symbol ? ` · ${symbol}` : ""}</strong>
          <button onClick={onClose}>Close</button>
        </div>
        <div className="opt-controls">
          <label>
            Strategy
            <select value={strategy} onChange={(e) => setStrategy(e.target.value as OptionStrategy)}>
              {STRATEGIES.map((s) => (
                <option key={s.id} value={s.id}>
                  {s.label}
                </option>
              ))}
            </select>
          </label>
          <label>
            Forward <input type="number" step={strikeStep || 1} value={forward} onChange={num(setForward, 0.01)} />
          </label>
          {price !== undefined && price > 0 && Math.abs(price - forward) > 1e-9 && (
            <button type="button" title="Set the forward to the chart's last price" onClick={() => setForward(Number(price.toFixed(2)))}>
              Chart {fmt(price)}
            </button>
          )}
          <label>
            DTE <input type="number" min={0} max={730} value={dte} onChange={num(setDte)} />
          </label>
          <label>
            IV % <input type="number" min={0.5} max={300} step={0.5} value={ivPct} onChange={num(setIvPct, 0.5)} />
          </label>
          <label>
            IV shift <input type="range" min={-15} max={15} step={0.5} value={ivShiftPct} onChange={(e) => setIvShiftPct(Number(e.target.value))} />
            <span>{ivShiftPct >= 0 ? `+${ivShiftPct}` : ivShiftPct}%</span>
          </label>
          <label title="Distance between the legs' strikes">
            Width <input type="number" min={0} step={strikeStep || 1} value={legWidth || ""} onChange={num((v) => setWidth(v), 0.01)} />
          </label>
          <label title="Strike interval the at-the-money strike is rounded to">
            Strike step <input type="number" min={0} step="any" value={strikeStep || ""} onChange={num((v) => setStep(v))} />
          </label>
          <label title="Units per lot (1 = P&L per unit)">
            Lot <input type="number" min={1} value={lot} onChange={num(setLot, 1)} />
          </label>
          <label>
            Rate % <input type="number" step={0.25} value={ratePct} onChange={(e) => setRatePct(Number(e.target.value) || 0)} />
          </label>
        </div>

        {loadError && <div className="opt-error">Could not load the option maths: {loadError}</div>}
        {result.error && <div className="opt-error">{result.error}</div>}
        {!a && !loadError && !result.error && <div className="opt-note">Loading…</div>}

        {a && (
          <>
            {chart}
            <div className="opt-legend">
              <span>
                <i style={{ background: "#26a69a" }} /> Expiry P&amp;L
              </span>
              <span>
                <i style={{ background: "#2962ff" }} /> Now (T+0)
              </span>
              <span>
                Legs: {a.legs.map((l) => `${l.qty > 0 ? "+" : ""}${l.qty / lot} ${l.kind === "call" ? "C" : "P"} ${fmt(l.strike)}`).join(", ")}
              </span>
            </div>

            <div className="opt-kpis">
              <div>
                <span>{a.expiry.netEntryCashflow >= 0 ? "Net credit" : "Net debit"}</span>
                <b>{fmt(Math.abs(a.expiry.netEntryCashflow))}</b>
              </div>
              <div>
                <span>Max profit</span>
                <b>{a.expiry.maxProfit === null ? "Unlimited" : fmt(a.expiry.maxProfit)}</b>
              </div>
              <div>
                <span>Max loss</span>
                <b>{a.expiry.maxLoss === null ? "Unlimited" : fmt(a.expiry.maxLoss)}</b>
              </div>
              <div>
                <span>Breakevens</span>
                <b>{a.expiry.breakevens.length ? a.expiry.breakevens.map(fmt).join(" / ") : "—"}</b>
              </div>
              <div>
                <span>Δ Delta</span>
                <b>{a.greeks.delta.toFixed(2)}</b>
              </div>
              <div>
                <span>Γ Gamma</span>
                <b>{a.greeks.gamma.toFixed(5)}</b>
              </div>
              <div>
                <span>ν Vega (1 vol pt)</span>
                <b>{(a.greeks.vega / 100).toFixed(2)}</b>
              </div>
              <div>
                <span>Θ Theta / day</span>
                <b>{(a.greeks.theta / 365).toFixed(2)}</b>
              </div>
            </div>

            <div className="opt-heat-wrap">
              <table className="opt-heat">
                <thead>
                  <tr>
                    <th>Price \ DTE</th>
                    {a.heatDays.map((d) => (
                      <th key={d}>{d === 0 ? "Exp" : `${d}d`}</th>
                    ))}
                  </tr>
                </thead>
                <tbody>
                  {a.heatPrices.map((px, ri) => (
                    <tr key={ri}>
                      <td className="px">{fmt(px)}</td>
                      {a.heat[ri]!.map((val, ci) => {
                        const alpha = (Math.min(Math.abs(val) / heatMax, 1) * 0.45).toFixed(2);
                        const bg = val >= 0 ? `rgba(38, 166, 154, ${alpha})` : `rgba(239, 83, 80, ${alpha})`;
                        return (
                          <td key={ci} style={{ background: bg }}>
                            {val >= 0 ? "+" : ""}
                            {fmt(val)}
                          </td>
                        );
                      })}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </>
        )}
      </div>
    </div>
  );
}
