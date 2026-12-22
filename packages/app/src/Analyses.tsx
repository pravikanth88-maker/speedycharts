// The analyses panel: save the drawings as an analysis, add revisions, look back at any of
// them, follow targets, play what happened, publish and share. The format and its logic
// are in `analysis.ts`.
import { useEffect, useMemo, useRef, useState } from "react";
import type { BarData, ChartHandle, ChartLook, Drawing, DrawingDocument, } from "@speedycharts/chart";
import type { FullSpec } from "./Indicators";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { addAlert } from "./alerts";
import { addDrawings, addRevision, diffDocs, diffView, latest, levelStatus, locked, makePattern, parseAnalysis, placePattern, serializeAnalysis, type Analysis, type LevelKind, type LevelStatus, type Pattern, type TrackedLevel } from "./analysis";
import { currentDrawings, docDelete, docList, docPut, loadShown, nativeTimeframe, saveDrawings, saveFile, seriesOf, type DataEntry } from "./data";
import { getPrefs, setPrefs, usePrefs } from "./prefs";
import type { Basis } from "./series";
import { ShareDialog } from "./Share";
import { barDate, isIntraday } from "./story";

/** What a chart shows instead of the working drawings. */
export interface AnalysisView {
  /** The chart it belongs to. */
  symbol: string;
  label: string;
  /** In traded prices. */
  doc: DrawingDocument;
  story?: { analysis: Analysis; at: number };
}

interface Saved {
  analysis: Analysis;
  /** From someone else's file: not the user's own work. */
  imported: boolean;
  /** Symbol chosen here when the file's instrument is not in the data. */
  symbol: string | null;
}

export interface StyleTemplate {
  look: Pick<ChartLook, "style" | "scale" | "volume" | "theme">;
  indicators: FullSpec[];
}

interface Props {
  entries: DataEntry[];
  symbol: string;
  timeframe: string;
  drawKey: string;
  selected: Drawing | null;
  chart: () => ChartHandle | null;
  visible: () => [number, number] | null;
  last: number | undefined;
  view: AnalysisView | null;
  onView: (v: AnalysisView | null) => void;
  onOpen: (symbol: string, timeframe: string, range: [number, number] | null) => void;
  style: StyleTemplate;
  onStyle: (s: StyleTemplate) => void;
  onMessage: (text: string) => void;
  onClose: () => void;
}

const FOLDER_EXT = ".fcanalysis";
const fileName = (a: Analysis) => `${a.title.replace(/[^\w.-]+/g, "_").slice(0, 60)}-${a.id.replace(/[^\w-]+/g, "").slice(0, 8)}${FOLDER_EXT}`;

/** `a` with the revisions only `b` has. */
function merge(a: Analysis, b: Analysis): Analysis {
  const key = (r: Analysis["revisions"][number]) => `${r.at}|${JSON.stringify(r.drawings)}`;
  const have = new Set(a.revisions.map(key));
  const extra = b.revisions.filter((r) => !have.has(key(r)));
  return extra.length ? { ...a, revisions: [...a.revisions, ...extra].sort((x, y) => Date.parse(x.at) - Date.parse(y.at)) } : a;
}

async function loadAll(): Promise<Saved[]> {
  const out = new Map<string, Saved>();
  for (const [, json] of await docList("analyses")) {
    try {
      const s = JSON.parse(json) as { analysis: unknown; imported?: boolean; symbol?: string };
      const analysis = parseAnalysis(JSON.stringify(s.analysis));
      out.set(analysis.id, { analysis, imported: s.imported === true, symbol: s.symbol ?? null });
    } catch (e) {
      console.warn("SpeedyCharts: a saved analysis could not be read:", e);
    }
  }
  const folder = getPrefs().analysisFolder;
  if (isTauri() && folder) {
    for (const [name, text] of await invoke<Array<[string, string]>>("analysis_folder_read", { folder })) {
      try {
        const analysis = parseAnalysis(text);
        const mine = out.get(analysis.id);
        out.set(analysis.id, mine ? { ...mine, analysis: merge(mine.analysis, analysis) } : { analysis, imported: false, symbol: null });
      } catch (e) {
        console.warn(`SpeedyCharts: ${name} could not be read:`, e);
      }
    }
  }
  return [...out.values()].sort((x, y) => latest(y.analysis).at.localeCompare(latest(x.analysis).at));
}

async function store(s: Saved): Promise<void> {
  await docPut("analyses", s.analysis.id, JSON.stringify(s));
  const folder = getPrefs().analysisFolder;
  if (isTauri() && folder) await invoke("analysis_folder_write", { folder, name: fileName(s.analysis), text: serializeAnalysis(s.analysis) });
}

const EMPTY: DrawingDocument = { version: 1, layers: [], drawings: [] };
const parseDoc = (json: string | null): DrawingDocument => (json ? (JSON.parse(json) as DrawingDocument) : EMPTY);
const day = (iso: string) => new Date(iso).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
const KIND_NAMES: Record<LevelKind, string> = { target: "Target", stop: "Stop", invalidation: "Invalidation" };
const STATE_NAMES: Record<LevelStatus["state"], string> = { open: "Open", hit: "Hit", broken: "Broken", missed: "Missed" };
const fmt = (v: number) => v.toLocaleString(undefined, { maximumFractionDigits: 2 });

export function AnalysesPanel(p: Props) {
  const { author } = usePrefs();
  const [list, setList] = useState<Saved[] | null>(null);
  const [openId, setOpenId] = useState<string | null>(null);
  const [title, setTitle] = useState("");
  const [note, setNote] = useState("");
  const [text, setText] = useState("");
  const [levels, setLevels] = useState<TrackedLevel[]>([]);
  const [at, setAt] = useState(0);
  const [bars, setBars] = useState<{ data: BarData; basis: Basis } | null>(null);
  const [sharing, setSharing] = useState(false);
  const [patterns, setPatterns] = useState<Pattern[]>([]);
  const [styles, setStyles] = useState<Array<[string, StyleTemplate]>>([]);
  const fileRef = useRef<HTMLInputElement>(null);
  const fail = (e: unknown) => p.onMessage(e instanceof Error ? e.message : String(e));

  const reload = () => loadAll().then(setList, fail);
  const loadTemplates = async () => {
    const out: Pattern[] = [];
    const st: Array<[string, StyleTemplate]> = [];
    for (const [key, json] of await docList("templates")) {
      if (key.startsWith("pattern/")) out.push(JSON.parse(json) as Pattern);
      else if (key.startsWith("style/")) st.push([key.slice(6), JSON.parse(json) as StyleTemplate]);
    }
    setPatterns(out);
    setStyles(st);
  };
  useEffect(() => {
    void reload();
    loadTemplates().catch(fail);
  }, []);

  const own = seriesOf(p.entries.find((e) => e.symbol === p.symbol))?.instrument;
  const symbolOf = (s: Saved): string | null => {
    if (s.symbol) return s.symbol;
    const { exchange, symbol } = s.analysis.instrument;
    const same = p.entries.filter((e) => (e.store?.instrument ?? e.symbol) === symbol && (!exchange || (e.store?.exchange ?? "").toLowerCase() === exchange));
    return (same.find((e) => e.symbol === symbol) ?? same[0])?.symbol ?? null;
  };
  const isHere = (s: Saved) => {
    const sym = symbolOf(s);
    return sym === p.symbol || (!!own && seriesOf(p.entries.find((e) => e.symbol === sym))?.instrument === own);
  };
  const open = list?.find((s) => s.analysis.id === openId) ?? null;
  const a = open?.analysis ?? null;
  const here = open !== null && isHere(open);

  const select = (s: Saved | null) => {
    p.onView(null);
    setOpenId(s?.analysis.id ?? null);
    const r = s && latest(s.analysis);
    setTitle(s?.analysis.title ?? "");
    setText(r?.text ?? "");
    setNote("");
    setLevels(r?.levels ?? []);
    setAt(s ? s.analysis.revisions.length - 1 : 0);
  };
  const show = (s: Saved) => {
    select(s);
    const sym = symbolOf(s);
    if (!sym) return;
    const r = latest(s.analysis);
    const range: [number, number] | null = r.view.to > r.view.from ? [r.view.from, r.view.to] : null;
    if (!isHere(s) || (r.view.timeframe && r.view.timeframe !== (p.timeframe || nativeTimeframe(p.entries, p.symbol)))) p.onOpen(sym, r.view.timeframe, range);
    else if (range) p.chart()?.setViewTimes(...range);
    if (s.imported) p.onView({ symbol: sym, label: `${s.analysis.title} (imported)`, doc: locked(r.drawings) });
  };

  // Bars of the analysis's own timeframe, to see what became of its levels.
  const tf = a ? latest(a).view.timeframe : "";
  useEffect(() => {
    setBars(null);
    if (!here || !a) return;
    let cancelled = false;
    loadShown(p.entries, p.symbol, tf).then((b) => !cancelled && setBars(b), () => {});
    return () => {
      cancelled = true;
    };
  }, [openId, here, p.symbol, p.entries, tf]);
  const index = a ? Math.min(at, a.revisions.length - 1) : 0;
  const statuses = useMemo(() => (a && bars ? levelStatus(a, index, bars.data, bars.basis) : []), [a, index, bars]);

  const update = async (s: Saved) => {
    await store(s);
    setList((l) => [s, ...(l ?? []).filter((x) => x.analysis.id !== s.analysis.id)]);
  };

  /** The drawings on the chart now, as a revision. */
  const revisionNow = async (words: string) => {
    const doc = parseDoc(await currentDrawings(p.drawKey));
    if (!doc.drawings.length) throw new Error("There are no drawings to save yet");
    const { data } = await loadShown(p.entries, p.symbol, p.timeframe);
    const n = data.time.length;
    if (!n) throw new Error("The chart has no bars");
    const ids = new Set(doc.drawings.map((d) => d.id));
    const v = p.visible();
    return {
      at: new Date().toISOString(),
      note: words,
      text,
      view: { timeframe: p.timeframe || nativeTimeframe(p.entries, p.symbol) || "", from: Math.round(v?.[0] ?? 0), to: Math.round(v?.[1] ?? 0) },
      lastBar: { time: data.time[n - 1]!, close: data.close[n - 1]! },
      levels: levels.filter((l) => ids.has(l.drawing)),
      drawings: doc,
    };
  };
  const save = async () => {
    const revision = await revisionNow(note.trim() || (a ? "" : "First version"));
    let s: Saved;
    if (open) s = { ...open, analysis: addRevision({ ...open.analysis, title: title.trim() || open.analysis.title }, revision) };
    else {
      const entry = p.entries.find((e) => e.symbol === p.symbol);
      s = {
        analysis: {
          type: "speedycharts.analysis",
          version: 1,
          id: crypto.randomUUID(),
          title: title.trim() || `${p.symbol} analysis`,
          author,
          tags: [],
          instrument: { exchange: (entry?.store?.exchange ?? "").toLowerCase(), symbol: entry?.store?.instrument ?? p.symbol },
          revisions: [revision],
        },
        imported: false,
        symbol: null,
      };
    }
    await update(s);
    select(s);
    p.onMessage(`Saved ${s.analysis.title}, version ${s.analysis.revisions.length}`);
  };

  const viewAt = (i: number) => {
    if (!a) return;
    setAt(i);
    const r = a.revisions[i]!;
    p.onView({ symbol: p.symbol, label: `${a.title}, as of ${day(r.at)}`, doc: locked(r.drawings) });
  };
  const compare = () => {
    if (!a || index < 1) return;
    const [from, to] = [a.revisions[index - 1]!.drawings, a.revisions[index]!.drawings];
    p.onView({ symbol: p.symbol, label: "Changes: green added, red removed, amber moved", doc: diffView(from, to) });
  };
  /** Bring a revision's drawings back; what is on the chart is saved first. */
  const restore = async () => {
    if (!open || !a) return;
    const old = a.revisions[index]!;
    const now = parseDoc(await currentDrawings(p.drawKey));
    if (now.drawings.length) await update({ ...open, analysis: addRevision(a, await revisionNow(`Before going back to ${day(old.at)}`)) });
    p.onView(null);
    await saveDrawings(p.drawKey, JSON.stringify(old.drawings));
  };
  const accept = async () => {
    if (!a) return;
    const mine = parseDoc(await currentDrawings(p.drawKey));
    p.onView(null);
    await saveDrawings(p.drawKey, JSON.stringify(addDrawings(mine, a.revisions[index]!.drawings, a.author || a.title)));
    p.onMessage("Added to your drawings, on layers of their own");
  };
  const play = () => {
    if (!a) return;
    p.onView({ symbol: p.symbol, label: "", doc: locked(a.revisions[index]!.drawings), story: { analysis: a, at: index } });
  };

  const track = (kind: LevelKind) => {
    const d = p.selected;
    if (!d) return;
    setLevels((l) => [...l.filter((x) => x.drawing !== d.id), { drawing: d.id, kind }]);
  };

  const importFile = async (f: File | undefined) => {
    if (!f) return;
    const analysis = parseAnalysis(await f.text());
    const mine = list?.find((s) => s.analysis.id === analysis.id);
    const s: Saved = mine ? { ...mine, analysis: merge(mine.analysis, analysis) } : { analysis, imported: true, symbol: null };
    await update(s);
    show(s);
  };

  const publish = async (kind: "png" | "svg") => {
    const chart = p.chart();
    if (!chart) return;
    const picture = await chart.capture();
    const dpr = devicePixelRatio || 1;
    const dark = document.documentElement.dataset.theme !== "light";
    const b = bars?.data ?? (await loadShown(p.entries, p.symbol, p.timeframe)).data;
    const n = b.time.length;
    const date = n ? barDate(b.time[n - 1]!, b.utcOffsetSecs, isIntraday(b.time)) : "";
    const head = a?.title ?? (title.trim() || p.symbol);
    const line = [p.symbol, p.timeframe || nativeTimeframe(p.entries, p.symbol), n ? `price on ${date}: ${fmt(b.close[n - 1]!)}` : "", a?.author || author, "SpeedyCharts"].filter(Boolean).join(" · ");
    const [w, h] = [picture.width / dpr, picture.height / dpr];
    const top = 56;
    const [bg, ink, muted] = dark ? ["#0f1115", "#e6e8ec", "#a4abb8"] : ["#ffffff", "#1c1f26", "#5d6470"];
    const canvas = new OffscreenCanvas(picture.width, picture.height + (kind === "png" ? Math.round(top * dpr) : 0));
    const ctx = canvas.getContext("2d")!;
    ctx.fillStyle = bg;
    ctx.fillRect(0, 0, canvas.width, canvas.height);
    ctx.drawImage(picture, 0, canvas.height - picture.height);
    picture.close();
    const name = `${head}_${date}`;
    if (kind === "png") {
      ctx.scale(dpr, dpr);
      ctx.textBaseline = "middle";
      ctx.font = '600 17px system-ui, "Segoe UI", sans-serif';
      ctx.fillStyle = ink;
      ctx.fillText(head, 14, 20);
      ctx.font = '12px system-ui, "Segoe UI", sans-serif';
      ctx.fillStyle = muted;
      ctx.fillText(line, 14, 42);
      return saveFile(`${name}.png`, await canvas.convertToBlob({ type: "image/png" }), "image/png");
    }
    const png = new Uint8Array(await (await canvas.convertToBlob({ type: "image/png" })).arrayBuffer());
    let bin = "";
    for (let i = 0; i < png.length; i += 32_768) bin += String.fromCharCode(...png.subarray(i, i + 32_768));
    const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
    const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h + top}" viewBox="0 0 ${w} ${h + top}" font-family="system-ui, 'Segoe UI', sans-serif"><title>${esc(head)}</title><rect width="100%" height="100%" fill="${bg}"/><text x="14" y="26" font-size="17" font-weight="600" fill="${ink}">${esc(head)}</text><text x="14" y="46" font-size="12" fill="${muted}">${esc(line)}</text><image y="${top}" width="${w}" height="${h}" href="data:image/png;base64,${btoa(bin)}"/></svg>`;
    saveFile(`${name}.svg`, svg, "image/svg+xml");
  };

  const savePattern = async () => {
    const chart = p.chart();
    const name = prompt("Name of the pattern")?.trim();
    if (!chart || !name) return;
    const all = p.selected ? [p.selected] : parseDoc(await currentDrawings(p.drawKey)).drawings;
    const made = await makePattern(name, all, chart.indexOf);
    await docPut("templates", `pattern/${name}`, JSON.stringify(made));
    await loadTemplates();
  };
  const stamp = async (pattern: Pattern) => {
    const chart = p.chart();
    if (!chart || !p.last) throw new Error("The chart has no price yet");
    for (const d of await placePattern(pattern, null, p.last, chart.indexOf, chart.timeAt)) chart.drawing({ op: "paste", drawing: JSON.stringify({ ...d, id: 0, layer: 0 }) });
  };
  const saveStyle = async () => {
    const name = prompt("Name of the style (chart type, colours and indicators)")?.trim();
    if (!name) return;
    await docPut("templates", `style/${name}`, JSON.stringify(p.style));
    await loadTemplates();
  };

  const mine = (list ?? []).filter(isHere);
  const others = (list ?? []).filter((s) => !isHere(s));
  const row = (s: Saved) => (
    <button key={s.analysis.id} className="an-row" onClick={() => show(s)}>
      <b>{s.analysis.title}</b>
      <span>
        {s.analysis.instrument.symbol} · {day(latest(s.analysis).at)}
        {s.analysis.revisions.length > 1 ? ` · ${s.analysis.revisions.length} versions` : ""}
        {s.imported ? " · imported" : ""}
      </span>
    </button>
  );
  const r = a?.revisions[index];
  const diff = a && index > 0 ? diffDocs(a.revisions[index - 1]!.drawings, a.revisions[index]!.drawings) : null;
  const unresolved = open && !symbolOf(open);
  const level = (l: TrackedLevel) => levels.find((x) => x.drawing === l.drawing);

  return (
    <aside className="watchlist analyses" aria-label="Analyses">
      <div className="wl-head">
        {open ? <button onClick={() => select(null)}>← All</button> : <strong>Analyses</strong>}
        <span className="spacer" />
        <button onClick={() => fileRef.current?.click()}>Import</button>
        <button className="icon" aria-label="Close analyses" onClick={p.onClose}>
          ✕
        </button>
      </div>
      <div className="an-body">
        {!open && (
          <>
            {list && !list.length && <p className="opt-note">Draw on the chart, then save the drawings here. Every save is kept, so you can look back at what you thought and see what happened since.</p>}
            {mine.map(row)}
            {others.length > 0 && <h4>Other instruments</h4>}
            {others.map(row)}
          </>
        )}

        {unresolved && (
          <label>
            {a!.instrument.symbol} is not in your data. Show it on
            <select value="" onChange={(e) => e.target.value && void update({ ...open!, symbol: e.target.value }).then(() => show({ ...open!, symbol: e.target.value }), fail)}>
              <option value="">Choose a symbol…</option>
              {p.entries.map((e) => (
                <option key={e.symbol}>{e.symbol}</option>
              ))}
            </select>
          </label>
        )}

        {a && r && here && (
          <section>
            {a.revisions.length > 1 && (
              <label>
                As of {day(r.at)}
                <input type="range" min={0} max={a.revisions.length - 1} value={index} aria-valuetext={day(r.at)} onChange={(e) => viewAt(Number(e.target.value))} />
              </label>
            )}
            <div className="opt-note">
              Version {index + 1} of {a.revisions.length}
              {r.note ? `: ${r.note}` : ""}
              {diff && ` (${[diff.added.length && `${diff.added.length} added`, diff.removed.length && `${diff.removed.length} removed`, diff.moved.length && `${diff.moved.length} moved`, diff.changed.length && `${diff.changed.length} restyled`].filter(Boolean).join(", ") || "same drawings"})`}
            </div>
            <div className="an-buttons">
              {!p.view && <button onClick={() => viewAt(index)}>Show as saved</button>}
              {index > 0 && <button onClick={compare}>Show changes</button>}
              <button className="on" onClick={play}>
                Play what happened
              </button>
              {open.imported ? <button onClick={() => void accept().catch(fail)}>Add to my drawings</button> : p.view && !p.view.story && index < a.revisions.length - 1 && <button onClick={() => void restore().catch(fail)}>Go back to this version</button>}
              <button onClick={() => setSharing(true)}>Share…</button>
              <button onClick={() => saveFile(fileName(a), serializeAnalysis(a), "application/json")}>Export</button>
            </div>
          </section>
        )}

        {a && statuses.length > 0 && (
          <section>
            <h4>Levels</h4>
            {statuses.map((s) => (
              <div key={s.level.drawing} className="an-level">
                <span>
                  {s.name || KIND_NAMES[s.level.kind]} <b>{s.low === s.high ? fmt(s.low) : `${fmt(s.low)} to ${fmt(s.high)}`}</b>
                </span>
                <span className={`an-state ${s.state}`}>
                  {STATE_NAMES[s.state]}
                  {s.when !== null && bars && ` ${barDate(s.when, bars.data.utcOffsetSecs, isIntraday(bars.data.time))}`}
                </span>
                {s.state === "open" && p.last !== undefined && (
                  <button
                    title="Tell me when the price gets there"
                    onClick={() => {
                      const near = p.last! < s.low ? s.low : s.high;
                      addAlert(p.drawKey, near, p.last!, s.name || KIND_NAMES[s.level.kind]);
                      p.onMessage(`Alert set at ${fmt(near)}`);
                    }}
                  >
                    Alert
                  </button>
                )}
              </div>
            ))}
          </section>
        )}

        {!p.view && (!a || (here && !open?.imported)) && (
          <section>
            <h4>{a ? "Save a new version" : "Save this chart's drawings"}</h4>
            <input aria-label="Title" placeholder={`${p.symbol} analysis`} value={title} maxLength={200} onChange={(e) => setTitle(e.target.value)} />
            {a && <input aria-label="What changed" placeholder="What changed?" value={note} maxLength={500} onChange={(e) => setNote(e.target.value)} />}
            <textarea aria-label="Notes" placeholder="Notes" rows={4} value={text} onChange={(e) => setText(e.target.value)} />
            {p.selected ? (
              <div className="an-buttons">
                Follow the selected drawing as
                {(Object.keys(KIND_NAMES) as LevelKind[]).map((k) => (
                  <button key={k} className={level({ drawing: p.selected!.id, kind: k })?.kind === k ? "on" : ""} onClick={() => track(k)}>
                    {KIND_NAMES[k]}
                  </button>
                ))}
                {level({ drawing: p.selected.id, kind: "target" }) && <button onClick={() => setLevels((l) => l.filter((x) => x.drawing !== p.selected!.id))}>None</button>}
              </div>
            ) : (
              <p className="opt-note">Select a line or zone to follow it as a target, stop or invalidation. {levels.length > 0 && `Following ${levels.length}.`}</p>
            )}
            <label>
              Author <input value={author} maxLength={100} placeholder="optional" onChange={(e) => setPrefs({ author: e.target.value })} />
            </label>
            <div className="an-buttons">
              <button className="on" onClick={() => void save().catch(fail)}>
                {a ? "Save version" : "Save analysis"}
              </button>
              {a && (
                <button
                  className="danger"
                  onClick={() => {
                    if (!confirm(`Delete "${a.title}" and its ${a.revisions.length} versions? This cannot be undone. The drawings on the chart stay.`)) return;
                    const folder = getPrefs().analysisFolder;
                    docDelete("analyses", a.id)
                      .then(() => (isTauri() && folder ? invoke("analysis_folder_delete", { folder, id: a.id }) : undefined))
                      .then(() => {
                        select(null);
                        return reload();
                      })
                      .catch(fail);
                  }}
                >
                  Delete
                </button>
              )}
            </div>
          </section>
        )}
        {a && open?.imported && (
          <button className="danger" onClick={() => confirm(`Remove the imported analysis "${a.title}"?`) && docDelete("analyses", a.id).then(() => (select(null), reload()), fail)}>
            Remove
          </button>
        )}

        <section>
          <h4>Picture of the chart</h4>
          <div className="an-buttons">
            <button onClick={() => void publish("png").catch(fail)}>PNG</button>
            <button onClick={() => void publish("svg").catch(fail)}>SVG</button>
          </div>
        </section>
        <section>
          <h4>Templates</h4>
          {patterns.map((t) => (
            <div key={t.name} className="an-level">
              <span>{t.name}</span>
              <button title="Place it at the last bar and price" onClick={() => void stamp(t).catch(fail)}>
                Place
              </button>
              <button aria-label={`Delete the pattern ${t.name}`} onClick={() => confirm(`Delete the pattern "${t.name}"?`) && docDelete("templates", `pattern/${t.name}`).then(loadTemplates).catch(fail)}>
                ×
              </button>
            </div>
          ))}
          {styles.map(([name, s]) => (
            <div key={name} className="an-level">
              <span>{name} (style)</span>
              <button onClick={() => p.onStyle(s)}>Apply</button>
              <button aria-label={`Delete the style ${name}`} onClick={() => confirm(`Delete the style "${name}"?`) && docDelete("templates", `style/${name}`).then(loadTemplates).catch(fail)}>
                ×
              </button>
            </div>
          ))}
          <div className="an-buttons">
            <button onClick={() => void savePattern().catch(fail)}>{p.selected ? "Save selected drawing" : "Save drawings as a pattern"}</button>
            <button onClick={() => void saveStyle().catch(fail)}>Save this style</button>
          </div>
        </section>
      </div>
      <input
        ref={fileRef}
        type="file"
        accept=".fcanalysis,.json"
        hidden
        onChange={(e) => {
          void importFile(e.target.files?.[0]).catch(fail);
          e.target.value = "";
        }}
      />
      {sharing && a && bars && <ShareDialog analysis={a} at={index} bars={bars.data} basis={bars.basis} entry={p.entries.find((e) => e.symbol === p.symbol)} indicators={p.style.indicators} look={p.style.look} onClose={() => setSharing(false)} />}
    </aside>
  );
}
