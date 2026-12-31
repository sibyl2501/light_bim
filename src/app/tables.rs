//! 面積表・建具表・仕上表・層構成表の画面と、層・仕上げの編集。

use super::App;
use super::later::{Got, Later, SOON};
use super::theme::{self, act, fine, heading, line_edit, muted, option, row};
use crate::derive::Model;
use crate::doc::*;
use crate::layers::{self, Layer, SETS, thickness, u_value};
use crate::tables::{KINDS, Kind, STEEL, Table, surface_resistance};
use crate::text::number;
use egui::{ComboBox, Frame, Margin, Ui};
use std::collections::BTreeMap;
use std::time::Duration;

/// 表の条件：編集の回数と、表の種類（None は数量表）
pub type Key = (u64, Option<Kind>);
/// 画面に出す表と、CSV の内容
pub type Made = (Table, String);

/// 表を計算している間に出す文
pub(super) const COUNTING: &str = "表を計算しています…";

/// 表と CSV の内容を作る。時間がかかるので、別のスレッドで呼ぶ。
fn make(data: &Data, model: &Model, kind: Option<Kind>) -> Made {
    match kind {
        Some(k) => {
            let t = k.table(data, model);
            let csv = t.csv();
            (t, csv)
        }
        None => quantities(data, model),
    }
}

/// 符号ごとの数量。画面に出す表と、CSV の内容を返す。
fn quantities(data: &Data, model: &Model) -> (Table, String) {
    let mut rows: BTreeMap<(Material, Role, String), (usize, f64, crate::joint::Net, String)> = BTreeMap::new();
    let over = crate::carve::overlaps(data, model, None);
    for (id, e) in &data.elements {
        let (Some(t), Some(net)) = (data.types.get(&e.ty), model.net.get(id)) else { continue };
        let r = rows.entry((t.material, t.role, t.name.clone())).or_insert((0, 0.0, Default::default(), t.section.label()));
        r.0 += 1;
        r.1 += net.length;
        r.2.volume += net.volume - over.volume.get(id).copied().unwrap_or(0.0);
        r.2.area += net.area;
    }
    let mut csv = String::from("\u{feff}材料,役割,符号,断面,個数,長さm,面積m2,体積m3,重量t\n");
    let mut out = vec![];
    for ((m, r, n), (c, l, net, s)) in &rows {
        let (v, a) = (net.volume, net.area);
        let steel = *m == Material::Steel;
        let w = if steel { format!("{:.3}", v * STEEL) } else { String::new() };
        csv += &format!("{},{},{},{s},{c},{l:.3},{a:.3},{v:.4},{w}\n", m.label(), r.label(), n.replace(',', " "));
        let some = |v: f64, d: usize| if v > 0.0 { format!("{v:.d$}") } else { "-".into() };
        out.push(vec![m.label().into(), r.label().into(), n.clone(), s.clone(), number(*c as f64), some(*l, 1), some(a, 1), format!("{v:.2}"), if steel { format!("{:.1}", v * STEEL) } else { "-".into() }]);
    }
    let table = Table {
        head: vec!["材料", "役割", "符号", "断面", "個数", "長さ m", "面積 m²", "体積 m³", "鉄骨 t"],
        widths: vec![1.3, 1.1, 1.9, 2.3, 0.8, 1.0, 1.0, 1.0, 0.8],
        rows: out,
        note: if over.failed == 0 {
            "仕口で切り詰めた後の値です。RCの柱・梁・基礎と床が重なる部分は、床の体積から差し引いています。面積には含みます。"
        } else {
            "仕口で切り詰めた後の値です。RCの柱・梁・基礎と床が重なる部分は、床の体積から差し引いていますが、計算できずに残した床があります。"
        },
    };
    (table, csv)
}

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
            if save {
                self.save_table(kind);
            }
            let Some((t, _)) = self.table(Duration::ZERO) else {
                ui.add_space(16.0);
                ui.label(COUNTING);
                return;
            };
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

    /// 今選んでいる表。編集するまでは、前に求めたものを使う。なければ別のスレッドで求め、wait の間に終わらなければ None を返す。
    pub(super) fn table(&mut self, wait: Duration) -> Option<&Made> {
        let key = (self.cache.edits, self.kind);
        while self.cache.table.as_ref().is_none_or(|t| t.0 != key) {
            let mut wait = wait;
            // 別の表を求めている途中なら、それが終わってから始める
            let (of, l) = self.work.table.get_or_insert_with(|| {
                let (data, model) = (self.doc.data.clone(), self.model.share());
                wait = wait.max(SOON);
                (key, Later::start(&self.work.ctx, move || make(&data, &model, key.1)))
            });
            let of = *of;
            let made = match l.get(wait) {
                Got::Yet => return None,
                Got::Done(t) => t,
                Got::Lost => (Table { head: vec![], widths: vec![], rows: vec![], note: "表を作る途中で問題が起きました" }, String::new()),
            };
            self.work.table = None;
            self.cache.table = Some((of, made));
        }
        self.cache.table.as_ref().map(|t| &t.1)
    }

    /// 表を、保存する場所を尋ねてから CSV に書き出す
    pub(super) fn save_table(&mut self, kind: Option<Kind>) {
        let name = kind.map_or("数量表", Kind::title);
        let Some(p) = rfd::FileDialog::new().add_filter("CSV", &["csv"]).set_file_name(format!("{name}.csv")).save_file() else { return };
        self.kind = kind;
        // 計算の途中なら、終わるまで待つ
        let Some((_, csv)) = self.table(Duration::MAX) else { return };
        let csv = csv.clone();
        self.say(match std::fs::write(&p, csv) {
            Ok(()) => format!("書き出しました：{}", p.display()),
            Err(e) => format!("書き出せません：{e}"),
        });
    }

    /// 符号の層構成。変えたら、新しい層の並びを返す。
    pub(super) fn layer_editor(&mut self, ui: &mut Ui, id: Id, t: &Type) -> Option<Vec<Layer>> {
        let wall = t.role == Role::Wall;
        heading(ui, "層構成");
        // 層の並びの写しを変え、最後に元と比べる。変わっていれば、呼び出し元が建物のデータに反映する。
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
        // 並びをたどっている間は順番を変えられないので、押されたボタンを記録し、後で入れ替えと削除を行う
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
