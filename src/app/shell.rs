//! ウィンドウと入力。画面に出さずに同じUIを動かす Headless もここに置き、
//! 実際のクリックやキー入力と同じ流れで操作を試せるようにする。

use super::App;
use crate::engine::Gpu;
use anyhow::{Context as _, Result};
use egui::{Context, FontData, FontDefinitions, FontFamily, RawInput, ViewportId};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

struct Shell {
    ctx: Context,
    renderer: egui_wgpu::Renderer,
    app: App,
}

impl Shell {
    fn new(gpu: Gpu, format: wgpu::TextureFormat, path: &Path) -> Result<Self> {
        let ctx = Context::default();
        style(&ctx);
        let renderer = egui_wgpu::Renderer::new(&gpu.device, format, Default::default());
        Ok(Shell { ctx, renderer, app: App::new(gpu, path)? })
    }

    /// 1フレーム分のUIを処理して描く。次に描き直すまでの時間を返す。
    fn frame(&mut self, input: RawInput, target: &wgpu::TextureView, size: [u32; 2]) -> (egui::PlatformOutput, Duration) {
        let out = self.ctx.run_ui(input, |ui| self.app.ui(ui, &mut self.renderer));
        let jobs = self.ctx.tessellate(out.shapes, out.pixels_per_point);
        let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: size, pixels_per_point: out.pixels_per_point };
        let gpu = &self.app.engine.gpu;
        for (id, deltas) in &out.textures_delta.set {
            for delta in deltas {
                self.renderer.update_texture(&gpu.device, &gpu.queue, *id, delta);
            }
        }
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let extra = self.renderer.update_buffers(&gpu.device, &gpu.queue, &mut encoder, &jobs, &screen);
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::WHITE), store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
            self.renderer.render(&mut pass.forget_lifetime(), &jobs, &screen);
        }
        gpu.queue.submit(extra.into_iter().chain([encoder.finish()]));
        for id in &out.textures_delta.free {
            self.renderer.free_texture(id);
        }
        let delay = out.viewport_output.get(&ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay);
        (out.platform_output, delay)
    }
}

/// OSに入っている日本語フォントを使う
pub fn japanese_font() -> Option<Vec<u8>> {
    let mut files: Vec<PathBuf> = std::fs::read_dir("/System/Library/Fonts")
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('ヒ') && n.to_string_lossy().ends_with("W3.ttc")))
        .collect();
    files.extend(["C:/Windows/Fonts/YuGothM.ttc", "C:/Windows/Fonts/meiryo.ttc", "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc"].map(PathBuf::from));
    files.into_iter().find_map(|f| std::fs::read(f).ok())
}

fn style(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    if let Some(data) = japanese_font() {
        fonts.font_data.insert("jp".into(), Arc::new(FontData::from_owned(data).tweak(egui::FontTweak { y_offset_factor: 0.11, ..Default::default() })));
        for f in [FontFamily::Proportional, FontFamily::Monospace] {
            fonts.families.entry(f).or_default().insert(0, "jp".into());
        }
    }
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Light);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = egui::vec2(6.0, 5.0);
        s.spacing.button_padding = egui::vec2(7.0, 3.0);
        s.interaction.selectable_labels = false;
        s.visuals.panel_fill = egui::Color32::from_gray(249);
        s.visuals.selection.bg_fill = egui::Color32::from_rgb(205, 225, 252);
        s.visuals.selection.stroke.color = egui::Color32::from_rgb(10, 70, 170);
    });
    // 拡大・縮小はUIではなく図面に対して行う
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
}

// ---- 画面に出さない実行 ----

pub struct Headless {
    shell: Shell,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    size: egui::Vec2,
    scale: f32,
    time: f64,
    pub modifiers: egui::Modifiers,
    pointer: egui::Pos2,
}

impl Headless {
    pub fn new(path: &Path, w: f32, h: f32, scale: f32) -> Result<Self> {
        let gpu = Gpu::headless()?;
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let texture = gpu.target((w * scale) as u32, (h * scale) as u32, format);
        let view = texture.create_view(&Default::default());
        let shell = Shell::new(gpu, format, path)?;
        Ok(Headless { shell, texture, view, size: egui::vec2(w, h), scale, time: 0.0, modifiers: Default::default(), pointer: Default::default() })
    }

    pub fn app(&mut self) -> &mut App {
        &mut self.shell.app
    }

    /// 入力を与えて1フレーム進める
    pub fn step(&mut self, events: Vec<egui::Event>) -> Result<()> {
        self.time += 1.0 / 60.0;
        let mut input = RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Default::default(), self.size)),
            time: Some(self.time),
            events: std::iter::once(egui::Event::ModifiersChanged(self.modifiers)).chain(events).collect(),
            focused: true,
            ..Default::default()
        };
        input.viewports.entry(ViewportId::ROOT).or_default().native_pixels_per_point = Some(self.scale);
        self.shell.frame(input, &self.view, [self.texture.width(), self.texture.height()]);
        self.shell.app.engine.gpu.wait()
    }

    /// 読み込みなどが落ち着くまで進める
    pub fn settle(&mut self) -> Result<()> {
        for _ in 0..200 {
            self.step(vec![])?;
            if self.shell.app.panes.iter().all(|p| !p.pending) {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        for _ in 0..3 {
            self.step(vec![])?;
        }
        Ok(())
    }

    pub fn hover(&mut self, x: f32, y: f32) -> Result<()> {
        self.pointer = egui::pos2(x, y);
        self.step(vec![egui::Event::PointerMoved(self.pointer)])
    }

    fn button(&mut self, button: egui::PointerButton, pressed: bool) -> Result<()> {
        let e = egui::Event::PointerButton { pos: self.pointer, button, pressed, modifiers: self.modifiers };
        self.step(vec![e])
    }

    pub fn click(&mut self, x: f32, y: f32) -> Result<()> {
        self.hover(x, y)?;
        self.button(egui::PointerButton::Primary, true)?;
        self.button(egui::PointerButton::Primary, false)?;
        // 続けてクリックしても、ダブルクリックと見なされないだけの間をあける
        self.time += 0.6;
        self.step(vec![])
    }

    pub fn drag(&mut self, from: [f32; 2], to: [f32; 2], button: egui::PointerButton) -> Result<()> {
        self.hover(from[0], from[1])?;
        self.button(button, true)?;
        for i in 1..=6 {
            let t = i as f32 / 6.0;
            self.hover(from[0] + (to[0] - from[0]) * t, from[1] + (to[1] - from[1]) * t)?;
        }
        self.button(button, false)?;
        self.time += 0.6;
        self.step(vec![])
    }

    pub fn scroll(&mut self, dy: f32) -> Result<()> {
        let e = egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, dy), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown, modifiers: self.modifiers };
        self.step(vec![e])?;
        for _ in 0..12 {
            self.step(vec![])?;
        }
        Ok(())
    }

    pub fn key(&mut self, key: egui::Key) -> Result<()> {
        for pressed in [true, false] {
            let e = egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: self.modifiers };
            self.step(vec![e])?;
        }
        Ok(())
    }

    pub fn text(&mut self, s: &str) -> Result<()> {
        self.step(vec![egui::Event::Text(s.into())])
    }

    /// 画面上の1点の色（倍率1のとき）
    pub fn pixel(&mut self, x: u32, y: u32) -> Result<[u8; 3]> {
        let data = crate::bench::read(&self.shell.app.engine.gpu, &self.texture)?;
        let i = ((y * self.texture.width() + x) * 4) as usize;
        Ok([data[i], data[i + 1], data[i + 2]])
    }

    pub fn save(&mut self, path: &Path) -> Result<()> {
        self.settle()?;
        // 補助画面が現れる動きが終わるまで進める
        for _ in 0..15 {
            self.step(vec![])?;
        }
        crate::bench::save(&self.shell.app.engine.gpu, &self.texture, path)
    }
}

// ---- ウィンドウ ----

struct Running {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    state: egui_winit::State,
    shell: Shell,
}

struct Main {
    path: PathBuf,
    run: Option<Running>,
    error: Option<anyhow::Error>,
}

pub fn run(path: PathBuf) -> Result<()> {
    let events = EventLoop::new()?;
    events.set_control_flow(ControlFlow::Wait);
    let mut main = Main { path, run: None, error: None };
    events.run_app(&mut main)?;
    if let Some(e) = &main.error {
        // 画面を出せないまま終わると理由が分からないので、知らせてから終わる
        rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title("LightBIM を開けません").set_description(format!("{e:#}")).show();
    }
    main.error.map_or(Ok(()), Err)
}

impl Main {
    fn start(&self, el: &ActiveEventLoop) -> Result<Running> {
        let attributes = Window::default_attributes().with_title("LightBIM").with_inner_size(winit::dpi::LogicalSize::new(1320.0, 820.0));
        let window = Arc::new(el.create_window(attributes)?);
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let surface = instance.create_surface(window.clone())?;
        let gpu = Gpu::open(&instance, Some(&surface))?;
        let size = window.inner_size();
        let mut config = surface.get_default_config(&gpu.adapter, size.width.max(1), size.height.max(1)).context("この画面には描画できない")?;
        config.format = wgpu::TextureFormat::Bgra8Unorm;
        config.desired_maximum_frame_latency = 1; // 操作から表示までの遅れを減らす
        surface.configure(&gpu.device, &config);
        let limit = gpu.device.limits().max_texture_dimension_2d as usize;
        let shell = Shell::new(gpu, config.format, &self.path)?;
        let state = egui_winit::State::new(shell.ctx.clone(), ViewportId::ROOT, el, Some(window.scale_factor() as f32), None, Some(limit));
        Ok(Running { window, surface, config, state, shell })
    }
}

impl Running {
    fn redraw(&mut self, el: &ActiveEventLoop) {
        let device = self.shell.app.engine.gpu.device.clone();
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Occluded => return,
            _ => {
                self.surface.configure(&device, &self.config);
                self.window.request_redraw();
                return;
            }
        };
        let view = frame.texture.create_view(&Default::default());
        let input = self.state.take_egui_input(&self.window);
        let (out, delay) = self.shell.frame(input, &view, [self.config.width, self.config.height]);
        self.shell.app.engine.gpu.queue.present(frame);
        self.state.handle_platform_output(&self.window, out);
        if delay.is_zero() {
            self.window.request_redraw();
        } else {
            // 変化がなければ、次の入力まで描かない
            el.set_control_flow(Instant::now().checked_add(delay).map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
        }
    }
}

impl ApplicationHandler for Main {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.run.is_none() {
            match self.start(el) {
                Ok(r) => {
                    r.window.request_redraw();
                    self.run = Some(r);
                }
                Err(e) => {
                    self.error = Some(e);
                    el.exit();
                }
            }
        }
    }

    fn new_events(&mut self, _: &ActiveEventLoop, cause: StartCause) {
        if let (StartCause::ResumeTimeReached { .. }, Some(r)) = (cause, &self.run) {
            r.window.request_redraw();
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(r) = &mut self.run else { return };
        match event {
            WindowEvent::CloseRequested => return el.exit(),
            WindowEvent::RedrawRequested => return r.redraw(el),
            WindowEvent::Resized(s) => {
                (r.config.width, r.config.height) = (s.width.max(1), s.height.max(1));
                r.surface.configure(&r.shell.app.engine.gpu.device, &r.config);
                r.window.request_redraw();
            }
            // 隠れている間は描画を省くので、見えるようになったら描き直す
            WindowEvent::Occluded(false) => r.window.request_redraw(),
            _ => {}
        }
        if r.state.on_window_event(&r.window, &event).repaint {
            r.window.request_redraw();
        }
    }
}
