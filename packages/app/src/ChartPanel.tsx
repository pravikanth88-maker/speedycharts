// One chart of a layout: its own engine (worker or main thread), symbol, indicators
// and drawings. The app links panels through the callbacks (crosshair, time range).
import { useEffect, useMemo, useReducer, useRef, useState } from "react";
import {
  createChart,
  type BarData,
  type PlanOverlay,
  type Backend,
  type ChartHandle,
  type ChartLook,
  type DrawingCatalog,
  type DrawingState,
  type FlowTape,
  type FrameStats,
  type HostKind,
  type IndicatorDef,
  type RendererInfo,
} from "@speedycharts/chart";
import { isTauri } from "@tauri-apps/api/core";
import { drawingKey, finerEntry, FLUSH_EVENT, loadDrawings, loadSeries, loadShown, onDrawingsSaved, planTimeframe, recordedFlow, saveDrawings, type DataEntry } from "./data";
import { asRenko, parseRenko } from "./renko";
import { resampleBars } from "./timeframe";
import type { AnalysisView } from "./Analyses";
import { StoryBar } from "./StoryBar";
import { FlowPanel } from "./FlowPanel";
import { flowOn, listRecordings, loadRecording, parseRule } from "./orderflow";
import { profilesOn } from "./Profiles";
import { usePrefs } from "./prefs";
import { ReplayBar } from "./Replay";
import { countUpTo } from "./story";
import { convertDrawings, toShown, toTraded, type Basis } from "./series";
import { ALERTS_EVENT, lineAt, askNotifyPermission, loadAlerts, makeAlert, notify, saveAlerts, triggered, type PriceAlert } from "./alerts";
import { followLive, liveKey, useLiveStatus, type LiveSeed } from "./live";
import { recentBars } from "./liveBars";
import { followFormula, followSymbol, formulaOf, isFormula, nativeFor, symbolsOf, useFormulas } from "./formulas";
import { baseTimeframe } from "./renko";
import { FEEDS, DEMO, DEMO_1M, DEMO_INTRADAY } from "./sources";
import type { ActiveIndicator } from "./Indicators";

/** Sent on `window` with a panel id: start or stop that chart's bar replay. */
export const REPLAY_EVENT = "speedycharts-replay";

export interface PanelEvents {
  onHandle: (h: ChartHandle | null) => void;
  onInfo: (info: RendererInfo | null, error: string | null) => void;
  onCatalog: (c: IndicatorDef[]) => void;
  onTools: (c: DrawingCatalog) => void;
  onStats: (s: FrameStats) => void;
  onMessage: (m: string | null) => void;
  onDrawings: (st: DrawingState) => void;
  onHover: (time: number | null) => void;
  onView: (left: number, right: number) => void;
  /** Show or hide the data-health overlay (app-wide look). */
  onToggleDataHealth: () => void;
  /** Back from an analysis or story to the working drawings. */
  onExitView: () => void;
  /** The bars now shown (null while loading, or for feeds and demos). */
  onData?: (d: ShownData | null) => void;
}

/** What a panel shows, for tools that address it by time (the MCP bridge). */
export interface ShownData {
  symbol: string;
  timeframe: string;
  utcOffsetSecs: number;
  bars: number;
  first: number;
  last: number;
  intraday: boolean;
}

interface Props {
  /** Stable id of this panel, so its own saves don't make it reload. */
  id: string;
  symbol: string;
  /** Timeframe to show ("" = as stored or streamed). */
  timeframe: string;
  entries: DataEntry[];
  look: ChartLook;
  host: HostKind;
  backend: Backend;
  continuous: boolean;
  indicators: ActiveIndicator[];
  active: boolean;
  /** An option plan drawn to the right of the last bar. */
  plan?: PlanOverlay | null;
  /** An analysis to look at instead of the working drawings. */
  view?: AnalysisView | null;
  /** Show the order book and trades beside the chart. */
  tape?: boolean;
  onTape: () => void;
  onActivate: () => void;
  events: PanelEvents;
}

/** Where a symbol's drawings are saved: per instrument, shared by its timeframes. */
export function drawKeyOf(symbol: string, entries: DataEntry[]): string {
  const feed = FEEDS[symbol];
  if (feed) return feed.spec.kind === "binance" ? `binance/${feed.spec.symbol}` : "replay";
  if (isFormula(symbol)) return `formula/${formulaOf(symbol)}`;
  return drawingKey(
    entries.find((e) => e.symbol === symbol),
    `demo/${symbol}`,
  );
}

/** How far back recordings are loaded onto a stored chart. */
const RECORDED_DAYS = 7;
const NO_TRADES = { time: new Float64Array(), price: new Float64Array(), size: new Float64Array(), buy: new Float64Array() };

const DRAWING_CLIP_KEY = "speedycharts.clipboard.drawing";

export function ChartPanel({ id, symbol, timeframe, entries, look, host, backend, continuous, indicators, active, plan, view, tape, onTape, onActivate, events }: Props) {
  const hostRef = useRef<HTMLDivElement>(null);
  const chartRef = useRef<ChartHandle | null>(null);
  // Callbacks change every render; the chart keeps calling the latest ones.
  const ev = useRef(events);
  ev.current = events;
  const tapeFn = useRef<((t: FlowTape) => void) | null>(null);
  const wantsFlow = tape || (!!look.flow && flowOn(look.flow));
  // Only a stream starts over to fetch more.
  const feedFlow = !!FEEDS[symbol] && wantsFlow;
  const lookRef = useRef(look);
  lookRef.current = look;
  // What the chart shows, by indicator id (as JSON), to send only changes.
  const applied = useRef(new Map<number, string>());
  const pendingSave = useRef<{ key: string; json: string; timer: number } | null>(null);
  const loadedKey = useRef<string | null>(null);
  const drawKey = useMemo(() => drawKeyOf(symbol, entries), [symbol, entries]);
  const lastDrawState = useRef<DrawingState | null>(null);
  const [ctxMenu, setCtxMenu] = useState<{ x: number; y: number } | null>(null);
  // Price alerts of this instrument, and the chart's last price they are checked against.
  const [alerts, setAlerts] = useState<PriceAlert[]>(() => loadAlerts(drawKey));
  const alertsRef = useRef(alerts);
  alertsRef.current = alerts;
  const lastPrice = useRef<number | null>(null);
  const drawKeyRef = useRef(drawKey);
  drawKeyRef.current = drawKey;
  // Bumped when the chart is rebuilt, so effects that feed it run again.
  const [chartVersion, setChartVersion] = useStateCounter();
  // The stored Kite series shown, which live prices continue.
  const [liveSeed, setLiveSeed] = useState<LiveSeed | null>(null);
  const liveOn = useLiveStatus().state !== "off";
  const { adjusted, rollMethod, rollDays } = usePrefs();
  // How the shown prices differ from the traded ones; drawings are saved as traded.
  const [basis, setBasis] = useState<Basis>([]);
  const docBasis = useRef<Basis>([]);
  // The stored series on the chart, to load again for a replay.
  const [shownEntry, setShownEntry] = useState<{ entry: DataEntry; resample: string | null; at: number } | null>(null);
  const [replay, setReplay] = useState<{ bars: BarData; start: number } | null>(null);
  const [reload, setReload] = useStateCounter();
  const range = useRef<[number, number] | null>(null);
  // The graphics device can go away (a driver update or reset): the chart is then made anew.
  const [remade, remake] = useStateCounter();
  const losses = useRef<number[]>([]);
  const shownSymbol = useRef(symbol);
  shownSymbol.current = symbol;
  const viewToRestore = useRef<{ symbol: string; range: [number, number] } | null>(null);
  const [story, setStory] = useState<{ bars: BarData; basis: Basis } | null>(null);
  // Reading bars with the keyboard.
  const readAt = useRef<number | null>(null);
  const [spoken, setSpoken] = useState("");

  useEffect(() => {
    const el = hostRef.current;
    if (!el) return;
    ev.current.onInfo(null, null);
    let live = true;
    let retry: number | null = null;
    const recover = (reason: string) => {
      if (retry !== null) return;
      losses.current = losses.current.filter((t) => t > Date.now() - 60_000);
      if (losses.current.length >= 3) {
        retry = -1;
        ev.current.onMessage(`The graphics driver keeps failing (${reason}). Restart SpeedyCharts when it works again.`);
        return;
      }
      losses.current.push(Date.now());
      if (range.current) viewToRestore.current ??= { symbol: shownSymbol.current, range: range.current };
      // The driver needs a moment, and longer if it fails again.
      retry = window.setTimeout(remake, 500 * losses.current.length);
    };
    const chart = createChart(el, {
      host,
      backend,
      continuous,
      look: lookRef.current,
      onStats: (s) => {
        if (!live) return;
        ev.current.onStats(s);
        if (s.deviceLost !== null) recover(s.deviceLost);
        if (s.last !== undefined) checkAlerts(s.last);
      },
      onFeedReport: (r) => live && ev.current.onMessage(r.error ?? r.info ?? null),
      onDrawings: (st) => {
        if (!live) return;
        lastDrawState.current = st;
        ev.current.onDrawings(st);
        scheduleSave(st);
      },
      onDrawingError: (m) => live && ev.current.onMessage(`Drawing: ${m}`),
      onTape: (t) => tapeFn.current?.(t),
      onHover: (t) => live && ev.current.onHover(t),
      onView: (l, r) => {
        if (!live) return;
        range.current = [l, r];
        ev.current.onView(l, r);
      },
    });
    chartRef.current = chart;
    applied.current = new Map();
    setChartVersion();
    ev.current.onHandle(chart);
    chart.ready.then(
      (i) => live && ev.current.onInfo(i, null),
      (e: unknown) => {
        if (!live) return;
        if (losses.current.length) recover(String(e));
        else ev.current.onInfo(null, String(e));
      },
    );
    void chart.indicatorCatalog.then((c) => live && ev.current.onCatalog(c));
    void chart.drawingCatalog.then((c) => live && ev.current.onTools(c));
    return () => {
      live = false;
      if (retry !== null) clearTimeout(retry);
      flushSave();
      chart.destroy();
      chartRef.current = null;
      ev.current.onHandle(null);
    };
    // `continuous` and the look are applied live below, not by rebuilding.
  }, [host, backend, remade]);

  useEffect(() => {
    chartRef.current?.setContinuous(continuous);
  }, [continuous]);

  useEffect(() => {
    // Back to the theme's own colours: setting the theme again restores them.
    chartRef.current?.setLook(look);
  }, [look.style, look.scale, look.volume, look.theme, look.lastBarForming, look.dataHealth, look.barColors, look.profiles, look.flow, look.patterns]);

  // Send indicator changes to the chart.
  useEffect(() => {
    const chart = chartRef.current;
    if (!chart) return;
    const next = new Map(indicators.map((a) => [a.id, JSON.stringify(a.spec)]));
    for (const [iid, json] of next) {
      if (applied.current.get(iid) !== json) chart.setIndicator(iid, JSON.parse(json));
    }
    for (const iid of applied.current.keys()) {
      if (!next.has(iid)) chart.removeIndicator(iid);
    }
    applied.current = next;
  }, [indicators, chartVersion]);

  // Bars of the other symbols its formulas and comparisons read, in its timeframe.
  const formulas = useFormulas(isFormula(symbol) || indicators.some((a) => a.spec.formula));
  const others = JSON.stringify(formulas ? symbolsOf(indicators.map((a) => a.spec)) : []);
  const showing = baseTimeframe(timeframe) || (nativeFor(entries, symbol) ?? "");
  useEffect(() => {
    const chart = chartRef.current;
    const names = JSON.parse(others) as string[];
    if (!chart || !names.length) return;
    if (!showing || parseRule(timeframe)) {
      ev.current.onMessage("Other symbols need a chart with a timeframe: a stored series or a Binance stream");
      return;
    }
    const stops = names.map((name) =>
      followSymbol(entries, name, showing, liveOn, {
        onBars: (b) => chart.setSymbol(name, b),
        onTail: (b) => chart.setSymbol(name, b, true),
        onError: (m) => ev.current.onMessage(m),
      }),
    );
    return () => stops.forEach((stop) => stop());
  }, [others, showing, entries, liveOn, chartVersion, adjusted, rollMethod, rollDays]);

  // Drawings: save after each change once the user pauses; the state names its own key.
  const flushSave = () => {
    const p = pendingSave.current;
    if (!p) return;
    clearTimeout(p.timer);
    pendingSave.current = null;
    saveDrawings(p.key, p.json, id).catch((e: unknown) => ev.current.onMessage(`Could not save drawings: ${String(e)}`));
  };
  const lastRevision = useRef<{ key: string | null; revision: number }>({ key: null, revision: 0 });
  const scheduleSave = (st: DrawingState) => {
    const last = lastRevision.current;
    const changed = st.key !== last.key || st.revision !== last.revision;
    lastRevision.current = { key: st.key, revision: st.revision };
    if (!changed || !st.key || st.revision === 0) return;
    if (pendingSave.current && pendingSave.current.key !== st.key) flushSave();
    if (pendingSave.current) clearTimeout(pendingSave.current.timer);
    pendingSave.current = { key: st.key, json: JSON.stringify(convertDrawings(st.doc, docBasis.current, toTraded)), timer: window.setTimeout(flushSave, 400) };
  };

  const basisRef = useRef(basis);
  basisRef.current = basis;
  const viewRef = useRef(view);
  viewRef.current = view;
  const loadDoc = (chart: ChartHandle, key: string, isCancelled: () => boolean) => {
    const looking = viewRef.current;
    if (looking) {
      // Without a key nothing is saved: the working drawings stay as they are.
      loadedKey.current = null;
      docBasis.current = basisRef.current;
      chart.drawing({ op: "load", doc: JSON.stringify(convertDrawings(looking.doc, basisRef.current, toShown)) });
      return;
    }
    loadDrawings(key).then(
      (doc) => {
        if (isCancelled() || chartRef.current !== chart) return;
        loadedKey.current = key;
        docBasis.current = basisRef.current;
        chart.drawing({ op: "load", doc: doc && basisRef.current.length ? shownDoc(doc, basisRef.current) : doc, key });
      },
      (e: unknown) => !isCancelled() && ev.current.onMessage(`Could not load drawings: ${String(e)}`),
    );
  };

  useEffect(() => {
    const chart = chartRef.current;
    if (!chart || !symbol) return;
    flushSave();
    let cancelled = false;
    loadDoc(chart, drawKey, () => cancelled);
    return () => {
      cancelled = true;
    };
  }, [drawKey, basis, chartVersion, view?.doc]);

  // Another chart saved this instrument's drawings: show them here too.
  useEffect(
    () =>
      onDrawingsSaved((key, from) => {
        const chart = chartRef.current;
        if (!chart || from === id || key !== loadedKey.current) return;
        loadDoc(chart, key, () => false);
      }),
    [id],
  );

  useEffect(() => {
    window.addEventListener("beforeunload", flushSave);
    window.addEventListener(FLUSH_EVENT, flushSave);
    return () => {
      window.removeEventListener("beforeunload", flushSave);
      window.removeEventListener(FLUSH_EVENT, flushSave);
    };
  }, []);

  // A replay story shows the bars from its own start.
  useEffect(() => {
    if (!view?.story) {
      if (story) {
        setStory(null);
        setReload(); // the whole series again
      }
      return;
    }
    if (!shownEntry) return;
    let cancelled = false;
    loadShown(entries, symbol, timeframe).then(
      (s) => !cancelled && setStory({ bars: s.data, basis: s.basis }),
      (e: unknown) => ev.current.onMessage(String(e)),
    );
    return () => {
      cancelled = true;
    };
  }, [view?.story, shownEntry]);

  // Load the symbol.
  useEffect(() => {
    const chart = chartRef.current;
    if (!chart || !symbol) return;
    ev.current.onMessage(null);
    ev.current.onData?.(null);
    setLiveSeed(null);
    setShownEntry(null);
    setReplay(null);
    readAt.current = null;
    setSpoken("");
    chart.setMarks([]);
    const sameBasis = (b: Basis) => setBasis((old) => (JSON.stringify(old) === JSON.stringify(b) ? old : b));
    if (!entries.some((e) => e.symbol === symbol)) sameBasis([]);
    const feed = FEEDS[symbol];
    if (feed) {
      const rule = parseRule(timeframe);
      chart.setFeed(feed.spec.kind === "binance" ? { ...feed.spec, flow: feedFlow, ...(rule ? { rule: timeframe } : timeframe ? { interval: timeframe } : {}) } : feed.spec);
      return;
    }
    if (isFormula(symbol)) {
      if (!formulas) return; // loads soon, and this runs again
      const text = formulaOf(symbol);
      return followFormula(entries, text, showing, liveOn, {
        onBars: (b) => {
          const t = b.time;
          const n = t.length;
          const info: ShownData = {
            symbol,
            timeframe: showing,
            utcOffsetSecs: b.utcOffsetSecs,
            bars: n,
            first: t[0]!,
            last: t[n - 1]!,
            intraday: n > 1 && t[n - 1]! - t[n - 2]! < 86_400,
          };
          chart.setBars(b);
          ev.current.onData?.(info);
        },
        onTail: (bars) => chart.updateLive({ source: "Formula", connected: true, ageMs: 0, bars }),
        onError: (m) => ev.current.onMessage(m),
      });
    }
    if (symbol === DEMO) return chart.setSyntheticBars(5000, 7);
    if (symbol === DEMO_1M) return chart.setSyntheticBars(1_000_000, 7);
    if (symbol === DEMO_INTRADAY) return chart.setSyntheticBars(10 * 250 * 375, 7, true);
    const recorded = entries.find((e) => e.symbol === symbol)?.recording;
    const byTrades = !!recorded && parseRule(timeframe) !== null;
    const plan = planTimeframe(entries, symbol, byTrades ? "" : timeframe);
    if (!plan) {
      ev.current.onMessage(`No data to build ${timeframe} bars for this symbol: fetch finer bars (e.g. 1-minute from Kite).`);
      return;
    }
    const entry = entries.find((e) => e.symbol === plan.symbol);
    if (!entry) return;
    let cancelled = false;
    loadSeries(entry).then(
      ({ data, basis: made, marks }) => {
        if (cancelled || chartRef.current !== chart) return;
        if (byTrades) {
          const none = () => new Float64Array();
          chart.setBars({ ...data, detail: `Recorded · ${timeframe.replace(":", " ")} · UTC`, time: none(), open: none(), high: none(), low: none(), close: none(), volume: none() });
          void recordedFlow(recorded).then((f) => !cancelled && chart.pushFlow({ ...f, rule: timeframe }));
          return;
        }
        const bricks = parseRenko(timeframe) !== null;
        const shown = asRenko(plan.resample ? resampleBars(data, plan.resample, entry.store?.exchange ?? "") : data, timeframe);
        // Read before setBars: it hands the arrays to the worker.
        const t = shown.time;
        const n = t.length;
        const info: ShownData | null = n
          ? {
              symbol,
              timeframe: timeframe || entry.store?.timeframe || "",
              utcOffsetSecs: shown.utcOffsetSecs ?? 0,
              bars: n,
              first: t[0]!,
              last: t[n - 1]!,
              intraday: n > 1 && t[n - 1]! - t[n - 2]! < 86_400,
            }
          : null;
        const seed =
          !bricks && isTauri() && entry.store && liveKey(entry)
            ? { store: entry.store, recent: recentBars(data), timeframe: plan.resample ?? entry.store.timeframe }
            : null;
        chart.setBars(shown);
        if (viewToRestore.current?.symbol === symbol) chart.setViewTimes(...viewToRestore.current.range);
        viewToRestore.current = null;
        setLiveSeed(seed);
        // Replay, footprints and profiles are made from time bars.
        if (!bricks) setShownEntry({ entry, resample: plan.resample, at: Date.now() });
        sameBasis(made);
        chart.setMarks(marks);
        ev.current.onData?.(info);
      },
    ).catch((e: unknown) => {
      if (!cancelled) ev.current.onMessage(e instanceof Error ? e.message : String(e));
    });
    return () => {
      cancelled = true;
    };
  }, [symbol, timeframe, entries, chartVersion, reload, adjusted, rollMethod, rollDays, feedFlow, ...(isFormula(symbol) ? [formulas, showing, liveOn] : [null, null, null])]);

  // An option plan, with room to its right for all of it.
  useEffect(() => {
    const chart = chartRef.current;
    if (!chart || !shownEntry) return;
    chart.setPlan(plan ?? null);
    if (!plan) return;
    const [a, b] = [plan.times[0]!, plan.times[plan.times.length - 1]!];
    chart.setViewTimes(a - (b - a) * 1.6, b + (b - a) * 0.05);
  }, [plan, shownEntry]);

  // Recorded trades and books, up to when the chart opened; live ones follow.
  useEffect(() => {
    const chart = chartRef.current;
    if (!chart || !shownEntry || !wantsFlow || replay || story) return;
    const { entry, at } = shownEntry;
    const key = liveKey(entry);
    let cancelled = false;
    const load = async () => {
      if (entry.recording) return recordedFlow(entry.recording);
      const r = key && (await listRecordings()).find((r) => r.source === "kite" && r.instrument === key);
      return r ? loadRecording("kite", key, at - RECORDED_DAYS * 86_400_000, at) : null;
    };
    load().then(
      (f) => f && !cancelled && chartRef.current === chart && chart.pushFlow(f),
      (e: unknown) => !cancelled && ev.current.onMessage(`Recording: ${String(e)}`),
    );
    return () => {
      cancelled = true;
    };
  }, [shownEntry, wantsFlow, replay !== null, story !== null]);

  // Profiles are more exact from finer bars than the chart's own.
  const profiling = !!look.profiles && profilesOn(look.profiles);
  useEffect(() => {
    const chart = chartRef.current;
    if (!chart || !shownEntry || !profiling || replay || story) return;
    const fine = finerEntry(entries, shownEntry.entry.symbol, shownEntry.resample ?? shownEntry.entry.store?.timeframe ?? "1d");
    if (!fine) return;
    let cancelled = false;
    loadSeries(fine).then(
      ({ data }) => !cancelled && chartRef.current === chart && chart.setProfileBars(data),
      () => {}, // the profile stays on the chart's own bars, and says so
    );
    return () => {
      cancelled = true;
    };
  }, [shownEntry, profiling, entries, replay !== null, story !== null]);

  // Bar replay: the app asks by event, so it needs no handle on the panel.
  const toggleReplay = useRef(() => {});
  toggleReplay.current = () => {
    if (view?.story) return ev.current.onExitView();
    if (replay) return setReload(); // loads the whole series again, which ends the replay
    if (!shownEntry) return ev.current.onMessage(parseRenko(timeframe) ? "Replay needs time bars: choose another style than Renko" : "Replay needs a stored series on the chart");
    const { entry, resample } = shownEntry;
    loadSeries(entry).then(
      ({ data }) => {
        const bars = resample ? resampleBars(data, resample, entry.store?.exchange ?? "") : data;
        const n = bars.time.length;
        if (n < 2) return;
        // Start inside the view the user is looking at, else 100 bars back.
        const v = range.current;
        const t = v ? v[0] + (v[1] - v[0]) * 0.6 : Infinity;
        const at = countUpTo(bars.time, t);
        setReplay({ bars, start: at > 1 && at < n ? at : Math.max(1, n - 100) });
      },
      (e: unknown) => ev.current.onMessage(String(e)),
    );
  };
  useEffect(() => {
    const on = (e: Event) => (e as CustomEvent<string>).detail === id && toggleReplay.current();
    window.addEventListener(REPLAY_EVENT, on);
    return () => window.removeEventListener(REPLAY_EVENT, on);
  }, [id]);

  const readBar = (step: number) => {
    const chart = chartRef.current;
    void chart?.describe(readAt.current, readAt.current === null ? 0 : step).then((b) => {
      if (!b) return;
      readAt.current = b.time;
      chart.setLinkedTime(b.time);
      setSpoken(b.text);
    });
  };

  useEffect(() => {
    const chart = chartRef.current;
    if (!chart || !liveSeed || !liveOn || replay || story) return;
    return followLive(chart, liveSeed, (m) => ev.current.onMessage(m), (book) => tapeFn.current?.({ trades: NO_TRADES, book }));
  }, [liveSeed, liveOn, replay !== null, story !== null]);

  useEffect(() => {
    if (!ctxMenu) return;
    const close = () => setCtxMenu(null);
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") close();
    };
    window.addEventListener("pointerdown", close);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("pointerdown", close);
      window.removeEventListener("keydown", onKey);
    };
  }, [ctxMenu]);

  const ds = lastDrawState.current;
  const sel = ds?.selected ?? null;
  const runDrawing = (cmd: Parameters<ChartHandle["drawing"]>[0]) => {
    chartRef.current?.drawing(cmd);
    setCtxMenu(null);
  };
  const copyJson = (value: unknown, label: string) => {
    void navigator.clipboard?.writeText(JSON.stringify(value, null, 2)).then(
      () => ev.current.onMessage(`Copied ${label} JSON`),
      () => ev.current.onMessage(`Could not copy ${label}`),
    );
    setCtxMenu(null);
  };

  // Alerts follow the instrument shown.
  useEffect(() => {
    setAlerts(loadAlerts(drawKey));
    lastPrice.current = null;
    const on = (e: Event) => (e as CustomEvent<string>).detail === drawKey && setAlerts(loadAlerts(drawKey));
    window.addEventListener(ALERTS_EVENT, on);
    return () => window.removeEventListener(ALERTS_EVENT, on);
  }, [drawKey]);

  function updateAlerts(next: PriceAlert[]) {
    alertsRef.current = next;
    setAlerts(next);
    saveAlerts(drawKeyRef.current, next);
  }

  function checkAlerts(last: number) {
    lastPrice.current = last;
    const lines = alertsRef.current.filter((a) => a.line && !a.fired);
    const chart = chartRef.current;
    if (!lines.length || !chart) return fire(triggered(alertsRef.current, last), last);
    // A line's price now depends on how many bars have passed since its points.
    chart.indexOf([null, ...lines.flatMap((a) => a.line!.map((p) => p.time))]).then(
      ([now, ...at]) => {
        const levels = new Map(lines.map((a, i) => [a.id, lineAt(at[i * 2]!, a.line![0].price, at[i * 2 + 1]!, a.line![1].price, now!)]));
        if (chartRef.current === chart) fire(triggered(alertsRef.current, last, levels), last);
      },
      () => {}, // the chart is gone
    );
  }

  function fire(hits: PriceAlert[], last: number) {
    if (!hits.length) return;
    const now = Date.now();
    const ids = new Set(hits.map((a) => a.id));
    updateAlerts(alertsRef.current.map((a) => (ids.has(a.id) ? { ...a, fired: now } : a)));
    for (const a of hits) {
      const text = a.line ? `${symbol}: price ${a.above ? "rose to" : "fell to"} your ${a.from.replace(/_/g, " ")}, last ${last.toFixed(2)}` : `${symbol}: price ${a.above ? "rose to" : "fell to"} ${a.price.toFixed(2)} (${a.from}), last ${last.toFixed(2)}`;
      ev.current.onMessage(`Alert: ${text}`);
      notify("SpeedyCharts alert", text);
    }
  }

  /** Alert on the selected sloped line, wherever it is by then. */
  const addLineAlert = async () => {
    setCtxMenu(null);
    const chart = chartRef.current;
    const last = lastPrice.current;
    const [a, b] = sel?.points ?? [];
    if (!chart || !sel || !a || !b || last === null) return;
    const [now, i0, i1] = await chart.indexOf([null, a.time, b.time]);
    const level = lineAt(i0!, a.price, i1!, b.price, now!);
    askNotifyPermission();
    updateAlerts([...alertsRef.current, { ...makeAlert(level, last, sel.kind), line: [a, b] }]);
    ev.current.onMessage(`Alert set on the line, now at ${level.toFixed(2)} (last ${last.toFixed(2)})`);
  };

  const addPriceAlert = () => {
    const anchor = sel?.points[0];
    const last = lastPrice.current;
    if (anchor && last !== null) {
      askNotifyPermission();
      updateAlerts([...alertsRef.current, makeAlert(anchor.price, last, sel.kind)]);
      ev.current.onMessage(`Alert set: ${anchor.price >= last ? "rises to" : "falls to"} ${anchor.price.toFixed(2)} (last ${last.toFixed(2)})`);
    } else if (anchor) {
      ev.current.onMessage("No price yet to set an alert against");
    }
    setCtxMenu(null);
  };

  const hasCopiedDrawing = (() => {
    try {
      return Boolean(localStorage.getItem(DRAWING_CLIP_KEY));
    } catch {
      return false;
    }
  })();

  const copyDrawing = () => {
    if (!sel) return;
    try {
      localStorage.setItem(DRAWING_CLIP_KEY, JSON.stringify(sel));
      void navigator.clipboard?.writeText(JSON.stringify(sel, null, 2));
      ev.current.onMessage(`Copied ${sel.kind}`);
    } catch {
      ev.current.onMessage("Could not copy drawing");
    }
    setCtxMenu(null);
  };

  const pasteDrawing = () => {
    const chart = chartRef.current;
    if (!chart || !ds) {
      setCtxMenu(null);
      return;
    }
    try {
      const raw = localStorage.getItem(DRAWING_CLIP_KEY);
      if (!raw) {
        setCtxMenu(null);
        return;
      }
      const clip = JSON.parse(raw) as (typeof ds.doc.drawings)[number];
      // Nudged up 0.2% so the copy is visible beside the original. One undo step
      // on the active layer: the engine gives it a new id and selects it.
      const pts = clip.points.map((pt) => ({ ...pt, price: pt.price * 1.002 }));
      chart.drawing({ op: "paste", drawing: JSON.stringify({ ...clip, points: pts }) });
      ev.current.onMessage(`Pasted ${clip.kind}`);
    } catch {
      ev.current.onMessage("Could not paste drawing");
    }
    setCtxMenu(null);
  };

  return (
    <div
      className={active ? "panel active" : "panel"}
      onPointerDownCapture={onActivate}
      onFocusCapture={onActivate}
      onKeyDownCapture={(e) => {
        if (!e.shiftKey || e.altKey || e.ctrlKey || e.metaKey || (e.key !== "ArrowLeft" && e.key !== "ArrowRight")) return;
        if ((e.target as HTMLElement).tagName === "INPUT") return;
        e.preventDefault();
        e.stopPropagation();
        readBar(e.key === "ArrowLeft" ? -1 : 1);
      }}
      onContextMenu={(e) => {
        e.preventDefault();
        onActivate();
        const rect = e.currentTarget.getBoundingClientRect();
        // Keep the menu inside the panel (about 230 x 420 px at most).
        const x = Math.min(e.clientX - rect.left, rect.width - 236);
        const y = Math.min(e.clientY - rect.top, rect.height - 430);
        setCtxMenu({ x: Math.max(4, x), y: Math.max(4, y) });
      }}
    >
      <div className={tape ? "panel-chart with-flow" : "panel-chart"} ref={hostRef} />
      {tape && chartRef.current && (
        <FlowPanel
          key={`${chartVersion}/${symbol}`}
          chart={chartRef.current}
          listen={(fn) => (tapeFn.current = fn)}
          note={FEEDS[symbol] ? "Waiting for the order book." : "Nothing live: open a Binance stream, or a Kite series with live prices on."}
          onClose={onTape}
        />
      )}
      <div className="sr-only" aria-live="polite">
        {spoken}
      </div>
      {replay && chartRef.current && (
        <ReplayBar key={chartVersion} chart={chartRef.current} bars={replay.bars} start={replay.start} onExit={() => setReload()} />
      )}
      {view && !view.story && (
        <div className="view-banner" onPointerDown={(e) => e.stopPropagation()}>
          <span>{view.label}</span>
          <button onClick={() => ev.current.onExitView()}>Back to my drawings</button>
        </div>
      )}
      {view?.story && story && chartRef.current && (
        <StoryBar
          key={`${chartVersion}/${view.story.analysis.id}/${view.story.at}`}
          chart={chartRef.current}
          bars={story.bars}
          basis={story.basis}
          analysis={view.story.analysis}
          at={view.story.at}
          dark={look.theme !== "light"}
          onExit={() => ev.current.onExitView()}
          onMessage={(m) => ev.current.onMessage(m)}
        />
      )}
      <div className="zoom-controls" aria-label="Chart zoom controls" onPointerDown={(e) => e.stopPropagation()} onContextMenu={(e) => e.stopPropagation()}>
        <button type="button" title="Zoom out (−)" onClick={() => chartRef.current?.zoom(-2)}>
          −
        </button>
        <button type="button" title="Zoom in (+)" onClick={() => chartRef.current?.zoom(2)}>
          +
        </button>
        <button type="button" title="Reset view" onClick={() => chartRef.current?.resetView()}>
          ⟲
        </button>
      </div>
      {ctxMenu && (
        <div
          className="ctx-menu"
          style={{ left: Math.max(4, ctxMenu.x), top: Math.max(4, ctxMenu.y) }}
          onPointerDown={(e) => e.stopPropagation()}
        >
          {sel && (
            <>
              <div className="ctx-title">Selected drawing</div>
              <button onClick={copyDrawing}>Copy drawing</button>
              {(() => {
                // The effective style, as the properties bar shows it.
                const line = sel.params?.line && sel.params.line !== "solid" ? sel.params.line : sel.dashed ? "dashed" : "solid";
                const next = line === "solid" ? "dashed" : "solid";
                return (
                  <button onClick={() => runDrawing({ op: "style", dashed: false, params: { ...sel.params, line: next } })}>
                    {next === "solid" ? "Solid line" : "Dashed line"}
                  </button>
                );
              })()}
              <button onClick={() => copyJson(sel, "drawing")}>Copy drawing JSON</button>
              <button onClick={addPriceAlert}>Add alert at anchor price</button>
              {["trendline", "ray", "extended_line", "info_line", "trend_angle"].includes(sel.kind) && (
                <button title="Follows the line as it moves on, also past its end" onClick={() => void addLineAlert()}>
                  Add alert on this line
                </button>
              )}
              <button className="danger" onClick={() => runDrawing({ op: "delete" })}>
                Delete drawing
              </button>
              <div className="ctx-sep" />
            </>
          )}
          <button onClick={() => runDrawing({ op: "tool", tool: "cursor" })}>Cursor mode</button>
          <button disabled={!hasCopiedDrawing} onClick={pasteDrawing}>
            Paste drawing
          </button>
          <button disabled={!ds?.canUndo} onClick={() => runDrawing({ op: "undo" })}>
            Undo
          </button>
          <button disabled={!ds?.canRedo} onClick={() => runDrawing({ op: "redo" })}>
            Redo
          </button>
          {alerts.length > 0 && (
            <button
              onClick={() => {
                updateAlerts([]);
                ev.current.onMessage("Alerts cleared");
                setCtxMenu(null);
              }}
            >
              Clear alerts ({alerts.filter((a) => !a.fired).length} armed, {alerts.filter((a) => a.fired).length} fired)
            </button>
          )}
          <div className="ctx-sep" />
          <button
            onClick={() => {
              toggleReplay.current();
              setCtxMenu(null);
            }}
          >
            {replay ? "End bar replay" : "Bar replay from here"}
          </button>
          <button onClick={() => copyJson(ds?.doc ?? { version: 1, layers: [], drawings: [] }, "drawings")}>
            Copy all drawings JSON
          </button>
          <button onClick={() => runDrawing({ op: "tool", tool: "horizontal_line" })}>Add horizontal line</button>
          <button onClick={() => runDrawing({ op: "tool", tool: "trendline" })}>Add trendline</button>
          <button
            onClick={() => {
              ev.current.onToggleDataHealth();
              setCtxMenu(null);
            }}
          >
            Toggle data health overlay
          </button>
        </div>
      )}
    </div>
  );
}

/** Saved drawings (traded prices) as they belong on the prices shown. */
function shownDoc(json: string, basis: Basis): string {
  try {
    return JSON.stringify(convertDrawings(JSON.parse(json), basis, toShown));
  } catch {
    return json; // the chart reports a damaged document
  }
}

function useStateCounter(): [number, () => void] {
  return useReducer((n: number) => n + 1, 0);
}
