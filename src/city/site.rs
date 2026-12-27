//! 街並みを組み立てるときの共通の処理：外壁の仕上げ、建物1棟の情報、部材の配置、視点。

use super::Frame;
use super::gml;
use super::land::bounds;
use super::shell::Style;
use super::soup::Soup;
use super::street::{Spot, Thing, pick};
use crate::asset::{Asset, Content};
use crate::build::Builder;
use crate::doc::*;
use crate::parts::Part;
use crate::region;
use crate::render::Settings;
use glam::DVec2;
use std::collections::HashMap;

/// 外壁の仕上げ
#[derive(Clone, Copy, PartialEq)]
pub struct Skin {
    /// 仕上げの番号（FINISHES）、色、目地の間隔（mm）
    pub finish: u8,
    pub tint: [u8; 3],
    pub joint: [f64; 2],
    pub style: Style,
}

pub const fn skin(finish: u8, tint: [u8; 3], joint: [f64; 2], style: Style) -> Skin {
    Skin { finish, tint, joint, style }
}

pub const TILE: [f64; 2] = [227.0, 60.0];
pub const SLAB: [f64; 2] = [1200.0, 900.0];

/// 建物1棟を作るための情報
pub struct Plan {
    pub name: String,
    /// 地上の階数。分からなければ 0。
    pub storeys: u32,
    pub outline: Vec<DVec2>,
    pub skin: Skin,
    pub body: Body3,
}

pub enum Body3 {
    Faces(Vec<gml::Face>),
    /// 穴と、高さの範囲
    Raised(Vec<Vec<DVec2>>, (f64, f64)),
    /// 法務省旧本館
    Brick(f64),
}

pub fn mm(r: &[DVec2]) -> region::Ring {
    r.iter().map(|p| [p.x * 1000.0, p.y * 1000.0]).collect()
}

pub fn center(r: &[DVec2]) -> DVec2 {
    let (lo, hi) = bounds(r.iter().copied());
    (lo + hi) / 2.0
}

/// 階数が分かるとき、窓の段の数を階数に合わせる。塔屋などを含む高さなので、極端な値にはしない。
pub fn fit(style: Style, storeys: u32, tall: f64) -> Style {
    if storeys < 2 { style } else { Style { floor: ((tall - style.ground) / (storeys - 1) as f64).clamp(3.3, 5.0), ..style } }
}

/// 部材を加えるための型
pub struct Yard<'a> {
    pub b: Builder<'a>,
    /// これから加える視点で隠す分類（Scenery::hidden）
    pub hide: u32,
    types: HashMap<String, Id>,
    /// 取り込んだ立体に付ける名前
    name: &'static str,
    here: Frame,
}

impl<'a> Yard<'a> {
    pub fn new(doc: &'a mut Doc, name: &'static str, here: Frame) -> Yard<'a> {
        Yard { types: doc.data.types.iter().map(|(i, t)| (t.name.clone(), *i)).collect(), b: Builder::new(doc), hide: 0, name, here }
    }

    pub fn ty(&mut self, t: Type) -> Id {
        if let Some(i) = self.types.get(&t.name) {
            return *i;
        }
        let id = self.b.doc.new_id();
        self.types.insert(t.name.clone(), id);
        self.b.items.push((id, Some(Item::Type(t))));
        id
    }

    pub fn lump(&mut self, ty: Id, s: &Soup, angle: f64) {
        let Some((mid, shape)) = s.shape(angle) else { return };
        let id = self.b.doc.new_id();
        self.b.items.push((id, Some(Item::Asset(Asset { name: self.name.into(), content: Content::Shape(shape.into()) }))));
        let at = self.b.point((mid * 1000.0).round());
        self.b.add(ty, Body::Mesh { at, angle: angle.to_degrees(), flip: false, shape: id, cuts: vec![] });
    }

    /// 広い面。まとめて描画から外せるように、区画に分ける。
    pub fn spread(&mut self, ty: Id, s: &Soup) {
        for t in s.tiles(110.0) {
            self.lump(ty, &t, 0.0);
        }
    }

    pub fn shot(&mut self, name: &str, eye: [f32; 3], yaw: f32, pitch: f32, set: impl FnOnce(&mut Settings)) {
        let mut s = Settings { samples: 128, clouds: 0.4, latitude: self.here.lat, longitude: self.here.lon, month: 10, day: 20, ..Default::default() };
        set(&mut s);
        let id = self.b.doc.new_id();
        let level = self.b.doc.data.sorted_levels().first().map_or(0, |l| l.0);
        self.b.items.push((id, Some(Item::Scenery(Scenery { name: name.into(), eye, yaw: yaw.to_radians(), pitch: pitch.to_radians(), hidden: self.hide, range: 0, level, shot: Some(s) }))));
    }

    /// 街路樹、街灯、人、車を、部品に置き換えて並べる
    pub fn things(&mut self, list: &[Spot]) {
        let tree = [("街路樹 高さ9m", 7000.0, 9000.0), ("街路樹 高さ10.5m", 7800.0, 10_500.0), ("街路樹 高さ12m", 8600.0, 12_000.0)].map(|(n, w, h)| self.ty(part(n, Part::Tree, [w, w, h], None)));
        let yard = [("敷地の木 高さ6m", 4500.0, 6000.0), ("敷地の木 高さ7.5m", 5200.0, 7500.0)].map(|(n, w, h)| self.ty(part(n, Part::Tree, [w, w, h], None)));
        let hedge = self.ty(part("植え込み", Part::Hedge, [2300.0, 1100.0, 900.0], None));
        let lamp = self.ty(part("街路灯 高さ8m", Part::StreetLamp, [300.0, 2200.0, 8000.0], None));
        let people = [(Part::Walker, [128, 92, 62]), (Part::Woman, [232, 226, 214]), (Part::Person, [62, 66, 78]), (Part::Walker, [44, 50, 64]), (Part::Woman, [96, 104, 122]), (Part::Walker, [88, 90, 94])];
        let people = people.map(|(p, c)| self.ty(part(&format!("人物 {} {:02x}{:02x}{:02x}", p.info().name, c[0], c[1], c[2]), p, p.info().size, Some(c))));
        let cars = [(Part::Car, [236, 236, 234]), (Part::Car, [28, 30, 34]), (Part::Van, [32, 33, 36]), (Part::Car, [34, 52, 92]), (Part::Car, [160, 162, 166]), (Part::Van, [230, 230, 226]), (Part::Car, [30, 32, 34])];
        let cars = cars.map(|(p, c)| self.ty(part(&format!("車 {} {:02x}{:02x}{:02x}", p.info().name, c[0], c[1], c[2]), p, p.info().size, Some(c))));
        for (i, t) in list.iter().enumerate() {
            let r = pick(i, 21);
            let id = match t.of {
                Thing::Tree => tree[(r * 3.0) as usize],
                Thing::Yard => yard[(r * 2.0) as usize],
                Thing::Hedge => hedge,
                Thing::Lamp | Thing::Median => lamp,
                Thing::Person => people[(r * people.len() as f64) as usize],
                Thing::Car => cars[(r * cars.len() as f64) as usize],
            };
            self.b.object(id, (t.at * 1000.0).round(), snap(t.angle, if matches!(t.of, Thing::Tree | Thing::Yard) { 45.0 } else { 5.0 }));
        }
    }
}

pub fn plain(name: &str, role: Role, material: Material, finish: u8, tint: [u8; 3], joint: [f64; 2]) -> Type {
    Type { name: name.into(), role, material, section: Section::Block { w: 1000.0, d: 1000.0, h: 1000.0 }, finish, tint: Some(tint), joint, ..Default::default() }
}

pub fn part(name: &str, p: Part, [w, d, h]: [f64; 3], tint: Option<[u8; 3]>) -> Type {
    Type { name: name.into(), role: Role::Site, material: Material::Panel, section: Section::Block { w, d, h }, part: Some(p), tint, ..Default::default() }
}

/// 角度を step 度刻みにする。IFC を読み込むと、向きの違う部品は別の形として扱われるので、種類を減らしておく。
pub fn snap(angle: f64, step: f64) -> f64 {
    ((angle / step).round() * step).rem_euclid(360.0)
}
