// Write latest.json, which the desktop app reads to find a new version, from the signed
// installers in a folder.
// Usage: node scripts/update-manifest.mjs <folder> <version> <download address>
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const [folder, version, base] = process.argv.slice(2);
if (!folder || !version || !base) throw new Error("usage: update-manifest.mjs <folder> <version> <download address>");

/** The installer each platform updates with. */
const PLATFORMS = [
  ["windows-x86_64", /\.msi\.sig$/],
  ["linux-x86_64", /\.AppImage\.sig$/],
  ["darwin-aarch64", /aarch64.*\.app\.tar\.gz\.sig$/],
  ["darwin-x86_64", /x64.*\.app\.tar\.gz\.sig$/],
];

const files = readdirSync(folder);
const platforms = {};
for (const [platform, pattern] of PLATFORMS) {
  const sig = files.find((f) => pattern.test(f));
  if (!sig) continue;
  platforms[platform] = {
    signature: readFileSync(join(folder, sig), "utf8").trim(),
    url: `${base}/${encodeURIComponent(sig.slice(0, -4))}`,
  };
}
if (!Object.keys(platforms).length) throw new Error(`no signed installers in ${folder}`);
writeFileSync(join(folder, "latest.json"), JSON.stringify({ version, pub_date: new Date().toISOString(), platforms }, null, 2));
console.log(`latest.json: ${Object.keys(platforms).join(", ")}`);
