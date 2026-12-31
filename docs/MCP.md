# SpeedyCharts for AI assistants (MCP)

`speedycharts-mcp` is a [Model Context Protocol](https://modelcontextprotocol.io) server. It lets an AI assistant such as Claude Desktop, Claude Code or any other MCP client work with your charts:

- **Offline tools** read the local store directly. They need no app running and no GPU: list series, read bars, compute indicators, render chart snapshots, and draw any of 105 chart types (bar, pie, treemap, Sankey, heatmap, 3D, efficient frontier and more) as PNG or SVG.
- **Live tools** drive an open SpeedyCharts window: open a chart, show any chart type in the Charts window, add indicators, draw levels, trendlines and other shapes, list or clear drawings, and set the visible range.

It is view-only. SpeedyCharts has no trading, and nothing here can place or change an order anywhere.

## Get it

**Download:** releases from 0.2.1 on include it. From the [newest release](https://github.com/pravikanth88-maker/speedycharts/releases/latest), take the `speedycharts-mcp` file for your system and unpack it into a folder you will keep:

| System | File ends in |
|---|---|
| Windows | `windows-x64.zip` |
| Mac with Apple silicon | `macos-aarch64.tar.gz` |
| Mac with Intel | `macos-x64.tar.gz` |
| Linux | `linux-x64.tar.gz` |

Like the app, it carries no paid Windows or Apple certificate, so your system may warn that the developer is unknown.

**Or build it** from this repository. The program is then `target/release/speedycharts-mcp` (`.exe` on Windows):

```powershell
cargo build -p speedycharts-mcp --release
```

It talks over stdin/stdout, so the assistant starts it for you. You don't run it yourself.

### Which store it reads

| Build | Store |
|---|---|
| Any, with `--store DIR` | `DIR` |
| Any, with `SPEEDYCHARTS_STORE` set | that folder |
| Release | the desktop app's store in your user data folder |
| Debug | `data/store/` in the repository |

A downloaded server is a release build, so it reads what the desktop app has stored. To give a release build the development store, pass `--store <repo>/data/store`.

## Connect an assistant

**Claude Code** (replace the path with yours):

```powershell
claude mcp add speedycharts -- C:\path\to\speedycharts-mcp.exe
```

**Claude Desktop**: add this to `claude_desktop_config.json` (Settings → Developer → Edit config), then restart Claude Desktop:

```json
{
  "mcpServers": {
    "speedycharts": {
      "command": "C:\\path\\to\\speedycharts-mcp.exe"
    }
  }
}
```

Other clients: run the binary as a stdio server. It speaks the MCP protocol versions 2025-11-25, 2025-06-18, 2025-03-26 and 2024-11-05.

## Link the open app (live tools)

The live tools need the app to opt in:

- **Web app:** open it with `?mcp=1`, for example http://localhost:5173/?mcp=1.
- **Either app:** in the command palette (Ctrl+K), choose **AI assistant bridge (MCP): turn on**. The app remembers this setting.

A badge in the toolbar shows **AI waiting** until the server is running and **AI linked** once it is. The assistant's `app_status` tool says whether a window is linked.

How it works: the server listens on `127.0.0.1:8779`. The app long-polls it for a command, runs the command on the active chart, and posts the result back. Commands only flow from the server to the app. The server binds to localhost only and refuses requests from any web origin other than the app's (the dev server, `vite preview` and the desktop webview), so a web page cannot pose as the app. The desktop app's content security policy allows only that one local address. To use another port, start the server with `--bridge-port N` and open the web app with `?mcp=N`; the desktop app is fixed to 8779. `--no-bridge` turns the live tools off.

## Tools

| Tool | Needs the app | What it does |
|---|---|---|
| `list_series` | no | Every stored series: symbol, source, exchange, timeframe, bars, date range |
| `get_bars` | no | OHLCV bars and a summary (last close, change, range high and low, average volume) |
| `list_indicators` | no | Built-in indicators by group, with their parameters and outputs; `search` narrows the list |
| `indicator` | no | An indicator's latest values, computed by the same Rust code the chart uses |
| `formula` | no | A formula's latest values, such as `close / "NIFTY 50"` ([FORMULAS.md](FORMULAS.md)) |
| `find_patterns` | no | The candlestick patterns in a stored series, newest first |
| `snapshot` | no | A candlestick chart as a PNG image, with volume, indicators (overlays and panes) and price levels |
| `list_chart_types` | no | The 105 chart types by group; for one type, what it reads and an example |
| `chart` | no | Any chart type as a PNG or SVG, from data in the request or from stored `symbols` |
| `list_drawing_tools` | no | Drawing tools `draw` accepts, and how many points each needs |
| `app_status` | yes | Whether a window is linked; its symbol, timeframe, indicators, drawings and visible range |
| `open_chart` | yes | Show a symbol, optionally at a timeframe |
| `show_chart` | yes | The same chart in the app's Charts window, where you can point at values, change it and export it |
| `add_indicator`, `remove_indicators` | yes | Change the active chart's indicators |
| `add_formula` | yes | A formula on the active chart: as an indicator, a comparison, or the main series |
| `show_patterns` | yes | Name candlestick patterns on the charts, or stop |
| `draw_level`, `draw_trendline`, `draw` | yes | Place drawings; `draw` takes any fixed-point tool (rectangle, Fibonacci retracement, channel, text, arrows, positions and more) |
| `list_drawings`, `clear_drawings` | yes | Read or remove the active chart's drawings; Ctrl+Z in the app undoes a clear |
| `set_visible_range` | yes | Scroll and zoom to a date range |

**Times** are `YYYY-MM-DD` or `"YYYY-MM-DD HH:MM"` in the exchange's time, or Unix seconds. **Timeframes** are `1m`, `5m`, `15m`, `1h`, `1d`, `1w` and `1M`. A longer timeframe is built from shorter stored bars when needed (for example, 1-hour bars from 1-minute bars in NSE session hours).

## Describing a chart

`chart` and `show_chart` take one flat JSON description. Name the columns, or leave them out to have them guessed:

```json
{
  "type": "stacked bar",
  "title": "Sales",
  "data": [
    { "month": "Jan", "shop": 120, "online": 30 },
    { "month": "Feb", "shop": 90, "online": 65 }
  ],
  "x": "month",
  "y": ["shop", "online"]
}
```

`data` is a list of rows, an object of columns, or `{ "columns": [...], "rows": [...] }`. Instead of `data`, give `symbols` (with `timeframe`, and `from`, `to` or `last`) to use stored prices. `list_chart_types` with a `type` shows that type's columns and options.

## Things to ask

- "What's in my SpeedyCharts store?"
- "Show me RELIANCE daily for the last 6 months with EMA 20, SMA 50 and RSI, and mark 1,300."
- "Compute the 14-day ATR for NIFTY BANK and tell me how it compares with a month ago."
- "Open NIFTY 50 at 15 minutes in my app, add VWAP, and draw yesterday's high and low."
