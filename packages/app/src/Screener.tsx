// The screener: every stored symbol that meets a condition on its newest bar. Clicking a
// row shows that symbol on the active chart.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useMemo, useState } from "react";
import { docList, type DataEntry } from "./data";
import { problemWith, symbolsIn, useFormulas } from "./formulas";
import { getPrefs } from "./prefs";
import { chosen, exchangesOf, instrumentsOf, listScreens, PRESETS, removeScreen, requestFor, saveScreen, sorted, type Outcome, type Screen } from "./screens";
import { TIMEFRAMES, tfSeconds } from "./timeframe";

const LAST = "speedycharts.screen";
const FIRST: Screen = { condition: PRESETS[0]!.condition, show: PRESETS[0]!.show, timeframe: "1d", where: "all" };

/** What was last in the form. */
function remembered(): Screen {
  try {
    return { ...FIRST, ...(JSON.parse(localStorage.getItem(LAST) ?? "{}") as Partial<Screen>) };
  } catch {
    return FIRST;
  }
}

const fmt = (v: number) => v.toLocaleString(undefined, { maximumFractionDigits: Math.abs(v) < 10 ? 4 : 2, minimumFractionDigits: 2 });
const count = (n: number, one: string) => `${n.toLocaleString()} ${one}${n === 1 ? "" : "s"}`;

interface Result extends Outcome {
  timeframe: string;
  /** Symbols without bars for the timeframe. */
  without: number;
  /** Start of the newest bar there was to test. */
  newest: number;
}

interface Props {
  entries: DataEntry[];
  current: string;
  onPick: (symbol: string, timeframe: string) => void;
  onClose: () => void;
}

export function ScreenerPanel({ entries, current, onPick, onClose }: Props) {
  const [screen, setScreen] = useState(remembered);
  const [saved, setSaved] = useState<Record<string, Screen>>({});
  const [lists, setLists] = useState<Record<string, string[]>>({});
  const [name, setName] = useState("");
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<Result | null>(null);
  const [order, setOrder] = useState({ column: -2, down: false });
  const ready = useFormulas(true);
  const all = useMemo(() => instrumentsOf(entries), [entries]);
  const label = (id: string) => all.get(id)?.label ?? id;

  useEffect(() => {
    void listScreens().then(setSaved);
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
      setLists(out);
    });
    const off = listen<[number, number]>("screen-progress", (e) => setBusy(`${e.payload[0].toLocaleString()} of ${e.payload[1].toLocaleString()}`));
    return () => {
      void off.then((f) => f());
      void invoke("screen_stop");
    };
  }, []);

  const change = (patch: Partial<Screen>) => {
    setError(null);
    setScreen((s) => {
      const next = { ...s, ...patch };
      localStorage.setItem(LAST, JSON.stringify(next));
      return next;
    });
  };
  const pick = (value: string) => {
    const i = value.startsWith("preset:") ? PRESETS[Number(value.slice(7))] : undefined;
    const own = value.startsWith("saved:") ? saved[value.slice(6)] : undefined;
    setName(own ? value.slice(6) : "");
    if (own) change(own);
    else if (i) change({ condition: i.condition, show: i.show, timeframe: "1d" });
  };
  const preset = PRESETS.findIndex((p) => p.condition === screen.condition && p.show === screen.show);
  const picked = name ? `saved:${name}` : preset >= 0 ? `preset:${preset}` : "";

  const exchanges = useMemo(() => exchangesOf(all), [all]);
  const known = screen.where === "all" || exchanges.some(([x]) => `exchange:${x}` === screen.where) || (screen.where.startsWith("list:") && screen.where.slice(5) in lists);
  const where = known ? screen.where : "all";
  const keys = useMemo(() => chosen(entries, all, where, lists), [entries, all, where, lists]);
  const wrong = ready && screen.condition.trim() ? problemWith(entries, screen.condition) : null;
  const wrongShow = ready && screen.show.trim() ? problemWith(entries, screen.show) : null;

  const run = async (includeOld = false) => {
    setError(null);
    setBusy("Starting…");
    try {
      const named = [...new Set([...symbolsIn(screen.condition), ...(screen.show.trim() ? symbolsIn(screen.show) : [])])];
      const { request, without } = requestFor(entries, all, keys, screen, named, getPrefs().adjusted, includeOld);
      if (!request.series.length) throw new Error("None of these symbols has bars for this timeframe");
      const out = await invoke<Outcome>("screen_run", { request });
      setResult({ ...out, timeframe: screen.timeframe, without, newest: Math.max(...request.series.map((s) => s.last)) });
      setOrder((o) => (o.column > out.names.length ? { column: -2, down: false } : o));
    } catch (e) {
      setResult(null);
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(null);
    }
  };
  const save = () => {
    const n = prompt("Name of this screen", name)?.trim();
    if (!n) return;
    const s = { ...screen, where };
    void saveScreen(n, s).then(
      () => {
        setSaved((all) => ({ ...all, [n]: s }));
        setName(n);
      },
      (e: unknown) => setError(String(e)),
    );
  };
  const remove = () => {
    if (!confirm(`Delete the screen "${name}"?`)) return;
    void removeScreen(name);
    setSaved(({ [name]: _, ...rest }) => rest);
    setName("");
  };

  const rows = useMemo(() => (result ? sorted(result.matches, label, order.column, order.down) : []), [result, order, all]);
  const date = (id: string, t: number) => {
    const s = all.get(id)?.stored[0];
    const d = new Date((t + ((tfSeconds(result!.timeframe) ?? 0) < 86_400 ? (s?.utcOffsetSecs ?? 0) : 43_200)) * 1000).toISOString();
    return (tfSeconds(result!.timeframe) ?? 0) < 86_400 ? d.slice(0, 16).replace("T", " ") : d.slice(0, 10);
  };
  const head = (column: number, text: string, title = text) => (
    <button
      className={column === -2 ? "sc-sort" : "sc-sort wl-num"}
      title={`Sort by ${title}`}
      onClick={() => setOrder((o) => ({ column, down: o.column === column ? !o.down : column !== -2 }))}
    >
      {text}
      {order.column === column ? (order.down ? " ↓" : " ↑") : ""}
    </button>
  );
  const columns = { gridTemplateColumns: `minmax(80px, 1fr) 74px 58px${" 62px".repeat(result?.names.length ?? 0)}` };
  const left = result && [
    result.unknown && `${count(result.unknown, "symbol")} with too little history`,
    result.without && `${count(result.without, "symbol")} without bars for this timeframe`,
    result.failed && `${count(result.failed, "symbol")} could not be read (${result.error})`,
  ].filter(Boolean);

  return (
    <aside className="watchlist screener" aria-label="Screener">
      <div className="wl-head">
        <select value={picked} onChange={(e) => pick(e.target.value)} aria-label="Screen">
          <option value="" disabled>
            Your own condition
          </option>
          {Object.keys(saved).length > 0 && (
            <optgroup label="Saved">
              {Object.keys(saved).map((n) => (
                <option key={n} value={`saved:${n}`}>
                  {n}
                </option>
              ))}
            </optgroup>
          )}
          <optgroup label="Ready-made">
            {PRESETS.map((p, i) => (
              <option key={p.name} value={`preset:${i}`}>
                {p.name}
              </option>
            ))}
          </optgroup>
        </select>
        <button title="Save this screen" onClick={save} disabled={!screen.condition.trim() || !!wrong || !!wrongShow}>
          Save
        </button>
        {name && (
          <button className="icon" title="Delete this screen" aria-label="Delete this screen" onClick={remove}>
            🗑
          </button>
        )}
        <button className="icon" title="Close" aria-label="Close screener" onClick={onClose}>
          ×
        </button>
      </div>
      <form
        className="sc-form"
        onSubmit={(e) => {
          e.preventDefault();
          if (!busy) void run();
        }}
      >
        <label>
          Condition
          <textarea
            rows={3}
            spellCheck={false}
            value={screen.condition}
            onChange={(e) => change({ condition: e.target.value })}
            onKeyDown={(e) => {
              if (e.key !== "Enter" || e.shiftKey) return;
              e.preventDefault();
              e.currentTarget.form?.requestSubmit();
            }}
          />
        </label>
        {wrong && <div className="error-text">{wrong}</div>}
        <label title="Up to three, split by ;">
          Also show
          <input spellCheck={false} value={screen.show} placeholder="rsi(close, 14); volume" onChange={(e) => change({ show: e.target.value })} />
        </label>
        {wrongShow && <div className="error-text">{wrongShow}</div>}
        <div className="sc-line">
          <select value={where} onChange={(e) => change({ where: e.target.value })} aria-label="Symbols to test">
            <option value="all">All stored symbols</option>
            {exchanges.length > 1 &&
              exchanges.map(([x, n]) => (
                <option key={x} value={`exchange:${x}`}>
                  {x} ({n.toLocaleString()})
                </option>
              ))}
            {Object.keys(lists).map((l) => (
              <option key={l} value={`list:${l}`}>
                Watchlist: {l}
              </option>
            ))}
          </select>
          <select value={screen.timeframe} onChange={(e) => change({ timeframe: e.target.value })} aria-label="Timeframe">
            {TIMEFRAMES.filter((t) => t.tf !== "1s").map((t) => (
              <option key={t.tf} value={t.tf}>
                {t.title}
              </option>
            ))}
          </select>
          {busy ? (
            <button type="button" onClick={() => void invoke("screen_stop")}>
              Stop
            </button>
          ) : (
            <button className="primary" disabled={!ready || !screen.condition.trim() || !!wrong || !!wrongShow || !keys.length}>
              Run
            </button>
          )}
        </div>
      </form>
      <div className="sc-status small" role="status">
        {busy ? (
          `Testing ${count(keys.length, "symbol")}… ${busy}`
        ) : error ? (
          <span className="error-text">{error}</span>
        ) : result ? (
          <>
            <b>{count(result.matches.length, "match").replace("matchs", "matches")}</b> in {count(result.tested, "symbol")}
            {result.stopped && ", stopped early"}
            {`, data up to ${date(keys[0] ?? "", result.newest)}`}
            {left!.length > 0 && <div className="muted">Not tested: {left!.join("; ")}.</div>}
            {result.old > 0 && (
              <div className="muted">
                {count(result.old, "symbol")} left out: no bars from the last 10 days of your data.{" "}
                <button className="sc-link" onClick={() => void run(true)}>
                  Test them too
                </button>
              </div>
            )}
          </>
        ) : keys.length ? (
          <span className="muted">Tests the newest bar of {count(keys.length, "stored symbol")}.</span>
        ) : (
          <span className="muted">No stored symbols yet: fetch some with Data… first.</span>
        )}
      </div>
      {result && rows.length > 0 && (
        <>
          <div className="wl-cols muted small" style={columns}>
            {head(-2, "Symbol")}
            {head(-1, "Close")}
            {head(0, "Chg", "change")}
            {result.names.map((n, i) => (
              <span key={i}>{head(i + 1, n)}</span>
            ))}
          </div>
          <div className="wl-rows">
            {rows.map((m) => {
              const symbol = all.get(m.id)?.symbol;
              const open = () => symbol && onPick(symbol, result.timeframe);
              return (
                <div key={m.id} className={symbol === current ? "wl-row on" : "wl-row"} style={columns} role="button" tabIndex={0} onClick={open} onKeyDown={(e) => e.key === "Enter" && open()}>
                  <span className="wl-sym" title={`${label(m.id)}, bar of ${date(m.id, m.time)}`}>
                    {label(m.id)}
                    {result.newest - m.time > 86_400 * 4 + (tfSeconds(result.timeframe) ?? 0) && <span className="muted small"> {date(m.id, m.time)}</span>}
                  </span>
                  <span className="wl-num">{fmt(m.close)}</span>
                  <span className={m.change === null ? "wl-num" : m.change >= 0 ? "wl-num up" : "wl-num down"}>{m.change === null ? "" : `${m.change >= 0 ? "+" : ""}${m.change.toFixed(2)}%`}</span>
                  {m.values.map((v, i) => (
                    <span key={i} className="wl-num">
                      {v === null ? "" : Math.abs(v) >= 1e5 ? v.toLocaleString(undefined, { notation: "compact" }) : v.toFixed(2)}
                    </span>
                  ))}
                </div>
              );
            })}
          </div>
        </>
      )}
    </aside>
  );
}
