// APIs the user describes (desktop app only): what the "Your APIs" screen saves and
// checks. The shell does the requests (crates/speedycharts-adapters/src/custom.rs) and keeps the keys
// in the OS keychain; nothing here holds one.
import presets from "./apiPresets.json" with { type: "json" };
import { docDelete, docList, docPut } from "./data";
import { normTf, tfSeconds } from "./timeframe";

export type ApiDates = "date" | "datetime" | "seconds" | "millis";

export interface ApiTimeframe {
  tf: string;
  /** The API's own name for it. */
  name: string;
  /** The most days one request may ask for; 0: no limit. */
  days: number;
  /** How many days back the API goes; 0: no limit. */
  history: number;
}

export interface ApiFields {
  rows: string;
  time: string;
  open: string;
  high: string;
  low: string;
  close: string;
  volume: string;
  exchange: string;
  utcOffset: string;
}

export interface Api {
  id: string;
  name: string;
  url: string;
  headers: Array<[string, string]>;
  timeframes: ApiTimeframe[];
  dates: ApiDates;
  fields: ApiFields | null;
  exchange: string;
  utcOffsetSecs: number;
  perMinute: number;
  uppercase: boolean;
}

/** An API with what the screen says about it. */
export interface ApiEntry {
  about: string;
  /** Example symbols. */
  symbols: string;
  /** Where to get a key; empty if none is needed. */
  keyFrom: string;
  api: Api;
}

export const PRESETS = presets as unknown as ApiEntry[];

export const BLANK: ApiEntry = {
  about: "",
  symbols: "",
  keyFrom: "",
  api: {
    id: "",
    name: "",
    url: "",
    headers: [],
    timeframes: [{ tf: "1d", name: "1d", days: 0, history: 0 }],
    dates: "date",
    fields: null,
    exchange: "",
    utcOffsetSecs: 0,
    perMinute: 0,
    uppercase: false,
  },
};

export const EMPTY_FIELDS: ApiFields = { rows: "", time: "", open: "", high: "", low: "", close: "", volume: "", exchange: "", utcOffset: "" };

export const needsKey = (a: Api) => a.url.includes("{key}") || a.headers.some(([, v]) => v.includes("{key}"));

/** The name an API's series are stored under: not one in `taken`. */
export function apiId(name: string, taken: string[]): string {
  const base =
    name
      .normalize("NFKD")
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-+|-+$/g, "")
      .slice(0, 32)
      .replace(/-+$/, "") || "api";
  let id = base;
  for (let n = 2; taken.includes(id); n++) id = `${base}-${n}`;
  return id;
}

/** "Name: value" lines as headers. Throws on a line that is not one. */
export function parseHeaders(text: string): Array<[string, string]> {
  return text
    .split("\n")
    .map((l) => l.trim())
    .filter(Boolean)
    .map((l) => {
      const i = l.indexOf(":");
      const name = l.slice(0, i).trim();
      if (i < 1 || !/^[\w-]+$/.test(name)) throw new Error(`Write each header as "Name: value", not "${l}"`);
      return [name, l.slice(i + 1).trim()];
    });
}

export const headersText = (h: Array<[string, string]>) => h.map(([n, v]) => `${n}: ${v}`).join("\n");

/** Tidied timeframes. Throws on one the charts can't show. */
export function cleanTimeframes(list: ApiTimeframe[]): ApiTimeframe[] {
  const out = list
    .filter((t) => t.tf.trim())
    .map((t) => ({ ...t, tf: normTf(t.tf), name: t.name.trim(), days: Math.max(0, Math.round(t.days) || 0), history: Math.max(0, Math.round(t.history) || 0) }));
  for (const t of out) if (!tfSeconds(t.tf)) throw new Error(`"${t.tf}" is not a timeframe; write 1m, 15m, 1h, 1d, 1w or 1M`);
  if (new Set(out.map((t) => t.tf)).size < out.length) throw new Error("A timeframe is there twice");
  if (!out.length) throw new Error("Name at least one timeframe");
  return out;
}

/** How many days of a timeframe to offer: a long history, but not hundreds of requests. */
export function defaultDays(t: ApiTimeframe): number {
  const secs = tfSeconds(t.tf) ?? 86_400;
  const days = secs >= 86_400 ? 365 * 20 : secs >= 3600 ? 365 * 2 : secs >= 900 ? 180 : secs >= 300 ? 60 : 14;
  return t.history ? Math.min(days, t.history - 1) : days;
}

export async function listApis(): Promise<ApiEntry[]> {
  const out: ApiEntry[] = [];
  for (const [, json] of await docList("apis")) {
    try {
      const e = JSON.parse(json) as ApiEntry;
      if (e.api?.id && e.api.url) out.push({ ...BLANK, ...e, api: { ...BLANK.api, ...e.api } });
    } catch {
      // Not readable: as if it were not there.
    }
  }
  return out.sort((a, b) => a.api.name.localeCompare(b.api.name));
}

export const saveApi = (e: ApiEntry) => docPut("apis", e.api.id, JSON.stringify(e));
export const removeApi = (id: string) => docDelete("apis", id);
