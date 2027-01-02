//! 大阪駅の大屋根、時空の広場、連絡橋、ホームの上屋と、大屋根に面したノースゲートビルディングの外壁。長さは m。
//!
//! 位置と範囲は PLATEAU と OpenStreetMap、広場の大きさ（37m×83m）は公表された資料による。
//! 大屋根の断面の形、トラス、南の柱の列は、施工の報告（GBRC Vol.37 No.4、2012年10月）の図と寸法による。
//! 壁の割り付け、開口の大きさは、写真の中の比率から求めた推定。

use crate::deck::{self, rings};
use crate::gml::Face;
use crate::land::bounds;
use crate::night::{Glow, Night};
use crate::site::{Yard, mm, part, plain, snap};
use crate::soup::{Soup, normal};
use light_bim::doc::*;
use light_bim::geometry::{BASE, GLASS, LAMP, LOWE};
use light_bim::parts::Part;
use light_bim::region::{self, Region};
use glam::{DVec2, DVec3, dvec2};
use std::f64::consts::TAU;

/// 大屋根。南西の角を原点とし、線路に沿う向きを u、北へ向かう向きを v とする。
pub struct Hall {
    pub o: DVec2,
    pub u: DVec2,
    pub v: DVec2,
    pub size: DVec2,
}

const CORNERS: ([f64; 2], [f64; 2], [f64; 2]) = ([-105.9, -156.6], [50.0, -60.8], [-158.5, -71.7]);
/// 屋根の断面：南の端からの距離（v）と、上の面の高さ。南の端はほぼ水平で、柱を過ぎると反り上がり、北へ緩く膨らんで上る。
/// トラスの側面図から読み取った。最大の傾きは約23度、高低差は約32m（報告の本文では約30m）。
const RISE: [(f64, f64); 17] = [
    (0.0, 34.30), (4.6, 34.57), (9.2, 34.78), (13.7, 35.10), (16.0, 35.55), (18.3, 36.18), (20.6, 36.93), (22.9, 37.87), (25.2, 38.92),
    (27.5, 40.0), (45.8, 48.29), (54.9, 52.11), (64.1, 55.81), (73.2, 59.31), (82.4, 62.55), (91.5, 65.25), (99.9, 66.5),
];
/// トラスの下弦材の中心の高さ。両端の支点の近くのほかは、まっすぐ。
const CHORD: [(f64, f64); 11] = [
    (0.0, 32.13), (6.3, 31.83), (12.8, 31.75), (17.2, 32.06), (19.8, 32.60), (22.4, 33.40), (27.5, 35.32), (59.5, 48.30), (91.5, 61.25), (96.1, 62.45), (99.9, 62.65),
];
/// 南の柱の列の位置（v）
const POSTS: f64 = 12.4;
/// 柱の列の上に載る、東西に長い箱形のトラス（東西架構）の幅（v）と高さ。両端から北の建物へ、同じ高さのトラス（南北架構）が延びる。
const FRAME: (Span, Span) = ((8.4, 16.4), (22.7, 30.4));
/// 時空の広場の床の高さ。ノースゲートビルディングの5階の床にそろえる。
const PLAZA: f64 = 24.8;
/// 連絡橋（3階）の床の高さ
const BRIDGE: f64 = 14.6;
/// 広場の範囲（u、v）
const FLOOR: (Span, Span) = ((71.0, 108.0), (16.8, 99.3));
/// ノースゲートビルディングの、大屋根に面した壁の範囲と高さ
const NORTH: (Span, Span) = ((4.1, 183.7), (23.2, 61.0));
/// 開口の幅と高さ。建物を北へ通り抜ける。上端は8階の床。
const GATE: (Span, Span) = ((71.0, 108.0), (PLAZA, 42.7));
/// 開口に面した階（5階から7階）の床と、開口の天井の高さ。天井は、内装の天井のすぐ下に張る。
const STOREYS: [f64; 3] = [PLAZA, 30.8, 36.7];
const CEILING: f64 = 40.1;
/// 開口が通り抜ける奥行き（v）
const DEEP: Span = (99.3, 164.4);
/// 開口の北側は、歩行者デッキにつながる3階まで吹き抜けている。その範囲（v）と、3階と4階の床の高さ。
const WELL: Span = (133.0, 164.4);
const LOBBY: [f64; 2] = [12.8, 18.8];
const BAYS: usize = 16;

type Span = (f64, f64);

/// 点の列をなめらかにつないだ曲線の、位置 x での値。端の外は、端の傾きのまま延ばす。
fn curve(list: &[(f64, f64)], x: f64) -> f64 {
    let slope = |a: (f64, f64), b: (f64, f64)| (b.1 - a.1) / (b.0 - a.0);
    let n = list.len() - 1;
    // 点での傾き。前後の区間の傾きを、近い区間ほど重くして平均する。
    let at = |i: usize| match i {
        0 => slope(list[0], list[1]),
        i if i == n => slope(list[n - 1], list[n]),
        i => {
            let (a, b) = (list[i].0 - list[i - 1].0, list[i + 1].0 - list[i].0);
            (slope(list[i - 1], list[i]) * b + slope(list[i], list[i + 1]) * a) / (a + b)
        }
    };
    let i = list[1..n].iter().take_while(|p| p.0 <= x).count();
    let (a, b) = (list[i], list[i + 1]);
    let (d, t) = (b.0 - a.0, (x - a.0) / (b.0 - a.0));
    if !(0.0..=1.0).contains(&t) {
        let end = if t < 0.0 { 0 } else { n };
        return list[end].1 + at(end) * (x - list[end].0);
    }
    let (t2, t3) = (t * t, t * t * t);
    a.1 * (2.0 * t3 - 3.0 * t2 + 1.0) + at(i) * d * (t3 - 2.0 * t2 + t) + b.1 * (3.0 * t2 - 2.0 * t3) + at(i + 1) * d * (t3 - t2)
}

/// 太さのある線材。a から b へ、幅 w、高さ h。
pub fn bar(out: &mut Soup, a: DVec3, b: DVec3, w: f64, h: f64) {
    let d = b - a;
    let side = if d.truncate().length() > 1e-6 { DVec3::Z.cross(d).normalize() } else { DVec3::X };
    let up = d.cross(side).normalize_or_zero();
    // 押し出す向きを下にして、作られない裏の面を上に回す
    out.slab(a - side * w / 2.0 + up * h / 2.0, d, side * w, -up * h, BASE);
}

/// 点をつないだ丸い鋼管
fn pipe(out: &mut Soup, line: &[DVec3], r: f64) {
    const N: usize = 8;
    let ring = |i: usize| -> Vec<DVec3> {
        let d = (line[(i + 1).min(line.len() - 1)] - line[i.saturating_sub(1)]).normalize_or_zero();
        let side = DVec3::Z.cross(d).normalize_or(DVec3::X);
        let up = d.cross(side);
        (0..N).map(|k| { let a = DVec2::from_angle(k as f64 / N as f64 * TAU); line[i] + (side * a.x + up * a.y) * r }).collect()
    };
    let list: Vec<_> = (0..line.len()).map(ring).collect();
    for w in list.windows(2) {
        for k in 0..N {
            let j = (k + 1) % N;
            out.face(&[vec![w[0][k], w[0][j], w[1][j], w[1][k]]], BASE);
        }
    }
}

/// 大屋根の部材
#[derive(Default)]
pub struct Roof {
    pub top: Soup,
    pub under: Soup,
    pub glass: Soup,
    pub steel: Soup,
}

impl Hall {
    pub fn new() -> Hall {
        let (o, a, b) = (DVec2::from(CORNERS.0), DVec2::from(CORNERS.1), DVec2::from(CORNERS.2));
        // 元の輪郭は、直角からわずかにずれている。壁や床の位置が合うよう、直角にそろえる。
        let u = (a - o).normalize();
        Hall { o, u, v: u.perp(), size: dvec2(a.distance(o), b.distance(o)) }
    }
    pub fn at(&self, u: f64, v: f64) -> DVec2 {
        self.o + self.u * u + self.v * v
    }
    /// 屋根の上の面の高さ
    fn top(&self, v: f64) -> f64 {
        curve(&RISE, v)
    }
    /// トラスの下弦材の中心の高さ
    fn low(&self, v: f64) -> f64 {
        curve(&CHORD, v)
    }
    /// 屋根の面を折る位置（v）。曲がりの強い所ほど細かく分け、隣り合う面の角度の差を小さくする。
    fn folds(&self, (from, to): Span) -> Vec<f64> {
        let tilt = |v: f64| ((self.top(v + 0.05) - self.top(v - 0.05)) / 0.1).atan();
        let mut out = vec![from];
        let (mut v, mut last) = (from, tilt(from));
        while v + 0.5 < to {
            v += 0.25;
            if (tilt(v) - last).abs() > 0.02 || v - out[out.len() - 1] >= 8.0 {
                out.push(v);
                last = tilt(v);
            }
        }
        out.push(to);
        out
    }
    pub fn ring(&self) -> Vec<DVec2> {
        self.rect((0.0, self.size.x), (0.0, self.size.y))
    }
    fn rect(&self, u: Span, v: Span) -> Vec<DVec2> {
        vec![self.at(u.0, v.0), self.at(u.1, v.0), self.at(u.1, v.1), self.at(u.0, v.1)]
    }
    fn plate(&self, u: Span, v: Span) -> Vec<Region> {
        vec![Region { outline: mm(&self.rect(u, v)), holes: vec![] }]
    }
    /// 線路に沿う向きに合わせた箱
    fn block(&self, out: &mut Soup, u: Span, v: Span, z: Span, mat: u8) {
        out.block(self.o.extend(0.0), self.u, DVec3::new(u.0, v.0, z.0), DVec3::new(u.1, v.1, z.1), mat);
    }
    /// 大屋根に面した外壁に付ける板。thick は、壁の面から広場の側へ出る厚さ（m）。
    fn face(&self, out: &mut Soup, u: Span, z: Span, thick: f64, mat: u8) {
        self.block(out, u, (DEEP.0 - thick, DEEP.0 + 0.05), z, mat);
    }

    /// 線路をまたぐ2つの床：3階の連絡橋と、5階の広場。範囲と高さ。
    pub fn floors(&self) -> [(Vec<Region>, f64); 2] {
        let (u, v) = FLOOR;
        [(self.plate((u.0 + 1.0, u.1 - 1.0), (-11.0, v.1)), BRIDGE), (self.plate(u, v), PLAZA)]
    }

    /// 開口を、建物の吹き抜けとして見た範囲：中心、大きさ、下端の階と抜ける最後の階（1階は 0）
    pub fn gates(&self) -> [(DVec2, DVec2, (usize, usize)); 2] {
        let (u0, u1) = GATE.0;
        [(DEEP, (4, 6)), (WELL, (2, 4))].map(|((v0, v1), floors)| (self.at((u0 + u1) / 2.0, (v0 + v1 + 1.0) / 2.0), dvec2(u1 - u0, v1 - v0 + 1.0), floors))
    }

    /// 屋根：上の面、下から見える濃い灰色の折板、明かり取り、鉄骨
    pub fn roof(&self) -> Roof {
        let mut r = Roof::default();
        let step = self.size.x / BAYS as f64;
        let p = |u: f64, v: f64, dz: f64| self.at(u, v).extend(self.top(v) + dz);
        let (v0, v1) = (0.0, self.size.y);
        // 明かり取りは、南北の端までは届かない
        let light = (17.0, self.size.y - 13.0);
        let sheet = |top: &mut Soup, under: &mut Soup, (u0, u1): Span, (v0, v1): Span, thick: f64, mat: u8| {
            let low = DVec3::Z * thick;
            for (i, w) in self.folds((v0, v1)).windows(2).enumerate() {
                let (a, b, c, d) = (p(u0, w[0], 0.0), p(u1, w[0], 0.0), p(u1, w[1], 0.0), p(u0, w[1], 0.0));
                top.face(&[vec![a, b, c, d]], mat);
                if i == 0 {
                    top.face(&[vec![a - low, b - low, b, a]], mat);
                }
                under.face(&[vec![d - low, c - low, b - low, a - low]], mat);
            }
        };
        for i in 0..BAYS {
            let u = i as f64 * step;
            // 両端の区画には、明かり取りがない
            if i == 0 || i + 1 == BAYS {
                sheet(&mut r.top, &mut r.under, (u, u + step), (v0, v1), 0.35, BASE);
                continue;
            }
            let (a, b) = (u + step * 0.34, u + step * 0.66);
            for (u, v) in [((u, a), (v0, v1)), ((b, u + step), (v0, v1)), ((a, b), (v0, light.0)), ((a, b), (light.1, v1))] {
                sheet(&mut r.top, &mut r.under, u, v, 0.35, BASE);
            }
            let mut low = Soup::default();
            sheet(&mut r.glass, &mut low, (a, b), light, 0.05, GLASS);
            r.glass.append(low);
            // ガラスを受ける細い桟
            for k in 1..3 {
                let x = a + (b - a) * k as f64 / 3.0;
                for w in self.folds(light).windows(2) {
                    bar(&mut r.steel, p(x, w[0], -0.14), p(x, w[1], -0.14), 0.06, 0.12);
                }
            }
        }
        // 折板とガラスを受ける、東西の梁
        for k in 0..=64 {
            let v = v0 + 0.2 + (v1 - v0 - 0.4) * k as f64 / 64.0;
            bar(&mut r.steel, p(0.1, v, -0.46), p(self.size.x - 0.1, v, -0.46), 0.09, 0.2);
        }
        // 南北に架かる三角断面のトラス。太い下弦材から、3.6m 離れた2本の上弦材へ、斜材を広げる。
        const N: usize = 20;
        let node = |k: f64| (0.3 + (self.size.y - 0.6) * k / N as f64).clamp(0.3, self.size.y - 0.3);
        for i in 0..=BAYS {
            let c = (i as f64 * step).clamp(2.1, self.size.x - 2.1);
            let low: Vec<DVec3> = (0..=N).map(|k| self.at(c, node(k as f64)).extend(self.low(node(k as f64)))).collect();
            pipe(&mut r.steel, &low, 0.28);
            for s in [-1.8, 1.8] {
                let high: Vec<DVec3> = (0..=N + 1).map(|k| p(c + s, node(k as f64 - 0.5), -0.76)).collect();
                pipe(&mut r.steel, &high, 0.2);
                for (k, q) in low.iter().enumerate() {
                    for e in [high[k], high[k + 1]] {
                        bar(&mut r.steel, *q, e, 0.16, 0.16);
                    }
                }
            }
        }
        self.south(&mut r.steel, step);
        r
    }

    /// 平行な2枚の面でできた箱形のトラス。line は中心線の両端、wide は幅、gap は縦材の間隔の目安。
    fn truss(&self, out: &mut Soup, line: (DVec2, DVec2), wide: f64, (z0, z1): Span, gap: f64) {
        let d = line.1 - line.0;
        let n = (d.length() / gap).round().max(1.0) as usize;
        let side = d.normalize().perp() * wide / 2.0;
        let q = |i: usize, s: f64, z: f64| (line.0 + d * i as f64 / n as f64 + side * s).extend(z);
        for s in [-1.0, 1.0] {
            bar(out, q(0, s, z0), q(n, s, z0), 0.55, 0.7);
            bar(out, q(0, s, z1), q(n, s, z1), 0.55, 0.6);
            for i in 0..=n {
                bar(out, q(i, s, z0), q(i, s, z1), 0.36, 0.36);
                if i < n {
                    // 柱の上から左右へ下りる向きに、斜材を入れる
                    let (a, b) = if i % 2 == 0 { (z1, z0) } else { (z0, z1) };
                    bar(out, q(i, s, a), q(i + 1, s, b), 0.32, 0.32);
                }
            }
        }
        for i in 0..=n {
            for z in [z0, z1] {
                bar(out, q(i, -1.0, z), q(i, 1.0, z), 0.3, 0.4);
                if i < n {
                    let s = if i % 2 == 0 { 1.0 } else { -1.0 };
                    bar(out, q(i, s, z), q(i + 1, -s, z), 0.2, 0.2);
                }
            }
        }
    }

    /// 大屋根の南を受ける柱の列と、その上に載るコの字のトラス
    fn south(&self, out: &mut Soup, step: f64) {
        let ((v0, v1), (z0, z1)) = FRAME;
        let (a, b) = (0.8, self.size.x - 0.8);
        self.truss(out, (self.at(a, POSTS), self.at(b, POSTS)), v1 - v0, (z0, z1), 5.7);
        // 両端から北の建物へ延びるトラス。北の端は、斜めに下りて壁に付く。
        for u in [12.2, self.size.x - 12.2] {
            let (wide, end) = (4.9, DEEP.0 - 9.5);
            self.truss(out, (self.at(u, v1 + 0.4), self.at(u, end)), wide, (z0, z1), 8.1);
            for s in [-wide / 2.0, wide / 2.0] {
                let wall = self.at(u + s, DEEP.0 - 0.6).extend(z0);
                bar(out, self.at(u + s, end).extend(z1), wall, 0.45, 0.45);
                bar(out, self.at(u + s, end).extend(z0), wall, 0.55, 0.7);
            }
        }
        for i in 0..=BAYS {
            // 屋根のトラスを受ける支承と、その下の梁
            let u = (i as f64 * step).clamp(2.1, self.size.x - 2.1);
            bar(out, self.at(u, v0).extend(z1), self.at(u, v1).extend(z1), 0.5, 0.7);
            self.block(out, (u - 0.55, u + 0.55), (POSTS - 0.55, POSTS + 0.55), (z1 + 0.3, self.low(POSTS) - 0.2), BASE);
        }
        // 柱。広場と連絡橋の範囲では、床の下に隠れるので作らない。
        for u in [8.4, 25.5, 37.0, 48.0, 60.7, 116.0, 133.0, 150.0, 172.5] {
            out.column(self.at(u, POSTS).extend(0.3), 0.8, z0 - 0.6, BASE);
        }
    }

    /// 元のデータの壁のうち、作り直す範囲を切り取った残り
    pub fn open(&self, list: Vec<Face>) -> Vec<Face> {
        list.into_iter().flat_map(|f| {
            let n = normal(&f.rings[0]).normalize_or_zero();
            let flat = |p: &DVec3| dvec2((p.truncate() - self.o).dot(self.u), p.z);
            let v = (f.rings[0].iter().map(|p| p.truncate()).sum::<DVec2>() / f.rings[0].len() as f64 - self.o).dot(self.v);
            let side = n.truncate().dot(self.v);
            let cut = if side < -0.99 && (v - DEEP.0).abs() < 0.6 { NORTH } else if side > 0.99 && (v - DEEP.1).abs() < 0.6 { ((GATE.0.0 + 0.4, GATE.0.1), (LOBBY[0], GATE.1.1)) } else { return vec![f] };
            let (lo, hi) = bounds(f.rings[0].iter().map(flat));
            let (a, b) = (dvec2(cut.0.0, cut.1.0).max(lo), dvec2(cut.0.1, cut.1.1).min(hi));
            if (b - a).min_element() < 0.1 || f.rings.len() > 1 {
                return vec![f];
            }
            // 左、右、下、上に残る四角
            [(lo, dvec2(a.x, hi.y)), (dvec2(b.x, lo.y), hi), (dvec2(a.x, lo.y), dvec2(b.x, a.y)), (dvec2(a.x, b.y), dvec2(b.x, hi.y))].into_iter()
                .filter(|(p, q)| (*q - *p).min_element() > 0.1)
                .map(|(p, q)| {
                    let at = |x: f64, z: f64| self.at(x, v).extend(z);
                    let mut r = vec![at(p.x, p.y), at(q.x, p.y), at(q.x, q.y), at(p.x, q.y)];
                    if side > 0.0 {
                        r.reverse();
                    }
                    Face { side: f.side, rings: vec![r] }
                }).collect()
        }).collect()
    }
}

/// 重ならない四角い格子の桟を、範囲 list の中に渡す。d は線の向き、gap は間隔。
fn lines(list: &[Region], d: DVec2, gap: f64, mut put: impl FnMut(DVec2, DVec2)) {
    for r in list {
        let flat: Vec<Vec<DVec2>> = rings(r).iter().map(|r| r.iter().map(|p| dvec2(p.dot(d), p.dot(d.perp()))).collect()).collect();
        let (lo, hi) = bounds(flat[0].iter().copied());
        let n = ((hi.y - lo.y) / gap).round().max(1.0);
        for k in 0..=n as usize {
            let y = (lo.y + (hi.y - lo.y) * k as f64 / n).clamp(lo.y + 0.06, hi.y - 0.06);
            let mut hit: Vec<f64> = flat.iter().flat_map(|r| (0..r.len()).filter_map(|i| {
                let (a, b) = (r[i], r[(i + 1) % r.len()]);
                ((a.y > y) != (b.y > y)).then_some(a.x + (y - a.y) / (b.y - a.y) * (b.x - a.x))
            })).collect();
            hit.sort_by(f64::total_cmp);
            for h in hit.chunks_exact(2).filter(|h| h[1] - h[0] > 0.4) {
                put(d * h[0] + d.perp() * y, d * h[1] + d.perp() * y);
            }
        }
    }
}

/// 傘の付いた灯柱。tall は灯具の下端までの高さ。
fn lantern(pole: &mut Soup, night: &mut Night, p: DVec3, tall: f64) {
    pole.column(p, 0.1, tall - 0.22, BASE);
    pole.column(p + DVec3::Z * (tall - 0.22), 0.2, 0.22, BASE);
    night.of(Glow::White).column(p + DVec3::Z * tall, 0.25, 0.62, BASE);
    pole.column(p + DVec3::Z * (tall + 0.62), 0.42, 0.06, BASE);
    pole.column(p + DVec3::Z * (tall + 0.68), 0.22, 0.1, BASE);
}

/// ノースゲートビルディングの外壁のうち、大屋根に面した部分と、広場から北へ抜ける開口
fn north(s: &mut Yard, night: &mut Night, h: &Hall) {
    use Material::{Panel as PN, Steel as ST};
    let (mut tan, mut dark, mut glass, mut lattice) = (Soup::default(), Soup::default(), Soup::default(), Soup::default());
    let floors = STOREYS;
    upper(h, [&mut tan, &mut dark, &mut glass, &mut lattice]);
    beside(night, h, [&mut tan, &mut dark, &mut glass, &mut lattice]);
    // 開口の中：明かりの並ぶ天井、両側の店、6階の通路、エスカレーター
    let ceiling = passage(night, h, &mut tan, &mut glass);
    // 北側の吹き抜け：両側と奥の、3階と4階の店
    well(h, &mut tan, &mut glass, &mut lattice);
    let mut rail = Soup::default();
    let deep = WELL.0;
    // 5階の床の縁と、3階の外壁の位置の手すり。エスカレーターの所はあけておく。
    let climb = [(76.0, 80.4), (98.6, 103.0)];
    let mut from = GATE.0.0 + 0.4;
    for (a, b) in climb.into_iter().chain([(GATE.0.1 - 0.4, 0.0)]) {
        h.block(&mut rail, (from, a), (deep - 0.05, deep), (PLAZA, PLAZA + 1.2), BASE);
        from = b;
    }
    // 3階から5階まで上がる、長いエスカレーター
    let rise = PLAZA - LOBBY[0];
    let long = rise * 1.8 + 2.8;
    let ty = s.ty(Type { role: Role::Object, ..part("エスカレーター 3階から時空の広場", Part::Escalator, [1650.0, (long * 1000.0).round(), ((rise + 1.0) * 1000.0).round()], None) });
    for (a, b) in climb {
        for u in [a + 1.1, b - 1.1] {
            let p = h.at(u, deep + long / 2.0 - 0.6);
            s.b.object(ty, (p.extend(LOBBY[0] + 0.02) * 1000.0).round(), snap(h.v.to_angle().to_degrees() + 90.0, 0.01));
        }
    }
    for w in [(103.0, 109.0), (127.5, 134.0)] {
        let r = h.plate((GATE.0.0 + 0.3, GATE.0.1 - 0.3), w);
        deck::slab(&mut tan, &r, floors[1], 1.1);
        deck::guard(&mut rail, &r, floors[1], 1.15, 0.03, |_| false);
    }
    let rise = floors[1] - PLAZA;
    let long = rise * 1.8 + 2.8;
    let ty = s.ty(Type { role: Role::Object, ..part("エスカレーター 時空の広場", Part::Escalator, [1650.0, (long * 1000.0).round(), ((rise + 1.0) * 1000.0).round()], None) });
    for u in [80.0, 82.0, 96.0, 98.0] {
        let p = h.at(u, 127.5 - long / 2.0 + 0.6);
        s.b.object(ty, (p.extend(PLAZA + 0.02) * 1000.0).round(), snap(h.v.to_angle().to_degrees() - 90.0, 0.01));
    }
    // 北側の外壁の前に並ぶ、縦の長い板
    let mut fin = Soup::default();
    for i in 0..=17 {
        let u = GATE.0.0 + 0.6 + i as f64 * 2.1;
        h.block(&mut fin, (u - 0.18, u + 0.18), (DEEP.1 + 0.7, DEEP.1 + 1.6), (33.5, 61.0), BASE);
    }
    for z in [35.0, 41.0, 47.0, 53.0, 59.0] {
        h.block(&mut fin, (GATE.0.0, GATE.0.1), (DEEP.1 + 0.3, DEEP.1 + 0.7), (z, z + 0.25), BASE);
    }
    rail.mat.fill(GLASS);
    let list = [
        (plain("大屋根に面した壁 茶色のパネル", Role::Wall, PN, 1, [138, 124, 106], [1800.0, 3000.0]), &tan), (plain("大屋根に面した壁 紺色の帯", Role::Wall, PN, 1, [50, 54, 62], [0.0; 2]), &dark),
        (plain("大屋根に面した壁 ガラス", Role::Curtain, PN, 1, [170, 184, 186], [0.0; 2]), &glass), (plain("大屋根に面した壁 枠", Role::Object, ST, 1, [98, 96, 92], [0.0; 2]), &lattice),
        (plain("開口の天井", Role::Ceiling, PN, 1, [208, 196, 164], [600.0, 1800.0]), &ceiling), (plain("ガラスの手すり", Role::Railing, PN, 1, [196, 210, 212], [0.0; 2]), &rail),
        (plain("ノースゲート 縦の板", Role::Wall, PN, 1, [188, 184, 176], [0.0; 2]), &fin),
    ];
    for (t, m) in list {
        let id = s.ty(t);
        s.lump(id, m, h.u.to_angle());
    }
}

/// 外壁の上部：換気口の並ぶパネル、10階の横に長い窓、紺色の帯。
/// 材料ごとの立体に分けて加えるので、茶色、紺色、ガラス、枠の4種類の符号で、まとめて色が決まる。
fn upper(h: &Hall, [tan, dark, glass, lattice]: [&mut Soup; 4]) {
    // 上部：換気口の並ぶパネル、10階の横に長い窓、紺色の帯
    let mut vents = vec![];
    for k in 0..9 {
        vents.push((8.0 + k as f64 * 19.6, 8.0 + k as f64 * 19.6 + 9.5));
    }
    for z in [(52.7, 55.6), (57.4, 61.0)] {
        h.face(tan, NORTH.0, z, 0.3, BASE);
    }
    let mut at = NORTH.0.0;
    for (a, b) in &vents {
        h.face(tan, (at, *a), (55.6, 57.4), 0.3, BASE);
        h.face(dark, (*a, *b), (55.6, 57.4), 0.12, BASE);
        at = *b;
    }
    h.face(tan, (at, NORTH.0.1), (55.6, 57.4), 0.3, BASE);
    let shop = (46.0, 140.0);
    h.face(glass, shop, (49.0, 52.7), 0.0, LOWE);
    for (a, b) in [(NORTH.0.0, shop.0), (shop.1, NORTH.0.1)] {
        h.face(tan, (a, b), (49.0, 52.7), 0.3, BASE);
    }
    for k in 0..=(94.0 / 1.9) as usize {
        let u = (shop.0 + k as f64 * 1.9).min(shop.1 - 0.05);
        h.face(lattice, (u - 0.03, u + 0.03), (49.0, 52.7), 0.14, BASE);
    }
    h.face(tan, NORTH.0, (48.6, 49.0), 1.5, BASE);
    h.face(dark, NORTH.0, (45.2, 48.6), 0.35, BASE);
    h.face(tan, NORTH.0, (CEILING - 0.1, 45.2), 0.5, BASE);
}

/// 開口の両脇の店と、その外側の窓のないパネル。店の奥に付けた灯りの帯は、夜に光って見える。
fn beside(night: &mut Night, h: &Hall, [tan, dark, glass, lattice]: [&mut Soup; 4]) {
    let (v, floors) = (DEEP.0, STOREYS);
    let (left, right) = ((52.0, GATE.0.0), (GATE.0.1, 127.0));
    // 開口の両脇：階ごとに、店の見えるガラスと、暗いガラスの帯
    for (a, b) in [left, right] {
        for f in floors {
            h.face(dark, (a, b), (f - 2.3, f + 0.4), 1.0, BASE);
            h.block(glass, (a, b), (v - 0.95, v - 0.9), (f + 0.4, f + 3.6), LOWE);
            night.strip(Glow::White, h.at(a + 0.6, v - 0.4).extend(f + 3.3), h.at(b - 0.6, v - 0.4).extend(f + 3.3), 0.25);
            for k in 0..=9 {
                let u = a + (b - a) * k as f64 / 9.0;
                h.block(lattice, (u - 0.04, u + 0.04), (v - 1.08, v - 0.9), (f + 0.4, f + 3.6), BASE);
            }
        }
        // 壁から出た分の、側面
        for u in [a, b] {
            h.block(dark, (u - 0.1, u + 0.1), (v - 1.05, v), (NORTH.1.0, CEILING - 0.1), BASE);
        }
        h.face(dark, (a, b), (floors[2] + 3.6, CEILING - 0.1), 1.0, BASE);
    }
    // その外側：窓のない濃い茶色のパネル。階ごとの出っ張りと、縦の細い枠が付く。
    for (a, b) in [(NORTH.0.0, left.0), (right.1, NORTH.0.1)] {
        h.face(tan, (a, b), (NORTH.1.0, CEILING - 0.1), 0.2, BASE);
        for f in floors {
            h.face(dark, (a, b), (f - 0.5, f + 0.4), 0.7, BASE);
        }
        for k in 0..=((b - a) / 3.6) as usize {
            let u = a + 0.1 + k as f64 * 3.6;
            h.face(lattice, (u - 0.06, u + 0.06), (NORTH.1.0, CEILING - 0.1), 0.85, BASE);
        }
    }
}

/// 広場から北へ抜ける通路の、明かりの並ぶ天井と、両側の店。戻り値は天井の立体。
fn passage(night: &mut Night, h: &Hall, tan: &mut Soup, glass: &mut Soup) -> Soup {
    let mut ceiling = Soup::default();
    deck::slab(&mut ceiling, &h.plate(GATE.0, (DEEP.0 - 0.4, DEEP.1)), CEILING, 0.1);
    let mut k = DEEP.0 + 2.5;
    while k < DEEP.1 - 2.0 {
        for i in 0..11 {
            let u = GATE.0.0 + 2.2 + i as f64 * 3.25;
            night.strip(Glow::White, h.at(u - 0.7, k).extend(CEILING - 0.14), h.at(u + 0.7, k).extend(CEILING - 0.14), 0.35);
        }
        k += 5.4;
    }
    for (u, out) in [(GATE.0.0, 1.0), (GATE.0.1, -1.0)] {
        let span = |a: f64, b: f64| if out > 0.0 { (u + a, u + b) } else { (u - b, u - a) };
        for f in STOREYS {
            h.block(tan, span(-0.1, 0.35), DEEP, (f - 2.3, f + 0.3), BASE);
            h.block(glass, span(0.0, 0.05), DEEP, (f + 0.3, f + 3.6), LOWE);
            for i in 0..=18 {
                let q = DEEP.0 + (DEEP.1 - DEEP.0) * i as f64 / 18.0;
                h.block(tan, span(0.0, 0.3), (q - 0.35, q + 0.35), (f + 0.3, f + 3.7), BASE);
            }
        }
    }
    ceiling
}

/// 北側の吹き抜けの、両側と奥に見える3階と4階の店
fn well(h: &Hall, tan: &mut Soup, glass: &mut Soup, lattice: &mut Soup) {
    let deep = WELL.0;
    for f in LOBBY {
        for (u, out) in [(GATE.0.0, 1.0), (GATE.0.1, -1.0)] {
            let span = |a: f64, b: f64| if out > 0.0 { (u + a, u + b) } else { (u - b, u - a) };
            h.block(tan, span(-0.1, 0.35), WELL, (f - 2.3, f + 0.3), BASE);
            h.block(glass, span(0.0, 0.05), WELL, (f + 0.3, f + 3.6), LOWE);
            for i in 0..=9 {
                let q = WELL.0 + (WELL.1 - WELL.0) * i as f64 / 9.0;
                h.block(tan, span(0.0, 0.3), (q - 0.35, q + 0.35), (f + 0.3, f + 3.7), BASE);
            }
        }
        h.block(glass, GATE.0, (deep, deep + 0.05), (f, f + 3.7), LOWE);
        for i in 0..=18 {
            let u = GATE.0.0 + (GATE.0.1 - GATE.0.0) * i as f64 / 18.0;
            h.block(lattice, (u - 0.05, u + 0.05), (deep - 0.05, deep + 0.1), (f, f + 3.7), BASE);
        }
        h.block(tan, GATE.0, (deep - 0.1, deep + 0.35), (f + 3.7, f + 6.0), BASE);
    }
}

/// ホームの上屋。roofed は大屋根の下、out はその外。
fn canopies(s: &mut Yard, night: &mut Night, h: &Hall, roofed: &[Region], out: &[Region], floor: f64) {
    use Material::{Panel as PN, Steel as ST};
    let (mut cover, mut post, mut pane, mut frame) = (Soup::default(), Soup::default(), Soup::default(), Soup::default());
    let tilt = h.u.to_angle();
    deck::slab(&mut cover, out, floor + 3.9, 0.3);
    for p in deck::posts(out, tilt, 10.0, |_| true) {
        post.column(p.extend(floor), 0.16, 3.6, BASE);
    }
    // 大屋根の下では、濃い灰色の枠に載せたガラスの屋根
    let z = floor + 3.75;
    let wide = region::grow(roofed, 300.0);
    deck::slab(&mut pane, &wide, z, 0.03);
    pane.mat.fill(GLASS);
    lines(&wide, h.v, 3.4, |a, b| bar(&mut frame, a.extend(z - 0.12), b.extend(z - 0.12), 0.12, 0.22));
    lines(&wide, h.u, 2.2, |a, b| bar(&mut frame, a.extend(z + 0.05), b.extend(z + 0.05), 0.06, 0.08));
    for p in deck::posts(roofed, tilt, 11.0, |_| true) {
        frame.column(p.extend(floor), 0.17, 3.5, BASE);
        bar(&mut frame, (p - h.u * 5.0).extend(z - 0.36), (p + h.u * 5.0).extend(z - 0.36), 0.22, 0.28);
    }
    night.rows(Glow::White, out, h.u, floor + 3.55, dvec2(5.0, 5.0), 0.25);
    night.rows(Glow::White, roofed, h.u, floor + 3.3, dvec2(5.0, 5.0), 0.2);
    for (t, m) in [
        (plain("ホームの上屋", Role::Roof, ST, 25, [196, 198, 198], [0.0; 2]), &cover), (plain("ホームの上屋の柱", Role::Column, ST, 1, [206, 208, 206], [0.0; 2]), &post),
        (plain("ホームの上屋 ガラス", Role::Roof, PN, 1, [176, 190, 190], [0.0; 2]), &pane), (plain("ホームの上屋 枠", Role::Beam, ST, 1, [66, 68, 70], [0.0; 2]), &frame),
    ] {
        let id = s.ty(t);
        s.spread(id, m);
    }
}

/// 大屋根、広場、連絡橋、ホームの上屋。stand はホームの範囲、floor はその高さ。
pub fn build(s: &mut Yard, night: &mut Night, stand: &[Region], floor: f64, blocked: &dyn Fn(DVec2) -> bool) {
    use Material::{Concrete as RC, Panel as PN, Steel as ST};
    let h = Hall::new();
    let cover = [Region { outline: mm(&h.ring()), holes: vec![] }];
    let bridge = h.plate((FLOOR.0.0 + 1.0, FLOOR.0.1 - 1.0), (-11.0, FLOOR.1.1));
    // 連絡橋の真下には、上屋を付けない
    canopies(s, night, &h, &region::minus(&region::meet(stand, &cover), &bridge), &region::minus(stand, &cover), floor);
    let roof = h.roof();
    // トラスの下端に付く、2つずつの明るい照明
    for i in 0..=BAYS {
        let u = (i as f64 * h.size.x / BAYS as f64).clamp(2.1, h.size.x - 2.1);
        for k in 0..6 {
            let v = 6.0 + k as f64 * 17.6;
            for d in [-0.9, 0.9] {
                let z = h.low(v) - 0.42;
                night.strip(Glow::White, h.at(u + d, v - 0.28).extend(z), h.at(u + d, v + 0.28).extend(z + 0.14), 0.5);
            }
        }
    }
    for (t, m) in [
        (plain("大屋根 金属の面", Role::Roof, ST, 24, [198, 202, 204], [0.0; 2]), &roof.top), (plain("大屋根 折板の裏", Role::Roof, ST, 1, [96, 95, 92], [0.0; 2]), &roof.under),
        (plain("大屋根 明かりを通す面", Role::Roof, PN, 1, [214, 224, 226], [0.0; 2]), &roof.glass), (plain("大屋根の鉄骨", Role::Beam, ST, 1, [206, 204, 194], [0.0; 2]), &roof.steel),
    ] {
        let id = s.ty(t);
        s.spread(id, m);
    }
    plaza(s, night, &h, blocked);
    let mut leg = Soup::default();
    for p in deck::posts(&region::meet(stand, &bridge), h.u.to_angle(), 11.0, |_| true) {
        leg.column(p.extend(floor), 0.5, BRIDGE - 1.4 - floor, BASE);
    }
    let id = s.ty(plain("連絡橋の柱", Role::Column, RC, 1, [214, 212, 204], [0.0; 2]));
    s.lump(id, &leg, h.u.to_angle());
    north(s, night, &h);
}

/// 時空の広場と、その下の連絡橋
fn plaza(s: &mut Yard, night: &mut Night, h: &Hall, blocked: &dyn Fn(DVec2) -> bool) {
    use Material::{Concrete as RC, Panel as PN, Steel as ST};
    let [(low, z0), (high, z1)] = h.floors();
    let (u, v) = FLOOR;
    let (mut slab, mut edge, mut glass, mut frame, mut rail) = (Soup::default(), Soup::default(), Soup::default(), Soup::default(), Soup::default());
    for (r, z) in [(&low, z0), (&high, z1)] {
        deck::slab(&mut slab, r, z, 1.4);
        night.rows(Glow::White, r, h.v, z - 1.45, dvec2(6.0, 6.0), 0.3);
    }
    let shut = |p: DVec2| blocked(p) || (p - h.o).dot(h.v) > v.1 - 0.5;
    for (side, x) in [(-1.0, u.0), (1.0, u.1)] {
        let out = |a: f64, b: f64| if side < 0.0 { (x - b, x - a) } else { (x + a, x + b) };
        // 床の側面の、明るい灰色のパネル
        h.block(&mut edge, out(-0.05, 0.3), v, (z1 - 2.3, z1 + 0.15), BASE);
        // 連絡橋の、床から天井までのガラスと枠
        let w = out(-1.0, -0.94);
        let from = -11.0;
        h.block(&mut glass, w, (from, v.1), (z0 + 0.1, z1 - 1.4), GLASS);
        for k in 0..=((v.1 - from) / 2.4) as usize {
            let q = from + k as f64 * 2.4;
            let thick = if k % 4 == 0 { 0.14 } else { 0.05 };
            h.block(&mut frame, out(-1.14, -0.84), (q - thick, q + thick), (z0, z1 - 1.4), BASE);
        }
        for z in [z0 + 2.9, z0 + 5.8] {
            h.block(&mut frame, out(-1.05, -0.88), (from, v.1), (z, z + 0.1), BASE);
        }
        // 外の通路の手すりと、床を支える白い腕木
        h.block(&mut edge, out(-1.0, 0.7), (from, v.1), (z0 - 1.5, z0 - 0.1), BASE);
        h.block(&mut frame, out(0.62, 0.68), (from, v.1), (z0 + 1.0, z0 + 1.06), BASE);
        for k in 0..=((v.1 - from) / 1.8) as usize {
            let q = from + k as f64 * 1.8;
            h.block(&mut frame, out(0.62, 0.68), (q - 0.03, q + 0.03), (z0 - 0.1, z0 + 1.0), BASE);
        }
        // 広場の縁：ブロンズ色の枠の手すりと、その上の灯具
        h.block(&mut glass, out(-0.12, -0.09), v, (z1 + 0.15, z1 + 1.3), GLASS);
        h.block(&mut rail, out(-0.2, 0.0), v, (z1 + 1.3, z1 + 1.38), BASE);
        for k in 0..=((v.1 - v.0) / 2.05) as usize {
            let q = v.0 + 0.1 + k as f64 * 2.05;
            h.block(&mut rail, out(-0.16, -0.04), (q - 0.06, q + 0.06), (z1, z1 + 1.3), BASE);
            if k % 2 == 1 {
                lantern(&mut frame, night, h.at(x + side * 0.1, q).extend(z1 + 0.15), 2.05);
            }
        }
        // 内側に並ぶ、背の高い灯柱
        let mut q = v.0 + 4.0;
        while q < v.1 - 4.0 {
            lantern(&mut frame, night, h.at(x - side * 3.4, q).extend(z1), 3.4);
            q += 8.2;
        }
    }
    // 南の端の手すり
    h.block(&mut glass, u, (v.0 + 0.05, v.0 + 0.08), (z1 + 0.1, z1 + 1.3), GLASS);
    h.block(&mut rail, u, (v.0, v.0 + 0.16), (z1 + 1.3, z1 + 1.38), BASE);
    h.block(&mut edge, u, (v.0 - 0.3, v.0 + 0.05), (z1 - 2.3, z1 + 0.15), BASE);
    night.edge(Glow::White, &high, z1, shut);
    let list = [
        (plain("駅の連絡橋と広場", Role::Floor, RC, 31, [186, 180, 168], [600.0, 600.0]), &slab), (plain("連絡橋と広場の縁", Role::Beam, ST, 1, [198, 198, 194], [2400.0, 0.0]), &edge),
        (plain("連絡橋のガラスの壁", Role::Curtain, PN, 1, [196, 210, 212], [0.0; 2]), &glass), (plain("連絡橋の枠と灯柱", Role::Object, ST, 1, [150, 152, 154], [0.0; 2]), &frame),
        (plain("広場の手すり", Role::Railing, ST, 6, [150, 116, 78], [0.0; 2]), &rail), (plain("金の時計", Role::Object, ST, 6, [206, 166, 72], [0.0; 2]), &clock(h)),
    ];
    for (t, m) in list {
        let id = s.ty(t);
        s.lump(id, m, h.u.to_angle());
    }
}

/// 金の時計。支柱の上に、4つの丸い文字盤が付く。
fn clock(h: &Hall) -> Soup {
    let mut out = Soup::default();
    let c = h.at((FLOOR.0.0 + FLOOR.0.1) / 2.0, 79.0);
    out.column(c.extend(PLAZA), 0.8, 0.45, BASE);
    out.column(c.extend(PLAZA + 0.45), 0.13, 3.6, BASE);
    out.column(c.extend(PLAZA + 4.05), 0.3, 0.2, BASE);
    out.column(c.extend(PLAZA + 5.45), 0.2, 0.5, BASE);
    let mid = c.extend(PLAZA + 4.85);
    for i in 0..4 {
        let n = DVec2::from_angle(i as f64 * TAU / 4.0).rotate(h.u).extend(0.0);
        let side = DVec3::Z.cross(n);
        let disc = |r: f64, d: f64| -> Vec<DVec3> { (0..24).map(|k| { let a = DVec2::from_angle(k as f64 / 24.0 * TAU); mid + n * d + (side * a.x + DVec3::Z * a.y) * r }).collect() };
        let (back, front) = (disc(0.62, 0.3), disc(0.62, 0.62));
        for k in 0..24 {
            let j = (k + 1) % 24;
            out.face(&[vec![back[k], back[j], front[j], front[k]]], BASE);
        }
        out.face(&[front], BASE);
        out.face(&[disc(0.52, 0.63)], LAMP);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gml::Side;

    #[test]
    fn the_roof_rises_to_the_north() {
        let h = Hall::new();
        assert!((h.u.dot(h.v)).abs() < 1e-9 && h.at(0.0, h.size.y).distance(CORNERS.2.into()) < 0.5 && (h.size - dvec2(183.0, 99.9)).abs().max_element() < 1.0, "{}", h.size);
        let r = h.roof();
        let cover = r.top.seen_from_above() + r.glass.seen_from_above();
        assert!((cover - h.size.x * h.size.y).abs() < 5.0, "{cover}");
        assert_eq!(r.under.seen_from_above(), 0.0);
        assert!(r.steel.pos.iter().all(|p| p.z < h.top(h.size.y) && p.z > 0.0));
        // 南の端はほぼ水平で、柱を過ぎると急になり、北の端でまた緩くなる。傾きは23度ほどまで。
        let tilt = |v: f64| ((h.top(v + 0.5) - h.top(v - 0.5)).atan()).to_degrees();
        assert!(tilt(5.0) < 6.0 && tilt(35.0) > 21.0 && tilt(97.0) < 13.0, "{} {} {}", tilt(5.0), tilt(35.0), tilt(97.0));
        assert!((0..=99).all(|v| tilt(v as f64) > 0.0 && tilt(v as f64) < 25.5), "{:?}", (0..=99).map(|v| tilt(v as f64)).fold(0.0, f64::max));
        // トラスの高さは、両端で低く、中央で約5m
        assert!((0..=99).all(|v| (1.5..6.2).contains(&(h.top(v as f64) - h.low(v as f64)))));
    }

    #[test]
    fn walls_are_cut_only_where_they_are_rebuilt() {
        let h = Hall::new();
        let wall = |v: f64, z: Span, flip: bool| {
            let mut r = vec![h.at(0.0, v).extend(z.0), h.at(180.0, v).extend(z.0), h.at(180.0, v).extend(z.1), h.at(0.0, v).extend(z.1)];
            if flip {
                r.reverse();
            }
            Face { side: Side::Wall, rings: vec![r] }
        };
        let size = |l: &[Face]| l.iter().map(|f| normal(&f.rings[0]).length() / 2.0).sum::<f64>();
        // 南の壁：作り直す範囲が抜け、向きは変わらない
        let south = h.open(vec![wall(DEEP.0, (18.6, 70.0), false)]);
        let lost = (180.0 - NORTH.0.0) * (NORTH.1.1 - NORTH.1.0);
        assert!((size(&south) - (180.0 * 51.4 - lost)).abs() < 1.0, "{}", size(&south));
        assert!(south.iter().all(|f| normal(&f.rings[0]).truncate().dot(h.v) < 0.0));
        // 北の壁：開口だけが抜ける
        let back = h.open(vec![wall(DEEP.1, (10.0, 70.0), true)]);
        assert!((size(&back) - (180.0 * 60.0 - 36.6 * (GATE.1.1 - LOBBY[0]))).abs() < 1.0, "{}", size(&back));
        // ほかの位置の壁は、そのまま
        assert_eq!(h.open(vec![wall(50.0, (18.6, 70.0), false)]).len(), 1);
    }

    #[test]
    fn glazing_bars_stay_inside_the_canopy() {
        let list = [Region { outline: mm(&light_bim::build::corners(DVec2::ZERO, dvec2(30.0, 8.0))), holes: vec![] }];
        let mut n = 0;
        lines(&list, DVec2::Y, 3.0, |a, b| {
            n += 1;
            assert!((a.distance(b) - 8.0).abs() < 1e-6 && (-0.01..=30.01).contains(&a.x));
        });
        assert_eq!(n, 11);
    }
}
