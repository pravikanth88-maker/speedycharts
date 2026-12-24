// Live Kite prices (desktop app): one connection in the shell, shared by every chart and
// the watchlist. Market data only.
//
// A chart of a stored Kite series first catches up with Kite's own candles (they are saved
// to the store too), then follows the quotes. Kite's candles are fetched again a few
// seconds into the next minute and every five minutes, because quotes are snapshots.
import type { BarData, ChartHandle, FlowBook } from "@speedycharts/chart";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import { decodeBars, type Columns, type DataEntry, type StoreSeries } from "./data";
import { LiveBars, type Quote } from "./liveBars";
import { recordingNow } from "./orderflow";
import { normTf, tfSeconds } from "./timeframe";

export type LiveState =
  | "off"
  /** Nothing on screen has live prices. */
  | "idle"
  /** Kite needs today's login. */
  | "login"
  | "connecting"
  | "connected"
  | "down";

export interface LiveStatus {
  state: LiveState;
  text: string;
}

type LiveEvent = { type: "quotes"; quotes: Array<Quote & { key: string }> } | { type: "status"; connected: boolean; text: string };

const KEY = "speedycharts.live";
const quotes = new Map<string, Quote>();
const watchers = new Map<string, Set<(q: Quote) => void>>();
const statusWatchers = new Set<(s: LiveStatus) => void>();
let on = remembered();
let status: LiveStatus = { state: on ? "idle" : "off", text: "" };
let listening = false;
let timer: ReturnType<typeof setTimeout> | null = null;
let run = 0;

function remembered(): boolean {
  try {
    return localStorage.getItem(KEY) !== "0";
  } catch {
    return true;
  }
}

function setStatus(state: LiveState, text = "") {
  if (status.state === state && status.text === text) return;
  status = { state, text };
  for (const fn of [...statusWatchers]) fn(status);
}

/** What an entry's live prices are called ("NSE:RELIANCE"), or null: it has none. */
export function liveKey(entry: DataEntry | undefined): string | null {
  const s = entry?.store;
  return s && !entry?.contracts && s.source === "kite" && s.exchange ? `${s.exchange}:${s.instrument}` : null;
}

export function setLive(enabled: boolean) {
  on = enabled;
  try {
    localStorage.setItem(KEY, enabled ? "1" : "0");
  } catch {
    // Not remembered; still applies now.
  }
  syncLive();
}

/** Tell the shell which instruments are on screen. Also after a Kite login or logout. */
export function syncLive() {
  if (!isTauri()) return;
  if (timer) clearTimeout(timer);
  // Several charts change at once: send one list.
  timer = setTimeout(() => void sync(), 100);
}

async function sync() {
  timer = null;
  const mine = ++run;
  try {
    // What is being recorded streams even when it is not on screen.
    const keys = on ? [...new Set([...watchers.keys(), ...(await recordingNow()).kite])] : [];
    if (mine !== run) return;
    if (!listening) {
      listening = true;
      await listen<LiveEvent>("kite-live", (e) => onEvent(e.payload));
    }
    if (!keys.length) {
      setStatus(on ? "idle" : "off");
      await invoke("kite_live_set", { keys });
      return;
    }
    const k = await invoke<{ logged_in: boolean }>("kite_status");
    if (mine !== run) return;
    if (!k.logged_in) return setStatus("login", "Log in to Kite for live prices");
    if (status.state !== "connected") setStatus("connecting", "Connecting to Kite");
    await invoke("kite_live_set", { keys });
  } catch (e) {
    if (mine === run) setStatus("down", String(e));
  }
}

function onEvent(e: LiveEvent) {
  if (e.type === "quotes") {
    if (on) setStatus("connected");
    for (const q of e.quotes) {
      quotes.set(q.key, q);
      for (const fn of [...(watchers.get(q.key) ?? [])]) fn(q);
    }
  } else if (on) {
    setStatus(e.connected ? "connected" : "down", e.text);
  }
}

/** Follow an instrument's quotes; the newest known one comes at once. */
function watchQuotes(key: string, fn: (q: Quote) => void): () => void {
  let set = watchers.get(key);
  if (!set) {
    watchers.set(key, (set = new Set()));
    syncLive();
  }
  set.add(fn);
  const q = quotes.get(key);
  if (q) fn(q);
  return () => {
    set.delete(fn);
    if (set.size || watchers.get(key) !== set) return;
    watchers.delete(key);
    quotes.delete(key);
    syncLive();
  };
}

/** Called when a recording breaks off or fails. */
export function onFlowError(fn: (m: string) => void): () => void {
  if (!isTauri()) return () => {};
  const off = listen<string>("flow-error", (e) => fn(e.payload));
  return () => void off.then((f) => f());
}

function watchStatus(fn: (s: LiveStatus) => void): () => void {
  statusWatchers.add(fn);
  return () => void statusWatchers.delete(fn);
}

export function useLiveStatus(): LiveStatus {
  const [s, setS] = useState(status);
  useEffect(() => {
    setS(status);
    return watchStatus(setS);
  }, []);
  return s;
}

/** The live quote of a watchlist row; null while there is none. */
export function useQuote(key: string | null): Quote | null {
  const [q, setQ] = useState<Quote | null>(null);
  const { state } = useLiveStatus();
  const wanted = isTauri() && state !== "off" ? key : null;
  useEffect(() => {
    setQ(null);
    return wanted ? watchQuotes(wanted, setQ) : undefined;
  }, [wanted]);
  return q;
}

// Two charts of one series share a request.
const fetching = new Map<string, Promise<Columns>>();
function catchUp(s: StoreSeries): Promise<Columns> {
  const id = `${s.exchange}:${s.instrument}:${s.timeframe}`;
  let p = fetching.get(id);
  if (!p) {
    p = invoke<ArrayBuffer>("kite_catch_up", { exchange: s.exchange, symbol: s.instrument, timeframe: s.timeframe })
      .then(decodeBars)
      .finally(() => fetching.delete(id));
    fetching.set(id, p);
  }
  return p;
}

/** A stored series on a chart, as live prices need it. */
export interface LiveSeed {
  store: StoreSeries;
  /** The end of the stored series (`recentBars`). */
  recent: BarData;
  /** The timeframe shown. */
  timeframe: string;
}

const REFRESH_MS = 5 * 60_000;

/** The book in a quote, or null (an index has none). */
function bookOf(q: Quote): FlowBook | null {
  const [bids, asks] = [q.bids, q.asks].map((l) => (l ?? []).filter(([p]) => p > 0));
  if (!bids!.length && !asks!.length) return null;
  const col = (l: Array<[number, number]>, c: 0 | 1) => Float64Array.from(l, (x) => x[c]);
  return { bidPrice: col(bids!, 0), bidSize: col(bids!, 1), askPrice: col(asks!, 0), askSize: col(asks!, 1) };
}

/** Keep a chart of a stored Kite series live. Returns the stop function. */
export function followLive(chart: Pick<ChartHandle, "ready" | "updateLive" | "pushFlow">, seed: LiveSeed, onMessage: (m: string) => void, onBook: (b: FlowBook) => void = () => {}): () => void {
  const { store } = seed;
  const bars = new LiveBars(seed.recent, normTf(seed.timeframe), store.exchange);
  let stopped = false;
  let caughtUp = false;
  let connected = false;
  let newest: Quote | null = null;
  /** When the newest quote was current, on this computer's clock. */
  let currentAt = 0;
  /** Quotes changed bars since Kite's candles were last fetched. */
  let changed = false;
  let next: ReturnType<typeof setTimeout> | null = null;

  const send = (b: Columns | null) => {
    const at = currentAt || bars.lastTime * 1000;
    chart.updateLive({ source: "Kite", connected, ageMs: Math.max(0, Date.now() - at), ...(b ? { bars: b } : {}) });
  };

  const follow = (q: Quote) => {
    const b = bars.quote(q);
    if (b) changed = true;
    send(b);
    if (!q.time || !q.volume) return; // an index has no trades of its own
    const book = bookOf(q);
    const time = q.time * 1000;
    chart.pushFlow({
      snapshots: [{ time, last: q.last, volume: q.volume, bid: book?.bidPrice[0] ?? null, ask: book?.askPrice[0] ?? null }],
      ...(book ? { books: [{ time, ...book }] } : {}),
    });
    if (book) onBook(book);
  };

  const refresh = async () => {
    changed = false;
    if (next) clearTimeout(next);
    next = null;
    try {
      const tail = await catchUp(store);
      if (stopped) return;
      const b = bars.merge(tail);
      if (b) send(b);
    } catch (e) {
      // Not listed today (an expired contract): it stays a plain stored chart.
      if (!stopped && !/^Kite has no /.test(String(e))) onMessage(`Kite: ${String(e)}`);
    }
    if (stopped) return;
    if (!caughtUp) {
      caughtUp = true;
      if (newest) follow(newest);
      // The bar forming now misses what was traded before the first quote.
      schedule(60_000 - (Date.now() % 60_000) + 5_000);
    } else schedule(REFRESH_MS);
  };
  const schedule = (ms: number) => {
    // Daily candles need no repair: the quote carries the day's own figures.
    if ((tfSeconds(store.timeframe) ?? 0) >= 86_400) return;
    if (next) clearTimeout(next);
    next = setTimeout(() => {
      // Nothing to repair while the market is closed or the line is down.
      if (connected && changed) void refresh();
      else schedule(60_000);
    }, ms);
  };

  const offQuotes = watchQuotes(`${store.exchange}:${store.instrument}`, (q) => {
    // A first snapshot can be hours old. Once the exchange's clock moves on, quotes are
    // current, whatever this computer's clock says.
    currentAt = newest && q.time > newest.time ? Date.now() : q.time ? Math.min(Date.now(), Math.max(currentAt, q.time * 1000)) : Date.now();
    newest = q;
    connected = true;
    if (caughtUp) follow(q);
  });
  const offStatus = watchStatus((s) => {
    if (s.state === "connected") {
      // Back after a drop: fetch what was missed.
      if (!connected && caughtUp) {
        newest = null;
        void refresh();
      }
      return;
    }
    if (!connected) return;
    connected = false;
    if (caughtUp) send(null);
  });
  // Without a login there is nothing to catch up from; `syncLive` reports that.
  const begin = () => {
    offBegin();
    void chart.ready.then(() => {
      if (!stopped) void refresh();
    });
  };
  const offBegin = watchStatus((s) => s.state === "connected" && begin());
  if (status.state === "connected") begin();

  return () => {
    stopped = true;
    if (next) clearTimeout(next);
    offQuotes();
    offStatus();
    offBegin();
    chart.updateLive(null);
  };
}
