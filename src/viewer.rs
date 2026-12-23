//! 動作を目で確かめるためのウィンドウ。変化がないときは描画しない。

use crate::camera::Camera;
use crate::engine::{Config, Engine};
use crate::memory::{footprint, mb};
use anyhow::Result;
use glam::Vec3;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

struct Running {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    engine: Engine,
}

struct App {
    db: PathBuf,
    cfg: Config,
    run: Option<Running>,
    error: Option<anyhow::Error>,
    cam: Camera,
    keys: HashSet<KeyCode>,
    drag: Option<MouseButton>,
    cursor: (f64, f64),
    last: Instant,
    titled: Instant,
}

pub fn run(db: PathBuf, cfg: Config) -> Result<()> {
    println!("左ドラッグ：見回す  右ドラッグ：平行移動  スクロール／ピンチ：前後\nW A S D：移動  Q E：下降・上昇  Shift：高速  Esc：終了");
    let events = EventLoop::new()?;
    events.set_control_flow(ControlFlow::Wait);
    let mut app = App {
        db,
        cfg,
        run: None,
        error: None,
        cam: Camera::look(Vec3::new(-150.0, -200.0, 170.0), Vec3::new(210.0, 120.0, 40.0)),
        keys: HashSet::new(),
        drag: None,
        cursor: (0.0, 0.0),
        last: Instant::now(),
        titled: Instant::now(),
    };
    events.run_app(&mut app)?;
    app.error.map_or(Ok(()), Err)
}

impl App {
    fn start(&self, el: &ActiveEventLoop) -> Result<Running> {
        let window = Arc::new(el.create_window(Window::default_attributes()
            .with_title("light-bim")
            .with_inner_size(winit::dpi::LogicalSize::new(1200.0, 750.0)))?);
        let gpu = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let surface = gpu.create_surface(window.clone())?;
        let format = wgpu::TextureFormat::Bgra8UnormSrgb;
        let engine = Engine::new(&gpu, Some(&surface), format, &self.db, &self.cfg)?;
        let size = window.inner_size();
        let adapter = pollster::block_on(gpu.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        }))?;
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .ok_or_else(|| anyhow::anyhow!("この画面には描画できない"))?;
        config.format = format;
        config.desired_maximum_frame_latency = 1; // 操作から表示までの遅れを減らす
        surface.configure(&engine.device, &config);
        Ok(Running { window, surface, config, engine })
    }

    /// キー入力で移動する。動いたら true。
    fn walk(&mut self) -> bool {
        let dt = self.last.elapsed().as_secs_f32().min(0.05);
        self.last = Instant::now();
        let (d, r, _) = self.cam.axes();
        let on = |k| self.keys.contains(&k) as i32 as f32;
        let v = d * (on(KeyCode::KeyW) - on(KeyCode::KeyS))
            + r * (on(KeyCode::KeyD) - on(KeyCode::KeyA))
            + Vec3::Z * (on(KeyCode::KeyE) - on(KeyCode::KeyQ));
        self.cam.eye += v * dt * if self.keys.contains(&KeyCode::ShiftLeft) { 60.0 } else { 6.0 };
        v != Vec3::ZERO
    }

    fn redraw(&mut self) {
        let moving = self.walk();
        let Some(r) = &mut self.run else { return };
        let frame = match r.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Occluded => return,
            _ => {
                r.surface.configure(&r.engine.device, &r.config);
                r.window.request_redraw();
                return;
            }
        };
        let view = frame.texture.create_view(&Default::default());
        let st = r.engine.render(&self.cam, &view, r.config.width, r.config.height);
        r.engine.queue.present(frame);
        let busy = moving || st.missing > 0 || st.stale;
        // 動いている間は数値がちらつくので間引き、止まったら最後の値を必ず出す
        if !busy || self.titled.elapsed().as_millis() > 250 {
            self.titled = Instant::now();
            r.window.set_title(&format!(
                "light-bim  {}部材  メモリ {:.0}MB  CPU {:.1}ms  直方体 {}  詳細 {}  読込待ち {}",
                r.engine.index.instances.len(), mb(footprint().0), st.cpu_ms, st.boxes, st.detailed, st.missing
            ));
        }
        if busy {
            r.window.request_redraw();
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.run.is_none() {
            match self.start(el) {
                Ok(r) => self.run = Some(r),
                Err(e) => {
                    self.error = Some(e);
                    el.exit();
                }
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let (d, right, up) = self.cam.axes();
        match event {
            WindowEvent::CloseRequested => return el.exit(),
            WindowEvent::RedrawRequested => return self.redraw(),
            WindowEvent::Resized(s) => {
                if let Some(r) = &mut self.run {
                    (r.config.width, r.config.height) = (s.width.max(1), s.height.max(1));
                    r.surface.configure(&r.engine.device, &r.config);
                }
            }
            WindowEvent::Focused(false) => self.keys.clear(),
            // 隠れている間は描画を省くので、見えるようになったら描き直す
            WindowEvent::Occluded(false) => {}
            WindowEvent::KeyboardInput { event, .. } => {
                let PhysicalKey::Code(k) = event.physical_key else { return };
                if k == KeyCode::Escape {
                    return el.exit();
                }
                if event.state == ElementState::Pressed {
                    if self.keys.is_empty() {
                        self.last = Instant::now();
                    }
                    self.keys.insert(k);
                } else {
                    self.keys.remove(&k);
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                self.drag = (state == ElementState::Pressed).then_some(button);
            }
            WindowEvent::CursorMoved { position, .. } => {
                let (dx, dy) = (position.x - self.cursor.0, position.y - self.cursor.1);
                self.cursor = (position.x, position.y);
                let (dx, dy) = (dx as f32, dy as f32);
                match self.drag {
                    Some(MouseButton::Left) => {
                        self.cam.yaw -= dx * 0.002;
                        self.cam.pitch = (self.cam.pitch - dy * 0.002).clamp(-1.55, 1.55);
                    }
                    Some(MouseButton::Right) => self.cam.eye += (up * dy - right * dx) * 0.05,
                    _ => return,
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let y = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y * 20.0,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32,
                };
                self.cam.eye += d * y * 0.05;
            }
            WindowEvent::PinchGesture { delta, .. } => self.cam.eye += d * delta as f32 * 60.0,
            _ => return,
        }
        if let Some(r) = &self.run {
            r.window.request_redraw();
        }
    }
}
