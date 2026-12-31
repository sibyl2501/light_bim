//! 照明器具を光源に直し、場所ごとに、そこを明るく照らす照明を選ぶ。

use super::bvh::{self, Node};
use crate::geometry::{LAMP, LAMP_WHITE};
use crate::palette::LOOKS;
use crate::parts::Part;
use glam::Vec3;
use rayon::prelude::*;
use std::collections::HashMap;

/// 照明1つ。中心 at、半径 r の丸い面として扱う。
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub(super) struct Light {
    pub(super) at: [f32; 3],
    pub(super) r: f32,
    pub(super) normal: [f32; 3],
    pub(super) glow: f32,
    pub(super) rgb: [f32; 3],
    pub(super) pad: f32,
}

/// 1区画に入れる照明の数の上限と、この数までは区画に分けない照明の数
pub(super) const NEAR: usize = 24;
pub(super) const FEW: usize = 32;

/// 区画の数の上限と、区画の高さ（m）
pub(super) const CELLS: f32 = 65_536.0;
pub(super) const STEP: f32 = 4.0;
/// 照明を探すときの、大きな区画の幅（m）
pub(super) const BLOCK: f32 = 48.0;

/// 照明 l が、a から b までの区画を照らす明るさの目安
pub(super) fn shine(l: &Light, a: Vec3, b: Vec3) -> f32 {
    let p = Vec3::from(l.at);
    let far = p.distance_squared(p.clamp(a, b)).max(4.0);
    // 下を向いた照明は、それより上を照らさず、真横に近い向きには弱い
    let used = if l.normal[2] < -0.5 { ((p.z - a.z) / far.sqrt()).clamp(0.0, 1.0) } else { 1.0 };
    used * l.glow * l.r * l.r / far
}

/// 照明を近いものどうしでまとめた階層。暗いまとまりは、中の照明を1つずつ調べずに除ける。
pub(super) struct Lamps<'a> {
    lights: &'a [Light],
    nodes: Vec<Node>,
    order: Vec<u32>,
    /// 節ごとの、最も強い照明の強さと、下を向いた照明だけかどうか
    most: Vec<(f32, bool)>,
}

impl Lamps<'_> {
    pub(super) fn new(lights: &[Light]) -> Lamps<'_> {
        let points: Vec<(Vec3, Vec3)> = lights.iter().map(|l| (l.at.into(), l.at.into())).collect();
        let (nodes, order) = bvh::build(&points, 8);
        let mut most = vec![(0.0, true); nodes.len()];
        // 子の番号は親より大きいので、後ろから求める
        for (n, k) in nodes.iter().enumerate().rev() {
            let first = k.first as usize;
            let join = |a: (f32, bool), b: (f32, bool)| (a.0.max(b.0), a.1 && b.1);
            most[n] = if k.count == 0 {
                join(most[first], most[first + 1])
            } else {
                order[first..first + k.count as usize].iter().map(|i| &lights[*i as usize]).map(|l| (l.glow * l.r * l.r, l.normal[2] < -0.5)).fold((0.0, true), join)
            };
        }
        Lamps { lights, nodes, order, most }
    }

    /// 節 n の照明が、a から b までの区画を照らす明るさの上限（shine がこれを超えることはない）
    fn limit(&self, n: usize, a: Vec3, b: Vec3) -> f32 {
        let (lo, hi) = (Vec3::from(self.nodes[n].min), Vec3::from(self.nodes[n].max));
        let far = (lo - b).max(a - hi).max(Vec3::ZERO).length_squared().max(4.0);
        let (most, down) = self.most[n];
        let used = if down { ((hi.z - a.z) / far.sqrt()).clamp(0.0, 1.0) } else { 1.0 };
        used * most / far
    }

    /// a から b までの区画を明るく照らす照明を、全体から明るい順に NEAR 個選ぶ
    pub(super) fn brightest(&self, a: Vec3, b: Vec3) -> Vec<u32> {
        let mut best: Vec<(f32, u32)> = Vec::with_capacity(NEAR + 1);
        let mut stack = vec![(f32::MAX, 0)];
        while let Some((limit, n)) = stack.pop() {
            if best.len() == NEAR && limit <= best[NEAR - 1].0 {
                continue;
            }
            let k = self.nodes[n];
            let first = k.first as usize;
            if k.count == 0 {
                // 明るい方を先に調べると、もう一方を除きやすい
                let mut kids = [first, first + 1].map(|n| (self.limit(n, a, b), n));
                kids.sort_by(|a, b| a.0.total_cmp(&b.0));
                stack.extend(kids);
                continue;
            }
            for i in &self.order[first..first + k.count as usize] {
                let s = shine(&self.lights[*i as usize], a, b);
                let at = best.partition_point(|l| l.0 >= s);
                if at < NEAR {
                    best.insert(at, (s, *i));
                    best.truncate(NEAR);
                }
            }
        }
        best.into_iter().map(|l| l.1).collect()
    }
}

/// 空間を格子に分け、区画ごとに、そこを明るく照らす照明を NEAR 個まで選んだ表。
/// 街や高層ビルのように照明が多いとき、遠い照明や別の階の照明ばかりが選ばれて、画像が粗くなるのを防ぐ。
/// 並びは、横、縦、高さの区画の数、原点の x、y、z、区画の幅、区画の高さ（ここまで8つ）の後に、区画ごとの個数と照明の番号。
pub(super) fn nearby(lights: &[Light]) -> Vec<u32> {
    if lights.len() <= FEW {
        return vec![0; 8];
    }
    let (lo, hi) = lights.iter().fold((Vec3::MAX, Vec3::MIN), |(l, h), i| (l.min(i.at.into()), h.max(i.at.into())));
    let (lo, hi) = (lo - Vec3::new(40.0, 40.0, 10.0), hi + Vec3::new(40.0, 40.0, 1.0));
    let tall = STEP.max((hi.z - lo.z) / 80.0);
    let high = ((hi.z - lo.z) / tall).ceil();
    // 照明が少なければ、表も小さくする
    let most = (lights.len() as f32 * 16.0).clamp(1024.0, CELLS);
    let size = (((hi - lo).x * (hi - lo).y * high / most).sqrt()).max(6.0);
    let n = ((hi - lo) / Vec3::new(size, size, tall)).ceil().as_uvec3();
    let mut out = vec![n.x, n.y, n.z, lo.x.to_bits(), lo.y.to_bits(), lo.z.to_bits(), size.to_bits(), tall.to_bits()];
    // 照明を大きな区画に分けておき、近い所だけを調べる
    let block = |p: Vec3| ((p - lo) / Vec3::new(BLOCK, BLOCK, BLOCK * 0.6)).floor().as_ivec3();
    let mut blocks: HashMap<glam::IVec3, Vec<u32>> = HashMap::new();
    for (i, l) in lights.iter().enumerate() {
        blocks.entry(block(l.at.into())).or_default().push(i as u32);
    }
    let lamps = Lamps::new(lights);
    let cells: Vec<Vec<u32>> = (0..n.x * n.y * n.z).into_par_iter().map(|k| {
        let a = lo + Vec3::new((k % n.x) as f32, (k / n.x % n.y) as f32, (k / (n.x * n.y)) as f32) * Vec3::new(size, size, tall);
        let b = a + Vec3::new(size, size, tall);
        let mid = block((a + b) / 2.0);
        let pool: Vec<u32> = (-1..=1).flat_map(|x| (-1..=1).flat_map(move |y| (-1..=1).map(move |z| glam::IVec3::new(x, y, z)))).filter_map(|d| blocks.get(&(mid + d))).flatten().copied().collect();
        let mut cell = vec![NEAR as u32];
        if pool.len() < NEAR {
            // 近くだけでは足りないので、全体から選ぶ
            cell.extend(lamps.brightest(a, b));
        } else {
            let mut list: Vec<(f32, u32)> = pool.into_iter().map(|i| (shine(&lights[i as usize], a, b), i)).collect();
            list.select_nth_unstable_by(NEAR - 1, |a, b| b.0.total_cmp(&a.0));
            cell.extend(list[..NEAR].iter().map(|l| l.1));
        }
        cell
    }).collect();
    out.extend(cells.into_iter().flatten());
    out
}

/// 部品の下の面のすぐ下
pub(super) fn below_(center: Vec3, half: Vec3) -> Vec3 {
    center - Vec3::Z * (half.z + 0.01)
}

/// 照明器具の光源。glow は、日の当たる面の明るさ（約10万ルクス）を基準にした値。
pub(super) fn light(p: Part, center: Vec3, half: Vec3) -> Light {
    let rgb = LOOKS[crate::palette::of_material(if p.cool() { LAMP_WHITE } else { LAMP }) as usize].linear();
    // 範囲に並べた照明は、合計の光束が同じ、1枚の円い光源で表す
    let sheet = |lux: f32| {
        // lux は、器具から出る光束を、照らす床の面積で割った値
        let r = half.x.min(half.y) * 0.8;
        (below_(center, half), r, Vec3::NEG_Z, 2.34e-5 * lux * half.x * half.y * 4.0 / (r * r))
    };
    let below = below_(center, half);
    let (at, r, normal, glow) = match p {
        // 光束 800 / 4000 / 1000 ルーメンの器具に相当
        Part::Downlight | Part::CoolDownlight => (below, half.x * 0.8, Vec3::NEG_Z, 5.2),
        Part::CeilingLight => (below, half.x * 0.8, Vec3::NEG_Z, 1.2),
        // 壁付けの灯具と庭園灯：光る部分の中心から、全方向を照らす
        Part::Panel => (below, half.x.min(half.y) * 0.9, Vec3::NEG_Z, 2.6),
        // 5200 ルーメンのライン照明、スポットライト3灯、高天井用。光る面から下を照らす。
        Part::LineLight => (below, half.y.max(half.x * 0.32), Vec3::NEG_Z, 4.4),
        Part::Spots => (below, half.y * 0.8, Vec3::NEG_Z, 26.0),
        Part::HighBay => (below, half.x * 0.9, Vec3::NEG_Z, 12.0),
        Part::Chandelier => (center - Vec3::Z * half.z * 0.25, half.x * 0.5, Vec3::ZERO, 0.55),
        Part::LightRows => sheet(1500.0),
        Part::LightGrid => sheet(900.0),
        // 足元灯と投光器は、正面の向きが部材ごとに違うので、全方向を照らす小さな光源で表す
        Part::FootLight => (center, half.x * 0.6, Vec3::ZERO, 0.12),
        Part::Floodlight => (center + Vec3::Z * (half.z + half.x * 0.5), half.x * 0.4, Vec3::ZERO, 3.0),
        // 街路灯：腕の先から下を照らす
        Part::StreetLamp => (center + Vec3::Z * (half.z - 0.12), 0.14, Vec3::NEG_Z, 9.0),
        Part::Bracket => (center - Vec3::Z * 0.0, half.x * 0.9, Vec3::ZERO, 0.7),
        Part::Bollard | Part::CoolBollard => (center + Vec3::Z * half.z * 0.75, half.x * 0.6, Vec3::ZERO, 0.6),
        // 光る部分を包む球より少し大きい所から照らし、自分の形で影を作らないようにする
        Part::Lantern => (center + Vec3::Z * half.z * 0.1, half.x * 1.5, Vec3::ZERO, 0.09),
        Part::FloorLamp => (center + Vec3::Z * half.z * 0.80, half.x * 1.15, Vec3::ZERO, 0.16),
        Part::Globe => (center - Vec3::Z * (half.z - half.x.min(half.z * 0.8)), half.x * 1.03, Vec3::ZERO, 0.42),
        Part::Candles => (center + Vec3::Z * half.z * 0.96, 0.05, Vec3::ZERO, 0.45),
        Part::FirePit => (center + Vec3::Z * half.z * 0.85, half.x * 0.45, Vec3::ZERO, 0.5),
        Part::DeskLamp => (center + Vec3::Z * half.z * 0.42, half.x * 0.32, Vec3::ZERO, 1.3),
        _ => {
            let shade = (half.x * 1.1).min(half.z);
            (center - Vec3::Z * (half.z - shade * 0.42), half.x * 0.28, Vec3::ZERO, 1.7)
        }
    };
    Light { at: at.into(), r, normal: normal.into(), glow, rgb, pad: 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lamps_chosen_through_the_groups_match_checking_every_lamp() {
        let mut x = 7u32;
        let mut r = |k: f32| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 8) as f32 / 16_777_216.0 * k
        };
        // 下を向いた照明と、全方向を照らす照明を混ぜ、強さも変える
        let lights: Vec<Light> = (0..3000).map(|i| Light { at: [r(900.0), r(700.0), r(120.0)], r: 0.05 + r(0.3), normal: [0.0, 0.0, if i % 5 == 0 { 0.0 } else { -1.0 }], glow: 0.1 + r(12.0), rgb: [1.0; 3], pad: 0.0 }).collect();
        let lamps = Lamps::new(&lights);
        for _ in 0..400 {
            let a = Vec3::new(r(1200.0) - 150.0, r(1000.0) - 150.0, r(200.0) - 20.0);
            let b = a + Vec3::new(40.0, 40.0, 4.0);
            let score = |i: &u32| shine(&lights[*i as usize], a, b);
            let mut all: Vec<f32> = (0..3000).map(|i| score(&i)).collect();
            all.sort_by(|a, b| b.total_cmp(a));
            let chosen = lamps.brightest(a, b);
            assert_eq!(chosen.iter().collect::<std::collections::HashSet<_>>().len(), NEAR, "同じ照明を2回選んでいる");
            assert_eq!(chosen.iter().map(score).collect::<Vec<_>>(), all[..NEAR], "{a}");
        }
    }
}
