//! 押し出しでは作れない形を、幾何カーネル（crates/kernel）で彫り出して見本に置く。長さは mm。

use super::Kit;
use crate::asset::{Asset, Content, Shape3};
use crate::doc::{Body, Id, Item};
use crate::geometry::BASE;
use bim_kernel::{Body as Block, Cap, Op, mm};
use glam::DVec3;
use std::collections::HashMap;

pub type P2 = [f64; 2];

fn point(p: [f64; 3]) -> [i64; 3] {
    p.map(mm)
}

/// 座標軸に平行な直方体。part は、どの立体の面かを後で見分けるための番号。
pub fn cuboid(part: u32, lo: [f64; 3], hi: [f64; 3]) -> Block {
    Block::cuboid(part, point(lo), point(hi)).expect("見本の直方体")
}

/// 断面 ring を axis の向きに押し出した立体。
/// 断面の座標は、axis が 0 なら (y, z)、1 なら (z, x)、2 なら (x, y)。
pub fn prism(part: u32, axis: usize, ring: &[P2], from: f64, to: f64) -> Block {
    let ring: Vec<[i64; 2]> = ring.iter().map(|p| p.map(mm)).collect();
    Block::prism(part, axis, &[ring], Cap::At(mm(from)), Cap::At(mm(to))).expect("見本の柱体")
}

/// 2つの四角形 a と b を結ぶ立体。奥へ向かって広がる窓などに使う。a と b の角は、同じ順に並べる。
pub fn funnel(part: u32, a: [[f64; 3]; 4], b: [[f64; 3]; 4]) -> Block {
    let points: Vec<[i64; 3]> = a.iter().chain(&b).map(|p| point(*p)).collect();
    let mut tris = vec![[0, 2, 1], [0, 3, 2], [4, 5, 6], [4, 6, 7]];
    for i in 0..4u32 {
        let j = (i + 1) % 4;
        tris.extend([[i, j, j + 4], [i, j + 4, i + 4]]);
    }
    let raw = Block::mesh(part, &points, &tris).expect("見本の窓");
    // 丸めで折れた面を1枚に戻す
    raw.flatten().map(|a| a.body).unwrap_or(raw)
}

/// 円周の点。始めと終わりの角度は度。
pub fn arc(c: P2, r: P2, from: f64, to: f64, n: usize) -> Vec<P2> {
    (0..=n).map(|i| (from + (to - from) * i as f64 / n as f64).to_radians()).map(|a| [c[0] + r[0] * a.cos(), c[1] + r[1] * a.sin()]).collect()
}

pub fn cut(whole: &Block, tools: &[Block]) -> Block {
    whole.subtract(tools).expect("見本の引き算")
}

pub fn join(a: &Block, b: &Block) -> Block {
    a.combine(b, Op::Union).expect("見本の足し算")
}

/// 彫り出した形。何か所にも置ける。
#[derive(Clone, Copy)]
pub struct Form {
    asset: Id,
    /// 作ったときの座標での中心
    center: DVec3,
}

impl Kit<'_, '_> {
    /// 立体を登録する。mat は、面がどの立体から来たか（part）で素材の番号を決める。
    pub fn form(&mut self, block: &Block, mat: impl Fn(u32) -> u8) -> Form {
        let shell = block.shell().expect("見本の立体が閉じていない");
        let m = shell.mesh().expect("見本の立体を三角形に分けられない");
        let (lo, hi) = m.pos.iter().map(|p| DVec3::from(*p)).fold((DVec3::MAX, DVec3::MIN), |(l, h), p| (l.min(p), h.max(p)));
        let mid = (lo + hi) / 2.0;
        let mut s = Shape3::default();
        // 素材の境目では、頂点を分ける
        let mut made: HashMap<(u32, u8), u32> = HashMap::new();
        for (t, f) in m.tris.iter().zip(&m.face) {
            let k = mat(shell.faces[*f as usize].origin.part);
            for v in t {
                let i = *made.entry((*v, k)).or_insert_with(|| {
                    s.pos.push((DVec3::from(m.pos[*v as usize]) - mid).as_vec3().into());
                    s.mat.push(k);
                    s.pos.len() as u32 - 1
                });
                s.idx.push(i);
            }
        }
        if s.mat.iter().all(|m| *m == BASE) {
            s.mat.clear();
        }
        let asset = self.b.doc.new_id();
        self.b.items.push((asset, Some(Item::Asset(Asset { name: "見本の立体".into(), content: Content::Shape(s.into()) }))));
        Form { asset, center: mid * 1000.0 }
    }

    /// 登録した立体を、作ったときの座標から by だけずらして置く
    pub fn set(&mut self, name: &str, f: Form, by: DVec3) {
        let id = self.id(name);
        let at = self.b.point(((f.center + by) * 10.0).round() / 10.0);
        self.b.add(id, Body::Mesh { at, angle: 0.0, flip: false, shape: f.asset, cuts: vec![] });
    }

    /// 1か所だけに置く立体
    pub fn carve(&mut self, name: &str, block: &Block, mat: impl Fn(u32) -> u8) {
        let f = self.form(block, mat);
        self.set(name, f, DVec3::ZERO);
    }
}
