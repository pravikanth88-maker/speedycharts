// Analyses: drawings kept as versioned work (docs/formats/fcanalysis.md). This file holds
// the format and its logic; storage and the panel are in `Analyses.tsx`.
//
// Every save adds a revision and none is ever changed. Prices are as traded, so a later
// split moves old drawings with the chart.
import type { BarData, Drawing, DrawingDocument } from "@speedycharts/chart";
import { toShown, type Basis } from "./series";

export type LevelKind = "target" | "stop" | "invalidation";

/** A drawing followed as a target, stop or invalidation. Its price is the drawing's. */
export interface TrackedLevel {
  drawing: number;
  kind: LevelKind;
}

export interface Revision {
  /** When it was saved, ISO 8601. */
  at: string;
  /** What changed, in a few words. */
  note: string;
  /** The analysis in words (Markdown). */
  text: string;
  view: { timeframe: string; from: number; to: number };
  /** The newest bar then: its time (UTC seconds) and close. Everything later came after. */
  lastBar: { time: number; close: number };
  levels: TrackedLevel[];
  drawings: DrawingDocument;
}

export interface Analysis {
  type: "speedycharts.analysis";
  version: 1;
  id: string;
  title: string;
  author: string;
  tags: string[];
  instrument: { exchange: string; symbol: string };
  /** Oldest first; never empty. */
  revisions: Revision[];
}

const isObject = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);
const num = (v: unknown, or: number) => (typeof v === "number" && Number.isFinite(v) ? v : or);
const str = (v: unknown, max: number) => (typeof v === "string" ? v.slice(0, max) : "");
const KINDS: LevelKind[] = ["target", "stop", "invalidation"];

function parseDoc(v: unknown): DrawingDocument | null {
  if (!isObject(v) || !Array.isArray(v.layers) || !Array.isArray(v.drawings)) return null;
  const good = v.drawings.every(
    (d) => isObject(d) && typeof d.id === "number" && typeof d.kind === "string" && Array.isArray(d.points) && d.points.every((p) => isObject(p) && Number.isFinite(p.time) && Number.isFinite(p.price)),
  );
  return good && v.layers.every((l) => isObject(l) && typeof l.id === "number") ? (v as unknown as DrawingDocument) : null;
}

/** An analysis from a file; throws with the reason when it isn't one. */
export function parseAnalysis(json: string): Analysis {
  let a: unknown;
  try {
    a = JSON.parse(json);
  } catch {
    throw new Error("This file is not JSON");
  }
  if (!isObject(a) || a.type !== "speedycharts.analysis") throw new Error("This file is not a SpeedyCharts analysis");
  if (a.version !== 1) throw new Error(`This analysis needs a newer SpeedyCharts (format ${String(a.version)})`);
  const inst = isObject(a.instrument) ? a.instrument : {};
  if (!Array.isArray(a.revisions) || !a.revisions.length) throw new Error("The analysis has no revisions");
  const revisions = a.revisions.map((r: unknown, i): Revision => {
    const doc = isObject(r) ? parseDoc(r.drawings) : null;
    if (!isObject(r) || !doc || !Number.isFinite(Date.parse(String(r.at)))) throw new Error(`Revision ${i + 1} of the analysis is damaged`);
    const view = isObject(r.view) ? r.view : {};
    const last = isObject(r.lastBar) ? r.lastBar : {};
    const levels = Array.isArray(r.levels) ? r.levels : [];
    return {
      at: String(r.at),
      note: str(r.note, 500),
      text: str(r.text, 100_000),
      view: { timeframe: str(view.timeframe, 8), from: num(view.from, 0), to: num(view.to, 0) },
      lastBar: { time: num(last.time, Date.parse(String(r.at)) / 1000), close: num(last.close, 0) },
      levels: levels.filter((l): l is TrackedLevel => isObject(l) && typeof l.drawing === "number" && KINDS.includes(l.kind as LevelKind)).map((l) => ({ drawing: l.drawing, kind: l.kind })),
      drawings: doc,
    };
  });
  revisions.sort((x, y) => Date.parse(x.at) - Date.parse(y.at));
  return {
    type: "speedycharts.analysis",
    version: 1,
    id: str(a.id, 80) || crypto.randomUUID(),
    title: str(a.title, 200) || "Untitled",
    author: str(a.author, 200),
    tags: Array.isArray(a.tags) ? a.tags.filter((t): t is string => typeof t === "string").slice(0, 50) : [],
    instrument: { exchange: str(inst.exchange, 40), symbol: str(inst.symbol, 80) },
    revisions,
  };
}

/** The file: same content, same text, so versions compare line by line. */
export function serializeAnalysis(a: Analysis): string {
  // Our own objects are always built in the same order; drawings from the engine too. The
  // fields an import may bring in another order are the ones parsed above.
  const clean = parseAnalysis(JSON.stringify(a));
  return `${JSON.stringify(clean, null, 2)}\n`;
}

/** A copy with one more revision. The older ones are kept as they are. */
export function addRevision(a: Analysis, r: Revision): Analysis {
  return { ...a, revisions: [...a.revisions, r] };
}

export const latest = (a: Analysis): Revision => a.revisions[a.revisions.length - 1]!;

/** Index of the revision that stood at `time` (ms); the first when it is earlier than all. */
export function revisionAt(a: Analysis, time: number): number {
  let at = 0;
  a.revisions.forEach((r, i) => {
    if (Date.parse(r.at) <= time) at = i;
  });
  return at;
}

// Differences.

export interface Diff {
  added: Drawing[];
  removed: Drawing[];
  /** Same drawing, other points. */
  moved: Array<{ from: Drawing; to: Drawing }>;
  /** Same place, other look or text. */
  changed: Drawing[];
}

/** JSON with sorted keys, so field order never counts as a difference. */
function canonical(v: unknown): string {
  return JSON.stringify(v, (_, x: unknown) => (isObject(x) ? Object.fromEntries(Object.entries(x).sort(([p], [q]) => (p < q ? -1 : 1))) : x));
}

export function diffDocs(from: DrawingDocument, to: DrawingDocument): Diff {
  const old = new Map(from.drawings.map((d) => [d.id, d]));
  const out: Diff = { added: [], removed: [], moved: [], changed: [] };
  for (const d of to.drawings) {
    const o = old.get(d.id);
    old.delete(d.id);
    if (!o || o.kind !== d.kind) {
      out.added.push(d);
      if (o) out.removed.push(o);
    } else if (canonical(o.points) !== canonical(d.points)) out.moved.push({ from: o, to: d });
    else if (canonical(o) !== canonical(d)) out.changed.push(d);
  }
  out.removed.push(...old.values());
  return out;
}

const GREEN = "#26a69a";
const RED = "#ef5350";
const AMBER = "#f5a623";
const GREY = "#7b8190";

/** One document showing a difference: green added, red dashed removed, amber moved (old place dashed). */
export function diffView(from: DrawingDocument, to: DrawingDocument): DrawingDocument {
  const d = diffDocs(from, to);
  const added = new Set(d.added.map((x) => x.id));
  const moved = new Set(d.moved.map((x) => x.to.id));
  const paint = (x: Drawing, color: string, gone = false): Drawing => ({ ...x, color, ...(gone ? { params: { ...x.params, line: "dashed" as const } } : {}) });
  const drawings = [
    ...to.drawings.map((x) => paint(x, added.has(x.id) ? GREEN : moved.has(x.id) ? AMBER : GREY)),
    ...d.removed.map((x) => paint(x, RED, true)),
    ...d.moved.map((x) => paint(x.from, AMBER, true)),
  ].map((x, i) => ({ ...x, id: i + 1 }));
  return locked(mergeLayers(to, from, drawings));
}

/** `drawings` on the layers of `a`, plus those of `b` that `a` lacks. */
function mergeLayers(a: DrawingDocument, b: DrawingDocument, drawings: Drawing[]): DrawingDocument {
  const have = new Set(a.layers.map((l) => l.id));
  return { ...a, layers: [...a.layers, ...b.layers.filter((l) => !have.has(l.id))].map((l) => ({ ...l, visible: true })), drawings };
}

/** The document with every layer locked, for looking only. */
export function locked(doc: DrawingDocument): DrawingDocument {
  return { ...doc, layers: doc.layers.map((l) => ({ ...l, locked: true })) };
}

/** `mine` with the drawings of `theirs` added on layers of their own. */
export function addDrawings(mine: DrawingDocument, theirs: DrawingDocument, prefix: string): DrawingDocument {
  let layer = Math.max(0, ...mine.layers.map((l) => l.id));
  let id = Math.max(0, ...mine.drawings.map((d) => d.id));
  const used = theirs.layers.filter((l) => theirs.drawings.some((d) => d.layer === l.id));
  const to = new Map(used.map((l) => [l.id, ++layer]));
  return {
    ...mine,
    layers: [...mine.layers, ...used.map((l) => ({ ...l, id: to.get(l.id)!, name: `${prefix}: ${l.name}`, locked: false }))],
    drawings: [...mine.drawings, ...theirs.drawings.map((d) => ({ ...d, id: ++id, layer: to.get(d.layer) ?? mine.layers[0]?.id ?? 0 }))],
  };
}

// Tracked levels.

export interface LevelStatus {
  level: TrackedLevel;
  /** Its price, or both edges of a zone, on the prices shown. */
  low: number;
  high: number;
  /** Text of the drawing, if it has one. */
  name: string;
  /** Since when it has stood at this price (UTC seconds of the newest bar then). */
  since: number;
  /**
   * open: not reached; hit: a target reached; broken: a stop or invalidation reached;
   * missed: a target still open when a stop or invalidation was reached.
   */
  state: "open" | "hit" | "broken" | "missed";
  /** Bar on which that happened, UTC seconds. */
  when: number | null;
}

function edges(d: Drawing, basis: Basis): [number, number] | null {
  const p = d.points.map((x) => toShown(basis, x.time, x.price)).filter(Number.isFinite);
  return p.length ? [Math.min(...p), Math.max(...p)] : null;
}

/** The first revision, going back from `at`, since which the drawing and its role stayed the same. */
function standsSince(a: Analysis, at: number, level: TrackedLevel): number {
  const find = (i: number) => {
    const r = a.revisions[i]!;
    return r.levels.some((l) => l.drawing === level.drawing && l.kind === level.kind) ? r.drawings.drawings.find((d) => d.id === level.drawing) : undefined;
  };
  const now = canonical(find(at)?.points);
  let i = at;
  while (i > 0 && canonical(find(i - 1)?.points) === now) i--;
  return a.revisions[i]!.lastBar.time;
}

/**
 * What became of the levels of revision `at`, on bars and basis as shown. Only bars after
 * the one a level was saved on count. When a bar reaches both a stop and a target the stop
 * counts, since the order inside a bar is not known.
 */
export function levelStatus(a: Analysis, at: number, bars: Pick<BarData, "time" | "high" | "low" | "close">, basis: Basis): LevelStatus[] {
  const r = a.revisions[at]!;
  const n = bars.time.length;
  const all = r.levels.flatMap((level): LevelStatus[] => {
    const d = r.drawings.drawings.find((x) => x.id === level.drawing);
    const e = d && edges(d, basis);
    if (!d || !e) return [];
    const [low, high] = e;
    const since = standsSince(a, at, level);
    let i = 0;
    while (i < n && bars.time[i]! <= since) i++;
    const start = i > 0 ? bars.close[i - 1]! : n ? bars.close[0]! : NaN;
    let when: number | null = null;
    for (; i < n && when === null; i++) {
      // A level above is reached by a high, one below by a low; either edge of a zone counts.
      const reached = start < low ? bars.high[i]! >= low : start > high ? bars.low[i]! <= high : true;
      if (reached) when = bars.time[i]!;
    }
    return [{ level, low, high, name: d.text ?? "", since, state: when === null ? "open" : level.kind === "target" ? "hit" : "broken", when }];
  });
  const end = Math.min(Infinity, ...all.filter((s) => s.state === "broken").map((s) => s.when!));
  return all.map((s) => (s.level.kind === "target" && (s.when ?? Infinity) >= end && end < Infinity ? { ...s, state: "missed", when: end } : s));
}

// Pattern templates: drawings placed relative to one bar and its price.

export interface Pattern {
  type: "speedycharts.pattern";
  version: 1;
  name: string;
  /** Points as bars from the anchor and price as a multiple of the anchor's. */
  drawings: Array<Omit<Drawing, "points" | "id" | "layer"> & { points: Array<{ bars: number; ratio: number }> }>;
}

type IndexOf = (times: Array<number | null>) => Promise<number[]>;
type TimeAt = (indices: number[]) => Promise<number[]>;

/** The pattern of `drawings`, relative to the first point of the first one. */
export async function makePattern(name: string, drawings: Drawing[], indexOf: IndexOf): Promise<Pattern> {
  const points = drawings.flatMap((d) => d.points);
  const base = points[0];
  if (!base || !(base.price > 0)) throw new Error("Draw or select something first");
  const at = await indexOf(points.map((p) => p.time));
  let i = 0;
  return {
    type: "speedycharts.pattern",
    version: 1,
    name,
    drawings: drawings.map(({ id: _id, layer: _layer, ...d }) => ({ ...d, points: d.points.map((p) => ({ bars: at[i++]! - at[0]!, ratio: p.price / base.price })) })),
  };
}

/** The pattern's drawings with their anchor on the bar at `time` (null: the last) and `price`. */
export async function placePattern(p: Pattern, time: number | null, price: number, indexOf: IndexOf, timeAt: TimeAt): Promise<Array<Omit<Drawing, "id" | "layer">>> {
  const [at] = await indexOf([time]);
  const times = await timeAt(p.drawings.flatMap((d) => d.points.map((q) => at! + q.bars)));
  let i = 0;
  return p.drawings.map((d) => ({ ...d, points: d.points.map((q) => ({ time: times[i++]!, price: price * q.ratio })) }));
}
