// The Charts window: every chart type of `speedycharts-plot`, drawn from stored symbols,
// a pasted table or an example. The MCP server's `show_chart` opens it too.
import { useDeferredValue, useEffect, useMemo, useRef, useState } from "react";
import { loadPlots, paintPlot, plotTip, type PlotData, type PlotScene, type PlotsApi, type PlotSpec } from "@speedycharts/chart";
import { loadShown, saveFile, type DataEntry } from "./data";
import { barRows, columnsOf, parseTable } from "./plotData";

interface Props {
  entries: DataEntry[];
  /** The active chart's symbol: where price charts start. */
  symbol: string;
  theme: "dark" | "light";
  /** A chart sent by an AI assistant. */
  given: PlotSpec | null;
  onClose: () => void;
}

type From = "example" | "symbols" | "table" | "given";

/** Parts of a chart that name a column, offered for pasted tables. */
const PARTS = ["x", "y", "series", "value", "label", "size", "source", "target", "parent"] as const;

const say = (e: unknown) => (e instanceof Error ? e.message : String(e));

const nameOf = (e: DataEntry) => e.store?.instrument ?? e.symbol;

/** Everything but the data and type, for the options box. */
function optionsOf(spec: PlotSpec): string {
  const { type: _t, data: _d, theme: _h, width: _w, height: _e, ...rest } = spec;
  return Object.keys(rest).length ? JSON.stringify(rest, null, 1) : "";
}

export function PlotsWindow({ entries, symbol, theme, given, onClose }: Props) {
  const [api, setApi] = useState<PlotsApi | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [type, setType] = useState(given?.type ?? "bar");
  const [from, setFrom] = useState<From>(given ? "given" : "example");
  const [find, setFind] = useState("");
  const [table, setTable] = useState("");
  const [parts, setParts] = useState<Partial<Record<(typeof PARTS)[number], string>>>({});
  const [options, setOptions] = useState(given ? optionsOf(given) : "");
  const names = useMemo(() => [...new Set(entries.filter((e) => !e.recording).map(nameOf))].sort(), [entries]);
  const [symbols, setSymbols] = useState(() => {
    const own = entries.find((e) => e.symbol === symbol);
    return own && !own.recording ? nameOf(own) : (names[0] ?? "");
  });
  const [timeframe, setTimeframe] = useState("1d");
  const [last, setLast] = useState(260);
  const [bars, setBars] = useState<PlotData | null>(null);
  const [tip, setTip] = useState<{ x: number; y: number; text: string } | null>(null);
  const [size, setSize] = useState<[number, number]>([800, 480]);
  const box = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);

  useEffect(() => {
    let on = true;
    loadPlots().then((a) => on && setApi(a), (e) => on && setError(say(e)));
    return () => {
      on = false;
    };
  }, []);

  useEffect(() => {
    if (!given) return;
    setType(given.type);
    setFrom("given");
    setOptions(optionsOf(given));
  }, [given]);

  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const see = new ResizeObserver(() => setSize([Math.max(240, el.clientWidth), Math.max(200, el.clientHeight)]));
    see.observe(el);
    return () => see.disconnect();
  }, []);

  useEffect(() => {
    const key = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    addEventListener("keydown", key);
    return () => removeEventListener("keydown", key);
  }, [onClose]);

  const types = useMemo(() => api?.types() ?? [], [api]);
  const chosen = types.find((t) => t.id === type);

  // Stored bars, reloaded when the choice of symbols settles.
  const wanted = useDeferredValue(symbols);
  useEffect(() => {
    if (from !== "symbols") return;
    let on = true;
    setBars(null);
    const list = [...new Set(wanted.split(",").map((s) => s.trim()).filter(Boolean))];
    const load = async () => {
      if (!list.length) throw new Error("Type one or more stored symbols, separated by commas");
      if (list.length > 60) throw new Error("At most 60 symbols at once");
      const out = [];
      for (const name of list) {
        const e = entries.find((e) => !e.recording && nameOf(e).toLowerCase() === name.toLowerCase());
        if (!e) throw new Error(`${name} is not in your stored data`);
        out.push({ name: nameOf(e), data: (await loadShown(entries, e.symbol, timeframe)).data });
      }
      return barRows(out, Math.max(2, last || 0));
    };
    const wait = setTimeout(() => load().then((b) => on && (setBars(b), setError(null)), (e) => on && setError(say(e))), 250);
    return () => {
      on = false;
      clearTimeout(wait);
    };
  }, [from, wanted, timeframe, last, entries]);

  const pasted = useMemo(() => {
    if (from !== "table" || !table.trim()) return null;
    try {
      const data = parseTable(table);
      return { data, columns: columnsOf(data) };
    } catch (e) {
      return { error: say(e) };
    }
  }, [from, table]);

  const spec = useMemo<PlotSpec | { error: string } | null>(() => {
    if (!chosen) return null;
    let more: Record<string, unknown> = {};
    if (options.trim()) {
      try {
        more = JSON.parse(options) as Record<string, unknown>;
      } catch {
        return { error: 'The options are not valid JSON, for example {"horizontal": true}' };
      }
    }
    const look = { theme, width: size[0], height: size[1] };
    if (from === "example") return { ...chosen.example, ...more, ...look };
    if (from === "given") return given ? { ...more, type: chosen.id, data: given.data, ...look } : null;
    if (from === "symbols") return bars && { title: chosen.name, ...more, type: chosen.id, data: bars, ...look };
    if (!pasted) return { error: "Paste a table: a row of names, then the values. Copying from a spreadsheet works." };
    if ("error" in pasted) return { error: pasted.error! };
    const named = Object.fromEntries(Object.entries(parts).filter(([, v]) => v && pasted.columns.includes(v)));
    return { ...named, ...more, type: chosen.id, data: pasted.data, ...look };
  }, [chosen, from, options, theme, size, given, bars, pasted, parts]);

  const drawn = useMemo<{ scene?: PlotScene; error?: string }>(() => {
    if (!api || !spec) return {};
    if ("error" in spec) return { error: spec.error as string };
    try {
      return { scene: api.draw(spec as PlotSpec) };
    } catch (e) {
      return { error: say(e) };
    }
  }, [api, spec]);

  useEffect(() => {
    setTip(null);
    if (canvas.current && drawn.scene) paintPlot(canvas.current, drawn.scene);
  }, [drawn]);

  const pick = (id: string) => {
    const t = types.find((t) => t.id === id);
    setType(id);
    setOptions("");
    // Price charts want symbols; the others can't use them as readily.
    if (from === "given" || (from === "symbols" && !t?.fromBars)) setFrom("example");
    if (t?.fromBars && from !== "symbols" && from !== "table" && names.length) setFrom("symbols");
  };

  const groups = useMemo(() => {
    const q = find.trim().toLowerCase();
    const out = new Map<string, typeof types>();
    for (const t of types) {
      if (q && !`${t.name} ${t.group} ${t.about}`.toLowerCase().includes(q)) continue;
      out.set(t.group, [...(out.get(t.group) ?? []), t]);
    }
    return [...out];
  }, [types, find]);

  const file = `${chosen?.id ?? "chart"}`;
  const savePng = () => {
    if (!drawn.scene) return;
    const c = document.createElement("canvas");
    paintPlot(c, drawn.scene, 2);
    c.toBlob((b) => b && saveFile(`${file}.png`, b, "image/png"));
  };
  const ready = !!(api && drawn.scene && spec && !("error" in spec));
  const wrong = error && from === "symbols" ? error : drawn.error ?? (api ? null : error);

  return (
    <div className="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="options-modal plots" role="dialog" aria-label="Charts">
        <div className="opt-head">
          <b>Charts</b>
          <span className="plots-save">
            <button disabled={!ready} onClick={savePng}>PNG</button>
            <button disabled={!ready} onClick={() => saveFile(`${file}.svg`, api!.svg(spec as PlotSpec), "image/svg+xml")}>SVG</button>
            <button onClick={onClose}>Close</button>
          </span>
        </div>
        <div className="plots-body">
          <nav aria-label="Chart types">
            <input type="search" placeholder={types.length ? `Find in ${types.length} charts` : "Loading…"} aria-label="Find a chart type" value={find} onChange={(e) => setFind(e.target.value)} />
            <div className="plots-list">
              {groups.map(([group, list]) => (
                <div key={group}>
                  <h4>{group}</h4>
                  {list.map((t) => (
                    <button key={t.id} className={t.id === chosen?.id ? "on" : ""} title={t.about} aria-pressed={t.id === chosen?.id} onClick={() => pick(t.id)}>
                      {t.name}
                    </button>
                  ))}
                </div>
              ))}
              {types.length > 0 && !groups.length && <p className="opt-note">Nothing matches.</p>}
            </div>
          </nav>
          <section>
            <div className="opt-controls">
              <label>
                Data
                <select value={from} onChange={(e) => (setFrom(e.target.value as From), setError(null))}>
                  {given && <option value="given">From the assistant</option>}
                  <option value="example">Example</option>
                  <option value="symbols" disabled={!names.length}>Stored symbols</option>
                  <option value="table">Pasted table</option>
                </select>
              </label>
              {from === "symbols" && (
                <>
                  <label className="grow">
                    Symbols
                    <input type="text" list="plots-symbols" value={symbols} placeholder="RELIANCE, TCS" onChange={(e) => setSymbols(e.target.value)} />
                    <datalist id="plots-symbols">{names.map((n) => <option key={n} value={symbols.includes(",") ? `${symbols.slice(0, symbols.lastIndexOf(",") + 1)} ${n}` : n} />)}</datalist>
                  </label>
                  <label>
                    Bar
                    <select value={timeframe} onChange={(e) => setTimeframe(e.target.value)}>
                      {["1m", "5m", "15m", "1h", "1d", "1w", "1M"].map((t) => <option key={t}>{t}</option>)}
                    </select>
                  </label>
                  <label>
                    Bars
                    <input type="number" min={2} max={20000} value={last} onChange={(e) => setLast(Math.min(20000, Number(e.target.value)))} />
                  </label>
                </>
              )}
              {from === "table" && pasted && "columns" in pasted &&
                PARTS.map((p) => (
                  <label key={p}>
                    {p}
                    <select value={parts[p] ?? ""} onChange={(e) => setParts((v) => ({ ...v, [p]: e.target.value }))}>
                      <option value="">auto</option>
                      {pasted.columns!.map((c) => <option key={c}>{c}</option>)}
                    </select>
                  </label>
                ))}
            </div>
            {from === "table" && <textarea className="plots-paste" aria-label="Table" rows={4} spellCheck={false} placeholder={"month,sales\nJan,120\nFeb,150"} value={table} onChange={(e) => setTable(e.target.value)} />}
            <div className="plots-canvas" ref={box}>
              <canvas
                ref={canvas}
                hidden={!drawn.scene}
                role="img"
                aria-label={chosen ? `${chosen.name} chart` : "Chart"}
                style={{ width: size[0], height: size[1] }}
                onMouseMove={(e) => {
                  const r = e.currentTarget.getBoundingClientRect();
                  const [x, y] = [e.clientX - r.left, e.clientY - r.top];
                  const text = drawn.scene && plotTip(drawn.scene, x, y);
                  setTip(text ? { x, y, text } : null);
                }}
                onMouseLeave={() => setTip(null)}
              />
              {tip && (
                <div className="plots-tip" style={{ left: tip.x > size[0] / 2 ? undefined : tip.x + 14, right: tip.x > size[0] / 2 ? size[0] - tip.x + 14 : undefined, top: Math.min(tip.y + 10, size[1] - 70) }}>
                  {tip.text}
                </div>
              )}
              {wrong && <p className="opt-error" role="alert">{wrong}</p>}
            </div>
            {drawn.scene?.notes.map((n) => <p key={n} className="opt-note">{n}</p>)}
            {chosen && (
              <details>
                <summary>{chosen.about} <span className="opt-note">Reads: {chosen.needs}.</span></summary>
                <textarea aria-label="Options as JSON" rows={3} spellCheck={false} placeholder='Options as JSON, for example {"title": "Sales", "horizontal": true}' value={options} onChange={(e) => setOptions(e.target.value)} />
              </details>
            )}
          </section>
        </div>
      </div>
    </div>
  );
}
