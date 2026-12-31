//! 作図面を1コマずつ描く処理。画面に出さずに同じ作図面を動かす Headless もこのファイルに置き、
//! 実際のクリックやキー入力と同じ流れで操作を試せるようにする。

use super::App;
use super::theme::style;
use crate::engine::Gpu;
use anyhow::Result;
use egui::{Context, RawInput, ViewportId};
use std::path::Path;
use std::time::{Duration, Instant};

/// 作図面1つ分。Swift の画面（native.rs）でも、画面に出さずに確認するときも、同じものを使う。
pub(super) struct Shell {
    pub ctx: Context,
    renderer: egui_wgpu::Renderer,
    pub app: App,
}

impl Shell {
    pub fn new(gpu: Gpu, format: wgpu::TextureFormat, path: &Path) -> Result<Self> {
        let ctx = Context::default();
        style(&ctx);
        let renderer = egui_wgpu::Renderer::new(&gpu.device, format, Default::default());
        let mut app = App::new(gpu, path)?;
        app.work.ctx = ctx.clone();
        Ok(Shell { ctx, renderer, app })
    }

    /// 1フレーム分のUIを処理して描く。次に描き直すまでの時間を返す。
    pub fn frame(&mut self, input: RawInput, target: &wgpu::TextureView, size: [u32; 2]) -> (egui::PlatformOutput, Duration) {
        // 1. 画面の部品を並べながら、操作を処理する
        let out = self.ctx.run_ui(input, |ui| self.app.ui(ui, &mut self.renderer));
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
        let shell = Shell::new(gpu, format, path)?;
        Ok(Headless { shell, texture, view, size: egui::vec2(w, h), scale, time: 0.0, modifiers: Default::default(), pointer: Default::default(), spent: [0.0; 2] })
    }

    pub fn app(&mut self) -> &mut App {
        &mut self.shell.app
    }

    /// Swift の画面と同じ指示を1つ実行し、1コマ進める。戻り値は Swift に返す内容。
    pub fn command(&mut self, v: serde_json::Value) -> Result<serde_json::Value> {
        let r = self.shell.app.command(&v)?;
        self.step(vec![])?;
        Ok(r)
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
