// Pack the MCP server for a release: one archive with the program, its guide and the licences.
// Usage: node scripts/package-mcp.mjs <windows-x64|linux-x64|macos-aarch64|macos-x64> <out folder> [cargo target]
// Needs `cargo build -p speedycharts-mcp --release` first, with the same --target if one is given.
import { execFileSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const [platform, outArg, target = ""] = process.argv.slice(2);
if (!/^(windows-x64|linux-x64|macos-aarch64|macos-x64)$/.test(platform ?? "") || !outArg) throw new Error("usage: package-mcp.mjs <platform> <out folder> [cargo target]");

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const windows = platform.startsWith("windows");
const program = `speedycharts-mcp${windows ? ".exe" : ""}`;
const built = join(root, "target", target, "release", program);
if (!existsSync(built)) throw new Error(`${built} is missing: build it first`);

const { version } = JSON.parse(readFileSync(join(root, "apps", "desktop", "src-tauri", "tauri.conf.json"), "utf8"));
// An old build must not go out under a new name. Only a build for this computer can be asked.
const here = `${{ win32: "windows", linux: "linux", darwin: "macos" }[process.platform]}-${process.arch === "arm64" ? "aarch64" : process.arch}`;
if (platform === here) {
  const says = execFileSync(built, ["--version"], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).trim();
  if (says !== `speedycharts-mcp ${version}`) throw new Error(`${built} is "${says}", not version ${version}: build it again`);
}
const name = `speedycharts-mcp-${version}-${platform}`;
const out = resolve(outArg);
const temp = mkdtempSync(join(tmpdir(), "speedycharts-mcp-"));
try {
  const folder = join(temp, name);
  mkdirSync(folder);
  mkdirSync(out, { recursive: true });
  cpSync(built, join(folder, program));
  cpSync(join(root, "docs", "MCP.md"), join(folder, "MCP.md"));
  for (const f of ["LICENSE-MIT", "LICENSE-APACHE", "THIRD_PARTY_NOTICES.md"]) cpSync(join(root, f), join(folder, f));
  const archive = join(out, name + (windows ? ".zip" : ".tar.gz"));
  // Windows' own tar writes zip files; another one may come first in the PATH.
  if (windows) execFileSync(join(process.env.SystemRoot, "System32", "tar.exe"), ["-a", "-c", "-f", archive, name], { cwd: temp, stdio: "inherit" });
  else execFileSync("tar", ["-czf", archive, name], { cwd: temp, stdio: "inherit" });
  console.log(archive);
} finally {
  rmSync(temp, { recursive: true, force: true });
}
