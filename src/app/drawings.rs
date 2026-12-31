//! 「図面」のタブ。図面の選択、用紙と縮尺、下見、書き出し。

use super::App;
use super::later::{Got, Later, SOON};
use super::theme::{CANVAS, act, choice, heading, item, main_act, row};
use crate::derive::Model;
use crate::doc::Data;
use crate::export::{self, Target};
use crate::sheet::{Dash, PAPERS, Page, Paper, Prim, Settings, Sheet, compose};
use egui::{Color32, ComboBox, DragValue, FontId, Frame, Margin, Pos2, Rect, ScrollArea, Sense, Shape, Stroke, Ui, pos2, vec2};
use glam::DVec2;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

/// 別のスレッドで進めている書き出し
struct Job {
    done: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    total: usize,
    result: Receiver<anyhow::Result<PathBuf>>,
}

/// 下見の条件：図面、用紙、縮尺、編集の回数、図面の番号と全体の枚数
type Key = (Sheet, Paper, f64, u64, (usize, usize));

/// 「図面」のタブの状態：図面の一覧、用紙と縮尺、下見、書き出し
pub struct Drawings {
    /// 図面と、書き出すものに選んでいるか
    list: Vec<(Sheet, bool)>,
    /// 一覧を作ったときの編集の回数
    made: Option<u64>,
    /// 自分で追加した断面
    own: Vec<Sheet>,
    paper: Paper,
    scale: f64,
    /// 追加する断面の (x で切るか, 位置, 奥行き)
    cut: (bool, f64, f64),
    /// 表の図面。何枚になるかは、表を計算すると分かる。
    tables: Vec<Sheet>,
    counting: Option<Later<Vec<Sheet>>>,
    /// 下見している図面
    shown: usize,
    /// 下見の図形と、別のスレッドで作っている途中のもの
    page: Option<(Key, Page)>,
    making: Option<(Key, Later<Page>)>,
    job: Option<Job>,
}

impl Drawings {
    pub fn new() -> Self {
        Drawings {
            list: vec![],
            made: None,
            own: vec![],
            paper: PAPERS[0],
            scale: 0.0,
            cut: (true, 0.0, 6000.0),
            tables: vec![],
            counting: None,
            shown: 0,
            page: None,
            making: None,
            job: None,
        }
    }

    /// 建物の今の内容に合わせて図面の一覧を作り直す。表の枚数は別のスレッドで数え、wait の間に終わらなければ、後から一覧に加える。
    fn sync(&mut self, app: &App, wait: Duration) {
        let (data, edits) = (&app.doc.data, app.cache.edits);
        let mut wait = wait;
        if self.made != Some(edits) {
            let (copy, model) = (data.clone(), app.model.share());
            self.counting = Some(Later::start(&app.work.ctx, move || export::tables(&copy, &model)));
            wait = wait.max(SOON);
            self.relist(data, edits);
        }
        let Some(l) = &self.counting else { return };
        self.tables = match l.get(wait) {
            Got::Yet => return,
            Got::Done(t) => t,
            Got::Lost => vec![],
        };
        self.counting = None;
        self.relist(data, edits);
    }

    /// 図面の一覧を作り直す。外した図面は外したままにする。
    fn relist(&mut self, data: &Data, edits: u64) {
        if self.made.is_none() {
            let g = crate::build::grid_positions(data, true);
            self.cut.1 = g.first().zip(g.last()).map_or(0.0, |(a, b)| ((a + b) / 2.0).round());
        }
        self.made = Some(edits);
        let shown = self.list.get(self.shown).map(|s| s.0);
        let old = std::mem::take(&mut self.list);
        let sheets = export::standard(data).into_iter().chain(self.tables.iter().copied()).chain(self.own.iter().copied());
        self.list = sheets.map(|s| (s, old.iter().find(|o| o.0 == s).is_none_or(|o| o.1))).collect();
        self.shown = self.list.iter().position(|s| Some(s.0) == shown).unwrap_or(0);
    }

    /// 見ていない間は下見の図形を捨てる
    pub fn rest(&mut self) {
        (self.page, self.making) = (None, None);
    }

    /// 一覧にある図面の枚数
    pub fn count(&self) -> usize {
        self.list.len()
    }

    /// 下見か表の枚数を、別のスレッドで計算しているか
    pub fn working(&self) -> bool {
        self.counting.is_some() || self.making.is_some()
    }

    pub fn page(&self) -> Option<&Page> {
        self.page.as_ref().map(|p| &p.1)
    }
}

/// 計算に必要なデータの写しを作り、別のスレッドで書き出す。その間も編集を続けられる。
fn start(data: Data, model: Arc<Model>, sheets: Vec<Sheet>, set: Settings, path: PathBuf, ctx: egui::Context) -> Job {
    let (done, stop) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(false)));
    let (tx, result) = channel();
    let job = Job { done: done.clone(), stop: stop.clone(), total: sheets.len(), result };
    std::thread::spawn(move || {
        // PDF でなければ、フォルダに図面ごとの DXF を書く
        let pdf = path.extension().is_some_and(|e| e == "pdf");
        let to = Target { pdf: pdf.then_some(&path), dxf: (!pdf).then_some(&path) };
        let r = export::drawings(&data, &model, &sheets, &set, &to, |n| {
            done.store(n, Ordering::Relaxed);
            ctx.request_repaint();
            !stop.load(Ordering::Relaxed)
        });
        let _ = tx.send(r.map(|_| path));
        ctx.request_repaint();
    });
    job
}

impl App {
    fn sheet_settings(&self, paper: Paper, scale: f64) -> Settings {
        Settings { building: export::name(&self.doc.path), date: export::today(), paper, scale }
    }

    /// 図面の書き出しを始める。path が .pdf なら1つのPDF、フォルダなら図面ごとのDXF。
    pub fn export_drawings(&mut self, path: PathBuf, ctx: &egui::Context) {
        let Some(mut d) = self.windows.drawings.take() else { return };
        d.sync(self, Duration::MAX);
        let sheets: Vec<Sheet> = d.list.iter().filter(|s| s.1).map(|s| s.0).collect();
        d.job = Some(start(self.doc.data.clone(), self.model.share(), sheets, self.sheet_settings(d.paper, d.scale), path, ctx.clone()));
        self.windows.drawings = Some(d);
    }

    /// 断面図と立面図の一覧。標準の図面に、自分で追加した断面を加える。
    pub(super) fn views(&self) -> Vec<Sheet> {
        let own = self.windows.drawings.iter().flat_map(|d| d.own.iter().copied());
        export::standard(&self.doc.data).into_iter().chain(own).filter(|s| matches!(s, Sheet::Section { .. } | Sheet::Elevation(_))).collect()
    }

    /// 「図面」のタブを開き、その図面を下見する
    pub(super) fn show_sheet(&mut self, s: Sheet) {
        self.go(super::Layout::Sheets);
        let Some(mut d) = self.windows.drawings.take() else { return };
        d.sync(self, Duration::ZERO);
        d.shown = d.list.iter().position(|l| l.0 == s).unwrap_or(0);
        self.windows.drawings = Some(d);
    }

    /// 下見している図面
    pub(super) fn shown_sheet(&self) -> Option<Sheet> {
        let d = self.windows.drawings.as_ref()?;
        d.list.get(d.shown).map(|s| s.0)
    }

    /// 書き出しの途中か
    pub fn exporting(&self) -> bool {
        self.windows.drawings.as_ref().is_some_and(|d| d.job.is_some())
    }

    pub fn sheet_page(&self) -> Option<&Page> {
        self.windows.drawings.as_ref()?.page()
    }

    /// 「図面」のタブの画面。左が図面の一覧、右が下見。
    pub(super) fn sheets(&mut self, ui: &mut Ui) {
        let Some(mut d) = self.windows.drawings.take() else { return };
        d.sync(self, Duration::ZERO);
        let mut save = None;
        let frame = Frame::new().fill(ui.visuals().panel_fill).inner_margin(Margin::symmetric(16, 0));
        if !self.native {
            egui::Panel::left("sheets").resizable(false).exact_size(278.0).frame(frame).show(ui, |ui| save = self.sheet_list(ui, &mut d));
        }
        egui::CentralPanel::default().frame(Frame::new().fill(super::theme::pick(CANVAS, Color32::from_gray(38))).inner_margin(20)).show(ui, |ui| self.preview(ui, &mut d));
        self.windows.drawings = Some(d);
        let ctx = ui.ctx().clone();
        if save == Some(true) {
            if let Some(p) = rfd::FileDialog::new().set_title("DXFを保存するフォルダーを選ぶ").pick_folder() {
                self.export_drawings(p, &ctx);
            }
        } else if save == Some(false) {
            let name = format!("{}_図面.pdf", export::name(&self.doc.path));
            if let Some(p) = rfd::FileDialog::new().add_filter("PDF", &["pdf"]).set_file_name(name).save_file() {
                self.export_drawings(p, &ctx);
            }
        }
    }

    /// 別のスレッドで進めている書き出しが終わったら知らせる。ほかのタブを見ている間も確かめる。
    pub(super) fn finish_export(&mut self) {
        let Some(job) = self.windows.drawings.as_ref().and_then(|d| d.job.as_ref()) else { return };
        let r = match job.result.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("図面の書き出しの途中で問題が起きました")),
            Ok(r) => r,
        };
        if let Some(d) = &mut self.windows.drawings {
            d.job = None;
        }
        self.say(match r {
            Ok(p) => format!("図面を書き出しました：{}", p.display()),
            Err(e) => format!("{e:#}"),
        });
    }

    /// 左側：図面の一覧と設定。書き出すボタンが押されたら、DXF かどうかを返す。
    fn sheet_list(&mut self, ui: &mut Ui, d: &mut Drawings) -> Option<bool> {
        heading(ui, "用紙");
        row(ui, "大きさ", |ui| {
            ComboBox::from_id_salt("paper").selected_text(d.paper.name).show_ui(ui, |ui| {
                for p in PAPERS {
                    ui.selectable_value(&mut d.paper, p, p.name);
                }
            });
        });
        let name = |s: f64| if s == 0.0 { "自動".to_owned() } else { format!("1/{s}") };
        row(ui, "縮尺", |ui| {
            ComboBox::from_id_salt("scale").selected_text(name(d.scale)).show_ui(ui, |ui| {
                for s in [0.0, 30.0, 50.0, 100.0, 150.0, 200.0, 300.0, 500.0] {
                    ui.selectable_value(&mut d.scale, s, name(s));
                }
            });
        });
        heading(ui, "図面");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            for (n, v) in [("すべて選ぶ", true), ("すべて外す", false)] {
                if ui.add(act(n)).clicked() {
                    d.list.iter_mut().for_each(|s| s.1 = v);
                }
            }
        });
        // 図面の一覧。下に続く「断面を追加」と書き出しのボタンの高さ（232）を残し、残りを一覧に使う。
        let height = (ui.available_height() - 232.0).max(80.0);
        ScrollArea::vertical().max_height(height).auto_shrink(false).show(ui, |ui| {
            for (i, (s, on)) in d.list.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    ui.checkbox(on, "");
                    if item(ui, d.shown == i, &s.title(&self.doc.data), "").clicked() {
                        d.shown = i;
                    }
                });
            }
        });
        heading(ui, "断面を追加");
        row(ui, "切る位置", |ui| {
            choice(ui, &mut d.cut.0, true, "x");
            choice(ui, &mut d.cut.0, false, "y");
            ui.add(DragValue::new(&mut d.cut.1).speed(50.0).suffix(" mm"));
        });
        row(ui, "奥行き", |ui| {
            ui.spacing_mut().interact_size.x = 76.0;
            ui.add(DragValue::new(&mut d.cut.2).speed(50.0).range(100.0..=500_000.0).suffix(" mm"));
            if ui.add(act("追加")).clicked() {
                let s = Sheet::Section { along_y: d.cut.0, at: d.cut.1, depth: d.cut.2 };
                d.own.push(s);
                d.list.push((s, true));
                d.shown = d.list.len() - 1;
            }
        });
        ui.add_space(14.0);
        // 書き出しの途中なら進み具合と中止、そうでなければ書き出しのボタンを出す
        let n = d.list.iter().filter(|s| s.1).count();
        match &d.job {
            Some(j) => {
                let done = j.done.load(Ordering::Relaxed);
                ui.label(format!("{done} / {} 枚を作成中…", j.total));
                if ui.add(act("中止")).clicked() {
                    j.stop.store(true, Ordering::Relaxed);
                }
                None
            }
            None => {
                let pdf = ui.add_enabled(n > 0, main_act(format!("{n}枚をPDFに書き出す…"))).clicked();
                ui.add_space(4.0);
                let dxf = ui.add_enabled(n > 0, act(format!("{n}枚をDXFに書き出す…"))).on_hover_text("図面ごとに1つのファイルを、選んだフォルダーに作ります。長さは実寸です").clicked();
                (pdf || dxf).then_some(dxf)
            }
        }
    }

    /// 右側：選んだ図面の下見
    fn preview(&mut self, ui: &mut Ui, d: &mut Drawings) {
        let Some((sheet, _)) = d.list.get(d.shown).copied() else { return };
        let ready = self.make_page(d, sheet);
        // 縮尺や用紙を変えたり、編集したりした後は、新しい下見ができるまで前のものを見せる
        let page = d.page.as_ref().filter(|p| p.0.0 == sheet).map(|p| &p.1);
        let size = page.map_or(DVec2::new(d.paper.w, d.paper.h), |p| p.size);
        let area = ui.available_rect_before_wrap();
        let k = (area.width() / size.x as f32).min(area.height() / size.y as f32);
        let paper = Rect::from_center_size(area.center(), vec2(size.x as f32, size.y as f32) * k);
        ui.allocate_rect(area, Sense::hover());
        let p = ui.painter_at(area);
        p.rect(paper, 0.0, Color32::WHITE, Stroke::new(1.0, Color32::from_gray(190)), egui::StrokeKind::Outside);
        if let Some(page) = page {
            paint(&p, page, |q| pos2(paper.left() + q.x as f32 * k, paper.bottom() - q.y as f32 * k), k);
        }
        if !ready {
            let at = if page.is_some() { paper.center_top() + vec2(0.0, 16.0) } else { paper.center() };
            let g = p.layout_no_wrap("図面を作成しています…".into(), FontId::proportional(13.0), Color32::from_gray(90));
            let back = Rect::from_center_size(at, g.size() + vec2(16.0, 8.0));
            p.rect_filled(back, 0.0, Color32::WHITE);
            p.galley(back.min + vec2(8.0, 4.0), g, Color32::BLACK);
        }
    }

    /// 下見を今の条件に合わせる。合っていれば true。違えば別のスレッドで作り始め、できるまで false を返す。
    fn make_page(&self, d: &mut Drawings, sheet: Sheet) -> bool {
        loop {
            let key = (sheet, d.paper, d.scale, self.cache.edits, (d.shown + 1, d.list.len()));
            if d.page.as_ref().is_some_and(|p| p.0 == key) {
                return true;
            }
            let mut wait = Duration::ZERO;
            if d.making.is_none() {
                // 図面の枚数が決まってから作る。枚数も図面に書くので、先に作ると作り直しになる。
                if d.counting.is_some() {
                    return false;
                }
                let (data, model, set) = (self.doc.data.clone(), self.model.share(), self.sheet_settings(d.paper, d.scale));
                d.making = Some((key, Later::start(&self.work.ctx, move || compose(&data, &model, sheet, &set, key.4))));
                wait = SOON;
            }
            let Some((of, l)) = &d.making else { return false };
            let page = match l.get(wait) {
                Got::Yet => return false,
                Got::Done(p) => p,
                Got::Lost => Page { size: DVec2::new(d.paper.w, d.paper.h), ..Default::default() },
            };
            d.page = Some((*of, page));
            d.making = None;
        }
    }
}

/// 図面1枚を画面に描く。at は紙の位置（mm）から画面の位置へ、k は1mmが何点か。
fn paint(p: &egui::Painter, page: &Page, at: impl Fn(DVec2) -> Pos2, k: f32) {
    // 画面では1画素より細い線が消えないように、薄い色で描く
    let pen = |w: f64| {
        let w = w as f32 * k;
        let ink = (w / 0.7).clamp(0.35, 1.0);
        Stroke::new(w.max(0.7), Color32::from_gray((255.0 * (1.0 - ink)) as u8))
    };
    for prim in &page.prims {
        match prim {
            Prim::Line { a, b, width, dash: Dash::Solid } => drop(p.line_segment([at(*a), at(*b)], pen(*width))),
            Prim::Line { a, b, width, .. } => {
                p.extend(Shape::dashed_line(&[at(*a), at(*b)], pen(*width), 7.0, 2.5));
            }
            Prim::Fill { rings, gray, width } => {
                let c = Color32::from_gray((gray * 255.0) as u8);
                fill(p, rings, c, &at);
                if *width > 0.0 {
                    for r in rings {
                        outline(p, r.iter().map(|q| at(*q)).collect(), pen(*width));
                    }
                }
            }
            Prim::Circle { c, r, width } => drop(p.circle(at(*c), *r as f32 * k, Color32::WHITE, pen(*width))),
            Prim::Text { at: c, size, text, anchor, angle } => {
                let px = *size as f32 * k;
                if px < 3.0 {
                    continue;
                }
                let g = p.layout_no_wrap(text.clone(), FontId::proportional(px), Color32::from_gray(20));
                let turn = egui::emath::Rot2::from_angle(-(*angle as f32).to_radians());
                let offset = turn * vec2(g.size().x * *anchor as f32, g.size().y * 0.5);
                let mut t = egui::epaint::TextShape::new(at(*c) - offset, g, Color32::BLACK);
                t.angle = turn.angle();
                p.add(t);
            }
        }
    }
}

/// 閉じた輪郭を描く
fn outline(p: &egui::Painter, ring: Vec<Pos2>, stroke: Stroke) {
    // 1本の折れ線として描くと、鋭い角の先が長く突き出る。そのような角があれば、辺を1本ずつ描く。
    let n = ring.len();
    let sharp = (0..n).any(|i| {
        let (a, b, c) = (ring[i], ring[(i + 1) % n], ring[(i + 2) % n]);
        (b - a).normalized().dot((c - b).normalized()) < -0.8
    });
    if sharp {
        for i in 0..n {
            p.line_segment([ring[i], ring[(i + 1) % n]], stroke);
        }
    } else {
        p.add(Shape::closed_line(ring, stroke));
    }
}

/// 穴のある多角形を三角形に分けて塗る
fn fill(p: &egui::Painter, rings: &[Vec<DVec2>], color: Color32, at: &impl Fn(DVec2) -> Pos2) {
    // 面積の大きい順に見て、ほかの輪郭の内側にあるものを穴とする
    let mut order: Vec<&Vec<DVec2>> = rings.iter().collect();
    order.sort_by(|a, b| crate::roof::area(b).abs().total_cmp(&crate::roof::area(a).abs()));
    let mut parts: Vec<Vec<&Vec<DVec2>>> = vec![];
    for r in order {
        let q: Vec<[f64; 2]> = r.iter().map(|p| (*p * 1000.0).into()).collect();
        let inner = parts.iter_mut().find(|o| crate::region::inside(DVec2::from(q[0]), &o[0].iter().map(|p| (*p * 1000.0).into()).collect::<Vec<_>>()));
        match inner {
            Some(o) => o.push(r),
            None => parts.push(vec![r]),
        }
    }
    for part in parts {
        let flat: Vec<f64> = part.iter().flat_map(|r| r.iter()).flat_map(|q| [q.x, q.y]).collect();
        let mut starts = vec![];
        let mut n = part[0].len();
        for r in &part[1..] {
            starts.push(n);
            n += r.len();
        }
        let Ok(tris) = earcutr::earcut(&flat, &starts, 2) else { continue };
        let mut mesh = egui::Mesh::default();
        for r in &part {
            for q in r.iter() {
                mesh.colored_vertex(at(*q), color);
            }
        }
        mesh.indices = tris.into_iter().map(|i| i as u32).collect();
        p.add(mesh);
    }
}

// ---- Swift の画面 ----

impl App {
    /// 図面の一覧、用紙、断面の追加、書き出し
    pub(super) fn sheets_page(&mut self, p: &mut super::page::Page) {
        use super::page::{Line, Pick};
        let Some(mut d) = self.windows.drawings.take() else { return };
        d.sync(self, Duration::ZERO);
        p.title = "図面".into();
        p.heading("用紙");
        let papers: Vec<(usize, &str)> = PAPERS.iter().map(|p| p.name).enumerate().collect();
        let mut at = PAPERS.iter().position(|x| *x == d.paper).unwrap_or(0);
        if p.choose("大きさ", &mut at, &papers) {
            d.paper = PAPERS[at];
        }
        let scales = [0.0, 30.0, 50.0, 100.0, 150.0, 200.0, 300.0, 500.0].map(|s| (s, if s == 0.0 { "自動".to_owned() } else { format!("1/{s}") }));
        p.choose("縮尺", &mut d.scale, &scales);
        p.heading("書き出す図面");
        if let Some(k) = p.buttons(&["すべて選ぶ", "すべて外す"]) {
            d.list.iter_mut().for_each(|s| s.1 = k == 0);
        }
        let lines = d.list.iter().enumerate().map(|(i, (s, on))| Line { text: s.title(&self.doc.data), on: i == d.shown, check: Some(*on), ..Default::default() }).collect();
        match p.list("図面", lines) {
            Some(Pick::Line(n)) => d.shown = n,
            Some(Pick::Check(n, on)) => d.list[n].1 = on,
            None => {}
        }
        let n = d.list.iter().filter(|s| s.1).count();
        let mut save = None;
        if let Some(j) = &d.job {
            let done = j.done.load(Ordering::Relaxed);
            p.progress(&format!("{done} / {} 枚を作成中", j.total), done as f32 / j.total.max(1) as f32);
            if p.button("中止") {
                j.stop.store(true, Ordering::Relaxed);
            }
        } else {
            if p.main(&format!("{n}枚をPDFに書き出す…")) {
                save = Some(false);
            }
            p.enabled(n > 0);
            if p.button(&format!("{n}枚をDXFに書き出す…")) {
                save = Some(true);
            }
            p.help("図面ごとに1つのファイルを、選んだフォルダーに作ります。長さは実寸です");
            p.enabled(n > 0);
        }
        p.heading("断面を追加");
        p.switch("切る向き", &mut d.cut.0, &[(true, "x の位置"), (false, "y の位置")]);
        p.number("切る位置", &mut d.cut.1, "mm", -1e7..=1e7);
        p.number("奥行き", &mut d.cut.2, "mm", 100.0..=500_000.0);
        if p.button("追加") {
            let s = Sheet::Section { along_y: d.cut.0, at: d.cut.1, depth: d.cut.2 };
            d.own.push(s);
            d.list.push((s, true));
            d.shown = d.list.len() - 1;
        }
        self.windows.drawings = Some(d);
        if let Some(dxf) = save {
            self.save_sheets(dxf);
        }
    }

    /// 書き出す先を選んで始める
    fn save_sheets(&mut self, dxf: bool) {
        let to = if dxf {
            rfd::FileDialog::new().set_title("DXFを保存するフォルダーを選ぶ").pick_folder()
        } else {
            rfd::FileDialog::new().add_filter("PDF", &["pdf"]).set_file_name(format!("{}_図面.pdf", export::name(&self.doc.path))).save_file()
        };
        // 書き出しの進み具合は、画面の側から定期的に確かめる
        if let Some(p) = to {
            self.export_drawings(p, &egui::Context::default());
        }
    }
}
