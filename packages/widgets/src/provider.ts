// Where widgets get their data. SpeedyCharts runs no data service: a page points its
// widgets at its own server (`data-src`, docs/WIDGETS.md), registers a provider in
// JavaScript, or uses a public source whose terms allow showing its data (Binance).

/** How current the data is. Every widget says so. */
export type DataState = "live" | "delayed" | "eod";

export interface Quote {
  symbol: string;
  /** Shown instead of the symbol where there is room. */
  name?: string;
  last: number;
  /** What the change is measured from: the previous close, or the price 24 hours ago. */
  prevClose?: number;
  basis?: "day" | "24h";
  open?: number;
  high?: number;
  low?: number;
  volume?: number;
  /** Size of its heatmap tile, e.g. market value or index weight. */
  weight?: number;
  currency?: string;
  /** UTC seconds. */
  time: number;
  state: DataState;
  source: string;
}

export interface BarSeries {
  /** UTC seconds, ascending. */
  time: ArrayLike<number>;
  open: ArrayLike<number>;
  high: ArrayLike<number>;
  low: ArrayLike<number>;
  close: ArrayLike<number>;
  volume?: ArrayLike<number>;
  utcOffsetSecs?: number;
  state: DataState;
  source: string;
}

export interface BarRequest {
  symbol: string;
  /** "1m", "5m", "1h", "1d", "1w"… */
  interval: string;
  /** UTC seconds. */
  from: number;
  to: number;
}

export interface Bar {
  time: number;
  open: number;
  high: number;
  low: number;
  close: number;
  volume: number;
}

export type Unsubscribe = () => void;

export interface DataProvider {
  getQuotes(symbols: string[]): Promise<Quote[]>;
  getBars(req: BarRequest): Promise<BarSeries>;
  /** Without it, quotes are asked for again every 15 seconds. */
  subscribeQuotes?(symbols: string[], onQuote: (q: Quote) => void): Unsubscribe;
  subscribeBars?(symbol: string, interval: string, onBar: (b: Bar) => void, onState: (connected: boolean) => void): Unsubscribe;
}

const registered = new Map<string, DataProvider>();

/** Make a provider available to widgets as `data-src="provider:<name>"`. */
export function registerProvider(name: string, provider: DataProvider) {
  registered.set(name, provider);
}

const finite = (v: unknown): number | undefined => {
  const n = typeof v === "string" && v.trim() ? Number(v) : v;
  return typeof n === "number" && Number.isFinite(n) ? n : undefined;
};
const text = (v: unknown): string | undefined => (typeof v === "string" && v ? v.slice(0, 120) : undefined);
const stateOf = (v: unknown): DataState => (v === "live" || v === "delayed" ? v : "eod");

/** A quote from a server's JSON, or null when it can't be one. */
export function parseQuote(v: unknown, source: string): Quote | null {
  if (!v || typeof v !== "object") return null;
  const q = v as Record<string, unknown>;
  const [symbol, last, time] = [text(q.symbol), finite(q.last), finite(q.time)];
  if (!symbol || last === undefined || time === undefined) return null;
  const out: Quote = { symbol, last, time, state: stateOf(q.state), source: text(q.source) ?? source, basis: q.basis === "24h" ? "24h" : "day" };
  for (const k of ["prevClose", "open", "high", "low", "volume", "weight"] as const) {
    const n = finite(q[k]);
    if (n !== undefined) out[k] = n;
  }
  for (const k of ["name", "currency"] as const) {
    const s = text(q[k]);
    if (s) out[k] = s;
  }
  return out;
}

export function parseBars(v: unknown, source: string): BarSeries {
  const b = (v ?? {}) as Record<string, unknown>;
  const cols = ["time", "open", "high", "low", "close"].map((k) => b[k]);
  if (!cols.every((c) => Array.isArray(c) && c.length === (b.time as unknown[]).length)) throw new Error("the server's bars are not in the expected form");
  const [time, open, high, low, close] = cols as number[][];
  const volume = Array.isArray(b.volume) && b.volume.length === time!.length ? (b.volume as number[]) : undefined;
  return { time: time!, open: open!, high: high!, low: low!, close: close!, volume, utcOffsetSecs: finite(b.utcOffsetSecs) ?? 0, state: stateOf(b.state), source: text(b.source) ?? source };
}

/** A WebSocket that comes back by itself. `open` runs at each connection. */
function keepOpen(url: string, open: (ws: WebSocket) => void, onData: (v: unknown) => void, onState: (up: boolean) => void = () => {}): Unsubscribe {
  let ws: WebSocket | null = null;
  let tries = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let stopped = false;
  const connect = () => {
    ws = new WebSocket(url);
    ws.onopen = () => {
      tries = 0;
      open(ws!);
      onState(true);
    };
    ws.onmessage = (e) => {
      let v: unknown;
      try {
        v = JSON.parse(e.data as string);
      } catch {
        return; // not JSON: not for us
      }
      onData(v);
    };
    ws.onclose = () => {
      if (stopped) return;
      onState(false);
      timer = setTimeout(connect, Math.min(30_000, 1000 * 2 ** tries++));
    };
  };
  connect();
  return () => {
    stopped = true;
    clearTimeout(timer);
    ws?.close();
  };
}

/** The `data-src` convention: a REST address, and a WebSocket beside it if it says so. */
export class RestProvider implements DataProvider {
  private base: string;
  private host: string;
  /** Set once an answer says the server streams. */
  private streams = false;

  constructor(src: string) {
    const u = new URL(src, location.href);
    if (u.protocol !== "https:" && u.protocol !== "http:") throw new Error(`data-src must be a web address, not ${u.protocol}`);
    this.base = u.href.replace(/\/+$/, "");
    this.host = u.hostname;
  }

  private async get(path: string, q: Record<string, string>): Promise<Record<string, unknown>> {
    const res = await fetch(`${this.base}/${path}?${new URLSearchParams(q)}`);
    if (!res.ok) throw new Error(`${this.host}: HTTP ${res.status}`);
    const v = (await res.json()) as Record<string, unknown>;
    this.streams ||= v.stream === true;
    return v;
  }

  async getQuotes(symbols: string[]) {
    const { quotes } = await this.get("quotes", { symbols: symbols.join(",") });
    return (Array.isArray(quotes) ? quotes : []).flatMap((q) => parseQuote(q, this.host) ?? []);
  }

  async getBars(r: BarRequest) {
    return parseBars(await this.get("bars", { symbol: r.symbol, interval: r.interval, from: String(Math.floor(r.from)), to: String(Math.ceil(r.to)) }), this.host);
  }

  private open(ask: object, onData: (v: Record<string, unknown>) => void, onState?: (up: boolean) => void): Unsubscribe {
    return keepOpen(
      `${this.base.replace(/^http/, "ws")}/stream`,
      (ws) => ws.send(JSON.stringify(ask)),
      (v) => {
        if (v && typeof v === "object") onData(v as Record<string, unknown>);
      },
      onState,
    );
  }

  get subscribeQuotes() {
    if (!this.streams) return undefined;
    return (symbols: string[], onQuote: (q: Quote) => void) =>
      this.open({ op: "quotes", symbols }, (v) => {
        const q = v.type === "quote" ? parseQuote(v, this.host) : null;
        if (q) onQuote(q);
      });
  }

  get subscribeBars() {
    if (!this.streams) return undefined;
    return (symbol: string, interval: string, onBar: (b: Bar) => void, onState: (up: boolean) => void) =>
      this.open(
        { op: "bars", symbol, interval },
        (v) => {
          if (v.type !== "bar" || v.symbol !== symbol || v.interval !== interval) return;
          const [time, open, high, low, close] = [v.time, v.open, v.high, v.low, v.close].map(finite);
          if ([time, open, high, low, close].some((x) => x === undefined)) return;
          onBar({ time: time!, open: open!, high: high!, low: low!, close: close!, volume: finite(v.volume) ?? 0 });
        },
        onState,
      );
  }
}

const BINANCE = "https://data-api.binance.vision/api/v3";
const BINANCE_WS = "wss://data-stream.binance.vision/stream?streams=";
const plain = (symbol: string) => symbol.replace(/^BINANCE:/, "");

/** Binance's public spot market data. Symbols are "BINANCE:BTCUSDT". */
export const binance: DataProvider = {
  async getQuotes(symbols) {
    const res = await fetch(`${BINANCE}/ticker/24hr?symbols=${encodeURIComponent(JSON.stringify(symbols.map(plain)))}`);
    if (!res.ok) throw new Error(`Binance: HTTP ${res.status}`);
    return ((await res.json()) as Array<Record<string, string | number>>).map((q) => ({
      symbol: `BINANCE:${q.symbol}`,
      name: String(q.symbol),
      last: Number(q.lastPrice),
      prevClose: Number(q.openPrice),
      basis: "24h" as const,
      open: Number(q.openPrice),
      high: Number(q.highPrice),
      low: Number(q.lowPrice),
      volume: Number(q.volume),
      weight: Number(q.quoteVolume),
      time: Number(q.closeTime) / 1000,
      state: "live" as const,
      source: "Binance",
    }));
  },

  subscribeQuotes(symbols, onQuote) {
    const streams = symbols.map((s) => `${plain(s).toLowerCase()}@miniTicker`).join("/");
    return keepOpen(BINANCE_WS + streams, () => {}, (v) => {
      const d = (v as { data?: Record<string, string | number> } | null)?.data;
      if (!d?.s) return;
      onQuote({
        symbol: `BINANCE:${d.s}`,
        name: String(d.s),
        last: Number(d.c),
        prevClose: Number(d.o),
        basis: "24h",
        open: Number(d.o),
        high: Number(d.h),
        low: Number(d.l),
        volume: Number(d.v),
        weight: Number(d.q),
        time: Number(d.E) / 1000,
        state: "live",
        source: "Binance",
      });
    });
  },

  async getBars({ symbol, interval, from, to }) {
    const rows: Array<Array<string | number>> = [];
    let start = Math.floor(from * 1000);
    // A thousand at a time, five thousand at most.
    for (let page = 0; page < 5; page++) {
      const q = new URLSearchParams({ symbol: plain(symbol), interval, startTime: String(start), endTime: String(Math.ceil(to * 1000)), limit: "1000" });
      const res = await fetch(`${BINANCE}/klines?${q}`);
      if (!res.ok) throw new Error(`Binance: HTTP ${res.status}`);
      const part = (await res.json()) as typeof rows;
      rows.push(...part);
      if (part.length < 1000) break;
      start = Number(part[part.length - 1]![0]) + 1;
    }
    const col = (i: number) => rows.map((r) => Number(r[i]));
    return { time: col(0).map((t) => t / 1000), open: col(1), high: col(2), low: col(3), close: col(4), volume: col(5), utcOffsetSecs: 0, state: "live", source: "Binance" };
  },

  subscribeBars(symbol, interval, onBar, onState) {
    return keepOpen(
      `${BINANCE_WS}${plain(symbol).toLowerCase()}@kline_${interval}`,
      () => {},
      (v) => {
        const k = (v as { data?: { k?: Record<string, string | number> } } | null)?.data?.k;
        if (k) onBar({ time: Number(k.t) / 1000, open: Number(k.o), high: Number(k.h), low: Number(k.l), close: Number(k.c), volume: Number(k.v) });
      },
      onState,
    );
  },
};

const bySrc = new Map<string, DataProvider>();

/** The provider of a symbol for a widget with this `data-src`. */
export function providerFor(symbol: string, src: string | null): DataProvider {
  if (symbol.startsWith("BINANCE:")) return binance;
  if (!src) throw new Error(`${symbol} needs a data-src`);
  if (src.startsWith("provider:")) {
    const p = registered.get(src.slice(9));
    if (!p) throw new Error(`no provider named ${src.slice(9)}`);
    return p;
  }
  let p = bySrc.get(src);
  if (!p) bySrc.set(src, (p = new RestProvider(src)));
  return p;
}

const POLL_MS = 15_000;
type Listener = { quote: (q: Quote) => void; error: (e: string) => void };

/** One provider's quotes for the whole page: each symbol is asked for once. */
class Hub {
  private listeners = new Map<string, Set<Listener>>();
  private last = new Map<string, Quote>();
  private stop: Unsubscribe | null = null;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private run = 0;
  private provider: DataProvider;

  constructor(provider: DataProvider) {
    this.provider = provider;
  }

  add(symbols: string[], l: Listener): Unsubscribe {
    for (const s of symbols) {
      let set = this.listeners.get(s);
      if (!set) {
        this.listeners.set(s, (set = new Set()));
        this.restart();
      }
      set.add(l);
      const q = this.last.get(s);
      if (q) l.quote(q);
    }
    return () => {
      for (const s of symbols) {
        const set = this.listeners.get(s);
        set?.delete(l);
        if (set && !set.size) {
          this.listeners.delete(s);
          this.last.delete(s);
          this.restart();
        }
      }
    };
  }

  private emit = (q: Quote) => {
    const old = this.last.get(q.symbol);
    // A stream may send only what changes.
    const full = old ? { ...old, ...q } : q;
    this.last.set(q.symbol, full);
    for (const l of [...(this.listeners.get(q.symbol) ?? [])]) l.quote(full);
  };

  /** Widgets come and go in groups: settle first. */
  private restart() {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => void this.start(), 50);
  }

  private async start() {
    const mine = ++this.run;
    this.stop?.();
    this.stop = null;
    const symbols = [...this.listeners.keys()];
    if (!symbols.length) return;
    try {
      const list = await this.provider.getQuotes(symbols);
      if (mine !== this.run) return;
      list.forEach(this.emit);
      const got = new Set(list.map((q) => q.symbol));
      for (const s of symbols) if (!got.has(s)) for (const l of this.listeners.get(s) ?? []) l.error(`no data for ${s}`);
      if (list.length && list.every((q) => q.state === "eod")) return; // nothing newer until tomorrow
      if (this.provider.subscribeQuotes) {
        this.stop = this.provider.subscribeQuotes(symbols, this.emit);
        return;
      }
    } catch (e) {
      if (mine !== this.run) return;
      const why = e instanceof Error ? e.message : String(e);
      for (const set of this.listeners.values()) for (const l of set) l.error(why);
    }
    this.poll();
  }

  private poll() {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => (document.hidden ? this.poll() : void this.start()), POLL_MS);
  }
}

const hubs = new Map<DataProvider, Hub>();

/** Follow quotes of symbols, whatever their sources. */
export function watchQuotes(symbols: string[], src: string | null, l: Listener): Unsubscribe {
  const groups = new Map<DataProvider, string[]>();
  for (const s of new Set(symbols)) {
    try {
      const p = providerFor(s, src);
      groups.set(p, [...(groups.get(p) ?? []), s]);
    } catch (e) {
      l.error((e as Error).message);
    }
  }
  const off = [...groups].map(([p, list]) => {
    let hub = hubs.get(p);
    if (!hub) hubs.set(p, (hub = new Hub(p)));
    return hub.add(list, l);
  });
  return () => off.forEach((f) => f());
}
