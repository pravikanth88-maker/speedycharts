// Data sources dialog (desktop app only): Yahoo and other APIs (ApiPane.tsx), Zerodha Kite (your own API key, the daily
// login on Kite's page, search, history) and NSE / MCX bhavcopy imports. Keys and tokens
// go straight to the OS keychain through the desktop shell; this page never keeps them.

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useRef, useState } from "react";
import { ApiPane } from "./ApiPane";
import { syncLive } from "./live";

interface KiteStatus {
  has_keys: boolean;
  logged_in: boolean;
  user_id: string;
  user_name: string;
  logged_in_at: number;
}

interface KiteInstrument {
  token: number;
  symbol: string;
  name: string;
  exchange: string;
  kind: string;
  segment: string;
  expiry: string | null;
}

const TIMEFRAMES: Array<[string, string, number]> = [
  // timeframe, label, default history in days
  ["1d", "Daily", 365 * 20],
  ["1h", "1 hour", 365 * 2],
  ["15m", "15 minutes", 365],
  ["5m", "5 minutes", 180],
  ["1m", "1 minute", 60],
];

function isoDaysAgo(days: number): string {
  const d = new Date(Date.now() + 19_800_000 - days * 86_400_000);
  return d.toISOString().slice(0, 10);
}

const errText = (e: unknown) => (typeof e === "string" ? e : e instanceof Error ? e.message : String(e));

/** Called after data lands in the store, with the label to open (if any). */
export type OnImported = (open?: { instrument: string; source: string; timeframe: string }) => void;

export type SourceTab = "api" | "kite" | "nse" | "mcx";

export function DataSources({ start, onClose, onImported }: { start: SourceTab; onClose: () => void; onImported: OnImported }) {
  const [tab, setTab] = useState<SourceTab>(start);
  const [busy, setBusy] = useState("");
  const [note, setNote] = useState<{ ok: boolean; text: string } | null>(null);

  // Escape closes, unless a job is running.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !busy) onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [busy, onClose]);

  // Progress from long jobs.
  useEffect(() => {
    const off = listen<{ task: string; text: string }>("data-progress", (e) => setBusy(e.payload.text));
    return () => void off.then((f) => f());
  }, []);

  const run = async (label: string, f: () => Promise<string | void>) => {
    setBusy(label);
    setNote(null);
    try {
      const msg = await f();
      if (msg) setNote({ ok: true, text: msg });
    } catch (e) {
      setNote({ ok: false, text: errText(e) });
    } finally {
      setBusy("");
    }
  };

  return (
    <div className="palette-backdrop" onPointerDown={(e) => e.target === e.currentTarget && !busy && onClose()}>
      <div className="palette data-dialog" role="dialog" aria-label="Data sources">
        <div className="data-tabs" role="tablist">
          {(
            [
              ["api", "Yahoo and other APIs"],
              ["kite", "Zerodha Kite"],
              ["nse", "NSE bhavcopy"],
              ["mcx", "MCX bhavcopy"],
            ] as const
          ).map(([id, label]) => (
            <button key={id} role="tab" aria-selected={tab === id} className={tab === id ? "on" : ""} disabled={!!busy && tab !== id} onClick={() => setTab(id)}>
              {label}
            </button>
          ))}
          <span className="spacer" />
          <button title="Close" onClick={onClose} disabled={!!busy}>
            ✕
          </button>
        </div>
        <div className="data-body">
          {tab === "api" && <ApiPane busy={busy} run={run} onImported={onImported} />}
          {tab === "kite" && <KitePane busy={busy} run={run} onImported={onImported} />}
          {tab === "nse" && <NsePane busy={busy} run={run} onImported={onImported} />}
          {tab === "mcx" && <McxPane busy={busy} run={run} onImported={onImported} />}
          {busy && <div className="data-busy" role="status">⏳ {busy}</div>}
          {note && (
            <div className={note.ok ? "data-note" : "data-note bad"} role="alert">
              {note.text}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}

type Run = (label: string, f: () => Promise<string | void>) => Promise<void>;
export interface PaneProps {
  busy: string;
  run: Run;
  onImported: OnImported;
}

function KitePane({ busy, run, onImported }: PaneProps) {
  const [status, setStatus] = useState<KiteStatus | null>(null);
  const [editKeys, setEditKeys] = useState(false);
  const [redirect, setRedirect] = useState("http://127.0.0.1:8765/kite/callback");
  const keyRef = useRef<HTMLInputElement>(null);
  const secretRef = useRef<HTMLInputElement>(null);
  const [query, setQuery] = useState("");
  const [hits, setHits] = useState<KiteInstrument[]>([]);
  const [pick, setPick] = useState<KiteInstrument | null>(null);
  const [tf, setTf] = useState("1d");
  const [from, setFrom] = useState(isoDaysAgo(365 * 20));

  // A login or logout also starts or stops live prices.
  const refresh = () =>
    invoke<KiteStatus>("kite_status")
      .then(setStatus, () => setStatus(null))
      .then(syncLive);
  useEffect(() => void refresh(), []);

  // Search as you type, once logged in.
  useEffect(() => {
    if (!status?.logged_in || query.trim().length < 2) {
      setHits([]);
      return;
    }
    const t = setTimeout(() => {
      invoke<KiteInstrument[]>("kite_search", { query }).then(setHits, () => setHits([]));
    }, 250);
    return () => clearTimeout(t);
  }, [query, status?.logged_in]);

  if (!status) return <p>Checking the keychain…</p>;

  const saveKeys = () =>
    run("Saving to the keychain…", async () => {
      const apiKey = keyRef.current?.value ?? "";
      const apiSecret = secretRef.current?.value ?? "";
      await invoke("kite_save_keys", { apiKey, apiSecret });
      if (keyRef.current) keyRef.current.value = "";
      if (secretRef.current) secretRef.current.value = "";
      setEditKeys(false);
      await refresh();
      return "Saved in your OS keychain. Now log in.";
    });

  if (!status.has_keys || editKeys) {
    return (
      <form
        className="data-form"
        onSubmit={(e) => {
          e.preventDefault();
          void saveKeys();
        }}
      >
        <p>
          Use your own Kite Connect app from <b>developers.kite.trade</b>, with its redirect URL set to <code>http://127.0.0.1:8765/kite/callback</code>{" "}
          (you can use another one at login). The key and secret are kept in your OS keychain, never in files.
        </p>
        <label>
          API key <input ref={keyRef} autoComplete="off" spellCheck={false} required />
        </label>
        <label>
          API secret <input ref={secretRef} type="password" autoComplete="off" required />
        </label>
        <div className="row">
          <button type="submit" disabled={!!busy}>
            Save keys
          </button>
          {status.has_keys && (
            <button type="button" onClick={() => setEditKeys(false)}>
              Cancel
            </button>
          )}
        </div>
      </form>
    );
  }

  if (!status.logged_in) {
    return (
      <div className="data-form">
        <p>
          Kite needs a login each day. Your browser opens Kite's own page: type your password and 2FA there. SpeedyCharts only receives the day's
          session, which ends at 6:00 the next morning.
        </p>
        <label>
          Redirect URL (as set in your Kite app) <input value={redirect} onChange={(e) => setRedirect(e.target.value)} spellCheck={false} />
        </label>
        <div className="row">
          <button
            disabled={!!busy}
            onClick={() =>
              run("Waiting for Kite's login in your browser…", async () => {
                const user = await invoke<string>("kite_login", { redirect });
                await refresh();
                return `Logged in as ${user}.`;
              })
            }
          >
            Log in to Kite
          </button>
          {busy && <button onClick={() => void invoke("kite_login_cancel")}>Cancel login</button>}
          <span className="spacer" />
          <button disabled={!!busy} onClick={() => setEditKeys(true)}>
            Change keys
          </button>
        </div>
      </div>
    );
  }

  const fetch = (inst: KiteInstrument) =>
    run(`Fetching ${inst.symbol}…`, async () => {
      const r = await invoke<{ fetched: number; total: number; timeframe: string }>("kite_fetch", {
        exchange: inst.exchange,
        symbol: inst.symbol,
        timeframe: tf,
        from,
      });
      onImported({ instrument: inst.symbol, source: "kite", timeframe: r.timeframe });
      return `${r.fetched.toLocaleString()} bars fetched; ${inst.symbol} now has ${r.total.toLocaleString()} ${r.timeframe} bars.`;
    });

  return (
    <div className="data-form">
      <div className="row">
        <span>
          Logged in as <b>{status.user_id}</b>
          {status.user_name ? ` (${status.user_name})` : ""}
        </span>
        <span className="spacer" />
        <button disabled={!!busy} onClick={() => run("", async () => void (await invoke("kite_logout", { forgetKeys: false }), await refresh()))}>
          Log out
        </button>
        <button
          disabled={!!busy}
          title="Log out and remove the API key and secret from the keychain"
          onClick={() => run("", async () => void (await invoke("kite_logout", { forgetKeys: true }), await refresh()))}
        >
          Forget keys
        </button>
      </div>
      <label>
        Instrument <input value={query} onChange={(e) => setQuery(e.target.value)} placeholder="RELIANCE, NIFTY 50, NFO:NIFTY…" autoFocus spellCheck={false} />
      </label>
      {hits.length > 0 && (
        <div className="data-hits" role="listbox">
          {hits.map((h) => (
            <div
              key={h.token}
              role="option"
              aria-selected={pick?.token === h.token}
              className={pick?.token === h.token ? "palette-item on" : "palette-item"}
              onClick={() => setPick(h)}
              onDoubleClick={() => void fetch(h)}
            >
              <span>
                {h.exchange}:{h.symbol}
              </span>
              <span className="muted">
                {h.name} {h.kind !== "EQ" ? h.kind : ""} {h.expiry ?? ""}
              </span>
            </div>
          ))}
        </div>
      )}
      <div className="row">
        <label>
          Bars{" "}
          <select
            value={tf}
            onChange={(e) => {
              setTf(e.target.value);
              setFrom(isoDaysAgo(TIMEFRAMES.find((t) => t[0] === e.target.value)?.[2] ?? 365));
            }}
          >
            {TIMEFRAMES.map(([v, l]) => (
              <option key={v} value={v}>
                {l}
              </option>
            ))}
          </select>
        </label>
        <label>
          From <input type="date" value={from} onChange={(e) => setFrom(e.target.value)} />
        </label>
        <span className="spacer" />
        <button disabled={!pick || !!busy} onClick={() => pick && void fetch(pick)}>
          Fetch {pick ? `${pick.exchange}:${pick.symbol}` : ""}
        </button>
      </div>
      <p className="muted">Kite keeps about 20 years of daily bars, and minute bars from 2015. Fetching again adds only what is new. Charts
        of fetched instruments stay live while you are logged in (the Live button turns that off).</p>
    </div>
  );
}

async function readFiles(list: FileList | null): Promise<number[][]> {
  return Promise.all([...(list ?? [])].map(async (f) => Array.from(new Uint8Array(await f.arrayBuffer()))));
}

function NsePane({ busy, run, onImported }: PaneProps) {
  const [segment, setSegment] = useState("equities");
  const [from, setFrom] = useState(isoDaysAgo(30));
  const [to, setTo] = useState(isoDaysAgo(0));
  return (
    <div className="data-form">
      <p>
        The exchange's own daily price files, downloaded from NSE's public archive: every stock since 1994, every futures contract since 2000
        (expired ones too). Prices are as traded, not adjusted for splits or bonuses. About one day of files a second.
      </p>
      <div className="row">
        <label>
          Segment{" "}
          <select value={segment} onChange={(e) => setSegment(e.target.value)}>
            <option value="equities">Equities (source nse)</option>
            <option value="futures">Futures (source nse-fo)</option>
          </select>
        </label>
        <label>
          From <input type="date" value={from} onChange={(e) => setFrom(e.target.value)} />
        </label>
        <label>
          To <input type="date" value={to} onChange={(e) => setTo(e.target.value)} />
        </label>
      </div>
      <div className="row">
        <button
          disabled={!!busy}
          onClick={() =>
            run("Downloading…", async () => {
              const s = await invoke<{ days: number; files: number; series: number; bars: number; errors: Array<[string, string]> }>(
                "nse_download",
                { segment, from, to },
              );
              onImported();
              const first = s.errors[0];
              const failed = first ? ` ${s.errors.length} days failed (first: ${first[0]}: ${first[1]}).` : "";
              return `${s.files} files for ${s.days} weekdays: ${s.series.toLocaleString()} instruments, ${s.bars.toLocaleString()} bars.${failed}`;
            })
          }
        >
          Download
        </button>
        <span className="spacer" />
        <label className="file-button">
          Import files…
          <input
            type="file"
            multiple
            accept=".zip,.csv"
            disabled={!!busy}
            onChange={(e) => {
              const files = e.target.files;
              void run("Importing…", async () => {
                const r = await invoke<{ files: number; series: number; bars: number }>("bhav_import", { kind: "nse", files: await readFiles(files) });
                onImported();
                return `${r.files} files: ${r.series.toLocaleString()} instruments, ${r.bars.toLocaleString()} bars.`;
              });
              e.target.value = "";
            }}
          />
        </label>
      </div>
    </div>
  );
}

function McxPane({ busy, run, onImported }: PaneProps) {
  return (
    <div className="data-form">
      <p>
        MCX doesn't allow scripted downloads. Save the day's file from <b>mcxindia.com → Market Data → Bhavcopy</b> (CSV), then import it here.
        Each futures contract becomes a daily series (source mcx, named like CRUDEOIL27JANFUT); options are skipped.
      </p>
      <label className="file-button">
        Import MCX bhavcopy files…
        <input
          type="file"
          multiple
          accept=".csv,.zip"
          disabled={!!busy}
          onChange={(e) => {
            const files = e.target.files;
            void run("Importing…", async () => {
              const r = await invoke<{ files: number; series: number; bars: number }>("bhav_import", { kind: "mcx", files: await readFiles(files) });
              onImported();
              return `${r.files} files: ${r.series.toLocaleString()} contracts, ${r.bars.toLocaleString()} bars.`;
            });
            e.target.value = "";
          }}
        />
      </label>
    </div>
  );
}
