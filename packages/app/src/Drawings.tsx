// Drawing tools UI: the tool strip on the left of the chart, the properties of the
// selected drawing, and the layers panel. The chart engine does the drawing; this
// only sends commands and shows the state it reports.
import { useEffect, useRef, useState, type ReactNode } from "react";
import type { DrawingCommand, DrawingKind, DrawingState, MagnetMode } from "@speedycharts/chart";

type Send = (c: DrawingCommand) => void;

const S = { fill: "none", stroke: "currentColor", strokeWidth: 1.6, strokeLinecap: "round", strokeLinejoin: "round" } as const;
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
  extended_line: (
    <>
      <path {...S} d="M2 22L22 2" />
      {dot(8.5, 15.5)}
      {dot(15.5, 8.5)}
    </>
  ),
  horizontal_line: (
    <>
      <path {...S} d="M2 12h20" />
      {dot(12, 12)}
    </>
  ),
  vertical_line: (
    <>
      <path {...S} d="M12 2v20" />
      {dot(12, 12)}
    </>
  ),
  rectangle: <rect {...S} x={4} y={6} width={16} height={12} rx={1} />,
  parallel_channel: <path {...S} d="M3 15L15 4M9 20L21 9" />,
  path: <path {...S} d="M3 19l5-8 5 5 7-11M16 5h4v4" />,
  fib_retracement: <path {...S} d="M3 5h18M3 10h18M3 14h18M3 19h18" />,
  fib_extension: <path {...S} d="M9 4h12M9 9h12M9 14h12M9 19h12M3 19L7 8" />,
  text: <path {...S} d="M5 5.5h14M12 5.5V19M9 19h6" />,
  callout: <path {...S} d="M4 5h16v10H11l-4 4v-4H4z" />,
  arrow_up: <path {...S} d="M12 4l6 7h-4v9h-4v-9H6z" />,
  arrow_down: <path {...S} d="M12 20l6-7h-4V4h-4v9H6z" />,
  price_range: <path {...S} d="M12 4v16M9 7l3-3 3 3M9 17l3 3 3-3M5 4h14M5 20h14" />,
  date_range: <path {...S} d="M4 12h16M7 9l-3 3 3 3M17 9l3 3-3 3M4 5v14M20 5v14" />,
};

const GROUPS: Array<{ name: string; tools: Array<[DrawingKind, string]> }> = [
  {
    name: "Lines",
    tools: [
      ["trendline", "Trend line"],
      ["ray", "Ray"],
      ["extended_line", "Extended line"],
      ["horizontal_line", "Horizontal line"],
      ["vertical_line", "Vertical line"],
    ],
  },
  {
    name: "Shapes",
    tools: [
      ["rectangle", "Rectangle / zone"],
      ["parallel_channel", "Parallel channel"],
      ["path", "Projection path (double-click or Enter to finish)"],
    ],
  },
  {
    name: "Fibonacci",
    tools: [
      ["fib_retracement", "Fibonacci retracement"],
      ["fib_extension", "Fibonacci extension (3 points)"],
    ],
  },
  {
    name: "Notes",
    tools: [
      ["text", "Text"],
      ["callout", "Callout"],
      ["arrow_up", "Buy arrow"],
      ["arrow_down", "Sell arrow"],
    ],
  },
  {
    name: "Measure",
    tools: [
      ["price_range", "Price range"],
      ["date_range", "Date range"],
    ],
  },
];

export const KIND_NAMES: Record<DrawingKind, string> = Object.fromEntries(
  GROUPS.flatMap((g) => g.tools.map(([k, n]) => [k, n.replace(/ \(.*\)$/, "")])),
) as Record<DrawingKind, string>;

const HAS_TEXT: DrawingKind[] = ["text", "callout", "arrow_up", "arrow_down"];
const COLORS = ["#2962ff", "#26a69a", "#ef5350", "#ff9800", "#ab47bc", "#ffeb3b", "#90a4ae", "#ffffff"];
const NEXT_MAGNET: Record<MagnetMode, MagnetMode> = { off: "weak", weak: "strong", strong: "off" };

function Icon({ children }: { children: ReactNode }) {
  return (
    <svg width={20} height={20} viewBox="0 0 24 24" aria-hidden="true">
      {children}
    </svg>
  );
}

export function DrawingToolbar({
  state,
  send,
  layersOpen,
  onLayers,
}: {
  state: DrawingState | null;
  send: Send;
  layersOpen: boolean;
  onLayers: () => void;
}) {
  const tool = state?.tool ?? "cursor";
  const magnet = state?.magnet ?? "off";
  const pick = (t: DrawingKind | "cursor") =>
    send({ op: "tool", tool: t === tool && t !== "cursor" ? "cursor" : t, keep: state?.keepTool ?? false });
  return (
    <nav className="draw-bar" aria-label="Drawing tools">
      <button className={`tool${tool === "cursor" ? " on" : ""}`} title="Cursor (Esc)" onClick={() => pick("cursor")}>
        <Icon>{ICONS.cursor}</Icon>
      </button>
      {GROUPS.map((g) => (
        <div className="tool-group" key={g.name} role="group" aria-label={g.name}>
          {g.tools.map(([k, name]) => (
            <button key={k} className={`tool${tool === k ? " on" : ""}`} title={name} aria-pressed={tool === k} onClick={() => pick(k)}>
              <Icon>{ICONS[k]}</Icon>
            </button>
          ))}
        </div>
      ))}
      <div className="tool-group">
        <button
          className={`tool${magnet !== "off" ? " on" : ""}`}
          title={`Magnet: ${magnet} (snaps to open, high, low, close)`}
          onClick={() => send({ op: "magnet", mode: NEXT_MAGNET[magnet] })}
        >
          <Icon>
            <path {...S} d="M6 4v8a6 6 0 0012 0V4M6 8h4M14 8h4" />
          </Icon>
          {magnet === "strong" && <span className="tool-badge">S</span>}
        </button>
        <button
          className={`tool${state?.keepTool ? " on" : ""}`}
          title="Stay in drawing mode after each drawing"
          onClick={() => send({ op: "tool", tool, keep: !state?.keepTool })}
        >
          <Icon>
            <path {...S} d="M8 11V8a4 4 0 018 0v3M6 11h12v9H6z" />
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
  );
}

/** Properties of the selected drawing. */
export function DrawingProperties({ state, send }: { state: DrawingState | null; send: Send }) {
  const d = state?.selected ?? null;
  const textRef = useRef<HTMLInputElement>(null);
  const [text, setText] = useState("");
  useEffect(() => setText(d?.text ?? ""), [d?.id, d?.text]);
  // A text drawing was placed or double-clicked: type its text straight away.
  useEffect(() => {
    if (state && state.textRequest > 0) {
      textRef.current?.focus();
      textRef.current?.select();
    }
  }, [state?.textRequest]);
  if (!state || !d) return null;
  const hasText = HAS_TEXT.includes(d.kind);
  const commitText = () => text !== d.text && send({ op: "style", text });
  return (
    <div className="draw-props" role="dialog" aria-label={`${KIND_NAMES[d.kind]} properties`}>
      <b>{KIND_NAMES[d.kind]}</b>
      <div className="swatches">
        {COLORS.map((c) => (
          <button
            key={c}
            className={`swatch-btn${c === d.color ? " on" : ""}`}
            style={{ background: c }}
            title={c}
            onClick={() => send({ op: "style", color: c })}
          />
        ))}
        <input type="color" value={d.color} title="Custom colour" onChange={(e) => send({ op: "style", color: e.target.value })} />
      </div>
      <select value={d.width} title="Line width" onChange={(e) => send({ op: "style", width: Number(e.target.value) })}>
        {[1, 1.5, 2, 3, 4].map((w) => (
          <option key={w} value={w}>
            {w} px
          </option>
        ))}
      </select>
      <label className="check" title="Dashed line">
        <input type="checkbox" checked={d.dashed} onChange={(e) => send({ op: "style", dashed: e.target.checked })} /> Dashed
      </label>
      {hasText && (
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
        onClick={() => send({ op: "addLayer", name: `Layer ${state.doc.layers.length + 1}`, color: COLORS[state.doc.layers.length % COLORS.length] ?? "#2962ff" })}
      >
        + Add layer
      </button>
    </div>
  );
}
