// The app's side of the SpeedyCharts MCP server's live bridge (crates/speedycharts-mcp).
//
// Opt-in: `?mcp=1` (or `?mcp=<port>`), or "AI assistant bridge (MCP)" in the command
// palette, which is remembered. The app long-polls the server on 127.0.0.1 for a command,
// runs it on the active chart and posts the result back. Commands only come from that
// local server; it refuses other web origins. View-only: charts, indicators, drawings and
// the visible range. There is no trading in SpeedyCharts.

export const MCP_PORT = 8779;
const KEY = "speedycharts.mcp";

export type BridgeStatus = "off" | "waiting" | "connected";

export interface BridgeCommand {
  id: number;
  cmd: string;
  args: Record<string, unknown>;
}

/** Runs one command; resolves to the data sent back, or throws an Error whose message is shown to the assistant. */
export type BridgeHandler = (cmd: string, args: Record<string, unknown>) => Promise<unknown>;

/** The port to connect to, or null when the bridge is off. */
export function bridgePort(): number | null {
  const q = new URLSearchParams(location.search).get("mcp");
  if (q !== null) {
    if (q === "0" || q === "off") return null;
    const n = Number(q);
    return Number.isInteger(n) && n > 1024 && n < 65536 ? n : MCP_PORT;
  }
  try {
    return localStorage.getItem(KEY) === "1" ? MCP_PORT : null;
  } catch {
    return null;
  }
}

export function rememberBridge(on: boolean) {
  try {
    if (on) localStorage.setItem(KEY, "1");
    else localStorage.removeItem(KEY);
  } catch {
    /* private mode: on for this visit only */
  }
}

/** Poll the server until stopped; `onStatus` reports whether it is reachable. Returns stop(). */
export function startBridge(port: number, handle: BridgeHandler, onStatus: (s: BridgeStatus) => void): () => void {
  const base = `http://127.0.0.1:${port}`;
  let stopped = false;
  let ctl: AbortController | null = null;
  const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
  const loop = async () => {
    let failures = 0;
    while (!stopped) {
      ctl = new AbortController();
      let cmd: BridgeCommand | null = null;
      try {
        const res = await fetch(`${base}/next`, { signal: ctl.signal, cache: "no-store" });
        failures = 0;
        onStatus("connected");
        if (res.status === 200) cmd = (await res.json()) as BridgeCommand;
      } catch {
        if (stopped) return;
        onStatus("waiting");
        // The server is not running (yet): try again, less often after a while.
        await sleep(++failures > 10 ? 10_000 : 2_000);
        continue;
      }
      if (!cmd) continue;
      let body: unknown;
      try {
        body = { id: cmd.id, ok: true, data: await handle(cmd.cmd, cmd.args ?? {}) };
      } catch (e) {
        body = { id: cmd.id, ok: false, error: e instanceof Error ? e.message : String(e) };
      }
      try {
        await fetch(`${base}/result`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
      } catch {
        /* the server went away; the next poll notices */
      }
    }
  };
  onStatus("waiting");
  void loop();
  return () => {
    stopped = true;
    ctl?.abort();
    onStatus("off");
  };
}

/**
 * A time from the assistant: Unix seconds, "YYYY-MM-DD" or "YYYY-MM-DD HH:MM" in the
 * exchange's time (`offset` seconds from UTC). `endOfDay` makes a bare date its last second.
 */
export function parseBridgeTime(v: unknown, offset: number, endOfDay = false): number | null {
  if (typeof v === "number" && Number.isFinite(v)) return v;
  if (typeof v !== "string" || !v.trim()) return null;
  const s = v.trim();
  if (/^\d+$/.test(s)) return Number(s);
  const m = /^(\d{4})-(\d{2})-(\d{2})(?:[ T](\d{2}):(\d{2}))?$/.exec(s);
  if (!m) throw new Error(`bad time '${s}': use YYYY-MM-DD, "YYYY-MM-DD HH:MM" or Unix seconds`);
  const [, y, mo, d, h, mi] = m;
  const day = Date.UTC(Number(y), Number(mo) - 1, Number(d)) / 1000 - offset;
  if (h !== undefined) return day + Number(h) * 3600 + Number(mi) * 60;
  return endOfDay ? day + 86_399 : day;
}

/** Unix seconds as "YYYY-MM-DD HH:MM" in the exchange's time. */
export function fmtBridgeTime(t: number, offset: number, intraday: boolean): string {
  const iso = new Date((t + offset) * 1000).toISOString();
  return intraday ? `${iso.slice(0, 10)} ${iso.slice(11, 16)}` : iso.slice(0, 10);
}
