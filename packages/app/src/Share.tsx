// Share an analysis as one HTML file that opens offline (`package.ts`, `viewer/`).
import { useState } from "react";
import type { BarData, ChartLook, IndicatorSpec } from "@speedycharts/chart";
import type { Analysis } from "./analysis";
import { saveFile, type DataEntry } from "./data";
import { encrypt, makePackage, packPackage, policyOf, sharePage } from "./package";
import type { Basis } from "./series";
import { barDate, countUpTo, isIntraday } from "./story";

interface Props {
  analysis: Analysis;
  at: number;
  bars: BarData;
  basis: Basis;
  entry?: DataEntry;
  indicators: IndicatorSpec[];
  look: Pick<ChartLook, "style" | "scale" | "volume" | "theme">;
  onClose: () => void;
}

export function ShareDialog({ analysis, at, bars, basis, entry, indicators, look, onClose }: Props) {
  const policy = policyOf(entry?.store?.source);
  const [before, setBefore] = useState(250);
  const [history, setHistory] = useState(true);
  const [lock, setLock] = useState(false);
  const [mayShare, setMayShare] = useState(policy.allows === "data");
  const [state, setState] = useState<{ text: string; key?: string } | null>(null);
  const start = countUpTo(bars.time, analysis.revisions[history ? 0 : at]!.lastBar.time);
  const from = Math.max(0, start - before);
  const intraday = isIntraday(bars.time);
  const date = (i: number) => barDate(bars.time[i]!, bars.utcOffsetSecs, intraday);
  const n = bars.time.length;

  const make = async () => {
    setState({ text: "Making the file…" });
    try {
      const res = await fetch(`${import.meta.env.BASE_URL}viewer.html`);
      const viewer = res.ok ? await res.text() : "";
      const revisions = history ? analysis.revisions : [analysis.revisions[at]!];
      const p = makePackage({ analysis: { ...analysis, revisions }, at: history ? at : 0, bars, indicators, look, footer: "Made with SpeedyCharts. For information only, not investment advice." }, basis, from);
      let data = await packPackage(p);
      let key: string | undefined;
      if (lock) ({ data, key } = await encrypt(data));
      const page = sharePage(viewer, key ? "Shared chart" : analysis.title, data, !!key);
      saveFile(`${key ? "shared-chart" : analysis.title}.html`, page, "text/html");
      setState({ text: `Saved, ${(page.length / 1e6).toFixed(1)} MB. It opens in any modern browser, without a connection.`, key });
    } catch (e) {
      setState({ text: e instanceof Error ? e.message : String(e) });
    }
  };

  return (
    <div className="modal-backdrop" onPointerDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="options-modal settings-modal" role="dialog" aria-label="Share this analysis">
        <div className="opt-head">
          <strong>Share {analysis.title}</strong>
          <button onClick={onClose}>Close</button>
        </div>
        <p className="opt-note">
          One HTML file with the chart, your drawings and notes, and a button to play what happened. It holds {(n - from).toLocaleString()} bars of {analysis.instrument.symbol}, {date(from)} to {date(n - 1)}, and nothing else of yours.
        </p>
        <label>
          Bars before the analysis
          <input type="number" min={0} max={start} step={50} value={before} onChange={(e) => setBefore(Math.max(0, Math.round(Number(e.target.value) || 0)))} />
        </label>
        {analysis.revisions.length > 1 && (
          <label>
            <input type="checkbox" checked={history} onChange={(e) => setHistory(e.target.checked)} />
            Include all {analysis.revisions.length} versions
          </label>
        )}
        <label>
          <input type="checkbox" checked={lock} onChange={(e) => setLock(e.target.checked)} />
          Protect with a key
        </label>
        <p className="opt-note">
          <b>Data from {entry?.store?.source ?? "this app"}.</b> {policy.text} Whoever opens the file can, with effort, copy the bars out of it. For a picture instead, use Play what happened, then GIF or Video.
        </p>
        {policy.allows !== "data" && (
          <label>
            <input type="checkbox" checked={mayShare} onChange={(e) => setMayShare(e.target.checked)} />I have checked that I may share this data
          </label>
        )}
        <button className="on" disabled={!mayShare} onClick={() => void make()}>
          Save the file
        </button>
        {state && <p role="status">{state.text}</p>}
        {state?.key && (
          <p>
            Send this key separately. Without it nobody can open the file, not even you:
            <br />
            <code className="share-key">{state.key}</code>{" "}
            <button onClick={() => void navigator.clipboard?.writeText(state.key!)}>Copy</button>
            <br />
            <span className="opt-note">On a website you can also put it at the end of the link, after #key=. Browsers never send that part to the server.</span>
          </p>
        )}
      </div>
    </div>
  );
}
