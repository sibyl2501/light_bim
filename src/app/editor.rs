//! egui の画面の右の欄のうち、選んだ部材と符号の編集。道具の設定は options.rs にある。Swift の画面の項目は pages.rs が並べる。

use super::{Action, App, Summary, Tool};
use super::options::{ROOFS, title};
use super::theme::{MUTED, RED, act, choice, field, heading, item, muted, option, row, text_field};
use crate::asset::Content;
use crate::build::{self, RoofKind};
use crate::doc::*;
use crate::text::number;
use egui::{ComboBox, RichText, Ui, vec2};
use glam::DVec2;

pub(super) const RAILS: [(u8, &str); 3] = [(0, "縦格子"), (1, "ガラス"), (2, "横桟")];

impl App {
    pub(super) fn right(&mut self, ui: &mut Ui) {
        if self.viewer.on && self.tool == Tool::Select {
            if self.selected.is_empty() { self.viewer_panel(ui) } else { self.viewer_selected(ui) }
        } else if self.selected.is_empty() || self.tool != Tool::Select {
            self.tool_panel(ui);
        } else {
            self.properties(ui);
        }
    }

    /// 符号の編集。変更すると、同じ符号の部材すべてに反映される。
    pub(super) fn type_editor(&mut self, ui: &mut Ui, id: Id, selection: bool) {
        let Some(t) = self.doc.data.types.get(&id).cloned() else { return };
        let used = self.used(id);
        heading(ui, &format!("符号「{}」の断面", t.name));
        let note = if used > 0 { format!("変更すると {} 個すべてに反映されます", number(used as f64)) } else { "まだ使われていません".into() };
        ui.label(muted(note));
        let mut next = t.clone();
        if let Some(name) = row(ui, "名前", |ui| text_field(ui, ("type", id), &t.name)) {
            next.name = name;
        }
        self.model_rows(ui, id, &t);
        row(ui, "役割", |ui| ui.label(format!("{}・{}", t.role.label(), t.material.label())));
        if t.role == Role::Curtain {
            for (l, v, list) in [("枠の色", &mut next.finish, &FRAMES[..]), ("ガラス", &mut next.inner, &GLASSES[..])] {
                row(ui, l, |ui| {
                    ComboBox::from_id_salt((l, id)).selected_text(list[(*v as usize).min(list.len() - 1)]).show_ui(ui, |ui| {
                        for (i, n) in list.iter().enumerate() {
                            ui.selectable_value(v, i as u8, *n);
                        }
                    });
                });
            }
        } else if t.model.is_none() && t.part.is_none_or(|p| p.main().is_some()) {
            self.skin_editor(ui, id, &t, &mut next);
        }
        let plate = matches!(t.section, Section::Plate { .. });
        if t.role == Role::Curtain {
            ui.label(RichText::new("幅は枠の見付け、せいは枠の見込みです").small().color(MUTED));
        } else if t.role == Role::Railing {
            ui.label(RichText::new("幅は笠木の幅、せいは手すりの高さです").small().color(MUTED));
        } else if !plate && t.part.is_none() {
            let kinds: [(&str, Section); 9] = {
                let (b, h) = t.section.size();
                [
                    ("矩形", Section::Rect { b, h }),
                    ("H形", Section::H { h, b, tw: (b * 0.04).round().max(3.0), tf: (h * 0.035).round().max(4.0) }),
                    ("角形鋼管", Section::Tube { b, h, t: (b * 0.045).round().max(2.0) }),
                    ("円形", Section::Round { d: b, t: 0.0 }),
                    ("山形鋼", Section::Angle { h, b, t: (b * 0.08).round().max(3.0) }),
                    ("溝形鋼", Section::Channel { h, b, tw: (b * 0.09).round().max(4.0), tf: (h * 0.05).round().max(5.0) }),
                    ("リップ溝形鋼", Section::Lip { h, b, c: (h * 0.2).round().max(8.0), t: 2.3 }),
                    ("T形鋼", Section::Tee { h, b, tw: (b * 0.04).round().max(5.0), tf: (h * 0.1).round().max(6.0) }),
                    ("半円の樋", Section::Gutter { d: b, t: 2.0 }),
                ]
            };
            row(ui, "断面形", |ui| {
                let now = kinds.iter().find(|k| std::mem::discriminant(&k.1) == std::mem::discriminant(&t.section)).map_or("", |k| k.0);
                ComboBox::from_id_salt(("shape", id)).selected_text(now).show_ui(ui, |ui| {
                    for (n, s) in kinds {
                        if ui.selectable_label(now == n, n).clicked() && now != n {
                            next.section = s;
                        }
                    }
                });
            });
        }
        let num = |ui: &mut Ui, l: &str, v: &mut f64| {
            if let Some(x) = row(ui, l, |ui| field(ui, (l, id), *v, " mm", 0.0..=20_000.0)) {
                *v = x;
            }
        };
        match &mut next.section {
            Section::Rect { b, h } => {
                num(ui, "幅", b);
                num(ui, "せい", h);
            }
            Section::H { h, b, tw, tf } => {
                num(ui, "せい", h);
                num(ui, "幅", b);
                num(ui, "ウェブ厚", tw);
                num(ui, "フランジ厚", tf);
            }
            Section::Tube { b, h, t } => {
                num(ui, "幅", b);
                num(ui, "せい", h);
                num(ui, "板厚", t);
            }
            Section::Round { d, t } => {
                num(ui, "直径", d);
                num(ui, "肉厚", t);
                ui.label(RichText::new("肉厚を0にすると中実になります").small().color(MUTED));
            }
            Section::Plate { t: thick } if t.layers.is_empty() => num(ui, "厚さ", thick),
            Section::Plate { t: thick } => drop(row(ui, "厚さ", |ui| ui.label(format!("{thick} mm（層の合計）")))),
            Section::Angle { h, b, t } => {
                num(ui, "縦の辺", h);
                num(ui, "横の辺", b);
                num(ui, "板厚", t);
            }
            Section::Channel { h, b, tw, tf } | Section::Tee { h, b, tw, tf } => {
                num(ui, "せい", h);
                num(ui, "幅", b);
                num(ui, "ウェブ厚", tw);
                num(ui, "フランジ厚", tf);
            }
            Section::Lip { h, b, c, t } => {
                num(ui, "せい", h);
                num(ui, "幅", b);
                num(ui, "リップ", c);
                num(ui, "板厚", t);
            }
            Section::Gutter { d, t } => {
                num(ui, "直径", d);
                num(ui, "板厚", t);
            }
            // モデルの大きさは、加えるときに決める
            Section::Block { .. } if t.model.is_some() => {}
            Section::Block { w, d, h } => {
                num(ui, "幅", w);
                num(ui, "奥行き", d);
                num(ui, "高さ", h);
            }
        }
        self.grade_editor(ui, id, &t, &mut next);
        if plate && matches!(t.role, Role::Wall | Role::Floor | Role::Roof | Role::Ceiling) {
            if let Some(list) = self.layer_editor(ui, id, &t) {
                if !list.is_empty() {
                    next.section = Section::Plate { t: (crate::layers::thickness(&list) * 1000.0).round() / 1000.0 };
                }
                next.layers = list;
            }
        }
        if next != t {
            if next.section.valid() {
                self.commit("符号を変更", vec![(id, Some(Item::Type(next)))]);
            } else {
                self.say("その寸法では断面が成り立ちません");
            }
        }
        ui.horizontal(|ui| {
            let text = if selection { "選択した部材だけ別の符号にする" } else { "この符号を複製" };
            if ui.add(act(text)).clicked() {
                let name = (2..).map(|n| format!("{}-{n}", t.name)).find(|n| self.doc.data.types.values().all(|t| t.name != *n)).unwrap_or_default();
                let new = self.doc.new_id();
                let mut items: build::Items = vec![(new, Some(Item::Type(Type { name, ..t.clone() })))];
                if selection {
                    for i in self.selected.iter() {
                        if let Some(e) = self.doc.data.elements.get(i).filter(|e| e.ty == id) {
                            items.push((*i, Some(Item::Element(Element { ty: new, body: e.body.clone() }))));
                        }
                    }
                }
                self.commit("符号を複製", items);
                if !selection {
                    self.set_type(self.tool, new);
                }
            }
            if used == 0 && ui.add(act("削除")).clicked() {
                self.commit("符号を削除", vec![(id, None)]);
            }
        });
    }

    /// 符号の仕上げ：外側と内側の種類、色、目地の間隔
    fn skin_editor(&mut self, ui: &mut Ui, id: Id, t: &Type, next: &mut Type) {
        let two = crate::palette::two_sided(t);
        let (outer, inner) = match (two, t.role) {
            (true, Role::Wall) => ("外側の仕上げ", "内側の仕上げ"),
            (true, _) => ("上面の仕上げ", "下面の仕上げ"),
            _ => ("仕上げ", ""),
        };
        let layered = two && !t.layers.is_empty();
        let base = if layered { "層に合わせる" } else if t.part.is_some() { "標準" } else { "材料の色" };
        finish_row(ui, ("finish", id), outer, base, &mut next.finish);
        if two {
            finish_row(ui, ("inner", id), inner, if layered { "層に合わせる" } else { "反対の面と同じ" }, &mut next.inner);
        }
        let shown = self.model.skins.rows[self.model.skins.of(id) as usize];
        let key = ui.scope_id().with(("tint", id));
        row(ui, "色", |ui| {
            let now = t.tint.unwrap_or(shown.rgb.map(|v| (v * 255.0).round() as u8));
            let mut c = ui.data(|d| d.get_temp::<[u8; 3]>(key)).unwrap_or(now);
            if ui.color_edit_button_srgb(&mut c).changed() {
                ui.data_mut(|d| d.insert_temp(key, c));
            }
            // 色を選んでいる間は記録せず、指を離したときに1回だけ記録する
            if c != now && !ui.input(|i| i.pointer.any_down()) {
                ui.data_mut(|d| d.remove::<[u8; 3]>(key));
                next.tint = Some(c);
            }
            if t.tint.is_some() && ui.add(act("標準の色に戻す")).clicked() {
                next.tint = None;
            }
        });
        let pattern = crate::palette::LOOKS.iter().map(|l| l.pattern).find(|p| *p as u32 == shown.pattern);
        let joints = pattern.map_or((false, false), |p| p.joints());
        if joints.0 {
            row(ui, "目地の間隔", |ui| {
                if joints.1 {
                    halve(ui);
                }
                for k in 0..1 + joints.1 as usize {
                    let now = if t.joint[k] > 0.0 { t.joint[k] } else { (shown.joint[k] as f64 * 1000.0).round() };
                    if let Some(v) = field(ui, ("joint", k, id), now, "", 0.0..=10_000.0) {
                        next.joint[k] = v;
                    }
                }
            });
        }
    }

    /// 材種、配筋、SRC・CFT の設定
    fn grade_editor(&mut self, ui: &mut Ui, id: Id, t: &Type, next: &mut Type) {
        if t.part.is_some() || matches!(t.role, Role::Curtain | Role::Railing | Role::Site) {
            return;
        }
        let list: &[&str] = match t.material {
            Material::Timber | Material::Panel => &["すぎ 無等級", "ひのき 無等級", "べいまつ 無等級", "すぎ E70", "べいまつ E110", "集成材 E95-F270", "集成材 E105-F300", "LVL 80E", "CLT Mx60-3-3", "CLT Mx60-5-5", "CLT Mx60-5-7", "構造用合板 特類"],
            Material::Concrete => &["Fc18", "Fc21", "Fc24", "Fc27", "Fc30", "Fc36", "Fc42", "Fc60"],
            Material::Steel => &["SS400", "SN400B", "SN490B", "SM490A", "STKR400", "STKN490B", "BCR295", "BCP325", "SSC400", "SUS304"],
            Material::Glass => &["フロート", "強化", "合わせ", "Low-E 複層"],
        };
        row(ui, "材種", |ui| {
            if let Some(v) = text_field(ui, ("grade", id), &t.grade) {
                next.grade = v;
            }
            ui.menu_button("▼", |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                for g in list {
                    if ui.button(*g).clicked() {
                        next.grade = (*g).into();
                        ui.close();
                    }
                }
                if ui.button("書かない").clicked() {
                    next.grade.clear();
                    ui.close();
                }
            });
        });
        let line = matches!(t.section, Section::Rect { .. } | Section::Round { .. });
        if t.material == Material::Concrete {
            if let Some(v) = row(ui, "配筋", |ui| text_field(ui, ("rebar", id), &t.rebar)) {
                next.rebar = v;
            }
            if line && matches!(t.role, Role::Column | Role::Girder | Role::Beam) {
                let mut on = t.core.is_some();
                let (b, h) = t.section.size();
                if ui.checkbox(&mut on, "鉄骨を入れる（SRC）").changed() {
                    next.core = on.then(|| Section::H { h: (h * 0.6).round(), b: (b * 0.4).round(), tw: 9.0, tf: 16.0 });
                }
                if let Some(Section::H { h, b, tw, tf }) = &mut next.core {
                    for (l, a, c) in [("鉄骨 せい・幅", h, b), ("ウェブ・フランジ", tw, tf)] {
                        row(ui, l, |ui| {
                            halve(ui);
                            for (k, v) in [a, c].into_iter().enumerate() {
                                if let Some(x) = field(ui, ("core", l, k, id), *v, "", 1.0..=3000.0) {
                                    *v = x;
                                }
                            }
                        });
                    }
                }
            }
        }
        if t.material == Material::Steel && matches!(t.section, Section::Tube { .. } | Section::Round { .. }) {
            ui.checkbox(&mut next.filled, "コンクリートを詰める（CFT）");
        }
    }

    /// 右の欄：選んだ部材の寸法と位置、数量。数量などは、選択と編集が変わったときだけ求め直す。
    fn properties(&mut self, ui: &mut Ui) {
        let key = (self.cache.edits, self.selected.stamp());
        if self.cache.summary.as_ref().is_none_or(|s| s.0 != key) {
            let mut s = Summary::default();
            for i in self.selected.iter() {
                if let Some(e) = self.doc.data.elements.get(i) {
                    *s.counts.entry(e.ty).or_default() += 1;
                }
                s.volume += self.model.net.get(i).map_or(0.0, |n| n.volume);
            }
            if let (1, Some(id)) = (self.selected.len(), self.selected.iter().next()) {
                s.overlap = crate::carve::overlaps(&self.doc.data, &self.model, Some(*id)).volume.get(id).copied().unwrap_or(0.0);
            }
            s.roof = self.doc.data.roofs.iter().find(|(_, r)| r.members.iter().any(|m| self.selected.contains(m))).map(|r| *r.0);
            self.cache.summary = Some((key, s));
        }
        let Some((_, Summary { counts, volume, roof, .. })) = self.cache.summary.clone() else { return };
        title(ui, &format!("{} 個を選択中", number(self.selected.len() as f64)), "");
        for (t, n) in counts.iter().take(6) {
            if let Some(t) = self.doc.data.types.get(t) {
                item(ui, false, &format!("{}　{}", t.name, t.section.label()), &format!("{n}"));
            }
        }
        if counts.len() > 6 {
            ui.label(format!("ほか {} 種類", counts.len() - 6));
        }
        ui.label(RichText::new(format!("体積 {volume:.3} m³")).color(MUTED));
        ui.horizontal_wrapped(|ui| {
            let tied = self.selected.iter().next().is_some_and(|i| crate::group::owner(&self.doc.data, *i).is_some());
            for a in [Action::Tool(Tool::Move), Action::Tool(Tool::Copy), Action::Tool(Tool::Turn), Action::Tool(Tool::Mirror), Action::CopyUp, Action::Rotate, Action::MirrorX, Action::MirrorY, Action::Group, Action::Delete] {
                let n = match a { Action::Tool(t) => t.info().1, Action::CopyUp => "上の階へ", Action::Rotate => "90°回転", Action::MirrorX => "左右反転", Action::MirrorY => "上下反転", Action::Group => "グループにする", _ => "削除" };
                if tied && a == Action::Group {
                    continue;
                }
                if ui.add(act(n)).clicked() {
                    self.run(a);
                }
            }
        });
        self.group_editor(ui);
        let Some((&first, _)) = counts.iter().next() else { return };
        // 同じ種類の部材だけなら、符号をまとめて付け替えられる
        let class = |t: &Type| {
            match t.role {
                Role::Curtain => return Some(9),
                Role::Railing => return Some(11),
                _ if t.part.is_some() => return Some(10),
                _ if t.model.is_some() => return Some(12),
                _ => {}
            }
            [Tool::Slab, Tool::Wall, Tool::Stair].iter().position(|x| x.fits(t) && matches!(t.section, Section::Plate { .. }))
        };
        let types = self.doc.data.types.clone();
        let kind = types.get(&first).map(class);
        if counts.keys().all(|t| types.get(t).map(class) == kind) {
            let now = if counts.len() == 1 { types.get(&first).map_or(String::new(), |t| t.name.clone()) } else { "（複数）".into() };
            let mut pick = None;
            row(ui, "符号", |ui| {
                ComboBox::from_id_salt("type").selected_text(now).show_ui(ui, |ui| {
                    for (id, t) in types.iter().filter(|t| Some(class(t.1)) == kind) {
                        if ui.selectable_label(counts.len() == 1 && *id == first, format!("{}　{}", t.name, t.section.label())).clicked() {
                            pick = Some(*id);
                        }
                    }
                });
            });
            if let Some(ty) = pick {
                self.retype(self.selected.iter().copied().collect(), ty);
            }
        }
        if let Some(r) = roof {
            self.roof_editor(ui, r);
        }
        if let Some(id) = self.selected.iter().copied().next().filter(|_| self.selected.len() == 1) {
            self.element_editor(ui, id);
        }
        if counts.len() == 1 {
            self.type_editor(ui, first, true);
        }
    }

    /// 部材の符号を付け替える
    pub(super) fn retype(&mut self, ids: Vec<Id>, ty: Id) {
        let types = &self.doc.data.types;
        let block = |t: Id| types.get(&t).and_then(|t| Some((t.model?, if let Section::Block { h, .. } = t.section { h } else { 0.0 })));
        let items = ids.iter().filter_map(|i| {
            let e = self.doc.data.elements.get(i)?;
            let mut body = e.body.clone();
            // 3Dモデルでは立体も替え、足もとの高さをそろえる
            if let (Body::Mesh { shape, at, .. }, Some((m, h)), Some((_, old))) = (&mut body, block(ty), block(e.ty)) {
                *shape = m;
                at.dz += (h - old) / 2.0;
            }
            Some((*i, Some(Item::Element(Element { ty, body }))))
        }).collect();
        self.commit("符号を付け替え", items);
    }

    /// 小屋組全体の設定。変えると、部材をすべて作り直す。
    fn roof_editor(&mut self, ui: &mut Ui, id: Id) {
        let Some(a) = self.doc.data.roofs.get(&id).cloned() else { return };
        heading(ui, "小屋組全体");
        let mut next = a.clone();
        let r = &mut next.roof;
        let rect = a.ring.len() == 4;
        ui.horizontal(|ui| {
            for (k, n) in ROOFS {
                if ui.add_enabled_ui(rect || k == RoofKind::Hip, |ui| option(ui, r.kind == k, n)).inner.clicked() {
                    r.kind = k;
                }
            }
        });
        if r.kind != RoofKind::Hip {
            ui.horizontal(|ui| {
                choice(ui, &mut r.ridge_x, true, "棟を横に");
                choice(ui, &mut r.ridge_x, false, "棟を縦に");
            });
        }
        if r.kind == RoofKind::Shed {
            ui.checkbox(&mut r.flip, "高い側を反対にする");
        }
        let num = |ui: &mut Ui, l: &str, v: &mut f64, unit: &str, range: std::ops::RangeInclusive<f64>, k: f64| {
            if let Some(x) = row(ui, l, |ui| field(ui, ("roof", l, id), *v * k, unit, range)) {
                *v = x / k;
            }
        };
        if r.kind == RoofKind::Vault {
            num(ui, "矢高", &mut r.rise, " mm", 100.0..=50_000.0, 1.0);
            num(ui, "梁の間隔", &mut r.rib_pitch, " mm", 300.0..=20_000.0, 1.0);
        } else {
            // 入力欄は整数に丸めるので、勾配は10倍（パーセント）で扱う
            num(ui, "勾配", &mut r.pitch, " %", 5.0..=200.0, 10.0);
            ui.label(RichText::new(format!("{} 寸勾配", r.pitch)).small().color(MUTED));
            num(ui, "軒の出", &mut r.eaves, " mm", 0.0..=3000.0, 1.0);
            num(ui, "垂木の間隔", &mut r.rafter_pitch, " mm", 100.0..=5000.0, 1.0);
            num(ui, "母屋の間隔", &mut r.purlin_pitch, " mm", 300.0..=5000.0, 1.0);
        }
        if r.kind != RoofKind::Hip {
            num(ui, "けらばの出", &mut r.verge, " mm", 0.0..=3000.0, 1.0);
        }
        if next.roof.kind != RoofKind::Vault {
            let names = build::default_roof(&build::type_ids(&self.doc.data));
            let r = &mut next.roof;
            for (n, on, to) in [("破風板・鼻隠しを付ける", &mut r.fascia, names.fascia), ("雨樋を付ける", &mut r.gutter, names.gutter), ("軒天を張る", &mut r.soffit, names.soffit)] {
                let mut v = *on > 0;
                if ui.checkbox(&mut v, n).changed() {
                    *on = if v { to } else { 0 };
                }
            }
            r.spout = if r.gutter == 0 { 0 } else if r.spout == 0 { names.spout } else { r.spout };
        }
        num(ui, "桁の高さ", &mut next.at.dz, " mm", -100_000.0..=100_000.0, 1.0);
        ui.label(RichText::new("変えると小屋組の部材をすべて作り直すので、1本ずつ直した内容は元に戻ります。").small().color(MUTED));
        if ui.add(act("小屋組全体を選択")).clicked() {
            self.selected = a.members.iter().copied().filter(|m| self.doc.data.elements.contains_key(m)).collect();
        }
        if next != a {
            match build::rebuild_roof(&mut self.doc, id, next) {
                Ok(items) => self.commit("小屋組を作り直し", items),
                Err(e) => self.say(e),
            }
        }
    }

    /// 部材1つの位置と形
    fn element_editor(&mut self, ui: &mut Ui, id: Id) {
        let Some(e) = self.doc.data.elements.get(&id).cloned() else { return };
        let levels: Vec<(Id, String)> = self.doc.data.sorted_levels().iter().map(|(i, l)| (*i, l.name.clone())).collect();
        let mut next = e.clone();
        let mut turn = false;
        heading(ui, "位置（x, y と、階からの高さ）");
        match &mut next.body {
            Body::Member { .. } => member_rows(ui, id, &levels, &mut next.body),
            Body::Wall { .. } => turn = wall_rows(ui, id, &levels, &mut next.body),
            Body::Slab { .. } => slab_rows(ui, id, &levels, &mut next.body),
            Body::Curtain { .. } => curtain_rows(ui, id, &levels, &mut next.body),
            Body::Railing { .. } => railing_rows(ui, id, &levels, &mut next.body),
            Body::Object { .. } | Body::Mesh { .. } => object_rows(ui, id, &levels, &self.doc.data, &mut next.body),
            Body::Spiral { .. } => spiral_rows(ui, id, &levels, &mut next.body),
            Body::Shell { .. } => shell_rows(ui, id, &levels, &mut next.body),
            Body::Stair { .. } => stair_rows(ui, id, &levels, &self.doc.data, &mut next.body),
            Body::Line { a, b, bulge, style, .. } => {
                place(ui, id, "a", "始点", a);
                place(ui, id, "b", "終点", b);
                curve(ui, "円弧の矢高", bulge, a.xy().distance(b.xy()), id);
                ui.horizontal(|ui| super::lines::DASHES.into_iter().for_each(|(v, n)| drop(choice(ui, style, v, n))));
            }
        }
        if let Some(net) = self.model.net.get(&id) {
            let (len, vol) = (net.length, net.volume);
            let len = if len > 0.0 { format!("正味の長さ {} mm　", number(len * 1000.0)) } else { String::new() };
            let area = if net.area > 0.0 { format!("面積 {:.2} m²　", net.area) } else { String::new() };
            ui.label(RichText::new(format!("{len}{area}体積 {vol:.3} m³")).color(MUTED));
            let over = self.cache.summary.as_ref().map_or(0.0, |s| s.1.overlap);
            if over > 0.0 {
                ui.label(RichText::new(format!("うちRCの柱・梁・基礎と重なる部分 {over:.3} m³")).color(MUTED));
            }
        }
        if turn {
            next = crate::edit::reverse(&next);
        }
        if next != e {
            self.commit("部材を変更", vec![(id, Some(Item::Element(next)))]);
        }
    }
}

/// 取り込んだ立体にあけた開口の一覧
fn cut_rows(ui: &mut Ui, id: Id, m: &crate::asset::Shape3, cuts: &mut Vec<Cut>) {
    heading(ui, &format!("開口　{}か所", cuts.len()));
    if cuts.is_empty() {
        ui.label(RichText::new("開口ツール（O）で、立った面をクリックするとあけられます").small().color(MUTED));
        return;
    }
    let mut remove = None;
    for (n, c) in cuts.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{}", n + 1)).color(MUTED));
            ComboBox::from_id_salt(("fill", n, id)).selected_text(c.fill.label()).width(84.0).show_ui(ui, |ui| {
                for (v, n) in Fill::ALL {
                    ui.selectable_value(&mut c.fill, v, n);
                }
            });
            for (bit, n, h) in [(1, "吊元", "吊元を反対側にする"), (2, "開き", "反対側へ開く")] {
                if ui.add(act(n)).on_hover_text(h).clicked() {
                    c.flip ^= bit;
                }
            }
            if ui.add(act("削除")).clicked() {
                remove = Some(n);
            }
        });
        // 位置は、立体の左端と下端からの距離で表す
        let u = c.dir();
        let ([lo, _], [bottom, _]) = crate::carve::span(m, u);
        let p = DVec2::new(c.at[0], c.at[1]);
        let r = |v: f64| (v * 100.0).round() / 100.0;
        let mut v = [r(p.dot(u) - c.w / 2.0 - lo), r(c.at[2] - c.h / 2.0 - bottom), c.w, c.h, c.d];
        let old = v;
        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.x = (ui.available_width() - 32.0) / 5.0;
            for (k, h) in ["立体の左端からの距離", "立体の下端からの高さ", "幅", "高さ", "奥行き"].into_iter().enumerate() {
                ui.scope(|ui| {
                    let least = if k < 2 { -100_000.0 } else { 10.0 };
                    if let Some(x) = field(ui, ("cut", k, n, id), v[k], "", least..=100_000.0) { v[k] = x; }
                }).response.on_hover_text(h);
            }
        });
        if v != old {
            let q = u * (lo + v[0] + v[2] / 2.0) + u.perp() * p.dot(u.perp());
            c.at = [r(q.x), r(q.y), r(bottom + v[1] + v[3] / 2.0)];
            (c.w, c.h, c.d) = (v[2], v[3], v[4]);
        }
        fitting_rows(ui, &format!("{id} {n}"), &mut c.flip);
    }
    ui.label(RichText::new("左から：左端からの距離、下端からの高さ、幅、高さ、奥行き（左右は、あけた面から見た向き）").small().color(MUTED));
    if let Err(e) = crate::carve::pierced(m, cuts) {
        ui.label(RichText::new(format!("この開口は計算できないので、切る前の形を表示しています（{e}）")).color(RED));
    }
    if let Some(n) = remove {
        cuts.remove(n);
    }
}

/// 円弧を矢高（弦からの膨らみ、mm）で編集する
fn curve(ui: &mut Ui, label: &str, bulge: &mut f64, chord: f64, id: Id) {
    let half = (chord / 2.0).max(1.0);
    if let Some(v) = row(ui, label, |ui| field(ui, (label, id), (*bulge * half).round(), " mm", -half..=half)) {
        *bulge = v / half;
    }
}

/// 仕上げを選ぶ1行。一覧には、実際の色を添える。
fn finish_row(ui: &mut Ui, key: impl std::hash::Hash + std::fmt::Debug, label: &str, none: &str, value: &mut u8) {
    let name = |i: u8| if i == 0 { none } else { FINISHES.get(i as usize - 1).copied().unwrap_or("") };
    row(ui, label, |ui| {
        ComboBox::from_id_salt(key).selected_text(name(*value)).height(420.0).show_ui(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for i in 0..=FINISHES.len() as u8 {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), egui::Sense::hover());
                    if i > 0 {
                        let c = crate::palette::LOOKS[crate::palette::of_finish(i) as usize].rgb.map(|v| (v * 255.0) as u8);
                        ui.painter().rect_filled(rect, 0.0, egui::Color32::from_rgb(c[0], c[1], c[2]));
                    }
                    ui.selectable_value(value, i, name(i));
                });
            }
        });
    });
}

/// 1行に2つの数値を置くときの幅にする
pub(super) fn halve(ui: &mut Ui) {
    ui.spacing_mut().interact_size.x = (ui.spacing().interact_size.x - ui.spacing().item_spacing.x) / 2.0;
}

/// 建具の枠の色とガラスの種類
pub(super) fn fitting_rows(ui: &mut Ui, key: &str, flip: &mut u8) {
    let (mut frame, mut glass) = fitting_look(*flip);
    row(ui, "枠とガラス", |ui| {
        halve(ui);
        let w = ui.spacing().interact_size.x;
        for (k, v, list) in [("frame", &mut frame, &FRAMES[..]), ("glass", &mut glass, &GLASSES[..])] {
            ComboBox::from_id_salt((k, key)).selected_text(list[*v]).width(w).show_ui(ui, |ui| {
                for (i, n) in list.iter().enumerate() {
                    ui.selectable_value(v, i, *n);
                }
            });
        }
    });
    *flip = set_fitting_look(*flip, frame, glass);
}

/// 高さの欄：階と、階からの差
fn height(ui: &mut Ui, id: Id, levels: &[(Id, String)], key: &str, label: &str, p: &mut Point) {
    row(ui, label, |ui| {
        let name = levels.iter().find(|l| l.0 == p.level).map_or("", |l| l.1.as_str());
        ComboBox::from_id_salt((key, "level", id)).selected_text(name).width(52.0).show_ui(ui, |ui| {
            for (i, n) in levels {
                ui.selectable_value(&mut p.level, *i, n);
            }
        });
        ui.spacing_mut().interact_size.x = (ui.max_rect().right() - ui.cursor().left()).max(40.0);
        if let Some(v) = field(ui, (key, "dz", id), p.dz, " mm", -100_000.0..=100_000.0) {
            p.dz = v;
        }
    });
}

/// 平面での位置の欄
fn place(ui: &mut Ui, id: Id, key: &str, label: &str, p: &mut Point) {
    row(ui, label, |ui| {
        halve(ui);
        if let Some(v) = field(ui, (key, "x", id), p.x, "", -1e7..=1e7) { p.x = v; }
        if let Some(v) = field(ui, (key, "y", id), p.y, "", -1e7..=1e7) { p.y = v; }
    });
}

/// 線材（柱、梁など）の位置と向き
fn member_rows(ui: &mut Ui, id: Id, levels: &[(Id, String)], body: &mut Body) {
    let Body::Member { a, b, roll, align, bulge, arch } = body else { return };
    let post = a.xy().distance(b.xy()) < 1.0;
    if post {
        let old = *a;
        place(ui, id, "a", "位置", a);
        b.set_xy(b.xy() + a.xy() - old.xy());
    } else {
        place(ui, id, "a", "始点", a);
    }
    height(ui, id, levels, "a", if post { "下端" } else { "始点の高さ" }, a);
    if !post {
        place(ui, id, "b", "終点", b);
    }
    height(ui, id, levels, "b", if post { "上端" } else { "終点の高さ" }, b);
    if let Some(v) = row(ui, "軸の回転", |ui| field(ui, ("roll", id), *roll, "°", -360.0..=360.0)) {
        *roll = v;
    }
    if !post {
        curve(ui, "円弧の矢高", bulge, a.xy().distance(b.xy()), id);
        curve(ui, "上への反り", arch, a.xy().distance(b.xy()), id);
        row(ui, "基準の位置", |ui| {
            for (v, n) in [(Align::Top, "上端"), (Align::Center, "中心"), (Align::Bottom, "下端")] {
                choice(ui, align, v, n);
            }
        });
    }
}

/// 壁の位置、寄り、開口。「内と外を入れ替える」を押したら true。
fn wall_rows(ui: &mut Ui, id: Id, levels: &[(Id, String)], body: &mut Body) -> bool {
    let Body::Wall { a, b, top, offset, openings, bulge, attach, lean } = body else { return false };
    let mut turn = false;
    place(ui, id, "a", "始点", a);
    place(ui, id, "b", "終点", b);
    height(ui, id, levels, "a", "下端", a);
    height(ui, id, levels, "top", "上端", top);
    if let Some(v) = row(ui, "芯ずれ", |ui| field(ui, ("offset", id), *offset, " mm", -5000.0..=5000.0)) {
        *offset = v;
    }
    curve(ui, "円弧の矢高", bulge, a.xy().distance(b.xy()), id);
    ui.checkbox(attach, "上端を屋根に合わせる").on_hover_text("屋根の下面まで壁を延ばすか切ります。屋根のない所は、上端の高さのままです");
    // 円弧の壁と、屋根に合わせる壁では使えないので、欄を出さない
    if *bulge == 0.0 && !*attach {
        let r = ui.scope(|ui| row(ui, "傾き", |ui| field(ui, ("lean", id), *lean, "°", -LEAN..=LEAN)));
        r.response.on_hover_text("鉛直が0°。正なら、始点から終点へ向かって左に倒れます。厚さは壁に直角に測ります");
        if let Some(v) = r.inner {
            *lean = v;
        }
    }
    if ui.add(act("内と外を入れ替える")).clicked() {
        turn = true;
    }
    heading(ui, &format!("開口　{}か所", openings.len()));
    let mut remove = None;
    for (n, o) in openings.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{}", n + 1)).color(MUTED));
            ComboBox::from_id_salt(("fill", n, id)).selected_text(o.fill.label()).width(84.0).show_ui(ui, |ui| {
                for (v, n) in Fill::ALL {
                    ui.selectable_value(&mut o.fill, v, n);
                }
            });
            for (bit, n, h) in [(1, "吊元", "吊元を反対側にする"), (2, "開き", "反対側へ開く")] {
                if ui.add(act(n)).on_hover_text(h).clicked() {
                    o.flip ^= bit;
                }
            }
            if ui.add(act("削除")).clicked() {
                remove = Some(n);
            }
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.x = (ui.available_width() - 24.0) / 4.0;
            for (k, h, v) in [("at", "始点からの距離", &mut o.at), ("sill", "下端の高さ", &mut o.sill), ("w", "幅", &mut o.w), ("h", "高さ", &mut o.h)] {
                ui.scope(|ui| {
                    if let Some(x) = field(ui, (k, n, id), *v, "", 0.0..=100_000.0) { *v = x; }
                }).response.on_hover_text(h);
            }
        });
        fitting_rows(ui, &format!("{id} {n}"), &mut o.flip);
    }
    if !openings.is_empty() {
        ui.label(RichText::new("左から：始点からの距離、下端の高さ、幅、高さ").small().color(MUTED));
    }
    if let Some(n) = remove {
        openings.remove(n);
    }
    turn
}

/// 床と屋根の高さ、勾配、穴、角の座標
fn slab_rows(ui: &mut Ui, id: Id, levels: &[(Id, String)], body: &mut Body) {
    let Body::Slab { at, slope, outline, holes } = body else { return };
    height(ui, id, levels, "at", "上面の高さ", at);
    for (k, l) in ["x方向の勾配", "y方向の勾配"].iter().enumerate() {
        if let Some(v) = row(ui, l, |ui| field(ui, ("slope", k, id), slope[k] * 100.0, " %", -300.0..=300.0)) {
            slope[k] = v / 100.0;
        }
    }
    if !holes.is_empty() {
        heading(ui, &format!("穴　{}か所", holes.len()));
        let mut fill = None;
        for (n, h) in holes.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(format!("{}　{:.2} m²", n + 1, crate::region::size(h) / 1e6));
                if ui.add(act("ふさぐ")).clicked() { fill = Some(n); }
            });
        }
        if let Some(n) = fill { holes.remove(n); }
    }
    heading(ui, "角の座標");
    for (n, p) in outline.iter_mut().enumerate().take(40) {
        row(ui, &format!("{}", n + 1), |ui| {
            halve(ui);
            for k in 0..2 {
                if let Some(v) = field(ui, ("ring", n, k, id), p[k], "", -1e7..=1e7) { p[k] = v; }
            }
        });
    }
}

/// カーテンウォールの位置と、方立・無目の間隔
fn curtain_rows(ui: &mut Ui, id: Id, levels: &[(Id, String)], body: &mut Body) {
    let Body::Curtain { a, b, top, offset, bulge, u, v } = body else { return };
    place(ui, id, "a", "始点", a);
    place(ui, id, "b", "終点", b);
    height(ui, id, levels, "a", "下端", a);
    height(ui, id, levels, "top", "上端", top);
    curve(ui, "円弧の矢高", bulge, a.xy().distance(b.xy()), id);
    for (l, x, r) in [("芯ずれ", offset, -5000.0..=5000.0), ("方立の間隔", u, 100.0..=20_000.0), ("無目の間隔", v, 100.0..=20_000.0)] {
        if let Some(n) = row(ui, l, |ui| field(ui, (l, id), *x, " mm", r)) {
            *x = n;
        }
    }
}

/// 手すりの位置と種類
fn railing_rows(ui: &mut Ui, id: Id, levels: &[(Id, String)], body: &mut Body) {
    let Body::Railing { a, b, bulge, style } = body else { return };
    place(ui, id, "a", "始点", a);
    height(ui, id, levels, "a", "始点の高さ", a);
    place(ui, id, "b", "終点", b);
    height(ui, id, levels, "b", "終点の高さ", b);
    curve(ui, "円弧の矢高", bulge, a.xy().distance(b.xy()), id);
    ui.horizontal(|ui| {
        for (v, n) in RAILS {
            choice(ui, style, v, n);
        }
    });
}

/// 部品と、取り込んだ立体の位置と向き。立体には開口の欄も出す。
fn object_rows(ui: &mut Ui, id: Id, levels: &[(Id, String)], data: &Data, body: &mut Body) {
    let (Body::Object { at, angle, flip } | Body::Mesh { at, angle, flip, .. }) = body else { return };
    place(ui, id, "at", "位置", at);
    height(ui, id, levels, "at", "高さ", at);
    if let Some(v) = row(ui, "向き", |ui| field(ui, ("angle", id), *angle, "°", -360.0..=360.0)) {
        *angle = v.rem_euclid(360.0);
    }
    ui.checkbox(flip, "左右を反転");
    if let Body::Mesh { shape, cuts, .. } = body
        && let Some(Content::Shape(m)) = data.assets.get(shape).map(|a| &a.content)
    {
        cut_rows(ui, id, m, cuts);
    }
}

/// らせん階段の中心、半径、回る角度
fn spiral_rows(ui: &mut Ui, id: Id, levels: &[(Id, String)], body: &mut Body) {
    let Body::Spiral { at, top, radius, start, turn } = body else { return };
    let old = *at;
    place(ui, id, "at", "中心", at);
    if *at != old {
        top.set_xy(at.xy());
    }
    height(ui, id, levels, "at", "下端", at);
    height(ui, id, levels, "top", "上端", top);
    for (l, v, u, r) in [("半径", radius, " mm", 400.0..=20_000.0), ("始まりの向き", start, "°", -360.0..=360.0), ("回る角度", turn, "°", -1080.0..=1080.0)] {
        if let Some(n) = row(ui, l, |ui| field(ui, (l, id), *v, u, r)) {
            *v = n;
        }
    }
}

/// ヴォールトの曲面の位置と幅
fn shell_rows(ui: &mut Ui, id: Id, levels: &[(Id, String)], body: &mut Body) {
    let Body::Shell { a, b, width, arch } = body else { return };
    place(ui, id, "a", "始点", a);
    height(ui, id, levels, "a", "始点の高さ", a);
    place(ui, id, "b", "終点", b);
    height(ui, id, levels, "b", "終点の高さ", b);
    if let Some(v) = row(ui, "幅", |ui| field(ui, ("shell", id), *width, " mm", 100.0..=200_000.0)) {
        *width = v;
    }
    curve(ui, "矢高", arch, a.xy().distance(b.xy()), id);
}

/// 階段の位置と幅。段数、蹴上げ、踏面も示す。
fn stair_rows(ui: &mut Ui, id: Id, levels: &[(Id, String)], data: &Data, body: &mut Body) {
    let Body::Stair { a, b, width } = body else { return };
    place(ui, id, "a", "上り始め", a);
    height(ui, id, levels, "a", "下端", a);
    place(ui, id, "b", "上り終わり", b);
    height(ui, id, levels, "b", "上端", b);
    if let Some(v) = row(ui, "幅", |ui| field(ui, ("width", id), *width, " mm", 300.0..=20_000.0)) {
        *width = v;
    }
    let (run, rise) = (a.xy().distance(b.xy()), data.z(b) - data.z(a));
    let n = (rise / 200.0).ceil().max(1.0);
    ui.label(RichText::new(format!("{n}段　蹴上げ {:.0}　踏面 {:.0}", rise / n, run / n)).color(MUTED));
}
