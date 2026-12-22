// Cross-origin isolated, like the app: precise timers, and input through shared memory.
const headers = { "Cross-Origin-Opener-Policy": "same-origin", "Cross-Origin-Embedder-Policy": "require-corp" };

export default {
  worker: { format: "es" },
  build: { target: "es2022", chunkSizeWarningLimit: 2000 },
  preview: { headers },
  server: { headers },
};
