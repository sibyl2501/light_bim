//! 「レンダリング」のタブ。3Dの視点で始め、計算している間は視点を固定する。

use super::App;
use super::later::{Got, Later};
use super::theme::{CANVAS, RED, act, choice, heading, main_act, muted, option, right, row};
use super::viewport::Drag;
use crate::render::{Render, Settings, Stock, Tone, Worker, World, town};
use egui::{Color32, ComboBox, DragValue, Frame, Margin, Rect, RichText, Sense, Slider, Ui, pos2, vec2};
use glam::Vec2;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// 「レンダリング」のタブの状態
pub struct Studio {
    pub settings: Settings,
    pub(super) world: Held,
    pub render: Option<Worker>,
    /// 今の計算の元になった視点と条件
    made: Option<(crate::camera::Camera, Settings)>,
    image: Option<egui::TextureId>,
    /// 条件が最後に変わった時刻。操作が落ち着いてから計算を始める。
    changed: Instant,
    last: Option<(crate::camera::Camera, Settings, WorldKey)>,
    /// 計算が終わったことを、画面の側で確かめたか
    told: bool,
    /// 計算の終わった画像を、このタブで見たか
    seen: bool,
    /// 今の画像を、ファイルに保存したか、コピーした
    kept: bool,
    /// 画像の大きさを数値で決める
    free: bool,
    /// 残り時間を見積もるための、少し前からの進み具合：(時刻, 終わった標本の数)
    pace: VecDeque<(Instant, f32)>,
    /// 開始のボタンが押されて、まだ計算を始めていない（Swift の画面）。中身は、押したときの視点。
    go: Option<crate::camera::Camera>,
    /// 今の画像が、今の視点や設定と違う
    stale: bool,
    /// 計算を始めたときの、モデルの更新の回数（隠すか出しただけの回数を除く）
    base: u32,
    error: Option<String>,
    /// ほかのタブを見ている間に保存しておく、この画像の視点
    pub(super) sight: Option<super::Sight>,
}

/// 形状を作り直す必要があるかの判断に使う値：モデルの更新の回数、隠す分類、表示する高さの範囲、街の外側の種類
pub(super) type WorldKey = ((u32, u32), u32, Vec2, u32);
/// 使っている形状と、その条件。作れなかったときは、その理由。
pub(super) type Held = Option<(WorldKey, Result<Arc<World>, String>)>;

/// 画像の大きさの選択肢：名前、幅、高さ（画素）
const SIZES: [(&str, u32, u32); 11] = [
    ("1280 × 720", 1280, 720), ("1920 × 1080", 1920, 1080), ("2560 × 1440", 2560, 1440), ("3840 × 2160（4K）", 3840, 2160),
    ("1600 × 1200", 1600, 1200), ("1080 × 1350（縦）", 1080, 1350), ("1080 × 1920（縦）", 1080, 1920), ("2000 × 2000", 2000, 2000),
    ("A4 横（300dpi）", 3508, 2480), ("A4 縦（300dpi）", 2480, 3508), ("A3 横（200dpi）", 3307, 2339),
];
/// 数値で決める大きさの範囲（画素）と、全体の画素の数の上限。1画素の計算に約50バイト使うので、上限でも約600MBに収まる。
const SIDE: (f64, f64) = (64.0, 5000.0);
const PIXELS: f64 = 12e6;
/// 品質の選択肢：名前と、1画素あたりの標本の数
const QUALITY: [(&str, u32); 4] = [("下書き", 32), ("標準", 128), ("高品質", 512), ("最高", 2048)];
/// 場所の選択肢：名前、緯度、経度
const CITIES: [(&str, f64, f64); 8] = [
    ("札幌", 43.06, 141.35), ("仙台", 38.27, 140.87), ("東京", 35.68, 139.77), ("名古屋", 35.18, 136.91),
    ("大阪", 34.69, 135.50), ("広島", 34.39, 132.46), ("福岡", 33.59, 130.40), ("那覇", 26.21, 127.68),
];
/// 季節の選択肢：名前、月、日
const SEASONS: [(&str, u32, u32); 4] = [("春分", 3, 21), ("夏至", 6, 21), ("秋分", 9, 23), ("冬至", 12, 22)];

/// 街の外側に並べる想像の建物の種類
const TOWNS: [(u32, &str); 3] = [(town::NONE, "なし"), (town::LOW, "低い街並み"), (town::HIGH, "高い街並み")];
const TOWN_HELP: &str = "建物の範囲の外に、背景として想像の建物を並べます。実在の建物ではなく、モデルにも加わりません。日当たりや明るさの計算にも影響しません";

/// 時刻のつまみの範囲
pub(super) const HOURS: std::ops::RangeInclusive<f64> = 0.0..=23.75;

/// 画面で使う、かすみと鮮やかさの初期値。遠くまで見える街並みが白っぽくならない値にしてある。
pub(super) const HAZE: f64 = 0.2;
pub(super) const VIVID: f32 = 1.25;

impl Studio {
    /// site は、取り込んだ IFC の敷地
    pub fn new(site: Option<&crate::doc::Site>, town: u32) -> Self {
        let now = Instant::now();
        let mut settings = Settings { samples: 128, clouds: 0.45, haze: HAZE, vivid: VIVID, dusk: Some(true), town, upright: false, ..Default::default() };
        crate::render::sights::locate(&mut settings, site);
        Studio {
            settings,
            world: None, render: None, made: None, image: None, changed: now, last: None, told: false, seen: false, kept: false, free: false, pace: VecDeque::new(), go: None, stale: true, base: 0, error: None, sight: None,
        }
    }

    pub fn finished(&self) -> bool {
        self.render.as_ref().is_some_and(Worker::finished)
    }

    /// 計算している途中か
    pub fn busy(&self) -> bool {
        self.go.is_some() || self.render.as_ref().is_some_and(|r| !r.finished())
    }

    /// 形状ができるのを待っているか。shown は、このタブを見ているか。
    pub(super) fn wants(&self, shown: bool) -> bool {
        self.go.is_some() || shown && self.stale
    }

    /// 残り時間の目安（秒）。始めてすぐで、速さが分からないうちは None。
    fn left(&self) -> Option<f32> {
        let r = self.render.as_ref().filter(|r| !r.finished())?;
        let (a, b) = (self.pace.front()?, self.pace.back()?);
        let (time, done) = ((b.0 - a.0).as_secs_f32(), b.1 - a.1);
        (time > 2.0 && done > 0.0).then(|| (r.samples() as f32 - r.progress()).max(0.0) * time / done)
    }

    /// 残り時間の表示。細かい値は当てにならず、変わり続けて読みにくいので、大きな刻みで示す。
    pub(super) fn left_text(&self) -> String {
        match self.left() {
            None => String::new(),
            Some(s) if s < 55.0 => format!("　残り約{}秒", ((s / 5.0).ceil() * 5.0).max(5.0)),
            Some(s) if s < 3600.0 => format!("　残り約{}分", (s / 60.0).round().max(1.0)),
            Some(s) => format!("　残り約{:.1}時間", s / 3600.0),
        }
    }

    /// 計算の途中か、終わった画像をまだ見ていない
    pub(super) fn unseen(&self) -> bool {
        self.go.is_some() || self.render.is_some() && !(self.finished() && self.seen)
    }

    /// 今の画像に使う明るさ。夜の暗さは、つまみの今の時刻ではなく、画像を計算した時刻で決める。
    fn tone(&self) -> Tone {
        let made = self.made.as_ref().map_or(&self.settings, |m| &m.1);
        Tone { dusk: if self.settings.dusk == Some(true) { made.night() } else { 0.0 }, ..self.settings.tone() }
    }

    /// 計算のスレッドに、明るさと、途中経過を見せるかを伝える。計算は別のスレッドで進むので、進み具合を次に確かめる時刻も決める。
    fn follow(&mut self, ctx: &egui::Context, watched: bool) {
        let Some(r) = &self.render else { return };
        if !r.finished() && self.pace.back().is_none_or(|p| p.0.elapsed() > Duration::from_millis(500)) {
            self.pace.push_back((Instant::now(), r.progress()));
            // 途中で速さが変わっても合うように、最近の20秒だけを使う
            while self.pace.len() > 2 && self.pace[1].0.elapsed() > Duration::from_secs(20) {
                self.pace.pop_front();
            }
        }
        let waiting = r.order(self.tone(), false, watched);
        if waiting {
            ctx.request_repaint_after(Duration::from_millis(16));
        } else if !r.finished() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }
}

impl App {
    /// held を条件 key の形状に替える。別のスレッドで作るので、できるまでは None を返す。
    /// 1つずつ作り、作っている間に条件が変わったら、できてから今の条件で作り直す。
    pub(super) fn stage<'a>(&mut self, key: WorldKey, held: &'a mut Held) -> Option<&'a Result<Arc<World>, String>> {
        while held.as_ref().is_none_or(|h| h.0 != key) {
            // もう一方の画面が同じ条件のものを使っていれば、それを共有する
            if let Some(w) = self.work.world.as_ref().filter(|w| w.0 == key).and_then(|w| w.1.upgrade()) {
                *held = Some((key, Ok(w)));
                break;
            }
            if self.work.stage.is_none() {
                // 視点の候補を選ぶときにも形状を作るので、終わるのを待って、それを使う
                if self.work.views.is_some() {
                    return None;
                }
                let old = held.take().and_then(|h| h.1.ok());
                let (stock, gpu) = (Stock::new(&self.engine.scene, &self.model, key.1, key.2, self.floor(), key.3), self.engine.gpu.clone());
                self.work.stage = Some((key, Later::start(&self.work.ctx, move || stock.send(&gpu, old))));
            }
            let (of, l) = self.work.stage.as_ref()?;
            let made = match l.get(Duration::ZERO) {
                Got::Yet => return None,
                Got::Done(r) => r.map(Arc::new).map_err(|e| format!("{e:#}")),
                Got::Lost => Err("形状を準備する途中で問題が起きました".into()),
            };
            if let Ok(w) = &made {
                self.work.world = Some((*of, Arc::downgrade(w)));
            }
            *held = Some((*of, made));
            self.work.stage = None;
        }
        held.as_ref().map(|h| &h.1)
    }

    /// 「レンダリング」のタブを表示する。左右の設定の欄は egui の画面でだけ出し、Swift の画面では render_page が並べる。
    /// 途中で self のほかの処理も呼ぶので、studio をいったん取り出し、最後に戻す。
    pub(super) fn studio(&mut self, ui: &mut Ui, renderer: &mut egui_wgpu::Renderer) {
        let Some(mut s) = self.windows.studio.take() else { return };
        let frame = Frame::new().fill(ui.visuals().panel_fill).inner_margin(Margin::symmetric(16, 0));
        if !self.native {
            egui::Panel::right("studio").resizable(false).exact_size(278.0).frame(frame).show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    self.studio_panel(ui, &mut s);
                    ui.add_space(16.0);
                });
            });
        }
        egui::CentralPanel::default().frame(Frame::new().fill(super::theme::pick(CANVAS, egui::Color32::from_gray(38))).inner_margin(20)).show(ui, |ui| self.picture(ui, renderer, &mut s));
        self.windows.studio = Some(s);
    }

    /// ほかのタブを見ている間の処理。計算を続け、建物が変わったら、古くなった画像と形状を捨てる。
    pub(super) fn rest(&mut self, ctx: &egui::Context, renderer: &mut egui_wgpu::Renderer) {
        if self.layout == super::Layout::Render {
            return;
        }
        // 開始を押した直後に離れても、形状の準備と計算を続ける
        if self.windows.studio.as_ref().is_some_and(|s| s.go.is_some()) {
            let Some(mut s) = self.windows.studio.take() else { return };
            // 今の3Dの視点ではなく、開始を押したときの視点で計算する
            let now = self.sight();
            if let Some(v) = s.sight {
                self.see(v);
            }
            self.progress(&mut s, ctx, renderer);
            self.see(now);
            self.windows.studio = Some(s);
        }
        // 部材を隠すか出したり、時刻に合わせて動かしたりしただけなら、できた画像は残す
        let version = self.engine.scene.edits();
        let Some(s) = self.windows.studio.as_mut() else { return };
        // 計算を始めずに離れたら、3Dの表示から引き継いだ形状を捨てる
        if s.render.is_none() && s.go.is_none() {
            s.world = None;
        }
        if s.world.is_some() && s.base != version {
            (s.world, s.render, s.made) = (None, None, None);
            if let Some(id) = s.image.take() {
                renderer.free_texture(&id);
            }
            return;
        }
        // 操作している間は1回の計算を短くして、画面の動きを優先する
        if let Some(r) = s.render.as_ref().filter(|_| self.control.touched.elapsed() < Duration::from_millis(50)) {
            r.yield_for(Duration::from_millis(300), self.control.slow);
        }
        s.follow(ctx, false);
        if s.finished() && !std::mem::replace(&mut s.told, true) {
            self.say("レンダリングが終わりました");
        }
    }

    /// ピントの距離（m）。決めていなければ、画面の中央に写る物までの距離。
    fn focal(&self, s: &Settings) -> f32 {
        if s.focus > 0.0 || s.blur <= 0.0 { s.focus } else { crate::render::center_distance(&self.engine.scene, &self.model, &self.look(1)) }
    }

    /// ほかのアプリに移ったか、戻ってきた
    pub fn front(&mut self, on: bool) {
        self.away = !on;
        if let Some(r) = self.windows.studio.as_ref().and_then(|s| s.render.as_ref()) {
            r.away(!on);
        }
    }

    /// ほかのタブで進めている計算の、終わった標本数と全体
    pub(super) fn rendering(&self) -> Option<(u32, u32)> {
        let r = self.windows.studio.as_ref().filter(|_| self.layout != super::Layout::Render)?.render.as_ref()?;
        (!r.finished()).then_some((r.done(), r.samples()))
    }

    /// 3Dのタブと違う視点になっているときに、どちらかへそろえる操作を出す
    fn match_view(&mut self, ui: &mut Ui) {
        let Some(space) = self.parked else { return };
        let now = self.sight();
        // 3Dを一度も表示していなければ、どちらも全体表示とみなして比べる
        let same = if space.fitted { space.same(&now) } else { now.home == Some(now.cam) };
        if same {
            ui.label(muted("3Dのタブと同じ視点です。"));
            return;
        }
        ui.label(muted("3Dのタブとは違う視点です。"));
        ui.horizontal(|ui| {
            if ui.add(act("3Dの視点で作り直す")).on_hover_text("3Dのタブの視点、表示の範囲、隠した部材に合わせて、計算し直します").clicked() {
                self.see(space);
            }
            if ui.add(act("3Dをこの視点にする")).on_hover_text("この画像の視点を3Dのタブに移します").clicked() {
                self.parked = Some(now);
            }
        });
    }

    /// 画像。その上でのドラッグと拡大で、3Dの視点を動かせる。動かしている間は3Dの表示を見せる。
    fn picture(&mut self, ui: &mut Ui, renderer: &mut egui_wgpu::Renderer, s: &mut Studio) {
        let area = ui.available_rect_before_wrap();
        let size = vec2(s.settings.width as f32, s.settings.height as f32);
        let k = (area.width() / size.x).min(area.height() / size.y).max(0.01);
        let rect = Rect::from_center_size(area.center(), size * k);
        self.panes[1].rect = rect;
        if !self.panes[1].fitted {
            self.fit_pane(1, super::Cover::default());
        }
        let r = ui.interact(rect, ui.scope_id().with("picture"), Sense::click_and_drag());
        // 計算している間は視点を固定する。動かすと画像と視点が合わなくなるので、先に中止してもらう。
        if let Some(cam) = s.go.or(s.made.as_ref().map(|m| m.0)).filter(|_| self.native && s.busy()) {
            self.panes[1].cam = cam;
            let tried = ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Zoom(_) | egui::Event::MouseWheel { .. })));
            if r.drag_started() || std::mem::take(&mut self.control.smart) || r.contains_pointer() && tried {
                self.say("計算している間は、視点を動かせません。動かすときは「中止」を押してください");
            }
        } else {
            self.navigate(ui, &r, 1);
        }
        // ここでは部材を選ばないので、範囲選択の代わりに視点を平行に動かす
        if matches!(self.panes[1].drag, Some(Drag::Box(_))) {
            let screen = self.screen(1);
            self.panes[1].drag = Some(Drag::Pan(self.depth(&screen, rect.center())));
        }
        if r.drag_stopped() {
            self.panes[1].drag = None;
        }
        if r.hovered() && self.walking(ui) && !(self.native && s.busy()) {
            ui.ctx().request_repaint();
        }
        self.progress(s, ui.ctx(), renderer);
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, Color32::from_gray(200));
        let current = s.made.as_ref().is_some_and(|m| m.0 == self.panes[1].cam);
        match (s.image, &s.render) {
            (Some(id), Some(r)) if r.done() > 0 && current => {
                // 3Dは画像に隠れるので、影の画像などのメモリを空ける
                self.engine.dim();
                p.image(id, rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            }
            _ => {
                // レンズで変わる画角に合わせて、3Dの表示を拡大か縮小して重ねる。縦の線をそろえる設定も反映する。
                let k = (crate::camera::FOV_Y / 2.0).tan() * s.settings.lens / 12.0;
                let cam = self.panes[1].cam;
                if s.settings.upright {
                    self.panes[1].cam = cam.upright();
                }
                self.paint(ui, renderer, 1, rect, Rect::from_center_size(rect.center(), rect.size() * k));
                self.panes[1].cam = cam;
            }
        }
    }

    /// 計算を少し進める
    fn progress(&mut self, s: &mut Studio, ctx: &egui::Context, renderer: &mut egui_wgpu::Renderer) {
        let look = self.look(1);
        let key: WorldKey = (self.engine.scene.state(), look.hidden, look.clip, s.settings.town);
        // 明るさや鮮やかさだけの変更では計算し直さない
        let same = Settings { exposure: 0.0, glow: 0.0, vivid: 1.0, dusk: None, ..s.settings.clone() };
        let now = (look.cam, same.clone(), key);
        if s.last.as_ref() != Some(&now) {
            s.last = Some(now);
            s.changed = Instant::now();
        }
        s.stale = s.world.as_ref().is_none_or(|w| w.0 != key) || s.made.as_ref() != Some(&(look.cam, same.clone()));
        // Swift の画面では、開始のボタンを押すまで計算しない
        if if self.native { s.go.is_some() } else { s.stale } {
            // 視点を動かしている間は待ち、止まってから始める
            let wait = Duration::from_millis(if s.render.is_none() { 0 } else { 250 });
            if s.go.is_none() && s.changed.elapsed() < wait {
                // どうせ作り直すので、その間は前の計算を止めておく
                if let Some(r) = &s.render {
                    r.order(s.tone(), true, true);
                }
                ctx.request_repaint_after(Duration::from_millis(60));
                return;
            }
            s.base = self.engine.scene.edits();
            let world = match self.stage(key, &mut s.world) {
                None => {
                    // 形状ができるまで、前の計算を止めておく
                    if let Some(r) = &s.render {
                        r.order(s.tone(), true, true);
                    }
                    return;
                }
                Some(Ok(w)) => w.clone(),
                Some(Err(e)) => {
                    (s.error, s.go) = (Some(e.clone()), None);
                    return;
                }
            };
            s.go = None;
            let render = match Worker::new(&self.engine.gpu, Render::new(&self.engine.gpu, &world, &look.cam, &Settings { focus: self.focal(&s.settings), ..s.settings.clone() })) {
                Ok(r) => r,
                Err(e) => {
                    s.error = Some(format!("計算を始められません：{e}"));
                    return;
                }
            };
            render.away(self.away);
            let (device, filter) = (&self.engine.gpu.device, wgpu::FilterMode::Linear);
            match s.image {
                Some(id) => renderer.update_egui_texture_from_wgpu_texture(device, &render.view, filter, id),
                None => s.image = Some(renderer.register_native_texture(device, &render.view, filter)),
            }
            (s.render, s.made, s.error, s.told, s.seen, s.stale) = (Some(render), Some((look.cam, same)), None, false, false, false);
            (s.kept, s.pace) = (false, VecDeque::new());
        }
        s.follow(ctx, true);
        s.told = s.finished();
        s.seen |= s.told;
    }

    /// egui の画面の、「レンダリング」の右の欄：進み具合、保存した視点、画像とカメラの設定、日時、見せ方
    fn studio_panel(&mut self, ui: &mut Ui, s: &mut Studio) {
        ui.add_space(14.0);
        if let Some(e) = &s.error {
            ui.label(RichText::new(e).color(RED));
        }
        let (done, total, time) = s.render.as_ref().map_or((0, s.settings.samples, 0.0), |r| (r.done(), r.samples(), r.seconds()));
        let finished = s.finished();
        ui.horizontal(|ui| {
            if ui.add_enabled(done > 0, main_act("画像を保存…")).clicked() {
                let name = format!("{}.png", crate::export::name(&self.doc.path));
                if let (Some(p), Some(r)) = (rfd::FileDialog::new().add_filter("PNG", &["png"]).set_file_name(name).save_file(), &s.render) {
                    let text = match crate::bench::save(&self.engine.gpu, &r.texture, &p) {
                        Ok(()) => format!("保存しました：{}", p.display()),
                        Err(e) => format!("保存できません：{e:#}"),
                    };
                    self.say(text);
                }
            }
            ui.label(muted(if finished { format!("完了　{time:.0}秒") } else { format!("計算中　{done} / {total}") }));
        });
        // 進み具合を、線の長さで示す
        let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 3.0), Sense::hover());
        ui.painter().rect_filled(bar, 0.0, super::theme::FAINT);
        ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * done as f32 / total.max(1) as f32, 3.0)), 0.0, super::theme::INK);
        ui.label(muted("画像の上でも視点を動かせます。ほかのタブを見ている間も計算は続きます。"));
        self.match_view(ui);
        heading(ui, "保存した視点");
        self.view_list(ui, Some(&mut s.settings));
        let o = &mut s.settings;
        heading(ui, "画像");
        let size = SIZES.iter().find(|v| (v.1, v.2) == (o.width, o.height)).map_or("", |v| v.0);
        row(ui, "大きさ", |ui| {
            ComboBox::from_id_salt("size").selected_text(size).show_ui(ui, |ui| {
                for (n, w, h) in SIZES {
                    if ui.selectable_label(n == size, n).clicked() {
                        (o.width, o.height) = (w, h);
                    }
                }
            });
        });
        ui.horizontal(|ui| {
            for (n, v) in QUALITY {
                choice(ui, &mut o.samples, v, n);
            }
        });
        ui.checkbox(&mut o.denoise, "ノイズを除去する");
        heading(ui, "カメラ");
        let slide = |ui: &mut Ui| {
            ui.spacing_mut().slider_width = 88.0;
            ui.spacing_mut().interact_size.x = 48.0;
        };
        row(ui, "レンズ", |ui| {
            slide(ui);
            ui.add(Slider::new(&mut o.lens, 12.0..=85.0).suffix(" mm").step_by(1.0))
        });
        row(ui, "明るさ", |ui| {
            slide(ui);
            ui.add(Slider::new(&mut o.exposure, -3.0..=3.0).step_by(0.1).suffix(" 段"))
        });
        // dusk の None は「決めていない」を表すので、触ったときだけ Some にする
        let mut dusk = o.dusk == Some(true);
        if ui.checkbox(&mut dusk, "夜は暗く写す").changed() {
            o.dusk = Some(dusk);
        }
        row(ui, "鮮やかさ", |ui| {
            slide(ui);
            ui.add(Slider::new(&mut o.vivid, 0.0..=2.0).step_by(0.05))
        });
        row(ui, "ぼけ", |ui| {
            slide(ui);
            ui.add(Slider::new(&mut o.blur, 0.0..=1.0).step_by(0.05).show_value(false))
        });
        if o.blur > 0.0 {
            row(ui, "ピント", |ui| {
                right(ui, DragValue::new(&mut o.focus).speed(0.1).range(0.0..=200.0).custom_formatter(|v, _| if v <= 0.0 { "中央の物".into() } else { format!("{v:.1} m") }))
            }).on_hover_text("ピントを合わせる距離。0 にすると、画面の中央に写る物に合わせます");
        }
        ui.checkbox(&mut o.upright, "縦の線を平行にそろえる").on_hover_text("見上げても、柱や壁が内側へ傾きません");
        heading(ui, "日時と場所");
        ui.horizontal(|ui| {
            for (n, m, d) in SEASONS {
                if option(ui, (o.month, o.day) == (m, d), n).clicked() {
                    (o.month, o.day) = (m, d);
                }
            }
        });
        row(ui, "場所", |ui| {
            let city = CITIES.iter().find(|c| (c.1, c.2) == (o.latitude, o.longitude)).map_or("ほか", |c| c.0);
            ComboBox::from_id_salt("city").selected_text(city).show_ui(ui, |ui| {
                for (n, a, b) in CITIES {
                    if ui.selectable_label(n == city, n).clicked() {
                        (o.latitude, o.longitude) = (a, b);
                    }
                }
            });
        });
        row(ui, "日付", |ui| {
            ui.spacing_mut().interact_size.x = 68.0;
            right(ui, DragValue::new(&mut o.month).range(1..=12).suffix(" 月"));
            right(ui, DragValue::new(&mut o.day).range(1..=31).suffix(" 日"));
        });
        row(ui, "時刻", |ui| {
            slide(ui);
            ui.add(Slider::new(&mut o.hour, HOURS).step_by(0.25).custom_formatter(|v, _| format!("{}:{:02}", v as i32, (v.fract() * 60.0).round() as i32)))
        });
        row(ui, "北の向き", |ui| right(ui, DragValue::new(&mut o.north).speed(1.0).range(-180.0..=180.0).suffix("°")).on_hover_text("建物の上（+y）が、真北から東へ傾いている角度"));
        row(ui, "かすみ", |ui| {
            slide(ui);
            ui.add(Slider::new(&mut o.haze, 0.0..=6.0).step_by(0.1).show_value(false))
        });
        row(ui, "雲", |ui| {
            slide(ui);
            ui.add(Slider::new(&mut o.clouds, 0.0..=1.0).step_by(0.05).show_value(false))
        });
        let (alt, az) = o.sun();
        ui.label(muted(if alt > 0.0 { format!("太陽の高度 {alt:.1}°　方位 {az:.1}°（北から東回り）") } else { "太陽は沈んでいます".into() }));
        heading(ui, "見せ方");
        row(ui, "光のにじみ", |ui| {
            slide(ui);
            ui.add(Slider::new(&mut o.glow, 0.0..=1.0).step_by(0.05).show_value(false))
        });
        row(ui, "街の外側", |ui| {
            let now = TOWNS.iter().find(|t| t.0 == o.town).map_or("なし", |t| t.1);
            ComboBox::from_id_salt("town").selected_text(now).show_ui(ui, |ui| {
                for (k, n) in TOWNS {
                    ui.selectable_value(&mut o.town, k, n);
                }
            }).response.on_hover_text(TOWN_HELP);
        });
        ui.checkbox(&mut o.lamps, "照明を点ける");
        ui.checkbox(&mut o.white, "白い模型にする");
    }
}

// ---- Swift の画面 ----

impl App {
    /// 今の計算の、終わった割合、説明、押せるボタン（なければ空）、計算中か
    pub(super) fn render_state(&self) -> Option<(f32, String, &'static str, bool)> {
        let s = self.windows.studio.as_ref().filter(|_| self.layout == super::Layout::Render)?;
        if s.go.is_some() {
            return Some((0.0, "建物の形状を準備しています…".into(), "", true));
        }
        let Some(r) = &s.render else { return Some((0.0, "構図と設定を決めてから始めます".into(), "レンダリングを開始", false)) };
        let (done, total) = (r.done(), r.samples());
        let busy = !s.finished();
        let halted = !busy && total < s.settings.samples;
        let part = done as f32 / if halted { s.settings.samples } else { total }.max(1) as f32;
        let text = if busy {
            format!("計算中　{done} / {total}{}", s.left_text())
        } else if halted {
            format!("{done} / {} で中止", s.settings.samples)
        } else {
            format!("完了　{:.0}秒", r.seconds())
        };
        Some(match s.stale {
            true => (part, format!("{text}（視点か設定が変わりました）"), "今の設定で作り直す", busy),
            false => (part, text, if halted { "続きを計算" } else { "" }, busy),
        })
    }

    /// 開始のボタン。中止した計算と条件が同じなら、続きから計算する。
    pub fn start_render(&mut self) {
        // 「中止しました」などの前の知らせを消す
        self.notice.message = None;
        let Some(s) = &mut self.windows.studio else { return };
        match &s.render {
            Some(r) if !s.stale => {
                r.limit(s.settings.samples);
                (s.kept, s.pace) = (false, VecDeque::new());
            }
            _ => s.go = Some(self.panes[1].cam),
        }
    }

    /// レンダリングの画面で、開始を押すまで計算を待つか。Swift の画面では、いつも待つ。
    pub fn wait_for_start(&mut self, on: bool) {
        self.native = on;
    }

    /// レンダリングの画面の画像の、終わった標本数
    pub fn render_done(&self) -> u32 {
        self.windows.studio.as_ref().and_then(|s| s.render.as_ref()).map_or(0, |r| r.done())
    }

    /// 計算をやめ、そこまでの画像を残す
    pub fn stop_render(&mut self) {
        // 形状の準備の間なら、始めるのをやめる
        if self.windows.studio.as_mut().is_some_and(|s| s.go.take().is_some()) {
            return self.say("計算を中止しました。視点を動かせます");
        }
        if let Some(r) = self.windows.studio.as_ref().and_then(|s| s.render.as_ref()) {
            r.limit(r.done().max(1));
            self.say("計算を中止しました。視点を動かせます");
        }
    }

    /// 保存していない画像があるか：(あるか, 計算の途中か)
    pub(super) fn unsaved(&self) -> (bool, bool) {
        let s = self.windows.studio.as_ref().filter(|s| !s.kept && s.render.as_ref().is_some_and(|r| r.done() > 0));
        (s.is_some(), s.is_some_and(Studio::busy))
    }

    /// 画像を保存する。保存する場所は、決まっていなければ選んでもらう。保存したら true。
    pub(super) fn save_picture(&mut self, to: Option<PathBuf>) -> bool {
        let Some(r) = self.windows.studio.as_ref().and_then(|s| s.render.as_ref()).filter(|r| r.done() > 0) else {
            self.say("まだ画像がありません");
            return false;
        };
        let name = format!("{}.png", crate::export::name(&self.doc.path));
        let told = to.is_none();
        let Some(p) = to.or_else(|| rfd::FileDialog::new().add_filter("PNG", &["png"]).set_file_name(name).save_file()) else { return false };
        // 途中の画像を保存しても、計算が進めば、また保存していない画像になる
        let whole = r.finished();
        match crate::bench::save(&self.engine.gpu, &r.texture, &p) {
            Ok(()) => {
                if let Some(s) = &mut self.windows.studio {
                    s.kept = whole;
                }
                self.say(if told { format!("保存しました：{}", p.display()) } else { "画像をコピーしました。ほかのアプリに貼り付けられます".into() });
                true
            }
            Err(e) => {
                self.say(format!("保存できません：{e:#}"));
                false
            }
        }
    }

    /// レンダリングの設定
    pub(super) fn render_page(&mut self, p: &mut super::page::Page) {
        let Some(mut s) = self.windows.studio.take() else { return };
        p.title = "レンダリング".into();
        if let Some(e) = &s.error {
            p.warn(e);
        }
        // 視点：3Dのタブと違うときは、どちらかにそろえるボタンを出す
        // 計算している間は、画像の写り方が変わる項目を選べないようにする
        let busy = s.busy();
        if let Some(space) = self.parked.filter(|_| !busy) {
            let now = self.sight();
            // 3Dを一度も表示していなければ、どちらも全体表示とみなして比べる
            let same = if space.fitted { space.same(&now) } else { now.home == Some(now.cam) };
            if !same {
                match p.buttons(&["3Dの視点に合わせる", "3Dをこの視点にする"]) {
                    Some(0) => self.see(space),
                    Some(_) => self.parked = Some(now),
                    None => {}
                }
                p.help("3Dのタブとは違う視点です");
            }
        }
        if let Some(cam) = s.made.as_ref().map(|m| m.0).filter(|c| *c != self.panes[1].cam) {
            if p.button("前の画像の視点に戻す") {
                self.panes[1].cam = cam;
            }
        }
        let o = &mut s.settings;
        p.heading("画像");
        // 画像の大きさ。番号 own は「数値で決める」を表す。
        let own = SIZES.len();
        let mut at = SIZES.iter().position(|v| (v.1, v.2) == (o.width, o.height)).filter(|_| !s.free).unwrap_or(own);
        if p.choose("大きさ", &mut at, &SIZES.iter().map(|v| v.0).chain(["数値で決める"]).enumerate().collect::<Vec<_>>()) {
            s.free = at == own;
            if let Some(v) = SIZES.get(at) {
                (o.width, o.height) = (v.1, v.2);
            }
        }
        p.enabled(!busy);
        if at == own {
            let (mut w, mut h) = (o.width as f64, o.height as f64);
            if p.numbers("幅と高さ", [&mut w, &mut h], ["幅（画素）", "高さ（画素）"], SIDE.0..=SIDE.1) {
                // 大きすぎるときは、変えた方を上限に収める
                if w as u32 != o.width { w = w.min(PIXELS / h) } else { h = h.min(PIXELS / w) }
                (o.width, o.height) = (w as u32, h as u32);
            }
            p.enabled(!busy);
            p.help("それぞれ 5000 まで、合わせて1200万画素までです");
        }
        p.choose("品質", &mut o.samples, &QUALITY.map(|q| (q.1, q.0)));
        p.check("ノイズを除去する", &mut o.denoise);
        p.heading("カメラ");
        let shown = format!("{:.0} mm", o.lens);
        p.slide("レンズ", &mut o.lens, 12.0..=85.0, 1.0, &shown, true);
        p.enabled(!busy);
        let shown = format!("{:+.1} 段", o.exposure);
        p.slide("明るさ", &mut o.exposure, -3.0..=3.0, 0.1, &shown, true);
        dusk_row(p, o);
        vivid_row(p, &mut o.vivid);
        p.slide("ぼけ", &mut o.blur, 0.0..=1.0, 0.05, "", true);
        if o.blur > 0.0 {
            let mut f = o.focus as f64;
            if p.number("ピント", &mut f, "m", 0.0..=200.0) {
                o.focus = f as f32;
            }
            p.help("ピントを合わせる距離。0 にすると、画面の中央に写る物に合わせます");
        }
        p.check("縦の線を平行にそろえる", &mut o.upright);
        p.help("見上げたときに、柱や壁が内側へ傾かないようにします。見下ろすと、像が縦に伸びます");
        p.enabled(!busy);
        p.fold("日時と場所", false, |p| {
            let mut season = SEASONS.iter().position(|q| (q.1, q.2) == (o.month, o.day)).unwrap_or(usize::MAX);
            if p.switch("季節", &mut season, &SEASONS.iter().map(|q| q.0).enumerate().collect::<Vec<_>>()) {
                (o.month, o.day) = (SEASONS[season].1, SEASONS[season].2);
            }
            let mut city = CITIES.iter().position(|c| (c.1, c.2) == (o.latitude, o.longitude)).unwrap_or(usize::MAX);
            if p.choose("場所", &mut city, &CITIES.iter().map(|c| c.0).enumerate().collect::<Vec<_>>()) {
                (o.latitude, o.longitude) = (CITIES[city].1, CITIES[city].2);
            }
            o.month = p.whole("月", o.month as i64, "月", 1..=12).map_or(o.month, |n| n as u32);
            o.day = p.whole("日", o.day as i64, "日", 1..=31).map_or(o.day, |n| n as u32);
            hour_row(p, &mut o.hour);
            let mut north = o.north;
            if p.number("北の向き", &mut north, "°", -180.0..=180.0) {
                o.north = north as _;
            }
            p.help("建物の上（+y）が、真北から東へ傾いている角度");
            haze_row(p, &mut o.haze);
            p.slide("雲", &mut o.clouds, 0.0..=1.0, 0.05, "", true);
            let (alt, az) = o.sun();
            p.note(&if alt > 0.0 { format!("太陽の高度 {alt:.1}°　方位 {az:.1}°（北から東回り）") } else { "太陽は沈んでいます".into() });
        });
        p.fold("見せ方", false, |p| {
            p.slide("光のにじみ", &mut o.glow, 0.0..=1.0, 0.05, "", true);
            town_row(p, &mut o.town);
            p.check("照明を点ける", &mut o.lamps);
            p.check("白い模型にする", &mut o.white);
        });
        p.fold("保存した視点", false, |p| {
            if !busy {
                self.view_rows(p, Some(&mut s.settings));
            } else if p.button("今の視点を保存") {
                self.save_view(Some(s.settings.clone()));
            }
        });
        p.note(if busy {
            "計算している間は、視点を動かせません。動かすときは「中止」を押してください。ほかのタブを見ている間も計算は続きます。"
        } else {
            "画像の上で視点を動かせます。明るさ、鮮やかさ、光のにじみは、作り直さずに反映されます。"
        });
        self.windows.studio = Some(s);
    }
}

/// かすみのつまみ
pub(super) fn haze_row(p: &mut super::page::Page, h: &mut f64) {
    let shown = if *h < 0.05 { "なし".into() } else { format!("{h:.1}") };
    p.slide("かすみ", h, 0.0..=6.0, 0.1, &shown, true);
    p.help("遠くの物ほど、空の色に近づけます。1 で約10km先まで見通せる空気です。街並みを遠くから見るときは、小さくすると色がはっきりします");
}

/// 街の外側の種類
pub(super) fn town_row(p: &mut super::page::Page, t: &mut u32) {
    p.choose("街の外側", t, &TOWNS);
    p.help(TOWN_HELP);
}

/// 夜の暗さを残すか
pub(super) fn dusk_row(p: &mut super::page::Page, s: &mut Settings) {
    let mut on = s.dusk == Some(true);
    if p.check("夜は暗く写す", &mut on) {
        s.dusk = Some(on);
    }
    p.help("日が沈んだ後の景色を、昼と同じ明るさにせず、暗さを残して写します。昼の画像は変わりません");
}

/// 鮮やかさのつまみ
pub(super) fn vivid_row(p: &mut super::page::Page, v: &mut f32) {
    let shown = format!("{v:.2}");
    p.slide("鮮やかさ", v, 0.0..=2.0, 0.05, &shown, true);
    p.help("1 で計算したままの色、0 で白黒になります");
}

/// 時刻のつまみ
pub(super) fn hour_row(p: &mut super::page::Page, h: &mut f64) {
    let shown = format!("{}:{:02}", *h as i32, (h.fract() * 60.0).round() as i32);
    p.slide("時刻", h, HOURS, 0.25, &shown, true);
}
