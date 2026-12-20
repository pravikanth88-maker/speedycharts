// @speedycharts/react: thin React wrapper around @speedycharts/chart.
import {
  forwardRef,
  useEffect,
  useImperativeHandle,
  useRef,
  useState,
  type CSSProperties,
} from "react";
import {
  createChart,
  type Backend,
  type BarData,
  type ChartHandle,
  type ChartLook,
  type DrawingState,
  type FrameStats,
  type HostKind,
  type RendererInfo,
} from "@speedycharts/chart";

export type {
  Backend,
  BarData,
  ChartHandle,
  ChartLook,
  DrawingState,
  FrameStats,
  HostKind,
  RendererInfo,
};

export interface SpeedyChartProps {
  /** Initial or updated OHLCV bar columns. */
  bars?: BarData;
  /** Rendering host ("worker" default, or "main"). */
  host?: HostKind;
  /** GPU backend preference. */
  backend?: Backend;
  /** Bar style, price scale, volume mode, theme, and data-health overlay. */
  look?: ChartLook;
  /** Render every frame continuously (useful for frame-pacing benchmarks). */
  continuous?: boolean;
  className?: string;
  style?: CSSProperties;
  onReady?: (info: RendererInfo) => void;
  onError?: (error: string) => void;
  onStats?: (stats: FrameStats) => void;
  onHover?: (time: number | null) => void;
  onView?: (left: number, right: number) => void;
  onDrawings?: (state: DrawingState) => void;
}

/**
 * Mounts a SpeedyCharts GPU chart inside a container div.
 * Rendering runs off the main thread by default (`host="worker"`).
 */
export const SpeedyChart = forwardRef<ChartHandle | null, SpeedyChartProps>(
  function SpeedyChart(
    {
      bars,
      host = "worker",
      backend = "auto",
      look,
      continuous = false,
      className,
      style,
      onReady,
      onError,
      onStats,
      onHover,
      onView,
      onDrawings,
    },
    ref,
  ) {
    const containerRef = useRef<HTMLDivElement>(null);
    const chartRef = useRef<ChartHandle | null>(null);
    // The chart is created in an effect, after the ref is first attached: keep
    // it in state so the forwarded ref is set again once it exists.
    const [chart, setChart] = useState<ChartHandle | null>(null);
    const cbRef = useRef({ onReady, onError, onStats, onHover, onView, onDrawings });
    cbRef.current = { onReady, onError, onStats, onHover, onView, onDrawings };
    // Latest data and look, for a chart rebuilt when host or backend change.
    const latest = useRef({ bars, look, continuous });
    latest.current = { bars, look, continuous };

    useImperativeHandle(ref, () => chart as ChartHandle, [chart]);

    useEffect(() => {
      const el = containerRef.current;
      if (!el) return;
      let alive = true;
      const { bars: b, look: l, continuous: cont } = latest.current;
      const chart = createChart(el, {
        host,
        backend,
        continuous: cont,
        look: l,
        onStats: (s) => alive && cbRef.current.onStats?.(s),
        onHover: (t) => alive && cbRef.current.onHover?.(t),
        onView: (l, r) => alive && cbRef.current.onView?.(l, r),
        onDrawings: (d) => alive && cbRef.current.onDrawings?.(d),
      });
      chartRef.current = chart;
      if (b) chart.setBars(b);
      setChart(chart);
      chart.ready.then(
        (info) => alive && cbRef.current.onReady?.(info),
        (err: unknown) => alive && cbRef.current.onError?.(String(err)),
      );
      return () => {
        alive = false;
        chart.destroy();
        chartRef.current = null;
        setChart(null);
      };
      // Live updates (bars, look, continuous) are pushed below without rebuilding.
    }, [host, backend]);

    useEffect(() => {
      chartRef.current?.setContinuous(continuous);
    }, [continuous]);

    useEffect(() => {
      if (look) chartRef.current?.setLook(look);
    }, [look]);

    useEffect(() => {
      if (bars) chartRef.current?.setBars(bars);
    }, [bars]);

    return (
      <div
        ref={containerRef}
        className={className}
        style={{ position: "relative", width: "100%", height: "100%", ...style }}
      />
    );
  },
);
