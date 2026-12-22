// Fails when the web widgets grow past their budgets (docs/WIDGETS.md).
// Run after `pnpm build:wasm` and `pnpm build:packages`.
import { readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { brotliCompressSync, constants, gzipSync } from "node:zlib";

const dist = join(dirname(fileURLToPath(import.meta.url)), "..", "packages", "widgets", "dist");
const files = readdirSync(dist).filter((f) => statSync(join(dist, f)).isFile());
const read = (f) => readFileSync(join(dist, f));
const gzip = (list) => list.reduce((sum, f) => sum + gzipSync(read(f)).length, 0) / 1024;

/** A script and everything it imports at once (not what it may fetch later). */
function eager(file, seen = new Set()) {
  if (seen.has(file)) return seen;
  seen.add(file);
  for (const m of read(file).toString("utf8").matchAll(/(?:\bfrom|\bimport)\s*"\.\/([^"]+)"/g)) eager(m[1], seen);
  return seen;
}

const light = [...eager("widgets.js")];
const js = files.filter((f) => f.endsWith(".js"));
const wasm = files.find((f) => /^speedycharts_wasm_bg.*\.wasm$/.test(f));
if (!wasm) throw new Error("no chart engine in packages/widgets/dist");
const wasmBytes = read(wasm);

const rows = [
  ["light widgets, gzip", gzip(light), 15],
  ["all scripts, gzip", gzip(js), 120],
];
// A debug engine is about a hundred times larger: nothing to measure.
if (wasmBytes.length < 20 * 2 ** 20) {
  rows.push(["chart engine, Brotli", brotliCompressSync(wasmBytes, { params: { [constants.BROTLI_PARAM_QUALITY]: 9 } }).length / 1024, 1500]);
} else {
  console.log("The engine is a debug build; its size was not checked.");
}

let over = light.some((f) => /wasm|worker/.test(f));
if (over) console.error("The light widgets load the chart engine.");
for (const [what, kb, max] of rows) {
  const bad = kb > max;
  over ||= bad;
  console.log(`${bad ? "OVER " : "ok   "} ${what}: ${kb.toFixed(1)} KB of ${max} KB`);
}
process.exit(over ? 1 : 0);
