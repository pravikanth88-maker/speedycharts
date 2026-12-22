// Builds the share viewer into one HTML file, public/viewer.html: the app puts a package
// in it when someone shares an analysis (src/package.ts).
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { gzipSync } from "node:zlib";
import { defineConfig, type Plugin } from "vite";

const root = dirname(fileURLToPath(import.meta.url));

/** The viewer runs the engine on the page itself, so the worker (and a second copy of the engine) stays out. */
function noWorker(): Plugin {
  const make = /new Worker\(new URL\("\.\/worker\.ts", import\.meta\.url\), \{[^}]*\}\)/g;
  return {
    name: "speedycharts-no-worker",
    enforce: "pre",
    transform(code, id) {
      if (!/packages[\\/]chart[\\/]src[\\/]index\.ts$/.test(id)) return null;
      if (code.match(make)?.length !== 2) throw new Error("packages/chart/src/index.ts creates its worker differently now: update vite.viewer.config.ts");
      return { code: code.replace(make, "(undefined as unknown as Worker)"), map: null };
    },
  };
}

function singleFile(): Plugin {
  return {
    name: "speedycharts-single-file",
    enforce: "post",
    // After Vite's own last touches: the styles and the preload placeholders.
    generateBundle: { order: "post", handler(_, bundle) {
      let js = "";
      let css = "";
      for (const f of Object.values(bundle)) {
        if (f.type === "chunk") {
          if (js) throw new Error("the viewer must build into one script");
          js = f.code;
        } else if (f.fileName.endsWith(".css")) css += String(f.source);
        else throw new Error(`the viewer left a separate file: ${f.fileName}`);
      }
      // The engine makes the script megabytes long, so it is carried gzipped.
      const packed = gzipSync(js, { level: 9 }).toString("base64");
      const loader =
        'const t=document.getElementById("viewer").textContent,b=Uint8Array.from(atob(t),c=>c.charCodeAt(0));' +
        'const u=URL.createObjectURL(new Blob([await new Response(new Blob([b]).stream().pipeThrough(new DecompressionStream("gzip"))).arrayBuffer()],{type:"text/javascript"}));' +
        "await import(u);URL.revokeObjectURL(u);";
      const html = `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'unsafe-inline' 'wasm-unsafe-eval' blob:; style-src 'unsafe-inline'; img-src data: blob:; connect-src data: blob:">
<title>Shared chart</title>
<style>${css}</style>
</head>
<body>
<!--speedycharts-package-->
<script type="application/octet-stream" id="viewer">${packed}</script>
<script type="module">${loader}</script>
</body>
</html>
`;
      mkdirSync(join(root, "public"), { recursive: true });
      writeFileSync(join(root, "public", "viewer.html"), html);
      if (!css || js.includes("__VITE_PRELOAD__")) throw new Error("Vite had not finished the viewer when it was packed");
      for (const name of Object.keys(bundle)) delete bundle[name];
    } },
  };
}

export default defineConfig({
  root,
  publicDir: false,
  plugins: [noWorker(), singleFile()],
  build: {
    write: true,
    outDir: "node_modules/.viewer",
    assetsInlineLimit: Number.MAX_SAFE_INTEGER,
    cssCodeSplit: false,
    modulePreload: false,
    target: "es2022",
    rollupOptions: { input: join(root, "src", "viewer", "main.ts"), output: { codeSplitting: false } },
  },
});
