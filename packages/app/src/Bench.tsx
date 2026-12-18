import { useEffect, useRef, useState } from "react";
import { BENCH_CASES, runCase, saveReport, type BenchReport, type BenchResult } from "./bench-runner";

const f = (v: number, d = 2) => v.toFixed(d);

export function Bench() {
  const stage = useRef<HTMLDivElement>(null);
  const [results, setResults] = useState<BenchResult[]>([]);
  const [current, setCurrent] = useState<string>("starting…");
  const [saved, setSaved] = useState<string | null>(null);
  const started = useRef(false);

  useEffect(() => {
    // Run once even under StrictMode's double effect.
    if (started.current || !stage.current) return;
    started.current = true;
    const el = stage.current;
    void (async () => {
      const report: BenchReport = {
        startedAt: new Date().toISOString(),
        userAgent: navigator.userAgent,
        crossOriginIsolated: globalThis.crossOriginIsolated === true,
        devicePixelRatio: devicePixelRatio,
        viewport: { width: innerWidth, height: innerHeight },
        results: [],
      };
      for (const [i, c] of BENCH_CASES.entries()) {
        setCurrent(`${i + 1}/${BENCH_CASES.length}: ${c.host} · ${c.backend} · ${c.jank ? "main-thread jank" : "no jank"}`);
        const r = await runCase(el, c);
        report.results.push(r);
        setResults([...report.results]);
      }
      setCurrent("done");
      document.title = "SpeedyCharts bench: done";
      setSaved((await saveReport(report)) ?? "not saved (no dev server)");
    })();
  }, []);

  return (
    <div className="app">
      <header className="toolbar">
        <strong>SpeedyCharts bench</strong>
        <span className="muted">Keep this window visible and in front until it finishes (~90 s).</span>
        <span id="bench-status">{current}</span>
        {saved && <span className="muted">Saved: {saved}</span>}
      </header>
      <main className="stage">
        <div className="chart" ref={stage} />
        <table className="bench">
          <thead>
            <tr>
              <th>Host</th><th>Backend</th><th>Jank</th><th>Adapter</th><th>FPS</th>
              <th>Interval p50</th><th>p99 max</th><th>CPU p50</th><th>CPU p99</th>
              <th>Dropped</th><th>Input→frame p50</th><th>p99 max</th>
            </tr>
          </thead>
          <tbody>
            {results.map((r, i) => (
              <tr key={i} className={r.ok ? "" : "fail"}>
                <td>{r.host}</td><td>{r.backend}</td><td>{r.jank ? "yes" : "no"}</td>
                <td>{r.ok ? r.info?.adapter || r.info?.backend : r.error}</td>
                <td>{f(r.fps, 1)}</td><td>{f(r.intervalP50)}</td><td>{f(r.intervalP99Max)}</td>
                <td>{f(r.cpuP50)}</td><td>{f(r.cpuP99Max)}</td><td>{r.dropped}</td>
                <td>{f(r.inputLatencyP50)}</td><td>{f(r.inputLatencyP99Max)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </main>
    </div>
  );
}
