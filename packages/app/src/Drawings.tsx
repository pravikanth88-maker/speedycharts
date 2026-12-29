// Drawing tools UI: the tool rail on the left of the chart (favourites, grouped
// flyouts built from the engine's tool catalog, utilities), the style bar of the
// selected drawing, and the layers panel. The chart engine does the drawing; this
// only sends commands and shows the state it reports.
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import {
  TOOL_CAPS,
  type DrawingCatalog,
  type DrawingCommand,
  type DrawingKind,
  type DrawingParams,
  type DrawingState,
  type DrawingToolDef,
  type LineCap,
  type LineStyle,
  type MagnetMode,
} from "@speedycharts/chart";

type Send = (c: DrawingCommand) => void;

const S = { fill: "none", stroke: "currentColor", strokeWidth: 1.6, strokeLinecap: "round", strokeLinejoin: "round" } as const;
const F = { fill: "currentColor", stroke: "none" } as const;
const dot = (cx: number, cy: number) => <circle cx={cx} cy={cy} r={1.9} fill="currentColor" stroke="none" />;

const ICONS: Record<DrawingKind | "cursor", ReactNode> = {
  cursor: <path {...S} d="M6 3.5l12 7.2-5.3 1.4-2.6 5.4z" />,
  trendline: (
    <>
      <path {...S} d="M5 19L19 5" />
      {dot(5, 19)}
      {dot(19, 5)}
    </>
  ),
  ray: (
    <>
      <path {...S} d="M5 19L21 3" />
      {dot(5, 19)}
      {dot(13, 11)}
    </>
  ),
  info_line: (
    <>
      <path {...S} d="M3 20L15 8" />
      <rect {...S} x={13} y={3} width={8} height={6} rx={1} />
      {dot(3, 20)}
    </>
  ),
  extended_line: (
    <>
      <path {...S} d="M2 22L22 2" />
      {dot(8.5, 15.5)}
      {dot(15.5, 8.5)}
    </>
  ),
  trend_angle: <path {...S} d="M4 19L19 5M4 19h16M12 19a8 8 0 00-2.3-5.6" />,
  horizontal_line: (
    <>
      <path {...S} d="M2 12h20" />
      {dot(12, 12)}
    </>
  ),
  horizontal_ray: (
    <>
      <path {...S} d="M8 12h14" />
      {dot(8, 12)}
    </>
  ),
  vertical_line: (
    <>
      <path {...S} d="M12 2v20" />
      {dot(12, 12)}
    </>
  ),
  cross_line: (
    <>
      <path {...S} d="M2 12h20M12 2v20" />
      {dot(12, 12)}
    </>
  ),
  parallel_channel: <path {...S} d="M3 15L15 4M9 20L21 9" />,
  fib_retracement: <path {...S} d="M3 5h18M3 10h18M3 14h18M3 19h18" />,
  fib_extension: <path {...S} d="M9 4h12M9 9h12M9 14h12M9 19h12M3 19L7 8" />,
  long_position: (
    <>
      <path {...S} d="M4 4h16v16H4zM4 13h16" />
      <path {...F} d="M4 4h16v9H4z" opacity={0.35} />
    </>
  ),
  short_position: (
    <>
      <path {...S} d="M4 4h16v16H4zM4 11h16" />
      <path {...F} d="M4 11h16v9H4z" opacity={0.35} />
    </>
  ),
  forecast: (
    <>
      <path {...S} strokeDasharray="2.5 2.5" d="M4 18L15 9" />
      <path {...S} d="M15 5h6v6h-6z" />
      {dot(4, 18)}
    </>
  ),
  path: <path {...S} d="M3 19l5-8 5 5 7-11M16 5h4v4" />,
  brush: <path {...S} d="M3 18c3-7 6 1 9-5s5-6 9-8" />,
  highlighter: <path {...S} strokeWidth={5} opacity={0.55} d="M4 17c4-5 7-1 10-5s4-5 6-6" />,
  arrow: <path {...S} d="M5 19L19 5M11 5h8v8" />,
  arrow_marker: <path {...F} d="M3 17.5l11-8-1.6-2.2L21 4l-2.6 8.3-1.6-2.2-11 8z" />,
  arrow_up: <path {...S} d="M12 4l6 7h-4v9h-4v-9H6z" />,
  arrow_down: <path {...S} d="M12 20l6-7h-4V4h-4v9H6z" />,
  rectangle: <rect {...S} x={4} y={6} width={16} height={12} rx={1} />,
  rotated_rectangle: <path {...S} d="M4 14l8-10 8 6-8 10z" />,
  circle: <circle {...S} cx={12} cy={12} r={8} />,
  ellipse: <ellipse {...S} cx={12} cy={12} rx={9.5} ry={6} />,
  triangle: <path {...S} d="M12 4l8.5 15h-17z" />,
  polyline: (
    <>
      <path {...S} d="M3 17l5-9 6 6 7-10" />
      {dot(3, 17)}
      {dot(8, 8)}
      {dot(14, 14)}
    </>
  ),
  arc: <path {...S} d="M3 19Q12 -1 21 19" />,
  text: <path {...S} d="M5 5.5h14M12 5.5V19M9 19h6" />,
  callout: <path {...S} d="M4 5h16v10H11l-4 4v-4H4z" />,
  note: <path {...S} d="M5 4h14v11l-5 5H5zM14 20v-5h5M8 9h8M8 13h4" />,
  comment: <path {...S} d="M6 5h12a3 3 0 013 3v5a3 3 0 01-3 3h-6l-5 4v-4H6a3 3 0 01-3-3V8a3 3 0 013-3z" />,
  price_label: <path {...S} d="M2.5 12L8 6h13.5v12H8zM11 12h7" />,
  price_note: (
    <>
      <path {...S} d="M4 20l6-6M10 5h11v9H10z" />
      {dot(4, 20)}
    </>
  ),
  pin: (
    <>
      <circle {...S} cx={12} cy={8} r={4.5} />
      <path {...S} d="M12 12.5V21" />
    </>
  ),
  signpost: <path {...S} d="M12 21V3M6 5h11l3 3-3 3H6z" />,
  flag: <path {...S} d="M6 21V4M6 4h12l-3 4 3 4H6" />,
  table: <path {...S} d="M3 5h18v14H3zM3 10h18M3 15h18M10 5v14" />,
  price_range: <path {...S} d="M12 4v16M9 7l3-3 3 3M9 17l3 3 3-3M5 4h14M5 20h14" />,
  date_range: <path {...S} d="M4 12h16M7 9l-3 3 3 3M17 9l3 3-3 3M4 5v14M20 5v14" />,
  date_price_range: <path {...S} d="M4 4h16v16H4zM12 7v10M7 12h10M10 9l2-2 2 2M15 10l2 2-2 2" />,
  regression_trend: <path {...S} d="M3 17L21 7M3 12L21 2M3 22L21 12" />,
  flat_channel: <path {...S} d="M3 18h18M3 13L21 4" />,
  disjoint_channel: <path {...S} d="M3 6l18 5M3 18l18-5" />,
  pitchfork: <path {...S} d="M3 13L21 8M8 5l13-1M8 20l13-6M8 5v15" />,
  schiff_pitchfork: <path {...S} d="M5 16L21 9M8 5l13 0M8 20l13-5M8 5v15M3 20l2-4" />,
  modified_schiff_pitchfork: <path {...S} d="M6 14L21 9M9 5l12 0M9 20l12-5M9 5v15M3 14h3" />,
  inside_pitchfork: <path {...S} d="M3 13L21 9M10 8l11-1M10 17l11-3M8 5v15" />,
  anchored_vwap: (
    <>
      <path {...S} d="M4 18c4-1 6-6 9-7s5-4 8-6M4 14v8" />
      {dot(4, 18)}
    </>
  ),
  fixed_range_volume_profile: <path {...S} d="M4 4v16M20 4v16M4 6h6M4 9h10M4 12h13M4 15h8M4 18h4" />,
  anchored_volume_profile: <path {...S} d="M4 4v16M4 6h6M4 9h10M4 12h14M4 15h8M4 18h4M4 4l2 2" />,
  fib_channel: <path {...S} d="M3 9L21 3M3 13L21 7M3 17L21 11M3 21L21 15" />,
  fib_time_zone: <path {...S} d="M3 3v18M6 3v18M9 3v18M13 3v18M20 3v18" />,
  trend_fib_time: <path {...S} d="M3 18l5-10 4 6M12 3v18M16 3v18M21 3v18" />,
  fib_speed_fan: <path {...S} d="M3 21L21 3M3 21L21 9M3 21L21 15M3 21L9 3M3 21L15 3" />,
  fib_speed_arcs: <path {...S} d="M20 20a6 6 0 00-6-6M20 20a10 10 0 00-10-10M20 20a15 15 0 00-15-15" />,
  fib_circles: (
    <>
      <circle {...S} cx={12} cy={12} r={3.5} />
      <circle {...S} cx={12} cy={12} r={6.5} />
      <circle {...S} cx={12} cy={12} r={9.5} />
    </>
  ),
  fib_spiral: <path {...S} d="M12 12a1.5 1.5 0 012 2 3 3 0 01-4 2 5 5 0 01-2-7 8 8 0 0111-1 11 11 0 012 10" />,
  fib_wedge: <path {...S} d="M3 20L21 6M3 20h18M10 20a7 7 0 00-1.5-4.4M16 20a13 13 0 00-2.8-8.1" />,
  pitchfan: <path {...S} d="M3 20L21 3M3 20L21 9M3 20L21 15M3 20L21 20" />,
  gann_box: <path {...S} d="M4 4h16v16H4zM4 9h16M4 15h16M9 4v16M15 4v16" />,
  gann_square: <path {...S} d="M4 4h16v16H4zM4 4l16 16M4 20L20 4M4 12h16M12 4v16" />,
  gann_square_fixed: <path {...S} d="M4 4h16v16H4zM4 4l16 16M4 20L20 4M17 7l3-3" />,
  gann_fan: <path {...S} d="M3 21L21 3M3 21L21 12M3 21L12 3M3 21L21 17M3 21L7 3" />,
  xabcd: <path {...S} d="M3 18L7 5l4 9 5-6 5 12M3 18l8-4M7 5l9 3" />,
  cypher: <path {...S} d="M3 16L8 6l3 7 6-10 4 15" />,
  abcd: <path {...S} d="M3 18L9 6l5 7 7-10" />,
  triangle_pattern: <path {...S} d="M3 4l5 15 4-11 4 8 3-5M3 4l18 8M8 19l13-7" />,
  three_drives: <path {...S} d="M2 20l4-6 2 3 4-8 2 3 4-8 2 3" />,
  head_shoulders: <path {...S} d="M2 18l4-7 3 4 3-11 3 11 3-4 4 7M5 15h15" />,
  elliott_impulse: <path {...S} d="M2 20l4-9 3 4 5-11 3 6 5-7" />,
  elliott_correction: <path {...S} d="M3 5l6 10 4-5 8 10" />,
  elliott_triangle: <path {...S} d="M2 5l4 13 4-10 4 7 3-5 3 4" />,
  elliott_double_combo: <path {...S} d="M3 5l5 9 4-5 8 11" />,
  elliott_triple_combo: <path {...S} d="M2 4l4 8 3-4 4 7 3-4 6 9" />,
  cyclic_lines: <path {...S} d="M4 3v18M10 3v18M16 3v18M22 3v18" />,
  time_cycles: <path {...S} d="M2 18a5 5 0 0110 0M12 18a5 5 0 0110 0M2 18h20" />,
  sine_line: <path {...S} d="M2 12c2.5-8 5.5-8 8 0s5.5 8 8 0 3-6 4-4" />,
  // M5b P2.
  bars_pattern: <path {...S} d="M4 16V9m4 9V6m4 10V11m4 6V7m4 11V10" />,
  ghost_feed: <path {...S} d="M3 16c3-4 6 2 9-4s6-2 9-5" strokeDasharray="3 2" />,
  sector: <path {...S} d="M5 19L19 19A14 14 0 0 0 11 6Z" />,
  supply_zone: <path {...S} d="M3 6h18v7H3zM3 16h18" />,
  demand_zone: <path {...S} d="M3 11h18v7H3zM3 8h18" />,
  idea_bookmark: <path {...S} d="M6 3h12v18l-6-4-6 4z" />,
  long_call: <path {...S} d="M3 16h8l10-9" />,
  short_put: <path {...S} d="M3 18l10-9h8" />,
  long_put: <path {...S} d="M3 8l10 9h8" />,
  short_call: <path {...S} d="M3 8h8l10 9" />,
  straddle: <path {...S} d="M3 7l9 10 9-10" />,
  strangle: <path {...S} d="M3 7l5 10h8l5-10" />,
  iron_condor: <path {...S} d="M2 16h4l3-8h6l3 8h4" />,
  vertical_spread: <path {...S} d="M3 16h5l8-8h5" />,
};

const COLORS = ["#0891b2", "#22b07d", "#ec5a72", "#ff9800", "#ab47bc", "#ffeb3b", "#90a4ae", "#ffffff"];
const NEXT_MAGNET: Record<MagnetMode, MagnetMode> = { off: "weak", weak: "strong", strong: "off" };
const FAV_KEY = "speedycharts.drawing.favourites";
const LAST_KEY = "speedycharts.drawing.lastTool";

function Icon({ children }: { children: ReactNode }) {
  return (
    <svg width={20} height={20} viewBox="0 0 24 24" aria-hidden="true">
      {children}
    </svg>
  );
}

const iconOf = (k: DrawingKind | "cursor") => ICONS[k] ?? ICONS.trendline;

/** "Trend line" for a tool id, from the catalog. */
export function toolName(catalog: DrawingCatalog | null, kind: string): string {
  return catalog?.tools.find((t) => t.id === kind)?.name ?? kind.replace(/_/g, " ");
}

function readJson<T>(key: string, fallback: T): T {
  try {
    const v = localStorage.getItem(key);
    return v ? (JSON.parse(v) as T) : fallback;
  } catch {
    return fallback;
  }
}

/** "Alt+Shift+R" for a key event (null without Alt). */
function shortcutOf(e: KeyboardEvent): string | null {
  if (!e.altKey || e.ctrlKey || e.metaKey) return null;
  const k = e.code.startsWith("Key") ? e.code.slice(3) : e.key.length === 1 ? e.key.toUpperCase() : null;
  return k ? `Alt+${e.shiftKey ? "Shift+" : ""}${k}` : null;
}

function typing(t: EventTarget | null): boolean {
  const el = t as HTMLElement | null;
  return !!el && (el.tagName === "INPUT" || el.tagName === "TEXTAREA" || el.tagName === "SELECT" || el.isContentEditable);
}

export function DrawingToolbar({
  state,
  catalog,
  send,
  layersOpen,
  onLayers,
}: {
  state: DrawingState | null;
  catalog: DrawingCatalog | null;
  send: Send;
  layersOpen: boolean;
  onLayers: () => void;
}) {
  const tool = state?.tool ?? "cursor";
  const magnet = state?.magnet ?? "off";
  const tools = catalog?.tools ?? [];
  const [favs, setFavs] = useState<string[] | null>(() => readJson<string[] | null>(FAV_KEY, null));
  const [last, setLast] = useState<Record<string, string>>(() => readJson(LAST_KEY, {}));
  const [open, setOpen] = useState<{ category: string; top: number } | null>(null);
  const navRef = useRef<HTMLElement>(null);
  const flyRef = useRef<HTMLDivElement>(null);
  const favourites = (favs ?? tools.filter((t) => t.favourite).map((t) => t.id))
    .map((id) => tools.find((t) => t.id === id))
    .filter((t): t is DrawingToolDef => !!t);

  const pick = (t: DrawingKind | "cursor") => {
    send({ op: "tool", tool: t === tool && t !== "cursor" ? "cursor" : t, keep: state?.keepTool ?? false });
    const def = tools.find((d) => d.id === t);
    if (def) {
      const next = { ...last, [def.category]: def.id };
      setLast(next);
      localStorage.setItem(LAST_KEY, JSON.stringify(next));
    }
    setOpen(null);
  };
  const toggleFav = (id: string) => {
    const cur: string[] = favourites.map((t) => t.id);
    const next = cur.includes(id) ? cur.filter((x) => x !== id) : [...cur, id];
    setFavs(next);
    localStorage.setItem(FAV_KEY, JSON.stringify(next));
  };

  // Alt shortcuts pick tools; Escape closes the flyout.
  const pickRef = useRef(pick);
  pickRef.current = pick;
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpen(null);
      if (typing(e.target)) return;
      const k = shortcutOf(e);
      const def = k && tools.find((t) => t.shortcut === k);
      if (def) {
        e.preventDefault();
        pickRef.current(def.id);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [tools]);
  // A click outside the flyout closes it.
  useEffect(() => {
    if (!open) return;
    const onDown = (e: PointerEvent) => {
      const t = e.target as Node;
      if (!flyRef.current?.contains(t) && !navRef.current?.contains(t)) setOpen(null);
    };
    window.addEventListener("pointerdown", onDown);
    return () => window.removeEventListener("pointerdown", onDown);
  }, [open]);

  const toggleCategory = (category: string, el: HTMLElement) => {
    if (open?.category === category) return setOpen(null);
    const base = navRef.current?.parentElement?.getBoundingClientRect().top ?? 0;
    setOpen({ category, top: el.getBoundingClientRect().top - base });
  };
  const allLocked = !!state && state.doc.layers.every((l) => l.locked);
  const allHidden = !!state && state.doc.layers.every((l) => !l.visible);
  const count = state?.doc.drawings.length ?? 0;

  return (
    <>
      <nav className="draw-bar" aria-label="Drawing tools" ref={navRef}>
        <button className={`tool${tool === "cursor" ? " on" : ""}`} title="Cursor (Esc)" onClick={() => pick("cursor")}>
          <Icon>{ICONS.cursor}</Icon>
        </button>
        <div className="tool-group" role="group" aria-label="Tool groups">
          {(catalog?.categories ?? []).map((c) => {
            const inCat = tools.filter((t) => t.category === c.id);
            const current = inCat.find((t) => t.id === tool);
            const shown = current ?? inCat.find((t) => t.id === last[c.id]) ?? inCat[0];
            if (!shown) return null;
            return (
              <button
                key={c.id}
                className={`tool${current ? " on" : ""}${open?.category === c.id ? " open" : ""}`}
                title={`${c.name} (${inCat.length})`}
                aria-haspopup="menu"
                aria-expanded={open?.category === c.id}
                onClick={(e) => toggleCategory(c.id, e.currentTarget)}
              >
                <Icon>{iconOf(shown.id)}</Icon>
                <span className="tool-more" aria-hidden="true" />
              </button>
            );
          })}
        </div>
        {favourites.length > 0 && (
          <div className="tool-group" role="group" aria-label="Favourites">
            {favourites.map((t) => (
              <button
                key={t.id}
                className={`tool${tool === t.id ? " on" : ""}`}
                title={`${t.name}${t.shortcut ? ` (${t.shortcut})` : ""}${t.hint ? `: ${t.hint}` : ""}`}
                aria-pressed={tool === t.id}
                onClick={() => pick(t.id)}
              >
                <Icon>{iconOf(t.id)}</Icon>
              </button>
            ))}
          </div>
        )}
        <div className="tool-group">
          <button
            className={`tool${magnet !== "off" ? " on" : ""}`}
            title={`Magnet: ${magnet} (snaps to open, high, low, close)`}
            onClick={() => send({ op: "magnet", mode: NEXT_MAGNET[magnet] })}
          >
            <Icon>
              <path {...S} d="M12 3v4M12 17v4M3 12h4M17 12h4M8.5 12a3.5 3.5 0 107 0 3.5 3.5 0 10-7 0" />
            </Icon>
            {magnet === "strong" && <span className="tool-badge">S</span>}
          </button>
          <button
            className={`tool${state?.keepTool ? " on" : ""}`}
            title="Stay in drawing mode after each drawing"
            onClick={() => send({ op: "tool", tool, keep: !state?.keepTool })}
          >
            <Icon>
              <path {...S} d="M9 3h6l-1 6 4 4H6l4-4zM12 13v8" />
            </Icon>
          </button>
          <button
            className={`tool${allLocked ? " on" : ""}`}
            title={allLocked ? "Unlock all drawings" : "Lock all drawings"}
            disabled={!state}
            onClick={() => send({ op: "lockAll", locked: !allLocked })}
          >
            <Icon>
              <path {...S} d={allLocked ? "M8 11V8a4 4 0 018 0v3M6 11h12v9H6z" : "M8 11V8a4 4 0 017.7-1.5M6 11h12v9H6z"} />
            </Icon>
          </button>
          <button
            className={`tool${allHidden ? " on" : ""}`}
            title={allHidden ? "Show all drawings" : "Hide all drawings"}
            disabled={!state}
            onClick={() => send({ op: "hideAll", hidden: !allHidden })}
          >
            <Icon>
              <path {...S} d="M2 12s3.6-6 10-6 10 6 10 6-3.6 6-10 6S2 12 2 12z" />
              {allHidden ? <path {...S} d="M4 20L20 4" /> : <circle {...S} cx={12} cy={12} r={2.5} />}
            </Icon>
          </button>
          <button
            className="tool"
            title={`Remove all ${count} drawing${count === 1 ? "" : "s"} (undo brings them back)`}
            disabled={!count}
            onClick={() => confirm(`Remove all ${count} drawings of this symbol? Undo (Ctrl+Z) brings them back.`) && send({ op: "clear" })}
          >
            <Icon>
              <path {...S} d="M5 7h14M10 7V4h4v3M7 7l1 13h8l1-13M10 11v6M14 11v6" />
            </Icon>
          </button>
        </div>
        <div className="tool-group">
          <button className="tool" title="Undo (Ctrl+Z)" disabled={!state?.canUndo} onClick={() => send({ op: "undo" })}>
            <Icon>
              <path {...S} d="M9 14L4 9l5-5M4 9h10a6 6 0 010 12h-3" />
            </Icon>
          </button>
          <button className="tool" title="Redo (Ctrl+Y)" disabled={!state?.canRedo} onClick={() => send({ op: "redo" })}>
            <Icon>
              <path {...S} d="M15 14l5-5-5-5M20 9H10a6 6 0 000 12h3" />
            </Icon>
          </button>
          <button className={`tool${layersOpen ? " on" : ""}`} title="Layers" onClick={onLayers}>
            <Icon>
              <path {...S} d="M12 4l9 5-9 5-9-5zM3 14l9 5 9-5" />
            </Icon>
          </button>
        </div>
      </nav>
      {open && (
        <Flyout
          boxRef={flyRef}
          top={open.top}
          title={catalog?.categories.find((c) => c.id === open.category)?.name ?? ""}
          tools={tools.filter((t) => t.category === open.category)}
          current={tool}
          favourites={favourites.map((t) => t.id)}
          onPick={pick}
          onFavourite={toggleFav}
        />
      )}
    </>
  );
}

function Flyout({
  boxRef,
  top,
  title,
  tools,
  current,
  favourites,
  onPick,
  onFavourite,
}: {
  boxRef: React.RefObject<HTMLDivElement | null>;
  top: number;
  title: string;
  tools: DrawingToolDef[];
  current: string;
  favourites: string[];
  onPick: (k: DrawingKind) => void;
  onFavourite: (k: string) => void;
}) {
  const inner = useRef<HTMLDivElement>(null);
  const [y, setY] = useState(top);
  // Keep the menu inside the chart area.
  useLayoutEffect(() => {
    const el = inner.current;
    const box = el?.parentElement?.getBoundingClientRect();
    if (!el || !box) return;
    setY(Math.max(4, Math.min(top, box.height - el.offsetHeight - 4)));
  }, [top, tools.length]);
  return (
    <div
      className="draw-fly"
      role="menu"
      aria-label={title}
      style={{ top: y }}
      ref={(el) => {
        inner.current = el;
        boxRef.current = el;
      }}
    >
      <div className="draw-fly-title">{title}</div>
      {tools.map((t) => (
        <div key={t.id} className={`draw-fly-item${current === t.id ? " on" : ""}`} role="menuitem" title={t.hint || undefined} onClick={() => onPick(t.id)}>
          <Icon>{iconOf(t.id)}</Icon>
          <span className="draw-fly-name">{t.name}</span>
          {t.shortcut && <kbd>{t.shortcut}</kbd>}
          <button
            className={`fav${favourites.includes(t.id) ? " on" : ""}`}
            title={favourites.includes(t.id) ? "Remove from favourites" : "Add to favourites (the rail)"}
            aria-label="Favourite"
            onClick={(e) => {
              e.stopPropagation();
              onFavourite(t.id);
            }}
          >
            ★
          </button>
        </div>
      ))}
    </div>
  );
}

const DEFAULT_RISK = { account: 100000, risk_pct: 1, lot: 1, qty: 0 };

/** A number input that commits on blur or Enter. */
function NumberField({ label, value, step, min, onCommit, title }: { label: string; value: number; step?: number; min?: number; onCommit: (v: number) => void; title?: string }) {
  const [v, setV] = useState(String(value));
  useEffect(() => setV(String(value)), [value]);
  const commit = () => {
    const n = Number(v);
    if (Number.isFinite(n) && n !== value) onCommit(n);
    else setV(String(value));
  };
  return (
    <label className="num" title={title}>
      {label}
      <input
        type="number"
        value={v}
        step={step}
        min={min}
        onChange={(e) => setV(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === "Enter") e.currentTarget.blur();
          e.stopPropagation();
        }}
      />
    </label>
  );
}

/** The style bar of the selected drawing: what its tool offers, from the catalog. */
export function DrawingProperties({ state, catalog, send }: { state: DrawingState | null; catalog: DrawingCatalog | null; send: Send }) {
  const d = state?.selected ?? null;
  const textRef = useRef<HTMLInputElement & HTMLTextAreaElement>(null);
  const [text, setText] = useState("");
  const [levels, setLevels] = useState("");
  const [pos, setPos] = useState<{ x: number; y: number } | null>(() => {
    try {
      const raw = localStorage.getItem("speedycharts.drawProps.pos");
      return raw ? (JSON.parse(raw) as { x: number; y: number }) : null;
    } catch {
      return null;
    }
  });
  const dragRef = useRef<{ startX: number; startY: number; origX: number; origY: number } | null>(null);
  const barRef = useRef<HTMLDivElement>(null);

  const onDragStart = (e: React.PointerEvent) => {
    if (e.button !== 0 || !barRef.current) return;
    const parent = barRef.current.offsetParent as HTMLElement | null;
    const br = barRef.current.getBoundingClientRect();
    const pr = parent?.getBoundingClientRect() ?? { left: 0, top: 0 };
    const origX = pos ? pos.x : br.left - pr.left;
    const origY = pos ? pos.y : br.top - pr.top;
    dragRef.current = { startX: e.clientX, startY: e.clientY, origX, origY };
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    e.preventDefault();
  };
  const onDragMove = (e: React.PointerEvent) => {
    const dr = dragRef.current;
    if (!dr || !barRef.current) return;
    const parent = barRef.current.offsetParent as HTMLElement | null;
    const pw = parent?.clientWidth ?? window.innerWidth;
    const ph = parent?.clientHeight ?? window.innerHeight;
    const bw = barRef.current.offsetWidth;
    const bh = barRef.current.offsetHeight;
    const x = Math.max(44, Math.min(pw - bw - 8, dr.origX + (e.clientX - dr.startX)));
    const y = Math.max(4, Math.min(ph - bh - 8, dr.origY + (e.clientY - dr.startY)));
    setPos({ x, y });
  };
  const onDragEnd = () => {
    if (!dragRef.current) return;
    dragRef.current = null;
    if (pos) {
      try {
        localStorage.setItem("speedycharts.drawProps.pos", JSON.stringify(pos));
      } catch {
        // ignore storage errors
      }
    }
  };
  useEffect(() => setText(d?.text ?? ""), [d?.id, d?.text]);
  useEffect(() => setLevels((d?.params?.levels ?? []).filter((l) => l.enabled).map((l) => l.value).join(", ")), [d?.id, d?.params?.levels]);
  // A text drawing was placed or double-clicked: type its text straight away.
  useEffect(() => {
    if (state && state.textRequest > 0) {
      textRef.current?.focus();
      textRef.current?.select();
    }
  }, [state?.textRequest]);
  if (!state || !d) return null;
  const def = catalog?.tools.find((t) => t.id === d.kind);
  const caps = def?.caps ?? TOOL_CAPS.line;
  const has = (c: number) => (caps & c) !== 0;
  const p: DrawingParams = d.params ?? {};
  const line: LineStyle = p.line && p.line !== "solid" ? p.line : d.dashed ? "dashed" : "solid";
  const setParams = (patch: Partial<DrawingParams>) => send({ op: "style", params: { ...p, line, ...patch } });
  const commitText = () => text !== d.text && send({ op: "style", text });
  const multiline = has(TOOL_CAPS.multiline);
  const risk = { ...DEFAULT_RISK, ...p.risk };
  const name = def?.name ?? d.kind;
  return (
    <div
      ref={barRef}
      className="draw-props"
      role="dialog"
      aria-label={`${name} properties`}
      style={pos ? { left: pos.x, top: pos.y, transform: "none" } : undefined}
    >
      <span
        className="draw-drag"
        title="Drag to move toolbar (double-click to reset)"
        onPointerDown={onDragStart}
        onPointerMove={onDragMove}
        onPointerUp={onDragEnd}
        onPointerCancel={onDragEnd}
        onDoubleClick={() => {
          setPos(null);
          try {
            localStorage.removeItem("speedycharts.drawProps.pos");
          } catch {
            // ignore
          }
        }}
      >
        ⋮⋮ <b>{name}</b>
      </span>
      <div className="swatches">
        {COLORS.map((c) => (
          <button key={c} className={`swatch-btn${c === d.color ? " on" : ""}`} style={{ background: c }} title={c} onClick={() => send({ op: "style", color: c })} />
        ))}
        <input type="color" value={d.color} title="Custom colour" onChange={(e) => send({ op: "style", color: e.target.value })} />
      </div>
      {has(TOOL_CAPS.line) && (
        <>
          <select value={d.width} title="Line width" onChange={(e) => send({ op: "style", width: Number(e.target.value) })}>
            {[1, 1.5, 2, 3, 4, 6].map((w) => (
              <option key={w} value={w}>
                {w} px
              </option>
            ))}
          </select>
          <select value={line} title="Line style" onChange={(e) => setParams({ line: e.target.value as LineStyle })}>
            <option value="solid">── Solid</option>
            <option value="dashed">╌╌ Dashed</option>
            <option value="dotted">┈┈ Dotted</option>
          </select>
        </>
      )}
      {has(TOOL_CAPS.caps) && (
        <>
          {(["start_cap", "end_cap"] as const).map((k) => (
            <select key={k} value={p[k] ?? "none"} title={k === "start_cap" ? "Start" : "End"} onChange={(e) => setParams({ [k]: e.target.value as LineCap })}>
              <option value="none">{k === "start_cap" ? "Start: —" : "End: —"}</option>
              <option value="arrow">{k === "start_cap" ? "Start: ◀" : "End: ▶"}</option>
              <option value="dot">{k === "start_cap" ? "Start: ●" : "End: ●"}</option>
            </select>
          ))}
        </>
      )}
      {has(TOOL_CAPS.extend) && (
        <span className="seg" role="group" aria-label="Extend">
          <button className={p.extend_left ? "on" : ""} title="Extend left" onClick={() => setParams({ extend_left: !p.extend_left })}>
            ⇤
          </button>
          <button className={p.extend_right ? "on" : ""} title="Extend right" onClick={() => setParams({ extend_right: !p.extend_right })}>
            ⇥
          </button>
        </span>
      )}
      {has(TOOL_CAPS.fill) && (
        <label className="check" title="Fill colour and opacity">
          Fill
          <input type="color" value={p.fill ?? d.color} onChange={(e) => setParams({ fill: e.target.value })} />
          <input
            type="range"
            min={0}
            max={100}
            value={Math.round((p.fill_opacity ?? 0.15) * 100)}
            onChange={(e) => setParams({ fill_opacity: Number(e.target.value) / 100 })}
          />
        </label>
      )}
      {has(TOOL_CAPS.close) && (
        <label className="check">
          <input type="checkbox" checked={!!p.closed} onChange={(e) => setParams({ closed: e.target.checked })} /> Closed
        </label>
      )}
      {has(TOOL_CAPS.collapse) && (
        <label className="check">
          <input type="checkbox" checked={!!p.collapsed} onChange={(e) => setParams({ collapsed: e.target.checked })} /> Collapsed
        </label>
      )}
      {has(TOOL_CAPS.levels) && (
        <input
          className="draw-text"
          title="Levels, comma-separated (empty: the standard ones)"
          placeholder={d.kind === "fib_retracement" ? "0, 0.236, 0.382, 0.5, 0.618, 0.786, 1" : "0, 0.618, 1, 1.272, 1.618, 2.618"}
          value={levels}
          onChange={(e) => setLevels(e.target.value)}
          onBlur={() => {
            const vals = levels
              .split(/[,\s]+/)
              .map(Number)
              .filter((x) => levels.trim() !== "" && Number.isFinite(x));
            setParams({ levels: vals.map((value) => ({ value, enabled: true })) });
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter") e.currentTarget.blur();
            e.stopPropagation();
          }}
        />
      )}
      {has(TOOL_CAPS.deviation) && d.kind === "regression_trend" && (
        <NumberField label="σ" value={p.std_dev ?? 2} step={0.5} min={0} title="Channel width, standard deviations" onCommit={(v) => setParams({ std_dev: v })} />
      )}
      {has(TOOL_CAPS.deviation) && d.kind === "anchored_vwap" && (
        <input
          className="draw-text"
          title="Bands, standard deviations, comma-separated (empty: none)"
          placeholder="Bands σ: 1, 2"
          defaultValue={(p.bands ?? []).join(", ")}
          key={`bands-${d.id}`}
          onBlur={(e) =>
            setParams({
              bands: e.target.value
                .split(/[,\s]+/)
                .map(Number)
                .filter((x) => e.target.value.trim() !== "" && Number.isFinite(x) && x > 0),
            })
          }
          onKeyDown={(e) => {
            if (e.key === "Enter") e.currentTarget.blur();
            e.stopPropagation();
          }}
        />
      )}
      {has(TOOL_CAPS.profile) && (
        <>
          <NumberField label="Rows" value={p.rows || 24} min={4} title="Price rows" onCommit={(v) => setParams({ rows: Math.round(v) })} />
          <NumberField label="VA %" value={Math.round((p.value_area ?? 0.7) * 100)} min={10} title="Value area, % of the volume" onCommit={(v) => setParams({ value_area: v / 100 })} />
        </>
      )}
      {has(TOOL_CAPS.degree) && (
        <select value={p.degree ?? 5} title="Wave degree" onChange={(e) => setParams({ degree: Number(e.target.value) })}>
          {["Grand Supercycle", "Supercycle", "Cycle", "Primary", "Intermediate", "Minor", "Minute", "Minuette", "Subminuette"].map((n, i) => (
            <option key={n} value={i}>
              {n}
            </option>
          ))}
        </select>
      )}
      {has(TOOL_CAPS.risk) && (
        <>
          <NumberField label="Account" value={risk.account} min={0} onCommit={(v) => setParams({ risk: { ...risk, account: v } })} />
          <NumberField label="Risk %" value={risk.risk_pct} step={0.1} min={0} onCommit={(v) => setParams({ risk: { ...risk, risk_pct: v } })} />
          <NumberField label="Lot" value={risk.lot} min={1} title="Quantity is rounded down to whole lots" onCommit={(v) => setParams({ risk: { ...risk, lot: v } })} />
          <NumberField label="Qty" value={risk.qty} min={0} title="A fixed quantity (0: size from the risk)" onCommit={(v) => setParams({ risk: { ...risk, qty: v } })} />
        </>
      )}
      {has(TOOL_CAPS.text) && (
        <>
          {multiline ? (
            <textarea
              ref={textRef}
              className="draw-text"
              rows={2}
              placeholder={d.kind === "table" ? "Header | Header\nCell | Cell" : "Text (Ctrl+Enter to finish)"}
              value={text}
              onChange={(e) => setText(e.target.value)}
              onBlur={commitText}
              onKeyDown={(e) => {
                if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) e.currentTarget.blur();
                e.stopPropagation();
              }}
            />
          ) : (
            <input
              ref={textRef}
              className="draw-text"
              placeholder="Text"
              value={text}
              onChange={(e) => setText(e.target.value)}
              onBlur={commitText}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  commitText();
                  e.currentTarget.blur();
                }
                e.stopPropagation();
              }}
            />
          )}
          <select value={p.text_size ?? 0} title="Text size" onChange={(e) => setParams({ text_size: Number(e.target.value) })}>
            {[0, 10, 14, 16, 20, 24, 32].map((s) => (
              <option key={s} value={s}>
                {s === 0 ? "12 px" : `${s} px`}
              </option>
            ))}
          </select>
          <span className="seg" role="group" aria-label="Text style">
            <button className={p.bold ? "on" : ""} title="Bold" onClick={() => setParams({ bold: !p.bold })}>
              <b>B</b>
            </button>
            <button className={p.italic ? "on" : ""} title="Italic" onClick={() => setParams({ italic: !p.italic })}>
              <i>I</i>
            </button>
          </span>
          {d.kind === "text" && (
            <select value={p.text_align ?? "left"} title="Align" onChange={(e) => setParams({ text_align: e.target.value as DrawingParams["text_align"] })}>
              <option value="left">Left</option>
              <option value="center">Centre</option>
              <option value="right">Right</option>
            </select>
          )}
          <label className="check" title="Text background">
            Bg
            <input type="checkbox" checked={!!p.text_background} onChange={(e) => setParams({ text_background: e.target.checked ? "#1e222d" : undefined })} />
            {p.text_background && <input type="color" value={p.text_background} onChange={(e) => setParams({ text_background: e.target.value })} />}
          </label>
        </>
      )}
      {state.doc.layers.length > 1 && (
        <select value={d.layer} title="Layer" onChange={(e) => send({ op: "style", layer: Number(e.target.value) })}>
          {state.doc.layers.map((l) => (
            <option key={l.id} value={l.id}>
              {l.name}
            </option>
          ))}
        </select>
      )}
      <button className="icon" title="Delete (Del)" aria-label="Delete drawing" onClick={() => send({ op: "delete" })}>
        ✕
      </button>
    </div>
  );
}

/** Named layers: show, lock, colour, choose where new drawings go. */
export function LayersPanel({ state, send, onClose }: { state: DrawingState | null; send: Send; onClose: () => void }) {
  if (!state) return null;
  const counts = new Map<number, number>();
  for (const d of state.doc.drawings) counts.set(d.layer, (counts.get(d.layer) ?? 0) + 1);
  return (
    <div className="layers" role="dialog" aria-label="Layers">
      <div className="layers-head">
        <b>Layers</b>
        <span className="spacer" />
        <button className="icon" title="Close" aria-label="Close layers" onClick={onClose}>
          ✕
        </button>
      </div>
      {state.doc.layers.map((l) => (
        <div key={l.id} className={`layer${l.id === state.activeLayer ? " active" : ""}`}>
          <input
            type="radio"
            name="active-layer"
            title="New drawings go here"
            checked={l.id === state.activeLayer}
            onChange={() => send({ op: "activeLayer", id: l.id })}
          />
          <input type="color" value={l.color} title="Colour of new drawings" onChange={(e) => send({ op: "updateLayer", id: l.id, color: e.target.value })} />
          <input
            className="layer-name"
            defaultValue={l.name}
            key={`${l.id}:${l.name}`}
            onBlur={(e) => e.target.value !== l.name && send({ op: "updateLayer", id: l.id, name: e.target.value })}
            onKeyDown={(e) => {
              if (e.key === "Enter") e.currentTarget.blur();
              e.stopPropagation();
            }}
          />
          <span className="muted small">{counts.get(l.id) ?? 0}</span>
          <button className={`icon${l.visible ? "" : " off"}`} title={l.visible ? "Hide" : "Show"} onClick={() => send({ op: "updateLayer", id: l.id, visible: !l.visible })}>
            {l.visible ? "👁" : "◌"}
          </button>
          <button className={`icon${l.locked ? " on" : ""}`} title={l.locked ? "Unlock" : "Lock"} onClick={() => send({ op: "updateLayer", id: l.id, locked: !l.locked })}>
            {l.locked ? "🔒" : "🔓"}
          </button>
          <button
            className="icon"
            title="Delete layer and its drawings"
            disabled={state.doc.layers.length <= 1}
            onClick={() => {
              const n = counts.get(l.id) ?? 0;
              if (n === 0 || confirm(`Delete layer "${l.name}" and its ${n} drawing${n === 1 ? "" : "s"}? Undo brings them back.`))
                send({ op: "removeLayer", id: l.id });
            }}
          >
            🗑
          </button>
        </div>
      ))}
      <button
        className="link add-layer"
        onClick={() => send({ op: "addLayer", name: `Layer ${state.doc.layers.length + 1}`, color: COLORS[state.doc.layers.length % COLORS.length] ?? "#0891b2" })}
      >
        + Add layer
      </button>
    </div>
  );
}
