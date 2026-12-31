//! 部材の移動・複写・回転・反転、グループの操作、保存した視点。

use super::panels::label;
use super::theme::{act, heading, item, muted, row};
use super::{Action, App, Range, Tool};
use crate::build::Items;
use crate::doc::{Element, Id, Item, Scenery};
use crate::edit::moved;
use crate::group::{self, Links};
use crate::ids::IdSet;
use crate::render::Settings;
use egui::{Ui, vec2};
use glam::{DVec2, DVec3};
use std::collections::HashMap;

/// 平面の変換と、高さの移動
pub type Step = (Box<dyn Fn(DVec2) -> DVec2>, f64);

/// 中心 c のまわりに angle 度回す。90度の倍数では誤差を出さない。
pub fn turn(c: DVec2, angle: f64) -> impl Fn(DVec2) -> DVec2 {
    let r = match angle.rem_euclid(360.0) {
        0.0 => DVec2::X,
        90.0 => DVec2::Y,
        180.0 => DVec2::NEG_X,
        270.0 => DVec2::NEG_Y,
        a => DVec2::from_angle(a.to_radians()),
    };
    move |p| c + r.rotate(p - c)
}

/// a と b を通る線で裏返す
pub fn mirror(a: DVec2, b: DVec2) -> impl Fn(DVec2) -> DVec2 {
    let d = (b - a).normalize_or(DVec2::X);
    move |p| a + 2.0 * d * (p - a).dot(d) - (p - a)
}

/// 視点 v を呼び出したときの設定から、今の設定 now を変えているか
fn changed(v: &Scenery, now: Option<&Settings>) -> bool {
    now.is_some_and(|now| v.shot.as_ref().is_none_or(|s| now.recall(s.clone()) != *now))
}

impl App {
    /// 選択した部材を、steps の1つずつで変換する。copy なら元を残し、変換の数だけ写す。
    /// 小屋組とグループをまるごと動かしたときは、作り直すための情報と写しの位置も一緒に変える。
    pub(super) fn transfer(&mut self, steps: Vec<Step>, copy: bool) -> Items {
        let ids: IdSet = self.selected.iter().copied().collect();
        let mut list: Vec<Id> = ids.iter().copied().collect();
        list.sort_unstable();
        let mut items: Items = vec![];
        let mut links = Links::default();
        for (f, dz) in &steps {
            let mut new: HashMap<Id, Id> = HashMap::new();
            for id in &list {
                let Some(e) = self.doc.data.elements.get(id) else { continue };
                let mut e = moved(e, f);
                for q in e.points_mut() {
                    q.dz += dz;
                }
                let to = if copy { self.doc.new_id() } else { *id };
                new.insert(*id, to);
                items.push((to, Some(Item::Element(e))));
            }
            for (id, item) in crate::edit::carry(&self.doc.data, &ids, f, *dz) {
                let Some(Item::Roof(mut r)) = item else { continue };
                r.members = r.members.iter().filter_map(|m| new.get(m).copied()).collect();
                items.push((if copy { self.doc.new_id() } else { id }, Some(Item::Roof(r))));
            }
            if copy {
                links.add(&self.doc.data, &new, f, 0, *dz);
            } else {
                items.extend(group::follow_move(&self.doc.data, &ids, f, *dz));
            }
        }
        items.extend(links.items());
        items
    }

    /// 編集のツールで、次の点を p としたときの変換
    pub(super) fn steps(&self, p: DVec3) -> Option<(&'static str, Vec<Step>, bool)> {
        let o = &self.opt;
        let step = |f: Box<dyn Fn(DVec2) -> DVec2>, dz: f64| -> Step { (f, dz) };
        let slide = |d: DVec3| step(Box::new(move |q| q + d.truncate()), d.z);
        Some(match (self.tool, &self.input.points[..]) {
            (Tool::Move, [a]) => ("移動", vec![slide(p - *a)], false),
            (Tool::Copy, [a]) => {
                let n = o.copies.max(1);
                // 全長を等分するときは、クリックした点を最後の1つの位置にする
                let d = (p - *a) / if o.divide { n as f64 } else { 1.0 };
                let side = d.truncate().normalize_or_zero().perp().extend(0.0) * o.row_gap;
                let list = (0..o.rows.max(1)).flat_map(|r| (0..=n).map(move |k| (r, k))).filter(|v| *v != (0, 0));
                ("複写", list.map(|(r, k)| slide(d * k as f64 + side * r as f64)).collect(), true)
            }
            (Tool::Turn, points) => {
                let (c, angle) = match (o.turn_points, points) {
                    (false, _) => (p, o.turn_angle),
                    (true, [c, a]) => {
                        let (u, v) = ((*a - *c).truncate(), (p - *c).truncate());
                        if u.length() < 1.0 || v.length() < 1.0 {
                            return None;
                        }
                        (*c, (u.angle_to(v).to_degrees() * 1e6).round() / 1e6)
                    }
                    _ => return None,
                };
                self.turning(c.truncate(), angle)
            }
            (Tool::Mirror, [a]) => ("反転", vec![step(Box::new(mirror(a.truncate(), p.truncate())), 0.0)], o.keep),
            _ => return None,
        })
    }

    fn turning(&self, c: DVec2, angle: f64) -> (&'static str, Vec<Step>, bool) {
        let o = &self.opt;
        let n = if o.keep { o.copies.max(1) } else { 1 };
        let angle = if o.keep && o.circle { 360.0 / (n + 1) as f64 } else { angle };
        let list = (1..=n).map(|k| -> Step { (Box::new(turn(c, angle * k as f64)), 0.0) }).collect();
        (if o.keep { "回転して複写" } else { "回転" }, list, o.keep)
    }

    /// 選択した部材の、平面での範囲の中央
    pub(super) fn middle(&self) -> Option<DVec2> {
        let (lo, hi) = self.selected.iter().filter_map(|i| self.doc.data.elements.get(i)).flat_map(|e| {
            let mut v: Vec<DVec2> = e.points().iter().map(|p| p.xy()).collect();
            if let crate::doc::Body::Slab { outline, .. } = &e.body {
                v.extend(outline.iter().map(|p| DVec2::from(*p)));
            }
            v
        }).fold((DVec2::MAX, DVec2::MIN), |(l, h), p| (l.min(p), h.max(p)));
        (lo.x <= hi.x).then(|| ((lo + hi) / 2.0 * 100.0).round() / 100.0)
    }

    /// 選択の中央を中心にした変換
    pub(super) fn transform(&mut self, label: &str, make: impl Fn(DVec2) -> Step) {
        let Some(c) = self.middle() else { return self.say("先に部材を選択してください") };
        let items = self.transfer(vec![make(c)], false);
        self.commit(label, items);
    }

    /// 回転のツールの設定のまま、選択の中央を中心に回す
    pub(super) fn turn_here(&mut self) {
        let Some(c) = self.middle() else { return };
        let (label, steps, copy) = self.turning(c, self.opt.turn_angle);
        let items = self.transfer(steps, copy);
        self.commit(label, items);
    }

    // ---- グループ ----

    /// 新しい部材を、編集しているグループにも加える。分割や作り直しで増えた部材は、元と同じグループに入れる。
    pub(super) fn grouped(&mut self, mut items: Items) -> Items {
        let data = &self.doc.data;
        if data.groups.is_empty() {
            return items;
        }
        let linked: IdSet = items.iter().filter_map(|i| if let Some(Item::Group(g)) = &i.1 { Some(g) } else { None }).flat_map(|g| g.copies.iter().flat_map(|c| c.members.iter().copied())).collect();
        let mut made: Vec<(Id, Element)> = items.iter().filter_map(|(id, i)| match i {
            Some(Item::Element(e)) if !data.elements.contains_key(id) && !linked.contains(id) => Some((*id, e.clone())),
            _ => None,
        }).collect();
        if made.is_empty() {
            return items;
        }
        let to = self.inside.or_else(|| {
            let old: Vec<Id> = items.iter().map(|i| i.0).filter(|i| data.elements.contains_key(i)).collect();
            let g = group::owner(data, *old.first()?)?;
            let c = &data.groups[&g.0].copies[g.1].members;
            old.iter().all(|i| c.contains(i)).then(|| {
                let types: std::collections::HashSet<Id> = old.iter().map(|i| data.elements[i].ty).collect();
                made.retain(|m| types.contains(&m.1.ty));
                g
            })
        });
        if let Some((g, n)) = to.filter(|_| !made.is_empty()) {
            // 番号を先に取り、部材の一覧を複製せずに済ませる
            let need = made.len() * (self.doc.data.groups[&g].copies.len() - 1);
            let mut ids: Vec<Id> = (0..need).map(|_| self.doc.new_id()).collect();
            items.extend(group::join(&self.doc.data, g, n, &made, || ids.pop().unwrap_or(0)));
        }
        items
    }

    /// 選んだ部材をグループにする。名前には、使っていない番号を付ける。
    pub(super) fn make_group(&mut self) {
        let ids: Vec<Id> = self.selected.iter().copied().collect();
        let name = (1..).map(|n| format!("グループ{n}")).find(|n| self.doc.data.groups.values().all(|g| g.name != *n)).unwrap_or_default();
        match group::make(&self.doc.data, ids, name) {
            Ok(g) => {
                let (n, id) = (g.copies[0].members.len(), self.doc.new_id());
                self.commit("グループにする", vec![(id, Some(Item::Group(g)))]);
                self.say(format!("{n}個をグループにしました。複写すると、どれか1つを変えたときに全部が変わります"));
            }
            Err(e) => self.say(e),
        }
    }

    /// 選んだ写しをグループから外す。all なら、同じグループの写しをすべて外す。部材は残る。
    pub(super) fn ungroup(&mut self, all: bool) {
        let list = group::whole(&self.doc.data, &self.selected);
        let mut items: Items = vec![];
        let ids: std::collections::BTreeSet<Id> = list.iter().map(|l| l.0).collect();
        for id in ids {
            let mut g = self.doc.data.groups[&id].clone();
            let mut n = 0;
            g.copies.retain(|_| {
                n += 1;
                !all && !list.contains(&(id, n - 1))
            });
            items.push((id, (!g.copies.is_empty()).then_some(Item::Group(g))));
        }
        if items.is_empty() {
            return self.say("先にグループを選択してください");
        }
        self.commit(if all { "グループを解除" } else { "グループから独立" }, items);
    }

    /// 編集しているグループの写しに入っている部材か
    fn is_inside(&self, id: Id) -> bool {
        self.inside.is_some_and(|(g, n)| self.doc.data.groups.get(&g).and_then(|g| g.copies.get(n)).is_some_and(|c| c.members.contains(&id)))
    }

    /// クリックした部材を選ぶ。グループの部材なら、写しをまるごと選ぶ。
    pub(super) fn click_select(&mut self, id: Option<Id>, add: bool) {
        if self.inside.is_some() && !id.is_some_and(|i| self.is_inside(i)) {
            self.inside = None;
        }
        let ids = group::expand(&self.doc.data, id.into_iter().collect(), self.inside);
        if add && !ids.is_empty() && ids.iter().all(|i| self.selected.contains(i)) {
            self.selected.retain(|i| !ids.contains(i));
        } else {
            self.select(ids, add);
        }
    }

    /// ダブルクリック：グループの中に入って1つを選ぶ。グループでなければ、同じ符号の部材を選ぶ。
    pub(super) fn double_click(&mut self) {
        let Some(id) = self.hovered else { return self.run(Action::SelectSame) };
        match group::owner(&self.doc.data, id) {
            Some(g) if self.inside != Some(g) => {
                self.inside = Some(g);
                self.selected = [id].into();
                self.say("グループの中を編集しています。変更は、ほかの写しにも反映します（Esc で終わります）");
            }
            _ => self.run(Action::SelectSame),
        }
    }

    /// 編集しているグループの名前
    pub(super) fn inside_name(&self) -> Option<&str> {
        self.inside.and_then(|(g, _)| self.doc.data.groups.get(&g)).map(|g| g.name.as_str())
    }

    /// 右の欄：選んだ部材のグループ
    pub(super) fn group_editor(&mut self, ui: &mut Ui) {
        let list = group::whole(&self.doc.data, &self.selected);
        let Some(&(id, n)) = list.first() else { return };
        let mut ids: Vec<Id> = list.iter().map(|l| l.0).collect();
        ids.dedup();
        heading(ui, "グループ");
        if ids.len() > 1 {
            ui.label(format!("{}種類のグループを選択中", ids.len()));
        } else {
            let g = self.doc.data.groups[&id].clone();
            row(ui, "名前", |ui| super::theme::text_field(ui, ("group", id), &g.name)).into_iter().for_each(|name| {
                self.commit("グループの名前を変更", vec![(id, Some(Item::Group(crate::doc::Group { name, ..g.clone() })))]);
            });
            ui.label(muted(format!("写し {}か所　部材 {}個ずつ", g.copies.len(), g.copies[n].members.len())));
        }
        ui.horizontal_wrapped(|ui| {
            if ids.len() == 1 {
                if ui.add(act("中を編集")).on_hover_text("ダブルクリックでも入れます。1つを変えると、ほかの写しも変わります").clicked() {
                    self.inside = Some((id, n));
                    self.selected.clear();
                }
                if ui.add(act("写しをすべて選択")).clicked() {
                    self.selected = self.doc.data.groups[&id].copies.iter().flat_map(|c| c.members.iter().copied()).collect();
                }
            }
            if ui.add(act("独立させる")).on_hover_text("選んだ写しだけをグループから外します。部材は残ります").clicked() {
                self.ungroup(false);
            }
            if ui.add(act("すべて解除")).on_hover_text("同じグループの写しをすべてふつうの部材に戻します").clicked() {
                self.ungroup(true);
            }
        });
    }

    // ---- 視点 ----

    fn view_now(&self, name: String, shot: Option<Settings>) -> Scenery {
        let c = &self.panes[1].cam;
        let range = match self.range { Range::All => 0, Range::Cut => 1, Range::Only => 2 };
        Scenery { name, eye: c.eye.into(), yaw: c.yaw, pitch: c.pitch, hidden: self.hidden, range, level: self.level, shot }
    }

    pub(super) fn save_view(&mut self, shot: Option<Settings>) {
        let name = (1..).map(|n| format!("視点{n}")).find(|n| self.doc.data.scenes.values().all(|s| s.name != *n)).unwrap_or_default();
        let (id, view) = (self.doc.new_id(), self.view_now(name.clone(), shot));
        self.commit("視点を保存", vec![(id, Some(Item::Scenery(view)))]);
        self.say(format!("「{name}」として保存しました。3Dの視点の一覧か、レンダリングの設定から呼び出せます"));
    }

    /// 保存した視点に切り替える
    pub fn go_view(&mut self, id: Id, shot: Option<&mut Settings>) {
        let Some(v) = self.doc.data.scenes.get(&id).cloned() else { return };
        self.panes[1].cam = crate::camera::Camera { eye: v.eye.into(), yaw: v.yaw, pitch: v.pitch, ortho: 0.0, shift: 0.0 };
        (self.panes[1].fitted, self.panes[1].home) = (true, None);
        self.hidden = v.hidden;
        self.range = [Range::All, Range::Cut, Range::Only][v.range.min(2) as usize];
        if self.doc.data.levels.contains_key(&v.level) {
            self.level = v.level;
        }
        if let (Some(now), Some(s)) = (shot, v.shot) {
            *now = now.recall(s);
        }
    }

    /// 保存した視点に、その日時の光で切り替える
    pub fn look_from(&mut self, id: Id) {
        let mut light = self.viewer.light.clone();
        self.go_view(id, Some(&mut light));
        self.viewer.light = light;
    }

    pub fn look_from_name(&mut self, name: &str) {
        if let Some(id) = self.doc.data.scenes.iter().find(|s| s.1.name == name).map(|s| *s.0) {
            self.look_from(id);
        }
    }

    /// レンダリングの設定まで付いた最初の視点があれば、それに合わせる
    pub(super) fn first_view(&mut self) {
        let Some(id) = self.doc.data.scenes.iter().find(|s| s.1.shot.is_some()).map(|s| *s.0) else { return };
        if let Some(mut s) = self.windows.studio.take() {
            self.go_view(id, Some(&mut s.settings));
            self.windows.studio = Some(s);
        }
    }

    /// 保存した視点の一覧。shot はレンダリングの設定。
    pub(super) fn view_list(&mut self, ui: &mut Ui, mut shot: Option<&mut Settings>) {
        let list: Vec<(Id, Scenery)> = self.doc.data.scenes.iter().map(|(i, s)| (*i, s.clone())).collect();
        let cam = self.panes[1].cam;
        let mut current = None;
        for (id, s) in &list {
            let on = (glam::Vec3::from(s.eye), s.yaw, s.pitch) == (cam.eye, cam.yaw, cam.pitch);
            if on && current.is_none() {
                current = Some((*id, s.clone()));
            }
            if item(ui, on, &s.name, "").clicked() {
                self.go_view(*id, shot.as_deref_mut());
                if !matches!(self.layout, super::Layout::Render | super::Layout::Split) {
                    self.go(super::Layout::Space);
                }
            }
        }
        if list.is_empty() {
            ui.label(muted("まだありません"));
        }
        if let Some((id, s)) = &current {
            if let Some(name) = row(ui, "名前", |ui| super::theme::text_field(ui, ("view", *id), &s.name)) {
                self.commit("視点の名前を変更", vec![(*id, Some(Item::Scenery(Scenery { name, ..s.clone() })))]);
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(12.0, 4.0);
            if ui.add(act("今の視点を保存")).clicked() {
                self.save_view(shot.as_deref().cloned());
            }
            if let Some((id, s)) = &current {
                if changed(s, shot.as_deref()) && ui.add(act("設定を上書き")).on_hover_text("レンズ、日時、明るさなどを今の設定で保存し直します").clicked() {
                    let view = Scenery { shot: shot.as_deref().cloned(), ..s.clone() };
                    self.commit("視点の設定を変更", vec![(*id, Some(Item::Scenery(view)))]);
                }
                if ui.add(act("削除")).on_hover_text(label(Action::Undo)).clicked() {
                    self.commit("視点を削除", vec![(*id, None)]);
                }
            }
        });
    }
}

// ---- Swift の画面 ----

impl App {
    /// 選んだ部材のグループの設定
    pub(super) fn group_page(&mut self, p: &mut super::page::Page) {
        let list = group::whole(&self.doc.data, &self.selected);
        let Some(&(id, n)) = list.first() else { return };
        let mut ids: Vec<Id> = list.iter().map(|l| l.0).collect();
        ids.dedup();
        p.heading("グループ");
        if ids.len() > 1 {
            p.note(&format!("{}種類のグループを選択中", ids.len()));
        } else {
            let g = self.doc.data.groups[&id].clone();
            if let Some(name) = p.text("グループの名前", &g.name, "") {
                self.commit("グループの名前を変更", vec![(id, Some(Item::Group(crate::doc::Group { name, ..g.clone() })))]);
            }
            p.info("写し", &format!("{}か所　部材 {}個ずつ", g.copies.len(), g.copies[n].members.len()));
            match p.buttons(&["中を編集", "写しをすべて選択"]) {
                Some(0) => {
                    self.inside = Some((id, n));
                    self.selected.clear();
                }
                Some(_) => self.selected = self.doc.data.groups[&id].copies.iter().flat_map(|c| c.members.iter().copied()).collect(),
                None => {}
            }
            p.help("中の1つを変えると、ほかの写しも変わります");
        }
        if let Some(k) = p.buttons(&["独立させる", "すべて解除"]) {
            self.ungroup(k == 1);
        }
        p.help("独立：選んだ写しだけをグループから外します。すべて解除：同じグループの写しをすべてふつうの部材に戻します");
    }

    /// 保存した視点の一覧。shot は、視点と一緒に保存する撮影の設定。
    pub(super) fn view_rows(&mut self, p: &mut super::page::Page, mut shot: Option<&mut Settings>) {
        let list: Vec<(Id, Scenery)> = self.doc.data.scenes.iter().map(|(i, s)| (*i, s.clone())).collect();
        let cam = self.panes[1].cam;
        let on = |s: &Scenery| (glam::Vec3::from(s.eye), s.yaw, s.pitch) == (cam.eye, cam.yaw, cam.pitch);
        let current = list.iter().find(|l| on(&l.1)).cloned();
        let lines = list.iter().map(|(_, s)| super::page::Line { text: s.name.clone(), on: on(s), ..Default::default() }).collect();
        if let Some(super::page::Pick::Line(n)) = p.list("視点", lines) {
            self.go_view(list[n].0, shot.as_deref_mut());
            if !matches!(self.layout, super::Layout::Render | super::Layout::Split) {
                self.go(super::Layout::Space);
            }
        }
        if let Some((id, s)) = &current {
            if let Some(name) = p.text("視点の名前", &s.name, "") {
                self.commit("視点の名前を変更", vec![(*id, Some(Item::Scenery(Scenery { name, ..s.clone() })))]);
            }
        }
        let mut names = vec!["今の視点を保存"];
        if current.is_some() {
            names.push("削除");
            if current.as_ref().is_some_and(|c| changed(&c.1, shot.as_deref())) {
                names.push("設定を上書き");
            }
        }
        match (p.buttons(&names), &current) {
            (Some(0), _) => self.save_view(shot.as_deref().cloned()),
            (Some(1), Some((id, _))) => self.commit("視点を削除", vec![(*id, None)]),
            (Some(_), Some((id, s))) => {
                let view = Scenery { shot: shot.as_deref().cloned(), ..s.clone() };
                self.commit("視点の設定を変更", vec![(*id, Some(Item::Scenery(view)))]);
            }
            _ => {}
        }
    }
}
