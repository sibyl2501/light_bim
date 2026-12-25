//! 面積表・建具表・仕上表・層構成表の画面と、層・仕上げの編集。

use super::App;
use super::theme::{self, act, fine, heading, line_edit, muted, option, row};
use crate::doc::*;
use crate::layers::{self, Layer, SETS, thickness, u_value};
use crate::tables::{KINDS, Kind, Table, surface_resistance};
use egui::{ComboBox, Frame, Margin, Ui};

impl App {
    /// 「表」のタブ
    pub(super) fn tables(&mut self, ui: &mut Ui) {
        let frame = Frame::new().fill(ui.visuals().panel_fill).inner_margin(Margin { left: 28, right: 28, top: 14, bottom: 0 });
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            let mut kind = self.kind;
            let mut save = false;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                for (k, n) in KINDS.iter().map(|k| (Some(k.0), k.1)).chain([(None, "数量表")]) {
                    if option(ui, kind == k, n).clicked() {
                        kind = k;
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| save = ui.add(act("CSVに書き出す…")).clicked());
            });
            self.kind = kind;
            // 編集するまでは、前に求めた表をそのまま使う
            if self.cache.table.as_ref().is_none_or(|t| (t.0, t.1) != (self.cache.edits, kind)) {
                let t = match kind {
                    Some(k) => k.table(&self.doc.data, &self.model),
                    None => self.quantities().0,
                };
                self.cache.table = Some((self.cache.edits, kind, t));
            }
            if save {
                self.save_table(kind);
            }
            let Some((_, _, t)) = &self.cache.table else { return };
            ui.add_space(4.0);
            ui.label(muted(t.note));
            if t.rows.is_empty() {
                ui.add_space(16.0);
                ui.label(match kind {
                    Some(Kind::Area | Kind::Finish) => "部屋がありません。平面のタブの部屋ツール（Z）で、壁に囲まれた範囲をクリックしてください。",
                    Some(Kind::Fitting) => "建具がありません。平面のタブの開口ツール（O）で、窓やドアを入れてください。",
                    Some(Kind::Member) => "構造の部材がありません。",
                    Some(Kind::Layer) => "層のある符号がありません。壁や床を選び、右の欄の「層構成」で設定してください。",
                    None => "部材がありません。",
                });
                return;
            }
            ui.add_space(6.0);
            theme::table(ui, &t.head, &t.widths, &t.rows);
        });
    }

    pub(super) fn save_table(&mut self, kind: Option<Kind>) {
        let name = kind.map_or("数量表", Kind::title);
        let Some(p) = rfd::FileDialog::new().add_filter("CSV", &["csv"]).set_file_name(format!("{name}.csv")).save_file() else { return };
        let csv = if kind.is_none() { self.quantities().1 } else { self.cache.table.as_ref().map_or(String::new(), |t| Table::csv(&t.2)) };
        self.say(match std::fs::write(&p, csv) {
            Ok(()) => format!("書き出しました：{}", p.display()),
            Err(e) => format!("書き出せません：{e}"),
        });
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
            if ui.add(act("層に分ける")).clicked() {
                next = vec![Layer { stuff: layers::Stuff::Gypsum, t: t.section.size().0.max(1.0) }];
            }
            return (next != t.layers).then_some(next);
        }
        ui.label(muted(if wall { "上が外側（線を描いた向きの右）、下が内側" } else { "上から順" }));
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
                if ui.add_enabled(n > 0, act("↑")).on_hover_text("1つ上へ").clicked() {
                    up = Some(n);
                }
                if ui.add(act("×")).clicked() {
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
            if ui.add(act("層を追加")).clicked() {
                next.push(Layer { stuff: layers::Stuff::Gypsum, t: 12.5 });
            }
            if ui.add(act("層をなくす")).clicked() {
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
                let e = line_edit(ui, &mut v, &auto[k], 130.0);
                if e.lost_focus() {
                    ui.data_mut(|d| d.remove::<String>(key));
                    next.finish[k] = v.trim().to_owned();
                } else if e.has_focus() {
                    ui.data_mut(|d| d.insert_temp(key, v));
                }
            });
        }
        row(ui, "天井高", |ui| {
            if let Some(v) = super::theme::field(ui, ("ceiling", id), if r.ceiling > 0.0 { r.ceiling } else { high.round() }, " mm", 0.0..=100_000.0) {
                next.ceiling = v;
            }
        });
        ui.label(muted("空欄には、床・壁・天井の符号から読み取った内容が入ります"));
        if next != *r {
            self.commit("部屋の仕上げを変更", vec![(id, Some(Item::Room(next)))]);
        }
    }
}
