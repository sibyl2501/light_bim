//! 下図の表示、縮尺と位置の合わせ方、読み込みの画面。IFC の読み込みもここで受け取る。

use super::tools::Screen;
use super::{App, Tool};
use crate::asset::{Asset, Content, Lines};
use crate::doc::*;
use crate::gltf::{Model, Ready};
use crate::ifc_read::{How, Imported, Watch};
use crate::asset::{self, Loaded, ink};
use anyhow::Result;
use egui::{Color32, ComboBox, Pos2, Rect, RichText, Stroke, Ui, pos2, vec2};
use glam::DVec2;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use super::theme::MUTED;

/// 裏で読み込んだ結果
enum Arrived {
    Underlay(Result<Loaded>),
    Ifc(PathBuf, How, Result<Imported>),
    Model(Result<Model>),
    /// 部品にする準備ができたモデル：(名前, 内容, 人を置き換えるか)
    Ready(String, Result<Ready>, bool),
}

/// 読み込む前に決めること（PDF のページと、紙の縮尺）
pub struct Ask {
    path: PathBuf,
    pages: usize,
    page: usize,
    paper: f64,
}

/// 裏で進めている読み込み
struct Job {
    text: String,
    result: Receiver<Arrived>,
    /// IFC の読み込みの進み具合
    watch: Option<Arc<Watch>>,
}

impl Job {
    fn new(text: &str, result: Receiver<Arrived>) -> Option<Job> {
        Some(Job { text: text.into(), result, watch: None })
    }
}

#[derive(Default)]
pub struct Underlays {
    /// 設定を編集している下図
    pub current: Option<Id>,
    /// 2点のクリックで位置を合わせる。false なら縮尺を合わせる。
    pub moving: bool,
    pub ask: Option<Ask>,
    job: Option<Job>,
    textures: HashMap<Id, egui::TextureHandle>,
    /// 素材ごとの、折れ線の範囲。見える線を選び出すために使う。
    boxes: HashMap<Id, Vec<[f32; 4]>>,
}

impl Underlays {
    pub fn busy(&self) -> Option<&str> {
        self.job.as_ref().map(|j| j.text.as_str())
    }

    /// 裏の読み込みの説明と、終わった割合（分かるときだけ）
    pub fn progress(&self) -> Option<(&str, Option<f32>)> {
        self.job.as_ref().map(|j| (j.text.as_str(), j.watch.as_ref().map(|w| w.part())))
    }
}

fn boxes(l: &Lines) -> Vec<[f32; 4]> {
    l.paths.iter().map(|p| p.1.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, q| [b[0].min(q[0]), b[1].min(q[1]), b[2].max(q[0]), b[3].max(q[1])])).collect()
}

impl App {
    /// 作図面の背景を、暗い色か明るい色に替える
    pub fn darken(&mut self, on: bool) {
        super::theme::set_dark(on);
        // 下図の画像は背景に合わせて色を入れ替えているので、作り直す
        self.under.textures.clear();
    }

    /// ファイルを選んで読み込む
    pub fn pick_underlay(&mut self) {
        let types = ["pdf", "dxf", "png", "jpg", "jpeg", "bmp", "webp"];
        if let Some(p) = rfd::FileDialog::new().add_filter("図面・画像", &types).pick_file() {
            self.ask_underlay(&p);
        }
    }

    pub fn ask_underlay(&mut self, path: &Path) {
        let pdf = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
        match asset::pages(path) {
            Ok(pages) if pdf => self.under.ask = Some(Ask { path: path.into(), pages, page: 0, paper: 100.0 }),
            Ok(_) => self.load_underlay(path.into(), 0, 1.0),
            Err(e) => self.say(format!("{e:#}")),
        }
    }

    pub fn load_underlay(&mut self, path: PathBuf, page: usize, paper: f64) {
        let (tx, rx) = channel();
        self.under.job = Job::new("下図を読み込んでいます…", rx);
        std::thread::spawn(move || tx.send(Arrived::Underlay(asset::load(&path, page, paper))));
    }

    pub fn pick_ifc(&mut self, how: How) {
        if let Some(p) = rfd::FileDialog::new().add_filter("IFC", &["ifc"]).pick_file() {
            self.load_ifc(p, how);
        }
    }

    pub fn load_ifc(&mut self, path: PathBuf, how: How) {
        let (tx, rx) = channel();
        let watch = Arc::new(Watch::default());
        self.under.job = Some(Job { text: "IFCを読み込んでいます…".into(), result: rx, watch: Some(watch.clone()) });
        let rules = crate::paint::Rules::load(self.rules_file().as_deref());
        std::thread::spawn(move || {
            let r = crate::ifc_read::load_watched(&path, how, &rules, &watch);
            tx.send(Arrived::Ifc(path, how, r))
        });
    }

    pub fn load_model(&mut self, path: PathBuf) {
        let (tx, rx) = channel();
        self.under.job = Job::new("3Dモデルを読み込んでいます…", rx);
        std::thread::spawn(move || tx.send(Arrived::Model(crate::gltf::open(&path))));
    }

    /// 画像を調べ、画面用の粗い形を作る。時間がかかるので、裏で行う。
    pub(super) fn make_model(&mut self, a: super::models::Ask) {
        let (tx, rx) = channel();
        self.under.job = Job::new("3Dモデルを準備しています…", rx);
        std::thread::spawn(move || {
            let (name, r, replace) = a.make();
            tx.send(Arrived::Ready(name, r, replace))
        });
    }

    /// 裏の処理が異常終了した状態を作る（操作の自動確認用）
    pub fn lose_job(&mut self) {
        self.under.job = Job::new("試験", channel().1);
    }

    /// 裏の読み込みをやめる。建物は変わらない。
    pub fn cancel_job(&mut self) {
        let Some(job) = self.under.job.take() else { return };
        if let Some(w) = job.watch {
            w.cancel();
        }
        self.say("読み込みを中止しました");
    }

    /// 裏の読み込みが終わっていれば、建物に加える
    pub fn receive(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.under.job else { return };
        let arrived = match job.result.try_recv() {
            Ok(a) => a,
            Err(TryRecvError::Empty) => return ctx.request_repaint_after(std::time::Duration::from_millis(100)),
            Err(TryRecvError::Disconnected) => {
                // 裏の処理が、結果を返さずに終わった
                self.under.job = None;
                return self.say("読み込みの途中で問題が起きました。ファイルが壊れているか、対応していない書き方が含まれています");
            }
        };
        self.under.job = None;
        match arrived {
            Arrived::Underlay(Ok(l)) => self.place_underlay(l),
            Arrived::Ifc(path, how, Ok(i)) => {
                if let Err(e) = self.new_from_ifc(&path, i, how) {
                    self.say(format!("{e:#}"));
                }
            }
            Arrived::Model(Ok(m)) => {
                if let Err(e) = self.ask_model(m) {
                    self.say(format!("{e:#}"));
                }
            }
            Arrived::Ready(name, r, replace) => {
                if let Err(e) = r.and_then(|r| self.add_model(&name, r, replace)) {
                    self.say(format!("{e:#}"));
                }
            }
            Arrived::Model(Err(e)) | Arrived::Underlay(Err(e)) | Arrived::Ifc(.., Err(e)) => self.say(format!("{e:#}")),
        }
    }

    fn place_underlay(&mut self, l: Loaded) {
        let (asset, id) = (self.doc.new_id(), self.doc.new_id());
        let u = Underlay { level: self.level, asset, at: l.at, angle: 0.0, scale: l.scale, alpha: 0.7, shown: true, off: l.off };
        self.commit("下図を読み込み", vec![(asset, Some(Item::Asset(l.asset))), (id, Some(Item::Underlay(u)))]);
        self.set_tool(Tool::Underlay);
        self.under.current = Some(id);
        self.under.moving = l.sized;
        self.say(if l.sized { "下図を読み込みました。2点をクリックすると、位置を合わせられます" } else { "画像を読み込みました。長さの分かる2点をクリックして、縮尺を合わせてください" });
    }

    /// 取り込んだ IFC から、新しい建物のファイルを作る
    fn new_from_ifc(&mut self, path: &Path, i: Imported, how: How) -> Result<()> {
        let name = crate::export::name(path);
        let dir = super::documents();
        let to = (1..).map(|n| dir.join(if n == 1 { format!("{name}.lbim") } else { format!("{name} {n}.lbim") })).find(|p| !p.exists()).unwrap_or_default();
        self.open_ifc(&to, i, how)
    }

    /// 読み込んだ IFC から新しい建物のファイル to を作り、開く。見るためなら、3Dの画面にして視点の候補も作る。
    pub fn open_ifc(&mut self, to: &Path, i: Imported, how: How) -> Result<()> {
        let report = i.report.clone();
        self.open(to, Some(crate::build::Template::Blank))?;
        let items = i.items(&mut self.doc);
        self.doc.commit("IFCを読み込み", items);
        self.reload();
        self.enter();
        self.windows.report = Some(report);
        if how == How::View {
            self.run(super::Action::Layout(super::Layout::Space));
            self.suggest_views();
            if let Some(id) = self.doc.data.scenes.keys().next().copied() {
                self.look_from(id);
            }
        }
        Ok(())
    }

    /// 下図の上の2点をクリックし終えたときの処理。縮尺では、続けて打ち込む長さを待つ。
    pub fn align_underlay(&mut self) {
        let ([a, b], Some(id)) = (&self.input.points[..], self.under.current) else { return };
        let (a, b) = (a.truncate(), b.truncate());
        let Some(mut u) = self.doc.data.underlays.get(&id).cloned().filter(|_| self.under.moving) else { return };
        u.at = (DVec2::from(u.at) + b - a).into();
        self.commit("下図の位置を合わせる", vec![(id, Some(Item::Underlay(u)))]);
        self.input.points.clear();
    }

    /// クリックした2点の間が len（mm）になるよう、1点目を動かさずに拡大する
    pub fn scale_underlay(&mut self, len: f64) {
        let ([a, b], Some(id)) = (&self.input.points[..], self.under.current) else { return };
        let (a, now) = (a.truncate(), a.truncate().distance(b.truncate()));
        let Some(mut u) = self.doc.data.underlays.get(&id).cloned() else { return };
        if now < 1.0 || len < 1.0 {
            return self.say("2点が近すぎるか、長さが正しくありません");
        }
        let k = len / now;
        u.at = (a + (DVec2::from(u.at) - a) * k).into();
        u.scale *= k;
        self.commit("下図の縮尺を合わせる", vec![(id, Some(Item::Underlay(u)))]);
        self.input.points.clear();
        self.input.typed.clear();
        self.say(format!("縮尺を合わせました（{:.3}倍）", k));
    }

    /// 作業中の階の、表示している下図
    fn shown(&self) -> impl Iterator<Item = (&Id, &Underlay, &Asset)> {
        self.doc.data.underlays.iter().filter(|u| u.1.level == self.level && u.1.shown).filter_map(|(i, u)| Some((i, u, self.doc.data.assets.get(&u.asset)?)))
    }

    /// 点 p から reach（mm）以内にある下図の線の端点と、線分
    pub fn underlay_near(&self, p: DVec2, reach: f64) -> (Vec<DVec2>, Vec<(DVec2, DVec2)>) {
        let (mut nodes, mut lines) = (vec![], vec![]);
        for (_, u, a) in self.shown() {
            let (Content::Lines(l), Some(boxes)) = (&a.content, self.under.boxes.get(&u.asset)) else { continue };
            let (q, r) = (u.local(p).as_vec2(), (reach / u.scale) as f32);
            for (b, (layer, path)) in boxes.iter().zip(&l.paths) {
                if q.x < b[0] - r || q.x > b[2] + r || q.y < b[1] - r || q.y > b[3] + r || u.off.contains(layer) {
                    continue;
                }
                let place = |p: [f32; 2]| u.place(DVec2::new(p[0] as f64, p[1] as f64));
                for w in path.windows(2) {
                    let (a, b) = (place(w[0]), place(w[1]));
                    let d = (b - a).normalize_or_zero();
                    let t = (p - a).dot(d);
                    if (p - a).perp_dot(d).abs() < reach && t > -reach && t < a.distance(b) + reach {
                        lines.push((a, d));
                        nodes.extend([a, b].into_iter().filter(|n| n.distance(p) < reach));
                    }
                }
                if lines.len() > 200 {
                    return (nodes, lines);
                }
            }
        }
        (nodes, lines)
    }

    /// 平面に下図を描く。白い紙は透明にし、線だけを建物に重ねる。
    pub(super) fn paint_underlays(&mut self, p: &egui::Painter, s: &Screen) {
        let need: Vec<(Id, Content)> = self
            .shown()
            .filter(|(_, u, _)| !self.under.textures.contains_key(&u.asset) && !self.under.boxes.contains_key(&u.asset))
            .map(|(_, u, a)| (u.asset, a.content.clone()))
            .collect();
        for (id, c) in need {
            match c {
                Content::Picture(pic) => {
                    // 暗い背景では、黒い線が見えるように明暗を入れ替える
                    let flip = |v: u8, a: u8| if super::theme::dark() { a.saturating_sub(v) } else { v };
                    let pixels = ink(&pic.rgba()).into_iter().map(|c| Color32::from_rgba_premultiplied(flip(c[0], c[3]), flip(c[1], c[3]), flip(c[2], c[3]), c[3])).collect();
                    let image = egui::ColorImage::new([pic.w as usize, pic.h as usize], pixels);
                    self.under.textures.insert(id, p.ctx().load_texture(format!("underlay{id}"), image, egui::TextureOptions::LINEAR));
                }
                Content::Lines(l) => drop(self.under.boxes.insert(id, boxes(&l))),
                Content::Shape(_) | Content::Facts(_) | Content::Texture(_) => {}
            }
        }
        let z = self.work_z();
        let clip = p.clip_rect();
        let at = |q: DVec2| s.at(q.extend(z)).map_or(Pos2::ZERO, |p| p.0);
        for (_, u, a) in self.shown() {
            match &a.content {
                Content::Picture(pic) => {
                    let Some(t) = self.under.textures.get(&u.asset) else { continue };
                    let (w, h) = (pic.w as f64, pic.h as f64);
                    let mut m = egui::Mesh::with_texture(t.id());
                    let tint = Color32::from_white_alpha((u.alpha * 255.0) as u8);
                    for (c, uv) in [([0.0, 0.0], [0.0, 1.0]), ([w, 0.0], [1.0, 1.0]), ([w, h], [1.0, 0.0]), ([0.0, h], [0.0, 0.0])] {
                        m.vertices.push(egui::epaint::Vertex { pos: at(u.place(c.into())), uv: pos2(uv[0], uv[1]), color: tint });
                    }
                    m.indices = vec![0, 1, 2, 0, 2, 3];
                    p.add(m);
                }
                Content::Lines(l) => {
                    let Some(boxes) = self.under.boxes.get(&u.asset) else { continue };
                    let ink = Stroke::new(1.0, super::theme::pick(Color32::from_rgb(20, 90, 170), Color32::from_rgb(110, 176, 240)).gamma_multiply(u.alpha as f32));
                    // 画面に入る線を選び、多すぎるときは小さく見えるものから省く
                    let to = |p: [f32; 2]| at(u.place(DVec2::new(p[0] as f64, p[1] as f64)));
                    let px = to([1000.0, 0.0]).distance(to([0.0, 0.0])) / 1000.0;
                    let seen: Vec<(usize, f32)> = boxes
                        .iter()
                        .enumerate()
                        .filter(|(i, b)| !u.off.contains(&l.paths[*i].0) && Rect::from_points(&[to([b[0], b[1]]), to([b[2], b[1]]), to([b[2], b[3]]), to([b[0], b[3]])]).expand(1.0).intersects(clip))
                        .map(|(i, b)| (i, (b[2] - b[0]).max(b[3] - b[1]) * px))
                        .collect();
                    let least = [0.7f32, 1.5, 3.0, 6.0, 12.0, 24.0].into_iter().find(|k| seen.iter().filter(|s| s.1 > *k).map(|s| l.paths[s.0].1.len()).sum::<usize>() < 60_000).unwrap_or(48.0);
                    for (i, _) in seen.into_iter().filter(|s| s.1 > least) {
                        p.add(egui::Shape::line(l.paths[i].1.iter().map(|q| to(*q)).collect(), ink));
                    }
                    for t in l.texts.iter().filter(|t| !u.off.contains(&t.layer)) {
                        let (size, c) = (t.size * px, to(t.at));
                        if size < 5.0 || !clip.expand(200.0).contains(c) {
                            continue;
                        }
                        let g = p.layout_no_wrap(t.text.clone(), egui::FontId::proportional((size * 1.2).min(200.0)), ink.color);
                        let turn = egui::emath::Rot2::from_angle(-(t.angle + u.angle as f32).to_radians());
                        let mut shape = egui::epaint::TextShape::new(c - turn * vec2(0.0, g.size().y * 0.8), g, ink.color);
                        shape.angle = turn.angle();
                        p.add(shape);
                    }
                }
                Content::Shape(_) | Content::Facts(_) | Content::Texture(_) => {}
            }
        }
    }

    /// 右の欄：下図の一覧と設定
    pub(super) fn underlay_panel(&mut self, ui: &mut Ui) {
        if ui.add(super::theme::act("下図を読み込む…")).clicked() {
            self.pick_underlay();
        }
        ui.label(RichText::new("PDF、DXF、PNG、JPEGなど。作業中の階の平面に敷きます。").small().color(MUTED));
        let list: Vec<(Id, Underlay, String)> = self
            .doc
            .data
            .underlays
            .iter()
            .filter(|u| u.1.level == self.level)
            .map(|(i, u)| (*i, u.clone(), self.doc.data.assets.get(&u.asset).map_or(String::new(), |a| a.name.clone())))
            .collect();
        if self.under.current.is_none_or(|c| !list.iter().any(|l| l.0 == c)) {
            self.under.current = list.first().map(|l| l.0);
        }
        for (id, u, name) in &list {
            ui.horizontal(|ui| {
                let mut shown = u.shown;
                if ui.checkbox(&mut shown, "").on_hover_text("表示する").changed() {
                    self.commit("下図の表示を切り替え", vec![(*id, Some(Item::Underlay(Underlay { shown, ..u.clone() })))]);
                }
                if super::theme::item(ui, self.under.current == Some(*id), name, "").clicked() {
                    self.under.current = Some(*id);
                }
            });
        }
        let Some((id, u, _)) = list.into_iter().find(|l| Some(l.0) == self.under.current) else { return };
        ui.separator();
        ui.radio_value(&mut self.under.moving, false, "2点の長さで縮尺を合わせる");
        ui.radio_value(&mut self.under.moving, true, "2点で位置を合わせる");
        ui.label(RichText::new(if self.under.moving { "下図の上の点、動かしたい先（通り芯の交点など）の順にクリックします" } else { "寸法の分かる線の両端をクリックし、長さ（mm）を打って Enter" }).small().color(MUTED));
        ui.separator();
        let mut next = u.clone();
        for (k, l) in ["x", "y"].iter().enumerate() {
            if let Some(v) = super::theme::row(ui, &format!("位置 {l}"), |ui| super::theme::field(ui, ("under", k, id), u.at[k], " mm", -1e8..=1e8)) {
                next.at[k] = v;
            }
        }
        if let Some(v) = super::theme::row(ui, "向き", |ui| super::theme::field(ui, ("under angle", id), u.angle, "°", -360.0..=360.0)) {
            next.angle = v;
        }
        let key = ui.scope_id().with(("alpha", id));
        let mut alpha = ui.data(|d| d.get_temp::<f64>(key)).unwrap_or(u.alpha);
        let r = super::theme::row(ui, "濃さ", |ui| {
            ui.spacing_mut().slider_width = 130.0;
            ui.add(egui::Slider::new(&mut alpha, 0.1..=1.0).show_value(false))
        });
        ui.data_mut(|d| d.insert_temp(key, alpha));
        if r.drag_stopped() || r.changed() && !r.dragged() {
            next.alpha = alpha;
            ui.data_mut(|d| d.remove::<f64>(key));
        }
        if let Some(Content::Lines(l)) = self.doc.data.assets.get(&u.asset).map(|a| a.content.clone()) {
            egui::CollapsingHeader::new(format!("レイヤー　{}", l.layers.len())).show(ui, |ui| {
                for (i, name) in l.layers.iter().enumerate() {
                    let i = i as u16;
                    let mut on = !u.off.contains(&i);
                    if ui.checkbox(&mut on, name).changed() {
                        if on { next.off.retain(|k| *k != i) } else { next.off.push(i) }
                    }
                }
            });
        }
        if next != u {
            self.commit("下図の設定を変更", vec![(id, Some(Item::Underlay(next)))]);
        }
        if ui.add(super::theme::act("この下図を削除")).clicked() {
            // ほかの下図で使っていなければ、素材も消す
            let shared = self.doc.data.underlays.iter().any(|(i, o)| *i != id && o.asset == u.asset);
            let mut items = vec![(id, None)];
            if !shared {
                items.push((u.asset, None));
            }
            self.commit("下図を削除", items);
        }
    }

    /// PDF のページと縮尺を尋ねる画面、読み込みの結果
    pub(super) fn underlay_dialogs(&mut self, ctx: &egui::Context) {
        let center = |title: &'static str| egui::Window::new(title).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]);
        if let Some(mut a) = self.under.ask.take() {
            let (mut open, mut go) = (true, false);
            center("PDFを下図にする").open(&mut open).show(ctx, |ui| {
                ui.label(a.path.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned()));
                ui.horizontal(|ui| {
                    ui.label("ページ");
                    let mut n = a.page + 1;
                    ui.add(egui::DragValue::new(&mut n).range(1..=a.pages).suffix(format!(" / {}", a.pages)));
                    a.page = n - 1;
                });
                ui.horizontal(|ui| {
                    ui.label("図面の縮尺");
                    ComboBox::from_id_salt("paper scale").selected_text(format!("1/{}", a.paper)).show_ui(ui, |ui| {
                        for s in [1.0, 10.0, 20.0, 30.0, 50.0, 100.0, 150.0, 200.0, 250.0, 300.0, 500.0, 600.0] {
                            ui.selectable_value(&mut a.paper, s, format!("1/{s}"));
                        }
                    });
                });
                ui.label(RichText::new("紙に縮小して印刷したPDFなどは、読み込んだ後に2点の長さで縮尺を合わせられます。").small().color(MUTED));
                go = ui.add(super::theme::main_act("読み込む")).clicked();
            });
            if go {
                self.load_underlay(a.path, a.page, a.paper);
            } else if open {
                self.under.ask = Some(a);
            }
        }
        if let Some(report) = self.windows.report.take() {
            let mut open = true;
            center("IFCの読み込み結果").open(&mut open).show(ctx, |ui| {
                for l in &report {
                    ui.label(l);
                }
            });
            if open {
                self.windows.report = Some(report);
            }
        }
    }
}

// ---- Swift の画面 ----

impl App {
    /// 作業中の階の下図の一覧と設定
    pub(super) fn underlay_page(&mut self, p: &mut super::page::Page) {
        use super::page::{Line, Pick};
        if p.button("下図を読み込む…") {
            self.pick_underlay();
        }
        p.note("PDF、DXF、PNG、JPEGなど。作業中の階の平面に敷きます。");
        let list: Vec<(Id, Underlay)> = self.doc.data.underlays.iter().filter(|u| u.1.level == self.level).map(|(i, u)| (*i, u.clone())).collect();
        if self.under.current.is_none_or(|c| !list.iter().any(|l| l.0 == c)) {
            self.under.current = list.first().map(|l| l.0);
        }
        let name = |u: &Underlay| self.doc.data.assets.get(&u.asset).map_or(String::new(), |a| a.name.clone());
        let lines = list.iter().map(|(i, u)| Line { text: name(u), on: self.under.current == Some(*i), check: Some(u.shown), ..Default::default() }).collect();
        match p.list("下図", lines) {
            Some(Pick::Check(n, shown)) => self.commit("下図の表示を切り替え", vec![(list[n].0, Some(Item::Underlay(Underlay { shown, ..list[n].1.clone() })))]),
            Some(Pick::Line(n)) => self.under.current = Some(list[n].0),
            None => {}
        }
        let Some((id, u)) = list.into_iter().find(|l| Some(l.0) == self.under.current) else { return };
        p.heading("選んだ下図");
        p.switch("2点の使い方", &mut self.under.moving, &[(false, "縮尺を合わせる"), (true, "位置を合わせる")]);
        p.note(if self.under.moving { "下図の上の点、動かしたい先（通り芯の交点など）の順にクリックします" } else { "寸法の分かる線の両端をクリックし、長さ（mm）を打って Enter" });
        let mut next = u.clone();
        let [x, y] = &mut next.at;
        p.numbers("位置", [x, y], ["x", "y"], -1e8..=1e8);
        p.number("向き", &mut next.angle, "°", -360.0..=360.0);
        let mut alpha = u.alpha as f32;
        if p.slide("濃さ", &mut alpha, 0.1..=1.0, 0.05, "", false) {
            next.alpha = alpha as f64;
        }
        if let Some(Content::Lines(l)) = self.doc.data.assets.get(&u.asset).map(|a| a.content.clone()) {
            p.fold(&format!("レイヤー　{}", l.layers.len()), false, |p| {
                for (i, name) in l.layers.iter().enumerate() {
                    let i = i as u16;
                    let mut on = !u.off.contains(&i);
                    if p.check(name, &mut on) {
                        if on { next.off.retain(|k| *k != i) } else { next.off.push(i) }
                    }
                }
            });
        }
        if next != u {
            self.commit("下図の設定を変更", vec![(id, Some(Item::Underlay(next)))]);
        }
        if p.button("この下図を削除") {
            // ほかの下図で使っていなければ、素材も消す
            let shared = self.doc.data.underlays.iter().any(|(i, o)| *i != id && o.asset == u.asset);
            let mut items = vec![(id, None)];
            if !shared {
                items.push((u.asset, None));
            }
            self.commit("下図を削除", items);
        }
    }

    /// PDF のページと縮尺を決める画面
    pub(super) fn pdf_page(&mut self, p: &mut super::page::Page) {
        p.title = "PDFを下図にする".into();
        let Some(mut a) = self.under.ask.take() else { return };
        p.info("ファイル", &a.path.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned()));
        if let Some(n) = p.whole("ページ", a.page as i64 + 1, &format!("/ {}", a.pages), 1..=a.pages as i64) {
            a.page = n as usize - 1;
        }
        let list = [1.0, 10.0, 20.0, 30.0, 50.0, 100.0, 150.0, 200.0, 250.0, 300.0, 500.0, 600.0].map(|s| (s, format!("1/{s}")));
        p.choose("図面の縮尺", &mut a.paper, &list);
        p.note("紙に縮小して印刷したPDFなどは、読み込んだ後に2点の長さで縮尺を合わせられます。");
        if p.main("読み込む") {
            self.load_underlay(a.path, a.page, a.paper);
        } else {
            self.under.ask = Some(a);
        }
    }
}
