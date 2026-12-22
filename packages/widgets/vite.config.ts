import { defineConfig } from "vite";

// One small file for every light widget; the chart, its worker and the engine are separate
// files next to it, fetched only by pages that show an <fc-chart>.
const names = { chunkFileNames: "[name]-[hash].js", assetFileNames: "[name]-[hash][extname]" };

export default defineConfig({
  base: "./",
  publicDir: false,
  // The same names for the worker, so both use one copy of the engine.
  worker: { format: "es", rollupOptions: { output: { ...names, entryFileNames: "[name]-[hash].js" } } },
  build: {
    target: "es2022",
    modulePreload: false,
    assetsInlineLimit: 0,
    rollupOptions: {
      input: "src/index.ts",
      preserveEntrySignatures: "strict",
      output: { ...names, entryFileNames: "widgets.js" },
    },
  },
});
