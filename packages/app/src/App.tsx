import { useEffect, useMemo, useRef, useState } from "react";
import {
  createChart,
  sharedMemoryAvailable,
  type Backend,
  type ChartHandle,
  type ChartStyle,
  type DrawingCommand,
  type DrawingState,
  type FeedSpec,
  type FrameStats,
  type HostKind,
  type IndicatorDef,
  type RendererInfo,
  type ScaleName,
  type ThemeName,
  type VolumeMode,
} from "@speedycharts/chart";
import { DebugOverlay } from "./DebugOverlay";
import { drawingKey, listLocalData, loadDrawings, loadLocalBars, saveDrawings, type DataEntry } from "./data";
import { DrawingProperties, DrawingToolbar, LayersPanel } from "./Drawings";
import { IndicatorChips, IndicatorMenu, parseIndicators, type ActiveIndicator } from "./Indicators";

const DEMO = "__demo__";
/** A million synthetic bars, to try the level-of-detail path. */
const DEMO_1M = "__demo_1m__";
/** Ten years of synthetic 1-minute bars in NSE sessions (about 940,000 bars). */
const DEMO_INTRADAY = "__demo_1min__";

/** Streaming sources, by symbol value. */
const FEEDS: Record<string, { label: string; spec: FeedSpec }> = {
  "live:BTCUSDT:1s": { label: "BTCUSDT · Binance live, 1 s", spec: { kind: "binance", symbol: "BTCUSDT", interval: "1s", historyBars: 10_000 } },
  "live:BTCUSDT:1m": { label: "BTCUSDT · Binance live, 1 min", spec: { kind: "binance", symbol: "BTCUSDT", interval: "1m", historyBars: 10_000 } },
  "live:ETHUSDT:1m": { label: "ETHUSDT · Binance live, 1 min", spec: { kind: "binance", symbol: "ETHUSDT", interval: "1m", historyBars: 10_000 } },
  "replay:1k": { label: "Replay, 1,000 trades/s", spec: { kind: "replay", ticksPerSecond: 1_000 } },
  "replay:200k": { label: "Replay, 200,000 trades/s", spec: { kind: "replay", ticksPerSecond: 200_000 } },
  "replay:200k:1m": {
    label: "Replay, 200,000 trades/s on 1,000,000 bars",
    spec: { kind: "replay", ticksPerSecond: 200_000, historyBars: 1_000_000 },
  },
};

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
  const [style, setStyle] = useState<ChartStyle>((params.get("style") as ChartStyle) || "candles");
  const [scale, setScale] = useState<ScaleName>((params.get("scale") as ScaleName) || "linear");
  const [volume, setVolume] = useState<VolumeMode>((params.get("volume") as VolumeMode) || "overlay");
  const [theme, setTheme] = useState<ThemeName>((params.get("theme") as ThemeName) || "dark");
  // Debug: draw the last bar as forming, to see provisional indicator values without live data.
  const [forming, setForming] = useState(params.get("forming") === "1");
  const [catalog, setCatalog] = useState<IndicatorDef[]>([]);
  // From the `ind` URL parameter (e.g. ind=ema:20,rsi:14) once the catalog is known.
  const [indicators, setIndicators] = useState<ActiveIndicator[] | null>(null);
  // What the current chart shows, by id (as JSON), to send only changes.
  const applied = useRef(new Map<number, string>());

  const [drawState, setDrawState] = useState<DrawingState | null>(null);
  const [layersOpen, setLayersOpen] = useState(false);
  // A save waiting for the user to pause: where, and what.
  const pendingSave = useRef<{ key: string; json: string; timer: number } | null>(null);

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
      look: { style, scale, volume, theme, lastBarForming: forming },
      onStats: (s) => live && setStats(s),
      onFeedReport: (r) => live && setLoadError(r.error ?? r.info ?? null),
      onDrawings: (st) => live && setDrawState(st),
      onDrawingError: (m) => live && setLoadError(`Drawing: ${m}`),
    });
    chartRef.current = chart;
    applied.current = new Map();
    setSharedInput(chart.sharedInput);
    setChartVersion((v) => v + 1);
    chart.ready.then(
      (i) => live && setInfo(i),
      (e: unknown) => live && setError(String(e)),
    );
    void chart.indicatorCatalog.then((c) => {
      if (!live) return;
      setCatalog(c);
      setIndicators((cur) => cur ?? parseIndicators(params.get("ind"), c));
    });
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
    chartRef.current?.setLook({ style, scale, volume, theme, lastBarForming: forming });
    document.documentElement.dataset.theme = theme;
  }, [style, scale, volume, theme, forming]);

  // Send indicator changes to the chart.
  useEffect(() => {
    const chart = chartRef.current;
    if (!chart || !indicators) return;
    const next = new Map(indicators.map((a) => [a.id, JSON.stringify(a.spec)]));
    for (const [id, json] of next) {
      if (applied.current.get(id) !== json) chart.setIndicator(id, JSON.parse(json));
    }
    for (const id of applied.current.keys()) {
      if (!next.has(id)) chart.removeIndicator(id);
    }
    applied.current = next;
  }, [indicators, chartVersion]);

  // Drawings belong to the instrument, on every timeframe of it.
  const drawKey = useMemo(() => {
    const feed = FEEDS[symbol];
    if (feed) return feed.spec.kind === "binance" ? `binance/${feed.spec.symbol}` : "replay";
    return drawingKey(
      entries.find((e) => e.symbol === symbol),
      `demo/${symbol}`,
    );
  }, [symbol, entries]);

  const flushSave = () => {
    const p = pendingSave.current;
    if (!p) return;
    clearTimeout(p.timer);
    pendingSave.current = null;
    saveDrawings(p.key, p.json).catch((e: unknown) => setLoadError(`Could not save drawings: ${String(e)}`));
  };

  useEffect(() => {
    const chart = chartRef.current;
    if (!chart || !symbol) return;
    flushSave();
    let cancelled = false;
    loadDrawings(drawKey).then(
      (doc) => !cancelled && chartRef.current === chart && chart.drawing({ op: "load", doc, key: drawKey }),
      (e: unknown) => !cancelled && setLoadError(`Could not load drawings: ${String(e)}`),
    );
    return () => {
      cancelled = true;
    };
  }, [drawKey, chartVersion]);

  // Save after each change, once the user pauses; the state names its own key.
  useEffect(() => {
    const st = drawState;
    if (!st?.key || st.revision === 0) return;
    if (pendingSave.current && pendingSave.current.key !== st.key) flushSave();
    if (pendingSave.current) clearTimeout(pendingSave.current.timer);
    pendingSave.current = { key: st.key, json: JSON.stringify(st.doc), timer: window.setTimeout(flushSave, 400) };
  }, [drawState?.key, drawState?.revision]);

  useEffect(() => {
    window.addEventListener("beforeunload", flushSave);
    return () => window.removeEventListener("beforeunload", flushSave);
  }, []);

  const sendDrawing = (c: DrawingCommand) => chartRef.current?.drawing(c);

  // Load the selected symbol into the current chart.
  useEffect(() => {
    const chart = chartRef.current;
    if (!chart || !symbol) return;
    setLoadError(null);
    const feed = FEEDS[symbol];
    if (feed) {
      chart.setFeed(feed.spec);
      return;
    }
    if (symbol === DEMO) {
      chart.setSyntheticBars(5000, 7);
      return;
    }
    if (symbol === DEMO_1M) {
      chart.setSyntheticBars(1_000_000, 7);
      return;
    }
    if (symbol === DEMO_INTRADAY) {
      chart.setSyntheticBars(10 * 250 * 375, 7, true);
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
            <option value={DEMO_INTRADAY}>DEMO, 10 years of 1-minute bars</option>
            <optgroup label="Streaming">
              {Object.entries(FEEDS).map(([value, f]) => (
                <option key={value} value={value}>
                  {f.label}
                </option>
              ))}
            </optgroup>
          </select>
        </label>
        <label>
          Style
          <select value={style} onChange={(e) => setStyle(e.target.value as ChartStyle)}>
            <option value="candles">Candles</option>
            <option value="hollow">Hollow candles</option>
            <option value="ohlc">OHLC bars</option>
            <option value="heikin-ashi">Heikin-Ashi</option>
            <option value="line">Line</option>
            <option value="area">Area</option>
            <option value="baseline">Baseline</option>
          </select>
        </label>
        <label>
          Scale
          <select value={scale} onChange={(e) => setScale(e.target.value as ScaleName)}>
            <option value="linear">Linear</option>
            <option value="log">Log</option>
            <option value="percent">Percent</option>
          </select>
        </label>
        <label>
          Volume
          <select value={volume} onChange={(e) => setVolume(e.target.value as VolumeMode)}>
            <option value="overlay">Overlay</option>
            <option value="pane">Own pane</option>
            <option value="hidden">Hidden</option>
          </select>
        </label>
        <IndicatorMenu catalog={catalog} items={indicators ?? []} onChange={setIndicators} />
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
            <label title="Draw the last bar as still forming: its indicator values look provisional">
              <input type="checkbox" checked={forming} onChange={(e) => setForming(e.target.checked)} />
              Forming bar
            </label>
            <label title="Blocks the main thread for 200 ms every second">
              <input type="checkbox" checked={jank} onChange={(e) => setJank(e.target.checked)} />
              Jank
            </label>
          </>
        )}
      </header>
      <IndicatorChips catalog={catalog} items={indicators ?? []} onChange={setIndicators} />
      <main className="stage">
        <DrawingToolbar state={drawState} send={sendDrawing} layersOpen={layersOpen} onLayers={() => setLayersOpen((o) => !o)} />
        <div className="chart" ref={hostRef} />
        <DrawingProperties state={drawState} send={sendDrawing} />
        {layersOpen && <LayersPanel state={drawState} send={sendDrawing} onClose={() => setLayersOpen(false)} />}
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
