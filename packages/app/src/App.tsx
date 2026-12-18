import { useEffect, useRef, useState } from "react";
import {
  createChart,
  sharedMemoryAvailable,
  type Backend,
  type ChartHandle,
  type FrameStats,
  type HostKind,
  type RendererInfo,
} from "@fastchart/chart";
import { DebugOverlay } from "./DebugOverlay";

/** Blocks the main thread for `ms` every second, to show what the worker host protects against. */
function useMainThreadJank(enabled: boolean, ms: number) {
  useEffect(() => {
    if (!enabled) return;
    const id = setInterval(() => {
      const end = performance.now() + ms;
      while (performance.now() < end) {
        // busy wait on purpose
      }
    }, 1000);
    return () => clearInterval(id);
  }, [enabled, ms]);
}

export function App() {
  const params = new URLSearchParams(location.search);
  const [host, setHost] = useState<HostKind>((params.get("host") as HostKind) || "worker");
  const [backend, setBackend] = useState<Backend>((params.get("backend") as Backend) || "auto");
  const [continuous, setContinuous] = useState(params.get("continuous") !== "0");
  const [jank, setJank] = useState(false);
  const [info, setInfo] = useState<RendererInfo | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [stats, setStats] = useState<FrameStats | null>(null);
  const [sharedInput, setSharedInput] = useState(false);

  const hostRef = useRef<HTMLDivElement>(null);
  const chartRef = useRef<ChartHandle | null>(null);

  useMainThreadJank(jank, 200);

  // A canvas can be given to a worker or a GPU API only once, so switching host or
  // backend rebuilds the chart with a fresh canvas.
  useEffect(() => {
    const el = hostRef.current;
    if (!el) return;
    setInfo(null);
    setError(null);
    setStats(null);
    // Results from a chart that was already torn down (e.g. StrictMode's double mount) are ignored.
    let live = true;
    const chart = createChart(el, {
      host,
      backend,
      continuous,
      onStats: (s) => live && setStats(s),
    });
    chartRef.current = chart;
    setSharedInput(chart.sharedInput);
    chart.ready.then(
      (i) => live && setInfo(i),
      (e: unknown) => live && setError(String(e)),
    );
    return () => {
      live = false;
      chart.destroy();
      chartRef.current = null;
    };
    // `continuous` is applied live below, not by rebuilding.
  }, [host, backend]);

  useEffect(() => {
    chartRef.current?.setContinuous(continuous);
  }, [continuous]);

  return (
    <div className="app">
      <header className="toolbar">
        <strong>fastchart</strong>
        <span className="muted">M0 spike: move the pointer over the chart</span>
        <label>
          Host
          <select value={host} onChange={(e) => setHost(e.target.value as HostKind)}>
            <option value="worker">Worker (OffscreenCanvas)</option>
            <option value="main">Main thread</option>
          </select>
        </label>
        <label>
          Backend
          <select value={backend} onChange={(e) => setBackend(e.target.value as Backend)}>
            <option value="auto">Auto</option>
            <option value="webgpu">WebGPU</option>
            <option value="webgl2">WebGL2</option>
          </select>
        </label>
        <label>
          <input type="checkbox" checked={continuous} onChange={(e) => setContinuous(e.target.checked)} />
          Continuous (spin)
        </label>
        <label title="Blocks the main thread for 200 ms every second">
          <input type="checkbox" checked={jank} onChange={(e) => setJank(e.target.checked)} />
          Main-thread jank
        </label>
      </header>
      <main className="stage">
        <div className="chart" ref={hostRef} />
        <DebugOverlay
          host={host}
          info={info}
          error={error}
          stats={stats}
          sharedInput={sharedInput}
          isolated={sharedMemoryAvailable()}
          jank={jank}
        />
      </main>
    </div>
  );
}
