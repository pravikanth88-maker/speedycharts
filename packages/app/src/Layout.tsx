// Multi-chart layouts: the grid picker and what linked charts share.
import { useEffect, useRef, useState } from "react";

export const LAYOUTS = [
  { count: 1, cols: 1, rows: 1 },
  { count: 2, cols: 2, rows: 1 },
  { count: 3, cols: 3, rows: 1 },
  { count: 4, cols: 2, rows: 2 },
  { count: 6, cols: 3, rows: 2 },
  { count: 8, cols: 4, rows: 2 },
] as const;

/** What linked charts follow from the active one. */
export interface Link {
  symbol: boolean;
  interval: boolean;
  crosshair: boolean;
  time: boolean;
}

function GridIcon({ cols, rows }: { cols: number; rows: number }) {
  const w = 18 / cols;
  const h = 14 / rows;
  const cells = [];
  for (let r = 0; r < rows; r++)
    for (let c = 0; c < cols; c++)
      cells.push(<rect key={`${r}-${c}`} x={1 + c * w} y={1 + r * h} width={w - 1.5} height={h - 1.5} rx={1} />);
  return (
    <svg width="20" height="16" viewBox="0 0 20 16" fill="currentColor" aria-hidden>
      {cells}
    </svg>
  );
}

export function usePopover() {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const close = (e: PointerEvent) => {
      if (!ref.current?.contains(e.target as Node)) setOpen(false);
    };
    const esc = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
    document.addEventListener("pointerdown", close);
    document.addEventListener("keydown", esc);
    return () => {
      document.removeEventListener("pointerdown", close);
      document.removeEventListener("keydown", esc);
    };
  }, [open]);
  return { open, setOpen, ref };
}

export function LayoutPicker({ count, onChange }: { count: number; onChange: (n: number) => void }) {
  const { open, setOpen, ref } = usePopover();
  const cur = LAYOUTS.find((l) => l.count === count) ?? LAYOUTS[0];
  return (
    <div className="menu-anchor" ref={ref}>
      <button title="Chart layout" aria-label={`Layout: ${count} charts`} onClick={() => setOpen(!open)}>
        <GridIcon cols={cur.cols} rows={cur.rows} /> ▾
      </button>
      {open && (
        <div className="menu" role="menu">
          {LAYOUTS.map((l) => (
            <button
              key={l.count}
              role="menuitemradio"
              aria-checked={l.count === count}
              className={l.count === count ? "menu-item layout-item on" : "menu-item layout-item"}
              onClick={() => {
                onChange(l.count);
                setOpen(false);
              }}
            >
              <GridIcon cols={l.cols} rows={l.rows} />
              <span>
                {l.count} chart{l.count > 1 ? "s" : ""}
              </span>
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

const LINKS: Array<[keyof Link, string, string]> = [
  ["symbol", "Symbol", "Changing the symbol changes it on every chart"],
  ["interval", "Timeframe", "Changing the timeframe changes it on every chart"],
  ["crosshair", "Crosshair", "Show the crosshair's time on every chart"],
  ["time", "Time range", "Panning or zooming one chart moves the others to the same dates"],
];

export function LinkMenu({ link, onChange }: { link: Link; onChange: (l: Link) => void }) {
  const { open, setOpen, ref } = usePopover();
  const on = LINKS.filter(([k]) => link[k]).length;
  return (
    <div className="menu-anchor" ref={ref}>
      <button title="What the charts share" onClick={() => setOpen(!open)}>
        Link {on}/4 ▾
      </button>
      {open && (
        <div className="menu" role="menu">
          {LINKS.map(([k, label, title]) => (
            <label key={k} className="menu-item menu-check" title={title}>
              <input type="checkbox" checked={link[k]} onChange={(e) => onChange({ ...link, [k]: e.target.checked })} />
              {label}
            </label>
          ))}
        </div>
      )}
    </div>
  );
}
