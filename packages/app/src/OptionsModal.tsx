// M10: Interactive Options Strategy Payoff & Greeks calculator (Black-76).
import { useMemo, useState } from "react";

type OptKind = "call" | "put";
interface Leg {
  kind: OptKind;
  strike: number;
  qty: number;
  entryPrice: number;
  iv: number;
}
interface Greeks {
  price: number;
  delta: number;
  gamma: number;
  vega: number;
  theta: number;
  rho: number;
}

const SQRT2 = Math.SQRT2;
const SQRT2PI = Math.sqrt(2 * Math.PI);

function erf(x: number): number {
  const s = x < 0 ? -1 : 1;
  const z = Math.abs(x);
  const t = 1 / (1 + 0.3275911 * z);
  const y = 1 - (((((1.061405429 * t - 1.453152027) * t + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t) * Math.exp(-z * z);
  return s * y;
}
const normCdf = (x: number) => 0.5 * (1 + erf(x / SQRT2));
const normPdf = (x: number) => Math.exp(-0.5 * x * x) / SQRT2PI;
const intrinsic = (k: OptKind, f: number, s: number) => (k === "call" ? Math.max(f - s, 0) : Math.max(s - f, 0));

function black76(kind: OptKind, f: number, k: number, t: number, r: number, sig: number): Greeks {
  if (t <= 0 || sig <= 0 || f <= 0 || k <= 0) {
    const df = Math.exp(-r * Math.max(t, 0));
    return {
      price: df * intrinsic(kind, f, k),
      delta: kind === "call" ? (f > k ? df : 0) : f < k ? -df : 0,
      gamma: 0,
      vega: 0,
      theta: 0,
      rho: 0,
    };
  }
  const sqT = Math.sqrt(t);
  const v = sig * sqT;
  const d1 = (Math.log(f / k) + 0.5 * v * v) / v;
  const d2 = d1 - v;
  const df = Math.exp(-r * t);
  const pdf = normPdf(d1);
  const price = kind === "call" ? df * (f * normCdf(d1) - k * normCdf(d2)) : df * (k * normCdf(-d2) - f * normCdf(-d1));
  const delta = kind === "call" ? df * normCdf(d1) : -df * normCdf(-d1);
  const gamma = (df * pdf) / (f * v);
  const vega = df * f * pdf * sqT;
  const theta = (-df * f * pdf * sig) / (2 * sqT) + r * price;
  const rho = -t * price;
  return { price, delta, gamma, vega, theta, rho };
}

type StrategyId =
  | "iron_condor"
  | "iron_fly"
  | "short_straddle"
  | "long_straddle"
  | "short_strangle"
  | "long_strangle"
  | "bull_call_spread"
  | "bear_put_spread"
  | "long_butterfly";

const STRATEGIES: { id: StrategyId; label: string }[] = [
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

function buildLegs(id: StrategyId, f: number, t: number, r: number, iv: number, lot: number, wing: number): Leg[] {
  const mk = (kind: OptKind, strike: number, lots: number): Leg => ({
    kind,
    strike,
    qty: lots * lot,
    entryPrice: black76(kind, f, strike, t, r, iv).price,
    iv,
  });
  const atm = Math.round(f / 50) * 50;
  switch (id) {
    case "iron_condor":
      return [mk("put", atm - wing * 2, 1), mk("put", atm - wing, -1), mk("call", atm + wing, -1), mk("call", atm + wing * 2, 1)];
    case "iron_fly":
      return [mk("put", atm - wing, 1), mk("put", atm, -1), mk("call", atm, -1), mk("call", atm + wing, 1)];
    case "short_straddle":
      return [mk("call", atm, -1), mk("put", atm, -1)];
    case "long_straddle":
      return [mk("call", atm, 1), mk("put", atm, 1)];
    case "short_strangle":
      return [mk("put", atm - wing, -1), mk("call", atm + wing, -1)];
    case "long_strangle":
      return [mk("put", atm - wing, 1), mk("call", atm + wing, 1)];
    case "bull_call_spread":
      return [mk("call", atm, 1), mk("call", atm + wing, -1)];
    case "bear_put_spread":
      return [mk("put", atm, 1), mk("put", atm - wing, -1)];
    case "long_butterfly":
      return [mk("call", atm - wing, 1), mk("call", atm, -2), mk("call", atm + wing, 1)];
  }
}

export function OptionsModal({ onClose }: { onClose: () => void }) {
  const [strategy, setStrategy] = useState<StrategyId>("iron_condor");
  const [forward, setForward] = useState(24000);
  const [dte, setDte] = useState(30);
  const [ivPct, setIvPct] = useState(15);
  const [ivShiftPct, setIvShiftPct] = useState(0);
  const [ratePct, setRatePct] = useState(6.5);
  const [lot, setLot] = useState(25);
  const [wing, setWing] = useState(500);

  const model = useMemo(() => {
    const t = Math.max(dte, 0.5) / 365;
    const r = ratePct / 100;
    const iv = ivPct / 100;
    const ivSh = ivShiftPct / 100;
    const legs = buildLegs(strategy, forward, t, r, iv, lot, wing);
    const lo = forward - Math.max(wing * 3, forward * 0.08);
    const hi = forward + Math.max(wing * 3, forward * 0.08);
    const n = 140;
    const xs: number[] = [];
    const expY: number[] = [];
    const nowY: number[] = [];
    let minY = Infinity;
    let maxY = -Infinity;
    const bes: number[] = [];

    const expAt = (x: number) => legs.reduce((s, l) => s + l.qty * (intrinsic(l.kind, x, l.strike) - l.entryPrice), 0);
    const nowAt = (x: number) =>
      legs.reduce((s, l) => s + l.qty * (black76(l.kind, x, l.strike, t, r, Math.max(l.iv + ivSh, 0.01)).price - l.entryPrice), 0);

    for (let i = 0; i <= n; i++) {
      const x = lo + ((hi - lo) * i) / n;
      const e = expAt(x);
      const v = nowAt(x);
      xs.push(x);
      expY.push(e);
      nowY.push(v);
      minY = Math.min(minY, e, v);
      maxY = Math.max(maxY, e, v);
      if (i > 0) {
        const pe = expY[i - 1]!;
        if (pe * e < 0) bes.push(xs[i - 1]! + (-pe / (e - pe)) * (x - xs[i - 1]!));
      }
    }
    const netCash = legs.reduce((s, l) => s - l.qty * l.entryPrice, 0);
    const greeks = legs.reduce<Greeks>(
      (acc, l) => {
        const g = black76(l.kind, forward, l.strike, t, r, Math.max(l.iv + ivSh, 0.01));
        return {
          price: acc.price + l.qty * (g.price - l.entryPrice),
          delta: acc.delta + l.qty * g.delta,
          gamma: acc.gamma + l.qty * g.gamma,
          vega: acc.vega + l.qty * g.vega,
          theta: acc.theta + l.qty * g.theta,
          rho: acc.rho + l.qty * g.rho,
        };
      },
      { price: 0, delta: 0, gamma: 0, vega: 0, theta: 0, rho: 0 },
    );
    return { legs, lo, hi, xs, expY, nowY, minY: Math.min(minY, -1), maxY: Math.max(maxY, 1), netCash, bes, greeks };
  }, [strategy, forward, dte, ivPct, ivShiftPct, ratePct, lot, wing]);

  const heatmap = useMemo(() => {
    const r = ratePct / 100;
    const ivSh = ivShiftPct / 100;
    const dteCols = [dte, Math.round(dte * 0.66), Math.round(dte * 0.33), 0].filter((v, i, a) => v >= 0 && a.indexOf(v) === i);
    const priceRows = Array.from({ length: 7 }, (_, i) => model.hi - ((model.hi - model.lo) * i) / 6);
    const cells: number[][] = [];
    let maxAbs = 1;
    for (const px of priceRows) {
      const row: number[] = [];
      for (const d of dteCols) {
        const t = d / 365;
        const val = model.legs.reduce(
          (s, l) =>
            s +
            l.qty *
              (d <= 0
                ? intrinsic(l.kind, px, l.strike) - l.entryPrice
                : black76(l.kind, px, l.strike, t, r, Math.max(l.iv + ivSh, 0.01)).price - l.entryPrice),
          0,
        );
        maxAbs = Math.max(maxAbs, Math.abs(val));
        row.push(val);
      }
      cells.push(row);
    }
    return { dteCols, priceRows, cells, maxAbs };
  }, [model.legs, model.lo, model.hi, dte, ratePct, ivShiftPct]);

  const W = 620;
  const H = 220;
  const pad = 28;
  const sx = (x: number) => pad + ((x - model.lo) / (model.hi - model.lo)) * (W - pad * 2);
  const sy = (y: number) => H - pad - ((y - model.minY) / (model.maxY - model.minY)) * (H - pad * 2);
  const pathOf = (ys: number[]) => ys.map((y, i) => `${i === 0 ? "M" : "L"}${sx(model.xs[i]!).toFixed(1)},${sy(y).toFixed(1)}`).join(" ");
  const zeroY = sy(0);
  const fwdX = sx(forward);
  const fmt = (v: number) => v.toLocaleString("en-IN", { maximumFractionDigits: 1 });

  return (
    <div className="modal-backdrop" onPointerDown={onClose}>
      <div className="options-modal" onPointerDown={(e) => e.stopPropagation()}>
        <div className="opt-head">
          <strong>Options Strategy Payoff &amp; Greeks (Black-76)</strong>
          <button onClick={onClose}>Close</button>
        </div>
        <div className="opt-controls">
          <label>
            Strategy
            <select value={strategy} onChange={(e) => setStrategy(e.target.value as StrategyId)}>
              {STRATEGIES.map((s) => (
                <option key={s.id} value={s.id}>
                  {s.label}
                </option>
              ))}
            </select>
          </label>
          <label>
            Forward <input type="number" step={50} value={forward} onChange={(e) => setForward(Number(e.target.value) || 100)} />
          </label>
          <label>
            DTE <input type="number" min={1} max={365} value={dte} onChange={(e) => setDte(Number(e.target.value) || 1)} />
          </label>
          <label>
            IV % <input type="number" min={1} max={200} step={0.5} value={ivPct} onChange={(e) => setIvPct(Number(e.target.value) || 1)} />
          </label>
          <label>
            IV Shift % <input type="range" min={-15} max={15} step={0.5} value={ivShiftPct} onChange={(e) => setIvShiftPct(Number(e.target.value))} />
            <span>{ivShiftPct >= 0 ? `+${ivShiftPct}` : ivShiftPct}%</span>
          </label>
          <label>
            Wing <input type="number" min={50} step={50} value={wing} onChange={(e) => setWing(Number(e.target.value) || 50)} />
          </label>
          <label>
            Lot <input type="number" min={1} value={lot} onChange={(e) => setLot(Number(e.target.value) || 1)} />
          </label>
          <label>
            Rate % <input type="number" step={0.25} value={ratePct} onChange={(e) => setRatePct(Number(e.target.value) || 0)} />
          </label>
        </div>

        <svg className="opt-svg" viewBox={`0 0 ${W} ${H}`}>
          <line x1={pad} x2={W - pad} y1={zeroY} y2={zeroY} stroke="#64748b" strokeDasharray="4 3" />
          <line x1={fwdX} x2={fwdX} y1={pad} y2={H - pad} stroke="#94a3b8" strokeDasharray="2 3" />
          <path d={pathOf(model.expY)} fill="none" stroke="#26a69a" strokeWidth="2.2" />
          <path d={pathOf(model.nowY)} fill="none" stroke="#2962ff" strokeWidth="1.6" strokeDasharray="5 3" />
          <text x={fwdX + 4} y={pad + 10} fill="#94a3b8" fontSize="10">
            F {forward}
          </text>
          <text x={pad} y={H - 8} fill="#94a3b8" fontSize="10">
            {Math.round(model.lo)}
          </text>
          <text x={W - pad} y={H - 8} fill="#94a3b8" fontSize="10" textAnchor="end">
            {Math.round(model.hi)}
          </text>
        </svg>
        <div className="opt-legend">
          <span>
            <i style={{ background: "#26a69a" }} /> Expiry P&amp;L
          </span>
          <span>
            <i style={{ background: "#2962ff" }} /> T+0 (Black-76)
          </span>
        </div>

        <div className="opt-kpis">
          <div><span>Net Credit/Debit</span><b>{fmt(model.netCash)}</b></div>
          <div><span>Sample Max Profit</span><b>{fmt(Math.max(...model.expY))}</b></div>
          <div><span>Sample Max Loss</span><b>{fmt(Math.min(...model.expY))}</b></div>
          <div><span>Breakevens</span><b>{model.bes.length ? model.bes.map((b) => Math.round(b)).join(" / ") : "—"}</b></div>
          <div><span>Δ Delta</span><b>{model.greeks.delta.toFixed(2)}</b></div>
          <div><span>Γ Gamma</span><b>{model.greeks.gamma.toFixed(5)}</b></div>
          <div><span>ν Vega (1%)</span><b>{(model.greeks.vega / 100).toFixed(2)}</b></div>
          <div><span>Θ Theta / day</span><b>{(model.greeks.theta / 365).toFixed(2)}</b></div>
        </div>

        <table className="opt-heat">
          <thead>
            <tr>
              <th>Price \ DTE</th>
              {heatmap.dteCols.map((d) => (
                <th key={d}>{d === 0 ? "Exp" : `${d}d`}</th>
              ))}
            </tr>
          </thead>
          <tbody>
            {heatmap.priceRows.map((px, ri) => (
              <tr key={ri}>
                <td className="px">{Math.round(px)}</td>
                {heatmap.cells[ri]!.map((val, ci) => {
                  const alpha = (Math.min(Math.abs(val) / heatmap.maxAbs, 1) * 0.45).toFixed(2);
                  const bg = val >= 0 ? `rgba(38, 166, 154, ${alpha})` : `rgba(239, 83, 80, ${alpha})`;
                  return (
                    <td key={ci} style={{ background: bg }}>
                      {val >= 0 ? "+" : ""}
                      {Math.round(val)}
                    </td>
                  );
                })}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}
