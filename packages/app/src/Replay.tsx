// Bar replay: hides everything after a moment and reveals it bar by bar, as if live.
import { useEffect, useRef, useState } from "react";
import type { BarData, ChartHandle } from "@speedycharts/chart";
import type { Columns } from "./data";
import { setPrefs, usePrefs } from "./prefs";
import { countUpTo } from "./story";

const FIELDS = ["time", "open", "high", "low", "close", "volume"] as const;

export function cut(d: BarData, from: number, to: number): BarData {
  return { ...d, ...(Object.fromEntries(FIELDS.map((f) => [f, d[f].slice(from, to)])) as unknown as Columns) };
}

interface Props {
  chart: ChartHandle;
  /** The whole series. */
  bars: BarData;
  /** Bars shown at the start. */
  start: number;
  onExit: () => void;
}

const SPEEDS = [0.5, 1, 2, 5, 10, 25, 50];

export function ReplayBar({ chart, bars, start, onExit }: Props) {
  const { replaySpeed } = usePrefs();
  const [shown, setShown] = useState(start);
  const [playing, setPlaying] = useState(false);
  const at = useRef(start);
  const n = bars.time.length;

  const goTo = (next: number) => {
    const to = Math.max(1, Math.min(n, next));
    const from = at.current;
    at.current = to;
    setShown(to);
    if (to > from) chart.updateLive({ kind: "replay", source: "Replay", connected: true, ageMs: 0, bars: cut(bars, from, to) });
    else if (to < from) {
      // Bars can only be added to a live chart: going back starts it again.
      chart.setBars(cut(bars, 0, to));
      chart.updateLive({ kind: "replay", source: "Replay", connected: true, ageMs: 0 });
    }
  };

  useEffect(() => {
    chart.setBars(cut(bars, 0, at.current));
    const alive = () => chart.updateLive({ kind: "replay", source: "Replay", connected: true, ageMs: 0 });
    alive();
    // A paused replay is not stale data.
    const id = setInterval(alive, 20_000);
    return () => clearInterval(id);
  }, [chart, bars]);

  useEffect(() => {
    if (!playing) return;
    const id = setInterval(() => {
      if (at.current >= n) setPlaying(false);
      else goTo(at.current + 1);
    }, 1000 / replaySpeed);
    return () => clearInterval(id);
  }, [playing, replaySpeed, chart, bars]);

  const keys = useRef<(e: KeyboardEvent) => void>(() => {});
  keys.current = (e) => {
    const t = e.target as HTMLElement | null;
    if (t && /^(INPUT|SELECT|TEXTAREA|BUTTON)$/.test(t.tagName)) return;
    if (e.key === " ") setPlaying((p) => !p);
    else if (e.key === ".") goTo(at.current + 1);
    else if (e.key === ",") goTo(at.current - 1);
    else return;
    e.preventDefault();
  };
  useEffect(() => {
    const on = (e: KeyboardEvent) => keys.current(e);
    window.addEventListener("keydown", on);
    return () => window.removeEventListener("keydown", on);
  }, []);

  const date = new Date((bars.time[shown - 1]! + bars.utcOffsetSecs) * 1000).toISOString().slice(0, 10);
  return (
    <div className="replay-bar" role="group" aria-label="Bar replay" onPointerDown={(e) => e.stopPropagation()}>
      <button title="One bar back (,)" onClick={() => goTo(at.current - 1)} disabled={shown <= 1}>
        ⏮
      </button>
      <button title="Play or pause (Space)" className={playing ? "on" : ""} onClick={() => setPlaying((p) => !p)} disabled={shown >= n}>
        {playing ? "Pause" : "Play"}
      </button>
      <button title="One bar forward (.)" onClick={() => goTo(at.current + 1)} disabled={shown >= n}>
        ⏭
      </button>
      <select aria-label="Replay speed" value={replaySpeed} onChange={(e) => setPrefs({ replaySpeed: Number(e.target.value) })}>
        {[...new Set([...SPEEDS, replaySpeed])]
          .sort((a, b) => a - b)
          .map((s) => (
            <option key={s} value={s}>
              {s} bars/s
            </option>
          ))}
      </select>
      <input
        type="date"
        aria-label="Replay date"
        value={date}
        onChange={(e) => {
          const t = Date.parse(`${e.target.value}T00:00:00Z`) / 1000;
          if (Number.isFinite(t)) goTo(countUpTo(bars.time, t + 86_399 - bars.utcOffsetSecs));
        }}
      />
      <span className="muted small">
        {shown.toLocaleString()} / {n.toLocaleString()}
      </span>
      <button title="End the replay (Alt+R)" onClick={onExit}>
        Exit
      </button>
    </div>
  );
}
