// A reference data server for @speedycharts/widgets, with made-up prices. It shows the whole
// `data-src` convention (docs/WIDGETS.md) in plain Node, without packages:
//
//   GET /api/quotes?symbols=A,B
//   GET /api/bars?symbol=A&interval=1d&from=…&to=…     (UTC seconds)
//   WS  /api/stream   {"op":"quotes","symbols":[…]} or {"op":"bars","symbol":…,"interval":…}
//
// It also serves the example pages. Run `pnpm build:packages` first, then:
//
//   node examples/widgets/server.mjs        → http://localhost:8787
//
//   /             every widget, 20 on one page
//   /builder.html choose a widget and copy its code
//   /cdn.html     the same page with the script from another origin (port 8788), like a CDN
//   /strict.html  the same page under a policy that forbids workers and inline scripts
import { createHash } from "node:crypto";
import { createReadStream, existsSync, readFileSync } from "node:fs";
import { createServer } from "node:http";
import { dirname, extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const dist = join(here, "..", "..", "packages", "widgets", "dist");
const PORT = Number(process.env.PORT ?? 8787);

// Made-up data: a repeatable random walk per symbol.
const NAMES = ["ALPHA", "BRAVO", "CHARLIE", "DELTA", "ECHO", "FOXTROT", "GOLF", "HOTEL", "INDIA", "JULIET", "KILO", "LIMA"];
const SECS = { s: 1, m: 60, h: 3600, d: 86_400, w: 604_800, M: 2_592_000 };

function noise(seed) {
  let x = Math.imul(seed | 0, 0x9e3779b1) >>> 0;
  x = Math.imul(x ^ (x >>> 15), 0x85ebca6b) >>> 0;
  x = Math.imul(x ^ (x >>> 13), 0xc2b2ae35) >>> 0;
  return ((x ^ (x >>> 16)) >>> 0) / 2 ** 32;
}

/** The price of a symbol at any time: waves of several lengths, so every interval agrees. */
function priceAt(i, t) {
  let v = 0;
  for (let k = 0, period = 40; k < 16; k++, period *= 3.1) {
    v += Math.sin((t / period) * 2 * Math.PI + noise(i * 31 + k) * 6.3) * 0.00012 * Math.sqrt(period / 40) * (0.6 + noise(i * 57 + k));
  }
  return Math.round((60 + i * 170) * Math.exp(v) * 100) / 100;
}

function bar(i, t, secs, now) {
  const end = Math.min(t + secs, now);
  const at = Array.from({ length: 13 }, (_, k) => priceAt(i, t + ((end - t) * k) / 12));
  return { time: t, open: at[0], high: Math.max(...at), low: Math.min(...at), close: at[12], volume: Math.round((noise(t / 60 + i) + 0.3) * secs * 20) };
}

function quote(symbol) {
  const i = NAMES.indexOf(symbol.replace(/^DEMO:/, ""));
  if (i < 0) return null;
  const now = Date.now() / 1000;
  const day = Math.floor(now / 86_400) * 86_400;
  const d = bar(i, day, 86_400, now);
  return { symbol, name: NAMES[i], last: d.close, prevClose: priceAt(i, day), open: d.open, high: d.high, low: d.low, volume: d.volume, weight: 12 - i, time: Math.floor(now), state: "live", source: "Made-up data" };
}

function interval(text) {
  const m = /^(\d{1,3})([smhdwM])$/.exec(text ?? "");
  return m && Number(m[1]) > 0 ? Number(m[1]) * SECS[m[2]] : null;
}

function api(url) {
  if (url.pathname === "/api/quotes") {
    const symbols = (url.searchParams.get("symbols") ?? "").split(",").slice(0, 200);
    // `stream: true` tells the widgets to follow on /api/stream instead of asking again.
    return { stream: true, quotes: symbols.map(quote).filter(Boolean) };
  }
  if (url.pathname === "/api/bars") {
    const i = NAMES.indexOf((url.searchParams.get("symbol") ?? "").replace(/^DEMO:/, ""));
    const secs = interval(url.searchParams.get("interval"));
    const [from, to] = ["from", "to"].map((k) => Number(url.searchParams.get(k)));
    if (i < 0 || !secs || !(to > from) || (to - from) / secs > 20_000) return null;
    const now = Date.now() / 1000;
    const out = { stream: true, state: "live", source: "Made-up data", utcOffsetSecs: 0, time: [], open: [], high: [], low: [], close: [], volume: [] };
    for (let t = Math.ceil(from / secs) * secs; t <= to && t < now; t += secs) {
      const b = bar(i, t, secs, now);
      for (const k of ["time", "open", "high", "low", "close", "volume"]) out[k].push(b[k]);
    }
    return out;
  }
  return null;
}

const TYPES = { ".html": "text/html; charset=utf-8", ".js": "text/javascript", ".css": "text/css", ".wasm": "application/wasm", ".fcanalysis": "application/json" };

function serve(req, res) {
  const url = new URL(req.url, "http://localhost");
  // Other sites may read this data and load these scripts.
  res.setHeader("access-control-allow-origin", "*");
  if (url.pathname.startsWith("/api/")) {
    const v = api(url);
    res.writeHead(v ? 200 : 404, { "content-type": "application/json" });
    return res.end(JSON.stringify(v ?? { error: "unknown symbol or bad request" }));
  }
  const page = { "/": "index.html", "/cdn.html": "index.html", "/strict.html": "index.html" }[url.pathname];
  if (page) {
    let html = readFileSync(join(here, page), "utf8");
    if (url.pathname === "/cdn.html") html = html.replace('src="/dist/', `src="http://localhost:${PORT + 1}/dist/`);
    if (url.pathname === "/strict.html") {
      res.setHeader("content-security-policy", "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; connect-src 'self' https://data-api.binance.vision wss://data-stream.binance.vision; worker-src 'none'");
    }
    res.writeHead(200, { "content-type": TYPES[".html"] });
    return res.end(html);
  }
  const [root, path] = url.pathname.startsWith("/dist/") ? [dist, url.pathname.slice(5)] : [here, url.pathname];
  const file = normalize(join(root, decodeURIComponent(path)));
  if (!file.startsWith(root) || !TYPES[extname(file)] || !existsSync(file)) return res.writeHead(404).end();
  res.writeHead(200, { "content-type": TYPES[extname(file)] });
  createReadStream(file).pipe(res);
}

/** A text message as one WebSocket frame. */
function frame(text) {
  const data = Buffer.from(text);
  const head = data.length < 126 ? Buffer.from([0x81, data.length]) : Buffer.from([0x81, 126, data.length >> 8, data.length & 255]);
  return Buffer.concat([head, data]);
}

/** The first complete frame in `buf`: its kind, text and length. Clients always mask. */
function unframe(buf) {
  if (buf.length < 2) return null;
  let [size, at] = [buf[1] & 127, 2];
  if (size === 126) {
    if (buf.length < 4) return null;
    [size, at] = [buf.readUInt16BE(2), 4];
  } else if (size === 127) return { op: 8, length: buf.length }; // far more than any request
  if (buf.length < at + 4 + size) return null;
  const mask = buf.subarray(at, at + 4);
  const data = Buffer.from(buf.subarray(at + 4, at + 4 + size)).map((b, i) => b ^ mask[i % 4]);
  return { op: buf[0] & 15, text: data.toString("utf8"), length: at + 4 + size };
}

function stream(req, socket) {
  const key = req.headers["sec-websocket-key"];
  if (!key || !req.url.startsWith("/api/stream")) return socket.destroy();
  const accept = createHash("sha1").update(`${key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11`).digest("base64");
  socket.write(`HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\n\r\n`);
  let buf = Buffer.alloc(0);
  let timer;
  const end = () => {
    clearInterval(timer);
    socket.destroy();
  };
  socket.on("error", end).on("close", end);
  socket.on("data", (d) => {
    buf = Buffer.concat([buf, d]);
    for (let f; (f = unframe(buf)); ) {
      buf = buf.subarray(f.length);
      if (f.op === 8) return end();
      if (f.op !== 1) continue;
      let ask;
      try {
        ask = JSON.parse(f.text);
      } catch {
        return end();
      }
      clearInterval(timer);
      const send = (v) => socket.write(frame(JSON.stringify(v)));
      if (ask.op === "quotes" && Array.isArray(ask.symbols)) {
        timer = setInterval(() => ask.symbols.slice(0, 200).map(quote).filter(Boolean).forEach((q) => send({ type: "quote", ...q })), 1000);
      } else if (ask.op === "bars") {
        const i = NAMES.indexOf(String(ask.symbol).replace(/^DEMO:/, ""));
        const secs = interval(ask.interval);
        if (i < 0 || !secs) return end();
        timer = setInterval(() => {
          const now = Date.now() / 1000;
          send({ type: "bar", symbol: ask.symbol, interval: ask.interval, ...bar(i, Math.floor(now / secs) * secs, secs, now) });
        }, 1000);
      }
    }
  });
}

createServer(serve).on("upgrade", stream).listen(PORT, "127.0.0.1", () => console.log(`Widgets example on http://localhost:${PORT}`));
createServer(serve).listen(PORT + 1, "127.0.0.1");
