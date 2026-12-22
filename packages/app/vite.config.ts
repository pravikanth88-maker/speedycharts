import react from "@vitejs/plugin-react";
import { execFile } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig, type Plugin } from "vite";

const repoRoot = join(dirname(fileURLToPath(import.meta.url)), "..", "..");

/** Dev-only endpoint the ?bench=1 page posts its results to; writes bench/results/*.json. */
function benchResults(): Plugin {
  return {
    name: "speedycharts-bench-results",
    apply: "serve",
    configureServer(server) {
      server.middlewares.use("/__bench", (req, res) => {
        if (req.method !== "POST") {
          res.statusCode = 405;
          res.end();
          return;
        }
        let body = "";
        req.on("data", (c: Buffer) => (body += c.toString("utf8")));
        req.on("end", () => {
          try {
            JSON.parse(body); // only valid JSON is written
            const dir = join(repoRoot, "bench", "results");
            mkdirSync(dir, { recursive: true });
            const file = join(dir, `m0-${new Date().toISOString().replace(/[:.]/g, "-")}.json`);
            writeFileSync(file, body);
            res.setHeader("content-type", "application/json");
            res.end(JSON.stringify({ file: relative(repoRoot, file).replaceAll("\\", "/") }));
          } catch {
            res.statusCode = 400;
            res.end();
          }
        });
      });
    },
  };
}

// Cross-origin isolation enables SharedArrayBuffer, used for the shared input block.
// Without these headers the chart still works, falling back to per-frame input messages.
const isolation = {
  "Cross-Origin-Opener-Policy": "same-origin",
  "Cross-Origin-Embedder-Policy": "require-corp",
};

/**
 * Dev-only: serves local bar files from <repo>/data/bars (git-ignored, never committed)
 * at /__data/bars/*. See docs: data files are { symbol, exchange, interval, time[], open[], ... }.
 */
function localData(): Plugin {
  const dir = join(repoRoot, "data", "bars");
  return {
    name: "speedycharts-local-data",
    apply: "serve",
    configureServer(server) {
      server.middlewares.use("/__data/bars", (req, res) => {
        const name = decodeURIComponent((req.url ?? "/").split("?")[0] ?? "/").replace(/^\/+/, "");
        // Plain file names only: no paths, no traversal.
        if (!/^[A-Za-z0-9_.&-]+\.json$/.test(name)) {
          res.statusCode = 400;
          res.end();
          return;
        }
        const file = join(dir, name);
        if (!existsSync(file)) {
          res.statusCode = 404;
          res.end();
          return;
        }
        res.setHeader("content-type", "application/json");
        res.end(readFileSync(file));
      });
    },
  };
}

/**
 * Dev-only: the local store (SPEEDYCHARTS_STORE, else <repo>/data/store, git-ignored) through the
 * speedycharts-store CLI, as the desktop app reads it: /__store/list (JSON) and
 * /__store/load?source=&instrument=&timeframe= (the desktop app's binary bars).
 * Needs `cargo build --release -p speedycharts-store`; without it the routes 404.
 */
function localStore(): Plugin {
  const exe = process.platform === "win32" ? ".exe" : "";
  const bin = ["release", "debug"].map((p) => join(repoRoot, "target", p, `speedycharts-store${exe}`)).find(existsSync);
  const store = process.env.SPEEDYCHARTS_STORE || join(repoRoot, "data", "store");
  const run = (args: string[], done: (err: Error | null, out: Buffer) => void) =>
    execFile(bin!, ["--store", store, ...args], { encoding: "buffer", maxBuffer: 2 ** 31 - 1, windowsHide: true }, (err, out) =>
      done(err, out as Buffer),
    );
  return {
    name: "speedycharts-local-store",
    apply: "serve",
    configureServer(server) {
      server.middlewares.use("/__store", (req, res) => {
        const url = new URL(req.url ?? "/", "http://x");
        const fail = (code: number, msg = "") => {
          res.statusCode = code;
          res.end(msg);
        };
        if (!bin || !existsSync(store)) return fail(404);
        const reply = (type: string) => (err: Error | null, out: Buffer) => {
          if (err) return fail(500, String(err.message));
          res.setHeader("content-type", type);
          res.end(out);
        };
        if (url.pathname === "/list") return run(["list", "--json"], reply("application/json"));
        if (url.pathname === "/load") {
          const q = ["source", "instrument", "timeframe"].map((k) => url.searchParams.get(k) ?? "");
          // Names only: the CLI maps them to folders itself and refuses traversal.
          if (q.some((v) => !v || v.length > 64 || /[\\/]|\.\./.test(v))) return fail(400);
          return run(["dump", ...q], reply("application/octet-stream"));
        }
        fail(404);
      });
    },
  };
}

export default defineConfig({
  plugins: [react(), benchResults(), localData(), localStore()],
  server: { port: 5173, strictPort: true, headers: isolation },
  preview: { port: 4173, strictPort: true, headers: isolation },
  worker: { format: "es" },
  optimizeDeps: { exclude: ["@speedycharts/chart"] },
  build: { target: "es2022" },
  // Tauri expects a fixed port in dev and serves the built files from dist/.
  clearScreen: false,
});
