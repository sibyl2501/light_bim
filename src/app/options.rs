//! egui の画面の右の欄のうち、道具の設定。Swift の画面の項目は pages.rs が並べる。

use super::{Action, App, Layout, Options, Shape, Tool};
use super::editor::{RAILS, fitting_rows};
use super::gestures::Hand;
use super::theme::{self, INK, MUTED, RED, act, choice, heading, item, line_edit, muted, option, row, strong, text_field};
use crate::build::{RoofKind, StairShape};
use crate::doc::*;
use crate::parts::GROUPS as PARTS;
use crate::text::number;
use egui::{DragValue, RichText, Ui};

pub(super) const ARC_HINT: &str = "円弧の通過点をクリック、または矢高を入力して Enter";
pub(super) const ROOFS: [(RoofKind, &str); 4] = [(RoofKind::Gable, "切妻"), (RoofKind::Shed, "片流れ"), (RoofKind::Hip, "寄棟"), (RoofKind::Vault, "ヴォールト")];
/// よく使う建具：名前、種類、（幅、高さ、下端の高さ）
pub(super) const FITTINGS: [(&str, Fill, (f64, f64, f64)); 15] = [
    ("腰窓", Fill::Sliding, (1650.0, 1100.0, 900.0)),
    ("掃き出し窓", Fill::Sliding, (1650.0, 2100.0, 0.0)),
    ("開き窓", Fill::Casement, (600.0, 900.0, 1100.0)),
    ("FIX窓", Fill::Window, (1600.0, 1200.0, 900.0)),
    ("片開きドア", Fill::Door, (800.0, 2000.0, 0.0)),
    ("玄関ドア", Fill::Door, (950.0, 2300.0, 0.0)),
    ("両開きドア", Fill::DoubleDoor, (1600.0, 2100.0, 0.0)),
    ("引き戸", Fill::SlideDoor, (800.0, 2000.0, 0.0)),
    ("ガラスドア", Fill::GlassDoor, (900.0, 2100.0, 0.0)),
    ("シャッター", Fill::Shutter, (2700.0, 2400.0, 0.0)),
    ("すべり出し窓", Fill::Awning, (800.0, 700.0, 1300.0)),
    ("上げ下げ窓", Fill::Hung, (700.0, 1300.0, 800.0)),
    ("折れ戸", Fill::Folding, (3000.0, 2200.0, 0.0)),
    ("ガラリ", Fill::Louver, (600.0, 600.0, 1700.0)),
    ("開口だけ", Fill::Open, (900.0, 2100.0, 0.0)),
];

impl App {
    /// 今の設定での、点ごとの案内
    pub(super) fn hints(&self) -> &'static [&'static str] {
        match self.tool {
            Tool::Room if self.opt.room_auto => &["部屋にする範囲の内側をクリック（壁の芯で測ります）"],
            Tool::Trim if self.opt.corner => &["1本目の、残す側をクリック", "2本目の、残す側をクリック"],
            Tool::Turn if self.opt.turn_points => &["回転の中心をクリック", "回す前の向きの点をクリック", "回した後の向きの点をクリック"],
            Tool::Underlay if self.under.moving => &["下図の上の点をクリック", "その点を動かす先をクリック"],
            Tool::Select if self.control.hand == Hand::Trackpad => match self.layout {
                Layout::Space => &["クリックで選択。2本指で回転、3本指で平行移動、ピンチで拡大（Shift＋3本指で範囲選択）"],
                _ => &["クリックで選択。選んだ部材は3本指で移動（Option で複写）、それ以外の所からは範囲選択。2本指で画面移動"],
            },
            t => t.info().4,
        }
    }

    /// ツールの設定と、置く部材の符号
    pub(super) fn tool_panel(&mut self, ui: &mut Ui) {
        let info = self.tool.info();
        title(ui, info.1, info.2.name());
        let arc = self.arc_ends().is_some();
        let hints = self.hints();
        for (i, h) in hints.iter().enumerate() {
            let now = !arc && i == (self.input.points.len() + self.input.picked.is_some() as usize).min(hints.len() - 1);
            let text = if hints.len() > 1 { format!("{}　{h}", i + 1) } else { h.to_string() };
            ui.label(RichText::new(text).color(if now { INK } else { MUTED }));
        }
        if self.opt.arc && matches!(self.tool, Tool::Beam | Tool::Wall | Tool::Curtain | Tool::Slab | Tool::Railing | Tool::Line) {
            ui.label(RichText::new(ARC_HINT).color(if arc { INK } else { MUTED }));
        }
        ui.add_space(4.0);
        let o = &mut self.opt;
        match self.tool {
            Tool::Beam => {
                ui.checkbox(&mut o.upper, "上の階の高さに架ける");
                ui.checkbox(&mut o.arc, "平面で円弧にする");
                amount(ui, "上への反り", &mut o.rise, " mm", -20_000.0..=20_000.0);
            }
            Tool::Slant => amount(ui, "上への反り", &mut o.rise, " mm", -20_000.0..=20_000.0),
            Tool::Wall | Tool::Curtain => line_wall_options(ui, self.tool, o),
            Tool::Room => {
                ui.radio_value(&mut o.room_auto, true, "壁に囲まれた範囲をクリック");
                ui.radio_value(&mut o.room_auto, false, "輪郭を描く");
                if o.room_auto {
                    ui.label(RichText::new("壁を動かすと、部屋の範囲と面積も変わります").small().color(MUTED));
                } else {
                    outline(ui, &mut o.shape, &mut o.arc);
                }
            }
            Tool::Trim => {
                ui.radio_value(&mut o.corner, false, "境界の線まで延ばす・切る");
                ui.radio_value(&mut o.corner, true, "2本を角にそろえる");
                ui.label(RichText::new("どちらも、残したい側をクリックします。境界は Esc で選び直せます。").small().color(MUTED));
            }
            Tool::Parallel => {
                amount(ui, "間隔", &mut o.distance, " mm", 1.0..=100_000.0);
                ui.label(RichText::new("芯どうしの間隔です。部材の左右どちらを指すかで、写す側が決まります。").small().color(MUTED));
            }
            Tool::Slab | Tool::Void => {
                outline(ui, &mut o.shape, &mut o.arc);
                if self.tool == Tool::Void {
                    ui.checkbox(&mut o.skylight, "屋根にあけて、天窓を入れる");
                }
                if self.tool == Tool::Slab {
                    amount(ui, "高さのずれ", &mut o.slab_dz, " mm", -20_000.0..=20_000.0);
                }
            }
            Tool::Footing => amount(ui, "せい・杭の長さ", &mut o.depth, " mm", 100.0..=80_000.0),
            Tool::Stair => stair_options(ui, o),
            Tool::Railing => {
                ui.checkbox(&mut o.arc, "円弧にする");
                ui.horizontal(|ui| {
                    for (v, n) in RAILS {
                        choice(ui, &mut o.rail_style, v, n);
                    }
                });
            }
            Tool::Line => {
                ui.checkbox(&mut o.arc, "円弧にする");
                ui.horizontal(|ui| {
                    for (v, n) in super::lines::DASHES {
                        choice(ui, &mut o.line.0, v, n);
                    }
                });
                amount(ui, "太さ", &mut o.line.1, " mm", 0.05..=2.0);
            }
            Tool::Object => {
                amount(ui, "向き", &mut o.angle, "°", -360.0..=360.0);
                amount(ui, "床からの高さ", &mut o.lift, " mm", -5000.0..=20_000.0);
                ui.checkbox(&mut o.mirror, "左右を反転");
                ui.checkbox(&mut o.hug, "壁の近くでは、背面を壁に付ける");
            }
            Tool::Opening => opening_options(ui, o),
            Tool::Spread => {
                amount(ui, "間隔", &mut o.pitch, " mm", 50.0..=20_000.0);
                ui.checkbox(&mut o.ends, "両端にも置く");
            }
            Tool::Roof => roof_options(ui, o),
            Tool::Copy => copy_options(ui, o),
            Tool::Turn => {
                if turn_options(ui, o) {
                    return self.turn_here();
                }
            }
            Tool::Mirror => drop(ui.checkbox(&mut o.keep, "元を残して複写する")),
            _ => {}
        }
        if !matches!(self.tool, Tool::Select | Tool::Opening | Tool::Trim | Tool::Parallel) {
            amount(ui, "刻み", &mut o.step, " mm", 1.0..=10_000.0);
            ui.label(RichText::new("Shift：向きを固定　Alt：スナップなし").small().color(MUTED));
        }
        let picks = !matches!(self.tool, Tool::Select | Tool::Opening | Tool::Roof | Tool::Move | Tool::Copy | Tool::Turn | Tool::Mirror | Tool::Dim | Tool::Room | Tool::Void | Tool::Trim | Tool::Parallel | Tool::Split | Tool::Underlay | Tool::Line);
        if picks {
            heading(ui, "符号");
            let current = self.current_type(self.tool);
            let mut list: Vec<(Id, Type)> = self.doc.data.types.iter().filter(|t| self.tool.fits(t.1)).map(|(i, t)| (*i, t.clone())).collect();
            if self.tool == Tool::Object {
                self.part_list(ui, &list, current);
                list.clear();
            }
            list.sort_by_key(|t| t.1.material);
            let mut last = None;
            for (id, t) in list {
                if last != Some(t.material) {
                    ui.add_space(3.0);
                    ui.label(muted(t.material.label()));
                    last = Some(t.material);
                }
                if item(ui, current == Some(id), &t.name, &t.section.label()).clicked() {
                    self.set_type(self.tool, id);
                    self.input.points.clear();
                }
            }
            if let Some(id) = self.current_type(self.tool) {
                self.type_editor(ui, id, false);
            }
        } else if self.tool == Tool::Underlay {
            self.underlay_panel(ui);
        } else if self.tool == Tool::Room {
            self.room_list(ui);
        } else if self.tool == Tool::Dim {
            self.dimension_list(ui);
        } else if self.tool == Tool::Select {
            ui.label(RichText::new("部材を選ぶと、ここで断面や位置を編集できます。ダブルクリックで同じ符号をまとめて選べます。").color(MUTED));
        }
    }

    /// 部品の一覧。分類ごとにまとめ、言葉で絞り込める。
    fn part_list(&mut self, ui: &mut Ui, list: &[(Id, Type)], current: Option<Id>) {
        let w = ui.available_width() - 4.0;
        line_edit(ui, &mut self.filter, "名前で絞り込む", w);
        let words = self.filter.trim().to_owned();
        if crate::build::later_parts().any(|p| list.iter().all(|(_, t)| t.part != Some(p.part))) {
            ui.label(muted("次の部品を加えると、前のバージョンの LightBIM では開けない建物になります。"));
            if ui.add(act("道路、橋、店舗などの部品を追加")).clicked() {
                let items = crate::build::missing_parts(&self.doc.data).into_iter()
                    .map(|t| (self.doc.new_id(), Some(Item::Type(t)))).collect();
                self.commit("道路、橋、店舗などの部品を追加", items);
            }
        }
        let models: Vec<_> = list.iter().filter(|(_, t)| t.model.is_some() && (words.is_empty() || t.name.contains(&words))).collect();
        egui::CollapsingHeader::new("取り込んだ3Dモデル").default_open(true).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (id, t) in models {
                    if option(ui, current == Some(*id), &t.name).on_hover_text(t.section.label()).clicked() {
                        self.set_type(Tool::Object, *id);
                    }
                }
            });
            if ui.add(act("glTF を読み込む…")).clicked() {
                self.run(Action::LoadModel);
            }
        });
        for (g, group) in PARTS.iter().enumerate() {
            let items: Vec<_> = list
                .iter()
                .filter(|(_, t)| t.part.is_some_and(|p| p.info().group == g) && (words.is_empty() || t.name.contains(&words)))
                .collect();
            if items.is_empty() {
                continue;
            }
            egui::CollapsingHeader::new(*group).default_open(true).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (id, t) in items {
                        if option(ui, current == Some(*id), &t.name).on_hover_text(t.section.label()).clicked() {
                            self.set_type(Tool::Object, *id);
                        }
                    }
                });
            });
        }
    }

    /// 作業中の階の部屋
    fn room_list(&mut self, ui: &mut Ui) {
        let list: Vec<(Id, Room)> = self.doc.data.rooms.iter().filter(|r| r.1.level == self.level).map(|(i, r)| (*i, r.clone())).collect();
        let total: f64 = list.iter().map(|r| r.1.area()).sum();
        heading(ui, &format!("この階の部屋　{}室　{total:.2} m²", list.len()));
        ui.horizontal(|ui| {
            if ui.add(act("まとめて作る")).on_hover_text("壁に囲まれていて、まだ部屋のない範囲すべてに作ります").clicked() {
                self.run(Action::AutoRooms);
            }
            if ui.add(act("面積表・仕上表…")).clicked() {
                self.run(Action::Tables);
            }
        });
        for (id, r) in list {
            ui.horizontal(|ui| {
                if let Some(name) = text_field(ui, ("room", id), &r.name) {
                    self.commit("部屋の名前を変更", vec![(id, Some(Item::Room(Room { name, ..r.clone() })))]);
                }
                ui.label(format!("{:.2} m²", r.area()));
                if r.note != crate::region::CLOSED {
                    let (t, h) = if r.note == crate::region::OPEN { ("壁が開いています", "壁に囲まれていないため、前の輪郭のままです") } else { ("隣とつながっています", "仕切りの壁がなくなり、ほかの部屋と同じ範囲になっています") };
                    ui.label(RichText::new(t).small().color(RED)).on_hover_text(h);
                }
                if ui.add(act("削除")).clicked() {
                    self.commit("部屋を削除", vec![(id, None)]);
                }
            });
            egui::CollapsingHeader::new(RichText::new("仕上げ").small()).id_salt(("finishes", id)).show(ui, |ui| {
                self.room_editor(ui, id, &r);
                if r.seed.is_none() && ui.add(act("壁に合わせて輪郭を決める")).on_hover_text("以後、壁を動かすと部屋の範囲も変わります").clicked() {
                    self.commit("部屋を壁に合わせる", vec![(id, Some(Item::Room(Room { seed: Some(r.center().into()), ..r.clone() })))]);
                }
            });
        }
    }

    /// 作業中の階に書き込んだ寸法の一覧
    fn dimension_list(&mut self, ui: &mut Ui) {
        let list: Vec<(Id, Dim)> = self.doc.data.dims.iter().filter(|d| d.1.level == self.level).map(|(i, d)| (*i, *d)).collect();
        heading(ui, &format!("この階の寸法　{}件", list.len()));
        for (id, d) in list {
            ui.horizontal(|ui| {
                let len = (glam::DVec2::from(d.b) - glam::DVec2::from(d.a)).dot(d.dir.into()).abs();
                ui.label(format!("{} mm", number(len)));
                if ui.add(act("削除")).clicked() {
                    self.commit("寸法を削除", vec![(id, None)]);
                }
            });
        }
    }
}

/// 輪郭の描き方を選ぶ欄
fn outline(ui: &mut Ui, shape: &mut Shape, arc: &mut bool) {
    ui.horizontal(|ui| {
        choice(ui, shape, Shape::Rect, "長方形");
        choice(ui, shape, Shape::Polygon, "多角形");
        choice(ui, shape, Shape::Circle, "円（中心→半径）");
    });
    if *shape == Shape::Polygon {
        ui.checkbox(arc, "次の辺を円弧にする");
    }
}

/// 右の欄のいちばん上：道具の名前とキー、または選択した数
pub(super) fn title(ui: &mut Ui, text: &str, key: &str) {
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        ui.label(strong(text, 17.0));
        ui.label(muted(key));
    });
    ui.add_space(2.0);
}

/// 道具の設定の、数値の欄。単位を含めて式でも入力できる。
fn amount(ui: &mut Ui, label: &str, v: &mut f64, unit: &str, range: std::ops::RangeInclusive<f64>) {
    row(ui, label, |ui| theme::right(ui, DragValue::new(v).speed(5.0).range(range).suffix(unit).custom_parser(super::tools::expression)));
}

/// 壁とカーテンウォール
fn line_wall_options(ui: &mut Ui, tool: Tool, o: &mut Options) {
    ui.checkbox(&mut o.arc, "円弧にする");
    if tool == Tool::Wall {
        ui.checkbox(&mut o.attach, "上端を屋根に合わせる");
    }
    amount(ui, "芯ずれ", &mut o.offset, " mm", -2000.0..=2000.0);
    if tool == Tool::Curtain {
        amount(ui, "方立の間隔", &mut o.curtain.0, " mm", 100.0..=20_000.0);
        amount(ui, "無目の間隔", &mut o.curtain.1, " mm", 100.0..=20_000.0);
    }
}

/// 階段
fn stair_options(ui: &mut Ui, o: &mut Options) {
    ui.horizontal(|ui| {
        for (v, n) in [(StairShape::Straight, "直進"), (StairShape::Bend, "L字"), (StairShape::Turn, "折返し"), (StairShape::Spiral, "らせん")] {
            choice(ui, &mut o.stair_shape, v, n);
        }
    });
    let spiral = o.stair_shape == StairShape::Spiral;
    if spiral {
        ui.label(RichText::new("中心、外周の上り始めの順にクリックします").small().color(MUTED));
        amount(ui, "回る角度", &mut o.turn, "°", 90.0..=1080.0);
    } else {
        amount(ui, "幅", &mut o.stair, " mm", 300.0..=10_000.0);
        ui.checkbox(&mut o.stair_rail, "手すりを付ける");
    }
    ui.checkbox(&mut o.stair_void, "上の階の床に穴をあける");
    if o.stair_shape != StairShape::Straight {
        ui.horizontal(|ui| {
            choice(ui, &mut o.stair_left, true, if spiral { "左回り" } else { "左へ曲がる" });
            choice(ui, &mut o.stair_left, false, if spiral { "右回り" } else { "右へ曲がる" });
        });
    }
}

/// 開口と建具
fn opening_options(ui: &mut Ui, o: &mut Options) {
    ui.horizontal_wrapped(|ui| {
        for (name, fill, size) in FITTINGS {
            if option(ui, o.fill == fill && o.opening == size, name).clicked() {
                (o.fill, o.opening) = (fill, size);
            }
        }
    });
    let mut end = o.flip & 1 == 1;
    ui.checkbox(&mut end, "吊元を壁の終点側にする");
    o.flip = o.flip & !1 | end as u8;
    ui.label(RichText::new("ドアは、クリックした側へ開きます").small().color(MUTED));
    fitting_rows(ui, "new", &mut o.flip);
    amount(ui, "幅", &mut o.opening.0, " mm", 50.0..=50_000.0);
    amount(ui, "高さ", &mut o.opening.1, " mm", 50.0..=20_000.0);
    amount(ui, "下端の高さ", &mut o.opening.2, " mm", 0.0..=20_000.0);
}

/// 小屋組
fn roof_options(ui: &mut Ui, o: &mut Options) {
    ui.horizontal(|ui| {
        for (k, n) in ROOFS {
            choice(ui, &mut o.roof, k, n);
        }
    });
    if o.roof == RoofKind::Hip {
        ui.checkbox(&mut o.roof_polygon, "L字などの多角形に架ける");
    }
    if o.roof != RoofKind::Hip { ui.horizontal(|ui| {
        choice(ui, &mut o.ridge_x, true, "棟を東西に");
        choice(ui, &mut o.ridge_x, false, "棟を南北に");
    }); }
    if o.roof == RoofKind::Shed {
        ui.checkbox(&mut o.shed_flip, "高い側を反対にする");
    }
    if o.roof == RoofKind::Vault {
        amount(ui, "矢高", &mut o.vault_rise, " mm", 100.0..=50_000.0);
        amount(ui, "梁の間隔", &mut o.rib_pitch, " mm", 300.0..=20_000.0);
    } else {
        amount(ui, "勾配", &mut o.slope, " 寸", 0.5..=20.0);
        amount(ui, "軒の出", &mut o.eaves, " mm", 0.0..=3000.0);
    }
    if o.roof != RoofKind::Vault {
        ui.checkbox(&mut o.edges[0], "破風板・鼻隠しを付ける");
        ui.checkbox(&mut o.edges[1], "雨樋を付ける");
        ui.checkbox(&mut o.edges[2], "軒天を張る");
    }
    if o.roof != RoofKind::Hip {
        amount(ui, "けらばの出", &mut o.verge, " mm", 0.0..=3000.0);
        ui.checkbox(&mut o.gable, "妻側の壁の上端を屋根に合わせる");
    }
}

/// 複写：回数、間隔、列
fn copy_options(ui: &mut Ui, o: &mut Options) {
    row(ui, "回数", |ui| theme::right(ui, DragValue::new(&mut o.copies).range(1..=200)));
    if o.copies > 1 {
        ui.horizontal(|ui| {
            choice(ui, &mut o.divide, false, "同じ間隔で続ける");
            choice(ui, &mut o.divide, true, "距離を等分する");
        });
    }
    row(ui, "列の数", |ui| theme::right(ui, DragValue::new(&mut o.rows).range(1..=100))).on_hover_text("複写する向きと直角に、同じ並びを増やします");
    if o.rows > 1 {
        amount(ui, "列の間隔", &mut o.row_gap, " mm", -200_000.0..=200_000.0);
        ui.label(muted("正の値なら、進む向きの左側に並びます"));
    }
}

/// 回転：角度、中心、複写。「選択の中央を中心にして回す」を押したら true。
fn turn_options(ui: &mut Ui, o: &mut Options) -> bool {
    ui.horizontal(|ui| {
        choice(ui, &mut o.turn_points, false, "角度を入力");
        choice(ui, &mut o.turn_points, true, "2点で指示");
    });
    ui.checkbox(&mut o.keep, "元を残して複写する");
    if o.keep {
        row(ui, "回数", |ui| theme::right(ui, DragValue::new(&mut o.copies).range(1..=200)));
        ui.checkbox(&mut o.circle, "1周を等分する");
    }
    if !o.turn_points && !(o.keep && o.circle) {
        amount(ui, "角度", &mut o.turn_angle, "°", -360.0..=360.0);
        ui.label(muted("正の値なら、左回り"));
    }
    if !o.turn_points && ui.add(act("選択の中央を中心にして回す")).clicked() {
        return true;
    }
    false
}
