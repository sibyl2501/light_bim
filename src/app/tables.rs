//! 面積表・建具表・仕上表・層構成表の画面と、層・仕上げの編集。

use super::App;
use super::panels::{fine, heading, row};
use crate::doc::*;
use crate::layers::{self, Layer, SETS, thickness, u_value};
use crate::tables::{KINDS, Kind, surface_resistance};
use egui::{Color32, ComboBox, RichText, ScrollArea, Ui, vec2};

const MUTED: Color32 = Color32::from_gray(110);

impl App {
    pub(super) fn tables(&mut self, ctx: &egui::Context) {
        let Some(mut kind) = self.windows.tables else { return };
        let mut open = true;
        egui::Window::new("表").open(&mut open).default_size([720.0, 460.0]).default_pos([260.0, 100.0]).show(ctx, |ui| {
            ui.horizontal(|ui| {
                for (k, n) in KINDS {
                    ui.selectable_value(&mut kind, k, n);
                }
            });
            // 編集するまでは、前に求めた表をそのまま使う
            if self.table.as_ref().is_none_or(|t| (t.0, t.1) != (self.edits, kind)) {
                self.table = Some((self.edits, kind, kind.table(&self.doc.data, &self.model)));
            }
            let Some((_, _, t)) = &self.table else { return };
            ui.horizontal(|ui| {
                if ui.button("CSVに書き出す…").clicked() {
                    if let Some(p) = rfd::FileDialog::new().add_filter("CSV", &["csv"]).set_file_name(format!("{}.csv", kind.title())).save_file() {
                        let text = match std::fs::write(&p, t.csv()) {
                            Ok(()) => format!("書き出しました：{}", p.display()),
                            Err(e) => format!("書き出せません：{e}"),
                        };
                        self.message = Some((text, std::time::Instant::now()));
                    }
                }
                ui.label(RichText::new("図面の書き出しでも、同じ表を選べます").small().color(MUTED));
            });
            ui.label(RichText::new(t.note).small().color(MUTED));
            if t.rows.is_empty() {
                ui.label(match kind {
                    Kind::Area | Kind::Finish => "部屋がありません。部屋ツール（Z）で、壁に囲まれた範囲をクリックしてください。",
                    Kind::Fitting => "建具がありません。開口ツール（O）で、窓やドアを入れてください。",
                    Kind::Layer => "層のある符号がありません。壁や床を選び、右の欄の「層構成」で設定してください。",
                });
            }
            ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                egui::Grid::new(("table", kind.title())).striped(true).spacing(vec2(16.0, 4.0)).show(ui, |ui| {
                    for h in &t.head {
                        ui.label(RichText::new(*h).strong());
                    }
                    ui.end_row();
                    for r in &t.rows {
                        for c in r {
                            ui.label(c);
                        }
                        ui.end_row();
                    }
                });
            });
        });
        self.windows.tables = open.then_some(kind);
    }

    /// 符号の層構成。変えたら、新しい層の並びを返す。
    pub(super) fn layer_editor(&mut self, ui: &mut Ui, id: Id, t: &Type) -> Option<Vec<Layer>> {
        let wall = t.role == Role::Wall;
        heading(ui, "層構成");
        let mut next = t.layers.clone();
        ComboBox::from_id_salt(("set", id)).selected_text("例から選ぶ").width(200.0).show_ui(ui, |ui| {
            for (n, s) in SETS.iter().enumerate() {
                if ui.selectable_label(false, format!("{}　厚{}", s.0, thickness(&layers::set(n)))).clicked() {
                    next = layers::set(n);
                }
            }
        });
        if next.is_empty() {
            if ui.button("層に分ける").clicked() {
                next = vec![Layer { stuff: layers::Stuff::Gypsum, t: t.section.size().0.max(1.0) }];
            }
            return (next != t.layers).then_some(next);
        }
        ui.label(RichText::new(if wall { "上が外側（線を描いた向きの右）、下が内側" } else { "上から順" }).small().color(MUTED));
        let (mut remove, mut up) = (None, None);
        for (n, l) in next.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ComboBox::from_id_salt(("layer", n, id)).selected_text(l.stuff.info().name).width(128.0).show_ui(ui, |ui| {
                    for i in &layers::ALL {
                        if ui.selectable_label(l.stuff == i.stuff, i.name).clicked() && l.stuff != i.stuff {
                            *l = Layer { stuff: i.stuff, t: i.t };
                        }
                    }
                });
                if let Some(v) = fine(ui, ("layer t", n, id), l.t, "", 0.1..=2000.0) {
                    l.t = v;
                }
                if ui.add_enabled(n > 0, egui::Button::new("↑").small()).on_hover_text("1つ上へ").clicked() {
                    up = Some(n);
                }
                if ui.small_button("×").clicked() {
                    remove = Some(n);
                }
            });
        }
        if let Some(n) = up {
            next.swap(n, n - 1);
        }
        if let Some(n) = remove {
            next.remove(n);
        }
        ui.horizontal(|ui| {
            if ui.button("層を追加").clicked() {
                next.push(Layer { stuff: layers::Stuff::Gypsum, t: 12.5 });
            }
            if ui.button("層をなくす").clicked() {
                next.clear();
            }
        });
        let mut text = format!("合計 {} mm", thickness(&next));
        if let (Some(r), false) = (surface_resistance(t.role), next.is_empty()) {
            text += &format!("　熱貫流率 {:.2} W/(m²·K)", u_value(&next, r));
        }
        ui.label(text).on_hover_text("外気に面する場合の、層だけの値です。柱や下地を伝わる熱は含みません");
        (next != t.layers).then_some(next)
    }

    /// 部屋1つの名前と仕上げ
    pub(super) fn room_editor(&mut self, ui: &mut Ui, id: Id, r: &Room) {
        let (auto, high) = crate::tables::detected(&self.doc.data, r);
        let mut next = r.clone();
        for (k, l) in ["床", "幅木", "壁", "天井"].iter().enumerate() {
            row(ui, l, |ui| {
                let key = ui.scope_id().with(("finish", k, id));
                let mut v = ui.data(|d| d.get_temp::<String>(key)).unwrap_or_else(|| r.finish[k].clone());
                let e = ui.add(egui::TextEdit::singleline(&mut v).hint_text(&auto[k]).desired_width(130.0));
                if e.lost_focus() {
                    ui.data_mut(|d| d.remove::<String>(key));
                    next.finish[k] = v.trim().to_owned();
                } else if e.has_focus() {
                    ui.data_mut(|d| d.insert_temp(key, v));
                }
            });
        }
        row(ui, "天井高", |ui| {
            if let Some(v) = super::panels::field(ui, ("ceiling", id), if r.ceiling > 0.0 { r.ceiling } else { high.round() }, " mm", 0.0..=100_000.0) {
                next.ceiling = v;
            }
        });
        ui.label(RichText::new("空欄には、床・壁・天井の符号から読み取った内容が入ります").small().color(MUTED));
        if next != *r {
            self.commit("部屋の仕上げを変更", vec![(id, Some(Item::Room(next)))]);
        }
    }
}
