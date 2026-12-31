//! 形を、光線の計算で使う三角形と階層に直す。面の向きを24ビットに収める処理もここにある。

use super::bvh::{self, Node};
use crate::geometry::{self, Kind};
use crate::model::Shape;
use crate::parts::Part;
use glam::{Vec2, Vec3};

/// 三角形1つ。1つ目の頂点 v と、そこから残りの2点への差 e1、e2 で表す（交差の計算にそのまま使える）。
/// mat の下位8ビットが素材の番号、残りの24ビットが頂点 v での法線。p1、p2 は残りの2点での法線。
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub(super) struct Triangle {
    pub(super) v: [f32; 3],
    pub(super) mat: u32,
    pub(super) e1: [f32; 3],
    pub(super) p1: u32,
    pub(super) e2: [f32; 3],
    pub(super) p2: u32,
}

/// 計算するときの1つの形状：階層と三角形と、画像の上での位置。
/// 階層は CPU と、専用の回路を使わない GPU の計算で使う。要らないときは空にする（pack の tree）。
pub(super) type Mesh = (Vec<Node>, Vec<Triangle>, Vec<[f32; 2]>);

/// 芝の1区画の三角形の数
pub(super) fn lawn_size() -> usize {
    static SIZE: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *SIZE.get_or_init(|| pack(&crate::foliage::lawn(), true).1.len())
}

/// 形 s を、光線の計算で使う形にする。tree は、階層も作るか。
pub(super) fn mesh(s: &Shape, tree: bool) -> Mesh {
    let made = plant(s).unwrap_or_else(|| geometry::finest(s.kind, &s.params));
    // 取り込んだ木は、葉の塊の表面に葉を付ける
    pack(&if s.kind == Kind::Mesh { crate::foliage::clothe(made) } else { made }, tree)
}

/// 植栽なら、葉を1枚ずつ作った形
pub(super) fn plant(s: &Shape) -> Option<geometry::Mesh> {
    let part = (s.kind == Kind::Part).then(|| Part::from_u8(s.params[3] as u8)).flatten()?;
    crate::foliage::grow(part, s.params[0] / 2.0, s.params[1] / 2.0, s.params[2])
}

/// 形 s に、作図用の形 built とは別の、レンダリング用の細かい形があるか。
/// 細かい形を作るには時間がかかるので、有無だけを知りたいときは detailed の代わりに使う。
pub fn has_detail(s: &Shape, built: &geometry::Mesh) -> bool {
    match s.kind {
        Kind::Part => Part::from_u8(s.params[3] as u8).is_some_and(crate::foliage::grows),
        Kind::Mesh => crate::asset::find(&s.params[3..7]).is_some_and(|m| m.coarse.is_some()) || crate::foliage::bare(built),
        _ => false,
    }
}

/// レンダリングで、作図用の形 built の代わりに使う細かい形。同じ形を使うなら None。
pub fn detailed(s: &Shape, built: &geometry::Mesh) -> Option<geometry::Mesh> {
    let made = match s.kind {
        Kind::Part => plant(s)?,
        Kind::Mesh => crate::foliage::clothe(geometry::finest(s.kind, &s.params)),
        _ => return None,
    };
    (made.triangles() != built.triangles()).then_some(made)
}

/// 三角形を、計算用の並びにする。tree なら階層も作り、三角形を階層の順に並べる。
pub(super) fn pack(m: &geometry::Mesh, tree: bool) -> Mesh {
    let p = |i: u32| Vec3::from(m.pos[i as usize]);
    let list: Vec<[u32; 3]> = m.idx.chunks_exact(3).map(|t| [t[0], t[1], t[2]]).filter(|t| (p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0])).length_squared() > 1e-16).collect();
    let (nodes, order) = if tree {
        let boxes: Vec<_> = list.iter().map(|t| {
            let [a, b, c] = t.map(p);
            (a.min(b).min(c), a.max(b).max(c))
        }).collect();
        bvh::build(&boxes, 3)
    } else {
        (vec![], (0..list.len() as u32).collect())
    };
    // 折れ目の浅い辺では、隣の面と向きを平均して、曲面を滑らかに見せる
    let flat: Vec<Vec3> = list.iter().map(|t| {
        let [a, b, c] = t.map(p);
        (b - a).cross(c - a)
    }).collect();
    let unit: Vec<Vec3> = flat.iter().map(|n| n.normalize_or_zero()).collect();
    // 頂点ごとの面の一覧を、1本の並びに詰める。頂点の数だけ小さな配列を作るより速い。
    let mut start = vec![0u32; m.pos.len() + 1];
    list.iter().flatten().for_each(|v| start[*v as usize + 1] += 1);
    for i in 1..start.len() {
        start[i] += start[i - 1];
    }
    let (mut around, mut next) = (vec![0u32; list.len() * 3], start.clone());
    for (n, t) in list.iter().enumerate() {
        for v in t {
            around[next[*v as usize] as usize] = n as u32;
            next[*v as usize] += 1;
        }
    }
    let smooth = |n: usize, v: u32| {
        let own = unit[n];
        let near = &around[start[v as usize] as usize..start[v as usize + 1] as usize];
        let sum: Vec3 = near.iter().map(|k| *k as usize).filter(|k| unit[*k].dot(own) > 0.77).map(|k| flat[k]).sum();
        pack_normal(sum.normalize_or(own))
    };
    let tris = order.iter().map(|i| {
        let t = list[*i as usize];
        let [a, b, c] = t.map(p);
        let mat = m.mat.get(t[0] as usize).copied().unwrap_or(0) as u32;
        // 向きを持つ形では、そのまま使う
        let n = t.map(|v| m.normal.get(v as usize).copied().unwrap_or_else(|| smooth(*i as usize, v)));
        Triangle { v: a.into(), mat: mat | n[0] << 8, e1: (b - a).into(), p1: n[1], e2: (c - a).into(), p2: n[2] }
    }).collect();
    let uv = if m.uv.is_empty() { vec![] } else { order.iter().flat_map(|i| list[*i as usize]).map(|v| m.uv[v as usize]).collect() };
    (nodes, tris, uv)
}

/// 向きを24ビットに収める（八面体に展開した位置を12ビットずつ）
pub fn pack_normal(n: Vec3) -> u32 {
    let k = n.abs().element_sum().max(1e-9);
    let mut p = Vec2::new(n.x, n.y) / k;
    if n.z < 0.0 {
        let sign = |v: f32| if v >= 0.0 { 1.0 } else { -1.0 };
        p = Vec2::new((1.0 - p.y.abs()) * sign(p.x), (1.0 - p.x.abs()) * sign(p.y));
    }
    let q = |v: f32| ((v * 0.5 + 0.5) * 4095.0).round() as u32;
    q(p.x) | q(p.y) << 12
}

/// pack_normal で収めた向きを、左右に反転する
pub fn mirror_normal(v: u32) -> u32 {
    let mut p = Vec2::new((v & 4095) as f32, (v >> 12 & 4095) as f32) / 4095.0 * 2.0 - 1.0;
    let z = 1.0 - p.x.abs() - p.y.abs();
    if z < 0.0 {
        let sign = |v: f32| if v >= 0.0 { 1.0 } else { -1.0 };
        p = Vec2::new((1.0 - p.y.abs()) * sign(p.x), (1.0 - p.x.abs()) * sign(p.y));
    }
    pack_normal(Vec3::new(-p.x, p.y, z).normalize_or(Vec3::Z))
}
