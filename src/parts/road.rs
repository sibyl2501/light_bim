//! 道路、橋、植栽の部品のうち、並べて使う区画と、標識や設備。作り方の決まりは parts/mod.rs にある。

use super::*;

/// 車道の1区画。長さの向き（y）に並べると、中央線と外側線がつながる。
pub(super) fn carriageway(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let top = h - 0.004;
    cube(m, [-x, -y, 0.0], [x, y, top], DARK);
    for s in [-1.0, 1.0] {
        let e = s * (x - 0.25);
        cube(m, [e - 0.075, -y, top + 0.0002], [e + 0.075, y, h], WHITE);
    }
    // 中央線：5m の線と 5m の間隔
    let n = (y * 2.0 / 10.0).round().max(1.0) as u32;
    let step = y * 2.0 / n as f32;
    for i in 0..n {
        let a = -y + step * (i as f32 + 0.25);
        cube(m, [-0.075, a, top + 0.0002], [0.075, a + step * 0.5, h], WHITE);
    }
}

/// 歩道の1区画。手前（-y）が車道の側で、縁石が付く。
pub(super) fn sidewalk(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let curb = -y + 0.15;
    let n = (x * 2.0).round().max(1.0) as u32;
    let w = x * 2.0 / n as f32;
    for i in 0..n {
        let a = -x + w * i as f32;
        soft(m, [a + 0.003, -y, 0.0], [a + w - 0.003, curb - 0.003, h], 0.012, STONE);
    }
    cube(m, [-x, curb, 0.0], [x, y, h - 0.012], CERAMIC);
    // 目地を残して平板を敷く
    let (nx, ny) = ((x * 2.0 / 0.6).round().max(1.0) as u32, ((y - curb) / 0.6).round().max(1.0) as u32);
    let (dx, dy) = (x * 2.0 / nx as f32, (y - curb) / ny as f32);
    for i in 0..nx {
        for j in 0..ny {
            let (a, b) = (-x + dx * i as f32, curb + dy * j as f32);
            cube(m, [a + 0.003, b + 0.003, h - 0.0118], [a + dx - 0.003, b + dy - 0.003, h], STONE);
        }
    }
}

/// 横断歩道。x が車道を渡る向き。
pub(super) fn crosswalk(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let n = ((x * 2.0 + 0.45) / 0.9).round().max(1.0) as u32;
    let step = (x * 2.0 - 0.45) / (n.max(2) - 1) as f32;
    for i in 0..n {
        let a = -x + step * i as f32;
        cube(m, [a, -y, 0.0], [a + 0.45, y, h], WHITE);
    }
}

/// 柱。根元に台座を付ける。
fn post(m: &mut Mesh, c: P2, r: f32, z: f32) {
    rod(m, c[0], c[1], r * 2.2, 0.0, 0.03, GALV);
    rod(m, c[0], c[1], r, 0.0305, z, GALV);
}

/// 片持ちの柱に付いた、青い案内標識
pub(super) fn guide_sign(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let px = x - 0.14;
    post(m, [px, y * 0.3], 0.12, h);
    let (lo, hi) = (h * 0.70, h * 0.985);
    for z in [lo + 0.3, hi - 0.3] {
        m.with(GALV, |m| m.bar([px - 0.1, y * 0.3, z], [-x + 0.3, y * 0.3, z], 0.05));
    }
    let edge = px - 0.35;
    soft(m, [-x, -y, lo], [edge, -y * 0.55, hi], 0.02, DENIM);
    let f = -y - 0.0035;
    let bar = |m: &mut Mesh, a: [f32; 2], b: [f32; 2]| cube(m, [a[0], f, a[1]], [b[0], -y - 0.0002, b[1]], WHITE);
    // 縁取り、進む向きの矢印、行き先を表す横線
    let (w, t) = (edge + x, hi - lo);
    bar(m, [-x + 0.06, lo + 0.06], [edge - 0.06, lo + 0.09]);
    bar(m, [-x + 0.06, hi - 0.09], [edge - 0.06, hi - 0.06]);
    bar(m, [-x + w * 0.28, lo + t * 0.15], [-x + w * 0.31, lo + t * 0.62]);
    bar(m, [-x + w * 0.12, lo + t * 0.40], [-x + w * 0.2795, lo + t * 0.44]);
    for (i, k) in [0.70, 0.52, 0.30].into_iter().enumerate() {
        bar(m, [-x + w * 0.42, lo + t * k], [-x + w * (0.90 - 0.1 * i as f32), lo + t * (k + 0.09)]);
    }
}

/// 一時停止の標識
pub(super) fn stop_sign(m: &mut Mesh, x: f32, y: f32, h: f32) {
    post(m, [0.0, y * 0.4], 0.03, h * 0.99);
    let tri = |k: f32| vec![[-x * k, h - x * 0.24 - x * 0.12 * (1.0 - k)], [0.0, h - x * 1.74 + x * 1.0 * (1.0 - k)], [x * k, h - x * 0.24 - x * 0.12 * (1.0 - k)]];
    m.stand(&tri(1.0), -y * 0.5, -y * 0.2, RED);
    m.stand(&[[-x * 0.42, h - x * 0.62], [x * 0.42, h - x * 0.62], [x * 0.42, h - x * 0.50], [-x * 0.42, h - x * 0.50]], -y * 0.62, -y * 0.505, WHITE);
}

/// 電柱
pub(super) fn utility_pole(m: &mut Mesh, x: f32, y: f32, h: f32) {
    m.loft(&[(circle(0.0, 0.0, 0.18, 16), 0.0), (circle(0.0, 0.0, 0.11, 16), h)], CERAMIC);
    for k in [0.94, 0.86] {
        cube(m, [-x, -0.19, h * k], [x, -0.115, h * k + 0.08], GALV);
        for i in [-0.9, -0.45, 0.45, 0.9] {
            rod(m, x * i, -0.152, 0.035, h * k + 0.0805, h * k + 0.24, CERAMIC);
        }
    }
    // 柱上変圧器と、支える金物
    rod(m, 0.0, y * 0.62, y * 0.36, h * 0.72, h * 0.80, GALV);
    cube(m, [-0.06, 0.12, h * 0.735], [0.06, y * 0.35, h * 0.75], GALV);
    // 足場の釘
    for i in 0..8 {
        let s = if i % 2 == 0 { 1.0f32 } else { -1.0 };
        let z = 1.8 + 0.45 * i as f32;
        cube(m, [(s * 0.1).min(s * 0.32), -0.01, z], [(s * 0.1).max(s * 0.32), 0.01, z + 0.02], GALV);
    }
}

/// マンホールのふた
pub(super) fn manhole(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let oval = |k: f32| -> Vec<P2> { circle(0.0, 0.0, 1.0, 32).into_iter().map(|p| [p[0] * x * k, p[1] * y * k]).collect() };
    m.with(DARK, |m| m.prism(&oval(1.0), &[oval(0.9)], 0.0, h));
    m.loft(&[(oval(0.89), 0.0), (oval(0.89), h * 0.8)], DARK);
    for r in [0.24, 0.46, 0.68] {
        m.with(DARK, |m| m.prism(&oval(r + 0.07), &[oval(r)], h * 0.8 + 0.0002, h));
    }
}

/// カラーコーン
pub(super) fn cone(m: &mut Mesh, x: f32, y: f32, h: f32) {
    soft(m, [-x, -y, 0.0], [x, y, 0.035], 0.008, RED);
    let r = |z: f32| x * 0.72 * (1.0 - z / h) + 0.022;
    let ring = |z: f32| circle(0.0, 0.0, r(z), 20);
    for (a, b, mat) in [(0.0352, h * 0.42, RED), (h * 0.4203, h * 0.60, WHITE), (h * 0.6003, h, RED)] {
        m.loft(&[(ring(a), a), (ring(b), b)], mat);
    }
}

/// 駐輪ラック
pub(super) fn bike_rack(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let n = (x * 2.0 / 0.6).round().max(1.0) as u32;
    for s in [-0.9, 0.9] {
        cube(m, [-x, s * y - 0.03, 0.0], [x, s * y + 0.03, 0.04], GALV);
    }
    for i in 0..n {
        let c = -x + x * 2.0 * (i as f32 + 0.5) / n as f32;
        for d in [-0.05, 0.05] {
            m.with(GALV, |m| {
                m.bar([c + d, -y, 0.06], [c + d, y * 0.95, 0.06], 0.012);
                m.bar([c + d, y * 0.35, 0.07], [c + d, y * 0.55, h], 0.012);
                m.bar([c + d, y * 0.95, 0.07], [c + d, y * 0.58, h], 0.012);
            });
        }
    }
}

/// カーブミラー
pub(super) fn curve_mirror(m: &mut Mesh, x: f32, y: f32, h: f32) {
    post(m, [0.0, y * 0.5], 0.045, h * 0.97);
    let c = h - x;
    let disc = |r: f32| -> Vec<P2> { circle(0.0, c, r, 32) };
    m.stand(&disc(x), -y * 0.35, y * 0.05, RED);
    m.stand(&disc(x * 0.9), -y * 0.55, -y * 0.355, MIRROR);
    cube(m, [-0.03, y * 0.055, c - 0.05], [0.03, y * 0.5, c + 0.05], GALV);
}

/// 桁橋の1径間。車道、地覆、高欄と、4本の主桁。
pub(super) fn girder_bridge(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let (rail, slab) = (1.1, 0.35);
    let deck = h - rail;
    cube(m, [-x, -y, deck - slab], [x, y, deck - 0.08], STONE);
    cube(m, [-x + 0.4, -y, deck - 0.0798], [x - 0.4, y, deck], DARK);
    for s in [-1.0, 1.0] {
        let e = s * (x - 0.2);
        cube(m, [e - 0.2, -y, deck - 0.0798], [e + 0.2, y, deck + 0.25], STONE);
        let n = (y * 2.0 / 2.0).round().max(1.0) as u32;
        for i in 0..=n {
            let v = (-y + y * 2.0 * i as f32 / n as f32).clamp(-y + 0.05, y - 0.05);
            cube(m, [e - 0.04, v - 0.04, deck + 0.2502], [e + 0.04, v + 0.04, h - 0.0602], GALV);
        }
        cube(m, [e - 0.06, -y, h - 0.06], [e + 0.06, y, h], GALV);
        for k in [0.35, 0.65] {
            let z = deck + 0.25 + (rail - 0.31) * k;
            cube(m, [e - 0.075, -y, z - 0.025], [e - 0.0402, y, z + 0.025], GALV);
        }
    }
    // I形の主桁
    let low = deck - slab - 0.0002;
    for i in 0..4 {
        let c = (x - 1.0) * (i as f32 / 1.5 - 1.0);
        cube(m, [c - 0.22, -y, 0.0], [c + 0.22, y, 0.04], CAR);
        cube(m, [c - 0.015, -y, 0.0402], [c + 0.015, y, low - 0.0402], CAR);
        cube(m, [c - 0.2, -y, low - 0.04], [c + 0.2, y, low], CAR);
    }
}

/// 上に張り出したアーチから床を吊る橋
pub(super) fn arch_bridge(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let deck = (h * 0.16).min(1.5);
    cube(m, [-x + 0.5, -y, 0.3], [x - 0.5, y, deck - 0.06], STONE);
    cube(m, [-x + 0.7, -y, deck - 0.0598], [x - 0.7, y, deck], DARK);
    let n = 24;
    let rise = |t: f32| deck + (h - deck - 0.25) * 4.0 * t * (1.0 - t);
    for s in [-1.0, 1.0] {
        let e = s * (x - 0.22);
        // 補剛桁
        cube(m, [e - 0.22, -y, 0.0], [e + 0.22, y, deck + 0.1], CAR);
        let mut line: Vec<P2> = (0..=n).map(|i| i as f32 / n as f32).map(|t| [-y + 2.0 * y * t, rise(t) - 0.25 + 0.0]).collect();
        line.iter_mut().for_each(|p| p[1] = p[1].max(deck + 0.1002));
        let mut ring = line.clone();
        ring.extend((0..=n).rev().map(|i| i as f32 / n as f32).map(|t| [-y + 2.0 * y * t, rise(t) + 0.25]));
        m.across(&[(ring.clone(), e - 0.18), (ring, e + 0.18)], CAR);
        for i in 2..=10 {
            let t = i as f32 / 12.0;
            let v = -y + 2.0 * y * t;
            rod(m, e, v, 0.035, deck + 0.1002, rise(t) - 0.2, GALV);
        }
    }
    // 左右のアーチをつなぐ横材
    for i in 3..=9 {
        let t = i as f32 / 12.0;
        let (v, z) = (-y + 2.0 * y * t, rise(t));
        if z - deck > 4.7 {
            cube(m, [-x + 0.4002, v - 0.12, z - 0.12], [x - 0.4002, v + 0.12, z + 0.12], CAR);
        }
    }
}

/// 防音壁の1区画
pub(super) fn sound_wall(m: &mut Mesh, x: f32, y: f32, h: f32) {
    cube(m, [-x, -y, 0.0], [x, y, 0.4], STONE);
    for s in [-1.0, 1.0] {
        let e = s * (x - 0.06);
        cube(m, [e - 0.06, -y * 0.7, 0.4002], [e + 0.06, y * 0.7, h], GALV);
    }
    let n = ((h * 0.72 - 0.4) / 0.5).round().max(1.0) as u32;
    let step = (h * 0.72 - 0.4) / n as f32;
    for i in 0..n {
        let z = 0.4002 + step * i as f32;
        soft(m, [-x + 0.1202, -y * 0.4, z], [x - 0.1202, y * 0.4, z + step - 0.012], 0.01, WHITE);
    }
    cube(m, [-x + 0.1202, -0.01, h * 0.72 + 0.001], [x - 0.1202, 0.01, h - 0.04], FROST);
}

/// ヤシの木
pub(super) fn palm(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let top = h * 0.80;
    let rings: Vec<(Vec<P2>, f32)> = (0..=28).map(|i| {
        let t = i as f32 / 28.0;
        let r = 0.17 - 0.06 * t + if i % 2 == 0 { 0.012 } else { 0.0 } + 0.10 * (1.0 - t).powi(8);
        (circle(0.12 * (t * PI).sin(), 0.0, r, 12), top * t)
    }).collect();
    m.loft(&rings, BARK);
    for i in 0..22u32 {
        let a = i as f32 * 2.399;
        let up = 0.95 - 0.055 * i as f32;
        let (c, s) = (a.cos(), a.sin());
        // 弓なりの軸に沿って、細い葉を左右に付ける
        let at = |t: f32| [c * x * t, s * y * t, (top + (h - top) * (up * 1.9 * t - (0.9 + up * 0.75) * t * t)).clamp(0.0, h)];
        for k in 0..12 {
            let t = 0.12 + 0.88 * k as f32 / 12.0;
            let p = at(t);
            let long = 0.24 * (1.0 - (t - 0.45).abs());
            for d in [-1.0, 1.0] {
                let q = at((t + 0.16).min(1.0));
                m.leaf(p, [(q[0] - s * d * x * long).clamp(-x, x), (q[1] + c * d * y * long).clamp(-y, y), (q[2] - 0.05 * h * t).max(0.0)], 0.035, LEAF);
            }
            if k % 3 == 0 {
                m.leaf(p, at((t + 0.27).min(1.0)), 0.03, LEAF);
            }
        }
    }
}

/// 竹
pub(super) fn bamboo(m: &mut Mesh, x: f32, y: f32, h: f32) {
    for i in 0..7u32 {
        let a = i as f32 * 2.399;
        let r = 0.62 * (i as f32 / 7.0).sqrt();
        let (bx, by) = (a.cos() * x * r, a.sin() * y * r);
        let tall = h * (0.78 + 0.22 * pick(i, 11)) * if i == 0 { 1.0 } else { 0.97 };
        let (lx, ly) = (a.cos() * x * 0.2, a.sin() * y * 0.2);
        let at = |t: f32| [bx + lx * t * t, by + ly * t * t, tall * t];
        let n = 12;
        let mut rings: Vec<(Vec<P2>, f32)> = vec![];
        for k in 0..=n {
            // 節ごとに、少し太くする
            let t = k as f32 / n as f32;
            let p = at(t);
            let w = 0.035 * (1.0 - 0.75 * t);
            rings.push((circle(p[0], p[1], w, 8), p[2]));
            if k < n {
                rings.push((circle(p[0], p[1], w * 1.18, 8), p[2] + 0.012));
                rings.push((circle(p[0], p[1], w * 0.98, 8), p[2] + 0.03));
            }
        }
        m.loft(&rings, LEAF);
        for k in 0..22u32 {
            let t = 0.38 + 0.60 * k as f32 / 22.0;
            let p = at(t);
            let b = k as f32 * 2.1 + i as f32;
            let far = 0.32 * x * (1.1 - t * 0.6);
            let q = [(p[0] + b.cos() * far).clamp(-x, x), (p[1] + b.sin() * far).clamp(-y, y), p[2] - 0.05];
            for d in 0..3 {
                let e = b + (d as f32 - 1.0) * 0.7;
                m.leaf(q, [(q[0] + e.cos() * 0.20).clamp(-x, x), (q[1] + e.sin() * 0.20).clamp(-y, y), (q[2] - 0.08).max(0.0)], 0.022, LEAF);
            }
        }
    }
}

/// いちょうのような、縦に細長い街路樹
pub(super) fn ginkgo(m: &mut Mesh, x: f32, y: f32, h: f32) {
    m.loft(&[(circle(0.0, 0.0, 0.20, 12), 0.0), (circle(0.0, 0.0, 0.13, 12), h * 0.3), (circle(0.0, 0.0, 0.03, 12), h * 0.96)], BARK);
    for i in 0..14u32 {
        let t = i as f32 / 13.0;
        let a = i as f32 * 2.399;
        // 下から3分の1の高さで、いちばん幅が広い
        let wide = (0.55 + 0.45 * (t * PI * 0.9 + 0.35).sin()) * (1.0 - 0.62 * t);
        let z = h * (0.27 + 0.62 * t);
        let r = [x * 0.62 * wide, y * 0.62 * wide, h * 0.085];
        blob(m, [a.cos() * x * 0.36 * wide, a.sin() * y * 0.36 * wide, z], r, i + 5, LEAF);
    }
}

/// 街路樹の根元の植樹桝
pub(super) fn tree_pit(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let r = |k: f32| vec![[-x * k, -y * k], [x * k, -y * k], [x * k, y * k], [-x * k, y * k]];
    m.with(STONE, |m| m.prism(&r(1.0), &[r(0.86)], 0.0, h * 0.4));
    cube(m, [-x * 0.859, -y * 0.859, 0.0], [x * 0.859, y * 0.859, h * 0.25], BARK);
    for i in 0..46u32 {
        let (a, b) = ((pick(i, 21) * 2.0 - 1.0) * x * 0.74, (pick(i, 22) * 2.0 - 1.0) * y * 0.74);
        for k in 0..5 {
            let t = k as f32 * 1.256 + i as f32;
            m.leaf([a, b, h * 0.25], [a + t.cos() * x * 0.11, b + t.sin() * y * 0.11, h * (0.7 + 0.3 * pick(i, 23))], 0.03, LEAF);
        }
    }
}

/// 地面を覆う低い草
pub(super) fn ground_cover(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let n = (x * y * 4.0 / 0.018).clamp(20.0, 220.0) as u32;
    for i in 0..n {
        let (a, b) = ((pick(i, 31) * 2.0 - 1.0) * x * 0.93, (pick(i, 32) * 2.0 - 1.0) * y * 0.93);
        for k in 0..5 {
            let t = k as f32 * 1.256 + i as f32 * 0.7;
            m.leaf([a, b, 0.0], [(a + t.cos() * 0.09).clamp(-x, x), (b + t.sin() * 0.09).clamp(-y, y), h * (0.55 + 0.45 * pick(i + k, 33))], 0.022, LEAF);
        }
    }
}
