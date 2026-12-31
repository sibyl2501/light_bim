//! 中之島の歴史的建築：中央公会堂、中之島図書館、日本銀行大阪支店旧館。長さは m。
//!
//! 外形は OpenStreetMap と PLATEAU の輪郭による。立面は、公開されている写真と図書館の正面の図面を見て作ったもので、
//! 軒の高さ、窓の大きさと数、屋根の曲面は推定である。

use crate::city::land::{bounds, inside};
use crate::city::night::{Glow, Night};
use crate::city::river::beam;
use crate::city::site::mm;
use crate::city::soup::Soup;
use crate::geometry::{BASE, WINDOW};
use crate::region;
use glam::{DVec2, DVec3, dvec2};
use std::f64::consts::{PI, TAU};

/// 材料ごとに集めた立体
#[derive(Default)]
pub struct Classic {
    pub brick: Soup,
    /// 石の壁、柱、軒
    pub stone: Soup,
    /// 緑青の屋根
    pub copper: Soup,
    /// 濃い色のスレートの屋根
    pub slate: Soup,
    /// 窓の枠と扉
    pub iron: Soup,
}

/// 1つの階の窓：中心の高さ、幅、高さ
type Panes = (f64, f64, f64);

/// 立面の決め方
#[derive(Clone, Copy)]
pub struct Front {
    /// 地面と軒の上端の高さ
    pub z: (f64, f64),
    /// れんがの壁なら true、石の壁なら false
    pub brick: bool,
    /// 窓の間隔と、足元からの窓の並び
    pub bay: f64,
    pub rows: &'static [Panes],
    /// 白い石の縞を入れる高さ
    pub stripes: f64,
    /// 軒の出
    pub eaves: f64,
}

/// 壁の上の座標。o は左下、u は右向き、n は外向き。
struct Plane {
    o: DVec3,
    u: DVec2,
    n: DVec2,
}

impl Plane {
    fn new(a: DVec2, b: DVec2, z: f64) -> Plane {
        let u = (b - a).normalize_or_zero();
        Plane { o: a.extend(z), u, n: -u.perp() }
    }
    fn p(&self, x: f64, z: f64, d: f64) -> DVec3 {
        self.o + (self.u * x + self.n * d).extend(z)
    }
    /// 壁から d.0〜d.1 だけ出た箱
    fn boxed(&self, out: &mut Soup, x: (f64, f64), z: (f64, f64), d: (f64, f64), mat: u8) {
        out.slab(self.p(x.0, z.0, d.0), (self.u * (x.1 - x.0)).extend(0.0), DVec3::Z * (z.1 - z.0), (self.n * (d.1 - d.0)).extend(0.0), mat);
    }
    /// 石の枠の付いた窓。cap なら、上に三角の飾りを載せる。
    fn window(&self, c: &mut Classic, x: f64, (z, w, h): Panes, cap: bool) {
        let (x0, x1, z0, z1) = (x - w / 2.0, x + w / 2.0, z - h / 2.0, z + h / 2.0);
        self.boxed(&mut c.iron, (x0, x1), (z0, z1), (0.0, 0.05), WINDOW);
        for (a, b) in [((x0 - 0.24, x0), (z0 - 0.1, z1 + 0.1)), ((x1, x1 + 0.24), (z0 - 0.1, z1 + 0.1)), ((x0 - 0.24, x1 + 0.24), (z1, z1 + 0.3))] {
            self.boxed(&mut c.stone, a, b, (0.0, 0.2), BASE);
        }
        self.boxed(&mut c.stone, (x0 - 0.35, x1 + 0.35), (z0 - 0.28, z0), (0.0, 0.32), BASE);
        // 縦と横の桟
        self.boxed(&mut c.iron, (x - 0.035, x + 0.035), (z0, z1), (0.05, 0.1), BASE);
        for k in 1..3 {
            let z = z0 + h * k as f64 / 3.0;
            self.boxed(&mut c.iron, (x0, x1), (z - 0.03, z + 0.03), (0.05, 0.09), BASE);
        }
        if cap {
            self.gable(&mut c.stone, (x0 - 0.45, x1 + 0.45), z1 + 0.3, 0.5, 0.36);
        }
    }
    /// 三角の破風。底辺の高さ z から rise だけ立ち上がる。
    fn gable(&self, out: &mut Soup, x: (f64, f64), z: f64, rise: f64, d: f64) {
        let (l, r, t) = ((x.0, z), (x.1, z), ((x.0 + x.1) / 2.0, z + rise));
        let at = |p: (f64, f64), d: f64| self.p(p.0, p.1, d);
        out.face(&[vec![at(l, d), at(r, d), at(t, d)]], BASE);
        for (p, q) in [(r, t), (t, l), (l, r)] {
            out.face(&[vec![at(p, d), at(p, 0.0), at(q, 0.0), at(q, d)]], BASE);
        }
    }
}

/// 軒の蛇腹：上ほど張り出す3段の石
fn cornice(out: &mut Soup, pl: &Plane, l: f64, top: f64, deep: f64) {
    for (z0, z1, k) in [(-1.9, -1.2, 0.12), (-1.2, -0.75, 0.35), (-0.75, -0.3, 0.7), (-0.3, 0.0, 1.0)] {
        let d = deep * k;
        pl.boxed(out, (-d, l + d), (top + z0, top + z1), (0.0, d), BASE);
        // 下から見える裏の面
        out.face(&[vec![pl.p(-d, top + z0, 0.0), pl.p(l + d, top + z0, 0.0), pl.p(l + d, top + z0, d), pl.p(-d, top + z0, d)]], BASE);
    }
}

/// 折れ線の1辺の立面。w は壁の長さ。
fn elevation(c: &mut Classic, a: DVec2, b: DVec2, f: &Front, blank: bool) {
    let pl = Plane::new(a, b, f.z.0);
    let l = a.distance(b);
    let top = f.z.1 - f.z.0;
    let wall = vec![pl.p(0.0, -1.0, 0.0), pl.p(l, -1.0, 0.0), pl.p(l, top, 0.0), pl.p(0.0, top, 0.0)];
    if f.brick { &mut c.brick } else { &mut c.stone }.face(&[wall], BASE);
    // 腰の石と、白い縞
    pl.boxed(&mut c.stone, (-0.12, l + 0.12), (-1.0, 0.9), (0.0, 0.14), BASE);
    let mut z = 1.35;
    while z < f.stripes {
        pl.boxed(&mut c.stone, (-0.04, l + 0.04), (z, z + 0.38), (0.0, 0.05), BASE);
        z += 0.9;
    }
    if !f.brick {
        // 階の境の帯
        pl.boxed(&mut c.stone, (-0.15, l + 0.15), (top * 0.47, top * 0.47 + 0.3), (0.0, 0.18), BASE);
    }
    cornice(&mut c.stone, &pl, l, top, f.eaves);
    // 両端の付け柱
    if l > 3.2 {
        for x in [0.0, l - 0.85] {
            pl.boxed(&mut c.stone, (x, x + 0.85), (0.9, top - 1.9), (0.0, 0.22), BASE);
            pl.boxed(&mut c.stone, (x - 0.1, x + 0.95), (top - 2.7, top - 1.9), (0.0, 0.34), BASE);
        }
    }
    // 少し足りないだけの壁にも窓を付ける。左右の塔で窓の数が変わるのを防ぐ。
    let n = ((l - 1.8) / f.bay + 0.15).floor() as usize;
    if blank || n == 0 {
        return;
    }
    let step = (l - 1.8) / n as f64;
    for i in 0..n {
        let x = 0.9 + step * (i as f64 + 0.5);
        for (k, w) in f.rows.iter().enumerate() {
            pl.window(c, x, *w, k + 1 == f.rows.len() && f.rows.len() > 1 || k == 0 && f.brick);
        }
    }
}

/// 建物の外周に立面を付け、軒の高さに平らな屋根を張る。skip は、窓を付けない辺。
pub fn block(c: &mut Classic, ring: &[DVec2], f: &Front, skip: impl Fn(DVec2, DVec2) -> bool) {
    let r = region::points(&tidy(ring)).into_iter().map(|p| p / 1000.0).collect::<Vec<_>>();
    for i in 0..r.len() {
        let (a, b) = (r[i], r[(i + 1) % r.len()]);
        elevation(c, a, b, f, skip(a, b));
    }
    c.stone.face(&[r.iter().map(|p| p.extend(f.z.1)).collect()], BASE);
}

/// 反時計回りにそろえ、短い折れと、直線の途中の点を除く
fn tidy(ring: &[DVec2]) -> region::Ring {
    let whole = region::grow(&region::grow(&[region::Region { outline: mm(ring), holes: vec![] }], -350.0), 350.0);
    let r = whole.into_iter().max_by(|a, b| a.area().total_cmp(&b.area())).map_or_else(|| mm(ring), |r| r.outline);
    // 縮めて広げると、角の手前に点が残る。残したままだと、1つの壁が分かれて、窓の数が変わる。
    let mut p = region::points(&r);
    let mut i = 0;
    while i < p.len() && p.len() > 3 {
        let (a, b, c) = (p[(i + p.len() - 1) % p.len()], p[i], p[(i + 1) % p.len()]);
        if (b - a).angle_to(c - b).abs() < 0.02 {
            p.remove(i);
            i = i.saturating_sub(1);
        } else {
            i += 1;
        }
    }
    p.into_iter().map(Into::into).collect()
}

/// 回転体。輪郭は、中心からの距離と高さの並びで、下から上へたどる。sides は辺の数。
pub fn lathe(out: &mut Soup, c: DVec2, turn: f64, sides: usize, line: &[(f64, f64)]) {
    let at = |i: usize, (r, z): (f64, f64)| (c + DVec2::from_angle(turn + (i % sides) as f64 / sides as f64 * TAU) * r).extend(z);
    for w in line.windows(2) {
        for i in 0..sides {
            let mut q = vec![at(i, w[0]), at(i + 1, w[0])];
            if w[1].0 > 1e-3 {
                q.push(at(i + 1, w[1]));
            }
            q.push(at(i, w[1]));
            out.face(&[q], BASE);
        }
    }
}

/// 半球に近い丸屋根の輪郭
fn cap(r: f64, z: f64, tall: f64, n: usize) -> Vec<(f64, f64)> {
    (0..=n).map(|i| i as f64 / n as f64 * PI / 2.0).map(|a| (r * a.cos(), z + tall * a.sin())).map(|(r, z)| (if r < 1e-6 { 0.0 } else { r }, z)).collect()
}

/// 塔屋：四角い石の台、八角の胴、緑青の丸屋根と尖った棒。half は台の幅の半分。
fn turret(c: &mut Classic, at: DVec2, u: DVec2, z: f64, half: f64, square: f64) {
    let turn = u.to_angle();
    for i in 0..4 {
        let d = u.rotate(DVec2::from_angle(i as f64 * PI / 2.0));
        let (a, b) = (at + (d + d.perp() * -1.0) * half, at + (d + d.perp()) * half);
        let pl = Plane::new(a, b, z);
        let l = half * 2.0;
        c.brick.face(&[vec![pl.p(0.0, 0.0, 0.0), pl.p(l, 0.0, 0.0), pl.p(l, square, 0.0), pl.p(0.0, square, 0.0)]], BASE);
        for x in [0.0, l - 1.0] {
            pl.boxed(&mut c.stone, (x, x + 1.0), (0.0, square), (0.0, 0.18), BASE);
        }
        for (z0, z1, d) in [(0.0, 0.5, 0.25), (square - 0.7, square - 0.35, 0.25), (square - 0.35, square, 0.5)] {
            pl.boxed(&mut c.stone, (-d, l + d), (z0, z1), (0.0, d), BASE);
        }
        // 丸窓と、その周りの石の輪
        let disc = |r: f64, d: f64| (0..20).map(|k| { let a = k as f64 / 20.0 * TAU; pl.p(l / 2.0 + a.cos() * r, square * 0.5 + a.sin() * r, d) }).collect::<Vec<_>>();
        c.stone.face(&[disc(0.95, 0.12)], BASE);
        c.iron.face(&[disc(0.62, 0.16)], WINDOW);
        // 石の台の上の面
        c.stone.face(&[vec![pl.p(0.0, square, 0.5), pl.p(l, square, 0.5), (at).extend(z + square)]], BASE);
    }
    let (r, z) = (half * 0.74, z + square);
    lathe(&mut c.stone, at, turn + PI / 8.0, 8, &[(r + 0.25, z), (r + 0.25, z + 0.4), (r, z + 0.4), (r, z + 2.0), (r + 0.4, z + 2.0), (r + 0.4, z + 2.3), (0.0, z + 2.3)]);
    for i in 0..8 {
        let d = DVec2::from_angle(turn + (i as f64 + 0.0) / 8.0 * TAU);
        let q = at + d * (r * (PI / 8.0).cos() + 0.02);
        c.iron.block(q.extend(z + 0.6), d.perp(), DVec3::new(-0.36, -0.03, 0.0), DVec3::new(0.36, 0.03, 1.15), WINDOW);
    }
    lathe(&mut c.copper, at, turn, 24, &cap(r * 0.95, z + 2.3, r * 0.95, 7));
    let top = z + 2.3 + r * 0.95;
    lathe(&mut c.copper, at, 0.0, 10, &[(0.35, top - 0.1), (0.42, top + 0.35), (0.1, top + 0.7), (0.05, top + 3.0), (0.0, top + 3.1)]);
}

/// 円柱と、その柱頭と台。
fn pillar(out: &mut Soup, at: DVec2, u: DVec2, z: (f64, f64), r: f64) {
    out.block(at.extend(z.0), u, DVec3::new(-r * 1.4, -r * 1.4, 0.0), DVec3::new(r * 1.4, r * 1.4, 0.5), BASE);
    lathe(out, at, 0.0, 20, &[(r * 1.2, z.0 + 0.5), (r * 1.2, z.0 + 0.75), (r, z.0 + 0.9), (r * 0.86, z.1 - 1.0), (r * 1.1, z.1 - 0.85), (r * 1.45, z.1 - 0.25)]);
    out.block(at.extend(z.1 - 0.25), u, DVec3::new(-r * 1.55, -r * 1.55, 0.0), DVec3::new(r * 1.55, r * 1.55, 0.25), BASE);
}

/// 寄棟の屋根。half は軒の、flat は頂部の長さの半分。縁を外へ反らせた曲面にする。
fn hip(out: &mut Soup, o: DVec2, u: DVec2, half: DVec2, flat: DVec2, z: (f64, f64)) {
    const N: usize = 6;
    let ring = |k: usize| {
        let t = k as f64 / N as f64;
        // 下ほど急な、まるい断面
        let (h, y) = (half + (flat - half) * (1.0 - (t * PI / 2.0).cos()), z.0 + (z.1 - z.0) * (t * PI / 2.0).sin());
        [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|s| (o + u * h.x * s.0 + u.perp() * h.y * s.1).extend(y))
    };
    for k in 0..N {
        let (a, b) = (ring(k), ring(k + 1));
        for i in 0..4 {
            out.face(&[vec![a[i], a[(i + 1) % 4], b[(i + 1) % 4], b[i]]], BASE);
        }
    }
    out.face(&[ring(N).to_vec()], BASE);
}

/// 大きな半円のアーチの正面と、その奥へ続くかまぼこ形の屋根
#[allow(clippy::too_many_arguments)]
fn vault(c: &mut Classic, mid: DVec2, n: DVec2, z: f64, r: f64, deep: f64) {
    let u = n.perp();
    const N: usize = 30;
    let at = |a: f64, r: f64, d: f64| (mid + u * (a.cos() * r) + n * d).extend(z + a.sin() * r);
    let ang = |k: usize| k as f64 / N as f64 * PI;
    // 内側の半円の窓と、れんがと石を交互に並べた輪
    let inner = r * 0.56;
    let mut half: Vec<DVec3> = (0..=N).map(|k| at(ang(k), inner, -0.5)).collect();
    half.dedup_by(|a, b| a.distance(*b) < 1e-6);
    c.iron.face(&[half], WINDOW);
    for k in 0..N {
        let (a, b) = (ang(k), ang(k + 1));
        let face = |out: &mut Soup, r0: f64, r1: f64, d: f64| out.face(&[vec![at(a, r0, d), at(a, r1, d), at(b, r1, d), at(b, r0, d)]], BASE);
        face(if k % 3 == 1 { &mut c.stone } else { &mut c.brick }, inner, r * 0.93, 0.0);
        // 窓の見込み、軒の輪、屋根
        c.stone.face(&[vec![at(a, inner, 0.0), at(b, inner, 0.0), at(b, inner, -0.5), at(a, inner, -0.5)]], BASE);
        face(&mut c.copper, r * 0.93, r * 1.06, 0.5);
        c.copper.face(&[vec![at(a, r * 0.93, 0.5), at(b, r * 0.93, 0.5), at(b, r * 0.93, 0.0), at(a, r * 0.93, 0.0)]], BASE);
        c.copper.face(&[vec![at(a, r * 1.06, 0.5), at(a, r * 1.06, -deep), at(b, r * 1.06, -deep), at(b, r * 1.06, 0.5)]], BASE);
    }
    // 窓を3つに分ける2本の柱
    for s in [-1.0, 1.0] {
        let x = inner * 0.42;
        c.stone.block((mid + u * s * x - n * 0.35).extend(z), u, DVec3::new(-0.3, -0.25, 0.0), DVec3::new(0.3, 0.25, (inner * inner - x * x).sqrt()), BASE);
    }
    for k in 1..9 {
        let x = inner * (k as f64 / 4.5 - 1.0);
        c.iron.block((mid + u * x - n * 0.47).extend(z), u, DVec3::new(-0.04, -0.03, 0.0), DVec3::new(0.04, 0.03, (inner * inner - x * x).max(0.0).sqrt()), BASE);
    }
    // 頂部の像の代わりの、小さな塊
    c.copper.block((mid + n * 0.1).extend(z + r * 1.06), u, DVec3::new(-1.1, -0.35, 0.0), DVec3::new(1.1, 0.35, 0.6), BASE);
    for x in [-0.55, 0.55] {
        c.copper.column((mid + u * x + n * 0.1).extend(z + r * 1.06 + 0.6), 0.28, 1.0, BASE);
    }
}

const HALL: Front = Front { z: (0.0, 15.2), brick: true, bay: 3.7, rows: &[(3.4, 1.5, 2.7), (9.7, 1.7, 3.3)], stripes: 5.6, eaves: 1.0 };
/// 公会堂の長い方の向き（ラジアン）。輪郭の南北の辺から求めた。
const HALL_TURN: f64 = -0.036;

/// 大阪市中央公会堂。赤れんがに白い石の帯、東西の大きなアーチ、緑青の屋根と8つの塔屋。
pub fn hall(ring: &[DVec2], z: f64, night: &mut Night) -> Classic {
    let mut c = Classic::default();
    let f = Front { z: (z, z + HALL.z.1), ..HALL };
    let u = DVec2::from_angle(HALL_TURN);
    let mid = { let (lo, hi) = bounds(ring.iter().copied()); (lo + hi) / 2.0 };
    let at = |x: f64, y: f64| mid + u * x + u.perp() * y;
    let local = |p: DVec2| dvec2((p - mid).dot(u), (p - mid).dot(u.perp()));
    // 東西のアーチの下は、列柱と入口にするので、窓を付けない
    let porch = |a: DVec2, b: DVec2| { let q = local((a + b) / 2.0); q.x.abs() > 27.0 && q.y.abs() < 5.0 };
    block(&mut c, ring, &f, porch);
    let eave = f.z.1;
    // 中央の広間の上の壁と、大きな屋根
    let (hx, hy) = (21.5, 14.6);
    let core = [at(-hx, -hy), at(hx, -hy), at(hx, hy), at(-hx, hy)];
    for i in 0..4 {
        let pl = Plane::new(core[i], core[(i + 1) % 4], eave);
        let l = core[i].distance(core[(i + 1) % 4]);
        c.brick.face(&[vec![pl.p(0.0, 0.0, 0.0), pl.p(l, 0.0, 0.0), pl.p(l, 4.0, 0.0), pl.p(0.0, 4.0, 0.0)]], BASE);
        let n = (l / 3.4).round() as usize;
        for k in 0..n {
            let x = l * (k as f64 + 0.5) / n as f64;
            pl.window(&mut c, x, (1.9, 1.5, 2.1), false);
            pl.boxed(&mut c.stone, (x - l / n as f64 / 2.0 - 0.3, x - l / n as f64 / 2.0 + 0.3), (0.0, 3.4), (0.0, 0.2), BASE);
        }
        for (z0, z1, d) in [(3.3, 3.7, 0.35), (3.7, 4.0, 0.75)] {
            pl.boxed(&mut c.stone, (-d, l + d), (z0, z1), (0.0, d), BASE);
        }
    }
    hip(&mut c.copper, mid, u, dvec2(hx + 0.6, hy + 0.6), dvec2(hx - 6.5, hy - 8.0), (eave + 4.0, z + 26.4));
    // 頂部の縁飾りと、屋根の丸い窓
    for i in 0..4 {
        let h = dvec2(hx - 6.5, hy - 8.0);
        let s = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
        let q = |k: usize| at(h.x * s[k % 4].0, h.y * s[k % 4].1).extend(z + 26.4);
        beam(&mut c.copper, q(i), q(i + 1), 0.25, (0.0, 0.55));
    }
    for side in [-1.0, 1.0] {
        for k in 0..6 {
            let p = at((k as f64 - 2.5) * 5.6, side * (hy - 0.9));
            let n = u.perp() * side;
            let ring = |r: f64, d: f64| (0..16).map(|i| { let a = i as f64 / 16.0 * TAU; (p + n.perp() * -(a.cos() * r) + n * d).extend(z + 22.3 + a.sin() * r) }).collect::<Vec<_>>();
            for i in 0..16 {
                let (a, b) = (ring(1.05, 0.5), ring(1.05, -2.6));
                c.copper.face(&[vec![a[i], b[i], b[(i + 1) % 16], a[(i + 1) % 16]]], BASE);
            }
            let front = ring(1.05, 0.5);
            let flip = crate::city::soup::normal(&front).dot(n.extend(0.0)) < 0.0;
            let turn = |mut v: Vec<DVec3>| { if flip { v.reverse(); } v };
            c.copper.face(&[turn(front)], BASE);
            c.iron.face(&[turn(ring(0.68, 0.54))], WINDOW);
        }
    }
    // 四隅の棟の、丸みのある濃い色の屋根
    for (x, y) in [(-20.2, 18.4), (-21.6, -17.2), (19.0, 17.8), (17.8, -18.0)] {
        if inside(at(x, y), ring) {
            hip(&mut c.slate, at(x, y), u, dvec2(7.0, 4.0), dvec2(4.6, 1.8), (eave, eave + 4.6));
        }
    }
    // 塔屋：東西の正面の両脇と、南北の出入口の上
    for (x, y) in [(28.6, 10.2), (28.7, -11.6), (-28.2, 12.5), (-28.7, -9.0)] {
        turret(&mut c, at(x, y), u, eave, 2.7, 4.0);
    }
    for (x, y) in [(-15.3, 25.2), (14.4, 24.9), (-16.6, -24.1), (12.9, -25.2)] {
        turret(&mut c, at(x, y), u, eave, 2.3, 3.2);
    }
    // 東西の正面
    for (n, x, y) in [(u, 28.8, -0.55), (-u, -28.8, 1.9)] {
        let r = 7.6;
        let front = at(x, y);
        vault(&mut c, front + n * 1.2, n, eave, r, 9.5);
        // 列柱の後ろの壁。アーチの足元を受ける。
        let side = n.perp();
        let (a, b) = (front + n * 0.6 - side * (r * 1.06), front + n * 0.6 + side * (r * 1.06));
        let pl = Plane::new(a, b, z);
        let l = r * 2.12;
        c.stone.face(&[vec![pl.p(0.0, -1.0, 0.0), pl.p(l, -1.0, 0.0), pl.p(l, 6.2, 0.0), pl.p(0.0, 6.2, 0.0)]], BASE);
        c.brick.face(&[vec![pl.p(0.0, 6.2, 0.0), pl.p(l, 6.2, 0.0), pl.p(l, HALL.z.1, 0.0), pl.p(0.0, HALL.z.1, 0.0)]], BASE);
        cornice(&mut c.stone, &pl, l, HALL.z.1, 2.2);
        c.stone.face(&[vec![pl.p(0.0, HALL.z.1, 0.0), pl.p(0.0, HALL.z.1, 2.2), pl.p(l, HALL.z.1, 2.2), pl.p(l, HALL.z.1, 0.0)]], BASE);
        for k in 0..3 {
            let x = l / 2.0 + (k as f64 - 1.0) * 4.2;
            pl.window(&mut c, x, (9.6, 1.6, 2.8), false);
            pl.boxed(&mut c.iron, (x - 0.95, x + 0.95), (1.5, 4.6), (0.0, 0.06), BASE);
            pl.boxed(&mut c.stone, (x - 1.3, x + 1.3), (4.6, 5.0), (0.0, 0.3), BASE);
            pl.boxed(&mut c.copper, (x - 1.6, x + 1.6), (5.0, 5.12), (0.0, 1.7), BASE);
            night.of(Glow::White).block(pl.p(x, 4.45, 0.4), pl.u, DVec3::new(-0.5, -0.08, 0.0), DVec3::new(0.5, 0.08, 0.1), BASE);
        }
        for k in 0..4 {
            let x = l / 2.0 + (k as f64 - 1.5) * 4.2;
            pillar(&mut c.stone, pl.p(x, 0.0, 1.35).truncate(), u, (z + 1.4, z + HALL.z.1 - 1.9), 0.62);
        }
        // 正面の階段
        for k in 0..8 {
            let d = 5.6 - k as f64 * 0.4;
            c.stone.block(front.extend(z), n, DVec3::new(0.0, -8.0, 0.0), DVec3::new(d, 8.0, 0.18 * (k + 1) as f64), BASE);
        }
    }
    light(&mut c, ring, z, night);
    c
}

/// 外壁を下から照らす光。壁の足元に、細い光の線を置く。
fn light(c: &mut Classic, ring: &[DVec2], z: f64, night: &mut Night) {
    let r: Vec<DVec2> = region::points(&tidy(ring)).into_iter().map(|p| p / 1000.0).collect();
    for i in 0..r.len() {
        let (a, b) = (r[i], r[(i + 1) % r.len()]);
        let l = a.distance(b);
        if l > 3.0 {
            let pl = Plane::new(a, b, z);
            pl.boxed(&mut c.iron, (0.5, l - 0.5), (0.0, 0.25), (1.3, 1.65), BASE);
            pl.boxed(night.of(Glow::White), (0.6, l - 0.6), (0.25, 0.29), (1.36, 1.6), BASE);
        }
    }
}

const STONE: Front = Front { z: (0.0, 15.4), brick: false, bay: 3.9, rows: &[(4.6, 1.3, 2.4), (10.0, 1.4, 2.8)], stripes: 0.0, eaves: 1.0 };

/// 中之島図書館。blocks は、中央の棟（十字形）と、左右の翼棟の輪郭。正面は西を向く。
pub fn library(blocks: &[Vec<DVec2>], z: f64, night: &mut Night) -> Classic {
    let mut c = Classic::default();
    let f = Front { z: (z, z + STONE.z.1), ..STONE };
    for (i, r) in blocks.iter().enumerate() {
        block(&mut c, r, &f, |a, b| i == 0 && a.x.max(b.x) < -44.0);
        light(&mut c, r, z, night);
        // 棟ごとの、緩い勾配の屋根
        let (lo, hi) = bounds(r.iter().copied());
        if i > 0 {
            let (mid, half) = ((lo + hi) / 2.0, (hi - lo) / 2.0 - 1.0);
            hip(&mut c.slate, mid, DVec2::from_angle(-0.05), half - 0.6, dvec2(half.x - 5.5, 0.5), (f.z.1, f.z.1 + 3.4));
        }
    }
    let Some(main) = blocks.first() else { return c };
    // 十字の交わる所の、銅板のドーム
    let u = DVec2::from_angle(-0.05);
    let at = dvec2(-31.0, 17.3);
    let top = f.z.1;
    if inside(at, main) {
        for (half, z0, z1) in [(7.4, 0.0, 2.6), (7.9, 2.6, 3.1)] {
            c.stone.block(at.extend(top), u, DVec3::new(-half, -half, z0), DVec3::new(half, half, z1), BASE);
        }
        let mut line = vec![(7.4, top + 3.1), (7.4, top + 3.9), (6.9, top + 3.9)];
        line.extend(cap(6.8, top + 3.9, 6.4, 10).into_iter().filter(|p| p.0 > 2.2));
        line.extend([(2.7, top + 10.1), (2.7, top + 10.9), (2.9, top + 11.0), (1.2, top + 11.4), (0.3, top + 11.7), (0.12, top + 13.4), (0.0, top + 13.5)]);
        lathe(&mut c.copper, at, 0.0, 32, &line);
        // 南北と東の棟の屋根
        for (o, half) in [(at + dvec2(0.4, 14.5), dvec2(6.6, 6.6)), (at + dvec2(-0.9, -14.5), dvec2(6.6, 6.6))] {
            hip(&mut c.slate, o, u, half, dvec2(0.6, half.y - 1.0), (top, top + 3.0));
        }
    }
    // 西の正面：4本の円柱と三角の破風、広い階段
    let face = dvec2(-48.4, 17.8);
    let n = -u;
    let side = n.perp();
    let pl = Plane::new(face - side * 6.9, face + side * 6.9, z);
    let l = 13.8;
    // 柱の並ぶ玄関の奥行きと、玄関の床の高さ（m）
    const DEEP: f64 = 4.2;
    const FLOOR: f64 = 3.0;
    let high = STONE.z.1;
    pl.boxed(&mut c.stone, (0.0, l), (-1.0, FLOOR), (0.0, DEEP), BASE);
    pl.boxed(&mut c.stone, (0.0, l), (high - 2.4, high), (0.0, DEEP), BASE);
    c.stone.face(&[vec![pl.p(0.0, high - 2.4, 0.0), pl.p(l, high - 2.4, 0.0), pl.p(l, high - 2.4, DEEP), pl.p(0.0, high - 2.4, DEEP)]], BASE);
    let lintel = Plane { o: pl.p(0.0, 0.0, DEEP), u: pl.u, n: pl.n };
    cornice(&mut c.stone, &lintel, l, high, 0.8);
    lintel.gable(&mut c.stone, (-0.6, l + 0.6), high, 3.0, 0.5);
    // 破風の奥へ続く屋根
    let ridge = |d: f64| pl.p(l / 2.0, high + 3.0, d);
    for (x, flip) in [(-0.6, false), (l + 0.6, true)] {
        let mut q = vec![pl.p(x, high, DEEP), ridge(DEEP), ridge(-9.0), pl.p(x, high, -9.0)];
        if flip {
            q.reverse();
        }
        c.slate.face(&[q], BASE);
    }
    for k in 0..4 {
        let x = 1.1 + (l - 2.2) * k as f64 / 3.0;
        pillar(&mut c.stone, pl.p(x, 0.0, DEEP - 1.0).truncate(), u, (z + FLOOR, z + high - 2.4), 0.62);
    }
    pl.boxed(&mut c.iron, (l / 2.0 - 1.3, l / 2.0 + 1.3), (FLOOR, FLOOR + 4.2), (0.0, 0.08), BASE);
    pl.boxed(&mut c.stone, (l / 2.0 - 1.8, l / 2.0 + 1.8), (FLOOR + 4.2, FLOOR + 4.9), (0.0, 0.5), BASE);
    night.of(Glow::White).block(pl.p(l / 2.0, FLOOR + 7.0, 1.6), pl.u, DVec3::new(-0.25, -0.25, 0.0), DVec3::new(0.25, 0.25, 0.7), BASE);
    for k in 0..17 {
        let d = DEEP + 6.2 - k as f64 * 0.365;
        c.stone.block(pl.p(l / 2.0, 0.0, 0.0), pl.n, DVec3::new(0.0, -4.6, 0.0), DVec3::new(d, 4.6, FLOOR * (k + 1) as f64 / 17.0), BASE);
    }
    for x in [0.2, l - 2.2] {
        pl.boxed(&mut c.stone, (x, x + 2.0), (-1.0, FLOOR), (DEEP, DEEP + 6.0), BASE);
    }
    c
}

/// 壁の前に、石の台、2本ずつ組にした円柱、三角の破風を付ける。x は壁の左端からの位置。
fn pavilion(c: &mut Classic, pl: &Plane, x: f64, z: f64) {
    // 幅の半分と、壁からの出
    const HALF: f64 = 3.7;
    const OUT: f64 = 1.25;
    for s in [-1.0, 1.0] {
        let mid = x + s * (HALF - 1.0);
        pl.boxed(&mut c.stone, (mid - 1.0, mid + 1.0), (-1.0, 2.0), (0.0, OUT), BASE);
        for k in [-0.48, 0.48] {
            pillar(&mut c.stone, pl.p(mid + k, 0.0, OUT - 0.5).truncate(), pl.u, (z + 2.0, z + 7.4), 0.33);
        }
    }
    pl.boxed(&mut c.stone, (x - HALF, x + HALF), (7.4, 8.3), (0.0, OUT), BASE);
    c.stone.face(&[vec![pl.p(x - HALF, 7.4, 0.0), pl.p(x + HALF, 7.4, 0.0), pl.p(x + HALF, 7.4, OUT), pl.p(x - HALF, 7.4, OUT)]], BASE);
    pl.boxed(&mut c.stone, (x - HALF - 0.2, x + HALF + 0.2), (8.3, 8.6), (0.0, OUT + 0.25), BASE);
    pl.gable(&mut c.stone, (x - HALF - 0.2, x + HALF + 0.2), 8.6, 1.9, OUT + 0.2);
}

/// 日本銀行大阪支店旧館。石の外壁と緑青の屋根、中央のドーム、東の玄関。
pub fn bank(ring: &[DVec2], z: f64, night: &mut Night) -> Classic {
    let mut c = Classic::default();
    let f = Front { z: (z, z + 13.2), rows: &[(3.4, 1.3, 2.6), (9.0, 1.3, 2.5)], bay: 3.4, ..STONE };
    // 東へ張り出した車寄せは、別に作る
    let porch = region::Region { outline: mm(&crate::build::corners(dvec2(-258.6, 0.0), dvec2(-240.0, 60.0))), holes: vec![] };
    let ring = &region::minus(&[region::Region { outline: mm(ring), holes: vec![] }], &[porch]).into_iter().max_by(|a, b| a.area().total_cmp(&b.area())).map_or_else(|| ring.to_vec(), |r| region::points(&r.outline).into_iter().map(|p| p / 1000.0).collect());
    let r: Vec<DVec2> = region::points(&tidy(ring)).into_iter().map(|p| p / 1000.0).collect();
    block(&mut c, ring, &f, |a, b| a.x.min(b.x) > -259.5);
    light(&mut c, ring, z, night);
    // 緑青の軒と手すり
    for i in 0..r.len() {
        let (a, b) = (r[i], r[(i + 1) % r.len()]);
        let pl = Plane::new(a, b, f.z.1);
        let l = a.distance(b);
        pl.boxed(&mut c.copper, (-1.0, l + 1.0), (0.0, 0.22), (-0.2, 1.05), BASE);
        pl.boxed(&mut c.copper, (-0.6, l + 0.6), (1.0, 1.2), (0.2, 0.55), BASE);
        for k in 0..(l / 0.5) as usize {
            pl.boxed(&mut c.copper, (k as f64 * 0.5, k as f64 * 0.5 + 0.18), (0.22, 1.0), (0.25, 0.5), BASE);
        }
    }
    // 角に近い所に付く、対の柱と破風。長い壁では両端に付ける。
    for i in 0..r.len() {
        let (a, b) = (r[i], r[(i + 1) % r.len()]);
        let pl = Plane::new(a, b, z);
        let l = a.distance(b);
        if l > 18.0 {
            pavilion(&mut c, &pl, 5.6, z);
            pavilion(&mut c, &pl, l - 5.6, z);
        }
    }
    let u = DVec2::from_angle(-0.035);
    let (at, top) = (dvec2(-275.3, 30.6), f.z.1);
    // 南北の棟と、中央の棟の屋根。大きさは PLATEAU の屋根による。
    for (o, half, flat) in [(dvec2(-275.5, 56.8), dvec2(13.0, 5.6), dvec2(8.0, 0.4)), (dvec2(-277.0, 6.0), dvec2(13.0, 5.6), dvec2(8.0, 0.4)), (dvec2(-275.3, 31.0), dvec2(9.5, 19.5), dvec2(3.0, 16.0))] {
        hip(&mut c.copper, o, u, half, flat, (top, top + 3.6));
    }
    let mut line = vec![(6.9, top + 2.0), (6.9, top + 4.4), (7.3, top + 4.5), (7.3, top + 5.0), (6.5, top + 5.0)];
    line.extend(cap(6.5, top + 5.0, 5.2, 10).into_iter().filter(|p| p.0 > 0.9));
    line.extend([(1.0, top + 10.6), (0.7, top + 11.4), (0.2, top + 11.8), (0.08, top + 14.0), (0.0, top + 14.1)]);
    lathe(&mut c.copper, at, 0.0, 32, &line);
    // ドームの縦の筋
    for i in 0..32 {
        let d = DVec2::from_angle((i as f64 + 0.5) / 32.0 * TAU);
        let arc = cap(6.55, top + 5.0, 5.25, 8);
        for w in arc.windows(2).take(7) {
            beam(&mut c.copper, (at + d * w[0].0 + d.perp() * -0.06).extend(w[0].1), (at + d * w[1].0 + d.perp() * -0.06).extend(w[1].1), 0.001, (0.0, 0.08));
        }
    }
    // 東の玄関の両脇の小塔と、車寄せ
    let face = dvec2(-258.4, 30.6);
    let side = u.perp();
    for s in [-1.0, 1.0] {
        let p = face + side * s * 5.6 - u * 1.6;
        c.stone.block(p.extend(z), u, DVec3::new(-1.7, -1.7, 0.0), DVec3::new(1.7, 1.7, 14.6), BASE);
        c.copper.block(p.extend(z + 14.6), u, DVec3::new(-1.9, -1.9, 0.0), DVec3::new(1.9, 1.9, 0.35), BASE);
        lathe(&mut c.copper, p, PI / 8.0, 8, &[(1.3, z + 14.9), (1.3, z + 16.6), (1.6, z + 16.7)]);
        lathe(&mut c.copper, p, 0.0, 16, &cap(1.5, z + 16.7, 1.6, 6));
        lathe(&mut c.copper, p, 0.0, 6, &[(0.1, z + 18.2), (0.05, z + 19.3), (0.0, z + 19.4)]);
    }
    let pl = Plane::new(face - side * 3.8, face + side * 3.8, z);
    let o = 5.4;
    pl.boxed(&mut c.stone, (0.0, 7.6), (-1.0, 0.5), (0.0, o), BASE);
    pl.boxed(&mut c.stone, (0.0, 7.6), (6.6, 8.2), (0.0, o), BASE);
    c.stone.face(&[vec![pl.p(0.0, 6.6, 0.0), pl.p(7.6, 6.6, 0.0), pl.p(7.6, 6.6, o), pl.p(0.0, 6.6, o)]], BASE);
    pl.boxed(&mut c.stone, (-0.3, 7.9), (8.2, 8.5), (0.0, o + 0.3), BASE);
    for x in [0.7, 2.0, 5.6, 6.9] {
        pillar(&mut c.stone, pl.p(x, 0.0, o - 0.7).truncate(), u, (z + 0.5, z + 6.6), 0.36);
    }
    pl.boxed(&mut c.iron, (2.6, 5.0), (0.5, 4.6), (0.0, 0.08), BASE);
    let up = Plane { o: pl.p(-1.9, f.z.1 - z, 1.0), u: pl.u, n: pl.n };
    up.gable(&mut c.copper, (0.0, 11.4), 0.2, 2.6, 0.5);
    night.of(Glow::White).block(pl.p(3.8, 6.0, o / 2.0), pl.u, DVec3::new(-0.3, -0.3, 0.0), DVec3::new(0.3, 0.3, 0.5), BASE);
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cross() -> Vec<DVec2> {
        crate::build::corners(dvec2(10.0, 0.0), dvec2(74.0, 26.0))
    }

    #[test]
    fn walls_face_outward_and_reach_the_eaves() {
        let mut c = Classic::default();
        let ring = cross();
        block(&mut c, &ring, &HALL, |_, _| false);
        let mid = dvec2(42.0, 13.0);
        for t in c.brick.idx.chunks_exact(3) {
            let t = [0, 1, 2].map(|i| c.brick.pos[t[i] as usize]);
            assert!(crate::city::soup::normal(&t).truncate().dot(t[0].truncate() - mid) > 0.0);
        }
        let top = c.stone.pos.iter().map(|p| p.z).fold(f64::MIN, f64::max);
        assert!((top - HALL.z.1).abs() < 1e-9 && !c.iron.idx.is_empty(), "{top}");
    }

    #[test]
    fn domes_close_at_the_top() {
        let mut s = Soup::default();
        lathe(&mut s, DVec2::ZERO, 0.0, 64, &cap(5.0, 0.0, 5.0, 12));
        // 真上から見た面積は、円の面積に近い
        assert!((s.seen_from_above() - PI * 25.0).abs() < 0.5, "{}", s.seen_from_above());
        assert!(s.pos.iter().all(|p| p.length() < 5.0 + 1e-9));
    }

    #[test]
    fn walls_are_not_split_at_the_corners() {
        // 1辺の途中に点があり、もう1辺に浅い段のある長方形
        let ring = [(0.0, 0.0), (12.0, 0.0), (12.0, 4.0), (12.0, 9.0), (5.0, 9.0), (5.0, 9.2), (0.0, 9.2)].map(|(x, y)| dvec2(x, y));
        let r = tidy(&ring);
        assert!((4..=6).contains(&r.len()), "{r:?}");
        let p = region::points(&r);
        assert!((0..p.len()).any(|i| (p[i].distance(p[(i + 1) % p.len()]) - 12_000.0).abs() < 5.0));
    }
}
