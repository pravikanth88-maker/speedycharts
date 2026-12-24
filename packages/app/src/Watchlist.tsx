// Watchlists: named lists of symbols with their last price and change, saved in the
// app store. Clicking a row shows that symbol on the active chart.
import { useEffect, useState } from "react";
import { docDelete, docList, docPut, loadLocalBars, type DataEntry } from "./data";
import { liveKey, useQuote } from "./live";
import { DEMOS, FEEDS } from "./sources";

interface Quote {
  last: number;
  change: number;
}

// Last close and change per symbol, loaded once per session.
const quotes = new Map<string, Promise<Quote | null>>();
function quoteOf(entry: DataEntry | undefined): Promise<Quote | null> {
  if (!entry) return Promise.resolve(null);
  let q = quotes.get(entry.symbol);
  if (!q) {
    q = loadLocalBars(entry).then(
      (d) => {
        const n = d.close.length;
        if (n === 0) return null;
        const last = d.close[n - 1]!;
        const prev = n > 1 ? d.close[n - 2]! : last;
        return { last, change: prev ? (last / prev - 1) * 100 : 0 };
      },
      () => null,
    );
    quotes.set(entry.symbol, q);
  }
  return q;
}

export function labelOf(symbol: string): string {
  return FEEDS[symbol]?.label ?? DEMOS[symbol] ?? (symbol.startsWith("=") ? symbol.slice(1).replace(/"/g, "") : symbol);
}

const fmt = (v: number) => v.toLocaleString(undefined, { maximumFractionDigits: v < 10 ? 4 : 2, minimumFractionDigits: 2 });

function Row({ symbol, entry, active, onPick, onRemove }: { symbol: string; entry?: DataEntry; active: boolean; onPick: () => void; onRemove: () => void }) {
  const [stored, setQ] = useState<Quote | null>(null);
  const live = useQuote(liveKey(entry));
  const q = live && live.last > 0 ? { last: live.last, change: live.prevClose > 0 ? (live.last / live.prevClose - 1) * 100 : 0 } : stored;
  useEffect(() => {
    let live = true;
    void quoteOf(entry).then((v) => live && setQ(v));
    return () => {
      live = false;
    };
  }, [entry]);
  return (
    <div className={active ? "wl-row on" : "wl-row"} role="button" tabIndex={0} onClick={onPick} onKeyDown={(e) => e.key === "Enter" && onPick()}>
      <span className="wl-sym" title={labelOf(symbol)}>
        {labelOf(symbol)}
      </span>
      <span className="wl-num">{q ? fmt(q.last) : FEEDS[symbol] ? "live" : ""}</span>
      <span className={q ? (q.change >= 0 ? "wl-num up" : "wl-num down") : "wl-num"}>
        {q ? `${q.change >= 0 ? "+" : ""}${q.change.toFixed(2)}%` : ""}
      </span>
      <button
        className="icon"
        title="Remove from list"
        aria-label={`Remove ${symbol}`}
        onClick={(e) => {
          e.stopPropagation();
          onRemove();
        }}
      >
        ×
      </button>
    </div>
  );
}

const DEFAULT_LIST = "Watchlist";

interface Props {
  entries: DataEntry[];
  /** The active chart's symbol. */
  current: string;
  onPick: (symbol: string) => void;
  onClose: () => void;
}

export function WatchlistPanel({ entries, current, onPick, onClose }: Props) {
  const [lists, setLists] = useState<Record<string, string[]> | null>(null);
  const [name, setName] = useState(DEFAULT_LIST);

  useEffect(() => {
    void docList("watchlists").then((rows) => {
      const out: Record<string, string[]> = {};
      for (const [k, json] of rows) {
        try {
          const v = JSON.parse(json) as { symbols?: unknown };
          if (Array.isArray(v.symbols)) out[k] = v.symbols.filter((s): s is string => typeof s === "string");
        } catch {
          // a damaged list is skipped
        }
      }
      if (!Object.keys(out).length) {
        const preferred = ["NIFTY 50", "NIFTY BANK", "RELIANCE", "HDFCBANK", "INFY", "TCS"];
        const have = preferred.filter((s) => entries.some((e) => e.symbol === s));
        out[DEFAULT_LIST] = have.length ? have : entries.slice(0, 8).map((e) => e.symbol);
      }
      setLists(out);
      setName((n) => (out[n] ? n : Object.keys(out)[0]!));
    });
  }, [entries]);

  const save = (next: Record<string, string[]>, list: string) => {
    setLists(next);
    void docPut("watchlists", list, JSON.stringify({ symbols: next[list] ?? [] }));
  };
  const symbols = lists?.[name] ?? [];
  const add = () => {
    if (!lists || symbols.includes(current)) return;
    save({ ...lists, [name]: [...symbols, current] }, name);
  };
  const remove = (s: string) => lists && save({ ...lists, [name]: symbols.filter((x) => x !== s) }, name);
  const newList = () => {
    const n = prompt("Name of the new watchlist")?.trim();
    if (!n || !lists || lists[n]) return;
    save({ ...lists, [n]: [] }, n);
    setName(n);
  };
  const deleteList = () => {
    if (!lists || !confirm(`Delete the watchlist "${name}"?`)) return;
    const next = { ...lists };
    delete next[name];
    void docDelete("watchlists", name);
    if (!Object.keys(next).length) next[DEFAULT_LIST] = [];
    setLists(next);
    setName(Object.keys(next)[0]!);
  };

  return (
    <aside className="watchlist" aria-label="Watchlist">
      <div className="wl-head">
        <select value={name} onChange={(e) => setName(e.target.value)} aria-label="Watchlist">
          {Object.keys(lists ?? {}).map((n) => (
            <option key={n} value={n}>
              {n}
            </option>
          ))}
        </select>
        <button title="Add the active chart's symbol" onClick={add} disabled={!lists || symbols.includes(current)}>
          +
        </button>
        <button title="New watchlist" onClick={newList}>
          New
        </button>
        <button className="icon" title="Delete this watchlist" onClick={deleteList}>
          🗑
        </button>
        <button className="icon" title="Close" aria-label="Close watchlist" onClick={onClose}>
          ×
        </button>
      </div>
      <div className="wl-cols muted small">
        <span>Symbol</span>
        <span className="wl-num">Last</span>
        <span className="wl-num">Chg</span>
        <span />
      </div>
      <div className="wl-rows">
        {symbols.map((s) => (
          <Row
            key={s}
            symbol={s}
            entry={entries.find((e) => e.symbol === s)}
            active={s === current}
            onPick={() => onPick(s)}
            onRemove={() => remove(s)}
          />
        ))}
        {lists && !symbols.length && <div className="muted small wl-empty">Empty. Open a symbol and press + to add it.</div>}
      </div>
    </aside>
  );
}
