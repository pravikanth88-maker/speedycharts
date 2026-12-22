// Small SVG charts of the options window.
import { useState } from "react";
import type { ChainAnalysis } from "@speedycharts/chart";

export const UP = "#26a69a";
export const DOWN = "#ef5350";
export const BLUE = "#2962ff";
export const AMBER = "#f5a623";
export const fmt = (v: number, d = 1) => v.toLocaleString("en-IN", { maximumFractionDigits: d });
export const pct = (v: number | null | undefined, d = 1) => (v == null ? "—" : `${(v * 100).toFixed(d)}%`);

interface Curve {
  name: string;
  xs: ArrayLike<number>;
  ys: ArrayLike<number | null>;
  color: string;
  dash?: boolean;
}

interface LinesProps {
  curves: Curve[];
  marks?: Array<{ x: number; label: string }>;
  height?: number;
  xName: string;
  xText?: (x: number) => string;
  /** Keep zero in view, with a line. */
  zero?: boolean;
}

/** Lines over a shared x axis, with marks and a readout under the pointer. */
export function Lines({ curves, marks = [], height = 200, xName, xText = (x) => fmt(x), zero = true }: LinesProps) {
  const [at, setAt] = useState<number | null>(null);
  const W = 640;
  const P = { l: 8, r: 58, t: 10, b: 20 };
  const all = curves.flatMap((c) => Array.from(c.ys).filter((y): y is number => y != null && Number.isFinite(y)));
  if (!all.length) return <div className="opt-note">Nothing to draw yet.</div>;
  const span = (v: number[]) => v.reduce(([a, b], x) => [Math.min(a, x), Math.max(b, x)], [Infinity, -Infinity]) as [number, number];
  const [x0, x1] = span(curves.flatMap((c) => Array.from(c.xs)));
  let [y0, y1] = span(zero ? [...all, 0] : all);
  if (y1 - y0 < 1e-12) [y0, y1] = [y0 - 1, y1 + 1];
  const sx = (x: number) => P.l + ((x - x0) / (x1 - x0 || 1)) * (W - P.l - P.r);
  const sy = (y: number) => height - P.b - ((y - y0) / (y1 - y0)) * (height - P.t - P.b);
  const path = (c: Curve) => {
    let d = "";
    let pen = false;
    for (let i = 0; i < c.xs.length; i++) {
      const y = c.ys[i];
      if (y == null || !Number.isFinite(y)) {
        pen = false;
        continue;
      }
      d += `${pen ? "L" : "M"}${sx(c.xs[i]!).toFixed(1)},${sy(y).toFixed(1)}`;
      pen = true;
    }
    return d;
  };
  const near = (c: Curve, x: number) => {
    let best = 0;
    for (let i = 1; i < c.xs.length; i++) if (Math.abs(c.xs[i]! - x) < Math.abs(c.xs[best]! - x)) best = i;
    return best;
  };
  const digits = Math.max(Math.abs(y0), Math.abs(y1)) < 10 ? 4 : 1;
  return (
    <svg
      className="opt-svg"
      viewBox={`0 0 ${W} ${height}`}
      role="img"
      aria-label={curves.map((c) => c.name).join(", ")}
      onPointerMove={(e) => {
        const r = e.currentTarget.getBoundingClientRect();
        const x = x0 + ((((e.clientX - r.left) / r.width) * W - P.l) / (W - P.l - P.r)) * (x1 - x0);
        setAt(Math.max(x0, Math.min(x1, x)));
      }}
      onPointerLeave={() => setAt(null)}
    >
      {zero && <line x1={P.l} x2={W - P.r} y1={sy(0)} y2={sy(0)} stroke="#64748b" strokeWidth="1" />}
      {[y0, y1].map((y) => (
        <text key={y} x={W - P.r + 6} y={sy(y) + 4} fill="#8a91a0" fontSize="11">
          {fmt(y, digits)}
        </text>
      ))}
      {marks
        .filter((m) => m.x >= x0 && m.x <= x1)
        .map((m, i) => (
          <g key={i}>
            <line x1={sx(m.x)} x2={sx(m.x)} y1={P.t} y2={height - P.b} stroke="#8a91a0" strokeDasharray="3 3" />
            <text x={sx(m.x) + 3} y={P.t + 9 + (i % 3) * 12} fill="#8a91a0" fontSize="10">
              {m.label}
            </text>
          </g>
        ))}
      {curves.map((c) => (
        <path key={c.name} d={path(c)} fill="none" stroke={c.color} strokeWidth="2" strokeDasharray={c.dash ? "5 4" : undefined} />
      ))}
      {at === null ? (
        <>
          <text x={P.l} y={height - 5} fill="#8a91a0" fontSize="11">
            {xText(x0)}
          </text>
          <text x={W - P.r} y={height - 5} fill="#8a91a0" fontSize="11" textAnchor="end">
            {xText(x1)}
          </text>
        </>
      ) : (
        <g pointerEvents="none">
          <line x1={sx(at)} x2={sx(at)} y1={P.t} y2={height - P.b} stroke="#8a91a0" />
          <text x={P.l} y={height - 5} fill="#8a91a0" fontSize="11">
            {xName} {xText(curves[0]!.xs[near(curves[0]!, at)]!)}
            {curves.map((c) => {
              const y = c.ys[near(c, at)];
              return ` · ${c.name} ${y == null ? "—" : fmt(y, digits)}`;
            })}
          </text>
        </g>
      )}
    </svg>
  );
}

export function Legend({ items }: { items: Array<[string, string]> }) {
  return (
    <div className="opt-legend">
      {items.map(([name, color]) => (
        <span key={name}>
          <i style={{ background: color }} /> {name}
        </span>
      ))}
    </div>
  );
}

export function Figures({ items }: { items: ReadonlyArray<readonly [string, string]> }) {
  return (
    <div className="opt-kpis">
      {items.map(([k, v]) => (
        <div key={k}>
          <span>{k}</span>
          <b>{v}</b>
        </div>
      ))}
    </div>
  );
}

/** `n` strikes each side of the money. */
export function nearRows(c: ChainAnalysis, n: number) {
  const i = c.rows.findIndex((r) => r.strike >= c.forward);
  const mid = i < 0 ? c.rows.length - 1 : i;
  return c.rows.slice(Math.max(0, mid - n), mid + n);
}

interface StrikeBarsProps {
  chain: ChainAnalysis;
  /** Call and put figure of a strike. */
  value: (row: ChainAnalysis["rows"][number]) => [number, number];
  title: string;
  marks: Array<{ x: number; label: string }>;
}

/** Calls (up) and puts (down) by strike. A negative figure points the other way. */
export function StrikeBars({ chain, value, title, marks }: StrikeBarsProps) {
  const rows = nearRows(chain, 25);
  const v = rows.map(value);
  const max = Math.max(1e-9, ...v.flat().map(Math.abs));
  const W = 640;
  const H = 150;
  const step = (W - 16) / rows.length;
  const mid = H / 2 - 4;
  const x = (strike: number) => {
    const i = rows.findIndex((r) => r.strike >= strike);
    if (i < 0) return W - 8;
    if (i === 0) return 8 + step / 2;
    const [a, b] = [rows[i - 1]!.strike, rows[i]!.strike];
    return 8 + (i - 0.5 + (strike - a) / (b - a)) * step;
  };
  const h = (q: number) => (Math.abs(q) / max) * (mid - 6);
  return (
    <figure className="opt-fig">
      <figcaption>{title}</figcaption>
      <svg className="opt-svg" viewBox={`0 0 ${W} ${H}`} role="img" aria-label={title}>
        {rows.map((r, i) => {
          const [c, p] = v[i]!;
          return (
            <g key={r.strike}>
              <title>{`${fmt(r.strike)}: calls ${fmt(c)}, puts ${fmt(p)}`}</title>
              <rect x={8 + i * step} y={0} width={step} height={H} fill="transparent" />
              <rect x={9 + i * step} y={c >= 0 ? mid - h(c) : mid} width={Math.max(1, step - 2)} height={h(c)} fill={BLUE} />
              <rect x={9 + i * step} y={p >= 0 ? mid : mid - h(p)} width={Math.max(1, step - 2)} height={h(p)} fill={AMBER} />
              {i % Math.ceil(rows.length / 8) === 0 && (
                <text x={8 + (i + 0.5) * step} y={H - 2} fontSize="10" fill="#8a91a0" textAnchor="middle">
                  {fmt(r.strike)}
                </text>
              )}
            </g>
          );
        })}
        {marks.map((m, i) => (
          <g key={m.label}>
            <line x1={x(m.x)} x2={x(m.x)} y1={4} y2={H - 14} stroke="#8a91a0" strokeDasharray="3 3" />
            <text x={x(m.x) + 3} y={12 + i * 11} fontSize="10" fill="#8a91a0">
              {m.label}
            </text>
          </g>
        ))}
      </svg>
    </figure>
  );
}
