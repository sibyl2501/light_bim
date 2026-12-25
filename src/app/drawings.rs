//! 「図面」のタブ。図面の選択、用紙と縮尺、下見、書き出し。

use super::App;
use super::theme::{CANVAS, act, choice, heading, item, main_act, row};
use crate::derive::Model;
use crate::doc::Data;
use crate::export;
use crate::sheet::{Dash, PAPERS, Page, Paper, Prim, Settings, Sheet, compose};
use egui::{Color32, ComboBox, DragValue, FontId, Frame, Margin, Pos2, Rect, ScrollArea, Sense, Shape, Stroke, Ui, pos2, vec2};
use glam::DVec2;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// 裏で進めている書き出し
struct Job {
    done: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    total: usize,
    result: Receiver<anyhow::Result<PathBuf>>,
}

pub struct Drawings {
    list: Vec<(Sheet, bool)>,
    /// 一覧を作ったときの編集の回数
    made: Option<u64>,
    /// 自分で追加した断面
    own: Vec<Sheet>,
    paper: Paper,
    scale: f64,
    /// 追加する断面の (x で切るか, 位置, 奥行き)
    cut: (bool, f64, f64),
    /// 下見している図面と、その条件・結果
    shown: usize,
    page: Option<(Sheet, Paper, f64, u32, Page)>,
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
            shown: 0,
            page: None,
            job: None,
        }
    }

    /// 建物の今の内容に合わせて、図面の一覧を作り直す。外した図面は外したままにする。
    fn sync(&mut self, data: &Data, model: &Model, edits: u64) {
        if self.made == Some(edits) {
            return;
        }
        if self.made.is_none() {
            let g = crate::build::grid_positions(data, true);
            self.cut.1 = g.first().zip(g.last()).map_or(0.0, |(a, b)| ((a + b) / 2.0).round());
        }
        self.made = Some(edits);
        let shown = self.list.get(self.shown).map(|s| s.0);
        let old = std::mem::take(&mut self.list);
        let sheets = export::standard(data).into_iter().chain(export::tables(data, model)).chain(self.own.iter().copied());
        self.list = sheets.map(|s| (s, old.iter().find(|o| o.0 == s).is_none_or(|o| o.1))).collect();
        self.shown = self.list.iter().position(|s| Some(s.0) == shown).unwrap_or(0);
    }

    /// 見ていない間、下見の図形を手放す
    pub fn rest(&mut self) {
        self.page = None;
    }

    pub fn page(&self) -> Option<&Page> {
        self.page.as_ref().map(|p| &p.4)
    }
}

/// 計算に必要なデータの写しを作り、別のスレッドで書き出す。その間も編集を続けられる。
fn start(data: Data, sheets: Vec<Sheet>, set: Settings, path: PathBuf, ctx: egui::Context) -> Job {
    let (done, stop) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(false)));
    let (tx, result) = channel();
    let job = Job { done: done.clone(), stop: stop.clone(), total: sheets.len(), result };
    std::thread::spawn(move || {
        let mut model = Model::default();
        model.rebuild(&data, &mut Default::default());
        let pages = export::pages(&data, &model, &sheets, &set, |n| {
            done.store(n, Ordering::Relaxed);
            ctx.request_repaint();
            !stop.load(Ordering::Relaxed)
        });
        let r = if stop.load(Ordering::Relaxed) {
            Err(anyhow::anyhow!("図面の書き出しを中止しました"))
        } else if path.extension().is_some_and(|e| e == "pdf") {
            export::write_pdf(&path, &pages).map(|()| path)
        } else {
            // PDF でなければ、フォルダーに図面ごとの DXF を書く
            export::write_dxf(&path, &set.building, &pages).map(|()| path)
        };
        let _ = tx.send(r);
        ctx.request_repaint();
    });
    job
}

impl App {
    fn sheet_settings(&self, paper: Paper, scale: f64) -> Settings {
        Settings { building: export::name(&self.doc.path), date: export::today(), paper, scale }
    }

    /// 図面の書き出しを始める。path が .pdf なら1つのPDF、フォルダーなら図面ごとのDXF。
    pub fn export_drawings(&mut self, path: PathBuf, ctx: &egui::Context) {
        let Some(mut d) = self.windows.drawings.take() else { return };
        d.sync(&self.doc.data, &self.model, self.cache.edits);
        let sheets: Vec<Sheet> = d.list.iter().filter(|s| s.1).map(|s| s.0).collect();
        d.job = Some(start(self.doc.data.clone(), sheets, self.sheet_settings(d.paper, d.scale), path, ctx.clone()));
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
        d.sync(&self.doc.data, &self.model, self.cache.edits);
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
        d.sync(&self.doc.data, &self.model, self.cache.edits);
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

    /// 裏で進めている書き出しが終わったら知らせる。ほかのタブを見ている間も確かめる。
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
        let version = self.cache.edits as u32;
        let same = d.page.as_ref().is_some_and(|p| (p.0, p.1, p.2, p.3) == (sheet, d.paper, d.scale, version));
        if !same {
            let page = compose(&self.doc.data, &self.model, sheet, &self.sheet_settings(d.paper, d.scale), (d.shown + 1, d.list.len()));
            d.page = Some((sheet, d.paper, d.scale, version, page));
        }
        let Some(page) = d.page() else { return };
        let area = ui.available_rect_before_wrap();
        let k = (area.width() / page.size.x as f32).min(area.height() / page.size.y as f32);
        let paper = Rect::from_center_size(area.center(), vec2(page.size.x as f32, page.size.y as f32) * k);
        ui.allocate_rect(area, Sense::hover());
        let p = ui.painter_at(area);
        p.rect(paper, 0.0, Color32::WHITE, Stroke::new(1.0, Color32::from_gray(190)), egui::StrokeKind::Outside);
        paint(&p, page, |q| pos2(paper.left() + q.x as f32 * k, paper.bottom() - q.y as f32 * k), k);
    }
}

/// 図面1枚を画面に描く。at は紙の位置（mm）から画面の位置へ、k は1mmが何点か。
fn paint(p: &egui::Painter, page: &Page, at: impl Fn(DVec2) -> Pos2, k: f32) {
    // 画面では1画素より細い線が消えないよう、薄い色で描く
    let pen = |w: f64| {
        let w = w as f32 * k;
        let ink = (w / 0.7).clamp(0.35, 1.0);
        Stroke::new(w.max(0.7), Color32::from_gray((255.0 * (1.0 - ink)) as u8))
    };
    for prim in &page.prims {
        match prim {
            Prim::Line { a, b, width, dash: Dash::Solid } => drop(p.line_segment([at(*a), at(*b)], pen(*width))),
            Prim::Line { a, b, width, .. } => drop(p.extend(Shape::dashed_line(&[at(*a), at(*b)], pen(*width), 7.0, 2.5))),
            Prim::Fill { rings, gray, width } => {
                let c = Color32::from_gray((gray * 255.0) as u8);
                fill(p, rings, c, &at);
                if *width > 0.0 {
                    for r in rings {
                        p.add(Shape::closed_line(r.iter().map(|q| at(*q)).collect(), pen(*width)));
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
        d.sync(&self.doc.data, &self.model, self.cache.edits);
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
        // 書き出しの進み具合は、画面の側が見に来る
        if let Some(p) = to {
            self.export_drawings(p, &egui::Context::default());
        }
    }
}
