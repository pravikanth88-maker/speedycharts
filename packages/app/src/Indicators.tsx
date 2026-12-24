import { useEffect, useMemo, useState } from "react";
import type { IndicatorDef, IndicatorSpec } from "@speedycharts/chart";
import { checkFormula } from "./formulas";
import { Palette } from "./Palette";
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

/** A formula (`ema(9) - ema(21)`), or another symbol to compare with, as an indicator. */
export function newFormula(text: string, info: { names: string[]; onPrice: boolean }, existing: ActiveIndicator[], scale?: "compare" | "own"): ActiveIndicator {
  const used = new Set(existing.flatMap((a) => a.spec.colors));
  const free = [...PALETTE.filter((c) => !used.has(c)), ...PALETTE];
  return {
    id: existing.reduce((m, a) => Math.max(m, a.id), 0) + 1,
    spec: {
      kind: "formula",
      formula: text,
      params: [],
      colors: info.names.map((_, i) => free[i % free.length]!),
      overlay: scale ? true : info.onPrice,
      ...(scale ? { scale } : {}),
    },
  };
}

/** What an indicator is: from the catalogue, or made from its formula. */
function defOf(catalog: IndicatorDef[], spec: IndicatorSpec): IndicatorDef | null {
  if (!spec.formula) return catalog.find((d) => d.id === spec.kind) ?? null;
  const known = checkFormula(spec.formula);
  const names = known && "names" in known ? known.names : [];
  return {
    id: "formula",
    name: spec.formula.replace(/^"([^"]*)"$/, "$1"),
    group: "Formulas",
    levels: [],
    range: null,
    formula: spec.formula,
    overlay: spec.overlay ?? false,
    params: [],
    outputs: (spec.colors ?? []).map((color, i) => ({ name: names[i]?.replace(/"/g, "") ?? `Line ${i + 1}`, plot: "line" as const, color })),
  };
}

function title(catalog: IndicatorDef[], spec: Pick<IndicatorSpec, "kind" | "params" | "on" | "formula">): string {
  const own = [defOf(catalog, spec)?.name ?? spec.kind, ...(spec.params ?? [])].join(" ");
  if (!spec.on) return own;
  const outputs = catalog.find((d) => d.id === spec.on!.kind)?.outputs ?? [];
  return `${own} of ${title(catalog, { kind: spec.on.kind, params: spec.on.params })}${outputs.length > 1 ? ` ${outputs[spec.on.output ?? 0]?.name ?? ""}` : ""}`;
}

interface Props {
  catalog: IndicatorDef[];
  items: ActiveIndicator[];
  onChange: (items: ActiveIndicator[]) => void;
}

/** "Indicators" toolbar button: a searchable list, by group. */
export function IndicatorMenu({ catalog, items, onChange }: Props) {
  const [open, setOpen] = useState(false);
  const rows = useMemo(() => {
    const groups = [...new Set(catalog.map((d) => d.group))];
    return groups.flatMap((g) =>
      catalog
        .filter((d) => d.group === g)
        .sort((a, b) => a.name.localeCompare(b.name))
        .map((d) => ({ id: d.id, label: d.name, detail: d.overlay ? "over the price" : "own pane", group: g, keywords: `${d.id} ${g}` })),
    );
  }, [catalog]);
  return (
    <>
      <button type="button" onClick={() => setOpen(true)} disabled={catalog.length === 0} title={`${catalog.length} indicators`}>
        Indicators
      </button>
      {open && (
        <Palette
          title="Indicators"
          placeholder={`Search ${catalog.length} indicators`}
          items={rows}
          onPick={(id) => onChange([...items, newIndicator(catalog.find((d) => d.id === id)!, items)])}
          onClose={() => setOpen(false)}
        />
      )}
    </>
  );
}

/** One chip per active indicator, with settings and remove buttons. */
export function IndicatorChips({ catalog, items, onChange }: Props) {
  const [editing, setEditing] = useState<number | null>(null);
  if (items.length === 0) return null;
  const edited = items.find((a) => a.id === editing);
  const editedDef = edited && defOf(catalog, edited.spec);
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
      {edited && editedDef && (
        <IndicatorDialog
          def={editedDef}
          item={edited}
          catalog={catalog}
          others={edited.spec.formula ? [] : items.filter((a) => a.id !== edited.id && !a.spec.on && !a.spec.formula)}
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
        {item.spec.formula && <FormulaField item={item} onChange={onChange} />}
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
          <label key={i} className="field">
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
        {item.spec.formula && item.spec.overlay && (
          <label className="field">
            <span>Scale</span>
            <select value={item.spec.scale ?? "price"} onChange={(e) => set({ scale: e.target.value as "price" | "compare" | "own" })}>
              <option value="price">The chart's prices</option>
              <option value="compare">The chart's; percent from its own start</option>
              <option value="own">Its own</option>
            </select>
          </label>
        )}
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

/** The text of a formula; it applies when it is right and done. */
function FormulaField({ item, onChange }: { item: ActiveIndicator; onChange: (a: ActiveIndicator) => void }) {
  const [text, setText] = useState(item.spec.formula ?? "");
  const r = checkFormula(text.trim());
  const wrong = r && "error" in r ? r.error : null;
  const apply = () => {
    if (!r || "error" in r || text.trim() === item.spec.formula) return;
    const colors = r.names.map((_, i) => item.spec.colors[i] ?? PALETTE[i % PALETTE.length]!);
    onChange({ ...item, spec: { ...item.spec, formula: text.trim(), colors } });
  };
  return (
    <label className="field formula-field">
      <span>Formula</span>
      <input value={text} spellCheck={false} aria-invalid={wrong !== null} onChange={(e) => setText(e.target.value)} onBlur={apply} onKeyDown={(e) => e.key === "Enter" && apply()} />
      {wrong && <small className="error-text">{wrong}</small>}
    </label>
  );
}
