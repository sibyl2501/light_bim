//! egui の画面のウィンドウと入力。画面に出さずに同じUIを動かす Headless もこのファイルに置き、
//! 実際のクリックやキー入力と同じ流れで操作を試せるようにする。

use super::{App, Pace};
use super::pace::{Clock, Power};
use super::theme::style;
use crate::engine::Gpu;
use anyhow::{Context as _, Result};
use egui::{Context, RawInput, ViewportId};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};

/// egui の画面1つ分。ウィンドウで使うときも、画面に出さずに確認するときも、同じものを使う。
pub(super) struct Shell {
    pub ctx: Context,
    renderer: egui_wgpu::Renderer,
    pub app: App,
    /// 直前のフレームで画面に出した文字と、その位置（操作の自動確認用）
    texts: Option<Vec<(String, egui::Rect)>>,
}

/// 描く図形から、文字だけを取り出す
fn texts(shape: &egui::Shape, clip: egui::Rect, out: &mut Vec<(String, egui::Rect)>) {
    match shape {
        egui::Shape::Vec(v) => v.iter().for_each(|s| texts(s, clip, out)),
        egui::Shape::Text(t) => {
            let r = t.visual_bounding_rect();
            if clip.contains(r.center()) {
                out.push((t.galley.text().to_owned(), r));
            }
        }
        _ => {}
    }
}

impl Shell {
    pub fn new(gpu: Gpu, format: wgpu::TextureFormat, path: &Path) -> Result<Self> {
        let ctx = Context::default();
        style(&ctx);
        let renderer = egui_wgpu::Renderer::new(&gpu.device, format, Default::default());
        let mut app = App::new(gpu, path)?;
        app.work.ctx = ctx.clone();
        Ok(Shell { ctx, renderer, app, texts: None })
    }

    /// 1フレーム分のUIを処理して描く。次に描き直すまでの時間を返す。
    pub fn frame(&mut self, input: RawInput, target: &wgpu::TextureView, size: [u32; 2]) -> (egui::PlatformOutput, Duration) {
        // 1. 画面の部品を並べながら、操作を処理する
        let out = self.ctx.run_ui(input, |ui| self.app.ui(ui, &mut self.renderer));
        if let Some(list) = &mut self.texts {
            list.clear();
            out.shapes.iter().for_each(|s| texts(&s.shape, s.clip_rect, list));
        }
        // 2. 部品を三角形に分け、文字や絵の画像のうち、変わった所を GPU へ送る
        let jobs = self.ctx.tessellate(out.shapes, out.pixels_per_point);
        let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: size, pixels_per_point: out.pixels_per_point };
        let gpu = &self.app.engine.gpu;
        for (id, deltas) in &out.textures_delta.set {
            for delta in deltas {
                self.renderer.update_texture(&gpu.device, &gpu.queue, *id, delta);
            }
        }
        // 3. 三角形を画面に描く
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let extra = self.renderer.update_buffers(&gpu.device, &gpu.queue, &mut encoder, &jobs, &screen);
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(if super::theme::dark() { wgpu::Color { r: 0.1, g: 0.1, b: 0.105, a: 1.0 } } else { wgpu::Color::WHITE }), store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
            self.renderer.render(&mut pass.forget_lifetime(), &jobs, &screen);
        }
        gpu.send(extra.into_iter().chain([encoder.finish()]));
        for id in &out.textures_delta.free {
            self.renderer.free_texture(id);
        }
        let delay = out.viewport_output.get(&ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay);
        (out.platform_output, delay)
    }
}

// ---- 画面に出さない実行 ----

/// 画面に出さずに App を動かす。操作の自動確認と測定に使う。時刻は、実際の経過ではなく1コマ 1/60 秒ずつ進める。
pub struct Headless {
    shell: Shell,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    size: egui::Vec2,
    scale: f32,
    time: f64,
    pub modifiers: egui::Modifiers,
    pointer: egui::Pos2,
    /// 直前のコマで、GPU に命令を送り終えるまでと、GPU の完了までの時間（ミリ秒）
    pub spent: [f32; 2],
}

impl Headless {
    pub fn new(path: &Path, w: f32, h: f32, scale: f32) -> Result<Self> {
        let gpu = Gpu::headless()?;
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let texture = gpu.target((w * scale) as u32, (h * scale) as u32, format);
        let view = texture.create_view(&Default::default());
        let mut shell = Shell::new(gpu, format, path)?;
        shell.texts = Some(vec![]);
        Ok(Headless { shell, texture, view, size: egui::vec2(w, h), scale, time: 0.0, modifiers: Default::default(), pointer: Default::default(), spent: [0.0; 2] })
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
        let from = Instant::now();
        self.shell.frame(input, &self.view, [self.texture.width(), self.texture.height()]);
        self.spent[0] = from.elapsed().as_secs_f32() * 1e3;
        let done = self.shell.app.engine.gpu.wait();
        self.spent[1] = from.elapsed().as_secs_f32() * 1e3;
        done
    }

    /// 読み込みなどが終わるまで進める
    pub fn settle(&mut self) -> Result<()> {
        let from = Instant::now();
        while from.elapsed() < Duration::from_secs(20) {
            self.step(vec![])?;
            if self.shell.app.panes.iter().all(|p| !p.busy()) && !self.shell.app.working() {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        for _ in 0..3 {
            self.step(vec![])?;
        }
        Ok(())
    }

    /// カーソルを動かす
    pub fn hover(&mut self, x: f32, y: f32) -> Result<()> {
        self.pointer = egui::pos2(x, y);
        self.step(vec![egui::Event::PointerMoved(self.pointer)])
    }

    /// カーソルの位置で、ボタンを押すか離す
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

    pub fn double_click(&mut self, x: f32, y: f32) -> Result<()> {
        self.hover(x, y)?;
        for pressed in [true, false, true, false] {
            self.button(egui::PointerButton::Primary, pressed)?;
        }
        self.time += 0.6;
        self.step(vec![])
    }

    /// 画面に出ている文字の位置。同じ文字がいくつもあるときは、上から n 番目（0から数える）。
    pub fn find(&self, text: &str, n: usize) -> Result<egui::Rect> {
        let mut list: Vec<egui::Rect> = self.shell.texts.iter().flatten().filter(|t| t.0 == text).map(|t| t.1).collect();
        list.sort_by(|a, b| a.top().total_cmp(&b.top()).then(a.left().total_cmp(&b.left())));
        list.get(n).copied().with_context(|| format!("画面に「{text}」がない"))
    }

    /// ボタンを押したまま from から to まで動かす。途中の位置も通るように、6回に分ける。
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

    /// トラックパッドの2本指を動かす
    pub fn swipe(&mut self, dx: f32, dy: f32) -> Result<()> {
        let modifiers = self.modifiers;
        let e = |phase, delta| egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta, phase, source: egui::MouseWheelSource::Trackpad, modifiers };
        self.step(vec![e(egui::TouchPhase::Start, egui::Vec2::ZERO)])?;
        for _ in 0..6 {
            self.step(vec![e(egui::TouchPhase::Move, egui::vec2(dx, dy) / 6.0)])?;
        }
        self.step(vec![e(egui::TouchPhase::End, egui::Vec2::ZERO)])?;
        self.step(vec![])
    }

    pub fn pinch(&mut self, factor: f32) -> Result<()> {
        self.step(vec![egui::Event::Zoom(factor)])
    }

    /// 2本指のダブルタップ
    pub fn smart_tap(&mut self) -> Result<()> {
        self.app().control.smart = true;
        self.step(vec![])
    }

    /// 押したまま動かす。離さない。
    pub fn hold(&mut self, from: [f32; 2], to: [f32; 2]) -> Result<()> {
        self.hover(from[0], from[1])?;
        self.button(egui::PointerButton::Primary, true)?;
        for i in 1..=6 {
            let t = i as f32 / 6.0;
            self.hover(from[0] + (to[0] - from[0]) * t, from[1] + (to[1] - from[1]) * t)?;
        }
        Ok(())
    }

    pub fn release(&mut self) -> Result<()> {
        self.button(egui::PointerButton::Primary, false)?;
        self.time += 0.6;
        self.step(vec![])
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
        let data = self.pixels()?;
        let i = ((y * self.texture.width() + x) * 4) as usize;
        Ok([data[i], data[i + 1], data[i + 2]])
    }

    /// 今の画面の画素。左上から順に、1画素につき4つの値を並べる。
    pub fn pixels(&self) -> Result<Vec<u8>> {
        crate::bench::read(&self.shell.app.engine.gpu, &self.texture)
    }

    /// 読み込みと動きが終わるのを待って、画面を画像に保存する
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

/// 開いているウィンドウと、その描画に使うもの
struct Running {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    state: egui_winit::State,
    shell: Shell,
    clock: Clock,
    power: Power,
    /// 描き直しを予約した時刻
    wake: Option<Instant>,
    /// 動作の確認で、この点（m）を中心に3Dを回し続ける
    orbit: Option<glam::Vec3>,
    /// 描き直しの処理を呼ばれた回数と、実際に描いた回数
    calls: [u32; 2],
}

/// イベントの待ち受けを、外から再開させる理由
enum Wake {
    /// 動作の確認で、一定の間隔で送られる合図
    Tick,
    /// 別のスレッドが描き直しを要求した
    Repaint,
}

/// このアプリが使ったCPU時間（秒）
fn cpu_time() -> f32 {
    // 結果を書き込む領域を渡すだけの呼び出し
    let u = unsafe {
        let mut u: libc::rusage = std::mem::zeroed();
        libc::getrusage(libc::RUSAGE_SELF, &mut u);
        u
    };
    let s = |t: libc::timeval| t.tv_sec as f32 + t.tv_usec as f32 * 1e-6;
    s(u.ru_utime) + s(u.ru_stime)
}

/// winit から呼ばれる処理の本体。ウィンドウは、準備ができたと知らされてから開く（run）。
struct Main {
    path: PathBuf,
    events: EventLoopProxy<Wake>,
    /// 動作の確認で、次に行う操作
    trial: Option<Trial>,
    run: Option<Running>,
    error: Option<anyhow::Error>,
}

/// 実際のウィンドウを開き、レンダリングの進み方と、描き直しの回数、CPUの使用量を測る。
/// 見えている間、最小化している間、3Dを回している間を順に試す。
struct Trial {
    start: Instant,
    step: usize,
    /// 測り始めた時刻と、そのときの標本の数、CPU時間
    mark: (Instant, f32, f32),
}

impl Trial {
    /// (始まる時刻（秒）, 測る区間の名前)
    const STEPS: [(f32, &str); 9] = [(1.0, ""), (3.0, ""), (7.0, "表示中"), (9.0, ""), (15.0, "最小化中"), (18.0, "戻した後"), (22.0, "回転中（常に滑らか）"), (23.0, ""), (27.0, "回転中（自動）")];

    /// STEPS の順に、表示・最小化・回転を切り替えながら、計算の進みと描き直しの回数を測る（window-test）
    fn tick(&mut self, r: &mut Running, el: &ActiveEventLoop) {
        let Some(&(at, name)) = Self::STEPS.get(self.step) else { return el.exit() };
        if self.start.elapsed().as_secs_f32() < at {
            return;
        }
        let app = &mut r.shell.app;
        let now = app.windows.studio.as_ref().and_then(|s| s.render.as_ref()).map_or(0.0, |r| r.progress());
        if !name.is_empty() {
            let time = self.mark.0.elapsed().as_secs_f32();
            println!("{name}: {time:.1}秒で {:.1} 標本（1秒に {:.1}）、描き直し 1秒に {:.1}コマ（呼び出し {:.0}回）、CPU {:.0}%",
                now - self.mark.1, (now - self.mark.1) / time, r.calls[1] as f32 / time, r.calls[0] as f32 / time, (cpu_time() - self.mark.2) / time * 100.0);
        }
        // STEPS の番号ごとの操作：0 レンダリングを始める、2 最小化する、4 元に戻す、5 と 7 視点を回し続ける、6 回すのをやめる
        match self.step {
            0 => {
                app.run(super::Action::Render);
                if let Some(s) = &mut app.windows.studio {
                    s.settings.samples = 1_000_000;
                }
                r.window.request_redraw();
            }
            2 => r.window.set_minimized(true),
            4 => r.window.set_minimized(false),
            5 | 7 => {
                app.run(super::Action::Layout(super::Layout::Space));
                app.control.pace = if self.step == 5 { Pace::Full } else { Pace::Auto };
                let cam = app.panes[1].cam;
                r.orbit = Some(cam.eye + cam.axes().0 * 40.0);
                r.touch();
                r.window.request_redraw();
            }
            6 => r.orbit = None,
            _ => {}
        }
        self.mark = (Instant::now(), now, cpu_time());
        r.calls = [0; 2];
        self.step += 1;
    }
}

/// 編集画面を開く。trial なら、レンダリングの進み方を測って閉じる。
pub fn run(path: PathBuf, trial: bool) -> Result<()> {
    let mut builder = EventLoop::<Wake>::with_user_event();
    #[cfg(target_os = "macos")]
    if trial {
        // 使っているアプリの前に出ないようにする
        use winit::platform::macos::EventLoopBuilderExtMacOS;
        builder.with_activate_ignoring_other_apps(false);
    }
    let events = builder.build()?;
    events.set_control_flow(ControlFlow::Wait);
    let now = Instant::now();
    if trial {
        // 画面の描き直しに頼らず、一定の間隔で確かめる
        let wake = events.create_proxy();
        std::thread::spawn(move || while wake.send_event(Wake::Tick).is_ok() { std::thread::sleep(Duration::from_millis(250)) });
    }
    let mut main = Main { path, events: events.create_proxy(), trial: trial.then_some(Trial { start: now, step: 0, mark: (now, 0.0, 0.0) }), run: None, error: None };
    events.run_app(&mut main)?;
    if let Some(e) = &main.error {
        // 画面を出せないまま終わると理由が分からないので、知らせてから終わる
        rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title("LightBIM を開けません").set_description(format!("{e:#}")).show();
    }
    main.error.map_or(Ok(()), Err)
}

impl Main {
    /// ウィンドウを開き、GPUと画面を用意する
    fn start(&self, el: &ActiveEventLoop) -> Result<Running> {
        let attributes = Window::default_attributes().with_title("LightBIM").with_inner_size(winit::dpi::LogicalSize::new(1320.0, 820.0));
        // 確認のときは、使っているアプリからフォーカスを奪わずに、見える所に出す
        let attributes = if self.trial.is_some() { attributes.with_active(false).with_window_level(winit::window::WindowLevel::AlwaysOnTop) } else { attributes };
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
        let mut shell = Shell::new(gpu, config.format, &self.path)?;
        shell.app.remember(super::gestures::settings_file());
        let state = egui_winit::State::new(shell.ctx.clone(), ViewportId::ROOT, el, Some(window.scale_factor() as f32), None, Some(limit));
        // 図面の書き出しなど、別のスレッドから要求されたときも描き直す。画面の処理からの要求は、描いた後にまとめて受け取る。
        let (events, main) = (self.events.clone(), std::thread::current().id());
        shell.ctx.set_request_repaint_callback(move |_| {
            if std::thread::current().id() != main {
                let _ = events.send_event(Wake::Repaint);
            }
        });
        Ok(Running { window, surface, config, state, shell, clock: Clock::new(Instant::now()), power: Power::default(), wake: None, orbit: None, calls: [0; 2] })
    }
}

impl Running {
    /// 操作があった。抑えるかどうかを、必要なら切り替える。
    fn touch(&mut self) {
        let now = Instant::now();
        let slow = match self.shell.app.control.pace {
            Pace::Auto => self.shell.app.rendering().is_some() || self.power.tight(now),
            Pace::Full => false,
            Pace::Half => true,
        };
        self.clock.touch(now, slow);
    }

    /// 時刻 t に描き直す。抑えている間は、次のコマの時刻まで待つ。
    fn ask(&mut self, el: &ActiveEventLoop, t: Instant) {
        let t = self.clock.at(t);
        if t <= Instant::now() {
            self.window.request_redraw();
        } else if self.wake.is_none_or(|w| t < w) {
            self.wake = Some(t);
            el.set_control_flow(ControlFlow::WaitUntil(t));
        }
    }

    /// 1コマ描く。次に描く時刻が決まっていれば、それまでスレッドを待機させる。
    fn redraw(&mut self, el: &ActiveEventLoop) {
        self.calls[0] += 1;
        // 過ぎた予約を残すと、隠れている間、待たずに再開され続ける
        self.wake = None;
        el.set_control_flow(ControlFlow::Wait);
        let start = Instant::now();
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Occluded => return,
            _ => {
                self.shell.app.engine.gpu.configure(&self.surface, &self.config);
                self.window.request_redraw();
                return;
            }
        };
        let view = frame.texture.create_view(&Default::default());
        if let Some(pivot) = self.orbit {
            super::gestures::orbit(&mut self.shell.app.panes[1].cam, pivot, egui::vec2(3.0, 0.0));
            self.shell.app.control.touched = start;
        }
        self.shell.app.control.slow = self.clock.slow;
        self.clock.drew(start);
        self.calls[1] += 1;
        let input = self.state.take_egui_input(&self.window);
        let (out, delay) = self.shell.frame(input, &view, [self.config.width, self.config.height]);
        self.shell.app.engine.gpu.queue.present(frame);
        self.state.handle_platform_output(&self.window, out);
        let now = Instant::now();
        if delay.is_zero() || self.orbit.is_some() {
            self.clock.moving(now);
            self.ask(el, now);
        } else if let Some(t) = now.checked_add(delay) {
            self.ask(el, t);
        }
        // どちらでもなければ、次の入力まで描かない
    }
}

impl ApplicationHandler<Wake> for Main {
    /// 起動したときに呼ばれる。ウィンドウは、ここで初めて作れる。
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
        if let (StartCause::ResumeTimeReached { .. }, Some(r)) = (cause, &mut self.run) {
            r.window.request_redraw();
        }
    }

    fn user_event(&mut self, el: &ActiveEventLoop, wake: Wake) {
        let Some(r) = &mut self.run else { return };
        match (wake, &mut self.trial) {
            (Wake::Tick, Some(t)) => t.tick(r, el),
            _ => r.ask(el, Instant::now()),
        }
    }

    /// ウィンドウのイベント（大きさの変更、入力、隠れたかどうか）を処理する
    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(r) = &mut self.run else { return };
        match event {
            WindowEvent::CloseRequested => return el.exit(),
            WindowEvent::RedrawRequested => return r.redraw(el),
            WindowEvent::Resized(s) => {
                (r.config.width, r.config.height) = (s.width.max(1), s.height.max(1));
                r.shell.app.engine.gpu.configure(&r.surface, &r.config);
                r.window.request_redraw();
            }
            // 隠れている間は描画を省くので、見えるようになったら描き直す
            WindowEvent::Occluded(false) => r.window.request_redraw(),
            WindowEvent::Focused(on) => r.shell.app.front(on),
            WindowEvent::DoubleTapGesture { .. } => {
                r.shell.app.control.smart = true;
                r.window.request_redraw();
            }
            _ => {}
        }
        if r.state.on_window_event(&r.window, &event).repaint {
            r.touch();
            r.ask(el, Instant::now());
        }
    }
}
