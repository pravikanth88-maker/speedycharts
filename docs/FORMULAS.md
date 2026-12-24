# Formulas and comparisons

Type a formula where you would type a symbol. It can be charted by itself, drawn over the chart, or given its own pane.

| Type this | To get |
|---|---|
| `TCS / INFY` | the ratio of two stocks, as a chart |
| `"NIFTY BANK" / "NIFTY 50"` | names with spaces go in quotes |
| `ema(9) - ema(21); 0` | a difference, with a line at zero |
| `rsi(close, 14)` | an indicator by its id |
| `correlation(change(close), change("NIFTY 50"), 60)` | how closely this chart moves with the index |
| `BINANCE:SOLUSDT` | any Binance spot pair, live |

## In the app

- **Symbol search** (click the symbol or start typing): Enter charts the symbol or formula; Shift+Enter compares it with the chart. Help for the function you are typing shows below, and a mistake is pointed at.
- **Compare** draws other symbols over the chart. The first one switches a linear scale to percent. Choose the scale at the top:
  - **Percent**: each series' change since the left edge of the view.
  - **Indexed to 100**: the same, starting at 100.
  - **Linear** or **Log**: the actual prices.
- In the settings of a compared series, **Scale** can give it a scale of its own, fitted to the chart's height.
- **Indicators** searches all built-in indicators by name.

## Syntax

- Prices: `open high low close volume` (or `o h l c v`), `hl2 hlc3 ohlc4`, and `tr` (true range).
- `x[3]`: the value three bars ago.
- `+ - * / % ^`, `< <= > >= == !=`, `and or not`. A test gives 1 or 0.
- `;` separates statements. `name = …` keeps a value for later; every other statement is drawn, up to 12.
- Another symbol: `TCS`, `NSE:TCS`, `"NIFTY 50"`, and `TCS.high` and so on. Only its name means its close.
- Built-in indicators by id: `atr(14)`, `macd(12, 26, 9)`. The ids are in the [technical report](TECHNICAL_REPORT.md#19-reference-lists).
- Candlestick patterns by TA-Lib's names: `cdlhammer`, `cdlengulfing`. Above 0 is bullish, below 0 bearish.
- `recur(start, next)`: `next` may use `prev`, its own value one bar ago. `recur(close, prev + 0.1 * (close - prev))` is an average.

## Functions

With only a number of bars, `sma`, `ema`, `change` and the like read the close (`highest` the high, `lowest` the low).

| Function | What it gives |
|---|---|
| `sma(x, n)` | Simple average of the last n values |
| `ema(x, n)` | Exponential average |
| `rma(x, n)` | Wilder's average, as in RSI and ATR |
| `wma(x, n)` | Weighted average, newest heaviest |
| `alma(x, n, offset, sigma)` | Arnaud Legoux average |
| `sum(x, n)` | Sum of the last n values |
| `highest(x, n)` | Highest of the last n values |
| `lowest(x, n)` | Lowest of the last n values |
| `sincehigh(x, n)` | Bars since the highest of the last n |
| `sincelow(x, n)` | Bars since the lowest of the last n |
| `stdev(x, n)` | Standard deviation |
| `dev(x, n)` | Mean distance from the average |
| `median(x, n)` | Middle value of the last n |
| `linreg(x, n)` | End of the straight line fitted to the last n |
| `slope(x, n)` | Slope of that line, per bar |
| `rsquared(x, n)` | How well that line fits, 0 to 1 |
| `percentrank(x, n)` | Percent of the last n values not above this one |
| `correlation(x, y, n)` | How closely two series move together, -1 to 1 |
| `change(x, n)` | x less its value n bars ago |
| `roc(x, n)` | Change over n bars, in percent |
| `ref(x, n)` | The value n bars ago, like x[n] |
| `cross(a, b)` | 1 where a crosses b |
| `crossover(a, b)` | 1 where a crosses above b |
| `crossunder(a, b)` | 1 where a crosses below b |
| `barssince(x)` | Bars since x was last true |
| `cum(x)` | Running total |
| `if(test, a, b)` | a where the test is true, else b |
| `nz(x, y)` | y (or 0) where x is unknown |
| `min(a, b, …)` | Smallest |
| `max(a, b, …)` | Largest |
| `abs(x)` | Without its sign |
| `sqrt(x)` | Square root |
| `ln(x)` | Natural logarithm |
| `log10(x)` | Logarithm to base 10 |
| `exp(x)` | e to the power x |
| `sign(x)` | -1, 0 or 1 |
| `round(x)` | Nearest whole number |
| `floor(x)` | Next lower whole number |
| `ceil(x)` | Next higher whole number |
| `sin(x)` | Sine |
| `cos(x)` | Cosine |
| `tan(x)` | Tangent |
| `atan(x)` | Inverse tangent |
| `asin(x)` | Inverse sine |
| `acos(x)` | Inverse cosine |
| `sinh(x)` | Hyperbolic sine |
| `cosh(x)` | Hyperbolic cosine |
| `tanh(x)` | Hyperbolic tangent |
| `atan2(y, x)` | Angle of the point x, y |
| `beta(x, index, n)` | How far x moves for each 1% of the index |
| `recur(start, next)` | next may use prev, its own last value |

## What to know

- Bars of other symbols are matched by time. Where one is missing, its last price stands in for a while; before its first bar there is a gap.
- A charted formula such as `TCS / INFY` takes open and close from the two opens and closes. Its high and low are those of the results, not true extremes: the two highs may have come at different times.
- Formulas cannot read the built-in demos, replays, or live Kite quotes of other symbols; stored bars and Binance work.
- A value that can't be worked out, such as a division by zero, is a gap.
- Formulas run once per bar, for history and live bars alike, so closed bars never change.

## Candlestick patterns

**Patterns** marks candlestick patterns on the candles and names them: 61, with TA-Lib's rules and names. The arrow beside it chooses all, bullish or bearish ones, and whether to show the everyday kinds (such as dojis). Zoomed out, only patterns of three or more candles are shown. The crosshair lists every pattern at a bar.

A pattern is a description of a few candles, not a forecast.

## How the calculations are checked

- 117 of the 143 indicators are computed again with pandas (`scripts/check_indicators.py`) and agree to one part in a million over the last 500 of 1,500 generated bars.
- The first 16 are compared with independent calculations in the Rust tests, to one part in a billion.
- 51 indicators, among them the `ht_…` cycle indicators, `mama` and `sar`, agree with TA-Lib 0.8.4's own output to the same one part in a million.
- `pivots` and `vwap_bands` have no independent check yet.
- All 61 candlestick patterns agree with TA-Lib 0.8.4 on every one of 400,000 generated bars, in which each pattern occurs at least 10 times.
- For all of them, live bars must equal the full calculation, and results are kept in a regression test.

Not taken over from TA-Lib: `MAVP`, `MACDEXT`, `MACDFIX`, `SAREXT`, and a choice of average inside other indicators.
