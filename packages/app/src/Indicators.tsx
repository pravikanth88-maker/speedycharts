import { useEffect, useRef, useState } from "react";
import type { IndicatorDef, IndicatorSpec } from "@speedycharts/chart";
import { replaceIndicator, type ActiveIndicator, type FullSpec } from "./indicatorLinks";

export type { ActiveIndicator, FullSpec } from "./indicatorLinks";

const PALETTE = ["#ff9800", "#2962ff", "#ab47bc", "#26a69a", "#ef5350", "#fdd835", "#00bcd4", "#ec407a"];

/** A full spec with defaults; single-line indicators get a colour not yet in use. */
export function newIndicator(def: IndicatorDef, existing: ActiveIndicator[], params?: number[]): ActiveIndicator {
  const colors = def.outputs.map((o) => o.color);
  if (def.outputs.length === 1) {
    const used = new Set(existing.filter((a) => a.spec.colors.length === 1).map((a) => a.spec.colors[0]));
    if (used.has(colors[0]!)) colors[0] = PALETTE.find((c) => !used.has(c)) ?? colors[0]!;
  }
  return {
    id: existing.reduce((m, a) => Math.max(m, a.id), 0) + 1,
    spec: {
      kind: def.id,
      params: def.params.map((p, i) => params?.[i] ?? p.default),
      colors,
      overlay: def.overlay,
    },
  };
}

/** Parse `ema:20,rsi:14,bollinger:20:2` (the `ind` URL parameter). */
export function parseIndicators(text: string | null, catalog: IndicatorDef[]): ActiveIndicator[] {
  const out: ActiveIndicator[] = [];
  for (const part of (text ?? "").split(",")) {
    const [kind, ...rest] = part.trim().split(":");
    const def = catalog.find((d) => d.id === kind);
    if (!def) continue;
    const params = rest.map(Number);
    out.push(newIndicator(def, out, params.map((p, i) => (Number.isFinite(p) ? p : def.params[i]?.default ?? 0))));
  }
  return out;
}

function title(catalog: IndicatorDef[], spec: Pick<IndicatorSpec, "kind" | "params" | "on">): string {
  const own = [catalog.find((d) => d.id === spec.kind)?.name ?? spec.kind, ...(spec.params ?? [])].join(" ");
  if (!spec.on) return own;
  const outputs = catalog.find((d) => d.id === spec.on!.kind)?.outputs ?? [];
  return `${own} of ${title(catalog, { kind: spec.on.kind, params: spec.on.params })}${outputs.length > 1 ? ` ${outputs[spec.on.output ?? 0]?.name ?? ""}` : ""}`;
}

interface Props {
  catalog: IndicatorDef[];
  items: ActiveIndicator[];
  onChange: (items: ActiveIndicator[]) => void;
}

/** "Indicators" toolbar button with its add menu. */
export function IndicatorMenu({ catalog, items, onChange }: Props) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const close = (e: PointerEvent) => {
      if (!ref.current?.contains(e.target as Node)) setOpen(false);
    };
    window.addEventListener("pointerdown", close);
    return () => window.removeEventListener("pointerdown", close);
  }, [open]);
  const group = (overlay: boolean) => catalog.filter((d) => d.overlay === overlay);
  return (
    <div className="menu-anchor" ref={ref}>
      <button type="button" onClick={() => setOpen(!open)} disabled={catalog.length === 0}>
        Indicators ▾
      </button>
      {open && (
        <div className="menu" role="menu">
          {[
            ["Over the price", group(true)],
            ["In their own pane", group(false)],
          ].map(([heading, defs]) => (
            <div key={heading as string}>
              <div className="menu-heading">{heading as string}</div>
              {(defs as IndicatorDef[]).map((d) => (
                <button
                  type="button"
                  role="menuitem"
                  key={d.id}
                  className="menu-item"
                  onClick={() => {
                    onChange([...items, newIndicator(d, items)]);
                    setOpen(false);
                  }}
                >
                  {d.name}
                </button>
              ))}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

/** One chip per active indicator, with settings and remove buttons. */
export function IndicatorChips({ catalog, items, onChange }: Props) {
  const [editing, setEditing] = useState<number | null>(null);
  if (items.length === 0) return null;
  const edited = items.find((a) => a.id === editing);
  return (
    <div className="chips">
      {items.map((a) => {
        return (
          <span className="chip" key={a.id}>
            {a.spec.colors.map((c, i) => (
              <i key={i} className="swatch" style={{ background: c }} />
            ))}
            <button
              type="button"
              className="link"
              onClick={() => setEditing(a.id)}
              aria-label={`${title(catalog, a.spec)} settings`}
              title="Settings"
            >
              {title(catalog, a.spec)}
            </button>
            <button
              type="button"
              className="icon"
              aria-label={`Remove ${title(catalog, a.spec)}`}
              onClick={() => onChange(items.filter((b) => b.id !== a.id))}
            >
              ×
            </button>
          </span>
        );
      })}
      {edited && (
        <IndicatorDialog
          def={catalog.find((d) => d.id === edited.spec.kind)!}
          item={edited}
          catalog={catalog}
          others={items.filter((a) => a.id !== edited.id && !a.spec.on)}
          onChange={(next) => onChange(replaceIndicator(items, next))}
          onRemove={() => {
            onChange(items.filter((a) => a.id !== edited.id));
            setEditing(null);
          }}
          onClose={() => setEditing(null)}
        />
      )}
    </div>
  );
}

/** Parameters, colours and placement. Changes apply live. */
function IndicatorDialog({
  def,
  item,
  catalog,
  others,
  onChange,
  onRemove,
  onClose,
}: {
  def: IndicatorDef;
  item: ActiveIndicator;
  catalog: IndicatorDef[];
  /** What it can be computed from, besides the price. */
  others: ActiveIndicator[];
  onChange: (a: ActiveIndicator) => void;
  onRemove: () => void;
  onClose: () => void;
}) {
  // Text as typed, so a half-typed number does not snap back.
  const [text, setText] = useState(item.spec.params.map(String));
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);
  const keyOf = (on: IndicatorSpec["on"]) => (on ? JSON.stringify([on.kind, on.params ?? [], on.output ?? 0]) : "");
  const sources = others.flatMap((a) =>
    (catalog.find((d) => d.id === a.spec.kind)?.outputs ?? []).map((o, output, all) => {
      const on = { kind: a.spec.kind, params: a.spec.params, output };
      return { on, key: keyOf(on), label: title(catalog, a.spec) + (all.length > 1 ? `: ${o.name}` : "") };
    }),
  );
  const sourceKey = keyOf(item.spec.on);
  // Its source may have been removed from the chart; it is still computed from it.
  if (sourceKey && !sources.some((s) => s.key === sourceKey)) sources.push({ on: { params: [], output: 0, ...item.spec.on! }, key: sourceKey, label: title(catalog, item.spec).split(" of ").slice(1).join(" of ") });
  const set = (patch: Partial<FullSpec>) => onChange({ ...item, spec: { ...item.spec, ...patch } });
  return (
    <div className="dialog-backdrop" onPointerDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="dialog" role="dialog" aria-label={`${def.name} settings`}>
        <h2>{def.name}</h2>
        {def.params.map((p, i) => (
          <label key={p.name} className="field">
            <span>{p.name}</span>
            <input
              type="number"
              min={p.min}
              max={p.max}
              step={p.integer ? 1 : 0.1}
              value={text[i]}
              onChange={(e) => {
                const t = [...text];
                t[i] = e.target.value;
                setText(t);
                const v = Number(e.target.value);
                if (e.target.value !== "" && Number.isFinite(v) && v >= p.min && v <= p.max) {
                  const params = [...item.spec.params];
                  params[i] = p.integer ? Math.round(v) : v;
                  set({ params });
                }
              }}
            />
          </label>
        ))}
        {(others.length > 0 || item.spec.on) && (
          <label className="field">
            <span>Computed from</span>
            <select
              value={sourceKey}
              onChange={(e) => {
                const on = sources.find((s) => s.key === e.target.value)?.on;
                const over = on ? def.overlay && !!catalog.find((d) => d.id === on.kind)?.overlay : def.overlay;
                set({ on, overlay: over });
              }}
            >
              <option value="">Price</option>
              {sources.map((s) => (
                <option key={s.key} value={s.key}>
                  {s.label}
                </option>
              ))}
            </select>
          </label>
        )}
        {def.outputs.map((o, i) => (
          <label key={o.name} className="field">
            <span>{o.name} colour</span>
            <input
              type="color"
              value={item.spec.colors[i]}
              onChange={(e) => {
                const colors = [...item.spec.colors];
                colors[i] = e.target.value;
                set({ colors });
              }}
            />
          </label>
        ))}
        <label className="field">
          <span>Show</span>
          <select value={item.spec.overlay ? "overlay" : "pane"} onChange={(e) => set({ overlay: e.target.value === "overlay" })}>
            <option value="overlay">Over the price</option>
            <option value="pane">In its own pane</option>
          </select>
        </label>
        <div className="dialog-actions">
          <button type="button" onClick={onRemove}>
            Remove
          </button>
          <span className="spacer" />
          <button type="button" className="primary" onClick={onClose}>
            Done
          </button>
        </div>
      </div>
    </div>
  );
}
