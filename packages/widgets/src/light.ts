// The light widgets: plain DOM and a 2D canvas, never the chart engine.
import { bigText, change, changeText, el, nameOf, noteText, percentText, priceText, sentence, sourcesText, Widget } from "./base";
import { providerFor, watchQuotes, type BarSeries, type Quote } from "./provider";

/** Runs `paint` with every quote known so far, at most once a frame. */
function follow(w: Widget, symbols: string[], paint: (quotes: Map<string, Quote>, error: string | null) => void): () => void {
  const quotes = new Map<string, Quote>();
  let error: string | null = symbols.length ? null : "no symbol given";
  let frame = 0;
  const later = () => {
    frame ||= requestAnimationFrame(() => {
      frame = 0;
      paint(quotes, error);
    });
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
    cancelAnimationFrame(frame);
  };
}

export const failed = (why: string) => el("div", "muted", `Not available: ${why}`);
const setText = (e: HTMLElement, s: string) => {
  if (e.textContent !== s) e.textContent = s;
};
const setClass = (e: HTMLElement, c: string) => {
  if (e.className !== c) e.className = c;
};

/** A price and its change in one line, updated in place. */
class Line {
  readonly name = el("b");
  readonly price = el("span");
  readonly move = el("span");
  readonly node = el("span", "line", this.name, this.price, this.move);

  update(q: Quote) {
    setText(this.name, nameOf(q));
    setText(this.price, priceText(q.last));
    setText(this.move, changeText(q));
    setClass(this.move, change(q)?.dir ?? "");
    this.node.title = noteText(q);
  }
}

/** <fc-ticker symbols="A,B">: prices in a row. */
export class FcTicker extends Widget {
  static override css = `.row { display: flex; flex-wrap: wrap; gap: 6px 20px; padding: 8px 12px; } .row.muted { padding-top: 0; } .line { display: inline-flex; gap: 8px; }`;

  protected start() {
    const lines = new Map(this.symbols.map((s) => [s, new Line()]));
    const row = el("div", "row");
    const note = el("div", "row muted");
    return follow(this, this.symbols, (quotes, error) => {
      if (!quotes.size) return error ? this.root.replaceChildren(failed(error)) : undefined;
      if (!row.isConnected) this.root.replaceChildren(row, note);
      for (const [s, line] of lines) {
        const q = quotes.get(s);
        if (!q) continue;
        line.update(q);
        if (!line.node.isConnected) row.replaceChildren(...[...lines].filter(([k]) => quotes.has(k)).map(([, l]) => l.node));
      }
      setText(note, sourcesText(quotes.values()));
    });
  }
}

/** <fc-ticker-tape symbols="…">: prices running by; still for people who asked for less motion. */
export class FcTickerTape extends Widget {
  static override css = `
:host { overflow: hidden; border-block: 1px solid var(--_border); }
.track { display: flex; width: max-content; padding: 8px 0; animation: run var(--_secs, 40s) linear infinite; will-change: transform; }
.track > div { display: flex; } .line { display: inline-flex; gap: 8px; padding: 0 16px; white-space: nowrap; } .copy { user-select: none; }
:host(:hover) .track, :host([data-away]) .track { animation-play-state: paused; }
@keyframes run { to { transform: translateX(-50%); } }
@media (prefers-reduced-motion: reduce) { :host { overflow-x: auto; } .track { animation: none; } .track > .copy { display: none; } }`;

  protected start() {
    // Two copies, so the end runs into the start; only the first is read out.
    const copies = [0, 1].map(() => {
      const lines = new Map(this.symbols.map((s) => [s, new Line()]));
      const note = el("span", "muted line");
      return { lines, note, node: el("div", "", ...[...lines.values()].map((l) => l.node), note) };
    });
    copies[1]!.node.className = "copy";
    copies[1]!.node.setAttribute("aria-hidden", "true");
    const track = el("div", "track", ...copies.map((c) => c.node));
    return follow(this, this.symbols, (quotes, error) => {
      if (!quotes.size) return error ? this.root.replaceChildren(failed(error)) : undefined;
      if (!track.isConnected) this.root.replaceChildren(track);
      for (const { lines, note } of copies) {
        for (const [s, line] of lines) {
          const q = quotes.get(s);
          line.node.style.display = q ? "" : "none";
          if (q) line.update(q);
        }
        setText(note, sourcesText(quotes.values()));
      }
      const secs = `${Math.max(12, Math.round(copies[0]!.node.offsetWidth / 45))}s`;
      if (track.style.getPropertyValue("--_secs") !== secs) track.style.setProperty("--_secs", secs);
    });
  }

  protected override shown(visible: boolean) {
    this.toggleAttribute("data-away", !visible);
  }
}

const DAY = 86_400;
/** Look back this far, in bars of this interval. */
const RANGES: Record<string, [secs: number, interval: string]> = {
  "1D": [DAY, "5m"],
  "1W": [7 * DAY, "30m"],
  "1M": [31 * DAY, "4h"],
  "3M": [92 * DAY, "1d"],
  "6M": [183 * DAY, "1d"],
  "1Y": [366 * DAY, "1d"],
  "5Y": [5 * 366 * DAY, "1w"],
};

export function rangeOf(name: string | null): { from: number; to: number; interval: string } {
  const [secs, interval] = RANGES[(name ?? "1M").toUpperCase()] ?? RANGES["1M"]!;
  const to = Math.ceil(Date.now() / 60_000) * 60;
  return { from: to - secs, to, interval };
}

/** A price line with a soft fill, on a 2D canvas. */
class Spark {
  readonly canvas = el("canvas", "spark");
  private bars: BarSeries | null = null;
  private last: number | null = null;
  private drawn = "";
  private readonly size = new ResizeObserver(() => this.draw(true));
  private color: (n: "up" | "down") => string;

  constructor(color: (n: "up" | "down") => string) {
    this.color = color;
    this.canvas.setAttribute("aria-hidden", "true"); // the words beside it say the same
    this.size.observe(this.canvas);
  }

  set(bars: BarSeries) {
    this.bars = bars;
    this.draw(true);
  }

  price(last: number) {
    this.last = last;
    this.draw(false);
  }

  /** From the first bar's open to now, or null without bars. */
  get percent(): number | null {
    const first = this.bars?.open[0];
    const n = this.bars?.close.length ?? 0;
    if (!first || !n) return null;
    return ((this.last ?? this.bars!.close[n - 1]!) / first - 1) * 100;
  }

  draw(force: boolean) {
    const b = this.bars;
    const n = b?.close.length ?? 0;
    const [w, h] = [this.canvas.clientWidth, this.canvas.clientHeight];
    if (!b || n < 2 || !w || !h) return;
    if (!force && `${this.last}` === this.drawn) return;
    this.drawn = `${this.last}`;
    const dpr = devicePixelRatio || 1;
    this.canvas.width = Math.round(w * dpr);
    this.canvas.height = Math.round(h * dpr);
    const c = this.canvas.getContext("2d")!;
    c.scale(dpr, dpr);
    const at = (i: number) => (i === n - 1 && this.last !== null ? this.last : b.close[i]!);
    let [lo, hi] = [Infinity, -Infinity];
    for (let i = 0; i < n; i++) {
      lo = Math.min(lo, at(i));
      hi = Math.max(hi, at(i));
    }
    const y = (p: number) => (hi > lo ? 3 + ((hi - p) / (hi - lo)) * (h - 6) : h / 2);
    const color = this.color((this.percent ?? 0) >= 0 ? "up" : "down");
    c.beginPath();
    for (let i = 0; i < n; i++) c.lineTo((i / (n - 1)) * w, y(at(i)));
    c.strokeStyle = color;
    c.lineWidth = 1.75;
    c.lineJoin = "round";
    c.stroke();
    c.lineTo(w, h);
    c.lineTo(0, h);
    c.closePath();
    c.globalAlpha = 0.14;
    c.fillStyle = color;
    c.fill();
  }

  end() {
    this.size.disconnect();
  }
}

abstract class WithSpark extends Widget {
  protected spark: Spark | null = null;

  /** Load the range into a new line; `done` hears of a failure. */
  protected load(done: (error: string | null) => void): () => void {
    const spark = (this.spark = new Spark((n) => this.color(n)));
    let stopped = false;
    const symbol = this.symbols[0];
    (async () => {
      if (!symbol) throw new Error("no symbol given");
      const bars = await providerFor(symbol, this.src).getBars({ symbol, ...rangeOf(this.getAttribute("range")) });
      if (stopped) return;
      spark.set(bars);
      done(null);
    })().catch((e: unknown) => {
      if (!stopped) done(e instanceof Error ? e.message : String(e));
    });
    return () => {
      stopped = true;
      spark.end();
    };
  }

  protected get range() {
    return (this.getAttribute("range") ?? "1M").toUpperCase();
  }

  protected override themed() {
    this.spark?.draw(true);
  }
}

/** <fc-mini-chart symbol="…" range="1M">: a small price line with its change. */
export class FcMiniChart extends WithSpark {
  static override css = `
:host { height: 120px; } .box { display: flex; flex-direction: column; height: 100%; box-sizing: border-box; padding: 8px 12px; }
.head { display: flex; gap: 8px; align-items: baseline; } .head .price { margin-left: auto; } .spark { flex: 1; min-height: 0; width: 100%; display: block; }`;

  protected start() {
    const name = el("b");
    const price = el("span", "price");
    const move = el("span");
    const sr = el("p", "sr");
    const note = el("div", "muted");
    let q: Quote | undefined;
    let problem: string | null = null;
    const paint = () => {
      if (!q) return;
      setText(name, nameOf(q));
      setText(price, priceText(q.last));
      this.spark!.price(q.last);
      const p = this.spark!.percent;
      setText(move, p === null ? "" : `${p > 0 ? "▲" : p < 0 ? "▼" : "■"} ${percentText(p)}`);
      setClass(move, p === null ? "" : p > 0 ? "up" : p < 0 ? "down" : "");
      setText(note, problem ? `No chart: ${problem}` : `${this.range} · ${noteText(q)}`);
      setText(sr, p === null ? sentence(q) : `${sentence(q)}. ${percentText(p)} over ${this.range}.`);
    };
    const offSpark = this.load((e) => {
      problem = e;
      paint();
    });
    const box = el("div", "box", el("div", "head", name, price, move), this.spark!.canvas, note, sr);
    const off = follow(this, this.symbols.slice(0, 1), (quotes, error) => {
      q = [...quotes.values()][0];
      if (!q) return error ? this.root.replaceChildren(failed(error)) : undefined;
      if (!box.isConnected) this.root.replaceChildren(box);
      paint();
    });
    return () => {
      off();
      offSpark();
    };
  }
}

/** <fc-overview symbol="…">: price, change, a line of the range and the day's figures. */
export class FcOverview extends WithSpark {
  static override css = `
:host { border: 1px solid var(--_border); border-radius: 8px; padding: 14px 16px; }
.price { font-size: 28px; font-weight: 600; line-height: 1.2; } .spark { width: 100%; height: 90px; display: block; margin: 10px 0; }
dl { display: grid; grid-template-columns: repeat(auto-fit, minmax(110px, 1fr)); gap: 8px 16px; margin: 0 0 10px; } dt { color: var(--_muted); font-size: 12px; } dd { margin: 0; }`;

  protected start() {
    const name = el("div");
    const price = el("span", "price");
    const move = el("div");
    const stats = el("dl");
    const note = el("div", "muted");
    const sr = el("p", "sr");
    let problem: string | null = null;
    const offSpark = this.load((e) => (problem = e));
    const box = el("div", "", name, price, move, this.spark!.canvas, stats, note, sr);
    const cells = new Map<string, HTMLElement>();
    const stat = (label: string, v: string | null) => {
      if (v === null) return;
      let dd = cells.get(label);
      if (!dd) {
        cells.set(label, (dd = el("dd")));
        stats.append(el("div", "", el("dt", "", label), dd));
      }
      setText(dd, v);
    };
    const off = follow(this, this.symbols.slice(0, 1), (quotes, error) => {
      const q = [...quotes.values()][0];
      if (!q) return error ? this.root.replaceChildren(failed(error)) : undefined;
      if (!box.isConnected) this.root.replaceChildren(box);
      setText(name, nameOf(q));
      setText(price, priceText(q.last) + (q.currency ? ` ${q.currency}` : ""));
      const c = change(q);
      setText(move, c ? `${changeText(q)} (${c.value > 0 ? "+" : c.value < 0 ? "−" : ""}${priceText(Math.abs(c.value))})${q.basis === "24h" ? " in 24 h" : " on the day"}` : "");
      setClass(move, c?.dir ?? "");
      this.spark!.price(q.last);
      const p = (v?: number) => (v === undefined ? null : priceText(v));
      if (q.basis !== "24h") stat("Open", p(q.open));
      stat("High", p(q.high));
      stat("Low", p(q.low));
      stat(q.basis === "24h" ? "24 h ago" : "Previous close", p(q.prevClose));
      stat("Volume", q.volume ? bigText(q.volume) : null);
      setText(note, `${problem ? `No line: ${problem}` : `Line: ${this.range}`} · ${noteText(q)}`);
      setText(sr, sentence(q));
    });
    return () => {
      off();
      offSpark();
    };
  }
}
