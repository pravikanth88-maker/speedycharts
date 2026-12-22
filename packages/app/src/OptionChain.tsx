// The option chain of the options window: smile, term structure, open interest and table.
import type { ChainAnalysis, ChainQuote } from "@speedycharts/chart";
import { AMBER, BLUE, Figures, fmt, Legend, Lines, nearRows, pct, StrikeBars } from "./OptionCharts";
import { daysTo } from "./plan";

/** A chain as Kite or a file gives it (docs/formats/option-chain.md). */
export interface RawChain {
  underlying: string;
  expiry: string;
  lot: number;
  spot: number;
  future: number | null;
  /** UTC seconds. */
  asOf: number;
  quotes: ChainQuote[];
}

export interface Analysed {
  raw: RawChain;
  a: ChainAnalysis;
}

/** Throws when `c` cannot be used as a chain. */
export function checkChain(c: Partial<RawChain>): RawChain {
  const good =
    typeof c.spot === "number" &&
    c.spot > 0 &&
    typeof c.asOf === "number" &&
    Number.isFinite(c.asOf) &&
    Array.isArray(c.quotes) &&
    c.quotes.length > 0 &&
    c.quotes.every((q) => typeof q?.strike === "number" && typeof q.call === "boolean") &&
    /^\d{4}-\d\d-\d\d$/.test(c.expiry ?? "");
  if (!good) throw new Error("This is not an option chain (see docs/formats/option-chain.md)");
  return { ...(c as RawChain), underlying: String(c.underlying ?? ""), lot: Number(c.lot) || 1, future: c.future ?? null };
}

interface Props {
  chain: ChainAnalysis;
  raw: RawChain;
  /** Every loaded expiry, nearest first. */
  all: Analysed[];
  /** Today's place in the saved volatility history, and how many days that has. */
  rank: { n: number; rank?: number; percentile?: number };
}

export function ChainView({ chain, raw, all, rank }: Props) {
  const rows = nearRows(chain, 25);
  const marks = [{ x: chain.forward, label: `Forward ${fmt(chain.forward)}` }];
  const term = all.filter((c) => c.a.atmIv !== null);
  const hasOi = chain.maxPain !== null;
  const hasChange = chain.rows.some((r) => r.call.oiChange !== null || r.put.oiChange !== null);
  return (
    <>
      <Figures
        items={[
          [`Forward (${chain.forwardFrom === "parity" ? "from call-put parity" : chain.forwardFrom})`, fmt(chain.forward, 2)],
          ["At-the-money IV", pct(chain.atmIv)],
          ["Put-call ratio, open interest", chain.pcrOi?.toFixed(2) ?? "—"],
          ["Put-call ratio, volume", chain.pcrVolume?.toFixed(2) ?? "—"],
          ["Max pain", chain.maxPain === null ? "—" : fmt(chain.maxPain)],
          ["IV rank / percentile", rank.rank !== undefined ? `${rank.rank.toFixed(0)} / ${rank.percentile!.toFixed(0)} (${rank.n} days)` : `needs 20 days, has ${rank.n}`],
        ]}
      />
      <figure className="opt-fig">
        <figcaption>Volatility smile, % (out-of-the-money side)</figcaption>
        <Lines height={150} zero={false} xName="Strike" curves={[{ name: "IV", xs: rows.map((r) => r.strike), ys: rows.map((r) => (r.iv === null ? null : r.iv * 100)), color: BLUE }]} marks={marks} />
      </figure>
      {term.length > 1 && (
        <>
          <figure className="opt-fig">
            <figcaption>At-the-money volatility by expiry, %</figcaption>
            <Lines height={130} zero={false} xName="Days" curves={[{ name: "IV", xs: term.map((c) => daysTo(c.raw.expiry, c.raw.asOf * 1000)), ys: term.map((c) => c.a.atmIv! * 100), color: BLUE }]} />
          </figure>
          <Surface all={term} />
        </>
      )}
      {hasOi && (
        <>
          <Legend items={[["Calls (up)", BLUE], ["Puts (down)", AMBER]]} />
          <StrikeBars chain={chain} title="Open interest by strike" value={(r) => [r.call.oi, r.put.oi]} marks={[...marks, { x: chain.maxPain!, label: `Max pain ${fmt(chain.maxPain!)}` }]} />
          {hasChange && <StrikeBars chain={chain} title="Change in open interest since the previous day" value={(r) => [r.call.oiChange ?? 0, r.put.oiChange ?? 0]} marks={marks} />}
          <StrikeBars chain={chain} title={`Gamma exposure by strike, currency per 1% move: positive up, negative down (total ${fmt(chain.totalGex, 0)})`} value={(r) => [Math.max(0, r.gex), Math.max(0, -r.gex)]} marks={marks} />
          <div className="opt-note">Gamma exposure assumes dealers are long every call and short every put. Nobody publishes who really holds which side.</div>
        </>
      )}
      <div className="opt-heat-wrap opt-chain">
        <table className="opt-heat">
          <thead>
            <tr>
              {["OI", "Volume", "Delta", "IV", "Call", "Strike", "Put", "IV", "Delta", "Volume", "OI"].map((h, i) => (
                <th key={i}>{h}</th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map((r) => (
              <tr key={r.strike} className={r.strike === chain.atmStrike ? "atm" : ""}>
                <td>{fmt(r.call.oi, 0)}</td>
                <td>{fmt(r.call.volume, 0)}</td>
                <td>{r.call.delta?.toFixed(2) ?? "—"}</td>
                <td>{pct(r.call.iv)}</td>
                <td>{r.call.price === null ? "—" : fmt(r.call.price, 2)}</td>
                <td className="px">{fmt(r.strike)}</td>
                <td>{r.put.price === null ? "—" : fmt(r.put.price, 2)}</td>
                <td>{pct(r.put.iv)}</td>
                <td>{r.put.delta?.toFixed(2) ?? "—"}</td>
                <td>{fmt(r.put.volume, 0)}</td>
                <td>{fmt(r.put.oi, 0)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <div className="opt-note">
        {raw.underlying} {raw.expiry}, quoted {new Date(raw.asOf * 1000).toLocaleString()}. IVs and Greeks are computed here (Black-76) from mid prices, or the last trade when the spread is wide.
      </div>
    </>
  );
}

/** Volatility by distance from the forward and expiry. */
function Surface({ all }: { all: Analysed[] }) {
  const cols = [-10, -5, -2.5, 0, 2.5, 5, 10];
  const cells = all.map((c) =>
    cols.map((m) => {
      const k = c.a.forward * (1 + m / 100);
      const rows = c.a.rows.filter((r) => r.iv !== null);
      const i = rows.findIndex((r) => r.strike >= k);
      if (i <= 0) return null; // outside the strikes on offer
      const [p, q] = [rows[i - 1]!, rows[i]!];
      return p.iv! + ((q.iv! - p.iv!) * (k - p.strike)) / (q.strike - p.strike);
    }),
  );
  const known = cells.flat().filter((v): v is number => v !== null);
  const [lo, hi] = [Math.min(...known), Math.max(...known)];
  return (
    <div className="opt-heat-wrap">
      <table className="opt-heat">
        <thead>
          <tr>
            <th>IV by strike distance</th>
            {cols.map((m) => (
              <th key={m}>{`${m > 0 ? "+" : ""}${m}%`}</th>
            ))}
          </tr>
        </thead>
        <tbody>
          {all.map((c, i) => (
            <tr key={c.raw.expiry}>
              <td className="px">{c.raw.expiry}</td>
              {cells[i]!.map((v, j) => (
                <td key={j} style={v === null ? undefined : { background: `rgba(41, 98, 255, ${(0.08 + (0.45 * (v - lo)) / (hi - lo || 1)).toFixed(2)})` }}>
                  {pct(v)}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
