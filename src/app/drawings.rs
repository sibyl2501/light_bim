//! 図面の書き出し画面。図面の選択、用紙と縮尺、下見。

use super::App;
use crate::derive::Model;
use crate::doc::Data;
use crate::export;
use crate::sheet::{Dash, PAPERS, Page, Paper, Prim, Settings, Sheet, compose};
use egui::{Color32, ComboBox, DragValue, FontId, Pos2, Rect, RichText, ScrollArea, Sense, Shape, Stroke, Ui, pos2, vec2};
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
    pub fn new(data: &Data, model: &Model) -> Self {
        let mid = |along| {
            let g = crate::build::grid_positions(data, along);
            g.first().zip(g.last()).map_or(0.0, |(a, b)| ((a + b) / 2.0).round())
        };
        Drawings {
            list: export::standard(data).into_iter().chain(export::tables(data, model)).map(|s| (s, true)).collect(),
            paper: PAPERS[0],
            scale: 0.0,
            cut: (true, mid(true), 6000.0),
            shown: 0,
            page: None,
            job: None,
        }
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
        let sheets: Vec<Sheet> = d.list.iter().filter(|s| s.1).map(|s| s.0).collect();
        d.job = Some(start(self.doc.data.clone(), sheets, self.sheet_settings(d.paper, d.scale), path, ctx.clone()));
        self.windows.drawings = Some(d);
    }

    /// 書き出しの途中か
    pub fn exporting(&self) -> bool {
        self.windows.drawings.as_ref().is_some_and(|d| d.job.is_some())
    }

    pub fn sheet_page(&self) -> Option<&Page> {
        self.windows.drawings.as_ref()?.page()
    }

    pub(super) fn drawings(&mut self, ui: &mut Ui) {
        let Some(mut d) = self.windows.drawings.take() else { return };
        // 部材や階を消した後に残った図面は外す
        d.list.retain(|(s, _)| !matches!(s, Sheet::Plan(l) | Sheet::Framing(l) if !self.doc.data.levels.contains_key(l)));
        d.shown = d.shown.min(d.list.len().saturating_sub(1));
        let mut open = true;
        let mut save = None;
        let ctx = ui.ctx().clone();
        egui::Window::new("図面の書き出し").open(&mut open).default_size([1040.0, 640.0]).default_pos([140.0, 70.0]).show(&ctx, |ui| {
            egui::Panel::left("sheets").resizable(false).exact_size(250.0).show(ui, |ui| save = self.sheet_list(ui, &mut d));
            egui::CentralPanel::default().show(ui, |ui| self.preview(ui, &mut d));
        });
        if let Some(job) = &d.job {
            let r = match job.result.try_recv() {
                Err(TryRecvError::Disconnected) => Some(Err(anyhow::anyhow!("図面の書き出しの途中で問題が起きました"))),
                r => r.ok(),
            };
            if let Some(r) = r {
                self.say(match r {
                    Ok(p) => format!("図面を書き出しました：{}", p.display()),
                    Err(e) => format!("{e:#}"),
                });
                d.job = None;
            }
        }
        if !open {
            if let Some(j) = &d.job {
                j.stop.store(true, Ordering::Relaxed);
            }
            return;
        }
        self.windows.drawings = Some(d);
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

    /// 左側：図面の一覧と設定。書き出すボタンが押されたら、DXF かどうかを返す。
    fn sheet_list(&mut self, ui: &mut Ui, d: &mut Drawings) -> Option<bool> {
        ui.horizontal(|ui| {
            ui.label("用紙");
            ComboBox::from_id_salt("paper").width(60.0).selected_text(d.paper.name).show_ui(ui, |ui| {
                for p in PAPERS {
                    ui.selectable_value(&mut d.paper, p, p.name);
                }
            });
            ui.label("縮尺");
            let name = |s: f64| if s == 0.0 { "自動".to_owned() } else { format!("1/{s}") };
            ComboBox::from_id_salt("scale").width(70.0).selected_text(name(d.scale)).show_ui(ui, |ui| {
                for s in [0.0, 30.0, 50.0, 100.0, 150.0, 200.0, 300.0, 500.0] {
                    ui.selectable_value(&mut d.scale, s, name(s));
                }
            });
        });
        ui.horizontal(|ui| {
            for (n, v) in [("すべて選ぶ", true), ("すべて外す", false)] {
                if ui.small_button(n).clicked() {
                    d.list.iter_mut().for_each(|s| s.1 = v);
                }
            }
        });
        let height = (ui.available_height() - 175.0).max(80.0);
        ScrollArea::vertical().max_height(height).auto_shrink(false).show(ui, |ui| {
            for (i, (s, on)) in d.list.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.checkbox(on, "");
                    if ui.selectable_label(d.shown == i, s.title(&self.doc.data)).clicked() {
                        d.shown = i;
                    }
                });
            }
        });
        ui.separator();
        ui.label(RichText::new("断面を追加").strong());
        ui.horizontal(|ui| {
            ui.selectable_value(&mut d.cut.0, true, "x =");
            ui.selectable_value(&mut d.cut.0, false, "y =");
            ui.add(DragValue::new(&mut d.cut.1).speed(50.0).suffix(" mm"));
        });
        ui.horizontal(|ui| {
            ui.label("奥行き");
            ui.add(DragValue::new(&mut d.cut.2).speed(50.0).range(100.0..=500_000.0).suffix(" mm"));
            if ui.button("追加").clicked() {
                d.list.push((Sheet::Section { along_y: d.cut.0, at: d.cut.1, depth: d.cut.2 }, true));
                d.shown = d.list.len() - 1;
            }
        });
        ui.separator();
        let n = d.list.iter().filter(|s| s.1).count();
        match &d.job {
            Some(j) => {
                let done = j.done.load(Ordering::Relaxed);
                ui.label(format!("{done} / {} 枚を作成中…", j.total));
                if ui.button("中止").clicked() {
                    j.stop.store(true, Ordering::Relaxed);
                }
                None
            }
            None => {
                let pdf = ui.add_enabled(n > 0, egui::Button::new(format!("{n} 枚をPDFに書き出す…"))).clicked();
                let dxf = ui.add_enabled(n > 0, egui::Button::new(format!("{n} 枚をDXFに書き出す…"))).on_hover_text("図面ごとに1つのファイルを、選んだフォルダーに作ります。長さは実寸です").clicked();
                (pdf || dxf).then_some(dxf)
            }
        }
    }

    /// 右側：選んだ図面の下見
    fn preview(&mut self, ui: &mut Ui, d: &mut Drawings) {
        let Some((sheet, _)) = d.list.get(d.shown).copied() else { return };
        let version = self.edits as u32;
        let same = d.page.as_ref().is_some_and(|p| (p.0, p.1, p.2, p.3) == (sheet, d.paper, d.scale, version));
        if !same {
            let page = compose(&self.doc.data, &self.model, sheet, &self.sheet_settings(d.paper, d.scale), (d.shown + 1, d.list.len()));
            d.page = Some((sheet, d.paper, d.scale, version, page));
        }
        let Some(page) = d.page() else { return };
        let area = ui.available_rect_before_wrap().shrink(6.0);
        let k = (area.width() / page.size.x as f32).min(area.height() / page.size.y as f32);
        let paper = Rect::from_center_size(area.center(), vec2(page.size.x as f32, page.size.y as f32) * k);
        ui.allocate_rect(area, Sense::hover());
        let p = ui.painter_at(area);
        p.rect_filled(paper.translate(vec2(2.0, 2.0)), 0.0, Color32::from_gray(200));
        p.rect_filled(paper, 0.0, Color32::WHITE);
        paint(&p, page, |q| pos2(paper.left() + q.x as f32 * k, paper.bottom() - q.y as f32 * k), k);
    }
}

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
        let inner = parts.iter_mut().find(|o| crate::derive::inside(DVec2::from(q[0]), &o[0].iter().map(|p| (*p * 1000.0).into()).collect::<Vec<_>>()));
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
