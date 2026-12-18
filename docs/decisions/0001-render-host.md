# 0001: Render host: worker first, main thread kept

- **Status:** Accepted, provisionally. Frame-pacing numbers are still to be recorded (see "Open").
- **Date:** 2026-12-18
- **Milestone:** M0

## Context

The engine (Rust → WASM, `wgpu`) can run in two places:

1. **WorkerHost**: in a dedicated Web Worker, drawing into an `OffscreenCanvas`. Main-thread work (React renders, layout, garbage collection, other widgets) cannot delay chart frames.
2. **MainThreadHost**: on the page's main thread, drawing into an `HTMLCanvasElement`. This is simpler, and is what most chart libraries do.

ChartGPU shipped a worker mode and later removed it without a public reason. So M0 had to show the worker path works in our targets before we build on it: WebView2 (Tauri on Windows), Chromium, and both GPU backends (WebGPU and the WebGL2 fallback).

## What M0 built

- `speedycharts-render`: a `wgpu` 31 renderer that draws a test scene (a triangle that follows the pointer and can spin). It reports backend, adapter and surface format, and records GPU device loss.
- `speedycharts-engine`: owns input state and decides per frame whether to draw. It draws only when something changed, or every frame in "continuous" mode for measuring.
- `speedycharts-wasm`: wasm-bindgen exports `createEngineOffscreen(OffscreenCanvas)` and `createEngineCanvas(HTMLCanvasElement)`. Backend `auto` probes for a WebGPU adapter *without* a surface first, because a canvas that has handed out a `webgpu` context can never give a `webgl2` one. On failure it creates the surface for WebGL2.
- `@speedycharts/chart`: both hosts in TypeScript, sharing one frame loop (`loop.ts`). The main thread writes pointer, buttons, size and DPR into a 48-byte `SharedArrayBuffer` control block, guarded by a seqlock. The host reads it once per frame. Without cross-origin isolation, input falls back to one coalesced message per frame.
- `@speedycharts/app`: a debug overlay. It shows backend, adapter, FPS, frame interval p50/p99, engine CPU time, dropped frames, input→frame latency, rendered/idle frame counts and a p99 history line. It also has a main-thread jank switch (200 ms block every second).
- A bench page (`?bench=1`, or `SPEEDYCHARTS_BENCH=1` for the desktop app). It runs all eight host × backend × jank cases on a million-bar series with synthetic pointer, wheel and keyboard input (zooming between single candles and the whole series), and saves JSON to `bench/results/`.

## Where the Host boundary sits

The architecture sketched a Rust `Host` trait. As built, the boundary is one level up. The TypeScript host owns the frame clock and input, and calls a passive engine (`setInput`, `frame(now)`). The only host-specific Rust is the choice of canvas type for the surface. That keeps the engine free of `web_sys` timing and messaging code, and lets one frame loop serve both hosts. A Rust-side trait is added only if a native-window host needs it.

## Findings so far

Checked in the Claude desktop app's Chromium-based browser pane, Windows 11, Intel integrated GPU (the bench run covers input on every combination):

| Host | Backend | Starts | Draws | Pointer input |
|---|---|---|---|---|
| Worker | WebGPU | yes | yes | yes, via shared memory |
| Worker | WebGL2 (ANGLE) | yes | yes | not yet checked |
| Main thread | WebGPU | yes | yes | not yet checked |
| Main thread | WebGL2 (ANGLE) | yes | yes | not yet checked |

- `crossOriginIsolated` is true under the Vite dev server (COOP/COEP headers), so the shared-memory input path is active. The Tauri config sets the same headers for bundled builds.
- Render-on-demand works: with spin off and the pointer still, the loop runs idle frames with no GPU work.
- WebGPU hides the adapter name from pages (an empty string), so the overlay says "hidden by browser". WebGL2 reports the ANGLE renderer string.
- Rust workspace builds natively and for `wasm32-unknown-unknown`; clippy clean; desktop shell builds with Tauri 2.12.

## Decision

**WorkerHost is the default. MainThreadHost stays working and selectable at startup.** No platform we target blocked the worker path. Keeping both costs one small file of TypeScript and lets us switch without a redesign if a WebView regression appears.

## Open (to close before M0 is done)

- [ ] Record bench numbers from the desktop window (`SPEEDYCHARTS_BENCH=1`), with the window in front for the whole run. In particular: worker vs main thread frame-interval p99 and dropped frames **with main-thread jank on**. The worker should show no drops caused by the 200 ms main-thread blocks; the main thread will. If the worker shows no advantage, revisit this decision.
- [ ] Resize and DPR changes (drag between monitors), GPU device loss (`chrome://gpucrash` or a driver reset), and two app windows open at once.
- [ ] Run the same bench in Chrome and Edge (and on macOS/WebKit when available, where WebGPU-in-worker support differs).
- [ ] The release WASM is ~3.8 MB before `wasm-opt`. Add `wasm-opt -Oz` and check size against the performance budget in ARCHITECTURE.md section 13.

## Consequences

- All engine APIs must be callable from a worker: no DOM access in Rust, and input arrives as plain values.
- Discrete events (clicks, keys, wheel) will travel as messages alongside the control block (M1), so none are lost between frames.
- Anything that needs the DOM, such as text input, menus and accessibility, stays in React on the main thread and talks to the engine through the host.
