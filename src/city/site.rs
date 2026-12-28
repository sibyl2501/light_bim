//! 街並みを組み立てるときの共通の処理：外壁の仕上げ、建物1棟の情報、部材の配置、視点。

use super::Frame;
use super::frame::Prism;
use super::gml;
use super::gml::Use;
use super::land::{Land, bounds};
use super::shell::{self, Style};
use super::soup::{Soup, normal};
use super::street::{Spot, Thing, pick};
use super::terrain::Sheet;
use crate::asset::{Asset, Content};
use crate::build::Builder;
use crate::doc::*;
use crate::geometry::{BASE, PAPER, WHITE};
use crate::paint::{self, Images, Paint};
use crate::parts::Part;
use crate::region;
use crate::render::Settings;
use glam::{DVec2, DVec3};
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

/// 目地のない仕上げ
pub const METAL: [f64; 2] = [0.0; 2];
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

impl Plan {
    /// 足元と上端の高さ
    pub fn span(&self) -> (f64, f64) {
        match &self.body {
            Body3::Faces(f) => f.iter().flat_map(|f| &f.rings[0]).fold((f64::MAX, f64::MIN), |(l, h), q| (l.min(q.z), h.max(q.z))),
            Body3::Raised(_, z) => *z,
            Body3::Brick(z) => (*z, *z),
        }
    }

    /// 屋根の面ごとの、柱状の立体に分ける（mm）
    pub fn prisms(&self) -> Vec<Prism> {
        match &self.body {
            Body3::Faces(list) => {
                let low = self.span().0;
                list.iter().filter(|f| normal(&f.rings[0]).normalize_or_zero().z > 0.05).map(|f| {
                    let z = f.rings[0].iter().map(|q| q.z).fold(f64::MAX, f64::min);
                    // PLATEAU の屋根にはパラペットがないので、躯体の側で下げる分を足しておく
                    Prism { ring: mm(&f.rings[0].iter().map(|q| q.truncate()).collect::<Vec<_>>()), z: (low * 1000.0, (z + shell::PARAPET.1) * 1000.0), over: false }
                }).collect()
            }
            Body3::Raised(_, z) => vec![Prism { ring: mm(&self.outline), z: (z.0 * 1000.0, z.1 * 1000.0), over: self.name.ends_with("道路の上") }],
            Body3::Brick(_) => vec![],
        }
    }
}

/// 外壁の符号
pub fn coat(k: &Skin) -> Type {
    let name = format!("外壁 {} {:02x}{:02x}{:02x}", FINISHES[k.finish as usize - 1], k.tint[0], k.tint[1], k.tint[2]);
    plain(&name, Role::Wall, Material::Concrete, k.finish, k.tint, k.joint)
}

/// 名前の一部が known にあれば、その外観。なければ、common から番号 i ごとに選ぶ。
pub fn choose(known: &[(&str, Skin)], common: &[Skin], name: &str, i: usize) -> Skin {
    known.iter().find(|k| name.contains(k.0)).map_or_else(|| common[(pick(i, 77) * common.len() as f64) as usize], |k| k.1)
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

    /// 立体を1つの部材として置く。面がなければ何も置かない。
    pub fn lump(&mut self, ty: Id, s: &Soup, angle: f64) -> Option<Id> {
        let (mid, shape) = s.shape(angle)?;
        let id = self.b.doc.new_id();
        self.b.items.push((id, Some(Item::Asset(Asset { name: self.name.into(), content: Content::Shape(shape.into()) }))));
        let at = self.b.point((mid * 1000.0).round());
        Some(self.b.add(ty, Body::Mesh { at, angle: angle.to_degrees(), flip: false, shape: id, cuts: vec![] }))
    }

    /// 上から見た画像を貼った地形を置く。slot は、立体に入れた素材の番号。
    pub fn drape(&mut self, name: &str, sheet: Sheet, slot: u8) {
        let mut asset = |content: Content| {
            let id = self.b.doc.new_id();
            self.b.items.push((id, Some(Item::Asset(Asset { name: name.into(), content }))));
            id
        };
        let base = asset(Content::Texture(sheet.image.into()));
        let shapes: Vec<(DVec3, Id)> = sheet.tiles.into_iter().map(|(mid, s)| (mid, asset(Content::Shape(s.into())))).collect();
        let white = Some([255; 3]);
        let images = Images { base: Some(base), ..Default::default() };
        let paint = Paint { name: name.into(), slot, rgb: white, choice: paint::PLAIN, tint: white, rough: Some(0.95), metal: Some(0.0), images: Some(images) };
        let id = self.b.doc.new_id();
        self.b.items.push((id, Some(Item::Paint(paint))));
        let ty = self.ty(plain(name, Role::Site, Material::Concrete, 14, [92, 108, 66], METAL));
        for (mid, shape) in shapes {
            let at = self.b.point((mid * 1000.0).round());
            self.b.add(ty, Body::Mesh { at, angle: 0.0, flip: false, shape, cuts: vec![] });
        }
    }

    /// 部材の集まり members に、時刻に合わせた動きを付ける
    pub fn motion(&mut self, name: &str, members: Vec<Id>, poses: Vec<Pose>) {
        if !members.is_empty() {
            let id = self.b.doc.new_id();
            self.b.items.push((id, Some(Item::Motion(Motion { name: name.into(), members, poses }))));
        }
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
        let rail = self.ty(part("ガードレール", Part::Guardrail, Part::Guardrail.info().size, None));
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
                Thing::Rail => rail,
            };
            let step = match t.of {
                Thing::Tree | Thing::Yard => 45.0,
                // 続けて並べるので、つなぎ目がずれないようにする
                Thing::Rail => 0.5,
                _ => 5.0,
            };
            self.b.object(id, (t.at * 1000.0).round(), snap(t.angle, step));
        }
    }
}

/// 商業ビルの、道路に面した壁から突き出す縦長の看板
pub fn signs(s: &mut Yard, land: &Land, plans: &[Plan]) {
    const TINTS: [[u8; 3]; 8] = [[196, 40, 36], [24, 78, 148], [232, 176, 30], [30, 120, 72], [236, 234, 228], [214, 92, 28], [40, 40, 44], [150, 36, 92]];
    let mut lots: Vec<Soup> = (0..TINTS.len()).map(|_| Soup::default()).collect();
    for (i, p) in plans.iter().enumerate() {
        let Body3::Faces(f) = &p.body else { continue };
        let tall = f.iter().flat_map(|f| &f.rings[0]).map(|q| q.z).fold(f64::MIN, f64::max);
        let size = crate::roof::area(&p.outline).abs();
        if !(12.0..56.0).contains(&tall) || !(60.0..1100.0).contains(&size) || pick(i, 51) < 0.35 {
            continue;
        }
        let ccw = crate::roof::area(&p.outline) > 0.0;
        for k in 0..p.outline.len() {
            let (mut a, mut b) = (p.outline[k], p.outline[(k + 1) % p.outline.len()]);
            if !ccw {
                (a, b) = (b, a);
            }
            let (d, l) = ((b - a).normalize_or_zero(), a.distance(b));
            let out = -d.perp();
            if l < 6.0 || land.roads.of((a + b) / 2.0 + out * 2.0) != Some(Use::Walk) {
                continue;
            }
            let n = i * 31 + k;
            let own = &mut lots[(pick(n, 52) * TINTS.len() as f64) as usize];
            let (wide, z0) = (0.9 + 0.5 * pick(n, 53), 4.8);
            let z1 = z0 + (tall - z0 - 2.0) * (0.45 + 0.5 * pick(n, 54));
            let at = a + d * if pick(n, 55) < 0.5 { 0.6 } else { l - 0.6 };
            own.block(at.extend(0.0), out, DVec3::new(0.35, -0.16, z0), DVec3::new(0.35 + wide, 0.16, z1), BASE);
            // 文字に見える、明るい四角
            let step = wide * 0.95;
            for j in 0..((z1 - z0) / step) as usize {
                if pick(n * 64 + j, 56) < 0.8 {
                    let z = z1 - (j as f64 + 0.85) * step;
                    own.block(at.extend(0.0), out, DVec3::new(0.35 + wide * 0.2, -0.175, z), DVec3::new(0.35 + wide * 0.8, 0.175, z + step * 0.62), if pick(n, 57) < 0.5 { PAPER } else { WHITE });
                }
            }
            break;
        }
    }
    for (c, m) in TINTS.iter().zip(&lots) {
        let id = s.ty(plain(&format!("看板 {:02x}{:02x}{:02x}", c[0], c[1], c[2]), Role::Wall, Material::Panel, 41, *c, [0.0; 2]));
        s.spread(id, m);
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
