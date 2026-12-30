// Put the website together in dist/site: the pages of site/, the widgets they show, and the
// pictures of the docs. Needs `pnpm build:packages` first. With --serve, also show it locally.
import { cpSync, existsSync, readFileSync, readdirSync, rmSync } from "node:fs";
import { createServer } from "node:http";
import { dirname, extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const out = join(root, "dist", "site");
const widgets = join(root, "packages", "widgets", "dist");
if (!existsSync(join(widgets, "widgets.js"))) throw new Error("build the widgets first: pnpm build:packages");

rmSync(out, { recursive: true, force: true });
cpSync(join(root, "site"), out, { recursive: true });
cpSync(widgets, join(out, "widgets"), { recursive: true, filter: (f) => f !== join(widgets, "types") });
cpSync(join(root, "docs", "images"), join(out, "images"), { recursive: true });
cpSync(join(root, "packages", "app", "public", "favicon.svg"), join(out, "favicon.svg"));

// Every file and section a page links to must be there.
for (const page of readdirSync(out).filter((f) => f.endsWith(".html"))) {
  const html = readFileSync(join(out, page), "utf8");
  for (const [, link] of html.matchAll(/\b(?:href|src)="([^"]+)"/g)) {
    if (/^https?:/.test(link)) continue;
    const [file, id] = link.split("#");
    if (file && !existsSync(join(out, file))) throw new Error(`${page} links to ${link}, which is missing`);
    if (id && !file && !html.includes(`id="${id}"`)) throw new Error(`${page} links to ${link}, which is missing`);
  }
}
console.log("Built dist/site.");

if (process.argv.includes("--serve")) {
  const types = { ".html": "text/html; charset=utf-8", ".css": "text/css", ".js": "text/javascript", ".svg": "image/svg+xml", ".png": "image/png", ".wasm": "application/wasm", ".xml": "application/xml" };
  const base = "/speedycharts/"; // as on GitHub Pages, so that a link to the wrong root shows up here
  createServer((req, res) => {
    const path = decodeURIComponent(new URL(req.url, "http://localhost").pathname);
    const file = normalize(join(out, path.slice(base.length) || "index.html"));
    if (path === "/") return res.writeHead(302, { location: base }).end();
    if (!path.startsWith(base) || !file.startsWith(out) || !types[extname(file)] || !existsSync(file)) return res.writeHead(404).end("Not found");
    res.writeHead(200, { "content-type": types[extname(file)], "cache-control": "no-store" }).end(readFileSync(file));
  }).listen(5180, "127.0.0.1", () => console.log("http://localhost:5180/speedycharts/"));
}
