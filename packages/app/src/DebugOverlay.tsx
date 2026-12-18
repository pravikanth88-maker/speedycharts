import { useEffect, useState } from "react";
import type { FrameStats, HostKind, RendererInfo } from "@speedycharts/chart";

interface Props {
  host: HostKind;
  info: RendererInfo | null;
  error: string | null;
  stats: FrameStats | null;
  sharedInput: boolean;
  isolated: boolean;
  jank: boolean;
}

const HISTORY = 120; // 60 s at two reports per second

/** Frame-interval history as a tiny sparkline (p99 per report). */
function Sparkline({ values, budget }: { values: number[]; budget: number }) {
  const w = 220;
  const h = 40;
  const max = Math.max(budget * 3, ...values);
  const pts = values.map((v, i) => `${(i / (HISTORY - 1)) * w},${h - (v / max) * h}`).join(" ");
  const by = h - (budget / max) * h;
  return (
    <svg width={w} height={h} className="spark" role="img" aria-label="Frame interval p99 history">
      <line x1={0} x2={w} y1={by} y2={by} className="budget" />
      <polyline points={pts} />
    </svg>
  );
}

const ms = (v: number) => `${v.toFixed(2)} ms`;

export function DebugOverlay({ host, info, error, stats, sharedInput, isolated, jank }: Props) {
  const [history, setHistory] = useState<number[]>([]);
  useEffect(() => {
    if (!stats || stats.renderedFrames < 2) return;
    setHistory((h) => [...h.slice(-(HISTORY - 1)), stats.intervalP99]);
  }, [stats]);
  useEffect(() => setHistory([]), [host, info]);

  const budget = stats && stats.intervalP50 > 0 ? stats.intervalP50 : 1000 / 60;

  return (
    <aside className="overlay" aria-live="off">
      <div className="row"><span>Host</span><b>{host === "worker" ? "Worker" : "Main thread"}</b></div>
      <div className="row"><span>Backend</span><b>{info?.backend ?? (error ? "failed" : "starting…")}</b></div>
      <div className="row"><span>Adapter</span><b title={info?.driver}>{info ? info.adapter || "(hidden by browser)" : "—"}</b></div>
      <div className="row"><span>Format</span><b>{info?.surfaceFormat ?? "—"}</b></div>
      <div className="row">
        <span>Input path</span>
        <b>{sharedInput ? "shared memory" : "messages"}{isolated ? "" : " (not isolated)"}</b>
      </div>
      {error && <div className="error">{error}</div>}
      {stats && (
        <>
          <hr />
          <div className="row"><span>FPS</span><b>{stats.fps.toFixed(1)}</b></div>
          <div className="row"><span>Frame interval p50 / p99</span><b>{ms(stats.intervalP50)} / {ms(stats.intervalP99)}</b></div>
          <div className="row"><span>Engine CPU p50 / p99</span><b>{ms(stats.cpuP50)} / {ms(stats.cpuP99)}</b></div>
          <div className="row"><span>Dropped (window)</span><b className={stats.dropped > 0 ? "warn" : ""}>{stats.dropped}</b></div>
          <div className="row"><span>Input → frame p50 / p99</span><b>{stats.inputLatencyP50 ? `${ms(stats.inputLatencyP50)} / ${ms(stats.inputLatencyP99)}` : "move pointer"}</b></div>
          <div className="row"><span>Rendered / idle frames</span><b>{stats.renderedFrames} / {stats.idleFrames}</b></div>
          {stats.bars !== undefined && <div className="row"><span>Bars</span><b>{stats.bars.toLocaleString("en")}</b></div>}
          {!!stats.ticksPerSec && <div className="row"><span>Trades streamed</span><b>{Math.round(stats.ticksPerSec).toLocaleString("en")} /s</b></div>}
          {stats.deviceLost && <div className="error">GPU device lost: {stats.deviceLost}</div>}
          <Sparkline values={history} budget={budget} />
          <div className="muted small">frame interval p99, last 60 s; line = one refresh{jank ? " · jank ON" : ""}</div>
        </>
      )}
    </aside>
  );
}
