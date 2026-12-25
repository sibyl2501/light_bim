//! glTF の3Dモデルを、部品として建物に加える：大きさと姿勢を決める画面、置く準備、人の置き換え。

use super::theme::{MUTED, act, field, main_act, muted, row};
use super::{App, Tool};
use crate::asset::{Asset, Content, Shape3};
use crate::doc::*;
use crate::gltf::{Model, Posed, Ready};
use crate::paint;
use crate::parts::Part;
use anyhow::{Context, Result};
use egui::{ComboBox, RichText, Slider};
use std::sync::Arc;

/// 加える前に決めること
pub struct Ask {
    model: Arc<Model>,
    posed: Posed,
    /// 使う動きの番号と、その中の時刻（秒）。None なら、ファイルに書かれた初めの姿勢。
    motion: Option<(usize, f32)>,
    /// 高さ（mm）
    height: f64,
    /// 建物にある人を、このモデルに置き換える
    replace: bool,
    trouble: Option<String>,
}

impl Ask {
    pub fn new(model: Model) -> Result<Ask> {
        let posed = model.pose(None)?;
        let h = posed.size().z as f64 * 1000.0;
        // cm や mm を単位にして書かれたモデルは、そのままでは大きすぎるので、桁を直しておく
        let height = [1.0, 0.01, 0.001].into_iter().map(|k| h * k).find(|h| *h < 30_000.0).unwrap_or(1000.0);
        Ok(Ask { model: model.into(), posed, motion: None, height: (height * 10.0).round() / 10.0, replace: false, trouble: None })
    }
}

impl Ask {
    pub(super) fn make(self) -> (String, Result<Ready>, bool) {
        (self.model.name.clone(), self.model.make(&self.posed, Some(self.height)), self.replace)
    }
}

/// 人の部品か
fn person(t: &Type) -> bool {
    matches!(t.part, Some(Part::Person | Part::Walker | Part::Woman))
}

impl App {
    pub fn pick_model(&mut self) {
        if let Some(p) = rfd::FileDialog::new().add_filter("glTF", &["glb", "gltf"]).pick_file() {
            self.load_model(p);
        }
    }

    /// 大きさや姿勢を決める画面を出す
    pub fn ask_model(&mut self, model: Model) -> Result<()> {
        self.windows.model = Some(Ask::new(model)?);
        Ok(())
    }

    pub(super) fn model_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut a) = self.windows.model.take() else { return };
        let people = self.doc.data.elements.values().filter(|e| self.doc.data.types.get(&e.ty).is_some_and(person)).count();
        let (mut open, mut go) = (true, false);
        egui::Window::new("3Dモデルを加える").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).open(&mut open).show(ctx, |ui| {
            ui.set_width(330.0);
            ui.label(RichText::new(&a.model.name).font(super::theme::bold(15.0)));
            ui.label(muted(format!("三角形 {}", crate::text::number(a.posed.triangles() as f64))));
            if !a.model.moves.is_empty() {
                let mut now = a.motion;
                row(ui, "姿勢", |ui| {
                    let name = |m: Option<(usize, f32)>| m.map_or("初めの姿勢".to_owned(), |m| a.model.moves[m.0].0.clone());
                    ComboBox::from_id_salt("motion").selected_text(name(now)).show_ui(ui, |ui| {
                        ui.selectable_value(&mut now, None, "初めの姿勢");
                        for (i, (n, _)) in a.model.moves.iter().enumerate() {
                            if ui.selectable_label(now.is_some_and(|m| m.0 == i), n).clicked() {
                                now = Some((i, 0.0));
                            }
                        }
                    });
                });
                if let Some((i, t)) = &mut now {
                    row(ui, "時刻", |ui| {
                        (ui.spacing_mut().slider_width, ui.spacing_mut().interact_size.x) = (130.0, 56.0);
                        ui.add(Slider::new(t, 0.0..=a.model.moves[*i].1.max(0.01)).suffix(" 秒").fixed_decimals(2));
                    });
                }
                if now != a.motion {
                    a.motion = now;
                    match a.model.pose(now) {
                        Ok(p) => a.posed = p,
                        Err(e) => a.trouble = Some(format!("{e:#}")),
                    }
                }
            }
            if let Some(h) = row(ui, "高さ", |ui| field(ui, "model height", a.height, " mm", 1.0..=200_000.0)) {
                a.height = h;
            }
            let s = a.posed.size().as_dvec3();
            let k = a.height / (s.z * 1000.0).max(1e-6);
            row(ui, "幅と奥行き", |ui| ui.label(format!("{:.0} × {:.0} mm", s.x * k * 1000.0, s.y * k * 1000.0)));
            if people > 0 {
                ui.checkbox(&mut a.replace, format!("建物にいる人（{people}人）を、このモデルに置き換える"));
            }
            if let Some(t) = &a.trouble {
                ui.label(RichText::new(t).color(super::theme::RED));
            }
            ui.add_space(4.0);
            ui.label(RichText::new("画像の質感は、レンダリングと高画質の表示に出ます。ふだんの3Dでは、画像の色を写した軽い形で表示します。").small().color(MUTED));
            ui.horizontal(|ui| go = ui.add(main_act("加える")).clicked());
        });
        if go {
            self.make_model(a);
        } else if open {
            self.windows.model = Some(a);
        }
    }

    /// 決めた大きさと姿勢で、置ける部品にする。符号の番号を返す。
    pub fn add_model(&mut self, name: &str, r: Ready, replace: bool) -> Result<Id> {
        // 空いている番号を、材料に割り当てる
        let mut used: Vec<u8> = self.doc.data.paints.values().map(|p| p.slot).collect();
        let mut slots = vec![];
        for p in &r.paints {
            let s = paint::range(p.choice).find(|s| !used.contains(s)).context("材料の数が上限に達している。使っていない材料の部品を減らしてください")?;
            used.push(s);
            slots.push(s);
        }
        let mut items: crate::build::Items = vec![];
        let images: Vec<Id> = r.images.into_iter().map(|t| {
            let id = self.doc.new_id();
            items.push((id, Some(Item::Asset(Asset { name: name.into(), content: Content::Texture(t.into()) }))));
            id
        }).collect();
        for (mut p, s) in r.paints.into_iter().zip(&slots) {
            p.slot = *s;
            if let Some(i) = &mut p.images {
                for k in [&mut i.base, &mut i.normal, &mut i.gloss] {
                    *k = k.map(|k| images[k as usize]);
                }
            }
            items.push((self.doc.new_id(), Some(Item::Paint(p))));
        }
        let dress = |s: &Shape3| {
            let mut s = s.clone();
            s.mat.iter_mut().for_each(|m| *m = slots[*m as usize]);
            s
        };
        let mut shape = dress(&r.shape);
        shape.coarse = r.shape.coarse.as_ref().map(|c| Arc::new(dress(c)));
        let model = self.doc.new_id();
        items.push((model, Some(Item::Asset(Asset { name: name.into(), content: Content::Shape(shape.into()) }))));
        let names: Vec<&str> = self.doc.data.types.values().map(|t| t.name.as_str()).collect();
        let name = std::iter::once(name.to_owned()).chain((2..).map(|n| format!("{name} {n}"))).find(|n| !names.contains(&n.as_str())).unwrap_or_default();
        // 平らな絵のようなモデルでも、断面として成り立つ寸法にする
        let [w, d, h] = r.size.map(|v| v.max(10.0));
        let ty = self.doc.new_id();
        let t = Type { name: name.clone(), role: Role::Object, material: Material::Panel, section: Section::Block { w, d, h }, model: Some(model), ..Default::default() };
        items.push((ty, Some(Item::Type(t))));
        let count = if replace { self.swap_people(ty, model, r.size[2], &mut items) } else { 0 };
        self.commit(if replace { "人を3Dモデルに置き換え" } else { "3Dモデルを加える" }, items);
        if replace {
            self.say(format!("{count}人を「{name}」に置き換えました"));
        } else {
            self.selected.clear();
            self.tool = Tool::Object;
            self.set_type(Tool::Object, ty);
            self.say(format!("「{name}」を加えました。置く位置をクリックしてください"));
        }
        Ok(ty)
    }

    /// 建物にいる人を、足もとの位置と向きを保って、モデルに置き換える
    fn swap_people(&self, ty: Id, model: Id, height: f64, items: &mut crate::build::Items) -> usize {
        let from = items.len();
        for (id, e) in &self.doc.data.elements {
            let Body::Object { at, angle, flip } = &e.body else { continue };
            if self.doc.data.types.get(&e.ty).is_some_and(person) {
                items.push((*id, Some(Item::Element(Element { ty, body: standing(at, *angle, *flip, model, height) }))));
            }
        }
        items.len() - from
    }

    /// 符号の欄に出す、モデルの説明と操作
    pub(super) fn model_rows(&mut self, ui: &mut egui::Ui, id: Id, t: &Type) {
        let Some(model) = t.model else { return };
        let Section::Block { w, d, h } = t.section else { return };
        ui.label(muted(format!("取り込んだ3Dモデル　{w:.0} × {d:.0} × 高さ {h:.0} mm")));
        let people = self.doc.data.elements.values().filter(|e| self.doc.data.types.get(&e.ty).is_some_and(person)).count();
        if people > 0 && ui.add(act(format!("建物にいる人（{people}人）をこのモデルに置き換える"))).clicked() {
            let mut items = vec![];
            self.swap_people(id, model, h, &mut items);
            self.commit("人を3Dモデルに置き換え", items);
        }
    }
}

/// 足もとが at に来るように置いたモデル
pub fn standing(at: &Point, angle: f64, flip: bool, model: Id, height: f64) -> Body {
    Body::Mesh { at: Point { dz: at.dz + height / 2.0, ..*at }, angle, flip, shape: model, cuts: vec![] }
}
