// Build the npm packages (chart, react, widgets) into their dist folders.
// Needs the WASM engine first: `pnpm build:wasm` (or `pnpm build:wasm:dev` to try things out).
//
// `chart` and `react` are plain ES modules, one file per source file, so the app that uses
// them bundles the worker and the engine itself. `widgets` is bundled, for a <script> tag.
import { execFileSync } from "node:child_process";
import { cpSync, existsSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const pkg = (name) => join(root, "packages", name);
const wasm = join(pkg("chart"), "src", "wasm");
if (!existsSync(join(wasm, "speedycharts_wasm_bg.wasm"))) throw new Error("build the engine first: pnpm build:wasm");

/** Run a package's own copy of a tool. */
function run(name, tool, args) {
  const bin = { tsc: "typescript", vite: "vite" }[tool];
  const dir = join(pkg(name), "node_modules", bin);
  const { bin: bins } = JSON.parse(readFileSync(join(dir, "package.json"), "utf8"));
  execFileSync(process.execPath, [join(dir, typeof bins === "string" ? bins : bins[tool]), ...args], { cwd: pkg(name), stdio: "inherit" });
}

/** Browsers need the extension in `from "./flow"`; the sources leave it out. */
function addExtensions(dir) {
  for (const f of readdirSync(dir)) {
    if (!/\.(js|d\.ts)$/.test(f)) continue;
    const path = join(dir, f);
    const text = readFileSync(path, "utf8")
      .replace(/(\bfrom\s*|\bimport\s*\(?\s*)"(\.\/[^"]+?)"/g, (all, lead, to) => (/\.(js|wasm)$/.test(to) ? all : `${lead}"${to}.js"`))
      .replaceAll('"./worker.ts"', '"./worker.js"');
    writeFileSync(path, text);
  }
}

for (const name of ["chart", "react", "widgets", "grid"]) rmSync(join(pkg(name), "dist"), { recursive: true, force: true });

for (const name of ["chart", "react", "grid"]) {
  run(name, "tsc", ["-p", "tsconfig.build.json"]);
  const dist = join(pkg(name), "dist");
  if (name === "chart") cpSync(wasm, join(dist, "wasm"), { recursive: true, filter: (f) => !f.endsWith(".gitignore") });
  addExtensions(dist);
}
run("widgets", "vite", ["build", "--logLevel", "warn"]);
run("widgets", "tsc", ["-p", ".", "--emitDeclarationOnly", "--declaration", "--rootDir", "..", "--outDir", "dist/types"]);
for (const name of ["chart", "react", "widgets", "grid"]) {
  for (const f of ["LICENSE-MIT", "LICENSE-APACHE"]) cpSync(join(root, f), join(pkg(name), "dist", f));
}
console.log("Built packages/chart, packages/react and packages/widgets.");
