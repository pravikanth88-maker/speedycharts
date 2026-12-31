// Put the website together in dist/site: the pages of site/, the widgets they show, the
// pictures of the docs, and an example of every chart type drawn by the engine itself. Needs `pnpm build:packages` first. With --serve, also show it locally.
import { cpSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { dirname, extname, join, normalize } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const out = join(root, "dist", "site");
const widgets = join(root, "packages", "widgets", "dist");
if (!existsSync(join(widgets, "widgets.js"))) throw new Error("build the widgets first: pnpm build:packages");

rmSync(out, { recursive: true, force: true });
cpSync(join(root, "site"), out, { recursive: true });
cpSync(widgets, join(out, "widgets"), { recursive: true, filter: (f) => f !== join(widgets, "types") });
cpSync(join(root, "docs", "images"), join(out, "images"), { recursive: true });
cpSync(join(root, "packages", "app", "public", "favicon.svg"), join(out, "favicon.svg"));

const plotWasm = join(root, "packages", "chart", "dist", "wasm");
const plots = await import(pathToFileURL(join(plotWasm, "speedycharts_plot_wasm.js")).href);
plots.initSync({ module: readFileSync(join(plotWasm, "speedycharts_plot_wasm_bg.wasm")) });
const types = JSON.parse(plots.plotTypes());
mkdirSync(join(out, "charts"));
for (const t of types) {
  for (const theme of ["light", "dark"]) {
    const svg = plots.plotSvg(JSON.stringify({ ...t.example, title: "", theme, width: 480, height: 320 }));
    if (!svg.startsWith("<svg")) throw new Error(`${t.id}: ${svg}`);
    writeFileSync(join(out, "charts", `${t.id}-${theme}.svg`), svg);
  }
}
const escape = (s) => s.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll('"', "&quot;");
const figure = (t, about) => `          <figure id="${t.id}">
            <picture><source srcset="charts/${t.id}-dark.svg" media="(prefers-color-scheme: dark)" /><img src="charts/${t.id}-light.svg" width="480" height="320" loading="lazy" alt="${escape(`${t.name} chart`)}" /></picture>
            <figcaption>${about ? `<b>${escape(t.name)}.</b> ${escape(t.about)}` : `<b>${escape(t.name)}</b>`}</figcaption>
          </figure>`;
const groups = [...new Set(types.map((t) => t.group))];
const idOf = (group) => `group-${group.toLowerCase().replaceAll(" ", "-")}`;
const PICKS = ["sankey", "efficient_frontier", "surface", "seasonality", "ridgeline", "treemap", "point_figure", "monte_carlo"];
const parts = {
  picks: PICKS.map((id) => figure(types.find((t) => t.id === id), false)).join("\n"),
  groups: groups.map((g) => `        <a href="#${idOf(g)}">${escape(g)}</a>`).join("\n"),
  types: groups
    .map((g) => `      <section id="${idOf(g)}">\n        <h2>${escape(g)}</h2>\n        <div class="types">\n${types.filter((t) => t.group === g).map((t) => figure(t, true)).join("\n")}\n        </div>\n      </section>`)
    .join("\n\n"),
};
for (const page of ["index.html", "charts.html"]) {
  const html = readFileSync(join(out, page), "utf8").replace(/^<!-- (\w+) -->$/gm, (all, part) => parts[part] ?? all);
  for (const [, n] of html.matchAll(/\b(\d+) (?:more |open-source )?chart types/g)) {
    if (Number(n) !== types.length) throw new Error(`${page} says ${n} chart types, but there are ${types.length}`);
  }
  writeFileSync(join(out, page), html);
}

// Every file and section a page links to must be there.
for (const page of readdirSync(out).filter((f) => f.endsWith(".html"))) {
  const html = readFileSync(join(out, page), "utf8");
  for (const [, link] of html.matchAll(/\b(?:href|src|srcset)="([^"]+)"/g)) {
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
