// "Order flow" toolbar menu, and the panel beside a chart: the order book as a ladder and
// as depth, the trades as they come, and how large the orders are.
import type { ChartHandle, FlowConfig, FlowStats, FlowTape } from "@speedycharts/chart";
import { isTauri } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import { usePopover } from "./Layout";
import { syncLive } from "./live";
import { FLOW_OFF, flowOn, parseRule, recordingNow, RULES, setRecording, type RuleKind } from "./orderflow";

const RULE_TEXT: Record<RuleKind, { label: string; unit: string; size: number }> = {
  trades: { label: "Number of trades", unit: "trades", size: 1000 },
  volume: { label: "Volume", unit: "units traded", size: 50 },
  range: { label: "Price range", unit: "price units", size: 50 },
  delta: { label: "Delta (buys − sells)", unit: "units", size: 20 },
  imbalance: { label: "Order imbalance", unit: "trades, about", size: 200 },
};

interface MenuProps {
  value: FlowConfig;
  onChange: (f: FlowConfig) => void;
  panel: boolean;
  onPanel: (on: boolean) => void;
  /** The active chart's timeframe, if it can have bars made from trades; else null. */
  timeframe: string | null;
  onTimeframe: (tf: string) => void;
  /** What the active chart shows, if it can be recorded. */
  record: { source: "kite" | "binance"; key: string } | null;
  onRecorded: () => void;
  onMessage: (m: string) => void;
}

export function OrderFlowMenu({ value, onChange, panel, onPanel, timeframe, onTimeframe, record, onRecorded, onMessage }: MenuProps) {
  const { open, setOpen, ref } = usePopover();
  const [recording, setRecordingNow] = useState(false);
  const set = (patch: Partial<FlowConfig>) => onChange({ ...value, ...patch });
  const rule = parseRule(timeframe ?? "");
  const canRecord = isTauri() && record !== null;
  useEffect(() => {
    if (!open || !canRecord) return;
    void recordingNow().then((r) => setRecordingNow(r[record.source].includes(record.key)), () => {});
  }, [open, canRecord, record?.source, record?.key]);
  const check = (label: string, on: boolean, apply: (on: boolean) => void) => (
    <label>
      <input type="checkbox" checked={on} onChange={(e) => apply(e.target.checked)} />
      {label}
    </label>
  );
  return (
    <div className="menu-anchor" ref={ref}>
      <button type="button" className={flowOn(value) || panel ? "on" : ""} title="Footprint, delta, order book and trades" onClick={() => setOpen(!open)}>
        Order flow ▾
      </button>
      {open && (
        <div className="menu profile-menu">
          <label>
            Footprint
            <select value={value.footprint} onChange={(e) => set({ footprint: e.target.value as FlowConfig["footprint"] })}>
              <option value="off">Off</option>
              <option value="pair">Sells × buys</option>
              <option value="delta">Delta</option>
              <option value="total">Total volume</option>
            </select>
          </label>
          {value.footprint !== "off" && (
            <>
              <Num label="Row height (0: auto)" value={value.row} min={0} onApply={(row) => set({ row })} />
              <Num label="Imbalance, times" value={value.ratio} min={1.1} onApply={(ratio) => set({ ratio })} />
              <Num label="Stacked from" value={value.stack} min={2} onApply={(stack) => set({ stack: Math.round(stack) })} />
            </>
          )}
          <label>
            Cumulative delta
            <select value={value.cvd} onChange={(e) => set({ cvd: e.target.value as FlowConfig["cvd"] })}>
              <option value="off">Off</option>
              <option value="line">Line</option>
              <option value="candles">Candles</option>
            </select>
          </label>
          {value.cvd !== "off" && check("Start again each session", value.cvdReset, (cvdReset) => set({ cvdReset }))}
          <label>
            Bid-ask profile
            <select value={value.profile} onChange={(e) => set({ profile: e.target.value as FlowConfig["profile"] })}>
              <option value="off">Off</option>
              <option value="split">Sells and buys</option>
              <option value="delta">Delta</option>
            </select>
          </label>
          {check("Delta per bar", value.delta, (delta) => set({ delta }))}
          {check("Bid-ask spread", value.spread, (spread) => set({ spread }))}
          {check("Resting orders heatmap", value.heatmap, (heatmap) => set({ heatmap }))}
          {check("Large orders", value.big !== 0, (on) => set({ big: on ? -1 : 0 }))}
          {value.big !== 0 && <Num label="From size (0: the largest 0.2%)" value={Math.max(0, value.big)} min={0} onApply={(n) => set({ big: n || -1 })} />}
          {check("Order book and trades panel", panel, onPanel)}
          {timeframe !== null && (
            <>
              <div className="menu-heading">Close a bar by</div>
              <select aria-label="Close a bar by" value={rule?.kind ?? ""} onChange={(e) => onTimeframe(e.target.value ? `${e.target.value}:${RULE_TEXT[e.target.value as RuleKind].size}` : "")}>
                <option value="">Time</option>
                {RULES.map((k) => (
                  <option key={k} value={k}>
                    {RULE_TEXT[k].label}
                  </option>
                ))}
              </select>
              {rule && <Num label={`Every, ${RULE_TEXT[rule.kind].unit}`} value={rule.size} min={0.000001} onApply={(n) => onTimeframe(`${rule.kind}:${n}`)} />}
            </>
          )}
          {canRecord && (
            <>
              <div className="menu-heading">Recording</div>
              {check(`Record ${record.key}`, recording, (on) => {
                setRecordingNow(on);
                setRecording(record.source, record.key, on).then(
                  () => {
                    syncLive(); // recorded instruments stream even when off screen
                    onRecorded();
                  }, (e: unknown) => {
                  setRecordingNow(!on);
                  onMessage(String(e));
                });
              })}
            </>
          )}
          {flowOn(value) && (
            <button type="button" onClick={() => onChange(FLOW_OFF)}>
              Turn all off
            </button>
          )}
          <p className="muted small">
            Needs single trades: Binance has them. Kite sends about one snapshot a second, so its buys and sells are estimates, and there is no history before you record it.
          </p>
        </div>
      )}
    </div>
  );
}

/** A number applied on Enter or when leaving the field, so half-typed ones are not. */
function Num({ label, value, min, onApply }: { label: string; value: number; min: number; onApply: (n: number) => void }) {
  const [text, setText] = useState(String(value));
  useEffect(() => setText(String(value)), [value]);
  const apply = () => {
    const n = Number(text);
    if (text.trim() && Number.isFinite(n) && n >= min) {
      if (n !== value) onApply(n);
    } else setText(String(value));
  };
  return (
    <label>
      {label}
      <input inputMode="decimal" className="num" value={text} onChange={(e) => setText(e.target.value)} onBlur={apply} onKeyDown={(e) => e.key === "Enter" && apply()} />
    </label>
  );
}

const TAPE_ROWS = 60;
const LADDER_ROWS = 10;

interface Print {
  key: number;
  time: number;
  price: number;
  size: number;
  buy: boolean;
}

const sizeText = (n: number) => (n >= 1e6 ? `${(n / 1e6).toFixed(2)}M` : n >= 1e4 ? `${(n / 1e3).toFixed(1)}K` : n >= 100 ? n.toFixed(0) : n >= 1 ? n.toFixed(2) : n.toPrecision(2));
const decimalsOf = (prices: ArrayLike<number>) => {
  let d = 0;
  for (let i = 0; i < Math.min(prices.length, 20); i++) while (d < 8 && Math.abs(prices[i]! * 10 ** d - Math.round(prices[i]! * 10 ** d)) > 1e-6) d++;
  return Math.max(d, 2);
};

/** `listen` receives the function to call with each new tape. */
export function FlowPanel({ chart, listen, note, onClose }: { chart: ChartHandle; listen: (fn: ((t: FlowTape) => void) | null) => void; note: string; onClose: () => void }) {
  const [book, setBook] = useState<FlowTape["book"]>(null);
  const [prints, setPrints] = useState<Print[]>([]);
  const [stats, setStats] = useState<FlowStats | null>(null);
  const next = useRef(0);
  useEffect(() => {
    listen((t) => {
      if (t.book) setBook(t.book);
      const n = t.trades.time.length;
      if (!n) return;
      const fresh: Print[] = [];
      const skip = Math.max(0, n - TAPE_ROWS);
      for (let i = n - 1; i >= skip; i--) fresh.push({ key: next.current + i, time: t.trades.time[i]!, price: t.trades.price[i]!, size: t.trades.size[i]!, buy: t.trades.buy[i] === 1 });
      next.current += n;
      setPrints((old) => [...fresh, ...old].slice(0, TAPE_ROWS));
    });
    chart.setTape(true);
    const read = () => void chart.flowStats().then(setStats, () => {});
    read();
    const timer = setInterval(read, 2000);
    return () => {
      clearInterval(timer);
      listen(null);
      chart.setTape(false);
    };
  }, [chart]);

  const has = book && (book.bidPrice.length > 0 || book.askPrice.length > 0);
  const digits = has ? decimalsOf([...book.bidPrice.slice(0, 10), ...book.askPrice.slice(0, 10)]) : decimalsOf(prints.map((p) => p.price));
  const large = [...prints].sort((a, b) => b.size - a.size)[Math.floor(prints.length / 10)]?.size ?? Infinity;
  return (
    <aside className="flow-panel" aria-label="Order book and trades" onPointerDown={(e) => e.stopPropagation()} onContextMenu={(e) => e.stopPropagation()}>
      <header>
        <strong>Order book</strong>
        <button title="Close" aria-label="Close order book and trades" onClick={onClose}>
          ✕
        </button>
      </header>
      {has ? <Ladder book={book} digits={digits} /> : <p className="muted small">{note}</p>}
      {has && <Depth book={book} digits={digits} />}
      <strong>Trades</strong>
      {prints.length ? (
        <div className="flow-tape">
          {prints.map((p) => (
            <div key={p.key} className={`${p.buy ? "buy" : "sell"}${p.size >= large ? " big" : ""}`}>
              <span>{new Date(p.time).toLocaleTimeString(undefined, { hour12: false })}</span>
              <span>{p.price.toFixed(digits)}</span>
              <span>{sizeText(p.size)}</span>
            </div>
          ))}
        </div>
      ) : (
        <p className="muted small">Single trades are listed here for sources that send them.</p>
      )}
      {stats && stats.trades > 0 && <Sizes stats={stats} />}
    </aside>
  );
}

function Ladder({ book, digits }: { book: NonNullable<FlowTape["book"]>; digits: number }) {
  const bids = Math.min(LADDER_ROWS, book.bidPrice.length);
  const asks = Math.min(LADDER_ROWS, book.askPrice.length);
  let max = 0;
  for (let i = 0; i < bids; i++) max = Math.max(max, book.bidSize[i]!);
  for (let i = 0; i < asks; i++) max = Math.max(max, book.askSize[i]!);
  const row = (side: "bid" | "ask", i: number) => {
    const [price, size] = side === "bid" ? [book.bidPrice[i]!, book.bidSize[i]!] : [book.askPrice[i]!, book.askSize[i]!];
    return (
      <div key={`${side}${i}`} className={side}>
        <i style={{ width: `${(size / max) * 100}%` }} />
        <span>{price.toFixed(digits)}</span>
        <span>{sizeText(size)}</span>
      </div>
    );
  };
  const spread = bids && asks ? book.askPrice[0]! - book.bidPrice[0]! : null;
  return (
    <div className="flow-ladder">
      {Array.from({ length: asks }, (_, i) => row("ask", asks - 1 - i))}
      <div className="spread">{spread === null ? "one side only" : `spread ${spread.toFixed(digits)}`}</div>
      {Array.from({ length: bids }, (_, i) => row("bid", i))}
    </div>
  );
}

/** Size resting up to each price, from the middle outwards. */
function Depth({ book, digits }: { book: NonNullable<FlowTape["book"]>; digits: number }) {
  const [W, H] = [220, 70];
  const sum = (sizes: Float64Array) => {
    let s = 0;
    return Array.from(sizes, (x) => (s += x));
  };
  const [b, a] = [sum(book.bidSize), sum(book.askSize)];
  if (b.length < 2 || a.length < 2) return null;
  const mid = (book.bidPrice[0]! + book.askPrice[0]!) / 2;
  // As far as both sides reach, so neither looks shorter than it is.
  const reach = Math.min(mid - book.bidPrice[b.length - 1]!, book.askPrice[a.length - 1]! - mid);
  const within = (n: number, far: (i: number) => number) => Array.from({ length: n }, (_, i) => i).filter((i) => far(i) <= reach * 1.0001);
  const bi = within(b.length, (i) => mid - book.bidPrice[i]!);
  const ai = within(a.length, (i) => book.askPrice[i]! - mid);
  const max = Math.max(b[bi.length - 1] ?? 0, a[ai.length - 1] ?? 0) || 1;
  const y = (v: number) => H - (v / max) * (H - 4);
  const path = (idx: number[], price: Float64Array, total: number[], dir: 1 | -1) => {
    let d = `M${W / 2},${H}`;
    for (const i of idx) {
      const x = W / 2 + (dir * Math.abs(price[i]! - mid) * (W / 2)) / reach;
      d += `H${x.toFixed(1)}V${y(total[i]!).toFixed(1)}`;
    }
    return `${d}H${W / 2 + (dir * W) / 2}V${H}Z`;
  };
  return (
    <figure className="flow-depth">
      <svg viewBox={`0 0 ${W} ${H}`} role="img" aria-label={`Resting within ${reach.toFixed(digits)} of the middle: ${sizeText(b[bi.length - 1] ?? 0)} to buy, ${sizeText(a[ai.length - 1] ?? 0)} to sell`}>
        <path className="bid" d={path(bi, book.bidPrice, b, -1)} />
        <path className="ask" d={path(ai, book.askPrice, a, 1)} />
      </svg>
      <figcaption>
        <span>{(mid - reach).toFixed(digits)}</span>
        <span>{(mid + reach).toFixed(digits)}</span>
      </figcaption>
    </figure>
  );
}

function Sizes({ stats }: { stats: FlowStats }) {
  const max = Math.max(...stats.sizes.map(([, b, s]) => b + s), 1);
  const buyShare = stats.buys + stats.sells > 0 ? (stats.buys / (stats.buys + stats.sells)) * 100 : 50;
  return (
    <>
      <strong>Order sizes</strong>
      <div className="flow-sizes">
        {stats.sizes.map(([from, b, s]) => (
          <div key={from} title={`From ${sizeText(from)}: ${b.toLocaleString()} bought, ${s.toLocaleString()} sold`}>
            <span>{sizeText(from)}</span>
            <i className="buy" style={{ width: `${(b / max) * 100}%` }} />
            <i className="sell" style={{ width: `${(s / max) * 100}%` }} />
          </div>
        ))}
      </div>
      <p className="muted small">
        {stats.trades.toLocaleString()} trades since {new Date(stats.fromMs).toLocaleString(undefined, { dateStyle: "short", timeStyle: "short" })}; {buyShare.toFixed(0)}% of the volume bought
        {stats.estimated ? " (estimated)" : ""}.
      </p>
    </>
  );
}
