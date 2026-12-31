import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { loadPlots, type PlotSpec,
  sharedMemoryAvailable,
  type Backend,
  type ChartHandle,
  type ChartLook,
  type ChartStyle,
  type DrawingCommand,
  type DrawingState,
  type FrameStats,
  type HostKind,
  type DrawingCatalog,
  type IndicatorDef,
  type PlanOverlay,
  type RendererInfo,
  type ScaleName,
  type ThemeName,
  type VolumeMode,
} from "@speedycharts/chart";
import { ChartPanel, drawKeyOf, REPLAY_EVENT, type PanelEvents, type ShownData } from "./ChartPanel";
import { bridgePort, fmtBridgeTime, parseBridgeTime, rememberBridge, startBridge, type BridgeHandler, type BridgeStatus } from "./mcpBridge";
import { DataSources, type OnImported, type SourceTab } from "./DataSources";
import { liveKey, onFlowError, setLive, useLiveStatus } from "./live";
import { OrderFlowMenu } from "./FlowPanel";
import { flowOn, FLOW_OFF, parseFlow, type Recording } from "./orderflow";
import { parseProfiles, PROFILES_OFF, ProfilesMenu, profilesOn } from "./Profiles";
import { SettingsModal } from "./Settings";
import { usePrefs } from "./prefs";
import { AnalysesPanel, type AnalysisView } from "./Analyses";
import { DebugOverlay } from "./DebugOverlay";
import { OptionsModal } from "./OptionsModal";
import { PlotsWindow } from "./Plots";
import { isTauri } from "@tauri-apps/api/core";
import { docGet, exportBars, exportJson, listLocalData, type DataEntry } from "./data";
import { baseTimeframe, parseRenko, renkoTimeframe } from "./renko";
import { normTf, TIMEFRAMES } from "./timeframe";
import { DrawingProperties, DrawingToolbar, LayersPanel } from "./Drawings";
import { choicesFor, checkFormula, comparable, formulasReady, formulaFunctions, formulaOf, isFormula, looksLikeFormula, nameOf, nativeFor, problemWith, useFormulas } from "./formulas";
import { parsePatterns, PATTERNS_OFF, PatternsButton } from "./Patterns";
import { IndicatorChips, IndicatorMenu, newFormula, newIndicator, parseIndicators, type ActiveIndicator } from "./Indicators";
import { LAYOUTS, LayoutPicker, LinkMenu, type Link } from "./Layout";
import { Palette, type PaletteItem } from "./Palette";
import { DEMO, DEMOS, FEEDS } from "./sources";
import { ScreenerPanel } from "./Screener";
import { labelOf, WatchlistPanel } from "./Watchlist";
import { CURRENT, ExportMenu, LayoutsMenu, parseWorkspace, useAutoSave, type ExportAction, type Workspace } from "./Workspace";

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

interface Panel {
  id: string;
  symbol: string;
  /** Timeframe shown ("" = as stored or streamed). */
  timeframe: string;
  indicators: ActiveIndicator[];
}

let nextPanel = 1;
const newPanel = (symbol: string, indicators: ActiveIndicator[] = [], timeframe = ""): Panel => ({
  id: `p${nextPanel++}`,
  symbol,
  timeframe,
  indicators,
});

export function App() {
  const params = useMemo(() => new URLSearchParams(location.search), []);
  const [host, setHost] = useState<HostKind>((params.get("host") as HostKind) || "worker");
  const [backend, setBackend] = useState<Backend>((params.get("backend") as Backend) || "auto");
  const [continuous, setContinuous] = useState(params.get("continuous") === "1");
  const [jank, setJank] = useState(false);
  const [debug, setDebug] = useState(params.get("debug") === "1");
  const [entries, setEntries] = useState<DataEntry[]>([]);
  const [style, setStyle] = useState<ChartStyle>((params.get("style") as ChartStyle) || "candles");
  const [scale, setScale] = useState<ScaleName>((params.get("scale") as ScaleName) || "linear");
  const [volume, setVolume] = useState<VolumeMode>((params.get("volume") as VolumeMode) || "overlay");
  const [theme, setTheme] = useState<ThemeName>((params.get("theme") as ThemeName) || "dark");
  // Debug: draw the last bar as forming, to see provisional indicator values without live data.
  const [forming, setForming] = useState(params.get("forming") === "1");
  const [dataHealth, setDataHealth] = useState(params.get("health") === "1");
  const [profiles, setProfiles] = useState(PROFILES_OFF);
  const [flow, setFlow] = useState(FLOW_OFF);
  const [patterns, setPatterns] = useState(PATTERNS_OFF);
  /** The chart with the order book and trades beside it. */
  const [tapePanel, setTapePanel] = useState<string | null>(null);
  const [catalog, setCatalog] = useState<IndicatorDef[]>([]);
  const [tools, setTools] = useState<DrawingCatalog | null>(null);

  const [count, setCount] = useState(() => {
    const n = Number(params.get("layout"));
    return LAYOUTS.some((l) => l.count === n) ? n : 1;
  });
  const [panels, setPanels] = useState<Panel[]>(() => [newPanel(params.get("symbol") ?? "", [], normTf(params.get("tf") ?? ""))]);
  const [activeId, setActiveId] = useState(() => panels[0]!.id);
  const [link, setLink] = useState<Link>({ symbol: false, interval: true, crosshair: true, time: true });

  // Per panel: what the toolbar and overlays show for the active one.
  const [drawStates, setDrawStates] = useState<Record<string, DrawingState>>({});
  const [messages, setMessages] = useState<Record<string, string | null>>({});
  const [infos, setInfos] = useState<Record<string, { info: RendererInfo | null; error: string | null }>>({});
  const [stats, setStats] = useState<FrameStats | null>(null);
  const [layersOpen, setLayersOpen] = useState(false);
  const [watchOpen, setWatchOpen] = useState(params.get("watchlist") === "1");
  const [screenOpen, setScreenOpen] = useState(false);
  const [dataOpen, setDataOpen] = useState<SourceTab | null>(null);
  const [optionsOpen, setOptionsOpen] = useState(false);
  const [plotsOpen, setPlotsOpen] = useState(false);
  /** A chart an AI assistant sent for the Charts window. */
  const [plotGiven, setPlotGiven] = useState<PlotSpec | null>(null);
  const [optionPlan, setOptionPlan] = useState<{ symbol: string; overlay: PlanOverlay } | null>(null);
  const [analysesOpen, setAnalysesOpen] = useState(false);
  const [analysisView, setView] = useState<AnalysisView | null>(null);
  /** The chart the analysis is looked at on. */
  const viewPanel = useRef<string | null>(null);
  const setAnalysisView = useCallback((v: AnalysisView | null) => {
    viewPanel.current = activeRef.current;
    setView(v);
  }, []);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const prefs = usePrefs();
  const desktop = isTauri();
  const live = useLiveStatus();
  const [palette, setPalette] = useState<{ kind: "symbol" | "compare" | "command"; query: string } | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const handles = useRef(new Map<string, ChartHandle>());
  // Per panel, for the MCP bridge: the bars shown and the visible time range.
  const shown = useRef(new Map<string, ShownData | null>());
  const views = useRef(new Map<string, [number, number]>());
  const [mcpPort, setMcpPort] = useState<number | null>(bridgePort);
  const [mcpStatus, setMcpStatus] = useState<BridgeStatus>("off");

  useMainThreadJank(jank, 200);

  const active = panels.find((p) => p.id === activeId) ?? panels[0]!;
  const look: ChartLook = useMemo(
    () => ({ style, scale, volume, theme, lastBarForming: forming, dataHealth, barColors: prefs.barColors, profiles, flow, patterns }),
    [style, scale, volume, theme, forming, dataHealth, prefs.barColors, profiles, flow, patterns],
  );
  useEffect(() => {
    document.documentElement.dataset.theme = theme;
  }, [theme]);

  // Which local data files exist. Default to NIFTY 50 if present.
  useEffect(() => {
    void listLocalData().then((list) => {
      setEntries(list);
      const first = (list.find((e) => e.symbol === "NIFTY 50") ?? list[0])?.symbol ?? DEMO;
      setPanels((ps) => ps.map((p) => (p.symbol ? p : { ...p, symbol: first })));
    });
  }, []);

  // The last workspace comes back, unless the URL says what to show.
  const urlDriven = params.has("symbol") || params.has("layout");
  const [restored, setRestored] = useState(urlDriven);
  const applyWorkspace = (w: Workspace) => {
    const ps = w.panels.slice(0, w.count).map((p) => newPanel(p.symbol, p.indicators, p.timeframe ?? ""));
    while (ps.length < w.count) ps.push(newPanel(ps[0]!.symbol));
    setPanels(ps);
    setCount(w.count);
    setActiveId(ps[w.active]?.id ?? ps[0]!.id);
    setLink(w.link);
    setStyle(w.look.style);
    setScale(w.look.scale);
    setVolume(w.look.volume);
    setTheme(w.look.theme);
    setDataHealth(w.look.dataHealth ?? false);
    setProfiles(parseProfiles(w.look.profiles));
    setFlow(parseFlow(w.look.flow));
    setPatterns(parsePatterns(w.look.patterns));
  };
  useEffect(() => {
    if (urlDriven) return;
    docGet("workspace", CURRENT).then(
      (json) => {
        const w = parseWorkspace(json);
        if (w) applyWorkspace(w);
        setRestored(true);
      },
      () => setRestored(true),
    );
  }, []);

  // More panels: new ones start on the active symbol; fewer: drop from the end.
  useEffect(() => {
    setPanels((ps) => {
      if (ps.length === count) return ps;
      if (ps.length > count) return ps.slice(0, count);
      const add = Array.from({ length: count - ps.length }, () => newPanel(active.symbol, [], active.timeframe));
      return [...ps, ...add];
    });
  }, [count]);
  useEffect(() => {
    if (!panels.some((p) => p.id === activeId)) setActiveId(panels[0]!.id);
  }, [panels, activeId]);

  const updatePanel = (id: string, patch: Partial<Panel>) =>
    setPanels((ps) => ps.map((p) => (p.id === id ? { ...p, ...patch } : p)));

  /** The active chart shows `symbol`; linked charts follow (the symbol, or its timeframe). */
  // New data in the store: list it again, and show the series just fetched.
  const onImported: OnImported = (open) => {
    void listLocalData().then((list) => {
      setEntries(list);
      const e = open && list.find((x) => x.store?.instrument === open.instrument && x.store.source === open.source && x.store.timeframe === open.timeframe);
      if (e) setSymbol(e.symbol);
    });
  };

  const setSymbol = (symbol: string) =>
    setPanels((ps) =>
      ps.map((p) =>
        p.id === active.id || link.symbol
          ? // Keep the timeframe if the new symbol has it.
            { ...p, symbol, timeframe: p.timeframe && choicesFor(entries, symbol).includes(baseTimeframe(p.timeframe) || nativeFor(entries, symbol) || "") ? p.timeframe : "" }
          : p,
      ),
    );

  /** The active chart (and, when linked, the others) shows `tf`; "" = as stored. */
  const setTimeframe = (tf: string) =>
    setPanels((ps) => ps.map((p) => (p.id === active.id || (link.interval && !tf.includes(":")) ? { ...p, timeframe: tf } : p)));

  const renko = parseRenko(active.timeframe);
  /** Another base timeframe, keeping the bricks if the chart shows them. */
  const setBase = (tf: string) => setTimeframe(renko ? renkoTimeframe({ ...renko, base: tf }) : tf);
  const canRenko = !isFormula(active.symbol) && !FEEDS[active.symbol] && !entries.find((e) => e.symbol === active.symbol)?.recording && choicesFor(entries, active.symbol).length > 0;
  /** Renko bricks on the active chart (a set height, or null to choose one), or time bars. */
  const setRenko = (on: { size: number | null } | null) => setTimeframe(on ? renkoTimeframe({ ...on, base: baseTimeframe(active.timeframe) }) : baseTimeframe(active.timeframe));
  const chooseStyle = (v: string) => {
    if (v === "renko") return setRenko({ size: null });
    if (renko) setRenko(null);
    setStyle(v as ChartStyle);
  };

  const setIndicators = (items: ActiveIndicator[]) => updatePanel(active.id, { indicators: items });

  // Formulas are read by a module of their own, loaded when first needed.
  useFormulas(palette !== null || panels.some((p) => isFormula(p.symbol) || p.indicators.some((i) => i.spec.formula)));
  /** Add a formula to the active chart. */
  const addFormula = (text: string) => {
    const info = checkFormula(text);
    if (info && "names" in info) setIndicators([...active.indicators, newFormula(text, info, active.indicators)]);
  };
  /** Draw another symbol over the active chart, from the same start. */
  const compareWith = (symbol: string) => {
    const text = isFormula(symbol) ? formulaOf(symbol) : nameOf(symbol);
    setIndicators([...active.indicators, newFormula(text, { names: [text], onPrice: true }, active.indicators, "compare")]);
    // Prices of two symbols seldom share a scale: change since the left edge does.
    if (scale === "linear" || scale === "log") setScale("percent");
  };
  const formulaRows = (query: string, compare: boolean): PaletteItem[] => {
    const text = query.trim().replace(/^=/, "").trim();
    if (!text || !looksLikeFormula(query)) return [];
    const wrong = problemWith(entries, text);
    if (wrong) return [{ id: "wrong", label: wrong, note: true }];
    const info = checkFormula(text);
    if (!info || !("names" in info)) return [];
    if (compare) return [{ id: `=${text}`, label: `Compare with ${text}` }];
    return [
      ...(info.symbols.length && info.names.length === 1 ? [{ id: `=${text}`, label: `Chart ${text}`, detail: "as the main series" }] : []),
      { id: `add:${text}`, label: `Add ${text}`, detail: info.onPrice ? "over the price" : "in its own pane" },
    ];
  };
  const pickSymbol = (id: string) => (id.startsWith("add:") ? addFormula(id.slice(4)) : setSymbol(id));
  const formulaHelp = (query: string) => {
    // The function being typed, else what formulas can do.
    const word = /([a-z_][a-z0-9_]*)\(?[^()]*$/i.exec(query)?.[1]?.toLowerCase();
    const all = formulaFunctions();
    const fits = word && looksLikeFormula(query) ? all.filter(([n]) => n.startsWith(word)).slice(0, 4) : [];
    return (
      <div className="palette-help muted small">
        {fits.length ? (
          fits.map(([n, args, about]) => (
            <div key={n}>
              <code>
                {n}({args})
              </code>{" "}
              {about}
            </div>
          ))
        ) : (
          <div>
            Formulas work here too: <code>TCS / INFY</code>, <code>"NIFTY 50" * 2</code>, <code>ema(9) - ema(21)</code>, <code>BINANCE:SOLUSDT</code>. Shift+Enter compares.
          </div>
        )}
      </div>
    );
  };

  // The `ind` URL parameter applies to the first chart once the catalog is known.
  const indApplied = useRef(false);
  useEffect(() => {
    if (indApplied.current || !catalog.length) return;
    indApplied.current = true;
    const items = parseIndicators(params.get("ind"), catalog);
    if (items.length) setPanels((ps) => ps.map((p, i) => (i === 0 ? { ...p, indicators: items } : p)));
  }, [catalog]);

  const linkRef = useRef(link);
  linkRef.current = link;
  const eventsFor = useCallback(
    (id: string): PanelEvents => ({
      onHandle: (h) => {
        if (h) handles.current.set(id, h);
        else handles.current.delete(id);
      },
      onInfo: (info, error) => setInfos((m) => ({ ...m, [id]: { info, error } })),
      onCatalog: (c) => setCatalog((cur) => (cur.length ? cur : c)),
      onTools: (c) => setTools((cur) => cur ?? c),
      onStats: (s) => id === activeRef.current && setStats(s),
      onMessage: (msg) => setMessages((m) => (m[id] === msg ? m : { ...m, [id]: msg })),
      onDrawings: (st) => setDrawStates((m) => ({ ...m, [id]: st })),
      onToggleDataHealth: () => setDataHealth((h) => !h),
      onExitView: () => setAnalysisView(null),
      onHover: (t) => {
        if (!linkRef.current.crosshair) return;
        for (const [other, h] of handles.current) if (other !== id) h.setLinkedTime(t);
      },
      onData: (d) => shown.current.set(id, d),
      onView: (l, r) => {
        views.current.set(id, [l, r]);
        if (!linkRef.current.time) return;
        for (const [other, h] of handles.current) if (other !== id) h.setViewTimes(l, r);
      },
    }),
    [],
  );
  const activeRef = useRef(activeId);
  activeRef.current = activeId;
  // One events object per panel id, so panels don't re-render for new callbacks.
  const events = useRef(new Map<string, PanelEvents>());
  const eventsOf = (id: string) => {
    let e = events.current.get(id);
    if (!e) events.current.set(id, (e = eventsFor(id)));
    return e;
  };

  // Turning a link off clears what it left on the other charts.
  useEffect(() => {
    if (!link.crosshair) for (const h of handles.current.values()) h.setLinkedTime(null);
  }, [link.crosshair]);

  const workspace: Workspace = useMemo(
    () => ({
      version: 1,
      count,
      active: Math.max(0, panels.findIndex((p) => p.id === activeId)),
      panels: panels.map((p) => ({ symbol: p.symbol, timeframe: p.timeframe, indicators: p.indicators })),
      link,
      look: { style, scale, volume, theme, dataHealth, profiles, flow, patterns },
    }),
    [count, panels, activeId, link, style, scale, volume, theme, dataHealth, profiles, flow, patterns],
  );
  useAutoSave(restored && panels.every((p) => p.symbol) ? workspace : null);

  // The side holds one panel at a time.
  const toggleAnalyses = () => {
    setWatchOpen(false);
    setScreenOpen(false);
    if (analysesOpen) setAnalysisView(null);
    setAnalysesOpen(!analysesOpen);
  };
  const toggleWatch = () => {
    if (analysesOpen) toggleAnalyses();
    setScreenOpen(false);
    setWatchOpen(!watchOpen);
  };
  const toggleScreener = () => {
    if (analysesOpen) toggleAnalyses();
    setWatchOpen(false);
    setScreenOpen(!screenOpen);
  };
  /** Show an analysis's symbol, timeframe and dates on the active chart. */
  const openAnalysis = (symbol: string, tf: string, range: [number, number] | null) => {
    const id = active.id;
    shown.current.set(id, null);
    updatePanel(id, { symbol, timeframe: tf === nativeFor(entries, symbol) || !choicesFor(entries, symbol).includes(baseTimeframe(tf)) ? "" : tf });
    if (!range) return;
    const end = Date.now() + 10_000;
    const wait = () => {
      if (shown.current.get(id)?.symbol === symbol) handles.current.get(id)?.setViewTimes(...range);
      else if (Date.now() < end) setTimeout(wait, 100);
    };
    wait();
  };

  const activeEntry = entries.find((e) => e.symbol === active.symbol);
  useEffect(() => onFlowError(setNotice), []);
  const activeFeed = FEEDS[active.symbol];
  const activeLive = liveKey(activeEntry);
  const recordable: { source: Recording["source"]; key: string } | null =
    activeFeed?.spec.kind === "binance" ? { source: "binance", key: activeFeed.spec.symbol } : activeLive ? { source: "kite", key: activeLive } : null;
  const fail = (e: unknown) => setNotice(String(e instanceof Error ? e.message : e));
  const exports: ExportAction[] = [
    { label: "Bars as CSV", run: () => activeEntry && exportBars(activeEntry, "csv").catch(fail), disabled: !activeEntry },
    { label: "Bars as Parquet", run: () => activeEntry && exportBars(activeEntry, "parquet").catch(fail), disabled: !activeEntry?.store || !!activeEntry.contracts },
    {
      label: "Drawings (JSON)",
      run: () => {
        const st = drawStates[active.id];
        if (st) exportJson(`drawings_${st.key ?? active.symbol}`, JSON.stringify(st.doc, null, 2));
      },
      disabled: !drawStates[active.id],
    },
    { label: "Layout (JSON)", run: () => exportJson("speedycharts-layout", JSON.stringify(workspace, null, 2)) },
  ];

  const symbolItems: PaletteItem[] = useMemo(
    () => [
      ...entries.map((e) => ({
        id: e.symbol,
        label: e.symbol,
        detail: e.store ? `${e.store.exchange || e.store.source} · ${e.store.timeframe} · ${e.bars.toLocaleString()} bars` : `${e.bars.toLocaleString()} bars`,
        group: "Local data",
      })),
      ...Object.entries(FEEDS).map(([id, f]) => ({ id, label: f.label, group: "Streaming", keywords: "live crypto binance replay" })),
      ...Object.entries(DEMOS).map(([id, label]) => ({ id, label, group: "Demo", keywords: "synthetic" })),
    ],
    [entries],
  );

  const activate = (step: number) => {
    const i = panels.findIndex((p) => p.id === active.id);
    setActiveId(panels[(i + step + panels.length) % panels.length]!.id);
  };
  const toggleReplay = () => window.dispatchEvent(new CustomEvent(REPLAY_EVENT, { detail: active.id }));
  type Command = PaletteItem & { run: () => void };
  const commands: Command[] = [
    { id: "symbol", label: "Change symbol…", detail: "type on the chart", group: "Chart", run: () => setPalette({ kind: "symbol", query: "" }) },
    { id: "next", label: "Next chart", detail: "Alt+→", group: "Chart", run: () => activate(1) },
    { id: "prev", label: "Previous chart", detail: "Alt+←", group: "Chart", run: () => activate(-1) },
    ...(desktop ? [{ id: "data", label: "Data sources: Yahoo, your own APIs, Kite, NSE and MCX bhavcopy", group: "Data", run: () => setDataOpen("api") }] : []),
    ...choicesFor(entries, active.symbol).map((tf) => ({
      id: `tf:${tf}`,
      label: `Timeframe: ${TIMEFRAMES.find((t) => t.tf === tf)?.title ?? tf}`,
      group: "Timeframe",
      keywords: tf,
      run: () => setBase(tf === nativeFor(entries, active.symbol) ? "" : tf),
    })),
    { id: "watch", label: watchOpen ? "Hide watchlist" : "Show watchlist", detail: "Alt+W", group: "Chart", run: () => toggleWatch() },
    ...(desktop ? [{ id: "screener", label: screenOpen ? "Hide screener" : "Screener: find symbols by a condition", detail: "Alt+S", group: "Chart", keywords: "scan filter rsi", run: () => toggleScreener() }] : []),
    { id: "analyses", label: analysesOpen ? "Hide analyses" : "Analyses: save, look back, share", group: "Drawings", keywords: "template pattern target publish png", run: () => toggleAnalyses() },
    ...LAYOUTS.map((l) => ({
      id: `layout-${l.count}`,
      label: `Layout: ${l.count} chart${l.count > 1 ? "s" : ""}`,
      group: "Layout",
      run: () => setCount(l.count),
    })),
    ...(["symbol", "interval", "crosshair", "time"] as const).map((k) => ({
      id: `link-${k}`,
      label: `${link[k] ? "Unlink" : "Link"} ${k === "interval" ? "timeframe" : k === "time" ? "time range" : k}`,
      group: "Layout",
      run: () => setLink((l) => ({ ...l, [k]: !l[k] })),
    })),
    ...(
      [
        ["candles", "Candles"],
        ["hollow", "Hollow candles"],
        ["ohlc", "OHLC bars"],
        ["heikin-ashi", "Heikin-Ashi"],
        ["line", "Line"],
        ["area", "Area"],
        ["baseline", "Baseline"],
      ] as Array<[ChartStyle, string]>
    ).map(([v, n]) => ({ id: `style-${v}`, label: `Style: ${n}`, group: "Look", run: () => chooseStyle(v) })),
    ...(canRenko ? [{ id: "style-renko", label: "Style: Renko", group: "Look", keywords: "bricks", run: () => chooseStyle("renko") }] : []),
    ...(["linear", "log", "percent", "indexed"] as ScaleName[]).map((v) => ({ id: `scale-${v}`, label: `Scale: ${v === "indexed" ? "indexed to 100" : v}`, group: "Look", run: () => setScale(v) })),
    ...(["overlay", "pane", "hidden"] as VolumeMode[]).map((v) => ({ id: `volume-${v}`, label: `Volume: ${v === "pane" ? "own pane" : v}`, group: "Look", run: () => setVolume(v) })),
    { id: "compare", label: "Compare with another symbol…", group: "Chart", keywords: "overlay relative percent versus", run: () => setPalette({ kind: "compare", query: "" }) },
    { id: "formula", label: "Formula…", group: "Chart", keywords: "expression ratio spread custom indicator", run: () => setPalette({ kind: "symbol", query: "=" }) },
    { id: "patterns", label: patterns.on ? "Hide candlestick patterns" : "Find candlestick patterns", group: "Look", keywords: "doji hammer engulfing star ta-lib", run: () => setPatterns((p) => ({ ...p, on: !p.on })) },
    { id: "health", label: dataHealth ? "Hide data health" : "Show data health (gaps, suspect bars)", group: "Look", run: () => setDataHealth((h) => !h) },
    { id: "profile-visible", label: profiles.edge === "visible" ? "Hide visible-range volume profile" : "Volume profile of the visible range", group: "Look", keywords: "vrvp poc", run: () => setProfiles((p) => ({ ...p, edge: p.edge === "visible" ? "off" : "visible" })) },
    { id: "profile-market", label: profiles.sessions === "market" ? "Hide TPO profile" : "TPO profile", group: "Look", keywords: "market letters time price opportunity", run: () => setProfiles((p) => ({ ...p, sessions: p.sessions === "market" ? "off" : "market" })) },
    { id: "flow-footprint", label: flow.footprint === "off" ? "Footprint chart" : "Hide footprint", group: "Look", keywords: "order flow bid ask cluster", run: () => setFlow((f) => ({ ...f, footprint: f.footprint === "off" ? "pair" : "off" })) },
    { id: "flow-cvd", label: flow.cvd === "off" ? "Cumulative delta" : "Hide cumulative delta", group: "Look", keywords: "order flow cvd", run: () => setFlow((f) => ({ ...f, cvd: f.cvd === "off" ? "line" : "off" })) },
    { id: "flow-panel", label: tapePanel ? "Hide order book and trades" : "Order book and trades", group: "Look", keywords: "dom ladder time and sales tape depth", run: () => setTapePanel((t) => (t ? null : active.id)) },
    ...(flowOn(flow) ? [{ id: "flow-off", label: "Hide all order flow", group: "Look", run: () => setFlow(FLOW_OFF) }] : []),
    ...(profilesOn(profiles) ? [{ id: "profile-off", label: "Hide all profiles", group: "Look", run: () => setProfiles((p) => ({ ...p, edge: "off" as const, sessions: "off" as const, naked: false, developing: false })) }] : []),
    { id: "plots", label: "Charts: bar, pie, treemap, sankey, 3D and more", group: "Tools", keywords: "gallery histogram heatmap scatter box radar gauge correlation drawdown seasonality frontier", run: () => setPlotsOpen(true) },
    { id: "settings", label: "Settings…", group: "Look", run: () => setSettingsOpen(true) },
    { id: "replay", label: "Bar replay: start or stop", detail: "Alt+R", group: "Chart", keywords: "playback history step", run: () => toggleReplay() },
    { id: "theme", label: `Theme: ${theme === "dark" ? "light" : "dark"}`, group: "Look", run: () => setTheme((t) => (t === "dark" ? "light" : "dark")) },
    ...catalog.map((d) => ({
      id: `ind-${d.id}`,
      label: `Add indicator: ${d.name}`,
      group: "Indicators",
      run: () => setIndicators([...active.indicators, newIndicator(d, active.indicators)]),
    })),
    ...(tools?.tools ?? []).map((t) => ({
      id: `draw-${t.id}`,
      label: `Draw: ${t.name}`,
      detail: t.shortcut ?? undefined,
      group: "Drawings",
      run: () => sendDrawing({ op: "tool", tool: t.id }),
    })),
    {
      id: "mcp",
      label: mcpPort ? "AI assistant bridge (MCP): turn off" : "AI assistant bridge (MCP): turn on",
      detail: mcpPort ? mcpStatus : "lets the speedycharts-mcp server drive this window",
      group: "Tools",
      run: () => {
        rememberBridge(!mcpPort);
        setMcpPort(mcpPort ? null : bridgePort() ?? 8779);
      },
    },
    { id: "undo", label: "Undo drawing", detail: "Ctrl+Z", group: "Drawings", run: () => sendDrawing({ op: "undo" }) },
    { id: "redo", label: "Redo drawing", detail: "Ctrl+Y", group: "Drawings", run: () => sendDrawing({ op: "redo" }) },
    ...exports.filter((e) => !e.disabled).map((e) => ({ id: `export-${e.label}`, label: `Export: ${e.label}`, group: "Export", run: e.run })),
  ];

  // Ctrl+K: commands. Typing a letter or digit outside a text field: symbol search.
  // ---- MCP bridge: commands from an AI assistant, run on the active chart (view-only) ----
  const latest = useRef({ active, entries, catalog, drawState: drawStates[active.id] ?? null, stats, scale, patterns, setSymbol, setTimeframe, setIndicators });
  latest.current = { active, entries, catalog, drawState: drawStates[active.id] ?? null, stats, scale, patterns, setSymbol, setTimeframe, setIndicators };
  const mcpRun = useRef<BridgeHandler>(async () => null);
  mcpRun.current = async (cmd, args) => {
    const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
    const waitFor = async <T,>(f: () => T | null | undefined | false, ms: number): Promise<T | null> => {
      for (const end = Date.now() + ms; Date.now() < end; await sleep(100)) {
        const v = f();
        if (v) return v;
      }
      return null;
    };
    const L = () => latest.current;
    const id = L().active.id;
    const data = () => shown.current.get(L().active.id) ?? null;
    const fmt = (t: number) => fmtBridgeTime(t, data()?.utcOffsetSecs ?? 0, data()?.intraday ?? false);
    const state = () => {
      const { active: a, entries: es, drawState, stats: st } = L();
      const d = data();
      const v = views.current.get(a.id);
      return {
        symbol: a.symbol,
        timeframe: d?.timeframe || a.timeframe || nativeFor(es, a.symbol) || "",
        timeframes: choicesFor(es, a.symbol),
        indicators: a.indicators.map((i) => ({ id: i.spec.kind, params: i.spec.params, ...(i.spec.formula ? { formula: i.spec.formula } : {}) })),
        scale: L().scale,
        patterns: L().patterns.on,
        drawings: drawState?.doc.drawings.length ?? 0,
        last: st?.last ?? null,
        bars: d ? { count: d.bars, first: fmt(d.first), last: fmt(d.last) } : null,
        view: v ? { from: fmt(v[0]), to: fmt(v[1]) } : null,
        charts: panels.length,
        symbols: es.map((e) => e.symbol).slice(0, 300),
      };
    };
    const str = (k: string) => (typeof args[k] === "string" && (args[k] as string).trim()) || null;
    switch (cmd) {
      case "state":
        return state();
      case "open": {
        const want = (str("symbol") ?? "").toUpperCase();
        const es = L().entries;
        const e = es.find((x) => x.symbol.toUpperCase() === want) ?? es.find((x) => x.store?.instrument.toUpperCase() === want);
        if (!e) {
          const near = es.filter((x) => x.symbol.toUpperCase().includes(want)).slice(0, 8).map((x) => x.symbol);
          throw new Error(`the app has no symbol '${want}'${near.length ? `; similar: ${near.join(", ")}` : ""}`);
        }
        const tfArg = str("timeframe");
        const tf = tfArg ? normTf(tfArg) : null;
        if (tf && !choicesFor(es, e.symbol).includes(tf)) throw new Error(`${e.symbol} can be shown at ${choicesFor(es, e.symbol).join(", ")}, not ${tf}`);
        shown.current.set(id, null);
        L().setSymbol(e.symbol);
        if (tf) L().setTimeframe(tf === nativeFor(es, e.symbol) ? "" : tf);
        const ok = await waitFor(() => data()?.symbol === e.symbol, 10_000);
        return { message: ok ? `Opened ${e.symbol}.` : `Opening ${e.symbol} (still loading).`, state: state() };
      }
      case "add_indicator": {
        const def = L().catalog.find((d) => d.id === str("id"));
        if (!def) throw new Error(`unknown indicator '${str("id")}'`);
        const params = Array.isArray(args.params) ? (args.params as unknown[]).filter((v): v is number => typeof v === "number") : [];
        const before = L().active.indicators;
        L().setIndicators([...before, newIndicator(def, before, params.length ? params : undefined)]);
        await waitFor(() => L().active.indicators.length > before.length, 2000);
        return { message: `Added ${def.name}${params.length ? ` (${params.join(", ")})` : ""}.`, state: state() };
      }
      case "add_formula": {
        const text = (str("formula") ?? "").trim();
        for (const [k, v] of Object.entries({ scale: ["linear", "log", "percent", "indexed"], as: ["indicator", "compare", "own_scale", "chart"] })) {
          if (str(k) && !v.includes(str(k)!)) throw new Error(`${k} must be one of ${v.join(", ")}`);
        }
        await formulasReady();
        const wrong = problemWith(L().entries, text);
        if (wrong) throw new Error(wrong);
        const info = checkFormula(text);
        if (!text || !info || !("names" in info)) throw new Error("give a formula");
        const as = str("as") ?? "indicator";
        if (as === "chart") {
          if (!info.symbols.length || info.names.length !== 1) throw new Error("to chart a formula it must be one line and name a symbol");
          L().setSymbol(`=${text}`);
        } else {
          const items = L().active.indicators;
          L().setIndicators([...items, newFormula(text, info, items, as === "compare" ? "compare" : as === "own_scale" ? "own" : undefined)]);
        }
        const want = (str("scale") as ScaleName | null) ?? (as === "compare" && L().scale !== "indexed" ? "percent" : null);
        if (want) setScale(want);
        await sleep(1500);
        return { message: as === "chart" ? `Charting ${text}.` : `Added ${text}.`, state: state() };
      }
      case "patterns": {
        const which = str("which") ?? "all";
        setPatterns(parsePatterns({ on: args.on !== false, which, everyday: args.everyday === true }));
        await sleep(300);
        return { message: args.on === false ? "Patterns are hidden." : "Patterns are named on the chart.", state: state() };
      }
      case "remove_indicators": {
        const which = str("id");
        const before = L().active.indicators;
        const keep = which ? before.filter((i) => i.spec.kind !== which) : [];
        if (keep.length === before.length) throw new Error(which ? `no ${which} on the active chart` : "the active chart has no indicators");
        L().setIndicators(keep);
        await waitFor(() => L().active.indicators.length === keep.length, 2000);
        return { message: `Removed ${before.length - keep.length} indicator(s).`, state: state() };
      }
      case "draw": {
        const d = data();
        if (!d) throw new Error("the active chart has no stored bars loaded (live feeds and demos cannot be drawn on from here)");
        const pts = (Array.isArray(args.points) ? args.points : []) as Array<{ time?: unknown; price?: unknown }>;
        const kind = str("kind") ?? "";
        const drawing = {
          id: 0,
          kind,
          points: pts.map((p) => ({ time: parseBridgeTime(p.time, d.utcOffsetSecs) ?? d.last, price: Number(p.price) })),
          color: str("color") ?? (kind === "horizontal_line" ? "#f7a600" : "#0891b2"),
          width: 1.5,
          dashed: false,
          text: str("text") ?? "",
          layer: 0,
        };
        const n0 = L().drawState?.doc.drawings.length ?? 0;
        handles.current.get(id)?.drawing({ op: "paste", drawing: JSON.stringify(drawing) });
        const ok = await waitFor(() => (L().drawState?.doc.drawings.length ?? 0) > n0, 4000);
        // Pasting selects the drawing; leave the chart unobstructed (no properties popup).
        handles.current.get(id)?.drawing({ op: "select", id: null });
        return { message: ok ? `Drew ${kind.replaceAll("_", " ")}.` : "Sent; the chart shows it when it next draws.", state: state() };
      }
      case "list_drawings": {
        const doc = L().drawState?.doc;
        return {
          symbol: L().active.symbol,
          drawings: (doc?.drawings ?? []).map((x) => ({
            id: x.id,
            kind: x.kind,
            points: x.points.map((p) => ({ time: fmt(p.time), price: p.price })),
            text: x.text,
            color: x.color,
            layer: doc?.layers.find((l) => l.id === x.layer)?.name ?? x.layer,
          })),
        };
      }
      case "clear_drawings": {
        const n = L().drawState?.doc.drawings.length ?? 0;
        handles.current.get(id)?.drawing({ op: "clear" });
        await waitFor(() => (L().drawState?.doc.drawings.length ?? 0) === 0, 3000);
        return { message: `Cleared ${n} drawing(s); Ctrl+Z in the app brings them back.`, state: state() };
      }
      case "set_range": {
        const off = data()?.utcOffsetSecs ?? 0;
        const from = parseBridgeTime(args.from, off);
        const to = parseBridgeTime(args.to, off, true);
        if (from === null || to === null || to <= from) throw new Error("from and to must be times with from before to");
        handles.current.get(id)?.setViewTimes(from, to);
        await sleep(200);
        return { message: `Showing ${fmt(from)} to ${fmt(to)}.`, state: state() };
      }
      case "show_chart": {
        const chart = args.chart as PlotSpec | undefined;
        if (!chart?.type || !chart.data) throw new Error("the chart needs a type and data");
        // Checked by the server too, but this app may be older or newer than it.
        (await loadPlots()).draw(chart);
        setPlotGiven(chart);
        setPlotsOpen(true);
        return { message: "The chart is open in the app's Charts window." };
      }
      default:
        throw new Error(`unknown command '${cmd}' (update the app)`);
    }
  };
  useEffect(() => {
    if (!mcpPort) return;
    return startBridge(mcpPort, (c, a) => mcpRun.current(c, a), setMcpStatus);
  }, [mcpPort]);

  const keyRef = useRef<(e: KeyboardEvent) => void>(() => {});
  keyRef.current = (e: KeyboardEvent) => {
    if (palette) return;
    const t = e.target as HTMLElement | null;
    const typing = t && (t.tagName === "INPUT" || t.tagName === "SELECT" || t.tagName === "TEXTAREA" || t.isContentEditable);
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
      e.preventDefault();
      setPalette({ kind: "command", query: "" });
    } else if (e.altKey && !e.ctrlKey && (e.key === "ArrowRight" || e.key === "ArrowLeft")) {
      e.preventDefault();
      activate(e.key === "ArrowRight" ? 1 : -1);
    } else if (e.altKey && !e.ctrlKey && e.key.toLowerCase() === "w") {
      e.preventDefault();
      toggleWatch();
    } else if (desktop && e.altKey && !e.ctrlKey && e.key.toLowerCase() === "s") {
      e.preventDefault();
      toggleScreener();
    } else if (e.altKey && !e.ctrlKey && e.key.toLowerCase() === "r" && !e.shiftKey) {
      e.preventDefault();
      toggleReplay();
    } else if (!typing && !e.ctrlKey && !e.metaKey && !e.altKey && !e.defaultPrevented && /^[a-z0-9="]$/i.test(e.key)) {
      e.preventDefault();
      setPalette({ kind: "symbol", query: e.key });
    }
  };
  useEffect(() => {
    const on = (e: KeyboardEvent) => keyRef.current(e);
    window.addEventListener("keydown", on);
    return () => window.removeEventListener("keydown", on);
  }, []);

  const drawState = drawStates[active.id] ?? null;
  const sendDrawing = (c: DrawingCommand) => handles.current.get(active.id)?.drawing(c);
  const message = messages[active.id] ?? null;
  const { info, error } = infos[active.id] ?? { info: null, error: null };
  const tfChoices = choicesFor(entries, active.symbol);
  const currentTf = baseTimeframe(active.timeframe) || nativeFor(entries, active.symbol) || "";
  const layout = LAYOUTS.find((l) => l.count === count) ?? LAYOUTS[0]!;

  return (
    <div className="app">
      <header className="toolbar">
        <strong className="brand">
          <img src="/favicon.svg" alt="" width="20" height="20" />
          SpeedyCharts
        </strong>
        <button className="symbol-button" title="Change symbol (or just start typing)" onClick={() => setPalette({ kind: "symbol", query: "" })}>
          {(active.timeframe ? labelOf(active.symbol).replace(/, 1 (min|s)$/, "") : labelOf(active.symbol)) || "Symbol"}{" "}
          <span className="muted">▾</span>
        </button>
        {tfChoices.length > 0 && (
          <div className="timeframes" role="group" aria-label="Timeframe">
            {TIMEFRAMES.filter((t) => tfChoices.includes(t.tf)).map((t) => (
              <button
                key={t.tf}
                className={currentTf === t.tf ? "on" : ""}
                title={t.title}
                aria-pressed={currentTf === t.tf}
                onClick={() => setBase(t.tf === nativeFor(entries, active.symbol) ? "" : t.tf)}
              >
                {t.label}
              </button>
            ))}
          </div>
        )}
        <label>
          Style
          <select value={renko ? "renko" : style} onChange={(e) => chooseStyle(e.target.value)}>
            <option value="candles">Candles</option>
            <option value="hollow">Hollow candles</option>
            <option value="ohlc">OHLC bars</option>
            <option value="heikin-ashi">Heikin-Ashi</option>
            <option value="line">Line</option>
            <option value="area">Area</option>
            <option value="baseline">Baseline</option>
            {(canRenko || renko) && <option value="renko">Renko</option>}
          </select>
        </label>
        {renko && (
          <label title="Height of a brick, in price">
            Brick
            <input
              key={active.timeframe}
              type="number"
              min="0"
              step="any"
              placeholder="auto"
              defaultValue={renko.size ?? ""}
              style={{ width: "5em" }}
              onBlur={(e) => {
                const size = Number(e.target.value) > 0 ? Number(e.target.value) : null;
                if (size !== renko.size) setRenko({ size });
              }}
              onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()}
            />
          </label>
        )}
        <label>
          Scale
          <select value={scale} onChange={(e) => setScale(e.target.value as ScaleName)}>
            <option value="linear">Linear</option>
            <option value="log">Log</option>
            <option value="percent">Percent</option>
            <option value="indexed">Indexed to 100</option>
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
        <button type="button" title="Draw another symbol on this chart" onClick={() => setPalette({ kind: "compare", query: "" })}>
          Compare
        </button>
        <PatternsButton value={patterns} onChange={setPatterns} />
        <IndicatorMenu catalog={catalog} items={active.indicators} onChange={setIndicators} />
        <ProfilesMenu value={profiles} onChange={setProfiles} />
        <OrderFlowMenu
          value={flow}
          onChange={setFlow}
          panel={tapePanel === active.id}
          onPanel={(on) => setTapePanel(on ? active.id : null)}
          timeframe={activeFeed?.spec.kind === "binance" || activeEntry?.recording ? active.timeframe : null}
          onTimeframe={setTimeframe}
          record={recordable}
          onRecorded={() => onImported()}
          onMessage={setNotice}
        />
        <LayoutPicker count={count} onChange={setCount} />
        {count > 1 && <LinkMenu link={link} onChange={setLink} />}
        <LayoutsMenu current={workspace} onLoad={applyWorkspace} onMessage={setNotice} />
        <ExportMenu actions={exports} />
        {mcpPort && (
          <span
            className={`mcp-badge ${mcpStatus}`}
            title={mcpStatus === "connected" ? "An AI assistant can drive this window through speedycharts-mcp (view-only)" : `Waiting for speedycharts-mcp on 127.0.0.1:${mcpPort}`}
          >
            AI {mcpStatus === "connected" ? "linked" : "waiting"}
          </span>
        )}
        <button className={analysesOpen ? "on" : ""} title="Save drawings as analyses, look back, follow targets, share" onClick={() => toggleAnalyses()}>
          Analyses
        </button>
        <button className={watchOpen ? "on" : ""} title="Watchlist (Alt+W)" onClick={() => toggleWatch()}>
          Watchlist
        </button>
        {desktop && (
          <button className={screenOpen ? "on" : ""} title="Screener: find symbols by a condition (Alt+S)" onClick={() => toggleScreener()}>
            Screener
          </button>
        )}
        {desktop && (
          <button
            className={`live-button ${live.state}`}
            aria-pressed={live.state !== "off"}
            title={live.text || (live.state === "off" ? "Turn on live Kite prices" : "Live Kite prices (click to turn off)")}
            onClick={() => (live.state === "login" ? setDataOpen("kite") : setLive(live.state === "off"))}
          >
            {live.state === "login" ? "Live: log in" : "Live"}
          </button>
        )}
        {desktop && (
          <button title="Data sources: Yahoo, your own APIs, Zerodha Kite, NSE and MCX bhavcopy" onClick={() => setDataOpen("api")}>
            Data…
          </button>
        )}
        <button title="Commands (Ctrl+K)" onClick={() => setPalette({ kind: "command", query: "" })}>
          ⌘ Ctrl+K
        </button>
        <label title="Mark gaps and suspect bars: outliers, broken bars, likely unadjusted splits">
          <input type="checkbox" checked={dataHealth} onChange={(e) => setDataHealth(e.target.checked)} />
          Data health
        </label>
        <label>
          Theme
          <select value={theme} onChange={(e) => setTheme(e.target.value as ThemeName)}>
            <option value="dark">Dark</option>
            <option value="light">Light</option>
          </select>
        </label>
        {(notice ?? message) && (
          <span className="error-text" onClick={() => setNotice(null)}>
            {notice ?? message}
          </span>
        )}
        <span className="spacer" />
        <button title="Settings" onClick={() => setSettingsOpen(true)}>
          Settings
        </button>
        <button onClick={() => setOptionsOpen(true)}>Options</button>
        <button title="Over a hundred more chart types" onClick={() => setPlotsOpen(true)}>Charts</button>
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
      <IndicatorChips catalog={catalog} items={active.indicators} onChange={setIndicators} />
      <main className={watchOpen ? "stage with-watchlist" : screenOpen ? "stage with-screener" : analysesOpen ? "stage with-analyses" : "stage"}>
        <DrawingToolbar state={drawState} catalog={tools} send={sendDrawing} layersOpen={layersOpen} onLayers={() => setLayersOpen((o) => !o)} />
        <div className="grid" style={{ gridTemplateColumns: `repeat(${layout.cols}, 1fr)`, gridTemplateRows: `repeat(${layout.rows}, 1fr)` }}>
          {panels.map((p) => (
            <ChartPanel
              key={p.id}
              id={p.id}
              symbol={p.symbol}
              timeframe={p.timeframe}
              entries={entries}
              look={look}
              host={host}
              backend={backend}
              continuous={continuous}
              indicators={p.indicators}
              active={count > 1 && p.id === active.id}
              view={analysisView?.symbol === p.symbol && p.id === viewPanel.current ? analysisView : null}
              plan={optionPlan?.symbol === p.symbol ? optionPlan.overlay : null}
              tape={tapePanel === p.id}
              onTape={() => setTapePanel(null)}
              onActivate={() => setActiveId(p.id)}
              events={eventsOf(p.id)}
            />
          ))}
        </div>
        {dataOpen && <DataSources start={dataOpen} onClose={() => setDataOpen(null)} onImported={onImported} />}
        {settingsOpen && <SettingsModal theme={theme} onTheme={setTheme} onClose={() => setSettingsOpen(false)} />}
        {plotsOpen && (
          <PlotsWindow
            entries={entries}
            symbol={active.symbol}
            theme={theme}
            given={plotGiven}
            onClose={() => {
              setPlotsOpen(false);
              setPlotGiven(null);
            }}
          />
        )}
        {optionsOpen && (
          <OptionsModal
            onClose={() => setOptionsOpen(false)}
            symbol={active.symbol}
            price={stats?.last}
            entry={activeEntry}
            shown={optionPlan?.symbol === active.symbol}
            onShow={(overlay) => setOptionPlan(overlay && { symbol: active.symbol, overlay })}
          />
        )}
        {analysesOpen && (
          <AnalysesPanel
            entries={entries}
            symbol={active.symbol}
            timeframe={active.timeframe}
            drawKey={drawKeyOf(active.symbol, entries)}
            selected={analysisView ? null : (drawState?.selected ?? null)}
            chart={() => handles.current.get(active.id) ?? null}
            visible={() => views.current.get(active.id) ?? null}
            last={stats?.last}
            view={analysisView}
            onView={setAnalysisView}
            onOpen={openAnalysis}
            style={{ look: { style, scale, volume, theme }, indicators: active.indicators.map((i) => i.spec) }}
            onStyle={(s) => {
              if (s.look.style) setStyle(s.look.style);
              if (s.look.scale) setScale(s.look.scale);
              if (s.look.volume) setVolume(s.look.volume);
              if (s.look.theme) setTheme(s.look.theme);
              setIndicators(s.indicators.map((spec, i) => ({ id: i + 1, spec })));
            }}
            onMessage={setNotice}
            onClose={() => {
              setAnalysisView(null);
              setAnalysesOpen(false);
            }}
          />
        )}
        {watchOpen && <WatchlistPanel entries={entries} current={active.symbol} onPick={setSymbol} onClose={() => setWatchOpen(false)} />}
        {screenOpen && (
          <ScreenerPanel entries={entries} current={active.symbol} onPick={(symbol, tf) => openAnalysis(symbol, tf, null)} onClose={() => setScreenOpen(false)} />
        )}
        {palette?.kind === "symbol" && (
          <Palette
            title="Symbol search"
            placeholder="Symbol or formula"
            items={symbolItems}
            initialQuery={palette.query}
            extra={(q) => formulaRows(q, false)}
            second={{ label: "Compare", can: (id) => !id.startsWith("add:") && comparable(id), run: compareWith }}
            help={formulaHelp}
            onPick={pickSymbol}
            onClose={() => setPalette(null)}
          />
        )}
        {palette?.kind === "compare" && (
          <Palette
            title="Compare"
            placeholder={`Compare ${labelOf(active.symbol)} with a symbol or formula`}
            items={symbolItems.filter((i) => comparable(i.id) && i.id !== active.symbol)}
            initialQuery={palette.query}
            extra={(q) => formulaRows(q, true)}
            help={formulaHelp}
            onPick={compareWith}
            onClose={() => setPalette(null)}
          />
        )}
        {palette?.kind === "command" && (
          <Palette
            title="Commands"
            placeholder="Type a command"
            items={commands}
            onPick={(id) => commands.find((c) => c.id === id)?.run()}
            onClose={() => setPalette(null)}
          />
        )}
        <DrawingProperties state={drawState} catalog={tools} send={sendDrawing} />
        {layersOpen && <LayersPanel state={drawState} send={sendDrawing} onClose={() => setLayersOpen(false)} />}
        {debug && (
          <DebugOverlay
            host={host}
            info={info}
            error={error}
            stats={stats}
            sharedInput={sharedMemoryAvailable()}
            isolated={sharedMemoryAvailable()}
            jank={jank}
          />
        )}
        {!debug && error && <div className="chart-error">Chart failed to start: {error}</div>}
      </main>
    </div>
  );
}
