// Share packages: one analysis with just the bars it needs, inside a page that opens
// offline. Used by the app to write them and by the viewer to read them.
import type { BarData, ChartLook, IndicatorSpec } from "@speedycharts/chart";
import { parseAnalysis, type Analysis } from "./analysis";
import { convertDrawings, toShown, type Basis } from "./series";

export interface SharePackage {
  analysis: Analysis;
  /** The version it opens on. */
  at: number;
  bars: BarData;
  indicators: IndicatorSpec[];
  look: Pick<ChartLook, "style" | "scale" | "volume" | "theme">;
  /** Shown at the foot of the page. */
  footer: string;
}

const COLUMNS = ["time", "open", "high", "low", "close", "volume"] as const;

async function pipe(data: Uint8Array<ArrayBuffer>, through: CompressionStream | DecompressionStream): Promise<Uint8Array<ArrayBuffer>> {
  return new Uint8Array(await new Response(new Blob([data]).stream().pipeThrough(through)).arrayBuffer());
}

/** `bars` from `from` on, with the analysis's drawings on the same (adjusted) prices. */
export function makePackage(p: SharePackage, basis: Basis, from: number): SharePackage {
  const cut = (c: Float64Array) => c.slice(from);
  const b = p.bars;
  return {
    ...p,
    analysis: { ...p.analysis, revisions: p.analysis.revisions.map((r) => ({ ...r, drawings: convertDrawings(r.drawings, basis, toShown) })) },
    bars: { symbol: b.symbol, detail: b.detail, utcOffsetSecs: b.utcOffsetSecs, time: cut(b.time), open: cut(b.open), high: cut(b.high), low: cut(b.low), close: cut(b.close), volume: cut(b.volume) },
  };
}

/** Header length, JSON header, then six f64 columns, gzipped. */
export async function packPackage(p: SharePackage): Promise<Uint8Array<ArrayBuffer>> {
  const { time, open, high, low, close, volume, ...info } = p.bars;
  const cols = { time, open, high, low, close, volume };
  const head = new TextEncoder().encode(JSON.stringify({ ...p, bars: { ...info, count: time.length } }));
  const out = new Uint8Array(4 + head.length + COLUMNS.length * time.length * 8);
  new DataView(out.buffer).setUint32(0, head.length, true);
  out.set(head, 4);
  COLUMNS.forEach((c, i) => out.set(new Uint8Array(cols[c].buffer, cols[c].byteOffset, cols[c].byteLength), 4 + head.length + i * time.length * 8));
  return pipe(out, new CompressionStream("gzip"));
}

export async function unpackPackage(bytes: Uint8Array<ArrayBuffer>): Promise<SharePackage> {
  const raw = await pipe(bytes, new DecompressionStream("gzip"));
  const n = new DataView(raw.buffer).getUint32(0, true);
  const { bars, analysis, ...rest } = JSON.parse(new TextDecoder().decode(raw.subarray(4, 4 + n))) as SharePackage & { bars: { count: number } };
  const { count, ...info } = bars;
  const cols = Object.fromEntries(COLUMNS.map((c, i) => [c, new Float64Array(raw.slice(4 + n + i * count * 8, 4 + n + (i + 1) * count * 8).buffer)]));
  return { ...rest, analysis: parseAnalysis(JSON.stringify(analysis)), bars: { ...info, ...cols } as BarData };
}

// Optional protection: AES-GCM with a random key that travels apart from the file.

export async function encrypt(data: Uint8Array<ArrayBuffer>): Promise<{ data: Uint8Array<ArrayBuffer>; key: string }> {
  const raw = crypto.getRandomValues(new Uint8Array(32));
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const key = await crypto.subtle.importKey("raw", raw, "AES-GCM", false, ["encrypt"]);
  const sealed = new Uint8Array(await crypto.subtle.encrypt({ name: "AES-GCM", iv }, key, data));
  const out = new Uint8Array(12 + sealed.length);
  out.set(iv);
  out.set(sealed, 12);
  return { data: out, key: toBase64(raw).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "") };
}

export async function decrypt(data: Uint8Array<ArrayBuffer>, key: string): Promise<Uint8Array<ArrayBuffer>> {
  try {
    const raw = fromBase64(key.trim().replace(/-/g, "+").replace(/_/g, "/"));
    const k = await crypto.subtle.importKey("raw", raw, "AES-GCM", false, ["decrypt"]);
    return new Uint8Array(await crypto.subtle.decrypt({ name: "AES-GCM", iv: data.subarray(0, 12) }, k, data.subarray(12)));
  } catch {
    throw new Error("This key does not open the file");
  }
}

export function toBase64(bytes: Uint8Array): string {
  let s = "";
  for (let i = 0; i < bytes.length; i += 32_768) s += String.fromCharCode(...bytes.subarray(i, i + 32_768));
  return btoa(s);
}

export function fromBase64(text: string): Uint8Array<ArrayBuffer> {
  const s = atob(text);
  const out = new Uint8Array(s.length);
  for (let i = 0; i < s.length; i++) out[i] = s.charCodeAt(i);
  return out;
}

/** Where the viewer page expects the package. */
export const SLOT = "<!--speedycharts-package-->";

/** The page: the viewer with `data` in it. */
export function sharePage(viewer: string, title: string, data: Uint8Array, encrypted: boolean): string {
  if (!viewer.includes(SLOT)) throw new Error("The share viewer has not been built: run pnpm build:viewer");
  const esc = title.replace(/&/g, "&amp;").replace(/</g, "&lt;");
  return viewer
    .replace(/<title>.*?<\/title>/, () => `<title>${esc}</title>`)
    .replace(SLOT, () => `<script type="application/octet-stream" id="package" data-encrypted="${encrypted}">${toBase64(data)}</script>`);
}

/** What a data source lets its users pass on, to our knowledge. Guidance, not legal advice. */
export interface Policy {
  /** "data": bars may be shared; "images": pictures and videos only; "ask": not known. */
  allows: "data" | "images" | "ask";
  text: string;
}

export function policyOf(source: string | undefined): Policy {
  switch (source) {
    case undefined:
      return { allows: "data", text: "Generated or your own data." };
    case "kite":
      return { allows: "images", text: "Kite Connect data is for your own use. Its terms do not allow passing the data on; a picture or video of your chart is the safe choice." };
    case "nse":
      return { allows: "images", text: "NSE's files are free to download, but NSE restricts passing its data on. A picture or video is the safe choice." };
    case "mcx":
      return { allows: "images", text: "MCX restricts passing its data on. A picture or video is the safe choice." };
    default:
      return { allows: "ask", text: `Check the terms of "${source}" before you pass its data on.` };
  }
}
