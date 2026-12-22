# Option plan (`.json`)

An option strategy as SpeedyCharts's options window saves, exports and opens it. Other
programs can write this file to hand a plan to SpeedyCharts.

```json
{
  "type": "speedycharts.option-plan",
  "version": 1,
  "name": "December iron condor",
  "underlying": "NIFTY 50",
  "created": "2026-12-01T09:45:00Z",
  "forward": 24010.5,
  "ratePct": 6.5,
  "lot": 75,
  "legs": [
    { "kind": "put", "strike": 23500, "qty": -75, "entryPrice": 98.4, "ivPct": 14.2, "expiry": "2026-12-29" },
    { "kind": "call", "strike": 24500, "qty": -75, "entryPrice": 101.2, "ivPct": 12.9, "expiry": "2026-12-29" }
  ]
}
```

| Field | Meaning |
|---|---|
| `underlying` | The chart symbol the plan belongs to |
| `created` | When the plan was entered (ISO 8601). The outcome view starts here |
| `forward` | Price of the underlying, or of its future, at that time |
| `ratePct` | Interest rate, percent a year |
| `lot` | Units per lot; for display only, since `qty` is in units |
| `legs[].kind` | `call`, `put`, or `future` (also used for stock) |
| `legs[].qty` | Units, not lots. Negative when sold |
| `legs[].entryPrice` | Price per unit paid or received |
| `legs[].ivPct` | Implied volatility in percent. Options only |
| `legs[].expiry` | `YYYY-MM-DD`; the option expires at 15:30 IST that day. Options only |

A file with an unknown `version`, or a leg with a missing number, is refused with the
reason. Unknown extra fields are ignored.
