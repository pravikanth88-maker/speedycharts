// Bars of a Binance symbol for formulas and comparisons: public market data, no key. The
// chart's own symbol comes through the chart package's feed, trade by trade.
import type { BarColumns } from "@speedycharts/chart";
import type { Following } from "./formulas";
import { tfSeconds, tfText } from "./timeframe";

const REST = "https://data-api.binance.vision/api/v3/klines";
const WS = "wss://data-stream.binance.vision/ws/";
const PAGE = 1000;
/** As many bars as a live chart loads. */
const PAGES = 10;

type Row = [number, string, string, string, string, string, ...unknown[]];

function columns(rows: Row[]): BarColumns {
  const col = (i: number, k = 1) => Float64Array.from(rows, (r) => Number(r[i]) * k);
  return { time: col(0, 0.001), open: col(1), high: col(2), low: col(3), close: col(4), volume: col(5) };
}

async function page(symbol: string, tf: string, endMs: number | null, limit = PAGE): Promise<Row[]> {
  const url = new URL(REST);
  url.search = new URLSearchParams({ symbol, interval: tf, limit: String(limit), ...(endMs ? { endTime: String(endMs) } : {}) }).toString();
  const res = await fetch(url, { signal: AbortSignal.timeout(10_000) });
  if (res.status === 400) throw new Error(`Binance has no ${symbol}`);
  if (!res.ok) throw new Error(`Binance history: HTTP ${res.status}`);
  return (await res.json()) as Row[];
}

export function followBinance(symbol: string, tf: string, to: Following): () => void {
  let stopped = false;
  let ws: WebSocket | null = null;
  let retry = 0;
  let timer: ReturnType<typeof setTimeout> | null = null;
  let loaded = false;

  const load = async () => {
    const rows = await page(symbol, tf, null);
    const step = (tfSeconds(tf) ?? 60) * 1000;
    const first = rows[0]?.[0];
    if (first !== undefined && rows.length === PAGE) {
      // Trading never stops there, so where each earlier page ends is known.
      const older = await Promise.all(Array.from({ length: PAGES - 1 }, (_, i) => page(symbol, tf, first - 1 - i * PAGE * step)));
      const seen = new Map<number, Row>();
      for (const r of [...older.reverse().flat(), ...rows]) seen.set(r[0], r);
      return [...seen.values()].sort((a, b) => a[0] - b[0]);
    }
    return rows;
  };
  const connect = () => {
    if (stopped) return;
    const sock = new WebSocket(`${WS}${symbol.toLowerCase()}@kline_${tf}`);
    ws = sock;
    sock.onopen = () => {
      // What was missed before the stream began.
      page(symbol, tf, null).then(
        (rows) => {
          retry = 0;
          if (!stopped && ws === sock) to.onTail(columns(rows));
        },
        () => {},
      );
    };
    sock.onmessage = (ev) => {
      const { k } = JSON.parse(ev.data as string) as { k?: { t: number; o: string; h: string; l: string; c: string; v: string } };
      if (k && !stopped) to.onTail(columns([[k.t, k.o, k.h, k.l, k.c, k.v]]));
    };
    sock.onclose = () => {
      if (stopped || ws !== sock) return;
      timer = setTimeout(connect, Math.min(30_000, 1000 * 2 ** retry++));
    };
  };
  const begin = () =>
    load().then(
      (rows) => {
        if (stopped) return;
        if (!rows.length) return to.onError(`Binance has no bars of ${symbol}`);
        loaded = true;
        to.onBars({ symbol, detail: `Binance · ${tfText(tf)} · UTC`, utcOffsetSecs: 0, ...columns(rows) });
        connect();
      },
      (e: unknown) => {
        if (stopped || loaded) return;
        const text = e instanceof Error ? e.message : String(e);
        to.onError(text);
        if (!text.startsWith("Binance has no")) timer = setTimeout(() => void begin(), 15_000);
      },
    );
  void begin();
  return () => {
    stopped = true;
    if (timer) clearTimeout(timer);
    ws?.close();
  };
}
