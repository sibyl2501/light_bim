//! 街の外側に並べる、想像の建物。範囲の外が平らな地面だけになるのを防ぐための背景で、実在の建物ではない。
//! 直方体だけを置き、窓と色は trace.wgsl の block_face が計算する。

use crate::derive::Model;
use crate::geometry::{self, Kind};
use crate::scene::{self, Instance};
use glam::{Vec2, Vec3};
use std::collections::{HashMap, HashSet};

/// 範囲の外の街並み
pub const NONE: u32 = 0;
/// 低い建物の街並みと、高い建物の街並み
pub const LOW: u32 = 1;
pub const HIGH: u32 = 2;

/// 建物の範囲を調べる区画の幅（m）
const CELL: f32 = 20.0;
/// 範囲の端からの距離と、その内側での敷地の間隔（m）。遠いほど粗くして、数を抑える。
const RINGS: [(f32, f32); 3] = [(900.0, 34.0), (2400.0, 62.0), (5200.0, 135.0)];

/// 0〜1 の、位置と種類で決まる乱数
fn pick(x: i32, y: i32, k: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77) ^ k.wrapping_mul(0xC2B2_AE3D);
    h = (h ^ h >> 15).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ h >> 12).wrapping_mul(0x297A_2D39);
    (h ^ h >> 15) as f32 / u32::MAX as f32
}

/// 部材のある区画。穴や中庭も、縦と横の両方で部材に挟まれていれば、範囲の内側とみなす。
struct Area {
    rows: HashMap<i32, (i32, i32)>,
    cols: HashMap<i32, (i32, i32)>,
    lo: Vec2,
    hi: Vec2,
}

impl Area {
    /// 部材の範囲を区画に記録し、行と列ごとに、いちばん端の区画を求める
    fn new(list: &[Instance], model: &Model) -> Area {
        let mut cells: HashSet<(i32, i32)> = HashSet::new();
        let (mut lo, mut hi) = (Vec2::MAX, Vec2::MIN);
        let mut mark = |a: Vec2, b: Vec2| {
            (lo, hi) = (lo.min(a), hi.max(b));
            let (a, b) = ((a / CELL).floor().as_ivec2(), (b / CELL).floor().as_ivec2());
            for x in a.x..=b.x {
                cells.extend((a.y..=b.y).map(|y| (x, y)));
            }
        };
        for i in list {
            let (c, h) = (Vec3::from(i.center), i.world_half());
            // 広い地形は、外接する四角ではなく、三角形のある所だけを数える
            if !i.is_box() && h.x.max(h.y) > 2.0 * CELL && model.shape(i.shape).kind == Kind::Mesh {
                let s = model.shape(i.shape);
                let m = geometry::finest(s.kind, &s.params);
                let at = |k: u32| (i.quat() * Vec3::from(m.pos[k as usize]) + c).truncate();
                for t in m.idx.chunks_exact(3) {
                    let [p, q, r] = [at(t[0]), at(t[1]), at(t[2])];
                    mark(p.min(q).min(r), p.max(q).max(r));
                }
            } else {
                mark((c - h).truncate(), (c + h).truncate());
            }
        }
        let (mut rows, mut cols): (HashMap<i32, (i32, i32)>, HashMap<i32, (i32, i32)>) = Default::default();
        let grow = |e: &mut (i32, i32), v: i32| *e = (e.0.min(v), e.1.max(v));
        for (x, y) in cells {
            grow(rows.entry(y).or_insert((x, x)), x);
            grow(cols.entry(x).or_insert((y, y)), y);
        }
        Area { rows, cols, lo, hi }
    }

    /// a から b の四角が、範囲にかかるか
    fn meets(&self, a: Vec2, b: Vec2) -> bool {
        let (a, b) = ((a / CELL).floor().as_ivec2(), (b / CELL).floor().as_ivec2());
        let within = |m: &HashMap<i32, (i32, i32)>, k: i32, v: i32| m.get(&k).is_some_and(|r| (r.0..=r.1).contains(&v));
        (a.x..=b.x).any(|x| (a.y..=b.y).any(|y| within(&self.rows, y, x) && within(&self.cols, x, y)))
    }
}

/// 建物の範囲の中心 x、y と、中心から角までの長さ（m）
pub fn core(list: &[Instance]) -> [f32; 4] {
    let (lo, hi) = list.iter().fold((Vec2::MAX, Vec2::MIN), |(l, h), i| {
        let (c, r) = (Vec3::from(i.center).truncate(), i.world_half().truncate());
        (l.min(c - r), h.max(c + r))
    });
    let mid = (lo + hi) / 2.0;
    [mid.x, mid.y, (hi - lo).length() / 2.0, 0.0]
}

/// 建物の範囲に合う種類。300m 以上に広がる街並みなら、いちばん高い建物に合わせて選び、小さな敷地では置かない。
pub fn suggest(list: &[Instance]) -> u32 {
    if list.is_empty() || core(list)[2] < 150.0 {
        return NONE;
    }
    let (lo, hi) = list.iter().map(|i| (i.center[2] - i.world_half().z, i.center[2] + i.world_half().z)).fold((f32::MAX, f32::MIN), |a, b| (a.0.min(b.0), a.1.max(b.1)));
    if hi - lo > 60.0 { HIGH } else { LOW }
}

/// 高さ（m）。r は 0〜1 の乱数、hill は、その辺りに高い建物が集まる度合い（0〜1）。
fn tall(kind: u32, r: f32, hill: f32) -> f32 {
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    // r の区切りは、建物の数の割合に当たる。低い街では、86% が 5.5〜9.5m、12% が 11〜24m、残りの 2% が 26〜42m になる。
    if kind == LOW {
        return match r {
            r if r < 0.86 => lerp(5.5, 9.5, r / 0.86),
            r if r < 0.98 => lerp(11.0, 24.0, (r - 0.86) / 0.12),
            _ => lerp(26.0, 42.0, (r - 0.98) / 0.02),
        };
    }
    let h = match r {
        r if r < 0.45 => lerp(9.0, 22.0, r / 0.45),
        r if r < 0.86 => lerp(22.0, 45.0, (r - 0.45) / 0.41),
        r if r < 0.98 => lerp(45.0, 85.0, (r - 0.86) / 0.12),
        _ => lerp(85.0, 150.0, (r - 0.98) / 0.02),
    };
    h * lerp(0.55, 1.15, hill)
}

/// 範囲の外に、敷地の地面の高さに合わせて建物を並べる。敷地がなければ、地面の高さは ground。
pub fn beyond(kind: u32, list: &[Instance], model: &Model, ground: f32) -> Vec<Instance> {
    let site = list.iter().filter(|i| i.category() == crate::derive::GROUND);
    let site = site.map(|i| (i.half[0] * i.half[1], if i.is_box() { i.center[2] + i.half[2] } else { i.center[2] - i.half[2] }));
    around(kind, list, model, site.max_by(|a, b| a.0.total_cmp(&b.0)).map_or(ground, |b| b.1))
}

/// 範囲の外に建物を並べる。base は地面の高さ。
fn around(kind: u32, list: &[Instance], model: &Model, base: f32) -> Vec<Instance> {
    let area = Area::new(list, model);
    let mut out = vec![];
    let mut from = 0.0;
    for (n, (to, step)) in RINGS.into_iter().enumerate() {
        let (a, b) = (((area.lo - to) / step).floor().as_ivec2(), ((area.hi + to) / step).ceil().as_ivec2());
        for x in a.x..=b.x {
            for y in a.y..=b.y {
                let k = |i: u32| pick(x, y, i + n as u32 * 16);
                // 数区画ごとに道を通し、空き地も残す
                if x.rem_euclid(6) == 0 || y.rem_euclid(4) == 0 || k(0) < 0.07 {
                    continue;
                }
                let at = (Vec2::new(x as f32, y as f32) + 0.5 + (Vec2::new(k(1), k(2)) - 0.5) * 0.12) * step;
                // 範囲の端からの距離が、この帯に入る所だけに建てる
                let gap = (area.lo - at).max(at - area.hi).max(Vec2::ZERO).length();
                if gap > to || n > 0 && gap <= from {
                    continue;
                }
                // 高い建物は、数百mごとの中心に集まる
                let far = (at / 420.0).floor().as_ivec2();
                let hill = pick(far.x, far.y, 7);
                let h = tall(kind, k(3), hill);
                let mut half = Vec2::new(0.30 + 0.15 * k(4), 0.30 + 0.15 * k(5)) * step;
                if kind == LOW && h < 10.0 && n == 0 {
                    half *= 0.55;
                }
                if area.meets(at - half - 8.0, at + half + 8.0) {
                    continue;
                }
                // 地面の起伏で浮いて見えないように、少し埋める
                let sink = 2.0;
                out.push(Instance { center: [at.x, at.y, base + (h - sink) / 2.0], shape: 0, half: [half.x, half.y, (h + sink) / 2.0], style: scene::BOX, rot: [0.0, 0.0, 0.0, 1.0] });
            }
        }
        from = to;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 住宅の敷地では置かず、街並みでは、高さに合わせて選ぶ
    #[test]
    fn town_is_offered_only_for_wide_sites() {
        let b = |x: f32, h: f32| Instance { center: [x, 0.0, h / 2.0], shape: 0, half: [10.0, 10.0, h / 2.0], style: scene::BOX, rot: [0.0, 0.0, 0.0, 1.0] };
        assert_eq!(suggest(&[]), NONE);
        assert_eq!(suggest(&[b(0.0, 9.0), b(40.0, 9.0)]), NONE);
        assert_eq!(suggest(&[b(0.0, 9.0), b(400.0, 20.0)]), LOW);
        assert_eq!(suggest(&[b(0.0, 9.0), b(400.0, 120.0)]), HIGH);
    }

    /// 範囲の内側と、すぐ外側には置かない。中庭も内側とみなす。
    #[test]
    fn blocks_stay_outside_the_site() {
        let wall = |x: f32, y: f32, w: f32, d: f32| Instance { center: [x, y, 5.0], shape: 0, half: [w, d, 5.0], style: scene::BOX, rot: [0.0, 0.0, 0.0, 1.0] };
        // 中庭を囲む4棟
        let list = [wall(0.0, 150.0, 160.0, 10.0), wall(0.0, -150.0, 160.0, 10.0), wall(150.0, 0.0, 10.0, 160.0), wall(-150.0, 0.0, 10.0, 160.0)];
        for kind in [LOW, HIGH] {
            let town = around(kind, &list, &Model::default(), 0.0);
            assert!((4_000..40_000).contains(&town.len()), "{}棟", town.len());
            for t in &town {
                let (dx, dy) = (t.center[0].abs() - t.half[0], t.center[1].abs() - t.half[1]);
                assert!(dx.max(dy) > 160.0, "範囲の内側にある：{:?}", t.center);
            }
        }
    }
}
