//! 建物を見るための画面。IFC を開いたときに使う。
//!
//! 設定の欄（Swift の画面では左、egui の画面では右）に、視点の候補、日時、材料と仕上げの対応、周辺、敷地、選んだ部材の情報を出す。
//! リアルな表示（`fine`、初めはオフ）にすると、3Dを空や影まで計算して描き、視点を止めたら、その場でレンダリングした画像に替える。

use super::later::{Got, Later};
use super::render::{Held, WorldKey};
use super::theme::{INK, LINE, MUTED, act, heading, item, main_act, muted, row};
use super::{Action, App, Layout, Tool};
use crate::asset::{Content, Fact};
use crate::camera::{Camera, FOV_Y};
use crate::doc::*;
use crate::engine::NO_CLIP;
use crate::paint::{self, Choice, Paint, Rules};
use crate::render::{Render, Settings, Stock, Worker, World, town};
use crate::samples::around::{self, Around};
use crate::render::sights::{self, Sight};
use anyhow::Result;
use egui::{Color32, ComboBox, Rect, RichText, Sense, Slider, Stroke, Ui, pos2, vec2};
use glam::{DVec2, Vec3};
use std::time::{Duration, Instant};

/// 視点が止まってから、計算を始めるまでの時間
const REST: Duration = Duration::from_millis(300);
/// 高画質の表示で計算する標本の数と、画素の数の上限
const SAMPLES: u32 = 160;
const PIXELS: f32 = 1.3e6;
const FINE_HELP: &str = "空、影、反射まで計算して描き、視点を止めるとレンダリングした画像に替えます。GPU の負荷が大きく、動かしている間は解像度が下がることがあります";

/// 見る画面の状態
pub struct Viewer {
    /// 編集の道具を隠して、見る画面にしているか
    pub on: bool,
    /// 3Dを、レンダリングに近いリアルな表示にするか。GPU の負荷が大きいので、初めはオフにする。
    pub fine: bool,
    /// 3Dに影を付けるか
    pub shade: bool,
    /// リアルな表示と影に使う、日時、天気、敷地の位置
    pub light: Settings,
    live: Option<Live>,
    /// 一覧で開いている材料
    paint: Option<Id>,
    /// 選んだ部材の情報
    facts: Option<(Id, Vec<Fact>)>,
    /// 保存してある、仕上げの対応。材料の欄を開いたときに読む。
    rules: Option<Rules>,
    around: Around,
}

impl Default for Viewer {
    fn default() -> Self {
        Viewer { on: false, fine: false, shade: false, light: base(None), live: None, paint: None, facts: None, rules: None, around: Around::Garden }
    }
}

/// 見る画面で使う、標準の日時と天気
fn base(site: Option<&Site>) -> Settings {
    let mut s = Settings { samples: 128, month: 5, day: 12, hour: 10.0, clouds: 0.4, haze: super::render::HAZE, vivid: super::render::VIVID, dusk: Some(true), ..Default::default() };
    sights::locate(&mut s, site);
    s
}

/// 計算の元になった値：視点、大きさ、日時など、モデルのバージョンと範囲
type Key = (Camera, [u32; 2], Settings, WorldKey);

/// 別のスレッドで選んでいる視点の候補
pub struct Choosing {
    found: Later<Result<(Vec<Sight>, Option<World>)>>,
    /// 候補を選ぶために作った形状の条件。高画質の表示が、これを使い回す。
    key: WorldKey,
    /// 選び終えたときに、まだ視点を動かしていなければ、最初の候補の視点に移る
    jump: bool,
}

/// 3Dの画面に重ねる、進行中のレンダリング
struct Live {
    pub(super) world: Held,
    worker: Option<Worker>,
    made: Option<Key>,
    image: Option<egui::TextureId>,
    /// 最後に見た値と、それが変わった時刻
    last: Option<Key>,
    changed: Instant,
    /// 画像を見せ始めた時刻
    shown: Option<Instant>,
}

impl Viewer {
    /// 影を付けるときの、光の来る向き。日が低いか沈んでいれば、昼の決まった向きにする。
    pub(super) fn sun(&self) -> Vec3 {
        let (high, side) = self.light.sun();
        let sun = crate::render::sun::direction(high, side, self.light.north);
        if sun.z > 0.05 { sun } else { Vec3::new(-0.4, -0.7, 0.8).normalize() }
    }

    /// 高画質の表示を使っていないか
    pub(super) fn idle(&self) -> bool {
        self.live.is_none()
    }
}

impl App {
    /// 建物を開いたときに、見る画面にするかを決める
    pub(super) fn enter_viewer(&mut self) {
        let site = self.doc.data.sites.values().next();
        let on = site.is_some();
        self.viewer = Viewer { on, fine: self.viewer.fine, shade: self.viewer.shade, light: Settings { town: town::suggest(&self.engine.scene.instances), ..base(site) }, ..Default::default() };
    }

    // ---- リアルな表示 ----

    /// 3Dの視点が止まっていれば計算を進め、できた画像を表示に重ねる
    pub(super) fn live(&mut self, ui: &Ui, renderer: &mut egui_wgpu::Renderer, rect: Rect) {
        // 部材を選んでいる間は、選んだ部材の色が見えるように、ふだんの表示にする
        let idle = self.viewer.fine && self.selected.is_empty() && self.tool == Tool::Select && self.panes[1].drag.is_none() && self.rendering().is_none();
        if !idle || rect.width() < 40.0 || rect.height() < 40.0 {
            if let Some(l) = &mut self.viewer.live {
                (l.worker, l.made, l.last, l.shown) = (None, None, None, None);
            }
            return;
        }
        let mut l = self.viewer.live.take().unwrap_or_else(|| Live { world: None, worker: None, made: None, image: None, last: None, changed: Instant::now(), shown: None });
        self.sharpen(ui, renderer, rect, &mut l);
        self.viewer.live = Some(l);
    }

    /// 今の視点と日時の画像を計算し、できた分を表示に重ねる
    fn sharpen(&mut self, ui: &Ui, renderer: &mut egui_wgpu::Renderer, rect: Rect, l: &mut Live) {
        let ctx = ui.ctx();
        let look = self.look(1);
        let size = rect.size() * ctx.pixels_per_point();
        let k = (PIXELS / (size.x * size.y)).sqrt().min(1.0);
        let size = [(size.x * k).round() as u32, (size.y * k).round() as u32];
        let shape = (self.engine.scene.state(), look.hidden, look.clip, self.viewer.light.town);
        let lens = 12.0 / (FOV_Y / 2.0).tan();
        let light = Settings { width: size[0], height: size[1], samples: SAMPLES, lens, upright: false, blur: 0.0, ..self.viewer.light.clone() };
        let now: Key = (look.cam, size, light, shape);
        if l.last.as_ref() != Some(&now) {
            (l.last, l.changed) = (Some(now.clone()), Instant::now());
        }
        if l.made.as_ref() != Some(&now) {
            // 動かしている間は計算を止め、GPUを画面の描画に使う
            (l.worker, l.made, l.shown) = (None, None, None);
            let moving = self.control.touched.elapsed().min(l.changed.elapsed());
            if moving < REST || self.panes[1].pending {
                return ctx.request_repaint_after(REST - moving.min(REST) + Duration::from_millis(5));
            }
            // 形状ができるまでは、ふだんの表示のままにする
            let Some(Ok(world)) = self.stage(shape, &mut l.world) else { return };
            let Ok(w) = Worker::new(&self.engine.gpu, Render::new(&self.engine.gpu, world, &look.cam, &now.2)) else { return };
            w.away(self.away);
            let (device, filter) = (&self.engine.gpu.device, wgpu::FilterMode::Linear);
            match l.image {
                Some(id) => renderer.update_egui_texture_from_wgpu_texture(device, &w.view, filter, id),
                None => l.image = Some(renderer.register_native_texture(device, &w.view, filter)),
            }
            (l.worker, l.made) = (Some(w), Some(now));
        }
        let (Some(w), Some(id)) = (&l.worker, l.image) else { return };
        w.away(self.away);
        let waiting = w.order(self.viewer.light.tone(), false, true);
        // 粗い画像は見せず、少し整ってから、なめらかに替える
        if w.done() >= 6 {
            if l.shown.is_none() {
                // 準備で使った作業用のメモリは、GPUへ送り終えた後に解放される
                crate::render::give_back();
            }
            let t = (l.shown.get_or_insert_with(Instant::now).elapsed().as_secs_f32() / 0.35).min(1.0);
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter_at(rect).image(id, rect, uv, Color32::from_white_alpha((t * 255.0) as u8));
            if t < 1.0 {
                ctx.request_repaint();
            }
        }
        if waiting {
            ctx.request_repaint_after(Duration::from_millis(16));
        } else if !w.finished() {
            ctx.request_repaint_after(Duration::from_millis(if w.done() < 6 { 30 } else { 150 }));
        }
    }

    /// 高画質の表示を破棄する。3Dを表示していない間は、メモリを使わないようにする。
    pub(super) fn drop_live(&mut self, renderer: &mut egui_wgpu::Renderer) {
        // レンダリングの画面でも、画像ができるまでは3Dを見せる。影の画像などは、そちらで要らなくなったときに破棄する。
        if self.layout != Layout::Render {
            self.engine.dim();
        }
        let Some(l) = self.viewer.live.take() else { return };
        if let Some(id) = l.image {
            renderer.free_texture(&id);
        }
        // レンダリングのタブへ移ったときは、形状を引き継ぐ。隠した部材などが前の計算と違えば、今の3Dの形状に替える。
        let made = l.world.as_ref().filter(|w| w.1.is_ok()).map(|w| w.0);
        if let Some(s) = self.windows.studio.as_mut().filter(|s| self.layout == Layout::Render && (s.world.is_none() || made.is_some_and(|k| s.world.as_ref().is_some_and(|w| w.0 != k)))) {
            s.world = l.world;
        }
    }

    /// 高画質の計算の、終わった標本数。止まっていれば None。
    pub fn live_done(&self) -> Option<u32> {
        Some(self.viewer.live.as_ref()?.worker.as_ref()?.done())
    }

    /// レンダリングで、敷地のない所に続ける地面の高さ（m）
    pub(super) fn floor(&self) -> f32 {
        if self.doc.data.sites.is_empty() {
            return self.doc.data.sorted_levels().first().map_or(0.0, |l| l.1.z / 1000.0) as f32 - 0.02;
        }
        (self.ground_level() / 1000.0) as f32 - 0.02
    }

    /// 地面とみなす高さ（mm）。GL という名前の階か、0 に近い、いちばん低い階。
    fn ground_level(&self) -> f64 {
        let v = self.doc.data.sorted_levels();
        let gl = v.iter().find(|l| l.1.name.to_uppercase().contains("GL"));
        gl.or_else(|| v.iter().find(|l| l.1.z >= -300.0)).map_or(0.0, |l| l.1.z.min(0.0))
    }

    // ---- 視点の候補 ----

    /// 周辺と敷地を除いた、建物の範囲（m）
    fn building(&self) -> Option<(Vec3, Vec3)> {
        let skip = around::members(&self.doc.data);
        let s = &self.engine.scene;
        let own = (0..s.chunks.len()).flat_map(|c| s.chunk_range(c)).filter(|k| {
            let c = s.instances[*k].category();
            c != crate::derive::GROUND && c != Role::Site as u32 && !skip.contains(&s.ids[*k])
        });
        let (lo, hi) = own.fold((Vec3::MAX, Vec3::MIN), |(lo, hi), k| {
            let i = &s.instances[k];
            (lo.min(Vec3::from(i.center) - i.world_half()), hi.max(Vec3::from(i.center) + i.world_half()))
        });
        (lo.x <= hi.x).then_some((lo, hi))
    }

    /// 外観と室内の視点を別のスレッドで選び、保存した視点に加える。同じ名前の視点は置き換える。
    pub fn suggest_views(&mut self) {
        self.choose_views(false);
    }

    /// 視点の候補を選び始める。jump なら、選び終えたときに最初の候補の視点に移る。その前に視点を動かしていたら移らない。
    pub(super) fn choose_views(&mut self, jump: bool) {
        if self.work.views.is_some() {
            return;
        }
        let Some((lo, hi)) = self.building() else { return };
        let ground = self.floor();
        let key = (self.engine.scene.state(), 0, NO_CLIP, town::NONE);
        let stock = Stock::new(&self.engine.scene, &self.model, key.1, key.2, ground, key.3);
        let (data, gpu, base) = (self.doc.data.clone(), self.engine.gpu.clone(), base(self.doc.data.sites.values().next()));
        // 高画質の表示がまだ形状を持っていなければ、候補を選んだ後の形状を引き継ぐ
        let keep = self.viewer.fine && self.viewer.live.as_ref().is_none_or(|l| l.world.is_none());
        let found = Later::start(&self.work.ctx, move || {
            let mut world = stock.make()?;
            let mut list = sights::outside(&world, lo.with_z(lo.z.max(ground)), hi, ground, &base);
            list.extend(sights::inside(&world, &data, lo, hi, &base));
            if keep {
                world.load(&gpu)?;
                return Ok((list, Some(world)));
            }
            drop(world);
            crate::render::give_back();
            Ok((list, None))
        });
        self.work.views = Some(Choosing { found, key, jump });
    }

    /// 視点の候補を選び終えていたら、保存した視点に加える
    pub(super) fn finish_views(&mut self) {
        let Some(c) = &self.work.views else { return };
        let found = match c.found.get(Duration::ZERO) {
            Got::Yet => return,
            Got::Done(r) => r,
            Got::Lost => Err(anyhow::anyhow!("視点の候補を選ぶ途中で問題が起きました")),
        };
        let (key, jump) = (c.key, c.jump);
        self.work.views = None;
        let (list, world) = match found {
            Ok(f) => f,
            Err(e) => return self.say(format!("{e:#}")),
        };
        if let (Some(l), Some(w)) = (self.viewer.live.as_mut().filter(|l| l.world.is_none()), world) {
            l.world = Some((key, Ok(w.into())));
        }
        let level = self.level;
        let mut items: crate::build::Items = vec![];
        for (name, cam, shot) in list {
            let old = self.doc.data.scenes.iter().find(|s| s.1.name == name).map(|s| *s.0);
            let id = old.unwrap_or_else(|| self.doc.new_id());
            let view = Scenery { name, eye: cam.eye.into(), yaw: cam.yaw, pitch: cam.pitch, hidden: 0, range: 0, level, shot: Some(shot) };
            items.push((id, Some(Item::Scenery(view))));
        }
        if !items.is_empty() {
            self.commit("視点の候補を作成", items);
        }
        let p = &self.panes[1];
        if jump && self.layout == Layout::Space && (!p.fitted || p.home == Some(p.cam)) {
            if let Some(id) = self.doc.data.scenes.keys().next().copied() {
                self.look_from(id);
            }
        }
    }

    // ---- egui の画面の右の欄 ----

    /// 何も選んでいないときの欄
    pub(super) fn viewer_panel(&mut self, ui: &mut Ui) {
        ui.add_space(14.0);
        ui.label(RichText::new(crate::export::name(&self.doc.path)).font(super::theme::bold(16.0)).color(INK));
        if let Some(s) = self.doc.data.sites.values().next() {
            let file = if s.file.is_empty() { String::new() } else { format!("{}　", s.file) };
            let r = ui.label(muted(format!("{file}部材 {}", crate::text::number(self.doc.data.elements.len() as f64))));
            let about: Vec<String> = origins(s).map(|(name, v)| format!("{name}：{v}")).collect();
            if !about.is_empty() {
                r.on_hover_text(about.join("\n"));
            }
        }
        ui.horizontal(|ui| {
            if ui.add(main_act("画像にする")).on_hover_text("レンダリングのタブで、大きさや時刻を決めて画像を作ります").clicked() {
                self.run(Action::Render);
            }
            if ui.add(act("編集の道具を出す")).clicked() {
                self.run(Action::Viewer);
            }
        });
        ui.add_space(4.0);
        ui.checkbox(&mut self.viewer.shade, "3Dに影を付ける").on_hover_text("日時の設定に合わせた影を付けます");
        ui.checkbox(&mut self.viewer.fine, "3Dをリアルに表示する").on_hover_text(FINE_HELP);
        heading(ui, "視点");
        let mut light = self.viewer.light.clone();
        self.view_list(ui, Some(&mut light));
        if ui.add(act("候補を作り直す")).on_hover_text("外観と室内の視点を、今の建物と周辺に合わせて選び直します").clicked() {
            self.suggest_views();
        }
        heading(ui, "日時と天気");
        // 値の欄の幅を決めておかないと、1行がはみ出して右の欄が広がる
        let slide = |ui: &mut Ui, s: Slider| {
            (ui.spacing_mut().slider_width, ui.spacing_mut().interact_size.x) = (110.0, 48.0);
            ui.add(s)
        };
        row(ui, "時刻", |ui| slide(ui, Slider::new(&mut light.hour, super::render::HOURS).step_by(0.25).custom_formatter(|v, _| format!("{}:{:02}", v as i32, (v.fract() * 60.0).round() as i32))));
        row(ui, "月", |ui| slide(ui, Slider::new(&mut light.month, 1..=12).suffix(" 月")));
        row(ui, "雲", |ui| slide(ui, Slider::new(&mut light.clouds, 0.0..=1.0).step_by(0.05).show_value(false)));
        row(ui, "かすみ", |ui| slide(ui, Slider::new(&mut light.haze, 0.0..=6.0).step_by(0.1).show_value(false)));
        row(ui, "明るさ", |ui| slide(ui, Slider::new(&mut light.exposure, -3.0..=3.0).step_by(0.1).show_value(false)));
        row(ui, "鮮やかさ", |ui| slide(ui, Slider::new(&mut light.vivid, 0.0..=2.0).step_by(0.05).show_value(false)));
        self.viewer.light = light;
        self.around_panel(ui);
        self.paint_list(ui, None);
        self.site_panel(ui);
        ui.add_space(12.0);
    }

    /// 周辺を置く、消す
    fn around_panel(&mut self, ui: &mut Ui) {
        heading(ui, "周辺");
        let there = self.doc.data.groups.values().any(|g| g.name == around::NAME);
        row(ui, "種類", |ui| {
            let now = Around::ALL.iter().find(|a| a.0 == self.viewer.around).map_or("", |a| a.1);
            ComboBox::from_id_salt("around").selected_text(now).show_ui(ui, |ui| {
                for (a, name, note) in Around::ALL {
                    ui.selectable_value(&mut self.viewer.around, a, name).on_hover_text(note);
                }
            });
        });
        ui.horizontal(|ui| {
            if ui.add(act(if there { "置き直す" } else { "まとめて置く" })).on_hover_text("地面、道路、木などを、建物の大きさに合わせて置きます").clicked() {
                self.put_around(self.viewer.around);
            }
            if there && ui.add(act("消す")).clicked() {
                self.commit("周辺を消す", around::clear(&self.doc.data));
            }
        });
    }

    pub fn put_around(&mut self, kind: Around) {
        let Some((lo, hi)) = self.building() else { return };
        let old = around::clear(&self.doc.data);
        let terrain = self.doc.data.elements.values().any(|e| matches!(e.body, Body::Mesh { .. }) && self.doc.data.types.get(&e.ty).is_some_and(|t| t.role == Role::Site));
        let base = self.ground_level();
        let mm = |v: Vec3| -> DVec2 { v.truncate().as_dvec2() * 1000.0 };
        let mut items = around::make(&mut self.doc, mm(lo), mm(hi), base, kind, terrain);
        items.splice(0..0, old);
        self.commit("周辺を置く", items);
    }

    /// 敷地の位置と向き
    fn site_panel(&mut self, ui: &mut Ui) {
        let Some((id, s)) = self.doc.data.sites.iter().next().map(|(i, s)| (*i, s.clone())) else { return };
        heading(ui, "敷地");
        match (s.latitude, s.longitude) {
            (Some(a), Some(b)) => {
                ui.label(format!("緯度 {a:.4}°　経度 {b:.4}°"));
            }
            _ => {
                ui.label(muted("IFC に位置がないので、東京として日差しを計算します"));
            }
        }
        for (name, v) in origins(&s) {
            ui.label(muted(name));
            ui.label(v);
        }
        if let Some(v) = row(ui, "北の向き", |ui| super::theme::field(ui, ("north", id), s.north, "°", -180.0..=180.0)) {
            self.viewer.light.north = v;
            self.commit("北の向きを変更", vec![(id, Some(Item::Site(Site { north: v, ..s })))]);
        }
    }

    /// 材料と仕上げの対応。only があれば、その材料だけを並べる。
    fn paint_list(&mut self, ui: &mut Ui, only: Option<&[Id]>) {
        let list: Vec<(Id, Paint)> = self.doc.data.paints.iter().filter(|p| only.is_none_or(|o| o.contains(p.0))).map(|(i, p)| (*i, p.clone())).collect();
        if list.is_empty() {
            return;
        }
        heading(ui, "材料と仕上げ");
        if only.is_none() {
            let known = self.project().is_some();
            ui.label(muted(if known { "押すと、仕上げと色を選び直せます。同じプロジェクトの IFC を開き直したときも、選んだものを使います。" } else { "押すと、仕上げと色を選び直せます。" }));
        }
        for (id, p) in list {
            let open = self.viewer.paint == Some(id);
            let r = swatch(ui, open, &p);
            if r.clicked() {
                self.viewer.paint = (!open).then_some(id);
            }
            if open {
                self.paint_editor(ui, id, &p);
            }
        }
    }

    /// 材料1つの、仕上げと色を選び直す欄
    fn paint_editor(&mut self, ui: &mut Ui, id: Id, p: &Paint) {
        let mut next = p.clone();
        ui.add_space(4.0);
        row(ui, "仕上げ", |ui| {
            ComboBox::from_id_salt(("choice", id)).width(150.0).height(360.0).selected_text(label(p.choice)).show_ui(ui, |ui| {
                for (c, n) in paint::choices() {
                    ui.selectable_value(&mut next.choice, c, n);
                }
            });
        });
        let key = ui.scope_id().with(("paint", id));
        row(ui, "色", |ui| {
            let now = p.look().rgb.map(|v| (v * 255.0).round() as u8);
            let mut c = ui.data(|d| d.get_temp::<[u8; 3]>(key)).unwrap_or(now);
            if ui.color_edit_button_srgb(&mut c).changed() {
                ui.data_mut(|d| d.insert_temp(key, c));
            }
            // 色を選んでいる間は記録せず、指を離したときに1回だけ記録する
            if c != now && !ui.input(|i| i.pointer.any_down()) {
                ui.data_mut(|d| d.remove::<[u8; 3]>(key));
                next.tint = Some(c);
            }
        });
        ui.horizontal_wrapped(|ui| {
            if p.rgb.is_some() && p.tint != p.rgb && ui.add(act("IFCの色に戻す")).clicked() {
                next.tint = p.rgb;
            }
            if p.tint.is_some() && p.choice != paint::PLAIN && ui.add(act("仕上げの標準の色")).clicked() {
                next.tint = None;
            }
            if ui.add(act("使っている部材を選ぶ")).clicked() {
                let ids = self.painted(id, p.slot);
                self.select(ids, false);
            }
        });
        self.share_editor(ui, p);
        ui.add_space(6.0);
        if next != *p {
            self.set_paint(id, next);
        }
    }

    /// 選んだ仕上げを、ほかの建物にも使うか
    fn share_editor(&mut self, ui: &mut Ui, p: &Paint) {
        let Some(file) = self.rules_file() else { return };
        let now = self.viewer.rules.get_or_insert_with(|| Rules::load(Some(&file))).shares(p);
        let (mut on, mut color) = (now.is_some(), now == Some(true));
        ui.checkbox(&mut on, "ほかの建物にも使う").on_hover_text(format!("これから開く IFC の「{}」にも、この仕上げを使います", p.name));
        ui.horizontal(|ui| {
            ui.add_space(20.0);
            ui.add_enabled_ui(on, |ui| ui.checkbox(&mut color, "色も合わせる").on_hover_text("外すと、仕上げだけをそろえ、色はそれぞれの IFC のものを使います"));
        });
        let next = on.then_some(color);
        if next != now {
            self.edit_rules(|r| r.share(p, next));
        }
    }

    /// 一覧の、材料の欄を開くか閉じる
    pub fn open_paint(&mut self, id: Option<Id>) {
        self.viewer.paint = id;
    }

    /// 仕上げの対応を変えて保存する。別の画面で加えた対応を消さないように、読み直してから変える。
    pub fn edit_rules(&mut self, change: impl FnOnce(&mut Rules)) {
        let Some(file) = self.rules_file() else { return };
        let mut rules = Rules::load(Some(&file));
        change(&mut rules);
        if let Err(e) = rules.save(&file) {
            self.say(format!("仕上げの対応を保存できません：{e}"));
        }
        self.viewer.rules = Some(rules);
    }

    /// 取り込んだ IFC のプロジェクト
    fn project(&self) -> Option<&str> {
        self.doc.data.sites.values().next().map(|s| s.project.as_str()).filter(|p| !p.is_empty())
    }

    /// この材料を使っている部材
    fn painted(&self, id: Id, slot: u8) -> Vec<Id> {
        let d = &self.doc.data;
        let shapes: std::collections::HashSet<Id> = d.assets.iter().filter(|a| matches!(&a.1.content, Content::Shape(s) if s.mat.contains(&slot))).map(|a| *a.0).collect();
        let types: std::collections::HashSet<Id> = d.types.iter().filter(|t| t.1.paint == Some(id) || t.1.inner_paint == Some(id)).map(|t| *t.0).collect();
        d.elements.iter().filter(|(_, e)| types.contains(&e.ty) || matches!(&e.body, Body::Mesh { shape, .. } if shapes.contains(shape))).map(|e| *e.0).collect()
    }

    /// 材料の仕上げを変え、同じプロジェクトの IFC を開き直したときのために保存する
    pub fn set_paint(&mut self, id: Id, mut next: Paint) {
        let Some(old) = self.doc.data.paints.get(&id).cloned() else { return };
        let mut items: crate::build::Items = vec![];
        // ガラスや葉は描き方が違うので、番号の範囲を移して立体に書き込み直す
        let mut range = paint::range(next.choice);
        if !range.contains(&old.slot) {
            let Some(slot) = range.find(|s| self.doc.data.paints.values().all(|p| p.slot != *s)) else {
                return self.say("この種類の仕上げは、これ以上増やせません");
            };
            next.slot = slot;
            for (a, asset) in &self.doc.data.assets {
                if let Content::Shape(s) = &asset.content {
                    if s.mat.contains(&old.slot) {
                        let mut s = s.as_ref().clone();
                        let swap = |mat: &mut Vec<u8>| mat.iter_mut().filter(|m| **m == old.slot).for_each(|m| *m = slot);
                        swap(&mut s.mat);
                        if let Some(c) = &mut s.coarse {
                            swap(&mut std::sync::Arc::make_mut(c).mat);
                        }
                        items.push((*a, Some(Item::Asset(crate::asset::Asset { name: asset.name.clone(), content: Content::Shape(s.into()) }))));
                    }
                }
            }
        }
        let project = self.project().unwrap_or("").to_owned();
        self.edit_rules(|r| {
            // ほかの建物にも使う設定なら、その対応も新しい仕上げに替える
            if let Some(color) = r.shares(&old) {
                r.share(&next, Some(color));
            }
            r.remember(&project, &next);
        });
        items.push((id, Some(Item::Paint(next))));
        self.commit("材料の仕上げを変更", items);
    }

    /// 仕上げの対応を保存するファイル。画面を出さない試験では None。
    pub(super) fn rules_file(&self) -> Option<std::path::PathBuf> {
        self.control.settings.as_ref().map(|s| s.with_file_name("finishes.json"))
    }

    /// 部材を選んだときの欄：IFC の情報と、使っている材料
    pub(super) fn viewer_selected(&mut self, ui: &mut Ui) {
        ui.add_space(14.0);
        let (n, one) = (self.selected.len(), self.selected.iter().next().copied());
        let Some(id) = one.filter(|_| n == 1) else {
            ui.label(RichText::new(format!("{} 個を選択中", crate::text::number(n as f64))).font(super::theme::bold(16.0)));
            if ui.add(act("選択を解除")).clicked() {
                self.selected.clear();
            }
            return;
        };
        ui.horizontal(|ui| {
            if ui.add(act("選択を解除")).clicked() {
                self.selected.clear();
            }
            if ui.add(act("編集の道具を出す")).clicked() {
                self.run(Action::Viewer);
            }
        });
        let Some(e) = self.doc.data.elements.get(&id).cloned() else { return };
        self.facts_panel(ui, id);
        let t = self.doc.data.types.get(&e.ty);
        let used: Vec<u8> = match &e.body {
            Body::Mesh { shape, .. } => self.doc.data.assets.get(shape).and_then(|a| if let Content::Shape(s) = &a.content { Some(s.mat.clone()) } else { None }).unwrap_or_default(),
            _ => vec![],
        };
        let own = [t.and_then(|t| t.paint), t.and_then(|t| t.inner_paint)];
        let list: Vec<Id> = self.doc.data.paints.iter().filter(|(i, p)| own.contains(&Some(**i)) || used.contains(&p.slot)).map(|p| *p.0).collect();
        self.paint_list(ui, Some(&list));
    }

    /// IFC に入っていた部材の情報
    pub(super) fn facts_panel(&mut self, ui: &mut Ui, id: Id) {
        if self.viewer.facts.as_ref().is_none_or(|f| f.0 != id) {
            let all = self.doc.data.assets.values().find_map(|a| if let Content::Facts(f) = &a.content { Some(f) } else { None });
            self.viewer.facts = Some((id, all.map_or(vec![], |f| f.of(id))));
        }
        let Some((_, facts)) = &self.viewer.facts else { return };
        if facts.is_empty() && self.viewer.on {
            ui.label(muted("この部材には、IFC の情報がありません"));
        }
        for (k, (name, list)) in facts.iter().enumerate() {
            heading(ui, name);
            egui::Grid::new(("facts", k)).num_columns(2).spacing(vec2(10.0, 3.0)).show(ui, |ui| {
                for (n, v) in list {
                    ui.allocate_ui_with_layout(vec2(96.0, 16.0), egui::Layout::left_to_right(egui::Align::Min).with_main_wrap(true), |ui| {
                        ui.set_width(96.0);
                        ui.label(RichText::new(n).size(11.5).color(MUTED));
                    });
                    ui.add(egui::Label::new(RichText::new(v).size(12.0)).wrap());
                    ui.end_row();
                }
            });
        }
    }
}

/// 出典と、IFC にあった説明のうち、中身のあるもの
fn origins(s: &Site) -> impl Iterator<Item = (&'static str, &str)> {
    [("出典", s.source.as_str()), ("IFC にあった敷地の説明", s.note.as_str())].into_iter().filter(|v| !v.1.is_empty())
}

fn label(c: Choice) -> &'static str {
    paint::choices().find(|x| x.0 == c).map_or("", |x| x.1)
}

/// 材料の行：色の見本、名前、仕上げ
fn swatch(ui: &mut Ui, on: bool, p: &Paint) -> egui::Response {
    let start = ui.cursor().min;
    let r = item(ui, on, &format!("      {}", p.name), label(p.choice)).on_hover_text(&p.name).interact(Sense::click());
    let rgb = p.look().rgb.map(|v| (v * 255.0).round() as u8);
    let square = Rect::from_min_size(start + vec2(4.0, 4.0), vec2(13.0, 13.0));
    ui.painter().rect(square, 0.0, Color32::from_rgb(rgb[0], rgb[1], rgb[2]), Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
    r
}

impl App {
    /// 見る画面と編集の画面を切り替える
    pub(super) fn toggle_viewer(&mut self) {
        self.viewer.on = !self.viewer.on;
        self.tool = Tool::Select;
        self.input.points.clear();
        if self.viewer.on && self.layout != Layout::Space {
            self.go(Layout::Space);
        }
    }
}

// ---- Swift の画面 ----

impl App {
    /// IFC に入っていた部材の情報：まとまりの名前と、項目の名前と値
    pub(super) fn facts(&mut self, id: Id) -> Vec<Fact> {
        if self.viewer.facts.as_ref().is_none_or(|f| f.0 != id) {
            let all = self.doc.data.assets.values().find_map(|a| if let Content::Facts(f) = &a.content { Some(f) } else { None });
            self.viewer.facts = Some((id, all.map_or(vec![], |f| f.of(id))));
        }
        self.viewer.facts.as_ref().map_or(vec![], |f| f.1.clone())
    }

    /// 見る画面の設定。部材を選んでいれば、その部材の情報。
    pub(super) fn viewer_page(&mut self, p: &mut super::page::Page) {
        p.title = crate::export::name(&self.doc.path);
        if p.button("編集の道具を出す") {
            return self.run(Action::Viewer);
        }
        if !self.selected.is_empty() {
            return self.viewed(p);
        }
        if let Some(s) = self.doc.data.sites.values().next() {
            if !s.file.is_empty() {
                p.info("ファイル", &s.file);
            }
        }
        p.check("3Dに影を付ける", &mut self.viewer.shade);
        p.help("日時の設定に合わせた影を付けます");
        p.check("3Dをリアルに表示する", &mut self.viewer.fine);
        p.help(FINE_HELP);
        let mut light = self.viewer.light.clone();
        p.fold("保存した視点", true, |p| {
            self.view_rows(p, Some(&mut light));
            if p.button("候補を作り直す") {
                self.suggest_views();
            }
            p.help("外観と室内の視点を、今の建物と周辺に合わせて選び直します");
        });
        p.fold("日時と天気", false, |p| {
            super::render::hour_row(p, &mut light.hour);
            light.month = p.whole("月", light.month as i64, "月", 1..=12).map_or(light.month, |n| n as u32);
            p.slide("雲", &mut light.clouds, 0.0..=1.0, 0.05, "", true);
            super::render::haze_row(p, &mut light.haze);
            p.slide("明るさ", &mut light.exposure, -3.0..=3.0, 0.1, "", true);
            super::render::dusk_row(p, &mut light);
            super::render::vivid_row(p, &mut light.vivid);
            super::render::town_row(p, &mut light.town);
        });
        self.viewer.light = light;
        p.fold("周辺", false, |p| {
            let there = self.doc.data.groups.values().any(|g| g.name == around::NAME);
            p.choose("種類", &mut self.viewer.around, &Around::ALL.map(|a| (a.0, a.1)));
            let names: &[&str] = if there { &["置き直す", "消す"] } else { &["まとめて置く"] };
            match p.buttons(names) {
                Some(0) => self.put_around(self.viewer.around),
                Some(_) => self.commit("周辺を消す", around::clear(&self.doc.data)),
                None => {}
            }
            p.help("地面、道路、木などを、建物の大きさに合わせて置きます");
        });
        self.paint_rows(p, None);
        if let Some((id, s)) = self.doc.data.sites.iter().next().map(|(i, s)| (*i, s.clone())) {
            p.fold("敷地", false, |p| {
                match (s.latitude, s.longitude) {
                    (Some(a), Some(b)) => p.info("位置", &format!("緯度 {a:.4}°　経度 {b:.4}°")),
                    _ => p.note("IFC に位置がないので、東京として日差しを計算します"),
                }
                origins(&s).for_each(|(n, v)| p.info(n, v));
                let mut north = s.north;
                if p.number("北の向き", &mut north, "°", -180.0..=180.0) {
                    self.viewer.light.north = north;
                    self.commit("北の向きを変更", vec![(id, Some(Item::Site(Site { north, ..s.clone() })))]);
                }
            });
        }
    }

    /// 選んだ部材の、IFC の情報と材料
    fn viewed(&mut self, p: &mut super::page::Page) {
        p.title = format!("{} 個を選択中", crate::text::number(self.selected.len() as f64));
        let one = self.selected.iter().next().copied().filter(|_| self.selected.len() == 1);
        if p.button("選択を解除") {
            return self.selected.clear();
        }
        let Some(id) = one else { return };
        let Some(e) = self.doc.data.elements.get(&id).cloned() else { return };
        let facts = self.facts(id);
        if facts.is_empty() {
            p.note("この部材には、IFC の情報がありません");
        }
        for (name, list) in &facts {
            p.fold(name, true, |p| list.iter().for_each(|(n, v)| p.info(n, v)));
        }
        let t = self.doc.data.types.get(&e.ty);
        let used: Vec<u8> = match &e.body {
            Body::Mesh { shape, .. } => self.doc.data.assets.get(shape).and_then(|a| if let Content::Shape(s) = &a.content { Some(s.mat.clone()) } else { None }).unwrap_or_default(),
            _ => vec![],
        };
        let own = [t.and_then(|t| t.paint), t.and_then(|t| t.inner_paint)];
        let list: Vec<Id> = self.doc.data.paints.iter().filter(|(i, p)| own.contains(&Some(**i)) || used.contains(&p.slot)).map(|p| *p.0).collect();
        self.paint_rows(p, Some(&list));
    }

    /// 取り込んだ材料と仕上げの対応。only があれば、その材料だけを並べる。
    pub(super) fn paint_rows(&mut self, p: &mut super::page::Page, only: Option<&[Id]>) {
        let list: Vec<(Id, Paint)> = self.doc.data.paints.iter().filter(|q| only.is_none_or(|o| o.contains(q.0))).map(|(i, q)| (*i, q.clone())).collect();
        if list.is_empty() {
            return;
        }
        p.heading("材料と仕上げ");
        let choices: Vec<(Choice, &str)> = paint::choices().collect();
        for (id, q) in list {
            let mut next = q.clone();
            let mut pick = false;
            let share = self.rules_file().map(|f| self.viewer.rules.get_or_insert_with(|| Rules::load(Some(&f))).shares(&q));
            let mut to = share;
            p.fold_as(&format!("材料{id}"), &format!("{}　{}", q.name, label(q.choice)), only.is_some(), |p| {
                p.choose("仕上げ", &mut next.choice, &choices);
                if let Some(c) = p.color("色", q.look().rgb.map(|v| (v * 255.0).round() as u8)) {
                    next.tint = Some(c);
                }
                if q.rgb.is_some() && q.tint != q.rgb && p.button("IFCの色に戻す") {
                    next.tint = q.rgb;
                }
                if q.tint.is_some() && q.choice != paint::PLAIN && p.button("仕上げの標準の色") {
                    next.tint = None;
                }
                pick = p.button("使っている部材を選ぶ");
                if let Some(now) = share {
                    let (mut on, mut color) = (now.is_some(), now == Some(true));
                    p.check("ほかの建物にも使う", &mut on);
                    p.help("これから開く IFC の同じ名前の材料にも、この仕上げを使います");
                    if on {
                        p.check("色も合わせる", &mut color);
                    }
                    to = Some(on.then_some(color));
                }
            });
            if pick {
                let ids = self.painted(id, q.slot);
                self.select(ids, false);
            }
            if let (Some(to), true) = (to, to != share) {
                self.edit_rules(|r| r.share(&q, to));
            }
            if next != q {
                self.set_paint(id, next);
            }
        }
    }
}
