// What every widget shares: a shadow root, theme colours, starting when it can be seen,
// and words for prices.
import type { DataState, Quote } from "./provider";

/** Importing this package where there is no DOM (server rendering) must not fail. */
const Base = (globalThis.HTMLElement ?? class {}) as typeof HTMLElement;

const CSS_TEXT = `
:host { display: block; box-sizing: border-box; position: relative; color: var(--_text); background: var(--_bg);
  font: 14px/1.4 var(--fc-font, system-ui, -apple-system, "Segoe UI", Roboto, sans-serif); font-variant-numeric: tabular-nums;
  --_bg: var(--fc-bg, #ffffff); --_text: var(--fc-text, #1b1f27); --_muted: var(--fc-muted, #5d6470); --_border: var(--fc-border, #dfe2e7);
  --_up: var(--fc-up-color, #087a6e); --_down: var(--fc-down-color, #c82d2d); }
:host([hidden]) { display: none; }
:host([data-dark]) { --_bg: var(--fc-bg, #131722); --_text: var(--fc-text, #d5d9e2); --_muted: var(--fc-muted, #98a0ae); --_border: var(--fc-border, #2b303b);
  --_up: var(--fc-up-color, #26a69a); --_down: var(--fc-down-color, #f26d6a); }
.up { color: var(--_up); } .down { color: var(--_down); } .muted { color: var(--_muted); font-size: 12px; }
.sr { position: absolute; width: 1px; height: 1px; margin: 0; overflow: hidden; clip-path: inset(50%); white-space: nowrap; }
`;

const sheets = new Map<string, CSSStyleSheet>();
function sheet(css: string): CSSStyleSheet {
  let s = sheets.get(css);
  if (!s) {
    // Allowed under any Content-Security-Policy, unlike a <style> element.
    s = new CSSStyleSheet();
    s.replaceSync(css);
    sheets.set(css, s);
  }
  return s;
}

type Child = Node | string | null;
export function el<K extends keyof HTMLElementTagNameMap>(tag: K, className = "", ...children: Child[]): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag);
  if (className) e.className = className;
  e.append(...children.filter((c) => c !== null));
  return e;
}

export abstract class Widget extends Base {
  static css = "";
  static observedAttributes = ["symbol", "symbols", "data-src", "theme", "range", "interval", "chart-style", "indicators", "analysis", "title-text"];

  protected root!: ShadowRoot;
  private seen: IntersectionObserver | null = null;
  private stopFn: (() => void) | null = null;
  private visible = false;
  private dark?: MediaQueryList;
  private queued = false;
  private readonly recolor = () => this.applyTheme();

  /** Fill `this.root` and follow the data; returns what ends it. Runs when first seen. */
  protected abstract start(): () => void;
  /** It came into view or left it. */
  protected shown(_visible: boolean) {}
  /** Colours changed. */
  protected themed() {}

  get src() {
    return this.getAttribute("data-src");
  }

  get symbols(): string[] {
    return (this.getAttribute("symbols") ?? this.getAttribute("symbol") ?? "")
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);
  }

  connectedCallback() {
    if (!this.root) {
      this.root = this.attachShadow({ mode: "open" });
      this.root.adoptedStyleSheets = [sheet(CSS_TEXT), sheet((this.constructor as typeof Widget).css)];
      // The page's own content stays until there is data (and for browsers without scripts).
      this.root.append(document.createElement("slot"));
    }
    this.dark = matchMedia("(prefers-color-scheme: dark)");
    this.dark.addEventListener("change", this.recolor);
    this.applyTheme();
    this.seen = new IntersectionObserver(
      (entries) => {
        this.visible = entries[entries.length - 1]!.isIntersecting;
        if (this.visible && !this.stopFn) this.stopFn = this.start();
        else if (this.stopFn) this.shown(this.visible);
      },
      { rootMargin: "100px" },
    );
    this.seen.observe(this);
  }

  disconnectedCallback() {
    this.seen?.disconnect();
    this.dark?.removeEventListener("change", this.recolor);
    this.stopFn?.();
    this.stopFn = null;
  }

  attributeChangedCallback(name: string, old: string | null, now: string | null) {
    if (old === now || !this.root) return;
    if (name === "theme") return this.applyTheme();
    if (!this.stopFn || this.queued) return;
    // Several attributes set in a row are one change.
    this.queued = true;
    queueMicrotask(() => {
      this.queued = false;
      if (!this.stopFn) return;
      this.stopFn();
      this.stopFn = this.start();
      this.shown(this.visible);
    });
  }

  get isDark() {
    const t = this.getAttribute("theme");
    return t === "dark" || (t !== "light" && !!this.dark?.matches);
  }

  private applyTheme() {
    this.toggleAttribute("data-dark", this.isDark);
    this.themed();
  }

  protected color(name: "up" | "down"): string {
    return getComputedStyle(this).getPropertyValue(`--_${name}`).trim();
  }
}

/** Digits a price needs: at least two, more for small ones. */
export function priceText(p: number): string {
  const a = Math.abs(p);
  const digits = a >= 1 || a === 0 ? 2 : Math.min(8, 2 - Math.floor(Math.log10(a)));
  return p.toLocaleString(undefined, { minimumFractionDigits: 2, maximumFractionDigits: digits });
}

export function change(q: Quote): { value: number; percent: number; dir: "up" | "down" | "flat" } | null {
  if (!q.prevClose) return null;
  const value = q.last - q.prevClose;
  return { value, percent: (value / q.prevClose) * 100, dir: value > 0 ? "up" : value < 0 ? "down" : "flat" };
}

export function percentText(p: number): string {
  return `${p > 0 ? "+" : p < 0 ? "−" : ""}${Math.abs(p).toFixed(2)}%`;
}

/** "▲ +1.20%": never colour alone. */
export function changeText(q: Quote): string {
  const c = change(q);
  return c ? `${c.dir === "up" ? "▲" : c.dir === "down" ? "▼" : "■"} ${percentText(c.percent)}` : "";
}

export function bigText(n: number): string {
  return n.toLocaleString(undefined, { notation: "compact", maximumFractionDigits: 2 });
}

const STATES: Record<DataState, string> = { live: "live", delayed: "delayed", eod: "end of day" };
export const stateText = (state: DataState) => STATES[state];

/** "Binance · live · 14:05" */
export function noteText(q: Pick<Quote, "source" | "state" | "time">): string {
  const d = new Date(q.time * 1000);
  const when = q.state === "eod" ? d.toLocaleDateString(undefined, { dateStyle: "medium" }) : d.toLocaleTimeString(undefined, { timeStyle: "short" });
  return `${q.source} · ${stateText(q.state)} · ${when}`;
}

/** One quote in a sentence, for screen readers and search engines. */
export function sentence(q: Quote): string {
  const c = change(q);
  const moved = c ? `, ${c.dir === "flat" ? "unchanged" : `${c.dir} ${Math.abs(c.percent).toFixed(2)} percent`}${q.basis === "24h" ? " in 24 hours" : ""}` : "";
  return `${q.name ?? q.symbol}: ${priceText(q.last)}${q.currency ? ` ${q.currency}` : ""}${moved} (${noteText(q)})`;
}

/** Where the quotes come from and how current they are, each once. */
export const sourcesText = (quotes: Iterable<Quote>) => [...new Set([...quotes].map((q) => `${q.source}, ${stateText(q.state)}`))].join("; ");

export const nameOf = (q: Quote) => q.name ?? q.symbol.replace(/^[^:]*:/, "");
