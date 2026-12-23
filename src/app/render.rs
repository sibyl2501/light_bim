//! レンダリングの画面。3Dの視点をそのまま使い、条件を変えるとすぐに計算し直す。

use super::App;
use crate::render::{Render, Settings, World};
use egui::{Color32, ComboBox, DragValue, Rect, RichText, Sense, Slider, Ui, pos2, vec2};
use glam::Vec2;
use std::time::{Duration, Instant};

pub struct Studio {
    pub settings: Settings,
    world: Option<(WorldKey, World)>,
    pub render: Option<Render>,
    /// 今の計算の元になった視点と条件
    made: Option<(crate::camera::Camera, Settings)>,
    image: Option<egui::TextureId>,
    /// 条件が最後に変わった時刻。操作が落ち着いてから計算を始める。
    changed: Instant,
    last: Option<(crate::camera::Camera, Settings, WorldKey)>,
    shown: Instant,
    error: Option<String>,
}

/// 形状を作り直す必要があるかの判断に使う値：モデルの版、隠す分類、表示する高さの範囲
type WorldKey = (u32, u32, Vec2);

const SIZES: [(&str, u32, u32); 6] = [
    ("1280 × 720", 1280, 720), ("1920 × 1080", 1920, 1080), ("3840 × 2160（4K）", 3840, 2160),
    ("1600 × 1200", 1600, 1200), ("1080 × 1350（縦）", 1080, 1350), ("2000 × 2000", 2000, 2000),
];
const QUALITY: [(&str, u32); 4] = [("下書き", 32), ("標準", 128), ("高品質", 512), ("最高", 2048)];
const CITIES: [(&str, f64, f64); 8] = [
    ("札幌", 43.06, 141.35), ("仙台", 38.27, 140.87), ("東京", 35.68, 139.77), ("名古屋", 35.18, 136.91),
    ("大阪", 34.69, 135.50), ("広島", 34.39, 132.46), ("福岡", 33.59, 130.40), ("那覇", 26.21, 127.68),
];
const SEASONS: [(&str, u32, u32); 4] = [("春分", 3, 21), ("夏至", 6, 21), ("秋分", 9, 23), ("冬至", 12, 22)];

impl Studio {
    pub fn new() -> Self {
        let now = Instant::now();
        Studio {
            settings: Settings { samples: 128, ..Default::default() },
            world: None, render: None, made: None, image: None, changed: now, last: None, shown: now, error: None,
        }
    }

    pub fn finished(&self) -> bool {
        self.render.as_ref().is_some_and(Render::finished)
    }
}

impl App {
    pub(super) fn studio(&mut self, ui: &mut Ui, renderer: &mut egui_wgpu::Renderer) {
        let Some(mut s) = self.windows.studio.take() else { return };
        self.progress(&mut s, ui.ctx(), renderer);
        let mut open = true;
        let ctx = ui.ctx().clone();
        egui::Window::new("レンダリング").open(&mut open).default_size([1080.0, 620.0]).default_pos([120.0, 80.0]).show(&ctx, |ui| {
            egui::Panel::left("studio").resizable(false).exact_size(236.0).show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| self.studio_panel(ui, &mut s));
            });
            egui::CentralPanel::default().show(ui, |ui| picture(ui, &s));
        });
        if open {
            self.windows.studio = Some(s);
        } else if let Some(id) = s.image {
            renderer.free_texture(&id);
        }
    }

    /// 計算を少し進める
    fn progress(&mut self, s: &mut Studio, ctx: &egui::Context, renderer: &mut egui_wgpu::Renderer) {
        let look = self.look(1);
        let key: WorldKey = (self.engine.scene.version, look.hidden, look.clip);
        // 露出だけの変更では計算し直さない
        let same = Settings { exposure: 0.0, ..s.settings.clone() };
        let now = (look.cam, same.clone(), key);
        if s.last.as_ref() != Some(&now) {
            s.last = Some(now);
            s.changed = Instant::now();
        }
        if s.world.as_ref().is_none_or(|w| w.0 != key) || s.made.as_ref() != Some(&(look.cam, same.clone())) {
            // 視点を動かしている間は待ち、止まってから始める
            let wait = Duration::from_millis(if s.render.is_none() { 0 } else { 250 });
            if s.changed.elapsed() < wait {
                ctx.request_repaint_after(Duration::from_millis(60));
                return;
            }
            if s.world.as_ref().is_none_or(|w| w.0 != key) {
                let ground = self.doc.data.sorted_levels().first().map_or(0.0, |l| l.1.z / 1000.0) as f32 - 0.02;
                match World::new(&self.engine.scene, &self.model, look.hidden, look.clip, ground) {
                    Ok(w) => s.world = Some((key, w)),
                    Err(e) => {
                        s.error = Some(format!("{e:#}"));
                        return;
                    }
                }
            }
            let Some((_, world)) = &s.world else { return };
            let render = Render::new(&self.engine.gpu, world, &look.cam, &s.settings);
            let (device, filter) = (&self.engine.gpu.device, wgpu::FilterMode::Linear);
            match s.image {
                Some(id) => renderer.update_egui_texture_from_wgpu_texture(device, &render.view, filter, id),
                None => s.image = Some(renderer.register_native_texture(device, &render.view, filter)),
            }
            (s.render, s.made, s.error) = (Some(render), Some((look.cam, same)), None);
        }
        let Some(r) = &mut s.render else { return };
        let exposed = r.settings.exposure != s.settings.exposure;
        if exposed {
            r.adjust(s.settings.exposure);
        }
        let more = r.advance(&self.engine.gpu, 12.0);
        // 途中経過は、はじめのうちは標本ごとに、その後は0.4秒ごとに見せる
        if exposed || more && (r.done <= 2 || r.finished() || s.shown.elapsed().as_millis() > 400) {
            r.develop(&self.engine.gpu);
            s.shown = Instant::now();
        }
        if !r.finished() {
            ctx.request_repaint();
        }
    }

    fn studio_panel(&mut self, ui: &mut Ui, s: &mut Studio) {
        if let Some(e) = &s.error {
            ui.label(RichText::new(e).color(Color32::from_rgb(190, 50, 50)));
        }
        if let Some(r) = &s.render {
        let part = r.done as f32 / r.settings.samples as f32;
        ui.add(egui::ProgressBar::new(part).text(if r.finished() { format!("完了　{:.0}秒", r.seconds) } else { format!("{} / {}", r.done, r.settings.samples) }));
        if ui.add_enabled(r.done > 0, egui::Button::new("画像を保存…")).clicked() {
            let name = format!("{}.png", crate::export::name(&self.doc.path));
            if let Some(p) = rfd::FileDialog::new().add_filter("PNG", &["png"]).set_file_name(name).save_file() {
                let text = match crate::bench::save(&self.engine.gpu, &r.texture, &p) {
                    Ok(()) => format!("保存しました：{}", p.display()),
                    Err(e) => format!("保存できません：{e:#}"),
                };
                self.say(text);
            }
        }
        }
        ui.separator();
        let o = &mut s.settings;
        let title = |ui: &mut Ui, t: &str| {
            ui.add_space(6.0);
            ui.label(RichText::new(t).strong());
        };
        let muted = |t: String| RichText::new(t).small().color(Color32::from_gray(110));
        ui.label(muted("3Dの視点、表示の範囲、隠した部材がそのまま使われます。切断して表示していれば、断面の画像になります。".into()));
        title(ui, "画像");
        let size = SIZES.iter().find(|v| (v.1, v.2) == (o.width, o.height)).map_or("", |v| v.0);
        ComboBox::from_id_salt("size").width(200.0).selected_text(size).show_ui(ui, |ui| {
            for (n, w, h) in SIZES {
                if ui.selectable_label(n == size, n).clicked() {
                    (o.width, o.height) = (w, h);
                }
            }
        });
        ui.horizontal(|ui| {
            for (n, v) in QUALITY {
                ui.selectable_value(&mut o.samples, v, n);
            }
        });
        ui.checkbox(&mut o.denoise, "ノイズを除去する");
        title(ui, "カメラ");
        ui.horizontal(|ui| {
            ui.label("レンズ");
            ui.add(Slider::new(&mut o.lens, 12.0..=85.0).suffix(" mm").step_by(1.0));
        });
        ui.checkbox(&mut o.upright, "縦の線を平行にそろえる").on_hover_text("見上げても、柱や壁が内側へ傾きません");
        ui.horizontal(|ui| {
            ui.label("明るさ");
            ui.add(Slider::new(&mut o.exposure, -3.0..=3.0).step_by(0.1).suffix(" 段"));
        });
        title(ui, "日時と場所");
        ui.horizontal(|ui| {
            for (n, m, d) in SEASONS {
                if ui.selectable_label((o.month, o.day) == (m, d), n).clicked() {
                    (o.month, o.day) = (m, d);
                }
            }
        });
        ui.horizontal(|ui| {
            ui.add(DragValue::new(&mut o.month).range(1..=12).suffix(" 月"));
            ui.add(DragValue::new(&mut o.day).range(1..=31).suffix(" 日"));
            let city = CITIES.iter().find(|c| (c.1, c.2) == (o.latitude, o.longitude)).map_or("ほか", |c| c.0);
            ComboBox::from_id_salt("city").width(64.0).selected_text(city).show_ui(ui, |ui| {
                for (n, a, b) in CITIES {
                    if ui.selectable_label(n == city, n).clicked() {
                        (o.latitude, o.longitude) = (a, b);
                    }
                }
            });
        });
        ui.add(Slider::new(&mut o.hour, 4.0..=20.0).step_by(0.25).custom_formatter(|v, _| format!("{}:{:02}", v as i32, (v.fract() * 60.0).round() as i32)));
        let (alt, az) = o.sun();
        ui.label(muted(if alt > 0.0 { format!("太陽の高度 {alt:.1}°　方位 {az:.1}°（北から東回り）") } else { "太陽は沈んでいます".into() }));
        ui.horizontal(|ui| {
            ui.label("北の向き");
            ui.add(DragValue::new(&mut o.north).speed(1.0).range(-180.0..=180.0).suffix("°")).on_hover_text("建物の上（+y）が、真北から東へ傾いている角度");
        });
        ui.horizontal(|ui| {
            ui.label("かすみ");
            ui.add(Slider::new(&mut o.haze, 0.2..=6.0).step_by(0.1).show_value(false));
        });
        title(ui, "見せ方");
        ui.checkbox(&mut o.lamps, "照明を点ける");
        ui.checkbox(&mut o.white, "白い模型にする");
    }
}

fn picture(ui: &mut Ui, s: &Studio) {
    let area = ui.available_rect_before_wrap().shrink(4.0);
    ui.allocate_rect(area, Sense::hover());
    let (Some(id), Some(r)) = (s.image, &s.render) else { return };
    let size = vec2(r.settings.width as f32, r.settings.height as f32);
    let k = (area.width() / size.x).min(area.height() / size.y);
    let rect = Rect::from_center_size(area.center(), size * k);
    let p = ui.painter_at(area);
    p.rect_filled(rect, 0.0, Color32::from_gray(60));
    if r.done > 0 {
        p.image(id, rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    }
}
