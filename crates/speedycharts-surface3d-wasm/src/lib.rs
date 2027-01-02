//! wasm-bindgen interface for `speedycharts-surface3d`.
#![cfg(target_arch = "wasm32")]

use speedycharts_surface3d::SurfaceRenderer;
use wasm_bindgen::prelude::*;

fn err(e: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&e.to_string())
}

fn webgpu_exposed() -> bool {
    let g = js_sys::global();
    let Ok(nav) = js_sys::Reflect::get(&g, &JsValue::from_str("navigator")) else {
        return false;
    };
    js_sys::Reflect::get(&nav, &JsValue::from_str("gpu"))
        .map(|v| !v.is_undefined() && !v.is_null())
        .unwrap_or(false)
}

#[wasm_bindgen]
pub struct Surface3DHandle {
    renderer: SurfaceRenderer,
}

#[wasm_bindgen(js_name = createSurface3D)]
pub async fn create_surface_3d(
    canvas: web_sys::HtmlCanvasElement,
    width: u32,
    height: u32,
) -> Result<Surface3DHandle, JsValue> {
    if webgpu_exposed() {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::BROWSER_WEBGPU;
        let probe = wgpu::Instance::new(desc);
        if probe
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .is_ok()
        {
            let mut desc2 = wgpu::InstanceDescriptor::new_without_display_handle();
            desc2.backends = wgpu::Backends::BROWSER_WEBGPU;
            let inst = wgpu::Instance::new(desc2);
            let surf = inst
                .create_surface(wgpu::SurfaceTarget::Canvas(canvas.clone()))
                .map_err(err)?;
            let renderer = SurfaceRenderer::new(&inst, surf, width, height)
                .await
                .map_err(err)?;
            return Ok(Surface3DHandle { renderer });
        }
    }
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::GL;
    let inst = wgpu::Instance::new(desc);
    let surf = inst
        .create_surface(wgpu::SurfaceTarget::Canvas(canvas))
        .map_err(err)?;
    let renderer = SurfaceRenderer::new(&inst, surf, width, height)
        .await
        .map_err(err)?;
    Ok(Surface3DHandle { renderer })
}

#[wasm_bindgen]
impl Surface3DHandle {
    pub fn backend(&self) -> String {
        self.renderer.backend.clone()
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.renderer.resize(width, height);
    }

    #[wasm_bindgen(js_name = setGrid)]
    pub fn set_grid(
        &mut self,
        cols: u32,
        rows: u32,
        heights: Vec<f32>,
        colors_rgb: Vec<f32>,
    ) -> Result<(), JsValue> {
        self.renderer
            .upload_grid(cols as usize, rows as usize, &heights, &colors_rgb)
            .map_err(err)
    }

    #[wasm_bindgen(js_name = setStyle)]
    #[allow(clippy::too_many_arguments)]
    pub fn set_style(
        &mut self,
        z_scale: f32,
        base_y: f32,
        wire_step: u32,
        skirt: bool,
        glow_strength: f32,
        ambient: f32,
    ) {
        let s = &mut self.renderer.style;
        s.z_scale = z_scale;
        s.base_y = base_y;
        s.wire_step = wire_step.max(1) as usize;
        s.skirt = skirt;
        s.glow_strength = glow_strength;
        s.ambient = ambient;
    }

    pub fn orbit(&mut self, d_az: f32, d_el: f32) {
        self.renderer.camera.orbit(d_az, d_el);
    }

    pub fn zoom(&mut self, factor: f32) {
        self.renderer.camera.zoom(factor);
    }

    #[wasm_bindgen(js_name = setCamera)]
    pub fn set_camera(&mut self, az: f32, el: f32, dist: f32, tx: f32, ty: f32, tz: f32) {
        let c = &mut self.renderer.camera;
        c.azimuth = az;
        c.elevation = el.clamp(0.12, 1.48);
        c.distance = dist.clamp(1.0, 12.0);
        c.target = [tx, ty, tz];
    }

    #[wasm_bindgen(js_name = project)]
    pub fn project(&self, x: f32, y: f32, z: f32, width: f32, height: f32) -> Vec<f32> {
        let p = self.renderer.camera.project([x, y, z], width, height);
        p.to_vec()
    }

    pub fn render(&mut self) -> Result<(), JsValue> {
        self.renderer.render().map_err(err)
    }
}
