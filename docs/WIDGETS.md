# Web widgets

`@speedycharts/widgets` puts market data on any website: one script, then HTML tags. No account, no tracking, and no data service: you choose where the prices come from.

```html
<script type="module" src="https://cdn.jsdelivr.net/npm/@speedycharts/widgets/dist/widgets.js"></script>

<fc-ticker-tape symbols="BINANCE:BTCUSDT,BINANCE:ETHUSDT"></fc-ticker-tape>
<fc-chart symbol="BINANCE:BTCUSDT" interval="1h" indicators="ema:20,rsi:14"></fc-chart>
```

The package is not on npm yet. Until it is, build it (`pnpm build:wasm`, then `pnpm build:packages`) and serve the files of `packages/widgets/dist` from your own site; keep them together in one folder.

To see all of them, and a page that writes the code for you:

```sh
node examples/widgets/server.mjs
```

Then open http://localhost:8787 and http://localhost:8787/builder.html.

## The widgets

| Tag | Shows | Attributes |
|---|---|---|
| `fc-ticker` | Prices in a row | `symbols` |
| `fc-ticker-tape` | Prices running by; still when the visitor asked for less motion | `symbols` |
| `fc-mini-chart` | A small price line with its change | `symbol`, `range` |
| `fc-overview` | Price, change, a price line and the day's figures | `symbol`, `range` |
| `fc-market-table` | A table, sorted by clicking a heading | `symbols` |
| `fc-heatmap` | Tiles sized by weight and coloured by change | `symbols` |
| `fc-chart` | The full SpeedyCharts chart | `symbol`, `interval`, `chart-style`, `indicators`, `analysis`, `title-text` |

All of them take `data-src` and `theme` (`light`, `dark`, or as the visitor's device when left out). Changing an attribute updates the widget.

- `range`: `1D`, `1W`, `1M`, `3M`, `6M`, `1Y`, `5Y`.
- `interval`: a number and `s`, `m`, `h`, `d`, `w` or `M` (month), as far as the data source has it.
- `chart-style`: `candles`, `hollow`, `ohlc`, `heikin-ashi`, `line`, `area`, `baseline`.
- `indicators`: kinds with optional parameters, separated by commas: `ema:20,macd:12:26:9`.
- `analysis`: the address of an [`.fcanalysis` file](formats/); its newest drawings are shown, locked.

The change of a mini chart is over its range. The other widgets show the change since the previous close, or over 24 hours for Binance.

Put text between the tags: it is shown until there is data, and to visitors without scripts.

### Look

Size and place a widget with CSS like any other block. Colours and font are CSS custom properties, on the widget or anything around it:

```css
fc-overview {
  --fc-bg: #fffdf7; --fc-text: #222; --fc-muted: #666; --fc-border: #ddd;
  --fc-up-color: #1a7f37; --fc-down-color: #b42318; --fc-font: Georgia, serif;
}
```

`fc-chart` draws with its theme's own colours. Rising and falling are also marked with ▲ and ▼ or a sign, never by colour alone.

## Your own data

Every widget says where its data comes from and whether it is live, delayed or from the end of the day. Check that your data licence allows showing prices to the public: most brokers' and exchanges' do not without an agreement.

### A server: `data-src`

`data-src="https://example.com/api"` makes the widgets ask that address. [`examples/widgets/server.mjs`](../examples/widgets/server.mjs) is a complete server in one file without dependencies.

`GET {data-src}/quotes?symbols=A,B`

```json
{
  "stream": true,
  "quotes": [{
    "symbol": "A", "name": "Alpha Ltd", "last": 101.5, "prevClose": 100, "open": 100.2, "high": 102, "low": 99.8,
    "volume": 125000, "weight": 3.2, "currency": "INR", "time": 1798000000, "state": "delayed", "source": "Example Exchange"
  }]
}
```

`symbol`, `last` and `time` (UTC seconds) are required. `state` is `live`, `delayed` or `eod`; anything else counts as `eod`. `weight` sizes heatmap tiles. `basis: "24h"` says that `prevClose` is the price 24 hours ago.

`GET {data-src}/bars?symbol=A&interval=1d&from=1700000000&to=1798000000`

```json
{
  "stream": true, "state": "delayed", "source": "Example Exchange", "utcOffsetSecs": 19800,
  "time": [1797900000], "open": [100.2], "high": [102], "low": [99.8], "close": [101.5], "volume": [125000]
}
```

Columns of equal length, oldest first. `volume` and `utcOffsetSecs` may be left out.

If answers carry `"stream": true`, the widgets open a WebSocket at `{data-src}/stream` and send one request on it:

| Request | Messages back |
|---|---|
| `{"op":"quotes","symbols":["A","B"]}` | `{"type":"quote", …}` with the fields of a quote; `symbol`, `last` and `time` at least |
| `{"op":"bars","symbol":"A","interval":"1m"}` | `{"type":"bar","symbol":"A","interval":"1m","time":…,"open":…,"high":…,"low":…,"close":…,"volume":…}`: the newest bar, each time it changes |

Without a stream, quotes are asked for again every 15 seconds, and not at all while the page is hidden or once everything is `eod`. All widgets of a page share one request per source.

If the server is on another origin, it must allow the page's (`Access-Control-Allow-Origin`). Anyone can read what a public page can read, so never put a broker's API key or token in a page; keep it on the server.

### JavaScript: a provider

```js
import { registerProvider } from "@speedycharts/widgets";

registerProvider("mine", {
  async getQuotes(symbols) { /* → Quote[] */ },
  async getBars({ symbol, interval, from, to }) { /* → BarSeries */ },
  subscribeQuotes(symbols, onQuote) { /* optional */ return () => {}; },
  subscribeBars(symbol, interval, onBar, onState) { /* optional */ return () => {}; },
});
```

Then use `data-src="provider:mine"`. Register it before the widgets are on the page, or set `data-src` afterwards. The types are exported.

### Binance

Symbols that start with `BINANCE:` come straight from Binance's public market data; they need no `data-src`.

## Security policy, headers, limits

**No special headers are needed.** With cross-origin isolation the chart takes its input through shared memory; without it, through messages.

**Content-Security-Policy.** For a page with a strict policy and the files on your own origin:

```
script-src 'self' 'wasm-unsafe-eval'; worker-src 'self'; connect-src 'self' https://your-data.example wss://your-data.example
```

- `'wasm-unsafe-eval'` is needed for `fc-chart` only.
- `worker-src 'self' blob:` if the files come from another origin (a CDN), with that origin in `script-src` and `connect-src` too.
- If workers are forbidden, the chart runs on the page itself.
- No `'unsafe-inline'` is needed: styles are constructed style sheets.
- For Binance, add `https://data-api.binance.vision wss://data-stream.binance.vision` to `connect-src`.

**Many charts.** The charts of a page share one worker and one GPU device, and stop drawing off screen. Browsers limit how many WebGL contexts a page may have (about 16), so where WebGPU is missing, use `fc-mini-chart` for long lists.

**Size.** The light widgets are one file of at most 15 KB (gzip) and never load the chart engine. `fc-chart` loads it when a chart comes near the visible part of the page. CI checks the budgets (`pnpm check:size`).

**Server rendering.** The package can be imported without a DOM; the tags come to life in the browser.
