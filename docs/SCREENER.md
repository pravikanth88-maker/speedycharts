# The screener

The screener goes through the symbols stored on your computer and lists those that meet a condition on their newest bar. It is part of the desktop app: press **Screener** in the toolbar, or Alt+S.

1. Pick a ready-made condition, or write your own.
2. Choose which symbols to test (all of them, one exchange, or a watchlist) and the timeframe.
3. Press **Run**. Click a match to see it on the chart; click a column's heading to sort by it.

It reads stored prices only, so [fetch the symbols you want](DATA_SOURCES.md) first. It is as up to date as they are; the line above the matches says up to which day.

## Writing a condition

A condition is a [formula](FORMULAS.md) that is true or false:

| Condition | Finds |
|---|---|
| `rsi(close, 14) < 30 and close > sma(close, 200)` | an oversold symbol in a long rise |
| `close > highest(high, 20)[1] and volume > 2 * sma(volume, 20)[1]` | a 20-bar high on twice the usual volume |
| `sum(crossover(ema(close, 9), ema(close, 21)), 3) > 0` | a cross within the last 3 bars |
| `roc(close, 60) > roc("NIFTY 50", 60)` | a symbol stronger than the index over 60 bars |
| `cdlhammer > 0` | a hammer on the newest bar |

- Lengths count bars of the chosen timeframe: `sma(close, 200)` is the 200-day average on daily bars and the 200-week average on weekly ones.
- **Also show** adds up to three values as columns, split by `;`: `rsi(close, 14); volume`.
- **Save** keeps a screen under a name.

## What to know

- The values are those of the chart: the whole history is used, in the same timeframe, with the same adjustment for splits (Settings).
- A symbol with too little history for the condition is not a match. The screener says how many there were.
- Symbols whose data ends more than 10 days before the newest are left out: they are delisted, or were not fetched lately. **Test them too** includes them.
- If the newest bar is still forming, it counts as it stands, and a match can go away again.
- "All stored symbols" leaves out single futures contracts. Choose their exchange to test them.
- A match says what a price did, not what it will do next. It is not advice.

2,000 symbols with ten years of daily bars each take about 2 seconds (optimised build, 16-thread laptop, Parquet files, made-up prices).
