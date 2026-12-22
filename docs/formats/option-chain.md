# Option chain (`.json`)

One expiry's option quotes, as the options window exports and opens them.

```json
{
  "type": "speedycharts.option-chain",
  "version": 1,
  "underlying": "NIFTY 50",
  "expiry": "2026-12-29",
  "lot": 75,
  "spot": 24010.2,
  "future": 24052.0,
  "asOf": 1796900000,
  "quotes": [
    { "strike": 24000, "call": true, "last": 212.5, "bid": 212.1, "ask": 213.0, "volume": 120000, "oi": 4500000, "oiChange": 125000 }
  ]
}
```

`future` is the price of the future of the same expiry, or `null`; without it the forward
comes from call-put parity. `asOf` is in UTC seconds. In a quote only `strike`, `call` and
a price are needed; `oi` and `oiChange` are in units. IVs and Greeks are always computed
by SpeedyCharts.
