// Plays a replay story on a chart, and exports it as a GIF or a video.
import { useEffect, useMemo, useRef, useState } from "react";
import type { BarData, ChartHandle } from "@speedycharts/chart";
import type { Analysis } from "./analysis";
import { saveFile } from "./data";
import { setPrefs, usePrefs } from "./prefs";
import { cut } from "./Replay";
import type { Basis } from "./series";
import { buildStory, drawCaptions, storySteps, type StoryStep } from "./story";

interface Props {
  chart: ChartHandle;
  bars: BarData;
  basis: Basis;
  analysis: Analysis;
  /** The revision told. */
  at: number;
  dark: boolean;
  onExit: () => void;
  onMessage: (text: string) => void;
}

const SPEEDS = [1, 2, 4, 8, 16];

export function StoryBar({ chart, bars, basis, analysis, at, dark, onExit, onMessage }: Props) {
  const { replaySpeed } = usePrefs();
  const made = useMemo(() => {
    try {
      return { story: buildStory(analysis, at, bars, basis), error: null };
    } catch (e) {
      return { story: null, error: e instanceof Error ? e.message : String(e) };
    }
  }, [analysis, at, bars, basis]);
  const story = made.story;
  const steps = useMemo(() => (story ? storySteps(story, replaySpeed) : []), [story, replaySpeed]);
  const [i, setI] = useState(0);
  const [playing, setPlaying] = useState(false);
  const [exporting, setExporting] = useState<string | null>(null);
  const cancel = useRef(false);
  const drawn = useRef(0);
  const captions = useRef<HTMLCanvasElement>(null);

  useEffect(() => {
    if (made.error) onMessage(made.error);
  }, [made.error]);

  /** Show the first `shown` bars, always in the same frame of dates. */
  const show = (shown: number) => {
    if (!story) return;
    const from = drawn.current;
    if (shown === from) return;
    if (shown > from && from > 0) chart.updateLive({ kind: "replay", source: "Replay", connected: true, ageMs: 0, bars: cut(bars, from, shown) });
    else {
      chart.setBars(cut(bars, 0, shown));
      chart.updateLive({ kind: "replay", source: "Replay", connected: true, ageMs: 0 });
    }
    drawn.current = shown;
    const back = Math.max(20, Math.min(120, story.end - story.start));
    const t0 = bars.time[Math.max(0, story.start - back)]!;
    const t1 = bars.time[story.end - 1]!;
    chart.setViewTimes(t0, t1 + (t1 - t0) * 0.06);
  };

  const paint = (step: StoryStep | undefined) => {
    const el = captions.current;
    const ctx = el?.getContext("2d");
    if (!el || !ctx || !story || !step) return;
    const dpr = devicePixelRatio || 1;
    const { clientWidth: w, clientHeight: h } = el;
    el.width = Math.round(w * dpr);
    el.height = Math.round(h * dpr);
    ctx.scale(dpr, dpr);
    drawCaptions(ctx, w, h, dark, story, step, bars);
  };

  const step = steps[Math.min(i, steps.length - 1)];
  useEffect(() => {
    if (!step || exporting) return;
    show(step.shown);
    paint(step);
    if (!playing) return;
    if (i >= steps.length - 1) return setPlaying(false);
    const id = setTimeout(() => setI(i + 1), step.secs * 1000);
    return () => clearTimeout(id);
  }, [i, playing, steps, exporting, dark]);
  useEffect(() => {
    const on = () => paint(step);
    window.addEventListener("resize", on);
    // A paused story is not stale data.
    const id = setInterval(() => chart.updateLive({ kind: "replay", source: "Replay", connected: true, ageMs: 0 }), 20_000);
    return () => {
      window.removeEventListener("resize", on);
      clearInterval(id);
    };
  }, [step, chart]);
  useEffect(() => () => void (cancel.current = true), []);

  const exportAs = async (kind: "gif" | "video") => {
    if (!story) return;
    setPlaying(false);
    setExporting("Starting…");
    cancel.current = false;
    try {
      const { gifSink, videoSink } = await import("./encode");
      let sink: Awaited<ReturnType<typeof videoSink>> | null = null;
      let canvas: OffscreenCanvas | null = null;
      // On screen the pointer's crosshair would be in every frame.
      for (let k = 0; k < steps.length; k++) {
        if (cancel.current) return;
        const s = steps[k]!;
        show(s.shown);
        const picture = await chart.capture();
        const dpr = devicePixelRatio || 1;
        const scale = Math.min(1, (kind === "gif" ? 960 : 1920) / picture.width);
        // Video encoders want even sizes.
        canvas ??= new OffscreenCanvas(Math.floor((picture.width * scale) / 2) * 2, Math.floor((picture.height * scale) / 2) * 2);
        sink ??= kind === "gif" ? gifSink() : await videoSink(canvas.width, canvas.height);
        const ctx = canvas.getContext("2d", { willReadFrequently: kind === "gif" })!;
        ctx.setTransform(1, 0, 0, 1, 0, 0);
        // The chart's own background is transparent where nothing is drawn.
        ctx.fillStyle = dark ? "#0f1115" : "#ffffff";
        ctx.fillRect(0, 0, canvas.width, canvas.height);
        ctx.drawImage(picture, 0, 0, canvas.width, canvas.height);
        ctx.scale(dpr * scale, dpr * scale);
        drawCaptions(ctx, picture.width / dpr, picture.height / dpr, dark, story, s, bars);
        picture.close();
        await sink.add(canvas, s.secs);
        setExporting(`Frame ${k + 1} of ${steps.length}`);
      }
      const { data, type, ext } = await sink!.finish();
      saveFile(`${story.title}.${ext}`, data, type);
    } catch (e) {
      onMessage(e instanceof Error ? e.message : String(e));
    } finally {
      if (!cancel.current) setI(steps.length - 1);
      setExporting(null);
    }
  };

  return (
    <>
      <canvas className="story-captions" ref={captions} aria-hidden="true" />
      <div className="replay-bar" role="group" aria-label="Replay story" onPointerDown={(e) => e.stopPropagation()}>
        {exporting ? (
          <>
            <span>{exporting}</span>
            <button onClick={() => (cancel.current = true)}>Cancel</button>
          </>
        ) : (
          <>
            <button disabled={!story} onClick={() => (i >= steps.length - 1 ? (setI(0), setPlaying(true)) : setPlaying((p) => !p))}>
              {playing ? "Pause" : i >= steps.length - 1 && steps.length ? "Play again" : "Play"}
            </button>
            <input
              type="range"
              aria-label="Position in the story"
              min={0}
              max={Math.max(0, steps.length - 1)}
              value={i}
              onChange={(e) => {
                setPlaying(false);
                setI(Number(e.target.value));
              }}
            />
            <select aria-label="Story speed" value={replaySpeed} onChange={(e) => setPrefs({ replaySpeed: Number(e.target.value) })}>
              {[...new Set([...SPEEDS, replaySpeed])]
                .sort((a, b) => a - b)
                .map((s) => (
                  <option key={s} value={s}>
                    {s} bars/s
                  </option>
                ))}
            </select>
            <button disabled={!story} title="An animated picture, for chats" onClick={() => void exportAs("gif")}>
              GIF
            </button>
            <button disabled={!story} title="MP4 where the system can make it, else WebM" onClick={() => void exportAs("video")}>
              Video
            </button>
            <button onClick={onExit}>Close</button>
          </>
        )}
      </div>
    </>
  );
}
