// A searchable list in a dialog: symbol search and the command palette.
import { useEffect, useMemo, useRef, useState } from "react";

export interface PaletteItem {
  id: string;
  label: string;
  /** Shown dimmed after the label (exchange, bars, shortcut). */
  detail?: string;
  /** Heading the item sits under when nothing is typed. */
  group?: string;
  /** Extra words that match but aren't shown. */
  keywords?: string;
}

/**
 * Fuzzy score of `query` in `text`: every query character in order. Higher is better;
 * null when it doesn't match. Prefixes, word starts and runs of characters score more.
 */
export function fuzzyScore(query: string, text: string): number | null {
  const q = query.toLowerCase().replace(/\s+/g, "");
  if (!q) return 0;
  const t = text.toLowerCase();
  if (t.startsWith(q)) return 1000 - t.length;
  const at = t.indexOf(q);
  if (at >= 0) return 800 - at - t.length * 0.01;
  let score = 0;
  let ti = 0;
  let run = 0;
  for (const ch of q) {
    const found = t.indexOf(ch, ti);
    if (found < 0) return null;
    const wordStart = found === 0 || /[\s\-_./·:,(]/.test(t[found - 1]!);
    run = found === ti ? run + 1 : 0;
    score += 10 + (wordStart ? 15 : 0) + run * 5 - Math.min(found - ti, 10);
    ti = found + 1;
  }
  return score - t.length * 0.01;
}

export function filterItems(items: PaletteItem[], query: string, limit = 200): PaletteItem[] {
  if (!query.trim()) return items.slice(0, limit);
  const scored: Array<[number, PaletteItem]> = [];
  for (const it of items) {
    const s = Math.max(fuzzyScore(query, it.label) ?? -Infinity, (fuzzyScore(query, it.keywords ?? "") ?? -Infinity) - 50);
    if (s > -Infinity) scored.push([s, it]);
  }
  scored.sort((a, b) => b[0] - a[0]);
  return scored.slice(0, limit).map(([, it]) => it);
}

interface Props {
  title: string;
  placeholder: string;
  items: PaletteItem[];
  initialQuery?: string;
  onPick: (id: string) => void;
  onClose: () => void;
}

export function Palette({ title, placeholder, items, initialQuery = "", onPick, onClose }: Props) {
  const [query, setQuery] = useState(initialQuery);
  const [index, setIndex] = useState(0);
  const list = useMemo(() => filterItems(items, query), [items, query]);
  const listRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    inputRef.current?.focus();
    // Put the caret after a typed first character.
    const n = inputRef.current?.value.length ?? 0;
    inputRef.current?.setSelectionRange(n, n);
  }, []);
  useEffect(() => setIndex(0), [query]);
  useEffect(() => {
    listRef.current?.querySelector(`[data-i="${index}"]`)?.scrollIntoView({ block: "nearest" });
  }, [index]);

  const pick = (it: PaletteItem | undefined) => {
    if (!it) return;
    onClose();
    onPick(it.id);
  };

  let lastGroup: string | undefined;
  return (
    <div className="palette-backdrop" onPointerDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="palette" role="dialog" aria-label={title}>
        <input
          ref={inputRef}
          className="palette-input"
          value={query}
          placeholder={placeholder}
          aria-label={placeholder}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => {
            e.stopPropagation();
            if (e.key === "ArrowDown") setIndex((i) => Math.min(i + 1, list.length - 1));
            else if (e.key === "ArrowUp") setIndex((i) => Math.max(i - 1, 0));
            else if (e.key === "PageDown") setIndex((i) => Math.min(i + 10, list.length - 1));
            else if (e.key === "PageUp") setIndex((i) => Math.max(i - 10, 0));
            else if (e.key === "Enter") pick(list[index]);
            else if (e.key === "Escape") onClose();
            else return;
            e.preventDefault();
          }}
        />
        <div className="palette-list" ref={listRef} role="listbox">
          {list.length === 0 && <div className="palette-empty">No matches</div>}
          {list.map((it, i) => {
            const heading = !query.trim() && it.group && it.group !== lastGroup ? it.group : null;
            lastGroup = it.group;
            return (
              <div key={it.id}>
                {heading && <div className="menu-heading">{heading}</div>}
                <div
                  data-i={i}
                  role="option"
                  aria-selected={i === index}
                  className={i === index ? "palette-item on" : "palette-item"}
                  onPointerMove={() => setIndex(i)}
                  onClick={() => pick(it)}
                >
                  <span>{it.label}</span>
                  {it.detail && <span className="muted small">{it.detail}</span>}
                </div>
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
}
