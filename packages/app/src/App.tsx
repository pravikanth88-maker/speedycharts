import { useEffect, useRef, useState } from "react";
import {
  createChart,
  sharedMemoryAvailable,
  type Backend,
  type BarStyle,
  type ChartHandle,
  type FrameStats,
  type HostKind,
  type RendererInfo,
  type ThemeName,
} from "@speedycharts/chart";
import { DebugOverlay } from "./DebugOverlay";
import { listLocalData, loadLocalBars, type DataEntry } from "./data";

const DEMO = "__demo__";
/** A million synthetic bars, to try the level-of-detail path. */
const DEMO_1M = "__demo_1m__";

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
  const [continuous, setContinuous] = useState(params.get("continuous") === "1");
  const [jank, setJank] = useState(false);
  const [debug, setDebug] = useState(params.get("debug") === "1");
  const [entries, setEntries] = useState<DataEntry[]>([]);
  const [symbol, setSymbol] = useState<string>(params.get("symbol") ?? "");
  const [loadError, setLoadError] = useState<string | null>(null);
  const [info, setInfo] = useState<RendererInfo | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [stats, setStats] = useState<FrameStats | null>(null);
  const [sharedInput, setSharedInput] = useState(false);
  const [chartVersion, setChartVersion] = useState(0);
  const [style, setStyle] = useState<BarStyle>((params.get("style") as BarStyle) || "candles");
  const [theme, setTheme] = useState<ThemeName>((params.get("theme") as ThemeName) || "dark");

  const hostRef = useRef<HTMLDivElement>(null);
  const chartRef = useRef<ChartHandle | null>(null);

  useMainThreadJank(jank, 200);

  // Which local data files exist (dev server only). Default to NIFTY 50 if present.
  useEffect(() => {
    void listLocalData().then((list) => {
      setEntries(list);
      setSymbol((s) => {
        if (s) return s;
        return (list.find((e) => e.symbol === "NIFTY 50") ?? list[0])?.symbol ?? DEMO;
      });
    });
  }, []);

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
      look: { style, theme },
      onStats: (s) => live && setStats(s),
    });
    chartRef.current = chart;
    setSharedInput(chart.sharedInput);
    setChartVersion((v) => v + 1);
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

  useEffect(() => {
    chartRef.current?.setLook({ style, theme });
    document.documentElement.dataset.theme = theme;
  }, [style, theme]);

  // Load the selected symbol into the current chart.
  useEffect(() => {
    const chart = chartRef.current;
    if (!chart || !symbol) return;
    setLoadError(null);
    if (symbol === DEMO) {
      chart.setSyntheticBars(5000, 7);
      return;
    }
    if (symbol === DEMO_1M) {
      chart.setSyntheticBars(1_000_000, 7);
      return;
    }
    const entry = entries.find((e) => e.symbol === symbol);
    if (!entry) return;
    let cancelled = false;
    loadLocalBars(entry).then(
      (data) => !cancelled && chartRef.current === chart && chart.setBars(data),
      (e: unknown) => !cancelled && setLoadError(String(e)),
    );
    return () => {
      cancelled = true;
    };
  }, [symbol, entries, chartVersion]);

  return (
    <div className="app">
      <header className="toolbar">
        <strong>SpeedyCharts</strong>
        <label>
          Symbol
          <select value={symbol} onChange={(e) => setSymbol(e.target.value)}>
            {entries.map((e) => (
              <option key={e.symbol} value={e.symbol}>
                {e.symbol} ({e.bars.toLocaleString()} bars)
              </option>
            ))}
            <option value={DEMO}>DEMO (synthetic)</option>
            <option value={DEMO_1M}>DEMO, 1,000,000 bars</option>
          </select>
        </label>
        <label>
          Style
          <select value={style} onChange={(e) => setStyle(e.target.value as BarStyle)}>
            <option value="candles">Candles</option>
            <option value="hollow">Hollow candles</option>
            <option value="ohlc">OHLC bars</option>
          </select>
        </label>
        <label>
          Theme
          <select value={theme} onChange={(e) => setTheme(e.target.value as ThemeName)}>
            <option value="dark">Dark</option>
            <option value="light">Light</option>
          </select>
        </label>
        <span className="muted small" title="Arrow keys pan and zoom; Home and End jump to the oldest and latest bar; drag the price axis to stretch it">
          Drag to pan · wheel to zoom · drag price axis to stretch · double-click to reset
        </span>
        {loadError && <span className="error-text">{loadError}</span>}
        <span className="spacer" />
        <label>
          <input type="checkbox" checked={debug} onChange={(e) => setDebug(e.target.checked)} />
          Debug
        </label>
        {debug && (
          <>
            <label>
              Host
              <select value={host} onChange={(e) => setHost(e.target.value as HostKind)}>
                <option value="worker">Worker</option>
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
            <label title="Redraw every frame, to measure frame pacing">
              <input type="checkbox" checked={continuous} onChange={(e) => setContinuous(e.target.checked)} />
              Continuous
            </label>
            <label title="Blocks the main thread for 200 ms every second">
              <input type="checkbox" checked={jank} onChange={(e) => setJank(e.target.checked)} />
              Jank
            </label>
          </>
        )}
      </header>
      <main className="stage">
        <div className="chart" ref={hostRef} />
        {debug && (
          <DebugOverlay
            host={host}
            info={info}
            error={error}
            stats={stats}
            sharedInput={sharedInput}
            isolated={sharedMemoryAvailable()}
            jank={jank}
          />
        )}
        {!debug && error && <div className="chart-error">Chart failed to start: {error}</div>}
      </main>
    </div>
  );
}
