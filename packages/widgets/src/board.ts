// Many instruments at a glance: a sortable table and a heatmap.
import { bigText, change, el, nameOf, noteText, percentText, priceText, sentence, sourcesText, Widget } from "./base";
import { failed } from "./light";
import { watchQuotes, type Quote } from "./provider";

type Column = { label: string; value: (q: Quote) => number | string; text: (q: Quote) => string };
const COLUMNS: Column[] = [
  { label: "Name", value: nameOf, text: nameOf },
  { label: "Last", value: (q) => q.last, text: (q) => priceText(q.last) },
  { label: "Change", value: (q) => change(q)?.percent ?? -Infinity, text: (q) => (change(q) ? percentText(change(q)!.percent) : "") },
  { label: "High", value: (q) => q.high ?? -Infinity, text: (q) => (q.high === undefined ? "" : priceText(q.high)) },
  { label: "Low", value: (q) => q.low ?? -Infinity, text: (q) => (q.low === undefined ? "" : priceText(q.low)) },
  { label: "Volume", value: (q) => q.volume ?? -Infinity, text: (q) => (q.volume ? bigText(q.volume) : "") },
];

/** Quotes of many symbols, painted at most four times a second. */
function board(w: Widget, paint: (quotes: Quote[]) => void): () => void {
  const symbols = w.symbols;
  const quotes = new Map<string, Quote>();
  let error: string | null = symbols.length ? null : "no symbols given";
  let timer: ReturnType<typeof setTimeout> | null = null;
  const later = () => {
    timer ??= setTimeout(() => {
      timer = null;
      if (quotes.size) paint(symbols.flatMap((s) => quotes.get(s) ?? []));
      else if (error) w.shadowRoot!.replaceChildren(failed(error));
    }, 250);
  };
  if (error) later();
  const off = watchQuotes(symbols, w.src, {
    quote: (q) => {
      quotes.set(q.symbol, q);
      later();
    },
    error: (e) => {
      error = e;
      later();
    },
  });
  return () => {
    off();
    if (timer) clearTimeout(timer);
  };
}

/** <fc-market-table symbols="…">: sorted by clicking a heading. */
export class FcMarketTable extends Widget {
  static override css = `
:host { overflow-x: auto; } table { border-collapse: collapse; width: 100%; } th, td { padding: 6px 12px; text-align: right; border-bottom: 1px solid var(--_border); white-space: nowrap; }
:is(th, td):first-child { text-align: left; } th button { all: unset; cursor: pointer; color: var(--_muted); font-weight: 500; } th button:focus-visible { outline: 2px solid; }
th[aria-sort=descending] button::after { content: " ↓"; } th[aria-sort=ascending] button::after { content: " ↑"; }
caption { caption-side: bottom; text-align: left; padding: 6px 12px; }`;
  private sort = { col: -1, down: true };

  protected start() {
    const body = el("tbody");
    const caption = el("caption", "muted");
    let latest: Quote[] = [];
    const heads = COLUMNS.map((c, i) => {
      const b = el("button", "", c.label);
      b.onclick = () => {
        this.sort = { col: i, down: this.sort.col === i ? !this.sort.down : i > 0 };
        paint();
      };
      const th = el("th", "", b);
      th.scope = "col";
      return th;
    });
    const paint = () => {
      const { col, down } = this.sort;
      const rows = [...latest];
      if (col >= 0) {
        const v = COLUMNS[col]!.value;
        rows.sort((a, b) => {
          const [x, y] = [v(a), v(b)];
          const d = x === y ? 0 : typeof x === "string" ? x.localeCompare(y as string) : x < (y as number) ? -1 : 1;
          return down ? -d : d;
        });
      }
      heads.forEach((h, i) => (i === col ? h.setAttribute("aria-sort", down ? "descending" : "ascending") : h.removeAttribute("aria-sort")));
      body.replaceChildren(
        ...rows.map((q) => {
          const tr = el("tr", "", ...COLUMNS.map((c, i) => el("td", i === 2 ? (change(q)?.dir ?? "") : "", c.text(q))));
          tr.title = noteText(q);
          return tr;
        }),
      );
      caption.textContent = sourcesText(latest);
    };
    const table = el("table", "", caption, el("thead", "", el("tr", "", ...heads)), body);
    return board(this, (quotes) => {
      latest = quotes;
      if (!table.isConnected) this.root.replaceChildren(table);
      paint();
    });
  }
}

export interface Tile {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** Rectangles with these areas (any unit, largest first) filling a box, close to square. */
export function treemap(sizes: number[], box: Tile): Tile[] {
  const total = sizes.reduce((a, b) => a + b, 0);
  if (!(total > 0)) return [];
  const scale = (box.w * box.h) / total;
  const areas = sizes.map((s) => s * scale);
  const out: Tile[] = [];
  let { x, y, w, h } = box;
  for (let i = 0; i < areas.length; ) {
    const side = Math.min(w, h);
    // Take tiles into this strip as long as that makes its worst one squarer.
    let [sum, end, worst] = [0, i, Infinity];
    while (end < areas.length) {
      const s = sum + areas[end]!;
      const thick = s / side;
      const now = Math.max(...[areas[i]!, areas[end]!].map((a) => Math.max(a / thick / thick, (thick * thick) / a)));
      if (now > worst) break;
      [sum, worst] = [s, now];
      end++;
    }
    const thick = sum / side;
    const wide = w >= h;
    let at = 0;
    for (; i < end; i++) {
      const long = areas[i]! / thick;
      out.push(wide ? { x, y: y + at, w: thick, h: long } : { x: x + at, y, w: long, h: thick });
      at += long;
    }
    if (wide) [x, w] = [x + thick, w - thick];
    else [y, h] = [y + thick, h - thick];
  }
  return out;
}

/** <fc-heatmap symbols="…">: tiles sized by weight, coloured by change (full colour at 3%). */
export class FcHeatmap extends Widget {
  static override css = `
:host { height: 320px; } ul { all: unset; display: block; position: absolute; inset: 0 0 22px; } li { all: unset; position: absolute; box-sizing: border-box; overflow: hidden;
  border: 1px solid var(--_bg); display: grid; place-content: center; text-align: center; font-size: 13px; line-height: 1.3; }
.note { position: absolute; bottom: 0; padding: 0 4px; }`;

  protected start() {
    const list = el("ul");
    list.setAttribute("role", "list");
    const note = el("div", "muted note");
    let latest: Quote[] = [];
    const paint = () => {
      const [w, h] = [list.clientWidth, list.clientHeight];
      if (!w || !h) return;
      const weighed = latest.every((q) => q.weight && q.weight > 0);
      const quotes = weighed ? [...latest].sort((a, b) => b.weight! - a.weight!) : latest;
      const tiles = treemap(quotes.map((q) => (weighed ? q.weight! : 1)), { x: 0, y: 0, w, h });
      list.replaceChildren(
        ...quotes.map((q, i) => {
          const t = tiles[i]!;
          const c = change(q);
          const li = el("li");
          if (t.w > 46 && t.h > 34) li.append(el("b", "", nameOf(q)), el("span", "", c ? percentText(c.percent) : ""));
          li.title = sentence(q);
          li.setAttribute("aria-label", li.title);
          const share = 12 + Math.min(1, Math.abs(c?.percent ?? 0) / 3) * 43;
          Object.assign(li.style, {
            left: `${t.x}px`,
            top: `${t.y}px`,
            width: `${t.w}px`,
            height: `${t.h}px`,
            background: c && c.dir !== "flat" ? `color-mix(in srgb, var(--_${c.dir}) ${share.toFixed(0)}%, var(--_bg))` : "var(--_border)",
          });
          return li;
        }),
      );
      note.textContent = `${weighed ? "" : "equal sizes · "}${sourcesText(latest)}`;
    };
    const size = new ResizeObserver(paint);
    const off = board(this, (quotes) => {
      latest = quotes;
      if (!list.isConnected) {
        this.root.replaceChildren(list, note);
        size.observe(list);
      }
      paint();
    });
    return () => {
      off();
      size.disconnect();
    };
  }
}
