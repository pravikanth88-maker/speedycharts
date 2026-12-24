// Streaming sources that run next to the engine (in the worker, or on the main thread).
// A source loads history, then streams trades; the engine aggregates the trades into
// bars, updates only the changed tail, and shows the data state (live, replay, stale,
// disconnected) on the chart. Trades are buffered and handed over once per frame, so a
// burst costs one chart update.
import { missedTrades, OrderBook, pastTrades, TradeColumns, type DepthUpdate } from "./flow";
import type { FeedSpec, FlowTape, LiveUpdate } from "./protocol";
import type { ChartEngine } from "./wasm/speedycharts_wasm.js";

export interface FeedHandle {
  /** Hand buffered trades to the engine; called by the loop before each frame. */
  flush(now: number): void;
  stop(): void;
}

export type FeedReport = (r: { error?: string; info?: string }) => void;

/** Trades buffered between frames. */
class TickBuffer extends TradeColumns {
  flush(engine: ChartEngine, now: number) {
    if (!this.length) return;
    const t = this.typed();
    engine.pushTrades(t.time, t.price, t.size, t.buy, now);
    this.clear();
  }
}

export function startFeed(engine: ChartEngine, spec: FeedSpec, report: FeedReport, tape: (t: FlowTape) => void = () => {}): FeedHandle {
  return spec.kind === "binance" ? binance(engine, spec, report, tape) : replay(engine, spec);
}

// ---------------------------------------------------------------------------------
// The host's own live source: it sends finished and forming bars, not trades.

/** Without a quote for this long, the chart says the data is stale. */
const HOST_STALE_MS = 60_000;

export interface HostFeed extends FeedHandle {
  readonly kind: string;
  update(u: LiveUpdate): void;
}

export function hostFeed(engine: ChartEngine, source: string, kind: string): HostFeed {
  engine.startFeed(kind, source, undefined, "always", 0, false, HOST_STALE_MS, performance.now());
  return {
    kind,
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
const WS = "wss://data-stream.binance.vision/stream?streams=";
/** How often the book goes to the chart and the panel. */
const BOOK_MS = 250;
/** Pages of 1000 past orders for the order-flow charts, and for bars made from trades. */
const FLOW_PAGES = 20;
const RULE_PAGES = 40;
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

/** One request, given up after 10 seconds; tried again when the line or the server fails. */
async function get(url: URL): Promise<Response> {
  for (let left = 3; ; left--) {
    try {
      const res = await fetch(url, { signal: AbortSignal.timeout(10_000) });
      if (res.status < 500 || !left) return res;
    } catch (e) {
      if (!left) throw e;
    }
    await new Promise((r) => setTimeout(r, 1000 * (4 - left)));
  }
}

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
  const res = await get(url);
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

function binance(engine: ChartEngine, spec: Extract<FeedSpec, { kind: "binance" }>, report: FeedReport, tape: (t: FlowTape) => void): FeedHandle {
  const symbol = spec.symbol.toUpperCase();
  const interval = spec.interval;
  const step = INTERVAL_MS[interval];
  const buffer = new TickBuffer();
  let stopped = false;
  const flow = !!spec.flow || !!spec.rule;
  const book = new OrderBook();
  let bookAt = 0;
  const recent = new TradeColumns(); // for the panel
  // Trade ids: the first streamed since the last connect, what those held, and the last one.
  let firstId: number | null = null;
  let streamed = new Map<number, number>();
  let lastTrade: { id: number; ms: number } | null = null;
  const gaps: Array<[number, number]> = [];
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

  /** Trades from before the stream began, or from while it was down. */
  const fillFlow = async (since: { id: number; ms: number } | null) => {
    const first = firstId!;
    let t: TradeColumns;
    if (since) {
      const missed = await missedTrades(symbol, since.id, since.ms, first, streamed);
      t = missed.trades;
      if (!missed.complete) {
        gaps.push([t.time[t.length - 1] ?? since.ms, Date.now()]);
        engine.setFlowGaps(Float64Array.from(gaps.flat()));
      }
    } else {
      t = await pastTrades(symbol, spec.rule ? RULE_PAGES : FLOW_PAGES, first, streamed, () => stopped);
      if (!spec.rule && t.length) {
        // Leave out the bar the oldest ones fall into: they are only part of it.
        const whole = Math.ceil(t.time[0]! / step!) * step!;
        const all = t;
        t = new TradeColumns();
        for (let i = 0; i < all.length; i++) if (all.time[i]! >= whole) t.push(all.time[i]!, all.price[i]!, all.size[i]!, all.buy[i]!);
      }
    }
    if (stopped || !t.length) return;
    const c = t.typed();
    engine.pushFlow(c.time, c.price, c.size, c.buy, false);
  };

  const load = async () => {
    if (spec.rule) {
      const none = () => new Float64Array();
      engine.setBars(symbol, `Binance · ${spec.rule.replace(":", " ")} · UTC`, 0, none(), none(), none(), none(), none(), none());
      engine.setFlowRule(spec.rule);
      engine.startFeed("live", "Binance", undefined, "always", 0, false, 5000, performance.now());
      connect();
      return;
    }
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
      `Binance · ${/[dw]$/.test(interval) ? interval.toUpperCase() : interval} · UTC`,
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
    const sock = new WebSocket(`${WS}${symbol.toLowerCase()}@trade${flow ? `/${symbol.toLowerCase()}@depth@100ms` : ""}`);
    ws = sock;
    sock.onopen = () => {
      retry = 0;
      engine.setFeedConnected(true, performance.now());
      if (!spec.rule) backfill().catch((e) => report({ error: String(e) }));
      firstId = null;
      streamed = new Map();
      book.reset();
    };
    sock.onmessage = (ev) => {
      const { stream, data } = JSON.parse(ev.data as string) as { stream: string; data: unknown };
      if (!stream.endsWith("@trade")) {
        book.update(data as DepthUpdate);
        if (!book.ready) book.load(symbol, () => stopped || ws !== sock).catch((e) => report({ error: String(e) }));
        return;
      }
      const m = data as { T: number; p: string; q: string; t: number; m: boolean };
      if (flow) {
        if (firstId === null) {
          firstId = m.t;
          fillFlow(lastTrade).catch((e) => report({ error: String(e) }));
        }
        // Only an order under way at the start can overlap the fetched ones.
        if (streamed.size < 5000) streamed.set(m.t, +m.q);
        lastTrade = { id: m.t, ms: m.T };
        recent.push(m.T, +m.p, +m.q, m.m ? 0 : 1);
      }
      if (repairMs !== null && m.T >= repairMs + step) {
        const bar = repairMs;
        repairMs = null;
        repair(bar).catch(() => {});
      }
      buffer.push(m.T, +m.p, +m.q, m.m ? 0 : 1);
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
    flush: (now) => {
      buffer.flush(engine, now);
      if (!flow || now - bookAt < BOOK_MS) return;
      bookAt = now;
      const b = book.ready ? book.top(500) : null;
      if (b) engine.pushDepth(Date.now(), b.bidPrice, b.bidSize, b.askPrice, b.askSize);
      const cut = (c: Float64Array) => c.slice(0, 100);
      tape({ trades: recent.typed(), book: b && { bidPrice: cut(b.bidPrice), bidSize: cut(b.bidSize), askPrice: cut(b.askPrice), askSize: cut(b.askSize) } });
      recent.clear();
    },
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
        buffer.push(start + (span * i) / count, Math.round(price / tickSize) * tickSize, rand() * 2 * size, rand() < 0.5 ? 0 : 1);
      }
      clock = until;
      buffer.flush(engine, now);
      if (count === 0) engine.feedHeartbeat(now);
    },
    stop: () => engine.stopFeed(),
  };
}
