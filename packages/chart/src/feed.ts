// Streaming sources that run next to the engine (in the worker, or on the main thread).
// A source loads history, then streams trades; the engine aggregates the trades into
// bars, updates only the changed tail, and shows the data state (live, replay, stale,
// disconnected) on the chart. Trades are buffered and handed over once per frame, so a
// burst costs one chart update.
import type { FeedSpec, LiveUpdate } from "./protocol";
import type { ChartEngine } from "./wasm/speedycharts_wasm.js";

export interface FeedHandle {
  /** Hand buffered trades to the engine; called by the loop before each frame. */
  flush(now: number): void;
  stop(): void;
}

export type FeedReport = (r: { error?: string; info?: string }) => void;

/** Trades buffered between frames, as parallel columns. */
class TickBuffer {
  private t: number[] = [];
  private p: number[] = [];
  private s: number[] = [];

  push(time: number, price: number, size: number) {
    this.t.push(time);
    this.p.push(price);
    this.s.push(size);
  }

  flush(engine: ChartEngine, now: number) {
    if (this.t.length === 0) return;
    engine.pushTicks(new Float64Array(this.t), new Float64Array(this.p), new Float64Array(this.s), now);
    this.t.length = 0;
    this.p.length = 0;
    this.s.length = 0;
  }
}

export function startFeed(engine: ChartEngine, spec: FeedSpec, report: FeedReport): FeedHandle {
  return spec.kind === "binance" ? binance(engine, spec, report) : replay(engine, spec);
}

// ---------------------------------------------------------------------------------
// The host's own live source: it sends finished and forming bars, not trades.

/** Without a quote for this long, the chart says the data is stale. */
const HOST_STALE_MS = 60_000;

export interface HostFeed extends FeedHandle {
  update(u: LiveUpdate): void;
}

export function hostFeed(engine: ChartEngine, source: string): HostFeed {
  engine.startFeed("live", source, undefined, "always", 0, false, HOST_STALE_MS, performance.now());
  return {
    update: (u) => {
      if (u.bars && u.bars.time.length > 0) {
        const b = u.bars;
        engine.updateBars(b.time, b.open, b.high, b.low, b.close, b.volume);
      }
      // The data's own age, so yesterday's last quote never counts as live.
      const at = performance.now() - Math.max(0, u.ageMs);
      engine.setFeedConnected(u.connected, at);
      if (u.connected) engine.feedHeartbeat(at);
    },
    flush: () => {},
    stop: () => engine.stopFeed(),
  };
}

// ---------------------------------------------------------------------------------
// Binance public market data (no key). History from the REST klines endpoint, live
// trades from the trade stream. Both are Binance's market-data-only hosts.

const REST = "https://data-api.binance.vision/api/v3/klines";
const WS = "wss://data-stream.binance.vision/ws";
const PAGE = 1000;

const INTERVAL_MS: Record<string, number> = {
  "1s": 1_000,
  "1m": 60_000,
  "3m": 180_000,
  "5m": 300_000,
  "15m": 900_000,
  "30m": 1_800_000,
  "1h": 3_600_000,
  "4h": 14_400_000,
  "1d": 86_400_000,
  "1w": 604_800_000,
};

interface Columns {
  time: number[];
  open: number[];
  high: number[];
  low: number[];
  close: number[];
  volume: number[];
}

const emptyColumns = (): Columns => ({ time: [], open: [], high: [], low: [], close: [], volume: [] });

/** Klines from `startMs` (or ending before `endMs`), closed ones only. */
async function klines(
  symbol: string,
  interval: string,
  q: { startMs?: number; endMs?: number; limit?: number },
): Promise<Columns> {
  const url = new URL(REST);
  url.searchParams.set("symbol", symbol);
  url.searchParams.set("interval", interval);
  url.searchParams.set("limit", String(q.limit ?? PAGE));
  if (q.startMs !== undefined) url.searchParams.set("startTime", String(q.startMs));
  if (q.endMs !== undefined) url.searchParams.set("endTime", String(q.endMs));
  const res = await fetch(url);
  if (!res.ok) throw new Error(`Binance history: HTTP ${res.status}`);
  const rows = (await res.json()) as Array<[number, string, string, string, string, string, number]>;
  const out = emptyColumns();
  const now = Date.now();
  for (const r of rows) {
    // Leave out the bar still forming: the trade stream builds it, so no trade counts twice.
    if (r[6] >= now) continue;
    out.time.push(r[0] / 1000);
    out.open.push(+r[1]);
    out.high.push(+r[2]);
    out.low.push(+r[3]);
    out.close.push(+r[4]);
    out.volume.push(+r[5]);
  }
  return out;
}

function prepend(a: Columns, b: Columns): Columns {
  return {
    time: [...b.time, ...a.time],
    open: [...b.open, ...a.open],
    high: [...b.high, ...a.high],
    low: [...b.low, ...a.low],
    close: [...b.close, ...a.close],
    volume: [...b.volume, ...a.volume],
  };
}

function updateBars(engine: ChartEngine, c: Columns) {
  if (c.time.length === 0) return;
  engine.updateBars(
    new Float64Array(c.time),
    new Float64Array(c.open),
    new Float64Array(c.high),
    new Float64Array(c.low),
    new Float64Array(c.close),
    new Float64Array(c.volume),
  );
}

function binance(engine: ChartEngine, spec: Extract<FeedSpec, { kind: "binance" }>, report: FeedReport): FeedHandle {
  const symbol = spec.symbol.toUpperCase();
  const interval = spec.interval;
  const step = INTERVAL_MS[interval];
  const buffer = new TickBuffer();
  let stopped = false;
  let ws: WebSocket | null = null;
  let retry = 0;
  let retryTimer: ReturnType<typeof setTimeout> | null = null;
  let lastBarMs = 0; // open time of the newest closed bar loaded over REST
  // The first bar built after a (re)connect misses the trades before it: once it has
  // closed, fetch it over REST and put the exchange's bar in its place.
  let repairMs: number | null = null;

  if (!step) {
    report({ error: `Binance: unsupported interval ${interval}` });
    return { flush: () => {}, stop: () => {} };
  }

  const load = async () => {
    const want = Math.max(PAGE, spec.historyBars ?? 5000);
    let all = emptyColumns();
    let endMs: number | undefined;
    while (all.time.length < want) {
      const page = await klines(symbol, interval, { endMs, limit: PAGE });
      if (page.time.length === 0) break;
      all = prepend(all, page);
      endMs = page.time[0]! * 1000 - 1;
      if (page.time.length < PAGE - 1) break;
    }
    if (stopped) return;
    if (all.time.length === 0) throw new Error(`Binance: no history for ${symbol}`);
    engine.setBars(
      symbol,
      `Binance · ${interval.toUpperCase()} · UTC`,
      0,
      new Float64Array(all.time),
      new Float64Array(all.open),
      new Float64Array(all.high),
      new Float64Array(all.low),
      new Float64Array(all.close),
      new Float64Array(all.volume),
    );
    lastBarMs = all.time[all.time.length - 1]! * 1000;
    engine.startFeed("live", "Binance", interval, "always", 0, true, 5000, performance.now());
    connect();
  };

  /** Bars missed while disconnected (closed ones; the stream builds the rest). */
  const backfill = async () => {
    const since = lastBarMs;
    let c = await klines(symbol, interval, { startMs: since });
    while (c.time.length > 0 && !stopped) {
      updateBars(engine, c);
      lastBarMs = c.time[c.time.length - 1]! * 1000;
      if (c.time.length < PAGE - 1) break;
      c = await klines(symbol, interval, { startMs: lastBarMs + step });
    }
    repairMs = lastBarMs + step;
  };

  const repair = async (barMs: number) => {
    const c = await klines(symbol, interval, { startMs: barMs, limit: 1 });
    if (!stopped && c.time[0] === barMs / 1000) updateBars(engine, c);
  };

  const connect = () => {
    if (stopped) return;
    const sock = new WebSocket(`${WS}/${symbol.toLowerCase()}@trade`);
    ws = sock;
    sock.onopen = () => {
      retry = 0;
      engine.setFeedConnected(true, performance.now());
      backfill().catch((e) => report({ error: String(e) }));
    };
    sock.onmessage = (ev) => {
      const m = JSON.parse(ev.data as string) as { T: number; p: string; q: string };
      if (repairMs !== null && m.T >= repairMs + step) {
        const bar = repairMs;
        repairMs = null;
        repair(bar).catch(() => {});
      }
      buffer.push(m.T, +m.p, +m.q);
    };
    sock.onclose = () => {
      if (ws !== sock) return;
      ws = null;
      engine.setFeedConnected(false, performance.now());
      if (stopped) return;
      // Back off: 1 s, 2 s, 4 s … up to 30 s.
      const delay = Math.min(30_000, 1000 * 2 ** retry++);
      report({ info: `Binance stream closed; reconnecting in ${delay / 1000} s` });
      retryTimer = setTimeout(connect, delay);
    };
  };

  load().catch((e) => report({ error: String(e) }));

  return {
    flush: (now) => buffer.flush(engine, now),
    stop: () => {
      stopped = true;
      if (retryTimer) clearTimeout(retryTimer);
      const s = ws;
      ws = null;
      s?.close();
      engine.stopFeed();
    },
  };
}

// ---------------------------------------------------------------------------------
// Replay: synthetic trades at a fixed rate on the wall clock, after a synthetic
// history of 1-second bars. For soak and stress tests of the streaming path.

/** Small, fast, seeded PRNG (mulberry32). */
function rng(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function replay(engine: ChartEngine, spec: Extract<FeedSpec, { kind: "replay" }>): FeedHandle {
  const rand = rng(spec.seed ?? 7);
  const rate = Math.max(1, spec.ticksPerSecond);
  const n = Math.max(1, spec.historyBars ?? 20_000);
  let price = spec.startPrice ?? 100;
  const tickSize = 0.01;
  // History: one bar per second ending just before now.
  const nowSec = Math.floor(Date.now() / 1000);
  const c = {
    time: new Float64Array(n),
    open: new Float64Array(n),
    high: new Float64Array(n),
    low: new Float64Array(n),
    close: new Float64Array(n),
    volume: new Float64Array(n),
  };
  for (let i = 0; i < n; i++) {
    const o = price;
    let h = o;
    let l = o;
    for (let k = 0; k < 4; k++) {
      price = Math.max(tickSize, price + (rand() - 0.5) * price * 0.0008);
      h = Math.max(h, price);
      l = Math.min(l, price);
    }
    c.time[i] = nowSec - n + i;
    c.open[i] = o;
    c.high[i] = h;
    c.low[i] = l;
    c.close[i] = price;
    c.volume[i] = 1 + rand() * 20;
  }
  engine.setBars("REPLAY", `Synthetic · 1S · ${rate.toLocaleString("en")} trades/s`, 0, c.time, c.open, c.high, c.low, c.close, c.volume);
  engine.startFeed("replay", "Synthetic", "1s", "always", 0, true, 2000, performance.now());
  engine.setFeedConnected(true, performance.now());

  const buffer = new TickBuffer();
  let clock = Date.now(); // replay time already generated up to, ms
  // Per-trade moves and sizes scaled so a second of trades looks like a history bar
  // (about 0.05% range and 20 units of volume), whatever the rate.
  const move = 0.0016 / Math.sqrt(rate);
  const size = 20 / rate;
  return {
    flush: (now) => {
      const until = Date.now();
      // Trades evenly spread over the elapsed time (at most one second's worth, so a
      // background tab does not come back to a flood).
      const span = Math.min(1000, until - clock);
      const count = Math.round((rate * span) / 1000);
      const start = until - span;
      for (let i = 0; i < count; i++) {
        price = Math.max(tickSize, price + (rand() - 0.5) * price * move);
        buffer.push(start + (span * i) / count, Math.round(price / tickSize) * tickSize, rand() * 2 * size);
      }
      clock = until;
      buffer.flush(engine, now);
      if (count === 0) engine.feedHeartbeat(now);
    },
    stop: () => engine.stopFeed(),
  };
}
