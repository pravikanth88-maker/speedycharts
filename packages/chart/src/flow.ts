// Order flow from Binance's public data: every trade with its side, trades missed or made
// before the chart opened (aggregate trades over REST), and a synchronised order book.
import type { FlowTape, FlowTrades } from "./protocol";

const REST = "https://data-api.binance.vision/api/v3";
const PAGE = 1000;

/** Trades as parallel columns; `buy` is 1 when the buyer took the offer. */
export class TradeColumns {
  time: number[] = [];
  price: number[] = [];
  size: number[] = [];
  buy: number[] = [];

  push(time: number, price: number, size: number, buy: number) {
    this.time.push(time);
    this.price.push(price);
    this.size.push(size);
    this.buy.push(buy);
  }

  get length() {
    return this.time.length;
  }

  typed(): FlowTrades {
    return { time: Float64Array.from(this.time), price: Float64Array.from(this.price), size: Float64Array.from(this.size), buy: Float64Array.from(this.buy) };
  }

  clear() {
    this.time.length = this.price.length = this.size.length = this.buy.length = 0;
  }
}

/** One aggregate trade: trades of one order at one price, ids `f` to `l`. */
export interface AggTrade {
  a: number;
  p: string;
  q: string;
  f: number;
  l: number;
  T: number;
  /** The buyer was waiting in the book: the seller started the trade. */
  m: boolean;
}

async function aggTrades(symbol: string, q: Record<string, number>): Promise<AggTrade[]> {
  const url = new URL(`${REST}/aggTrades`);
  url.searchParams.set("symbol", symbol);
  url.searchParams.set("limit", String(PAGE));
  for (const [k, v] of Object.entries(q)) url.searchParams.set(k, String(v));
  const res = await fetch(url);
  if (!res.ok) throw new Error(`Binance trades: HTTP ${res.status}`);
  return (await res.json()) as AggTrade[];
}

/** The part of `list` that streamed trades do not hold already. */
export function withoutStreamed(list: AggTrade[], firstId: number, streamed: ReadonlyMap<number, number>): TradeColumns {
  const out = new TradeColumns();
  for (const t of list) {
    if (t.f >= firstId) continue;
    let size = +t.q;
    // The aggregate that was under way when the stream began.
    for (let id = Math.max(firstId, t.f); id <= t.l; id++) size -= streamed.get(id) ?? 0;
    if (size > 1e-12) out.push(t.T, +t.p, size, t.m ? 0 : 1);
  }
  return out;
}

/** The newest `pages` × 1000 aggregate trades before the streamed ones. */
export async function pastTrades(symbol: string, pages: number, firstId: number, streamed: ReadonlyMap<number, number>, cancelled: () => boolean): Promise<TradeColumns> {
  const newest = await aggTrades(symbol, {});
  if (!newest.length) return new TradeColumns();
  const first = newest[0]!.a;
  const starts: number[] = [];
  for (let i = 1; i < pages && first - i * PAGE > 0; i++) starts.push(first - i * PAGE);
  const got: AggTrade[][] = [newest];
  // A few at a time, well inside the public limits.
  while (starts.length && !cancelled()) got.push(...(await Promise.all(starts.splice(0, 5).map((fromId) => aggTrades(symbol, { fromId })))));
  return withoutStreamed(got.flat().sort((a, b) => a.a - b.a), firstId, streamed);
}

/**
 * Trades made while the stream was down: after trade `lastId` (at `lastMs`) and before
 * the first new one. `complete` is false when there were too many to fetch.
 */
export async function missedTrades(symbol: string, lastId: number, lastMs: number, firstId: number, streamed: ReadonlyMap<number, number>, maxPages = 30): Promise<{ trades: TradeColumns; complete: boolean }> {
  const all: AggTrade[] = [];
  let page = await aggTrades(symbol, { startTime: lastMs });
  let complete = true;
  for (let n = 1; page.length; n++) {
    all.push(...page.filter((t) => t.l > lastId));
    const end = page[page.length - 1]!;
    if (end.l >= firstId || page.length < PAGE) break;
    if (n >= maxPages) {
      complete = false;
      break;
    }
    page = await aggTrades(symbol, { fromId: end.a + 1 });
  }
  return { trades: withoutStreamed(all, firstId, streamed), complete };
}

export interface DepthUpdate {
  /** First and last update id in this message. */
  U: number;
  u: number;
  b: Array<[string, string]>;
  a: Array<[string, string]>;
}

/** A local copy of the order book, kept by Binance's documented procedure. */
export class OrderBook {
  private bids = new Map<number, number>();
  private asks = new Map<number, number>();
  private last = 0;
  private waiting: DepthUpdate[] = [];
  private loading = false;
  ready = false;

  /** Take in an update. False: updates were missed and the book starts over. */
  update(m: DepthUpdate): boolean {
    if (!this.ready) {
      this.waiting.push(m);
      if (this.waiting.length > 2000) this.waiting.shift();
      return true;
    }
    if (m.u <= this.last) return true;
    if (m.U > this.last + 1) {
      this.reset();
      this.waiting.push(m);
      return false;
    }
    this.put(m);
    return true;
  }

  private put(m: DepthUpdate) {
    for (const [side, rows] of [
      [this.bids, m.b],
      [this.asks, m.a],
    ] as const) {
      for (const [p, q] of rows) {
        if (+q === 0) side.delete(+p);
        else side.set(+p, +q);
      }
    }
    this.last = m.u;
  }

  reset() {
    this.ready = false;
    this.waiting = [];
    this.bids.clear();
    this.asks.clear();
  }

  /** Start from a snapshot, then apply the updates that came meanwhile. */
  snapshot(s: { lastUpdateId: number; bids: Array<[string, string]>; asks: Array<[string, string]> }): boolean {
    const waiting = this.waiting.filter((m) => m.u > s.lastUpdateId);
    // The first one must follow on the snapshot, else the snapshot is too old.
    if (waiting[0] && waiting[0].U > s.lastUpdateId + 1) return false;
    this.bids = new Map(s.bids.map(([p, q]) => [+p, +q]));
    this.asks = new Map(s.asks.map(([p, q]) => [+p, +q]));
    this.last = s.lastUpdateId;
    this.ready = true;
    this.waiting = [];
    for (const m of waiting) if (!this.update(m)) return false;
    return true;
  }

  async load(symbol: string, cancelled: () => boolean): Promise<void> {
    if (this.loading) return;
    this.loading = true;
    try {
      for (let i = 0; i < 5 && !this.ready && !cancelled(); i++) {
        const res = await fetch(`${REST}/depth?symbol=${symbol}&limit=1000`);
        if (!res.ok) throw new Error(`Binance order book: HTTP ${res.status}`);
        if (!this.snapshot(await res.json())) await new Promise((r) => setTimeout(r, 500));
      }
    } finally {
      this.loading = false;
    }
  }

  /** The best `n` levels of each side. */
  top(n: number): FlowTape["book"] {
    const side = (m: Map<number, number>, up: boolean) => {
      const p = Float64Array.from(m.keys()).sort();
      const price = up ? p.slice(0, n) : p.slice(-n).reverse();
      return { price, size: price.map((x) => m.get(x)!) };
    };
    const [b, a] = [side(this.bids, false), side(this.asks, true)];
    return { bidPrice: b.price, bidSize: b.size, askPrice: a.price, askSize: a.size };
  }
}
