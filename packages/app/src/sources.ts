// Built-in sources besides local files: synthetic demos and streaming feeds.
import type { FeedSpec } from "@speedycharts/chart";

export const DEMO = "__demo__";
/** A million synthetic bars, to try the level-of-detail path. */
export const DEMO_1M = "__demo_1m__";
/** Ten years of synthetic 1-minute bars in NSE sessions (about 940,000 bars). */
export const DEMO_INTRADAY = "__demo_1min__";

export const DEMOS: Record<string, string> = {
  [DEMO]: "DEMO (synthetic)",
  [DEMO_1M]: "DEMO, 1,000,000 bars",
  [DEMO_INTRADAY]: "DEMO, 10 years of 1-minute bars",
};

/** Streaming sources, by symbol value. */
export const FEEDS: Record<string, { label: string; spec: FeedSpec }> = {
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
