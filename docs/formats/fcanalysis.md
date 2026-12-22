# Analysis (`.fcanalysis`)

One analysis of one instrument with its whole history, as JSON. The same content always
gives the same text, so files compare line by line and can live in git or a synced folder.
A file holds data only; nothing in it is ever run.

```json
{
  "type": "speedycharts.analysis",
  "version": 1,
  "id": "0b7e3f0e-6d0c-4c55-9a39-2f1f0f2f6a11",
  "title": "Wave 4 low",
  "author": "",
  "tags": [
    "elliott"
  ],
  "instrument": {
    "exchange": "nse",
    "symbol": "RELIANCE"
  },
  "revisions": [
    {
      "at": "2026-12-15T10:30:00Z",
      "note": "First count",
      "text": "Wave 4 looks complete. Below 1240 the count is wrong.",
      "view": {
        "timeframe": "1d",
        "from": 1759276800,
        "to": 1798761600
      },
      "lastBar": {
        "time": 1765756800,
        "close": 1262.4
      },
      "levels": [
        {
          "drawing": 1,
          "kind": "target"
        }
      ],
      "drawings": {
        "version": 1,
        "layers": [
          {
            "id": 1,
            "name": "Main",
            "visible": true,
            "locked": false,
            "color": "#2962ff"
          }
        ],
        "drawings": [
          {
            "id": 1,
            "kind": "horizontal_line",
            "points": [
              {
                "time": 1765756800,
                "price": 1340
              }
            ],
            "color": "#26a69a",
            "width": 1.5,
            "dashed": false,
            "text": "Target 1",
            "layer": 1
          }
        ]
      }
    }
  ]
}
```

| Field | Meaning |
|---|---|
| `id` | Names the analysis. Importing a file with a known `id` adds the revisions you don't have |
| `instrument` | Exchange and symbol. If you have no such series, you choose one on import |
| `revisions` | Oldest first. A save adds one and never changes the others |
| `revisions[].note` | What changed |
| `revisions[].text` | The analysis in words, Markdown |
| `revisions[].view` | Timeframe and visible range (UTC seconds) |
| `revisions[].lastBar` | The newest bar at that moment. Everything later "came after" |
| `revisions[].levels` | Drawings followed as `target`, `stop` or `invalidation` |
| `revisions[].drawings` | The drawings and their layers |

**Prices are as traded** at the drawing's own time. A program that shows split-adjusted
prices applies the same adjustment to the drawings, so they stay on the candles they were
drawn on.

**What became of a level** is worked out from the bars, not stored. Only bars after
`lastBar` count. A target is *hit* when a high or low reaches it (either edge of a zone).
A stop or invalidation is *broken* the same way, and targets still open then are *missed*.
If one bar reaches both, the stop counts, because the order inside a bar is not known.
