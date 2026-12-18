use fastchart_engine::{Engine, FrameOutcome, InputState, Renderer};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(start)]
pub fn start() {
    console_error_panic_hook::set_once();
    let _ = console_log::init_with_level(log::Level::Info);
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

async fn create(target: Target, backend: &str) -> Result<ChartEngine, JsValue> {
    let choice = BackendChoice::parse(backend)?;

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
            let renderer = Renderer::new(&instance, surface, 1, 1).await.map_err(err)?;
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
    ) {
        self.engine.set_input(InputState {
            pointer_x,
            pointer_y,
            pointer_inside,
            buttons,
            css_width,
            css_height,
            device_pixel_ratio,
        });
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
