//! 仕上げと内装、家具、周りの環境まで入った見本の建物。長さは mm。
//! 躯体だけの見本（frames.rs）を土台にして、外装や内装を重ねるものもある。

pub mod around;
pub mod frames;
mod chapel;
mod house;
mod library;
mod museum;
mod solid;
mod tower;
mod town;
mod types;

use crate::build::{Builder, Template, corners};
use crate::doc::*;
use crate::roof;
use glam::{DVec2, DVec3};
use std::collections::HashMap;
pub use types::types;

/// 部材を名前で置くための型
pub struct Kit<'a, 'b> {
    pub b: &'b mut Builder<'a>,
    ty: &'b HashMap<String, Id>,
}

/// 開口の一覧で使う短い書き方。look は (枠の色, ガラスの種類)。
fn hole(at: f64, sill: f64, w: f64, h: f64, fill: Fill, look: (usize, usize)) -> Opening {
    Opening { at, sill, w, h, fill, flip: set_fitting_look(0, look.0, look.1) }
}

fn p(x: f64, y: f64) -> DVec2 {
    DVec2::new(x, y)
}

impl Kit<'_, '_> {
    pub fn id(&self, name: &str) -> Id {
        self.ty.get(name).copied().unwrap_or_else(|| panic!("見本の符号「{name}」がない"))
    }

    /// 部品を置く。angle は度で、0 のとき背面が +y を向く。
    fn put(&mut self, name: &str, x: f64, y: f64, z: f64, angle: f64) {
        let id = self.id(name);
        self.b.object(id, DVec3::new(x, y, z), angle);
    }

    /// 水平な長方形の板。z は上面の高さ。
    fn flat(&mut self, name: &str, a: DVec2, b: DVec2, z: f64) {
        let id = self.id(name);
        self.b.slab(id, a.min(b).extend(z), corners(a, b), DVec2::ZERO);
    }

    /// 穴のある水平な板
    fn plate(&mut self, name: &str, outline: &[DVec2], holes: &[Vec<DVec2>], z: f64) {
        let id = self.id(name);
        let at = self.b.point(outline[0].extend(z));
        let ring = |r: &[DVec2]| r.iter().map(|q| [(q.x * 10.0).round() / 10.0, (q.y * 10.0).round() / 10.0]).collect();
        self.b.add(id, Body::Slab { at, outline: ring(outline), holes: holes.iter().map(|h| ring(h)).collect(), slope: [0.0, 0.0] });
    }

    fn bar(&mut self, name: &str, a: DVec3, b: DVec3) {
        let id = self.id(name);
        self.b.member(id, a, b);
    }

    fn wall(&mut self, name: &str, a: DVec2, b: DVec2, z: (f64, f64), openings: Vec<Opening>) {
        let id = self.id(name);
        self.b.wall(id, a.extend(z.0), b, z.1, openings);
    }

    /// 柱や梁と取り合わない壁。基準線を壁の外へ離し、壁だけを元の位置に戻して描く。
    fn free(&mut self, name: &str, a: DVec2, b: DVec2, z: (f64, f64), openings: Vec<Opening>) {
        // 壁から基準線までの距離（mm）
        const AWAY: f64 = 260.0;
        let n = (b - a).normalize_or_zero().perp() * AWAY;
        self.shifted(name, a - n, b - n, z, openings, AWAY, 0.0, false);
    }

    #[allow(clippy::too_many_arguments)]
    fn shifted(&mut self, name: &str, a: DVec2, b: DVec2, z: (f64, f64), openings: Vec<Opening>, offset: f64, bulge: f64, attach: bool) {
        let id = self.id(name);
        let (pa, pb, top) = (self.b.point(a.extend(z.0)), self.b.point(b.extend(z.0)), self.b.point(a.extend(z.1)));
        self.b.add(id, Body::Wall { a: pa, b: pb, top, offset, openings, bulge, attach, lean: 0.0 });
    }

    /// 輪郭（反時計回り）に沿って一周する壁。角は留めになる。開口の位置は、輪郭の角から測る。
    fn around(&mut self, name: &str, ring: &[DVec2], z: (f64, f64), openings: Vec<Vec<Opening>>, attach: bool) {
        // 壁から基準線までの距離（mm）
        const AWAY: f64 = 260.0;
        let out = roof::expand(ring, AWAY);
        let mut list = openings.into_iter();
        for i in 0..ring.len() {
            let mut holes = list.next().unwrap_or_default();
            // 角が直角なので、基準線は両端で AWAY だけ長い
            holes.iter_mut().for_each(|o| o.at += AWAY);
            self.shifted(name, out[i], out[(i + 1) % ring.len()], z, holes, AWAY, 0.0, attach);
        }
    }

    fn rail(&mut self, a: DVec2, b: DVec2, z: f64, style: u8) {
        let id = self.id("手すり");
        let (a, b) = (self.b.point(a.extend(z)), self.b.point(b.extend(z)));
        self.b.add(id, Body::Railing { a, b, bulge: 0.0, style });
    }

    /// カーテンウォール。u は方立の間隔、v は無目の間隔。
    fn glass(&mut self, name: &str, a: DVec2, b: DVec2, z: (f64, f64), u: f64, v: f64) {
        let id = self.id(name);
        let (pa, pb, top) = (self.b.point(a.extend(z.0)), self.b.point(b.extend(z.0)), self.b.point(a.extend(z.1)));
        self.b.add(id, Body::Curtain { a: pa, b: pb, top, offset: 0.0, bulge: 0.0, u, v });
    }

    /// 構図を1つ、視点として保存する。eye は m、yaw と pitch は度。
    fn shot(&mut self, name: &str, eye: [f32; 3], yaw: f32, pitch: f32, set: impl FnOnce(&mut crate::render::Settings)) {
        let mut s = crate::render::Settings { samples: 128, clouds: 0.45, ..Default::default() };
        set(&mut s);
        let id = self.b.doc.new_id();
        let level = self.b.doc.data.sorted_levels().first().map_or(0, |l| l.0);
        self.b.items.push((id, Some(Item::Scenery(Scenery { name: name.into(), eye, yaw: yaw.to_radians(), pitch: pitch.to_radians(), hidden: 0, range: 0, level, shot: Some(s) }))));
    }

    fn room(&mut self, level: Id, name: &str, a: DVec2, b: DVec2, ceiling: f64) {
        let id = self.b.doc.new_id();
        let outline = corners(a, b).into_iter().map(Into::into).collect();
        self.b.items.push((id, Some(Item::Room(Room { level, name: name.into(), outline, ceiling, ..Room::default() }))));
    }
}

/// 躯体の符号の見た目を、仕上げ付きの見本に合わせて直す
pub fn dress(t: Template, list: &mut [Type]) {
    for y in list {
        let n = y.name.as_str();
        match t {
            Template::Office if ["C1", "C2", "G1", "G2", "B1", "EW25", "W18", "S18"].contains(&n) => y.finish = 2,
            Template::HighRise if n.starts_with("SC") || n.starts_with("SG") || n.starts_with("SB") || n.starts_with("SV") => {
                (y.finish, y.tint) = (1, Some([206, 208, 210]));
            }
            // 平屋は、黒い板張りの外壁と、薄い金属の屋根にする
            Template::Home if n == "外壁 白い塗り壁 150" => (y.finish, y.tint) = (20, Some([52, 47, 43])),
            Template::Home | Template::Villa if n == "ウッドデッキ" => (y.finish, y.tint) = (4, Some([150, 110, 76])),
            Template::Spiral if n == "CW1 アルミ" => (y.finish, y.inner) = (2, 3),
            Template::Spiral if n == "C3 円柱" => y.finish = 1,
            Template::Spiral if n.starts_with("SG") || n.starts_with("SB") => (y.finish, y.tint) = (1, Some([206, 208, 210])),
            Template::Office | Template::HighRise | Template::Spiral if n == "手すり" => {}
            _ => {}
        }
    }
}

/// 見本の部材を作る
pub fn raise(t: Template, b: &mut Builder, ty: &HashMap<String, Id>, z: &[f64]) {
    match t {
        Template::Home => house::finish_home(&mut Kit { b, ty }, z),
        Template::Villa => house::villa(&mut Kit { b, ty }, z),
        Template::Office => {
            frames::concrete(b, ty, z);
            town::office(&mut Kit { b, ty }, z);
        }
        Template::HighRise => {
            frames::tower(b, ty, z);
            tower::high_rise(&mut Kit { b, ty }, z);
        }
        Template::Spiral => {
            frames::twisted(b, ty, z);
            tower::spiral(&mut Kit { b, ty }, z);
        }
        Template::Museum => museum::museum(&mut Kit { b, ty }, z),
        Template::Chapel => chapel::chapel(&mut Kit { b, ty }, z),
        Template::Library => library::library(&mut Kit { b, ty }, z),
        _ => {}
    }
}
