// "Yahoo and other APIs" in the data sources dialog (desktop app only): pick a ready-made
// API or describe one, try it, and fetch its bars into the store. A key goes straight to
// the OS keychain through the shell; this page never reads it back.
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import {
  apiId,
  BLANK,
  cleanTimeframes,
  defaultDays,
  EMPTY_FIELDS,
  headersText,
  listApis,
  needsKey,
  parseHeaders,
  PRESETS,
  removeApi,
  saveApi,
  type Api,
  type ApiDates,
  type ApiEntry,
  type ApiFields,
  type ApiTimeframe,
} from "./apis";
import type { StoreSeries } from "./data";
import type { PaneProps } from "./DataSources";

interface Trial {
  bars: number;
  sample: number[][];
  fields: ApiFields | null;
  exchange: string;
  problem: string | null;
  answer: string;
}

interface Fetched {
  fetched: number;
  total: number;
  symbol: string;
  note: string | null;
}

const daysAgo = (days: number) => new Date(Date.now() - days * 86_400_000).toISOString().slice(0, 10);
const first = (symbols: string) => symbols.split(",")[0]?.trim() ?? "";

export function ApiPane(props: PaneProps) {
  const [apis, setApis] = useState<ApiEntry[] | null>(null);
  const [picked, setPicked] = useState("");
  /** The entry being edited or added; null: none. */
  const [edit, setEdit] = useState<ApiEntry | null>(null);

  const refresh = async (pick?: string) => {
    const list = await listApis();
    setApis(list);
    setPicked((p) => (list.some((e) => e.api.id === (pick ?? p)) ? (pick ?? p) : (list[0]?.api.id ?? "")));
  };
  useEffect(() => void refresh().catch(() => setApis([])), []);

  if (!apis) return <p>Reading your APIs…</p>;
  if (edit) {
    return (
      <EditApi
        key={edit.api.id}
        {...props}
        entry={edit}
        taken={apis.map((e) => e.api.id)}
        onDone={async (id) => {
          await refresh(id);
          setEdit(null);
        }}
      />
    );
  }
  const current = apis.find((e) => e.api.id === picked);
  const missing = PRESETS.filter((p) => !apis.some((e) => e.api.id === p.api.id));
  return (
    <div className="data-form">
      <div className="row">
        {apis.length > 0 && (
          <label>
            API{" "}
            <select value={picked} disabled={!!props.busy} onChange={(e) => setPicked(e.target.value)}>
              {apis.map((e) => (
                <option key={e.api.id} value={e.api.id}>
                  {e.api.name}
                </option>
              ))}
            </select>
          </label>
        )}
        <label>
          {apis.length ? "or" : "Start with"}{" "}
          <select
            value=""
            disabled={!!props.busy}
            aria-label="Add an API"
            onChange={(e) => setEdit(e.target.value === "own" ? BLANK : (missing.find((p) => p.api.id === e.target.value) ?? null))}
          >
            <option value="" disabled>
              Add an API…
            </option>
            {missing.map((p) => (
              <option key={p.api.id} value={p.api.id}>
                {p.api.name}
                {needsKey(p.api) ? "" : " (no key needed)"}
              </option>
            ))}
            <option value="own">Another one, by its address…</option>
          </select>
        </label>
      </div>
      {current ? (
        <FetchApi key={current.api.id} {...props} entry={current} onEdit={() => setEdit(current)} onRemoved={() => refresh()} />
      ) : (
        <p>
          Get prices from a service you choose. Yahoo Finance works without a key; for the others, use a key from your own account. Any
          service with an address that returns candles as JSON or CSV can be added too.
        </p>
      )}
    </div>
  );
}

function FetchApi({ busy, run, onImported, entry, onEdit, onRemoved }: PaneProps & { entry: ApiEntry; onEdit: () => void; onRemoved: () => Promise<void> }) {
  const { api } = entry;
  const [symbol, setSymbol] = useState("");
  const [tf, setTf] = useState(api.timeframes[0]?.tf ?? "1d");
  const frame = api.timeframes.find((t) => t.tf === tf) ?? api.timeframes[0]!;
  const [from, setFrom] = useState(daysAgo(defaultDays(frame)));
  const [stored, setStored] = useState<StoreSeries[]>([]);
  const [keyMissing, setKeyMissing] = useState(false);
  const [removing, setRemoving] = useState(false);
  const stop = useRef(false);

  const look = () =>
    invoke<StoreSeries[]>("store_list").then(
      (l) => setStored(l.filter((s) => s.source === api.id && api.timeframes.some((t) => t.tf === s.timeframe))),
      () => setStored([]),
    );
  useEffect(() => {
    void look();
    if (needsKey(api)) invoke<boolean>("api_has_key", { api }).then((has) => setKeyMissing(!has), () => setKeyMissing(true));
  }, []);

  const fetch = () =>
    run(`Fetching ${symbol}…`, async () => {
      const r = await invoke<Fetched>("api_fetch", { api, symbol, timeframe: tf, from });
      onImported({ instrument: r.symbol, source: api.id, timeframe: tf });
      await look();
      return `${r.fetched.toLocaleString()} bars fetched; ${r.symbol} now has ${r.total.toLocaleString()} ${tf} bars.${r.note ? ` Note: ${r.note}.` : ""}`;
    });

  const updateAll = () =>
    run("Updating…", async () => {
      stop.current = false;
      const failed: string[] = [];
      let done = 0;
      for (const s of stored) {
        if (stop.current) break;
        try {
          await invoke<Fetched>("api_fetch", { api, symbol: s.instrument, timeframe: s.timeframe });
          done++;
        } catch (e) {
          if (!stop.current) failed.push(`${s.instrument} ${s.timeframe}: ${String(e)}`);
        }
      }
      if (done) onImported();
      await look();
      const text = `${done} of ${stored.length} series updated.${stop.current ? " Stopped." : ""}`;
      if (failed.length) throw new Error(`${text} ${failed.slice(0, 3).join("; ")}${failed.length > 3 ? `; and ${failed.length - 3} more` : ""}`);
      return text;
    });

  return (
    <form
      className="data-form"
      onSubmit={(e) => {
        e.preventDefault();
        if (!busy && !keyMissing) void fetch();
      }}
    >
      {entry.about && <p>{entry.about}</p>}
      {keyMissing && <p role="alert">This API needs its key: choose Edit and type it.</p>}
      <label>
        Symbol, as {api.name} writes it
        <input value={symbol} onChange={(e) => setSymbol(e.target.value)} placeholder={entry.symbols} autoFocus required spellCheck={false} />
      </label>
      <div className="row">
        <label>
          Bars{" "}
          <select
            value={tf}
            onChange={(e) => {
              setTf(e.target.value);
              const t = api.timeframes.find((t) => t.tf === e.target.value);
              if (t) setFrom(daysAgo(defaultDays(t)));
            }}
          >
            {api.timeframes.map((t) => (
              <option key={t.tf} value={t.tf}>
                {t.tf}
              </option>
            ))}
          </select>
        </label>
        <label>
          From <input type="date" value={from} max={daysAgo(0)} required onChange={(e) => setFrom(e.target.value)} />
        </label>
        <span className="spacer" />
        {busy ? (
          <button
            type="button"
            onClick={() => {
              stop.current = true;
              void invoke("api_cancel");
            }}
          >
            Stop
          </button>
        ) : (
          <button type="submit" disabled={keyMissing || !symbol.trim()}>
            Fetch
          </button>
        )}
      </div>
      <div className="row">
        <button type="button" disabled={!!busy || keyMissing || !stored.length} title="Fetch what is new for everything stored from this API" onClick={() => void updateAll()}>
          Update all {stored.length || ""} stored
        </button>
        <span className="spacer" />
        <button type="button" disabled={!!busy} onClick={onEdit}>
          Edit
        </button>
        <button
          type="button"
          disabled={!!busy}
          title="Forget this API and its key. Bars already fetched stay."
          onBlur={() => setRemoving(false)}
          onClick={() => {
            if (!removing) return setRemoving(true);
            void run("", async () => {
              await invoke("api_forget_key", { id: api.id });
              await removeApi(api.id);
              await onRemoved();
            });
          }}
        >
          {removing ? "Remove it and its key?" : "Remove"}
        </button>
      </div>
      <p className="muted">
        Bars are kept on this computer and are not live: use Update for newer ones. What you may do with the prices is up to {api.name}'s terms.
      </p>
    </form>
  );
}

const DATES: Array<[ApiDates, string]> = [
  ["date", "2026-12-28"],
  ["datetime", "2026-12-28 23:59:59"],
  ["seconds", "Seconds since 1970"],
  ["millis", "Milliseconds since 1970"],
];

const PATHS: Array<[keyof ApiFields, string]> = [
  ["rows", "List of bars"],
  ["time", "Time"],
  ["open", "Open"],
  ["high", "High"],
  ["low", "Low"],
  ["close", "Close"],
  ["volume", "Volume"],
];

function EditApi({ busy, run, entry, taken, onDone }: PaneProps & { entry: ApiEntry; taken: string[]; onDone: (id?: string) => Promise<void> }) {
  const saved = taken.includes(entry.api.id);
  const preset = PRESETS.some((p) => p.api.id === entry.api.id);
  const [api, setApi] = useState<Api>(entry.api);
  const [headers, setHeaders] = useState(headersText(entry.api.headers));
  const [symbol, setSymbol] = useState(first(entry.symbols));
  const [tf, setTf] = useState(entry.api.timeframes[0]?.tf ?? "1d");
  const [trial, setTrial] = useState<Trial | null>(null);
  const [hasKey, setHasKey] = useState(false);
  const keyRef = useRef<HTMLInputElement>(null);
  const set = (patch: Partial<Api>) => {
    setApi((a) => ({ ...a, ...patch }));
    setTrial(null);
  };
  const setFrame = (i: number, patch: Partial<ApiTimeframe>) => set({ timeframes: api.timeframes.map((t, j) => (j === i ? { ...t, ...patch } : t)) });

  useEffect(() => {
    if (saved && needsKey(entry.api)) invoke<boolean>("api_has_key", { api: entry.api }).then(setHasKey, () => {});
  }, []);

  /** What the form says, checked. */
  const built = (): Api => {
    const name = api.name.trim();
    if (!name) throw new Error("Give the API a name");
    return { ...api, id: entry.api.id || apiId(name, taken), name, url: api.url.trim(), headers: parseHeaders(headers), timeframes: cleanTimeframes(api.timeframes) };
  };
  const wantsKey = needsKey({ ...api, headers: [["", headers]] });
  const typedKey = () => keyRef.current?.value.trim() || null;

  const tryIt = () =>
    run("Asking the API…", async () => {
      const a = built();
      const frame = a.timeframes.some((t) => t.tf === tf) ? tf : a.timeframes[0]!.tf;
      const t = await invoke<Trial>("api_try", { api: a, key: typedKey(), symbol, timeframe: frame });
      setTrial(t);
      if (t.problem) throw new Error(t.problem);
      return `It works: ${t.bars.toLocaleString()} ${frame} bars of ${symbol}. Check the newest bars, then save.`;
    });

  const save = () =>
    run("Saving…", async () => {
      const a = built();
      const key = typedKey();
      if (key) await invoke("api_save_key", { api: a, key });
      // Also checks the address.
      else if (!(await invoke<boolean>("api_has_key", { api: a })) && needsKey(a)) throw new Error("Type the API key (it is kept for one site, so a new address needs it again)");
      await saveApi({ ...entry, symbols: entry.symbols || symbol, api: a });
      if (keyRef.current) keyRef.current.value = "";
      await onDone(a.id);
      return `${a.name} is saved.`;
    });

  return (
    <form
      className="data-form"
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
    >
      {entry.about && <p>{entry.about}</p>}
      {!preset && (
        <>
          <label>
            Name <input value={api.name} onChange={(e) => set({ name: e.target.value })} required maxLength={60} spellCheck={false} />
          </label>
          <label>
            Address
            <textarea
              value={api.url}
              rows={3}
              required
              spellCheck={false}
              placeholder="https://api.example.com/candles?symbol={symbol}&interval={interval}&from={from}&to={to}&apikey={key}"
              onChange={(e) => set({ url: e.target.value })}
            />
          </label>
          <p className="muted">
            Copy an example request from the service's documentation, then put <code>{"{symbol}"}</code>, <code>{"{interval}"}</code>, <code>{"{from}"}</code>,{" "}
            <code>{"{to}"}</code> and <code>{"{key}"}</code> where those go.
          </p>
        </>
      )}
      {wantsKey && (
        <label>
          API key{entry.keyFrom ? `, from your account at ${entry.keyFrom}` : ""}
          <input ref={keyRef} type="password" autoComplete="off" spellCheck={false} placeholder={hasKey ? "Saved; type here to replace it" : ""} />
          <span className="muted">Kept in your OS keychain, never in files, and sent only to this API's own site.</span>
        </label>
      )}
      <details open={!preset}>
        <summary>{preset ? "Settings" : "Timeframes and dates"}</summary>
        <div className="data-form">
          {preset && (
            <label>
              Address <textarea value={api.url} rows={3} spellCheck={false} onChange={(e) => set({ url: e.target.value })} />
            </label>
          )}
          <table className="api-frames">
            <thead>
              <tr>
                <th>Bars</th>
                <th>The API's name for it</th>
                <th title="The most days one request may ask for; 0: no limit">Days a request</th>
                <th title="How many days back the API goes; 0: no limit">Days back</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {api.timeframes.map((t, i) => (
                <tr key={i}>
                  <td>
                    <input value={t.tf} aria-label="Bars" placeholder="1d" size={4} onChange={(e) => setFrame(i, { tf: e.target.value })} />
                  </td>
                  <td>
                    <input value={t.name} aria-label="The API's name for it" placeholder="1day" size={14} spellCheck={false} onChange={(e) => setFrame(i, { name: e.target.value })} />
                  </td>
                  <td>
                    <input type="number" min={0} aria-label="Days a request" value={t.days} onChange={(e) => setFrame(i, { days: Number(e.target.value) })} />
                  </td>
                  <td>
                    <input type="number" min={0} aria-label="Days back" value={t.history} onChange={(e) => setFrame(i, { history: Number(e.target.value) })} />
                  </td>
                  <td>
                    <button type="button" title="Remove this timeframe" onClick={() => set({ timeframes: api.timeframes.filter((_, j) => j !== i) })}>
                      ✕
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
          <div className="row">
            <button type="button" onClick={() => set({ timeframes: [...api.timeframes, { tf: "", name: "", days: 0, history: 0 }] })}>
              Add a timeframe
            </button>
            <label>
              Dates are written{" "}
              <select value={api.dates} onChange={(e) => set({ dates: e.target.value as ApiDates })}>
                {DATES.map(([v, l]) => (
                  <option key={v} value={v}>
                    {l}
                  </option>
                ))}
              </select>
            </label>
            <label title="0: the API names no limit">
              Requests a minute <input type="number" min={0} max={6000} value={api.perMinute} onChange={(e) => set({ perMinute: Math.max(0, Math.round(Number(e.target.value)) || 0) })} />
            </label>
          </div>
        </div>
      </details>
      <details>
        <summary>Headers, exchange and layout</summary>
        <div className="data-form">
          <label>
            Headers, one a line
            <textarea
              value={headers}
              rows={2}
              spellCheck={false}
              placeholder="Authorization: Bearer {key}"
              onChange={(e) => {
                setHeaders(e.target.value);
                setTrial(null);
              }}
            />
          </label>
          <div className="row">
            <label>
              Exchange <input value={api.exchange} size={8} placeholder="NSE" onChange={(e) => set({ exchange: e.target.value.trim() })} />
            </label>
            <label title="For times the API gives without a time zone, and for the hours on the chart">
              Hours ahead of UTC{" "}
              <input type="number" step={0.25} min={-14} max={14} value={api.utcOffsetSecs / 3600} onChange={(e) => set({ utcOffsetSecs: Math.round(Number(e.target.value) * 3600) || 0 })} />
            </label>
            <label>
              <input type="checkbox" checked={api.uppercase} onChange={(e) => set({ uppercase: e.target.checked })} /> Symbols in capitals
            </label>
          </div>
          <label className="inline">
            <input type="checkbox" checked={!api.fields} onChange={(e) => set({ fields: e.target.checked ? null : (trial?.fields ?? EMPTY_FIELDS) })} /> Find the bars in the answer
            automatically
          </label>
          {api.fields && (
            <>
              <div className="api-paths">
                {PATHS.map(([k, label]) => (
                  <label key={k}>
                    {label}
                    <input value={api.fields![k]} spellCheck={false} onChange={(e) => set({ fields: { ...api.fields!, [k]: e.target.value } })} />
                  </label>
                ))}
              </div>
              <p className="muted">
                Names joined by <code>/</code>, such as <code>data/candles</code>. Places in a list count from 0. For bars listed by date, the time is{" "}
                <code>*</code>.
              </p>
            </>
          )}
        </div>
      </details>
      <div className="row">
        <label>
          Try with <input value={symbol} onChange={(e) => setSymbol(e.target.value)} placeholder="A symbol" size={14} spellCheck={false} />
        </label>
        <select value={tf} aria-label="Bars to try" onChange={(e) => setTf(e.target.value)}>
          {api.timeframes
            .filter((t) => t.tf)
            .map((t, i) => (
              <option key={i} value={t.tf}>
                {t.tf}
              </option>
            ))}
        </select>
        <button type="button" disabled={!!busy || !symbol.trim()} onClick={() => void tryIt()}>
          Try it
        </button>
        <span className="spacer" />
        <button type="button" disabled={!!busy} onClick={() => void onDone()}>
          Cancel
        </button>
        <button type="submit" disabled={!!busy}>
          Save
        </button>
      </div>
      {trial && trial.sample.length > 0 && (
        <table className="api-sample">
          <thead>
            <tr>
              {["Time (UTC)", "Open", "High", "Low", "Close", "Volume"].map((h) => (
                <th key={h}>{h}</th>
              ))}
            </tr>
          </thead>
          <tbody>
            {trial.sample.map((r) => (
              <tr key={r[0]}>
                <td>{new Date(r[0]! * 1000).toISOString().slice(0, 16).replace("T", " ")}</td>
                {r.slice(1).map((v, i) => (
                  <td key={i}>{v.toLocaleString(undefined, { maximumFractionDigits: 6 })}</td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      )}
      {trial?.problem && trial.answer && (
        <details open>
          <summary>What the API answered</summary>
          <pre className="api-answer">{trial.answer}</pre>
        </details>
      )}
    </form>
  );
}
