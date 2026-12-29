// Options: plan editor with payoff, Greeks and P&L grid; the option chain; and what
// happened to a plan since. Every number comes from `speedycharts-options` (Rust, through
// WASM): this file only lays them out.
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { loadOptions, type ChainAnalysis, type OptionsApi, type PlanAnalysis, type PlanOverlay, type StrikePick } from "@speedycharts/chart";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { docDelete, docGet, docList, docPut, exportJson, type DataEntry } from "./data";
import { ChainView, checkChain, type RawChain } from "./OptionChain";
import { AMBER, BLUE, Figures, fmt, Legend, Lines, pct, UP } from "./OptionCharts";
import { Outcome } from "./OptionOutcome";
import { dateIn, daysTo, engineLegs, overlayOf, parsePlan, type OptionPlan, type SavedLeg } from "./plan";

interface Props {
  onClose: () => void;
  /** The active chart: its symbol, last price and stored series. */
  symbol: string;
  price?: number;
  entry?: DataEntry;
  /** Whether a plan is on the active chart. */
  shown: boolean;
  onShow: (overlay: PlanOverlay | null) => void;
}

/** Fewer days of volatility history than this make a rank meaningless. */
const RANK_DAYS = 20;

interface NumProps {
  label?: ReactNode;
  /** Accessible name when there is no visible label. */
  name?: string;
  value: number;
  onChange: (v: number) => void;
  min?: number;
  step?: number;
  title?: string;
}

function Num({ label, name, value, onChange, min, step, title }: NumProps) {
  // Keeps what is being typed ("-", "1.") until it is a number.
  const [text, setText] = useState<string | null>(null);
  return (
    <label title={title}>
      {label}
      <input
        type="number"
        aria-label={name}
        step={step ?? "any"}
        value={text ?? Number(value.toFixed(4))}
        onChange={(e) => {
          setText(e.target.value);
          const v = Number(e.target.value);
          if (e.target.value !== "" && Number.isFinite(v) && (min === undefined || v >= min)) onChange(v);
        }}
        onBlur={() => setText(null)}
      />
    </label>
  );
}

export function OptionsModal({ onClose, symbol, price, entry, shown, onShow }: Props) {
  const [api, setApi] = useState<OptionsApi | null>(null);
  const [error, setError] = useState<string | null>(null);
  const fail = (e: unknown) => setError(e instanceof Error ? e.message : String(e));
  const [tab, setTab] = useState<"plan" | "chain" | "outcome">("plan");
  const [now, setNow] = useState(() => Date.now());

  // Template settings.
  const [template, setTemplate] = useState("iron_condor");
  const [forward, setForward] = useState(() => (price && price > 0 ? Number(price.toFixed(2)) : 24_000));
  const [expiry, setExpiry] = useState(() => dateIn(30, Date.now()));
  const [ivPct, setIvPct] = useState(15);
  const [ratePct, setRatePct] = useState(6.5);
  // Lot sizes change, so P&L is per unit until one is entered or comes with the chain.
  const [lot, setLot] = useState(1);
  const [width, setWidth] = useState<number | null>(null);
  const [step, setStep] = useState<number | null>(null);
  const [pick, setPick] = useState<StrikePick>({ by: "offset" });

  const [plan, setPlan] = useState<OptionPlan | null>(null);
  const [pinned, setPinned] = useState<{ name: string; a: PlanAnalysis } | null>(null);
  const [ahead, setAhead] = useState(0);
  const [shift, setShift] = useState(0);
  const [saved, setSaved] = useState<OptionPlan[]>([]);
  const fileRef = useRef<HTMLInputElement>(null);

  const [chains, setChains] = useState<RawChain[]>([]);
  const [chainExpiry, setChainExpiry] = useState<string | null>(null);
  const [expiries, setExpiries] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [ivHistory, setIvHistory] = useState<Record<string, number> | null>(null);

  const refreshSaved = () =>
    docList("plans").then((rows) =>
      setSaved(
        rows.flatMap(([, json]) => {
          try {
            return [parsePlan(json)];
          } catch {
            return [];
          }
        }),
      ),
    );
  const closeRef = useRef(onClose);
  closeRef.current = onClose;
  useEffect(() => {
    loadOptions().then(setApi, fail);
    refreshSaved().catch(fail);
    docGet("ivhistory", symbol).then((j) => setIvHistory(j ? (JSON.parse(j) as Record<string, number>) : {}), fail);
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && closeRef.current();
    window.addEventListener("keydown", onKey);
    const id = setInterval(() => setNow(Date.now()), 60_000);
    return () => {
      window.removeEventListener("keydown", onKey);
      clearInterval(id);
    };
  }, [symbol]);

  const strikeStep = step ?? (api ? api.strikeStep(forward) : 1);
  const legWidth = width ?? (api ? api.defaultWidth(forward) : 1);
  const analysed = useMemo(() => {
    if (!api) return [];
    return chains.flatMap((raw) => {
      try {
        return [{ raw, a: api.chain({ spot: raw.spot, future: raw.future, days: daysTo(raw.expiry, raw.asOf * 1000), ratePct, quotes: raw.quotes }) }];
      } catch {
        return [];
      }
    });
  }, [api, chains, ratePct]);
  const current = analysed.find((c) => c.raw.expiry === chainExpiry) ?? null;
  /** The chain the next plan takes its prices from: the one of its own expiry. */
  const priced = analysed.find((c) => c.raw.expiry === expiry) ?? null;

  const build = () => {
    if (!api) return;
    try {
      const at = Date.now();
      const near = daysTo(expiry, at);
      const far = [...expiries, ...chains.map((c) => c.expiry)].sort().find((e) => e > expiry) ?? dateIn(near + 28, at);
      const farRows = analysed.find((c) => c.raw.expiry === far)?.a.rows;
      const legs = api.template({
        template,
        forward,
        days: near,
        farDays: daysTo(far, at),
        ivPct,
        ratePct,
        lot,
        width: legWidth,
        strikeStep,
        pick,
        strikes: priced?.a.rows.map((r) => ({ strike: r.strike, call: r.call.price, put: r.put.price, callIv: r.call.iv, putIv: r.put.iv })),
      });
      setPlan({
        type: "speedycharts.option-plan",
        version: 1,
        name: api.templates().find((t) => t[0] === template)?.[1] ?? "Plan",
        underlying: symbol,
        created: new Date(at).toISOString(),
        forward,
        ratePct,
        lot,
        legs: legs.map((l) => {
          const later = l.kind !== "future" && l.days > near + 0.5;
          // A later leg takes its price from its own expiry's chain, when that is loaded.
          const row = later ? farRows?.find((r) => r.strike === l.strike) : undefined;
          const side = l.kind === "call" ? row?.call : row?.put;
          return {
            kind: l.kind,
            strike: l.strike,
            qty: l.qty,
            entryPrice: Number((side?.price ?? l.entryPrice).toFixed(2)),
            ivPct: Number(((side?.iv ?? l.iv) * 100).toFixed(2)),
            expiry: l.kind === "future" ? "" : later ? far : expiry,
          };
        }),
      });
      setNow(at);
      setAhead(0);
      setError(null);
    } catch (e) {
      fail(e);
    }
  };
  // The first plan, once the maths has loaded.
  useEffect(() => {
    if (api && !plan) build();
  }, [api]);

  const result = useMemo((): { a: PlanAnalysis | null; error: string | null } => {
    if (!api || !plan) return { a: null, error: null };
    try {
      return { a: api.plan({ legs: engineLegs(plan, now), forward, ratePct, ivShiftPct: shift, ahead }), error: null };
    } catch (e) {
      return { a: null, error: e instanceof Error ? e.message : String(e) };
    }
  }, [api, plan, now, forward, ratePct, shift, ahead]);
  const a = result.a;

  const showOnChart = () => {
    if (!api || !plan) return;
    try {
      const at = Date.now();
      const q = { legs: engineLegs(plan, at), forward, ratePct, points: 2 };
      const rough = api.plan(q);
      if (rough.horizon <= 0) throw new Error("This plan has expired. See What happened.");
      // Cells must reach past the two-sigma cone.
      const reach = Math.exp(2.6 * Math.max(rough.expectedMove, 0.01));
      const fine = api.plan({ ...q, gridRows: 60, gridCols: 40, lo: Math.min(rough.lo, forward / reach), hi: Math.max(rough.hi, forward * reach) });
      onShow(overlayOf(plan, fine, at, forward));
      onClose();
    } catch (e) {
      fail(e);
    }
  };

  const changeLeg = (i: number, patch: Partial<SavedLeg>) => setPlan((p) => p && { ...p, legs: p.legs.map((l, j) => (j === i ? { ...l, ...patch } : l)) });

  const addChain = (given: Partial<RawChain>) => {
    const c = checkChain(given);
    setChains((cs) => [...cs.filter((x) => x.expiry !== c.expiry), c].sort((x, y) => x.expiry.localeCompare(y.expiry)));
    setChainExpiry(c.expiry);
    setExpiry(c.expiry);
    const a = api?.chain({ spot: c.spot, future: c.future, days: daysTo(c.expiry, c.asOf * 1000), ratePct, quotes: c.quotes });
    setForward(Number((a?.forward ?? c.future ?? c.spot).toFixed(2)));
    setLot(c.lot);
  };
  const fetchChain = async (which?: string) => {
    setBusy(true);
    setError(null);
    try {
      const instrument = entry?.store?.instrument ?? symbol;
      let list = expiries;
      if (!list.length) setExpiries((list = await invoke<string[]>("kite_expiries", { symbol: instrument })));
      const next = which ?? list[0];
      if (!next) throw new Error(`Kite has no options on ${symbol}`);
      const exchange = (entry?.store?.exchange || "NSE").toUpperCase();
      addChain(await invoke<RawChain>("kite_option_chain", { exchange, symbol: instrument, expiry: next }));
    } catch (e) {
      fail(e);
    } finally {
      setBusy(false);
    }
  };

  // One at-the-money volatility a day, from the expiry nearest 30 days, makes the history
  // that today's is ranked in.
  const atm30 = useMemo(() => {
    const known = analysed
      .filter((c) => c.a.atmIv !== null && (c.raw.underlying === symbol || c.raw.underlying === entry?.store?.instrument))
      .map((c) => ({ iv: c.a.atmIv!, asOf: c.raw.asOf, off: Math.abs(daysTo(c.raw.expiry, c.raw.asOf * 1000) - 30) }))
      .filter((c) => c.off <= 23);
    return known.sort((x, y) => x.off - y.off)[0] ?? null;
  }, [analysed, symbol, entry]);
  useEffect(() => {
    if (!atm30 || !ivHistory) return;
    const day = new Date((atm30.asOf + 19_800) * 1000).toISOString().slice(0, 10);
    if (ivHistory[day] === atm30.iv) return;
    const next = { ...ivHistory, [day]: atm30.iv };
    setIvHistory(next);
    docPut("ivhistory", symbol, JSON.stringify(next)).catch(fail);
  }, [atm30, ivHistory, symbol]);
  const rank = useMemo(() => {
    const h = Object.entries(ivHistory ?? {})
      .sort(([x], [y]) => x.localeCompare(y))
      .slice(-252)
      .map(([, iv]) => iv);
    const r = api && atm30 && h.length >= RANK_DAYS ? api.ivRank(Float64Array.from(h), atm30.iv) : null;
    return { n: h.length, ...r };
  }, [api, ivHistory, atm30]);

  const openFile = async (f: File | undefined) => {
    if (!f) return;
    try {
      const text = await f.text();
      if (text.includes('"speedycharts.option-chain"')) {
        addChain(JSON.parse(text) as Partial<RawChain>);
        setTab("chain");
      } else {
        setPlan(parsePlan(text));
        setTab("plan");
      }
      setError(null);
    } catch (e) {
      fail(e);
    }
  };

  const isSaved = plan && saved.some((p) => p.underlying === plan.underlying && p.name === plan.name);
  const tabs = [
    ["plan", "Plan"],
    ["chain", "Option chain"],
    ["outcome", "What happened"],
  ] as const;
  const problem = error ?? result.error;
  return (
    <div className="modal-backdrop" onPointerDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="options-modal wide" role="dialog" aria-label="Options">
        <div className="opt-head">
          <strong>Options{symbol ? ` · ${symbol}` : ""}</strong>
          <span className="opt-tabs" role="tablist">
            {tabs.map(([id, name]) => (
              <button key={id} role="tab" aria-selected={tab === id} className={tab === id ? "on" : ""} onClick={() => setTab(id)}>
                {name}
              </button>
            ))}
          </span>
          <button onClick={onClose}>Close</button>
        </div>
        {problem && (
          <div className="opt-error" role="alert">
            {problem}
          </div>
        )}
        {!api && !error && <div className="opt-note">Loading…</div>}

        {api && tab === "plan" && (
          <>
            <div className="opt-controls">
              <label>
                Template
                <select value={template} onChange={(e) => setTemplate(e.target.value)}>
                  {api.templates().map(([id, name]) => (
                    <option key={id} value={id}>
                      {name}
                    </option>
                  ))}
                </select>
              </label>
              <label>
                Strikes by
                <select
                  value={pick.by}
                  onChange={(e) => {
                    const by = e.target.value;
                    setPick(by === "delta" ? { by, value: 0.16 } : by === "premium" ? { by, value: Number((forward * 0.004).toPrecision(2)) } : { by: "offset" });
                  }}
                >
                  <option value="offset">distance</option>
                  <option value="delta">delta</option>
                  <option value="premium">premium</option>
                </select>
              </label>
              {pick.by !== "offset" && <Num label={pick.by === "delta" ? "Delta" : "Premium"} value={pick.value} min={0.001} onChange={(value) => setPick({ ...pick, value })} />}
              <Num label="Width" title="Distance between the legs' strikes" value={legWidth} min={0.01} onChange={setWidth} />
              {!priced && <Num label="Strike step" value={strikeStep} min={0.01} onChange={setStep} />}
              <label>
                Expiry <input type="date" value={expiry} onChange={(e) => e.target.value && setExpiry(e.target.value)} />
              </label>
              {!priced && <Num label="IV %" value={ivPct} min={0.5} onChange={setIvPct} />}
              <Num label="Lot" title="Units per lot (1: P&L per unit)" value={lot} min={1} onChange={setLot} />
              <Num label="Rate %" value={ratePct} onChange={setRatePct} />
              <button onClick={build}>Build plan</button>
            </div>
            <div className="opt-note">{priced ? `Prices and volatilities come from the ${expiry} chain.` : "Prices come from the Black-76 model at the IV above. Load an option chain to use real ones."}</div>
          </>
        )}

        {api && tab === "plan" && plan && (
          <>
            <div className="opt-heat-wrap">
              <table className="opt-legs">
                <thead>
                  <tr>
                    {["Leg", "Strike", "Lots", "Entry price", "IV %", "Expiry", ""].map((h) => (
                      <th key={h}>{h}</th>
                    ))}
                  </tr>
                </thead>
                <tbody>
                  {plan.legs.map((l, i) => (
                    <tr key={i}>
                      <td>
                        <select
                          aria-label={`Leg ${i + 1} type`}
                          value={l.kind}
                          onChange={(e) => changeLeg(i, { kind: e.target.value as SavedLeg["kind"], strike: l.strike || Math.round(forward / strikeStep) * strikeStep, ivPct: l.ivPct || ivPct, expiry: l.expiry || expiry })}
                        >
                          <option value="call">Call</option>
                          <option value="put">Put</option>
                          <option value="future">Future or stock</option>
                        </select>
                      </td>
                      <td>{l.kind !== "future" && <Num name={`Leg ${i + 1} strike`} step={strikeStep} min={0.01} value={l.strike} onChange={(strike) => changeLeg(i, { strike })} />}</td>
                      <td>
                        <Num name={`Leg ${i + 1} lots`} title="Negative: sold" step={1} value={l.qty / plan.lot} onChange={(n) => n !== 0 && changeLeg(i, { qty: n * plan.lot })} />
                      </td>
                      <td>
                        <Num name={`Leg ${i + 1} entry price`} min={0} value={l.entryPrice} onChange={(entryPrice) => changeLeg(i, { entryPrice })} />
                      </td>
                      <td>{l.kind !== "future" && <Num name={`Leg ${i + 1} IV`} min={0.1} value={l.ivPct} onChange={(v) => changeLeg(i, { ivPct: v })} />}</td>
                      <td>{l.kind !== "future" && <input type="date" aria-label={`Leg ${i + 1} expiry`} value={l.expiry} onChange={(e) => e.target.value && changeLeg(i, { expiry: e.target.value })} />}</td>
                      <td>
                        <button aria-label={`Remove leg ${i + 1}`} disabled={plan.legs.length === 1} onClick={() => setPlan({ ...plan, legs: plan.legs.filter((_, j) => j !== i) })}>
                          ✕
                        </button>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
            <div className="opt-controls">
              <button onClick={() => setPlan({ ...plan, legs: [...plan.legs, { kind: "call", strike: Math.round(forward / strikeStep) * strikeStep, qty: plan.lot, entryPrice: 0, ivPct, expiry }] })}>Add leg</button>
              <label>
                Name <input value={plan.name} maxLength={80} onChange={(e) => setPlan({ ...plan, name: e.target.value })} />
              </label>
              <button onClick={() => docPut("plans", `${plan.underlying}/${plan.name}`, JSON.stringify(plan)).then(refreshSaved).catch(fail)}>Save</button>
              {isSaved && <button onClick={() => docDelete("plans", `${plan.underlying}/${plan.name}`).then(refreshSaved).catch(fail)}>Delete saved</button>}
              <button onClick={() => exportJson(`plan_${plan.name}`, JSON.stringify(plan, null, 2))}>Export</button>
              <button onClick={() => fileRef.current?.click()}>Open file…</button>
              {saved.length > 0 && (
                <select
                  aria-label="Saved plans"
                  value=""
                  onChange={(e) => {
                    const p = saved[Number(e.target.value)];
                    if (e.target.value !== "" && p) setPlan(p);
                  }}
                >
                  <option value="">Saved plans…</option>
                  {saved.map((p, i) => (
                    <option key={i} value={i}>
                      {p.underlying}: {p.name} ({p.created.slice(0, 10)})
                    </option>
                  ))}
                </select>
              )}
            </div>
          </>
        )}

        {api && tab === "plan" && a && plan && (
          <>
            <div className="opt-controls">
              <Num label="Underlying" value={forward} min={0.01} onChange={setForward} />
              {price !== undefined && price > 0 && Math.abs(price - forward) > 0.01 && (
                <button title="Use the chart's last price" onClick={() => setForward(Number(price.toFixed(2)))}>
                  Chart {fmt(price, 2)}
                </button>
              )}
              <label>
                Days ahead
                <input type="range" min={0} max={a.horizon} step="any" value={Math.min(ahead, a.horizon)} onChange={(e) => setAhead(Number(e.target.value))} />
                <span>{ahead.toFixed(0)}</span>
              </label>
              <label>
                IV shift
                <input type="range" min={-15} max={15} step={0.5} value={shift} onChange={(e) => setShift(Number(e.target.value))} />
                <span>{shift > 0 ? `+${shift}` : shift}</span>
              </label>
              <button title="Keep this plan's payoff on screen while you change it or build another" onClick={() => setPinned(pinned ? null : { name: plan.name, a })}>
                {pinned ? "Stop comparing" : "Compare"}
              </button>
              <button onClick={showOnChart}>{shown ? "Update on chart" : "Show on chart"}</button>
              {shown && <button onClick={() => onShow(null)}>Remove from chart</button>}
            </div>
            <Lines
              xName="Price"
              curves={[
                { name: a.exact ? "at expiry" : "at first expiry", xs: a.xs, ys: a.expiryPnl, color: UP },
                { name: ahead > 0 ? `in ${ahead.toFixed(0)} days` : "now", xs: a.xs, ys: a.nowPnl, color: BLUE, dash: true },
                ...(pinned ? [{ name: "compared", xs: pinned.a.xs, ys: pinned.a.expiryPnl, color: AMBER }] : []),
              ]}
              marks={[{ x: forward, label: fmt(forward, 2) }, ...[-2, -1, 1, 2].map((k) => ({ x: forward * Math.exp(k * a.expectedMove), label: `${k > 0 ? "+" : "−"}${Math.abs(k)}σ` }))]}
            />
            <Legend
              items={[
                [a.exact ? "P&L at expiry" : "P&L at the first expiry (model)", UP],
                [ahead > 0 ? `P&L in ${ahead.toFixed(0)} days` : "P&L now", BLUE],
                ...(pinned ? ([[`${pinned.name}, compared`, AMBER]] as Array<[string, string]>) : []),
              ]}
            />
            <Figures
              items={[
                [a.netCredit >= 0 ? "Net credit" : "Net debit", fmt(Math.abs(a.netCredit))],
                ["Max profit", a.maxProfit === null ? "Unlimited" : fmt(a.maxProfit)],
                ["Max loss", a.maxLoss === null ? "Unlimited" : fmt(a.maxLoss)],
                ["Breakevens", a.breakevens.length ? a.breakevens.map((b) => fmt(b)).join(" / ") : "—"],
                ["Chance of profit (model)", pct(a.profitProbability, 0)],
                [ahead > 0 ? `P&L in ${ahead.toFixed(0)} days` : "P&L now", fmt(a.now.price)],
                ["Delta", a.now.delta.toFixed(2)],
                ["Gamma", a.now.gamma.toFixed(5)],
                ["Vega, per IV point", a.now.vega.toFixed(2)],
                ["Theta, per day", a.now.theta.toFixed(2)],
              ]}
            />
            <details>
              <summary>Greeks by price</summary>
              <div className="opt-grid2">
                {(
                  [
                    ["Delta", a.delta],
                    ["Gamma", a.gamma],
                    ["Theta per day", a.theta],
                    ["Vega per IV point", a.vega],
                  ] as const
                ).map(([name, ys]) => (
                  <figure key={name} className="opt-fig">
                    <figcaption>{name}</figcaption>
                    <Lines height={150} xName="Price" curves={[{ name, xs: a.xs, ys, color: BLUE }]} marks={[{ x: forward, label: "" }]} />
                  </figure>
                ))}
              </div>
            </details>
            <PnlGrid a={a} />
            <div className="opt-note">
              Black-76 with each leg's own IV{shift ? ` ${shift > 0 ? "+" : ""}${shift} points` : ""} and a {ratePct}% rate. The chance of profit is a model figure at {pct(a.sigma)} volatility, not a forecast.
              {!a.exact && " Legs that expire later are valued by the model at the first expiry; best and worst are within six expected moves."}
            </div>
          </>
        )}

        {api && tab === "chain" && (
          <>
            <div className="opt-controls">
              {isTauri() && (
                <button disabled={busy} onClick={() => void fetchChain(chainExpiry ?? undefined)}>
                  {busy ? "Loading…" : chains.length ? "Refresh from Kite" : "Load from Kite"}
                </button>
              )}
              {(expiries.length > 0 || chains.length > 1) && (
                <label>
                  Expiry
                  <select
                    value={chainExpiry ?? ""}
                    disabled={busy}
                    onChange={(e) => {
                      if (chains.some((c) => c.expiry === e.target.value)) setChainExpiry(e.target.value);
                      else void fetchChain(e.target.value);
                    }}
                  >
                    {[...new Set([...expiries, ...chains.map((c) => c.expiry)])].sort().map((e) => (
                      <option key={e} value={e}>
                        {e}
                        {chains.some((c) => c.expiry === e) ? "" : " (load)"}
                      </option>
                    ))}
                  </select>
                </label>
              )}
              <button onClick={() => fileRef.current?.click()}>Open file…</button>
              {current && <button onClick={() => exportJson(`chain_${current.raw.underlying}_${current.raw.expiry}`, JSON.stringify({ type: "speedycharts.option-chain", version: 1, ...current.raw }))}>Export</button>}
            </div>
            {current ? (
              <ChainView chain={current.a as ChainAnalysis} raw={current.raw} all={analysed} rank={rank} />
            ) : (
              <div className="opt-note">{isTauri() ? "Load the live chain from Kite, or open a chain file." : "The live chain comes from Kite in the desktop app. Here you can open a chain file."}</div>
            )}
          </>
        )}

        {api && tab === "outcome" && plan && <Outcome api={api} plan={plan} entry={entry} symbol={symbol} />}
        <input
          ref={fileRef}
          type="file"
          accept=".json,application/json"
          hidden
          onChange={(e) => {
            void openFile(e.target.files?.[0]);
            e.target.value = "";
          }}
        />
      </div>
    </div>
  );
}

/** P&L by price and date. */
function PnlGrid({ a }: { a: PlanAnalysis }) {
  const max = Math.max(1e-9, ...a.grid.flat().map(Math.abs));
  const last = a.gridDays.length - 2;
  return (
    <div className="opt-heat-wrap">
      <table className="opt-heat">
        <thead>
          <tr>
            <th>Price \ day</th>
            {a.gridDays.slice(1).map((d, i) => (
              <th key={i}>{i === last ? (a.exact ? "Expiry" : "First expiry") : `+${((a.gridDays[i]! + d) / 2).toFixed(0)}d`}</th>
            ))}
          </tr>
        </thead>
        <tbody>
          {a.grid.map((row, i) => (
            <tr key={i}>
              <td className="px">{fmt((a.gridPrices[i]! + a.gridPrices[i + 1]!) / 2)}</td>
              {row.map((v, j) => (
                <td key={j} style={{ background: `rgba(${v >= 0 ? "34, 176, 125" : "236, 90, 114"}, ${(Math.min(Math.abs(v) / max, 1) * 0.45).toFixed(2)})` }}>
                  {v >= 0 ? "+" : ""}
                  {fmt(v)}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
