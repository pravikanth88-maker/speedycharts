//! fastchart engine.
//!
//! The engine never talks to the browser or OS directly. A host (a Web Worker, the
//! main thread, or a native window) owns the frame loop and the surface, feeds input
//! in, and calls [`Engine::frame`] once per display refresh. The engine decides
//! whether anything needs drawing; when nothing changed it does no GPU work.
//!
//! M0 scope: the spike scene (a triangle that follows the pointer) used to verify
//! frame pacing, input latency, resize/DPR handling and device loss in each host.

pub use fastchart_render::{RenderError, Renderer, RendererInfo};

/// Latest input as seen by the host. Positions are in CSS pixels relative to the canvas.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct InputState {
    pub pointer_x: f32,
    pub pointer_y: f32,
    pub pointer_inside: bool,
    pub buttons: u32,
    /// Canvas size in CSS pixels.
    pub css_width: f32,
    pub css_height: f32,
    pub device_pixel_ratio: f32,
}

impl InputState {
    /// Canvas size in physical pixels.
    pub fn physical_size(&self) -> (u32, u32) {
        let dpr = if self.device_pixel_ratio > 0.0 {
            self.device_pixel_ratio
        } else {
            1.0
        };
        (
            (self.css_width * dpr).round().max(1.0) as u32,
            (self.css_height * dpr).round().max(1.0) as u32,
        )
    }

    /// Pointer in clip space (-1..1, y up).
    pub fn pointer_clip(&self) -> [f32; 2] {
        if !self.pointer_inside || self.css_width <= 0.0 || self.css_height <= 0.0 {
            return [0.0, 0.0];
        }
        [
            (self.pointer_x / self.css_width) * 2.0 - 1.0,
            1.0 - (self.pointer_y / self.css_height) * 2.0,
        ]
    }
}

/// What happened in one call to [`Engine::frame`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameOutcome {
    /// Nothing changed; no GPU work was done.
    Idle,
    /// A frame was rendered and presented.
    Rendered,
}

pub struct Engine {
    renderer: Renderer,
    input: InputState,
    dirty: bool,
    /// Render every frame (for frame-pacing measurement) instead of only on change.
    continuous: bool,
    angle: f32,
    last_time_ms: Option<f64>,
}

impl Engine {
    pub fn new(renderer: Renderer) -> Self {
        Self {
            renderer,
            input: InputState::default(),
            dirty: true,
            continuous: false,
            angle: 0.0,
            last_time_ms: None,
        }
    }

    pub fn info(&self) -> &RendererInfo {
        self.renderer.info()
    }

    pub fn device_lost(&self) -> Option<String> {
        self.renderer.device_lost()
    }

    pub fn set_continuous(&mut self, on: bool) {
        self.continuous = on;
        self.dirty = true;
    }

    pub fn continuous(&self) -> bool {
        self.continuous
    }

    /// Update input. Marks the engine dirty only if something visible changed.
    pub fn set_input(&mut self, input: InputState) {
        if input != self.input {
            self.input = input;
            self.dirty = true;
        }
    }

    /// Called once per display refresh by the host.
    pub fn frame(&mut self, now_ms: f64) -> Result<FrameOutcome, RenderError> {
        let dt = self
            .last_time_ms
            .map(|t| (now_ms - t).max(0.0))
            .unwrap_or(0.0);
        self.last_time_ms = Some(now_ms);

        if self.continuous {
            // Constant angular speed makes dropped or uneven frames visible to the eye.
            self.angle = (self.angle + (dt as f32) * 0.0015) % std::f32::consts::TAU;
            self.dirty = true;
        }
        if !self.dirty {
            return Ok(FrameOutcome::Idle);
        }

        let (w, h) = self.input.physical_size();
        self.renderer.resize(w, h);
        self.renderer.render(&fastchart_render::Scene {
            clear: [0.067, 0.075, 0.094, 1.0],
            pointer_clip: self.input.pointer_clip(),
            angle: self.angle,
        })?;
        self.dirty = false;
        Ok(FrameOutcome::Rendered)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_size_rounds_and_never_zero() {
        let i = InputState {
            css_width: 100.4,
            css_height: 0.0,
            device_pixel_ratio: 1.5,
            ..Default::default()
        };
        assert_eq!(i.physical_size(), (151, 1));
    }

    #[test]
    fn pointer_clip_maps_corners() {
        let mut i = InputState {
            css_width: 200.0,
            css_height: 100.0,
            device_pixel_ratio: 1.0,
            pointer_inside: true,
            ..Default::default()
        };
        i.pointer_x = 0.0;
        i.pointer_y = 0.0;
        assert_eq!(i.pointer_clip(), [-1.0, 1.0]);
        i.pointer_x = 200.0;
        i.pointer_y = 100.0;
        assert_eq!(i.pointer_clip(), [1.0, -1.0]);
        i.pointer_inside = false;
        assert_eq!(i.pointer_clip(), [0.0, 0.0]);
    }
}
