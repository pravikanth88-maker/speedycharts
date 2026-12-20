// Build the speedycharts-wasm crate and generate JS bindings into packages/chart/src/wasm.
// Usage: node scripts/build-wasm.mjs [--dev]
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

// `cargo install` puts tools in $CARGO_HOME/bin, which is not always on PATH.
function tool(name) {
  const exe = process.platform === "win32" ? `${name}.exe` : name;
  const cargoHome = process.env.CARGO_HOME || join(homedir(), ".cargo");
  const candidate = join(cargoHome, "bin", exe);
  return existsSync(candidate) ? candidate : name;
}

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const dev = process.argv.includes("--dev");
const profile = dev ? "dev" : "release-wasm";
const profileDir = dev ? "debug" : "release-wasm";

const run = (cmd, args) => execFileSync(cmd, args, { cwd: root, stdio: "inherit" });

run("cargo", [
  "build",
  "-p",
  "speedycharts-wasm",
  "--target",
  "wasm32-unknown-unknown",
  "--profile",
  profile,
]);

const wasm = join(root, "target", "wasm32-unknown-unknown", profileDir, "speedycharts_wasm.wasm");
const out = join(root, "packages", "chart", "src", "wasm");
mkdirSync(out, { recursive: true });
run(tool("wasm-bindgen"), ["--target", "web", "--out-dir", out, ...(dev ? ["--debug", "--keep-debug"] : []), wasm]);
if (!dev) {
  const opt = tool("wasm-opt");
  const outWasm = join(out, "speedycharts_wasm_bg.wasm");
  try {
    run(opt, ["-Oz", "--enable-bulk-memory", "--enable-nontrapping-float-to-int", outWasm, "-o", outWasm]);
    console.log("wasm-opt -Oz applied");
  } catch {
    console.log("wasm-opt not found; skipping post-optimisation (install binaryen for smaller output)");
  }
}
console.log(`speedycharts-wasm (${profile}) -> ${out}`);
