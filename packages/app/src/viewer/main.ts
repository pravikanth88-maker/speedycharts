// The page inside a shared file: look around, step through versions, play what happened.
// It has no way to export data, and makes no network requests.
import { createChart, type BarData, type ChartHandle, type DrawingDocument } from "@speedycharts/chart";
import { latest, levelStatus, locked } from "../analysis";
import { decrypt, fromBase64, unpackPackage, type SharePackage } from "../package";
import { barDate, buildStory, drawCaptions, isIntraday, storySteps, type StoryStep } from "../story";
import "./viewer.css";

type Child = Node | string;
function el<K extends keyof HTMLElementTagNameMap>(tag: K, props: Partial<HTMLElementTagNameMap[K]> = {}, ...children: Child[]): HTMLElementTagNameMap[K] {
  const e = Object.assign(document.createElement(tag), props);
  e.append(...children);
  return e;
}

const COLS = ["time", "open", "high", "low", "close", "volume"] as const;
const cut = (b: BarData, from: number, to: number): BarData => ({ ...b, ...(Object.fromEntries(COLS.map((c) => [c, b[c].slice(from, to)])) as unknown as Pick<BarData, (typeof COLS)[number]>) });

async function openPackage(): Promise<SharePackage> {
  const slot = document.getElementById("package");
  if (!slot) throw new Error("This page has no chart in it");
  const data = fromBase64((slot.textContent ?? "").trim());
  if (slot.dataset.encrypted !== "true") return unpackPackage(data);
  const inLink = new URLSearchParams(location.hash.slice(1)).get("key");
  if (inLink) return unpackPackage(await decrypt(data, inLink));
  return new Promise((resolve) => {
    const input = el("input", { type: "password", autocomplete: "off" });
    input.setAttribute("aria-label", "Key");
    const error = el("p");
    error.setAttribute("role", "alert");
    const form = el("form", { className: "key" }, el("p", {}, "This chart is protected. Enter the key you were given."), input, el("button", {}, "Open"), error);
    form.onsubmit = async (e) => {
      e.preventDefault();
      try {
        const p = await unpackPackage(await decrypt(data, input.value));
        form.remove();
        resolve(p);
      } catch (x) {
        error.textContent = x instanceof Error ? x.message : String(x);
      }
    };
    document.body.append(form);
    input.focus();
  });
}

async function start() {
  const p = await openPackage();
  const { analysis, bars } = p;
  const dark = p.look.theme !== "light";
  document.documentElement.dataset.theme = dark ? "dark" : "light";
  document.title = analysis.title;
  let at = Math.min(p.at, analysis.revisions.length - 1);
  const hiddenLayers = new Set<number>();

  const host = el("div", { className: "chart" });
  const captions = el("canvas", { className: "captions" });
  const status = el("div", { className: "note" });
  const side = el("aside");
  const controls = el("div", { className: "controls" });
  document.body.append(
    el("header", {}, el("h1", {}, analysis.title), el("span", {}, [analysis.instrument.symbol, latest(analysis).view.timeframe, analysis.author].filter(Boolean).join(" · "))),
    el("main", {}, el("div", { className: "stage" }, host, captions, controls), side),
    el("footer", {}, p.footer),
  );

  const chart: ChartHandle = createChart(host, { host: "main", look: p.look });
  chart.setBars(cut(bars, 0, bars.time.length));
  p.indicators.forEach((spec, i) => chart.setIndicator(i + 1, spec));
  const draw = () => {
    const doc: DrawingDocument = locked(analysis.revisions[at]!.drawings);
    chart.drawing({ op: "load", doc: JSON.stringify({ ...doc, layers: doc.layers.map((l) => ({ ...l, visible: l.visible && !hiddenLayers.has(l.id) })) }) });
  };
  draw();
  const home = () => {
    const v = analysis.revisions[at]!.view;
    if (v.to > v.from) chart.setViewTimes(v.from, v.to);
  };
  home();

  // What happened.
  let steps: StoryStep[] = [];
  let story: ReturnType<typeof buildStory> | null = null;
  let i = 0;
  let timer = 0;
  let shown = bars.time.length;
  const play = el("button", { className: "main" }, "Play what happened");
  const slider = el("input", { type: "range", min: "0", hidden: true });
  slider.setAttribute("aria-label", "Position in the story");
  const exit = el("button", { hidden: true }, "Back to the chart");
  const paint = () => {
    const ctx = captions.getContext("2d")!;
    const dpr = devicePixelRatio || 1;
    captions.width = Math.round(captions.clientWidth * dpr);
    captions.height = Math.round(captions.clientHeight * dpr);
    if (!story) return;
    ctx.scale(dpr, dpr);
    drawCaptions(ctx, captions.clientWidth, captions.clientHeight, dark, story, steps[i]!, bars);
  };
  const show = (n: number) => {
    if (n > shown) chart.updateLive({ kind: "replay", source: "Replay", connected: true, ageMs: 0, bars: cut(bars, shown, n) });
    else if (n < shown) {
      chart.setBars(cut(bars, 0, n));
      chart.updateLive({ kind: "replay", source: "Replay", connected: true, ageMs: 0 });
    }
    shown = n;
    if (!story) return;
    const back = Math.max(20, Math.min(120, story.end - story.start));
    const [t0, t1] = [bars.time[Math.max(0, story.start - back)]!, bars.time[story.end - 1]!];
    chart.setViewTimes(t0, t1 + (t1 - t0) * 0.06);
  };
  const go = (k: number, playing: boolean) => {
    clearTimeout(timer);
    i = k;
    slider.value = String(k);
    show(steps[k]!.shown);
    paint();
    const more = k < steps.length - 1;
    play.textContent = playing && more ? "Pause" : more ? "Play" : "Play again";
    if (playing && more) timer = window.setTimeout(() => go(k + 1, true), steps[k]!.secs * 1000);
  };
  const stop = () => {
    clearTimeout(timer);
    if (!story) return;
    story = null;
    slider.hidden = exit.hidden = true;
    play.textContent = "Play what happened";
    chart.updateLive(null);
    chart.setBars(cut(bars, 0, bars.time.length));
    shown = bars.time.length;
    paint();
    home();
  };
  play.onclick = () => {
    if (story) return play.textContent === "Pause" ? go(i, false) : go(i >= steps.length - 1 ? 0 : i, true);
    try {
      story = buildStory(analysis, at, bars, []);
    } catch (e) {
      status.textContent = e instanceof Error ? e.message : String(e);
      return;
    }
    steps = storySteps(story, 4);
    slider.max = String(steps.length - 1);
    slider.hidden = exit.hidden = false;
    go(0, true);
  };
  slider.oninput = () => go(Number(slider.value), false);
  exit.onclick = stop;
  controls.append(play, slider, exit, status);
  new ResizeObserver(paint).observe(captions);

  // The side: versions, notes, levels, layers.
  const fill = () => {
    const r = analysis.revisions[at]!;
    side.replaceChildren();
    if (analysis.revisions.length > 1) {
      const range = el("input", { type: "range", min: "0", max: String(analysis.revisions.length - 1), value: String(at) });
      range.setAttribute("aria-label", "Version");
      range.onchange = () => {
        stop();
        at = Number(range.value);
        draw();
        fill();
      };
      side.append(el("h2", {}, `Version ${at + 1} of ${analysis.revisions.length}`), range);
    }
    side.append(el("p", { className: "note" }, `${new Date(r.at).toLocaleString()}${r.note ? `: ${r.note}` : ""}`));
    if (r.text) side.append(el("p", { className: "text" }, r.text));
    const levels = levelStatus(analysis, at, bars, []);
    if (levels.length) {
      side.append(el("h2", {}, "Levels"));
      const intraday = isIntraday(bars.time);
      for (const s of levels) {
        const what = { open: "Open", hit: "Hit", broken: "Broken", missed: "Missed" }[s.state];
        const when = s.when === null ? "" : ` ${barDate(s.when, bars.utcOffsetSecs, intraday)}`;
        side.append(el("div", { className: "level" }, el("span", {}, `${s.name || s.level.kind} ${s.low === s.high ? s.low.toFixed(2) : `${s.low.toFixed(2)} to ${s.high.toFixed(2)}`}`), el("b", { className: s.state }, what + when)));
      }
    }
    const checks = (title: string, items: Array<{ name: string; on: boolean; set: (on: boolean) => void }>) => {
      if (!items.length) return;
      side.append(el("h2", {}, title));
      for (const x of items) {
        const box = el("input", { type: "checkbox", checked: x.on });
        box.onchange = () => x.set(box.checked);
        side.append(el("label", {}, box, ` ${x.name}`));
      }
    };
    checks(
      "Layers",
      r.drawings.layers.map((l) => ({
        name: l.name,
        on: !hiddenLayers.has(l.id),
        set: (on) => {
          if (on) hiddenLayers.delete(l.id);
          else hiddenLayers.add(l.id);
          draw();
        },
      })),
    );
    checks("Indicators", p.indicators.map((spec, k) => ({ name: [spec.kind, ...(spec.params ?? [])].join(" "), on: !off.has(k), set: (on) => (on ? (off.delete(k), chart.setIndicator(k + 1, spec)) : (off.add(k), chart.removeIndicator(k + 1))) })));
  };
  const off = new Set<number>();
  fill();
  await chart.ready;
}

start().catch((e: unknown) => document.body.append(el("p", { className: "fatal" }, `This chart could not be opened: ${e instanceof Error ? e.message : String(e)}`)));
