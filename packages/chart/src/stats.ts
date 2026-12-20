// Frame statistics collected by a host and reported to the UI a few times per second.

export interface FrameStats {
  host: "worker" | "main";
  /** Frames rendered per second over the reporting window. */
  fps: number;
  /** Interval between rendered frames, ms. */
  intervalP50: number;
  intervalP99: number;
  /** Engine CPU time per rendered frame (set input + build + submit), ms. */
  cpuP50: number;
  cpuP99: number;
  /** Rendered frames that arrived > 1.5x the median interval after the previous one. */
  dropped: number;
  /** DOM input event → frame submitted with that input, ms (main-thread event time to host submit time). */
  inputLatencyP50: number;
  inputLatencyP99: number;
  renderedFrames: number;
  idleFrames: number;
  deviceLost: string | null;
  /** Trades per second streamed into the chart (0 without a feed). */
  ticksPerSec?: number;
  /** Bars in the chart. */
  bars?: number;
  /** Close of the last bar (the latest price on a live feed). */
  last?: number;
}

function percentile(sorted: number[], p: number): number {
  if (sorted.length === 0) return 0;
  const i = Math.min(sorted.length - 1, Math.max(0, Math.round((sorted.length - 1) * p)));
  return sorted[i] ?? 0;
}

export class StatsCollector {
  private intervals: number[] = [];
  private cpu: number[] = [];
  private latency: number[] = [];
  private rendered = 0;
  private idle = 0;
  private lastRenderAt: number | null = null;
  private windowStart = performance.now();

  constructor(private readonly host: FrameStats["host"]) {}

  frame(now: number, rendered: boolean, cpuMs: number, inputLatencyMs: number | null): void {
    if (!rendered) {
      this.idle++;
      // An idle frame breaks the "consecutive frames" chain used for interval stats.
      this.lastRenderAt = null;
      return;
    }
    this.rendered++;
    this.cpu.push(cpuMs);
    if (this.lastRenderAt !== null) this.intervals.push(now - this.lastRenderAt);
    this.lastRenderAt = now;
    if (inputLatencyMs !== null && inputLatencyMs >= 0 && inputLatencyMs < 1000) this.latency.push(inputLatencyMs);
  }

  /** Returns stats and starts a new window, or null if the window is still open. */
  take(now: number, windowMs: number, deviceLost: string | null): FrameStats | null {
    const elapsed = now - this.windowStart;
    if (elapsed < windowMs) return null;
    const iv = [...this.intervals].sort((a, b) => a - b);
    const cpu = [...this.cpu].sort((a, b) => a - b);
    const lat = [...this.latency].sort((a, b) => a - b);
    const median = percentile(iv, 0.5);
    const stats: FrameStats = {
      host: this.host,
      fps: (this.rendered * 1000) / elapsed,
      intervalP50: median,
      intervalP99: percentile(iv, 0.99),
      cpuP50: percentile(cpu, 0.5),
      cpuP99: percentile(cpu, 0.99),
      dropped: median > 0 ? iv.filter((x) => x > median * 1.5).length : 0,
      inputLatencyP50: percentile(lat, 0.5),
      inputLatencyP99: percentile(lat, 0.99),
      renderedFrames: this.rendered,
      idleFrames: this.idle,
      deviceLost,
    };
    this.intervals = [];
    this.cpu = [];
    this.latency = [];
    this.rendered = 0;
    this.idle = 0;
    this.windowStart = now;
    return stats;
  }
}
