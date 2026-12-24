// The workspace (layout, charts, links, look) is saved as the user works and comes
// back on the next start. Named layouts are saved copies of it.
import { useEffect, useRef, useState } from "react";
import type { ChartStyle, FlowConfig, PatternConfig, ProfileConfig, ScaleName, ThemeName, VolumeMode } from "@speedycharts/chart";
import { docDelete, docList, docPut, exportJson } from "./data";
import type { ActiveIndicator } from "./Indicators";
import { LAYOUTS, type Link } from "./Layout";

export interface Workspace {
  version: 1;
  count: number;
  active: number;
  panels: Array<{ symbol: string; timeframe?: string; indicators: ActiveIndicator[] }>;
  link: Link;
  look: { style: ChartStyle; scale: ScaleName; volume: VolumeMode; theme: ThemeName; dataHealth?: boolean; profiles?: ProfileConfig; flow?: FlowConfig; patterns?: PatternConfig };
}

/** A workspace from JSON, or null when it isn't one. */
export function parseWorkspace(json: string | null | undefined): Workspace | null {
  if (!json) return null;
  try {
    const w = JSON.parse(json) as Partial<Workspace>;
    if (w.version !== 1 || !Array.isArray(w.panels) || !w.panels.length || !w.link || !w.look) return null;
    if (!LAYOUTS.some((l) => l.count === w.count)) return null;
    const panels = w.panels
      .filter((p) => p && typeof p.symbol === "string")
      .map((p) => ({
        symbol: p.symbol,
        timeframe: typeof p.timeframe === "string" ? p.timeframe : "",
        indicators: Array.isArray(p.indicators) ? p.indicators : [],
      }));
    if (!panels.length) return null;
    return { ...(w as Workspace), panels, active: Math.min(Math.max(0, w.active ?? 0), panels.length - 1) };
  } catch {
    return null;
  }
}

export const CURRENT = "current";

/** Save `ws` as the current workspace once it stops changing for a moment. */
export function useAutoSave(ws: Workspace | null) {
  const timer = useRef<number | null>(null);
  const json = ws ? JSON.stringify(ws) : null;
  useEffect(() => {
    if (!json) return;
    if (timer.current) clearTimeout(timer.current);
    timer.current = window.setTimeout(() => void docPut("workspace", CURRENT, json), 500);
  }, [json]);
}

interface Props {
  current: Workspace;
  onLoad: (ws: Workspace) => void;
  onMessage: (m: string) => void;
}

/** "Layouts" menu: save the workspace under a name, load, delete, export, import. */
export function LayoutsMenu({ current, onLoad, onMessage }: Props) {
  const [open, setOpen] = useState(false);
  const [saved, setSaved] = useState<Array<[string, Workspace]>>([]);
  const ref = useRef<HTMLDivElement>(null);
  const fileRef = useRef<HTMLInputElement>(null);

  const refresh = () =>
    void docList("layouts").then((rows) =>
      setSaved(rows.flatMap(([k, json]) => {
        const w = parseWorkspace(json);
        return w ? [[k, w] as [string, Workspace]] : [];
      })),
    );
  useEffect(() => {
    if (!open) return;
    refresh();
    const close = (e: PointerEvent) => {
      if (!ref.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener("pointerdown", close);
    return () => document.removeEventListener("pointerdown", close);
  }, [open]);

  const saveAs = () => {
    const name = prompt("Save this layout as")?.trim();
    if (!name) return;
    if (saved.some(([k]) => k === name) && !confirm(`Replace the saved layout "${name}"?`)) return;
    void docPut("layouts", name, JSON.stringify(current)).then(refresh);
    setOpen(false);
  };
  const remove = (name: string) => {
    if (!confirm(`Delete the saved layout "${name}"?`)) return;
    void docDelete("layouts", name).then(refresh);
  };
  const importFile = async (f: File | undefined) => {
    if (!f) return;
    const w = parseWorkspace(await f.text());
    if (!w) {
      onMessage(`${f.name} is not a SpeedyCharts layout`);
      return;
    }
    onLoad(w);
    setOpen(false);
  };

  return (
    <div className="menu-anchor" ref={ref}>
      <button onClick={() => setOpen(!open)} title="Saved layouts">
        Layouts ▾
      </button>
      {open && (
        <div className="menu" role="menu">
          <button className="menu-item" onClick={saveAs}>
            Save layout as…
          </button>
          <button
            className="menu-item"
            onClick={() => {
              exportJson("speedycharts-layout", JSON.stringify(current, null, 2));
              setOpen(false);
            }}
          >
            Export layout (JSON)
          </button>
          <button className="menu-item" onClick={() => fileRef.current?.click()}>
            Import layout…
          </button>
          <input ref={fileRef} type="file" accept=".json,application/json" hidden onChange={(e) => void importFile(e.target.files?.[0])} />
          {saved.length > 0 && <div className="menu-heading">Saved</div>}
          {saved.map(([name, w]) => (
            <div key={name} className="menu-item saved-layout">
              <button
                className="link"
                onClick={() => {
                  onLoad(w);
                  setOpen(false);
                }}
              >
                {name}
              </button>
              <span className="muted small">
                {w.count} chart{w.count > 1 ? "s" : ""}
              </span>
              <button className="icon" title={`Delete ${name}`} onClick={() => remove(name)}>
                ×
              </button>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

export interface ExportAction {
  label: string;
  run: () => void;
  disabled?: boolean;
}

/** "Export" menu: bars, drawings, layout. */
export function ExportMenu({ actions }: { actions: ExportAction[] }) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const close = (e: PointerEvent) => {
      if (!ref.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener("pointerdown", close);
    return () => document.removeEventListener("pointerdown", close);
  }, [open]);
  return (
    <div className="menu-anchor" ref={ref}>
      <button onClick={() => setOpen(!open)} title="Export data, drawings or the layout">
        Export ▾
      </button>
      {open && (
        <div className="menu" role="menu">
          {actions.map((a) => (
            <button
              key={a.label}
              className="menu-item"
              disabled={a.disabled}
              onClick={() => {
                setOpen(false);
                a.run();
              }}
            >
              {a.label}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
