use speedycharts_engine::{
    Align, ChartType, Engine, FeedKind, FrameOutcome, Gpu, InputState, Interval, Mark, MarkKind,
    PriceLine, Renderer, ScaleMode, SeriesInfo, Session, Theme, Tick, VolumeMode,
};
use speedycharts_model::{Bars, synthetic};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(start)]
pub fn start() {
    // Kept in release builds: without the hook a panic is an opaque
    // "unreachable" trap, and warnings (GPU fallbacks, device loss) are how a
    // user's bug report says what happened. Release logs warnings and errors only.
    console_error_panic_hook::set_once();
    let level = if cfg!(debug_assertions) {
        log::Level::Info
    } else {
        log::Level::Warn
    };
    let _ = console_log::init_with_level(level);
}

/// Which GPU API to use. `auto` tries WebGPU and falls back to WebGL2.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum BackendChoice {
    Auto,
    WebGpu,
    WebGl2,
}

impl BackendChoice {
    fn parse(s: &str) -> Result<Self, JsValue> {
        match s {
            "auto" | "" => Ok(Self::Auto),
            "webgpu" => Ok(Self::WebGpu),
            "webgl2" => Ok(Self::WebGl2),
            other => Err(JsValue::from_str(&format!(
                "unknown backend '{other}' (use auto, webgpu or webgl2)"
            ))),
        }
    }
}

/// Where the engine draws. Cloning a canvas handle clones the JS reference, not the canvas.
#[derive(Clone)]
enum Target {
    Offscreen(web_sys::OffscreenCanvas),
    Canvas(web_sys::HtmlCanvasElement),
}

impl Target {
    fn surface_target(&self) -> wgpu::SurfaceTarget<'static> {
        match self {
            Target::Offscreen(c) => wgpu::SurfaceTarget::OffscreenCanvas(c.clone()),
            Target::Canvas(c) => wgpu::SurfaceTarget::Canvas(c.clone()),
        }
    }
}

fn webgpu_exposed() -> bool {
    let global = js_sys::global();
    let Ok(nav) = js_sys::Reflect::get(&global, &JsValue::from_str("navigator")) else {
        return false;
    };
    js_sys::Reflect::get(&nav, &JsValue::from_str("gpu"))
        .map(|g| !g.is_undefined() && !g.is_null())
        .unwrap_or(false)
}

fn instance_for(backends: wgpu::Backends) -> wgpu::Instance {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = backends;
    wgpu::Instance::new(desc)
}

fn err(e: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&e.to_string())
}

thread_local! {
    /// The WebGPU device of every chart on this thread, and the instance it came from.
    static GPU: std::cell::RefCell<Option<(wgpu::Instance, Gpu)>> =
        const { std::cell::RefCell::new(None) };
}

async fn create(target: Target, backend: &str) -> Result<ChartEngine, JsValue> {
    let choice = BackendChoice::parse(backend)?;

    let shared = GPU
        .with_borrow(|g| g.clone())
        .filter(|(_, gpu)| choice != BackendChoice::WebGl2 && !gpu.is_lost());
    if let Some((instance, gpu)) = shared {
        let surface = instance
            .create_surface(target.surface_target())
            .map_err(err)?;
        let renderer = Renderer::with_gpu(&gpu, surface, 1, 1).map_err(err)?;
        return Ok(ChartEngine {
            engine: Engine::new(renderer),
        });
    }

    // A canvas can only ever hand out one kind of context. Probe WebGPU *without* a
    // surface first, so a failed probe still leaves the canvas free for WebGL2.
    if choice != BackendChoice::WebGl2 {
        let usable = if webgpu_exposed() {
            let probe = instance_for(wgpu::Backends::BROWSER_WEBGPU);
            probe
                .request_adapter(&wgpu::RequestAdapterOptions::default())
                .await
                .is_ok()
        } else {
            false
        };
        if usable {
            let instance = instance_for(wgpu::Backends::BROWSER_WEBGPU);
            let surface = instance
                .create_surface(target.surface_target())
                .map_err(err)?;
            let gpu = Gpu::request(&instance, &surface).await.map_err(err)?;
            let renderer = Renderer::with_gpu(&gpu, surface, 1, 1).map_err(err)?;
            GPU.set(Some((instance, gpu)));
            return Ok(ChartEngine {
                engine: Engine::new(renderer),
            });
        }
        if choice == BackendChoice::WebGpu {
            return Err(JsValue::from_str(
                "WebGPU was requested but is not available here",
            ));
        }
        log::warn!("WebGPU unavailable; falling back to WebGL2");
    }

    let instance = instance_for(wgpu::Backends::GL);
    let surface = instance
        .create_surface(target.surface_target())
        .map_err(err)?;
    let renderer = Renderer::new(&instance, surface, 1, 1).await.map_err(err)?;
    Ok(ChartEngine {
        engine: Engine::new(renderer),
    })
}

/// Create an engine drawing into an `OffscreenCanvas` (WorkerHost).
#[wasm_bindgen(js_name = createEngineOffscreen)]
pub async fn create_engine_offscreen(
    canvas: web_sys::OffscreenCanvas,
    backend: String,
) -> Result<ChartEngine, JsValue> {
    create(Target::Offscreen(canvas), &backend).await
}

/// Create an engine drawing into a canvas element (MainThreadHost).
#[wasm_bindgen(js_name = createEngineCanvas)]
pub async fn create_engine_canvas(
    canvas: web_sys::HtmlCanvasElement,
    backend: String,
) -> Result<ChartEngine, JsValue> {
    create(Target::Canvas(canvas), &backend).await
}

#[wasm_bindgen]
pub struct ChartEngine {
    engine: Engine,
}

#[wasm_bindgen]
impl ChartEngine {
    /// `{ backend, adapter, driver, surfaceFormat }`
    pub fn info(&self) -> JsValue {
        let i = self.engine.info();
        let o = js_sys::Object::new();
        for (k, v) in [
            ("backend", &i.backend),
            ("adapter", &i.adapter),
            ("driver", &i.driver),
            ("surfaceFormat", &i.surface_format),
        ] {
            let _ = js_sys::Reflect::set(&o, &JsValue::from_str(k), &JsValue::from_str(v));
        }
        o.into()
    }

    #[wasm_bindgen(js_name = setInput)]
    #[allow(clippy::too_many_arguments)]
    pub fn set_input(
        &mut self,
        pointer_x: f32,
        pointer_y: f32,
        pointer_inside: bool,
        buttons: u32,
        css_width: f32,
        css_height: f32,
        device_pixel_ratio: f32,
        wheel_total: f64,
        double_clicks: u32,
        drag_total_x: f64,
        drag_total_y: f64,
        key_pan: i32,
        key_zoom: i32,
        key_home: u32,
        key_end: u32,
        presses: u32,
        press_x: f32,
        press_y: f32,
    ) {
        self.engine.set_input(InputState {
            pointer_x,
            pointer_y,
            pointer_inside,
            buttons,
            css_width,
            css_height,
            device_pixel_ratio,
            wheel_total,
            double_clicks,
            drag_total_x,
            drag_total_y,
            key_pan,
            key_zoom,
            key_home,
            key_end,
            presses,
            press_x,
            press_y,
        });
    }

    /// Chart type: "candles", "hollow", "ohlc", "heikin-ashi", "line", "area" or "baseline".
    #[wasm_bindgen(js_name = setStyle)]
    pub fn set_style(&mut self, style: &str) -> Result<(), JsValue> {
        let t = match style {
            "candles" => ChartType::Candles,
            "hollow" => ChartType::Hollow,
            "ohlc" => ChartType::Ohlc,
            "heikin-ashi" => ChartType::HeikinAshi,
            "line" => ChartType::Line,
            "area" => ChartType::Area,
            "baseline" => ChartType::Baseline,
            other => return Err(JsValue::from_str(&format!("unknown style '{other}'"))),
        };
        self.engine.set_chart_type(t);
        Ok(())
    }

    /// Price scale: "linear", "log", "percent" or "indexed" (the view starts at 100).
    #[wasm_bindgen(js_name = setScale)]
    pub fn set_scale(&mut self, mode: &str) -> Result<(), JsValue> {
        let m = match mode {
            "linear" => ScaleMode::Linear,
            "log" => ScaleMode::Log,
            "percent" => ScaleMode::Percent,
            "indexed" => ScaleMode::Indexed,
            other => return Err(JsValue::from_str(&format!("unknown scale '{other}'"))),
        };
        self.engine.set_scale_mode(m);
        Ok(())
    }

    /// Volume: "overlay", "pane" or "hidden".
    #[wasm_bindgen(js_name = setVolume)]
    pub fn set_volume(&mut self, mode: &str) -> Result<(), JsValue> {
        let m = match mode {
            "overlay" => VolumeMode::Overlay,
            "pane" => VolumeMode::Pane,
            "hidden" => VolumeMode::Hidden,
            other => return Err(JsValue::from_str(&format!("unknown volume mode '{other}'"))),
        };
        self.engine.set_volume_mode(m);
        Ok(())
    }

    /// Show an indicator under the caller's `id` (adds it, or replaces what the id
    /// showed). `kind` is an id from `indicatorCatalog()`. With `on_kind` it is computed
    /// from output `on_output` of that indicator instead of the price.
    #[wasm_bindgen(js_name = setIndicator)]
    #[allow(clippy::too_many_arguments)] // the JavaScript boundary has no structs
    pub fn set_indicator(
        &mut self,
        id: u32,
        kind: &str,
        params: Vec<f64>,
        colors: Vec<String>,
        overlay: Option<bool>,
        on_kind: Option<String>,
        on_params: Option<Vec<f64>>,
        on_output: Option<u32>,
        formula: Option<String>,
        scale: Option<String>,
    ) -> Result<(), JsValue> {
        use speedycharts_engine::{StudyOptions, StudyScale, StudySource};
        let options = StudyOptions {
            overlay,
            on: on_kind.map(|kind| StudySource {
                kind,
                params: on_params.unwrap_or_default(),
                output: on_output.unwrap_or(0) as usize,
            }),
            formula,
            scale: match scale.as_deref() {
                None | Some("price") => StudyScale::Price,
                Some("compare") => StudyScale::Compare,
                Some("own") => StudyScale::Own,
                Some(other) => return Err(JsValue::from_str(&format!("unknown scale '{other}'"))),
            },
        };
        self.engine
            .set_study(id, kind, &params, &colors, &options)
            .map_err(|e| JsValue::from_str(&e))
    }

    /// The bars of another symbol, for the formulas that read it; with `tail`, its newer bars
    /// only, replacing what it had from `time[0]` on.
    #[wasm_bindgen(js_name = setSymbol)]
    #[allow(clippy::too_many_arguments)]
    pub fn set_symbol(
        &mut self,
        name: &str,
        tail: bool,
        time: Vec<f64>,
        open: Vec<f64>,
        high: Vec<f64>,
        low: Vec<f64>,
        close: Vec<f64>,
        volume: Vec<f64>,
    ) -> Result<(), JsValue> {
        let time = time.into_iter().map(|t| t as i64).collect();
        let bars = Bars::new(time, open, high, low, close, volume).map_err(err)?;
        if tail {
            self.engine.update_symbol(name, &bars);
        } else {
            self.engine.set_symbol(name, bars);
        }
        Ok(())
    }

    /// Name candlestick patterns on the chart, as JSON (`PatternConfig`).
    #[wasm_bindgen(js_name = setPatterns)]
    pub fn set_patterns(&mut self, json: &str) -> Result<(), JsValue> {
        self.engine
            .set_patterns(json)
            .map_err(|e| JsValue::from_str(&e))
    }

    #[wasm_bindgen(js_name = removeIndicator)]
    pub fn remove_indicator(&mut self, id: u32) {
        self.engine.remove_study(id);
    }

    /// Mark the last bar as still forming (live data); its indicator values are then
    /// drawn as provisional.
    #[wasm_bindgen(js_name = setLastBarForming)]
    pub fn set_last_bar_forming(&mut self, forming: bool) {
        self.engine.set_last_bar_forming(forming);
    }

    /// The built-in indicators as JSON (see `IndicatorDef` in the TypeScript package).
    /// The drawing tools, as JSON: `{categories: [{id, name}], tools: [{id, name, …}]}`.
    #[wasm_bindgen(js_name = drawingCatalog)]
    pub fn drawing_catalog(&self) -> String {
        speedycharts_engine::drawing_catalog_json()
    }

    #[wasm_bindgen(js_name = indicatorCatalog)]
    pub fn indicator_catalog(&self) -> String {
        crate::catalog::catalog_json()
    }

    /// CSS cursor for the pointer's position, as of the last frame.
    pub fn cursor(&self) -> String {
        self.engine.cursor().to_string()
    }

    /// Theme: "dark" or "light".
    #[wasm_bindgen(js_name = setTheme)]
    pub fn set_theme(&mut self, theme: &str) -> Result<(), JsValue> {
        let t = match theme {
            "dark" => Theme::DARK,
            "light" => Theme::LIGHT,
            other => return Err(JsValue::from_str(&format!("unknown theme '{other}'"))),
        };
        self.engine.set_theme(t);
        Ok(())
    }

    /// Load OHLCV columns. `time` is seconds since the Unix epoch (UTC), strictly increasing.
    #[wasm_bindgen(js_name = setBars)]
    #[allow(clippy::too_many_arguments)]
    pub fn set_bars(
        &mut self,
        symbol: String,
        detail: String,
        utc_offset_secs: f64,
        time: Vec<f64>,
        open: Vec<f64>,
        high: Vec<f64>,
        low: Vec<f64>,
        close: Vec<f64>,
        volume: Vec<f64>,
    ) -> Result<(), JsValue> {
        let time = time.into_iter().map(|t| t as i64).collect();
        let bars = Bars::new(time, open, high, low, close, volume).map_err(err)?;
        self.engine.set_bars(
            bars,
            SeriesInfo {
                symbol,
                detail,
                utc_offset_secs: utc_offset_secs as i64,
            },
        );
        Ok(())
    }

    /// Replace the newest bars from `time[0]` on (a forming bar edited in place, new
    /// bars appended, or a backfilled stretch). Only the changed tail is recomputed.
    #[wasm_bindgen(js_name = updateBars)]
    pub fn update_bars(
        &mut self,
        time: Vec<f64>,
        open: Vec<f64>,
        high: Vec<f64>,
        low: Vec<f64>,
        close: Vec<f64>,
        volume: Vec<f64>,
    ) -> Result<(), JsValue> {
        let time = time.into_iter().map(|t| t as i64).collect();
        let bars = Bars::new(time, open, high, low, close, volume).map_err(err)?;
        self.engine.update_bars(&bars);
        Ok(())
    }

    /// Attach a stream. `kind`: "live", "delayed" or "replay". With `interval` ("1s",
    /// "1m", "1h", "1d", …), trades from `pushTicks` are aggregated into bars here,
    /// in `session` ("always" or "nse") with `utc_offset_secs` for daily and longer
    /// bars; `fill_gaps` adds flat bars for intervals without trades.
    #[wasm_bindgen(js_name = startFeed)]
    #[allow(clippy::too_many_arguments)]
    pub fn start_feed(
        &mut self,
        kind: &str,
        source: &str,
        interval: Option<String>,
        session: &str,
        utc_offset_secs: f64,
        fill_gaps: bool,
        stale_after_ms: f64,
        now_ms: f64,
    ) -> Result<(), JsValue> {
        let kind = match kind {
            "live" => FeedKind::Live,
            "delayed" => FeedKind::Delayed,
            "replay" => FeedKind::Replay,
            k => return Err(JsValue::from_str(&format!("unknown feed kind '{k}'"))),
        };
        let interval = match interval {
            None => None,
            Some(iv) => {
                let iv = Interval::parse(&iv)
                    .ok_or_else(|| JsValue::from_str(&format!("bad interval '{iv}'")))?;
                let session = match session {
                    "nse" => Session::nse(),
                    _ => Session::always(utc_offset_secs as i64),
                };
                Some((iv, session, fill_gaps))
            }
        };
        self.engine
            .start_feed(kind, source, interval, stale_after_ms, now_ms);
        Ok(())
    }

    #[wasm_bindgen(js_name = stopFeed)]
    pub fn stop_feed(&mut self) {
        self.engine.stop_feed();
    }

    #[wasm_bindgen(js_name = setFeedConnected)]
    pub fn set_feed_connected(&mut self, connected: bool, now_ms: f64) {
        self.engine.set_feed_connected(connected, now_ms);
    }

    #[wasm_bindgen(js_name = feedHeartbeat)]
    pub fn feed_heartbeat(&mut self, now_ms: f64) {
        self.engine.feed_heartbeat(now_ms);
    }

    /// Trades, oldest first: times in ms since the Unix epoch, prices, sizes.
    #[wasm_bindgen(js_name = pushTicks)]
    pub fn push_ticks(&mut self, time_ms: &[f64], price: &[f64], size: &[f64], now_ms: f64) {
        let ticks: Vec<Tick> = time_ms
            .iter()
            .zip(price)
            .zip(size)
            .map(|((&t, &p), &s)| Tick {
                time_ms: t as i64,
                price: p,
                size: s,
            })
            .collect();
        self.engine.push_ticks(&ticks, now_ms);
    }

    /// Trades with their side (1: the buyer took the offer, 0: the seller hit the bid).
    /// They build bars like `pushTicks` and feed the order-flow charts.
    #[wasm_bindgen(js_name = pushTrades)]
    pub fn push_trades(
        &mut self,
        time_ms: &[f64],
        price: &[f64],
        size: &[f64],
        buy: &[f64],
        now_ms: f64,
    ) {
        self.push_ticks(time_ms, price, size, now_ms);
        self.engine
            .push_flow(trades_of(time_ms, price, size, buy), false);
    }

    /// Past trades for the order-flow charts only: the bars stay as they are.
    #[wasm_bindgen(js_name = pushFlow)]
    pub fn push_flow(
        &mut self,
        time_ms: &[f64],
        price: &[f64],
        size: &[f64],
        buy: &[f64],
        estimated: bool,
    ) {
        self.engine
            .push_flow(trades_of(time_ms, price, size, buy), estimated);
    }

    /// A snapshot of a source without single trades (Kite): the volume since the last
    /// one becomes a trade whose side is estimated. NaN for an unknown bid or ask.
    #[wasm_bindgen(js_name = pushSnapshot)]
    pub fn push_snapshot(&mut self, time_ms: f64, last: f64, volume: f64, bid: f64, ask: f64) {
        self.engine
            .push_flow_snapshot(speedycharts_engine::Snapshot {
                time_ms: time_ms as i64,
                last,
                volume,
                bid: if bid.is_finite() { bid } else { 0.0 },
                ask: if ask.is_finite() { ask } else { 0.0 },
            });
    }

    /// The order book now: prices and sizes per side, best first.
    #[wasm_bindgen(js_name = pushDepth)]
    pub fn push_depth(
        &mut self,
        time_ms: f64,
        bid_price: &[f64],
        bid_size: &[f64],
        ask_price: &[f64],
        ask_size: &[f64],
    ) {
        let side = |p: &[f64], q: &[f64]| p.iter().copied().zip(q.iter().copied()).collect();
        self.engine.push_depth(speedycharts_engine::Depth {
            time_ms: time_ms as i64,
            bids: side(bid_price, bid_size),
            asks: side(ask_price, ask_size),
        });
    }

    /// Order-flow charts, as JSON.
    #[wasm_bindgen(js_name = setFlow)]
    pub fn set_flow(&mut self, json: &str) -> Result<(), JsValue> {
        self.engine
            .set_flow(json)
            .map_err(|e| JsValue::from_str(&e))
    }

    /// Bars made from the trades by a rule such as "delta:50"; undefined: by the clock.
    #[wasm_bindgen(js_name = setFlowRule)]
    pub fn set_flow_rule(&mut self, rule: Option<String>) -> Result<(), JsValue> {
        self.engine
            .set_flow_rule(rule.as_deref())
            .map_err(|e| JsValue::from_str(&e))
    }

    /// Spans without recorded trades: from, to, from, to … in ms.
    #[wasm_bindgen(js_name = setFlowGaps)]
    pub fn set_flow_gaps(&mut self, edges: &[f64]) {
        self.engine.set_flow_gaps(
            edges
                .as_chunks::<2>()
                .0
                .iter()
                .map(|e| (e[0] as i64, e[1] as i64))
                .collect(),
        );
    }

    /// Totals and a histogram of order sizes, as JSON.
    #[wasm_bindgen(js_name = flowStats)]
    pub fn flow_stats(&self) -> String {
        serde_json::to_string(&self.engine.flow_stats()).unwrap_or_default()
    }

    /// Trades received since the feed started.
    #[wasm_bindgen(js_name = feedTicks)]
    pub fn feed_ticks(&self) -> f64 {
        self.engine.feed_ticks() as f64
    }

    #[wasm_bindgen(js_name = barCount)]
    pub fn bar_count(&self) -> f64 {
        self.engine.bar_count() as f64
    }

    /// Close of the last bar, NaN without bars.
    #[wasm_bindgen(js_name = lastClose)]
    pub fn last_close(&self) -> f64 {
        self.engine.last_close().unwrap_or(f64::NAN)
    }

    /// Load a reproducible synthetic series (for demos and benchmarks): daily bars,
    /// or with `intraday`, 1-minute bars in NSE sessions.
    #[wasm_bindgen(js_name = setSyntheticBars)]
    pub fn set_synthetic_bars(&mut self, count: u32, seed: u32, intraday: bool) {
        let (bars, detail) = if intraday {
            (
                synthetic::intraday_minutes(count as usize, 1000.0, seed as u64),
                "synthetic random walk · 1m",
            )
        } else {
            (
                synthetic::daily(count as usize, 1000.0, seed as u64),
                "synthetic random walk · 1D",
            )
        };
        self.engine.set_bars(
            bars,
            SeriesInfo {
                symbol: "DEMO".into(),
                detail: detail.into(),
                utc_offset_secs: 19_800,
            },
        );
    }

    /// Labels of the last rendered frame, as a flat array:
    /// [x, y, text, align ("left"|"center"|"right"|"after"), color, background|null, font: bold 1 + italic 2 + px × 4]
    /// per label. "after" labels start `x` pixels after the end of the previous label.
    pub fn labels(&self) -> js_sys::Array {
        let out = js_sys::Array::new();
        for l in self.engine.labels() {
            out.push(&JsValue::from_f64(l.x as f64));
            out.push(&JsValue::from_f64(l.y as f64));
            out.push(&JsValue::from_str(&l.text));
            out.push(&JsValue::from_str(match l.align {
                Align::Left => "left",
                Align::Center => "center",
                Align::Right => "right",
                Align::After => "after",
            }));
            out.push(&JsValue::from_str(&l.color));
            out.push(
                &l.background
                    .as_deref()
                    .map(JsValue::from_str)
                    .unwrap_or(JsValue::NULL),
            );
            // Bold (1), italic (2) and size in px (times 4) in one number.
            out.push(&JsValue::from_f64((l.font | l.bold as u16) as f64));
        }
        out
    }

    /// A drawing command as JSON, e.g. `{"op":"tool","tool":"trendline"}` (see
    /// `DrawingCommand` in the TypeScript package).
    #[wasm_bindgen(js_name = drawingCommand)]
    pub fn drawing_command(&mut self, json: &str) -> Result<(), JsValue> {
        self.engine
            .drawing_command(json)
            .map_err(|e| JsValue::from_str(&e))
    }

    /// Changes whenever the drawing state changes (poll it each frame).
    #[wasm_bindgen(js_name = drawingVersion)]
    pub fn drawing_version(&mut self) -> f64 {
        self.engine.drawing_version() as f64
    }

    /// Drawings, selection, tool and history as JSON (see `DrawingState`).
    #[wasm_bindgen(js_name = drawingState)]
    pub fn drawing_state(&self) -> String {
        self.engine.drawing_state()
    }

    /// Mark gaps and suspect bars (data health) on the chart.
    #[wasm_bindgen(js_name = setDataHealth)]
    pub fn set_data_health(&mut self, on: bool) {
        self.engine.set_data_health(on);
    }

    /// [time, words] of the bar `step` bars from `time` (NaN: from the newest), or undefined.
    pub fn describe(&self, time: f64, step: i32) -> Option<js_sys::Array> {
        let (t, text) = self
            .engine
            .describe(time.is_finite().then_some(time), step as i64)?;
        Some(js_sys::Array::of2(
            &JsValue::from_f64(t as f64),
            &JsValue::from_str(&text),
        ))
    }

    /// Draw the next frame even if nothing changed.
    pub fn invalidate(&mut self) {
        self.engine.invalidate();
    }

    /// Bar positions of UTC times (not finite: the last bar).
    #[wasm_bindgen(js_name = indicesOf)]
    pub fn indices_of(&self, times: &[f64]) -> Vec<f64> {
        self.engine.indices_of(times)
    }

    /// UTC times of bar positions.
    #[wasm_bindgen(js_name = timesAt)]
    pub fn times_at(&self, indices: &[f64]) -> Vec<f64> {
        self.engine.times_at(indices)
    }

    /// Draw an option plan (JSON, see `PlanOverlay`), or none.
    #[wasm_bindgen(js_name = setPlan)]
    pub fn set_plan(&mut self, json: Option<String>) -> Result<(), JsValue> {
        self.engine
            .set_plan(json.as_deref())
            .map_err(|e| JsValue::from_str(&e))
    }

    /// Volume profiles and Market Profile, as JSON (see `ProfileConfig`).
    #[wasm_bindgen(js_name = setProfiles)]
    pub fn set_profiles(&mut self, json: &str) -> Result<(), JsValue> {
        self.engine
            .set_profiles(json)
            .map_err(|e| JsValue::from_str(&e))
    }

    /// Finer bars of the same instrument for the profiles; empty: the chart's own.
    #[wasm_bindgen(js_name = setProfileBars)]
    pub fn set_profile_bars(
        &mut self,
        time: &[f64],
        open: &[f64],
        high: &[f64],
        low: &[f64],
        close: &[f64],
        volume: &[f64],
    ) -> Result<(), JsValue> {
        let bars = Bars::new(
            time.iter().map(|&t| t as i64).collect(),
            open.to_vec(),
            high.to_vec(),
            low.to_vec(),
            close.to_vec(),
            volume.to_vec(),
        )
        .map_err(|e| JsValue::from_str(&e.to_string()))?;
        self.engine.set_profile_bars(Some(bars));
        Ok(())
    }

    /// Candle and volume colours (`#rrggbb`), over the theme's own.
    #[wasm_bindgen(js_name = setBarColors)]
    pub fn set_bar_colors(&mut self, up: &str, down: &str) {
        self.engine.set_bar_colors(up, down);
    }

    /// Events to mark on the price pane: times (UTC seconds), texts and `#rrggbb` colours.
    #[wasm_bindgen(js_name = setMarks)]
    pub fn set_marks(&mut self, time: Vec<f64>, text: Vec<String>, color: Vec<String>) {
        let marks = time
            .into_iter()
            .zip(text)
            .zip(color)
            .map(|((t, text), color)| Mark {
                time: t as i64,
                text,
                color,
                kind: MarkKind::Flag,
                price: None,
            })
            .collect();
        self.engine.set_marks(marks);
    }

    /// Events to mark on the price pane as JSON: `[{ time, text, color, kind?, price? }]`.
    #[wasm_bindgen(js_name = setMarksJson)]
    pub fn set_marks_json(&mut self, json: &str) -> Result<(), JsValue> {
        let list: Vec<serde_json::Value> = serde_json::from_str(json).map_err(err)?;
        let marks = list
            .into_iter()
            .filter_map(|v| {
                let time = v.get("time")?.as_f64()? as i64;
                let text = v.get("text").and_then(|x| x.as_str()).unwrap_or("").into();
                let color = v
                    .get("color")
                    .and_then(|x| x.as_str())
                    .unwrap_or("#38bdf8")
                    .into();
                let kind = match v.get("kind").and_then(|x| x.as_str()) {
                    Some("arrowUp" | "arrow_up" | "buy") => MarkKind::ArrowUp,
                    Some("arrowDown" | "arrow_down" | "sell") => MarkKind::ArrowDown,
                    Some("dot" | "shock") => MarkKind::Dot,
                    _ => MarkKind::Flag,
                };
                let price = v
                    .get("price")
                    .and_then(|x| x.as_f64())
                    .filter(|p| p.is_finite());
                Some(Mark {
                    time,
                    text,
                    color,
                    kind,
                    price,
                })
            })
            .collect();
        self.engine.set_marks(marks);
        Ok(())
    }

    /// Horizontal reference/target price lines as JSON: `[{ price, color?, title?, dashed? }]`.
    #[wasm_bindgen(js_name = setPriceLines)]
    pub fn set_price_lines(&mut self, json: &str) -> Result<(), JsValue> {
        let list: Vec<serde_json::Value> = serde_json::from_str(json).map_err(err)?;
        let lines = list
            .into_iter()
            .filter_map(|v| {
                let price = v.get("price")?.as_f64()?;
                let color = v
                    .get("color")
                    .and_then(|x| x.as_str())
                    .unwrap_or("#94a3b8")
                    .into();
                let title = v.get("title").and_then(|x| x.as_str()).unwrap_or("").into();
                let dashed = v.get("dashed").and_then(|x| x.as_bool()).unwrap_or(true);
                Some(PriceLine {
                    price,
                    color,
                    title,
                    dashed,
                })
            })
            .collect();
        self.engine.set_price_lines(lines);
        Ok(())
    }

    /// Structured OHLCV + indicator readout for the hovered bar as JSON, or empty string.
    #[wasm_bindgen(js_name = hoverInfo)]
    pub fn hover_info(&self) -> String {
        self.engine.hover_info_json().unwrap_or_default()
    }

    /// Linked charts: show another chart's crosshair at `time` (UTC seconds); NaN clears it.
    #[wasm_bindgen(js_name = setLinkedTime)]
    pub fn set_linked_time(&mut self, time: f64) {
        self.engine
            .set_linked_time(time.is_finite().then_some(time));
    }

    /// Time of the bar under the crosshair (UTC seconds), or NaN.
    #[wasm_bindgen(js_name = hoverTime)]
    pub fn hover_time(&self) -> f64 {
        self.engine.hover_time().unwrap_or(f64::NAN)
    }

    /// Width of a bold digit in the 12 px label font: sizes the price axis.
    #[wasm_bindgen(js_name = setDigitWidth)]
    pub fn set_digit_width(&mut self, w: f64) {
        self.engine.set_digit_width(w);
    }

    /// Changes when the user pans or zooms (poll it each frame).
    #[wasm_bindgen(js_name = viewVersion)]
    pub fn view_version(&self) -> f64 {
        self.engine.view_version() as f64
    }

    /// [left, right] times of the plot edges (UTC seconds), or empty before the view exists.
    #[wasm_bindgen(js_name = viewTimes)]
    pub fn view_times(&self) -> Vec<f64> {
        self.engine
            .view_times()
            .map_or_else(Vec::new, |(l, r)| vec![l, r])
    }

    /// Show the time range [left, right] (UTC seconds).
    #[wasm_bindgen(js_name = setViewTimes)]
    pub fn set_view_times(&mut self, left: f64, right: f64) {
        self.engine.set_view_times(left, right);
    }

    #[wasm_bindgen(js_name = setContinuous)]
    pub fn set_continuous(&mut self, on: bool) {
        self.engine.set_continuous(on);
    }

    /// Run one frame. Returns true if something was drawn.
    pub fn frame(&mut self, now_ms: f64) -> Result<bool, JsValue> {
        match self.engine.frame(now_ms).map_err(err)? {
            FrameOutcome::Rendered => Ok(true),
            FrameOutcome::Idle => Ok(false),
        }
    }

    /// Reason text if the GPU device was lost, otherwise undefined.
    #[wasm_bindgen(js_name = deviceLost)]
    pub fn device_lost(&self) -> Option<String> {
        self.engine.device_lost()
    }
}

thread_local! {
    /// Single reusable OffscreenCanvas + Renderer shared by every Cartesian plot
    /// rendered on the GPU (prevents per-chart WebGL/WebGPU context exhaustion).
    static PLOT_SURFACE: std::cell::RefCell<Option<(web_sys::OffscreenCanvas, Renderer)>> =
        const { std::cell::RefCell::new(None) };
}

async fn ensure_plot_renderer() -> Result<(), JsValue> {
    let alive = PLOT_SURFACE.with_borrow(|slot| {
        slot.as_ref()
            .is_some_and(|(_, r)| r.device_lost().is_none())
    });
    if alive {
        return Ok(());
    }
    PLOT_SURFACE.set(None);
    let canvas = web_sys::OffscreenCanvas::new(16, 16)?;
    let target = Target::Offscreen(canvas.clone());
    // Reuse the shared WebGPU device if already created by a trading chart.
    let shared = GPU
        .with_borrow(|g| g.clone())
        .filter(|(_, gpu)| !gpu.is_lost());
    let renderer = if let Some((instance, gpu)) = shared {
        let surface = instance
            .create_surface(target.surface_target())
            .map_err(err)?;
        Renderer::with_gpu(&gpu, surface, 16, 16).map_err(err)?
    } else {
        let usable = if webgpu_exposed() {
            let probe = instance_for(wgpu::Backends::BROWSER_WEBGPU);
            probe
                .request_adapter(&wgpu::RequestAdapterOptions::default())
                .await
                .is_ok()
        } else {
            false
        };
        if usable {
            let instance = instance_for(wgpu::Backends::BROWSER_WEBGPU);
            let surface = instance
                .create_surface(target.surface_target())
                .map_err(err)?;
            let gpu = Gpu::request(&instance, &surface).await.map_err(err)?;
            let r = Renderer::with_gpu(&gpu, surface, 16, 16).map_err(err)?;
            GPU.set(Some((instance, gpu)));
            r
        } else {
            let instance = instance_for(wgpu::Backends::GL);
            let surface = instance
                .create_surface(target.surface_target())
                .map_err(err)?;
            Renderer::new(&instance, surface, 16, 16)
                .await
                .map_err(err)?
        }
    };
    PLOT_SURFACE.set(Some((canvas, renderer)));
    Ok(())
}

/// Paint the shapes of a `PlotScene` (JSON, without its text) on the shared GPU device and
/// return `{ bitmap: ImageBitmap, backend: string, msaa: number, oversample: number }`. The
/// bitmap is `oversample` times larger than `scale` asks for; shrink it for smooth edges.
#[wasm_bindgen(js_name = renderPlotSceneGpu)]
pub async fn render_plot_scene_gpu(scene_json: String, scale: f32) -> Result<JsValue, JsValue> {
    use crate::plot_bridge::{batch_from_scene, oversample, scene_size};
    let scene: serde_json::Value = serde_json::from_str(&scene_json).map_err(err)?;
    let size = scene_size(&scene, scale).map_err(err)?;
    ensure_plot_renderer().await?;
    let (bitmap, backend, msaa, over) =
        PLOT_SURFACE.with_borrow_mut(|slot| -> Result<_, JsValue> {
            let Some((canvas, renderer)) = slot.as_mut() else {
                return Err(JsValue::from_str("GPU plot surface unavailable"));
            };
            let over = oversample(scale, renderer.msaa_samples(), size, renderer.max_size());
            let (pw, ph) = (size.0 * over, size.1 * over);
            let batch = batch_from_scene(&scene, scale * over as f32);
            if canvas.width() != pw || canvas.height() != ph {
                canvas.set_width(pw);
                canvas.set_height(ph);
                renderer.resize(pw, ph);
            }
            renderer.render_plot_batch(&batch).map_err(err)?;
            let bitmap = canvas.transfer_to_image_bitmap()?;
            let info = renderer.info().clone();
            Ok((bitmap, info.backend, renderer.msaa_samples(), over))
        })?;
    let obj = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&obj, &JsValue::from_str("bitmap"), &bitmap);
    let _ = js_sys::Reflect::set(
        &obj,
        &JsValue::from_str("backend"),
        &JsValue::from_str(&backend),
    );
    let _ = js_sys::Reflect::set(
        &obj,
        &JsValue::from_str("msaa"),
        &JsValue::from_f64(msaa as f64),
    );
    let _ = js_sys::Reflect::set(
        &obj,
        &JsValue::from_str("oversample"),
        &JsValue::from_f64(over as f64),
    );
    Ok(obj.into())
}

/// Inspect active GPU plot renderer backend and MSAA sample count (if initialized).
#[wasm_bindgen(js_name = gpuPlotInfo)]
pub fn gpu_plot_info() -> JsValue {
    PLOT_SURFACE.with_borrow(|slot| match slot {
        Some((_, r)) => {
            let obj = js_sys::Object::new();
            let _ = js_sys::Reflect::set(
                &obj,
                &JsValue::from_str("backend"),
                &JsValue::from_str(&r.info().backend),
            );
            let _ = js_sys::Reflect::set(
                &obj,
                &JsValue::from_str("msaa"),
                &JsValue::from_f64(r.msaa_samples() as f64),
            );
            let _ = js_sys::Reflect::set(
                &obj,
                &JsValue::from_str("adapter"),
                &JsValue::from_str(&r.info().adapter),
            );
            obj.into()
        }
        None => JsValue::NULL,
    })
}

fn trades_of<'a>(
    time_ms: &'a [f64],
    price: &'a [f64],
    size: &'a [f64],
    buy: &'a [f64],
) -> impl Iterator<Item = speedycharts_engine::Trade> + 'a {
    time_ms
        .iter()
        .zip(price)
        .zip(size)
        .zip(buy)
        .map(|(((&t, &price), &size), &buy)| speedycharts_engine::Trade {
            time_ms: t as i64,
            price,
            size,
            buy: buy > 0.0,
        })
}
