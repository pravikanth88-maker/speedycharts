// Build the WASM crates and generate JS bindings into packages/chart/src/wasm.
// Usage: node scripts/build-wasm.mjs [--dev]
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const cargoHome = process.env.CARGO_HOME || join(homedir(), ".cargo");

// `cargo install` puts tools in $CARGO_HOME/bin, which is not always on PATH.
function tool(name) {
  const exe = process.platform === "win32" ? `${name}.exe` : name;
  const candidate = join(cargoHome, "bin", exe);
  return existsSync(candidate) ? candidate : name;
}

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const dev = process.argv.includes("--dev");
const profile = dev ? "dev" : "release-wasm";
const profileDir = dev ? "debug" : "release-wasm";

const env = { ...process.env };
if (!dev) {
  // Error messages name source files by their full path, and so the user who built them.
  // Of several prefixes that fit, rustc takes the last.
  const short = [[homedir(), "home"], [cargoHome, "cargo"], [root, "speedycharts"]];
  const given = env.CARGO_ENCODED_RUSTFLAGS?.split("\x1f") ?? env.RUSTFLAGS?.split(" ") ?? [];
  env.CARGO_ENCODED_RUSTFLAGS = [...given.filter(Boolean), ...short.map(([from, to]) => `--remap-path-prefix=${from}=${to}`)].join("\x1f");
}
const run = (cmd, args) => execFileSync(cmd, args, { cwd: root, stdio: "inherit", env });

// The engine, the other chart types, and the optional 3D surface viewer (each loaded on demand).
const crates = ["speedycharts-wasm", "speedycharts-plot-wasm", "speedycharts-surface3d-wasm"];
run("cargo", ["build", ...crates.flatMap((c) => ["-p", c]), "--target", "wasm32-unknown-unknown", "--profile", profile]);

const out = join(root, "packages", "chart", "src", "wasm");
mkdirSync(out, { recursive: true });
for (const name of crates.map((c) => c.replaceAll("-", "_"))) {
  const wasm = join(root, "target", "wasm32-unknown-unknown", profileDir, `${name}.wasm`);
  run(tool("wasm-bindgen"), ["--target", "web", "--out-dir", out, ...(dev ? ["--debug", "--keep-debug"] : []), wasm]);
  if (dev) continue;
  const outWasm = join(out, `${name}_bg.wasm`);
  try {
    run(tool("wasm-opt"), ["-Oz", "--enable-bulk-memory", "--enable-nontrapping-float-to-int", outWasm, "-o", outWasm]);
    console.log("wasm-opt -Oz applied");
  } catch {
    console.log("wasm-opt not found; skipping post-optimisation (install binaryen for smaller output)");
  }
  const text = readFileSync(outWasm, "latin1").replaceAll("\\", "/").toLowerCase();
  if (text.includes(homedir().replaceAll("\\", "/").toLowerCase())) throw new Error(`${name} names the home folder of whoever built it`);
}
console.log(`${crates.join(", ")} (${profile}) -> ${out}`);
