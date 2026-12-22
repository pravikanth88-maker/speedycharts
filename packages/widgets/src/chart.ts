// <fc-chart>: the full SpeedyCharts chart. The engine is fetched when one comes into view.
import type { ChartHandle, ChartLook, ChartStyle, IndicatorSpec } from "@speedycharts/chart";
import { el, stateText, Widget } from "./base";
import { providerFor, type Bar, type BarSeries } from "./provider";

const STYLES = ["candles", "hollow", "ohlc", "heikin-ashi", "line", "area", "baseline"];
/** Bars asked for. */
const BARS = 1000;
const UNITS: Record<string, number> = { s: 1, m: 60, h: 3600, d: 86_400, w: 604_800 };

/** "1D" → "1d": lower case, except a month ("1M"; "1m" is a minute). */
export function intervalOf(v: string | null): { name: string; secs: number } {
  const m = /^(\d{1,3})([smhdwDWHM])$/.exec((v ?? "1d").trim());
  if (!m) return { name: "1d", secs: 86_400 };
  if (m[2] === "M") return { name: `${m[1]}M`, secs: Number(m[1]) * 30 * 86_400 };
  const unit = m[2]!.toLowerCase();
  return { name: `${Number(m[1])}${unit}`, secs: Number(m[1]) * UNITS[unit]! };
}

/** "ema:20,rsi:14,macd:12:26:9" → indicators by kind and parameters. */
export function indicatorsOf(v: string | null): IndicatorSpec[] {
  return (v ?? "")
    .split(",")
    .map((s) => s.trim().split(":"))
    .filter(([kind]) => kind)
    .map(([kind, ...params]) => {
      const n = params.map(Number).filter(Number.isFinite);
      return n.length ? { kind: kind!.toLowerCase(), params: n } : { kind: kind!.toLowerCase() };
    });
}

/** The newest drawings of an `.fcanalysis` file, locked, as the engine loads them. */
export function drawingsOf(json: string): string {
  const a = JSON.parse(json) as { type?: string; revisions?: Array<{ drawings?: { layers?: object[]; drawings?: object[] } }> };
  const doc = a.type === "speedycharts.analysis" ? a.revisions?.at(-1)?.drawings : undefined;
  if (!doc || !Array.isArray(doc.layers) || !Array.isArray(doc.drawings)) throw new Error("not an analysis file");
  return JSON.stringify({ ...doc, layers: doc.layers.map((l) => ({ ...l, locked: true })) });
}

const why = (e: unknown) => (e instanceof Error ? e.message : String(e));

export class FcChart extends Widget {
  static override css = `:host { height: 420px; } .host { position: absolute; inset: 0; } .msg { position: absolute; inset: auto 0 0; padding: 6px 12px; z-index: 1; }`;
  private chart: ChartHandle | null = null;
  private inView = true;

  private look(): ChartLook {
    const style = this.getAttribute("chart-style") ?? "candles";
    return { theme: this.isDark ? "dark" : "light", style: (STYLES.includes(style) ? style : "candles") as ChartStyle, volume: "overlay" };
  }

  protected start() {
    let stopped = false;
    let off = () => {};
    const sr = el("p", "sr");
    const msg = el("div", "msg muted", document.createElement("slot"));
    this.root.replaceChildren(sr, msg);
    const say = (text: string) => {
      msg.textContent = text;
      if (!msg.isConnected) this.root.append(msg);
    };
    this.run(sr, msg, say, () => stopped, (f) => (off = f)).catch((e: unknown) => {
      if (!stopped) say(`Not available: ${why(e)}`);
    });
    return () => {
      stopped = true;
      off();
      this.chart?.destroy();
      this.chart = null;
    };
  }

  private async run(sr: HTMLElement, msg: HTMLElement, say: (text: string) => void, stopped: () => boolean, onEnd: (f: () => void) => void) {
    const symbol = this.symbols[0];
    if (!symbol) throw new Error("no symbol given");
    const { name: interval, secs } = intervalOf(this.getAttribute("interval"));
    const provider = providerFor(symbol, this.src);
    const to = Math.ceil(Date.now() / 60_000) * 60;
    // Naming what is used leaves the other chart types out of the widgets' files.
    const [api, bars] = await Promise.all([import("@speedycharts/chart").then(({ createChart }) => ({ createChart })), provider.getBars({ symbol, interval, from: to - secs * BARS, to })]);
    if (stopped()) return;
    if (!bars.time.length) throw new Error(`no bars for ${symbol}`);

    const make = async (host: "worker" | "main") => {
      const box = el("div", "host");
      this.root.append(box);
      let chart: ChartHandle | null = null;
      try {
        chart = api.createChart(box, { host, shareWorker: true, look: this.look(), onIndicatorError: (_, m) => say(m) });
        this.chart = chart;
        this.fill(chart, symbol, interval, bars);
        await chart.ready;
        return chart;
      } catch (e) {
        if (!stopped()) chart?.destroy();
        this.chart = null;
        box.remove();
        throw e;
      }
    };
    // A page's security policy can forbid workers: then the chart runs on the page itself.
    const chart = await make("worker").catch((e: unknown) => {
      if (stopped()) throw e;
      return make("main");
    });
    if (stopped()) return;
    msg.remove();
    chart.setPaused(!this.inView);
    sr.textContent = `${symbol} chart, ${interval} bars, last ${bars.close[bars.close.length - 1]}. Source: ${bars.source}, ${stateText(bars.state)}.`;

    indicatorsOf(this.getAttribute("indicators")).forEach((spec, i) => chart.setIndicator(i + 1, spec));
    if (provider.subscribeBars && bars.state !== "eod") {
      const live = { source: bars.source, kind: bars.state, ageMs: 0 };
      const one = (b: Bar) => {
        const col = (k: keyof Bar) => Float64Array.of(b[k]);
        return { time: col("time"), open: col("open"), high: col("high"), low: col("low"), close: col("close"), volume: col("volume") };
      };
      onEnd(
        provider.subscribeBars(
          symbol,
          interval,
          (b) => chart.updateLive({ ...live, connected: true, bars: one(b) }),
          (connected) => connected || chart.updateLive({ ...live, connected }),
        ),
      );
    }
    const file = this.getAttribute("analysis");
    if (!file) return;
    try {
      const res = await fetch(file);
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      const doc = drawingsOf(await res.text());
      if (!stopped()) chart.drawing({ op: "load", doc });
    } catch (e) {
      if (!stopped()) say(`The analysis could not be shown: ${why(e)}`);
    }
  }

  private fill(chart: ChartHandle, symbol: string, interval: string, b: BarSeries) {
    const col = (a: ArrayLike<number> | undefined) => (a ? Float64Array.from(a) : new Float64Array(b.time.length));
    chart.setBars({
      symbol: this.getAttribute("title-text") ?? symbol.replace(/^[^:]*:/, ""),
      detail: `${interval} · ${b.source}${b.state === "live" ? "" : ` · ${stateText(b.state)}`}`,
      utcOffsetSecs: b.utcOffsetSecs ?? 0,
      time: col(b.time),
      open: col(b.open),
      high: col(b.high),
      low: col(b.low),
      close: col(b.close),
      volume: col(b.volume),
    });
  }

  protected override shown(visible: boolean) {
    this.inView = visible;
    this.chart?.setPaused(!visible);
  }

  protected override themed() {
    this.chart?.setLook(this.look());
  }
}
