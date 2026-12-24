//! 部品の形の続き：庭の木と草花、石、集会や読書のための家具、手元の照明。
//! 作り方の決まりは parts.rs と同じ。

use crate::geometry::*;
use crate::parts::{Part, blob, cube, rod, soft};
use glam::Vec3;
use std::f32::consts::{PI, TAU};

/// 決まった順番で出る、0〜1 の値
fn pick(i: u32, k: u32) -> f32 {
    let mut v = i.wrapping_mul(0x9E37_79B1) ^ k.wrapping_mul(0x85EB_CA6B).wrapping_add(0x27D4_EB2F);
    v ^= v >> 15;
    v = v.wrapping_mul(0x2C1B_3C6D);
    v ^= v >> 13;
    (v >> 8) as f32 / 16_777_216.0
}

/// 先の細い草の葉。根元から先へ、しなりながら垂れる。
fn blade(m: &mut Mesh, at: [f32; 2], turn: f32, reach: f32, tall: f32, wide: f32, mat: u8) {
    let out = Vec3::new(turn.cos(), turn.sin(), 0.0);
    let side = Vec3::new(-turn.sin(), turn.cos(), 0.0) * wide / 2.0;
    let base = Vec3::new(at[0], at[1], 0.0);
    let n = 4;
    m.with(mat, |m| {
        let from = m.pos.len() as u32;
        for i in 0..n {
            let t = i as f32 / n as f32;
            let c = base + out * reach * t * t + Vec3::Z * tall * (t * (2.0 - t));
            let w = 1.0 - 0.55 * t;
            m.pos.extend([c - side * w, c + side * w].map(<[f32; 3]>::from));
        }
        m.pos.push((base + out * reach + Vec3::Z * tall).into());
        let tip = from + n * 2;
        // 表と裏の両方の面を張り、厚さのない閉じた形にする
        for i in 0..n - 1 {
            let (a, b, c, d) = (from + i * 2, from + i * 2 + 1, from + i * 2 + 3, from + i * 2 + 2);
            m.idx.extend([a, b, c, a, c, d, a, c, b, a, d, c]);
        }
        let (a, b) = (from + n * 2 - 2, from + n * 2 - 1);
        m.idx.extend([a, b, tip, a, tip, b]);
    });
}

/// 薄い1枚の板を、背もたれや座面のように曲げたもの。line は横から見た中心の線 (y, z)。
fn bent(m: &mut Mesh, line: &[P2], t: f32, x0: f32, x1: f32, mat: u8) {
    let n = line.len();
    let normal = |i: usize| {
        let (a, b) = (line[i.saturating_sub(1)], line[(i + 1).min(n - 1)]);
        let d = glam::Vec2::new(b[0] - a[0], b[1] - a[1]).normalize_or_zero();
        [-d.y * t / 2.0, d.x * t / 2.0]
    };
    let mut ring: Vec<P2> = (0..n).map(|i| [line[i][0] + normal(i)[0], line[i][1] + normal(i)[1]]).collect();
    ring.extend((0..n).rev().map(|i| [line[i][0] - normal(i)[0], line[i][1] - normal(i)[1]]));
    m.across(&[(ring.clone(), x0), (ring, x1)], mat);
}

/// 部品の形の続き。x、y、h の意味は parts.rs の shape と同じ。
pub fn shape(m: &mut Mesh, part: Part, x: f32, y: f32, h: f32) {
    match part {
        Part::Rock => {
            // 平らな面で割れた石。上を少し小さくし、土に据わって見えるようにする。
            let n = 11usize;
            let ring = |k: f32, l: u32| -> Vec<P2> {
                (0..n).map(|i| {
                    let a = i as f32 / n as f32 * TAU;
                    let q = k * (0.80 + 0.20 * pick(i as u32, 3 + l / 3));
                    [x * q * a.cos() + x * 0.05 * l as f32 * 0.3, y * q * a.sin()]
                }).collect()
            };
            m.loft(&[(ring(0.97, 0), 0.0), (ring(1.0, 0), h * 0.22), (ring(0.90, 1), h * 0.55), (ring(0.66, 3), h * 0.86), (ring(0.30, 4), h)], BASE);
        }
        Part::Reeds => {
            for i in 0..230 {
                let a = pick(i, 1) * TAU;
                let r = 0.38 * pick(i, 2).sqrt();
                let turn = a + (pick(i, 3) - 0.5) * 1.4;
                blade(m, [a.cos() * r * x, a.sin() * r * y], turn, x * (0.35 + 0.5 * pick(i, 4)), h * (0.42 + 0.30 * pick(i, 5)), 0.010, LEAF);
            }
            // 穂：細い茎の先の、ふわりとした房
            for i in 0..24 {
                let a = pick(i, 11) * TAU;
                let r = 0.30 * pick(i, 12).sqrt();
                let lean = 0.20 + 0.46 * pick(i, 13);
                let top = h * (0.80 + 0.20 * pick(i, 14));
                let (bx, by) = (a.cos() * r * x, a.sin() * r * y);
                let (ex, ey) = (bx + a.cos() * lean * x, by + a.sin() * lean * y);
                let at = |t: f32| [bx + (ex - bx) * t * t, by + (ey - by) * t * t, top * t];
                m.with(PLUME, |m| {
                    m.bar(at(0.0), at(0.5), 0.0022);
                    m.bar(at(0.5), at(0.82), 0.0018);
                });
                for k in 0..14 {
                    let t = 0.76 + 0.24 * k as f32 / 14.0;
                    let c = at(t);
                    let b = k as f32 * 2.4;
                    let w = 0.045 * (1.0 - (2.0 * (t - 0.76) / 0.24 - 0.8).powi(2) * 0.55).max(0.2);
                    m.leaf(c, [c[0] + b.cos() * w, c[1] + b.sin() * w, (c[2] + 0.075).min(h)], 0.006, PLUME);
                }
            }
        }
        Part::Flowers => {
            for i in 0..120 {
                let a = pick(i, 1) * TAU;
                let r = 0.72 * pick(i, 2).sqrt();
                blade(m, [a.cos() * r * x, a.sin() * r * y], pick(i, 3) * TAU, x * 0.26, h * (0.35 + 0.35 * pick(i, 4)), 0.014, LEAF);
            }
            for i in 0..46 {
                let a = pick(i, 21) * TAU;
                let r = 0.80 * pick(i, 22).sqrt();
                let (cx, cy, z) = (a.cos() * r * x, a.sin() * r * y, h * (0.62 + 0.34 * pick(i, 23)));
                m.with(LEAF, |m| m.bar([cx * 0.94, cy * 0.94, 0.0], [cx, cy, z], 0.0022));
                // 花びらを5枚
                let turn = pick(i, 24) * TAU;
                let mat = if pick(i, 25) < 0.30 { WHITE } else { PETAL };
                for k in 0..5 {
                    let b = turn + k as f32 / 5.0 * TAU;
                    m.leaf([cx, cy, z], [cx + b.cos() * 0.032, cy + b.sin() * 0.032, z + 0.010], 0.012, mat);
                }
            }
        }
        Part::Maple | Part::Cherry | Part::Pine => {
            let mat = match part { Part::Maple => MAPLE, Part::Cherry => BLOSSOM, _ => LEAF };
            let pine = part == Part::Pine;
            m.loft(&[(circle(0.0, 0.0, 0.022 * h, 10), 0.0), (circle(0.03 * h, 0.0, 0.017 * h, 10), h * 0.3), (circle(-0.01 * h, 0.02 * h, 0.008 * h, 10), h * 0.74)], BARK);
            for i in 0..14 {
                let a = i as f32 * 2.399;
                let t = i as f32 / 13.0;
                let r = 0.62 * (1.0 - t).powf(0.55) + 0.05;
                let z = h * (0.42 + 0.50 * t);
                let flat = if pine { 0.055 } else { 0.10 };
                m.with(BARK, |m| m.bar([0.0, 0.0, z - h * 0.12], [a.cos() * x * r, a.sin() * y * r, z], 0.005 * h));
                blob(m, [a.cos() * x * r, a.sin() * y * r, z], [x * 0.36, y * 0.36, h * flat], i as u32 + 40, mat);
            }
        }
        Part::Lantern => {
            // 地面に置く行灯：木の枠と、紙ごしの光
            let t = 0.016;
            for (i, j) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                let (a, b) = (i * (x - t), j * (y - t));
                cube(m, [a - t, b - t, 0.0], [a + t, b + t, h - 0.03], DARK);
            }
            cube(m, [-x + 0.03, -y + 0.03, h * 0.10], [x - 0.03, y - 0.03, h * 0.90], LAMP);
            cube(m, [-x, -y, h - 0.03], [x, y, h], DARK);
            cube(m, [-x + 0.02, -y + 0.02, 0.03], [x - 0.02, y - 0.02, 0.05], DARK);
        }
        Part::Parasol => {
            rod(m, 0.0, 0.0, 0.26, 0.0, 0.06, STONE);
            rod(m, 0.0, 0.0, 0.022, 0.05, h, WOOD);
            // 傘：8枚の布。縁を少し垂らす。
            let ring = |r: f32| -> Vec<P2> { (0..8).map(|i| (i as f32 + 0.5) / 8.0 * TAU).map(|a| [a.cos() * x * r * 1.0823, a.sin() * y * r * 1.0823]).collect() };
            m.shell(&[(ring(1.0), h * 0.80), (ring(0.995), h * 0.83), (ring(0.5), h * 0.92), (ring(0.04), h * 0.985)], 0.006, LINEN);
            // 丸い机と4脚の椅子
            m.with(WHITE, |m| m.cylinder(0.0, 0.0, 0.42, 0.70, 0.725, 32));
            for i in 0..4 {
                let a = (i as f32 + 0.5) / 4.0 * TAU;
                let (c, s) = (a.cos(), a.sin());
                let (cx, cy) = (c * 0.80, s * 0.80);
                m.with(WHITE, |m| m.prism(&circle(cx, cy, 0.21, 16), &[], 0.43, 0.455));
                for k in 0..4 {
                    let b = a + (k as f32 + 0.5) / 4.0 * TAU;
                    m.with(DARK, |m| m.bar([cx + b.cos() * 0.13, cy + b.sin() * 0.13, 0.44], [cx + b.cos() * 0.20, cy + b.sin() * 0.20, 0.0], 0.010));
                }
                // 背もたれ：外側に立つ、曲がった板
                let back: Vec<P2> = (0..=8).map(|k| a + (k as f32 / 8.0 - 0.5) * 2.0).map(|b| [cx + b.cos() * 0.215, cy + b.sin() * 0.215])
                    .chain((0..=8).rev().map(|k| a + (k as f32 / 8.0 - 0.5) * 2.0).map(|b| [cx + b.cos() * 0.195, cy + b.sin() * 0.195])).collect();
                m.with(WHITE, |m| m.prism(&back, &[], 0.60, 0.80));
                for e in [-0.8, 0.8] {
                    let b = a + e;
                    m.with(DARK, |m| m.bar([cx + b.cos() * 0.19, cy + b.sin() * 0.19, 0.44], [cx + b.cos() * 0.205, cy + b.sin() * 0.205, 0.62], 0.008));
                }
            }
        }
        Part::Pew => {
            // 会衆席：-y を向いて座る長椅子。両端の板で支える。
            let seat = h * 0.50;
            for s in [-1.0, 1.0] {
                let e = s * (x - 0.022);
                let side = vec![[-y, 0.0], [y * 0.92, 0.0], [y, h], [y * 0.78, h], [y * 0.55, seat + 0.16], [-y * 0.82, seat + 0.13], [-y, seat + 0.05]];
                m.across(&[(side.clone(), e - 0.022), (side, e + 0.022)], WOOD);
            }
            cube(m, [-x + 0.045, -y * 0.88, seat - 0.035], [x - 0.045, y * 0.62, seat], WOOD);
            bent(m, &[[y * 0.60, seat + 0.03], [y * 0.70, seat + 0.18], [y * 0.90, h - 0.01]], 0.022, -x + 0.045, x - 0.045, WOOD);
            cube(m, [-x + 0.045, -y * 0.10, 0.10], [x - 0.045, -y * 0.02, 0.20], WOOD);
        }
        Part::Bookcase => {
            // 両面の書架：中央の仕切りの両側に本を並べる
            let t = 0.03;
            for s in [-x, x - t] {
                cube(m, [s, -y, 0.0], [s + t, y, h], WOOD);
            }
            cube(m, [-x + t, -0.008, 0.08], [x - t, 0.008, h - t], WOOD);
            cube(m, [-x + t, -y + 0.03, 0.0], [x - t, y - 0.03, 0.08], DARK);
            let n = ((h - 0.10) / 0.35).round().max(2.0) as u32;
            let step = (h - 0.08 - t) / n as f32;
            for i in 0..=n {
                let z = 0.08 + step * i as f32;
                for s in [-1.0f32, 1.0] {
                    let (a, b) = if s < 0.0 { (-y + 0.004, -0.0085) } else { (0.0085, y - 0.004) };
                    cube(m, [-x + t, a, z], [x - t, b, z + t * 0.8], WOOD);
                }
            }
            let colors = [DARK, DENIM, PAPER, DOOR, LINEN, FRAME_BRONZE, CLOTH, BARK, WOOD, LINEN, FRAME_BRONZE, RED];
            for i in 0..n {
                for (f, s) in [-1.0f32, 1.0].into_iter().enumerate() {
                    let z = 0.08 + step * i as f32 + t * 0.8;
                    let (mut at, mut k) = (-x + t + 0.006, i * 97 + f as u32 * 41);
                    let end = x - t - 0.03 - 0.30 * pick(i + f as u32 * 9, 7).powi(2);
                    while at < end {
                        // 同じ色の本が何冊か続く
                        let w = 0.050 + 0.044 * pick(k, 1);
                        let tall = (step - t) * (0.62 + 0.28 * pick(k, 2));
                        let deep = (y - 0.05) * (0.80 + 0.18 * pick(k, 3));
                        let (a, b) = if s < 0.0 { (-y + 0.035, -y + 0.035 + deep - 0.03) } else { (y - 0.035 - deep + 0.03, y - 0.035) };
                        cube(m, [at, a, z], [at + w, b, z + tall], colors[(pick(k / 2, 4) * 12.0) as usize % 12]);
                        at += w + 0.0012;
                        k += 1;
                    }
                }
            }
        }
        Part::Lounge => {
            // 成形合板の殻に、革のクッションを載せた椅子
            let line = |d: f32| [[-y * 0.78, h * 0.40 + d], [-y * 0.40, h * 0.37 + d], [y * 0.12, h * 0.38 + d], [y * 0.40, h * 0.50 + d], [y * 0.62, h * 0.74 + d], [y * 0.86, h * 0.98]];
            bent(m, &line(0.0), 0.016, -x * 0.80, x * 0.80, WOOD);
            let pad: Vec<P2> = line(0.0).iter().take(3).map(|p| [p[0], p[1] + 0.055]).collect();
            bent(m, &pad, 0.085, -x * 0.74, x * 0.74, CLOTH);
            bent(m, &[[y * 0.24, h * 0.50], [y * 0.42, h * 0.62], [y * 0.62, h * 0.86]], 0.075, -x * 0.74, x * 0.74, CLOTH);
            for s in [-1.0, 1.0] {
                soft(m, [s * x * 0.90 - x * 0.10, -y * 0.45, h * 0.56], [s * x * 0.90 + x * 0.10, y * 0.35, h * 0.61], 0.014, CLOTH);
                cube(m, [s * x * 0.86 - 0.01, -y * 0.05, h * 0.38], [s * x * 0.86 + 0.01, y * 0.05, h * 0.565], CHROME);
            }
            rod(m, 0.0, 0.0, 0.030, 0.05, h * 0.38, CHROME);
            for i in 0..5 {
                let a = i as f32 / 5.0 * TAU + 0.3;
                m.with(CHROME, |m| m.bar([0.0, 0.0, 0.075], [a.cos() * x * 0.80, a.sin() * y * 0.72, 0.015], 0.014));
            }
        }
        Part::FloorLamp => {
            rod(m, x * 0.30, 0.0, x * 0.62, 0.0, 0.02, DARK);
            rod(m, x * 0.30, 0.0, 0.010, 0.02, h * 0.92, DARK);
            m.with(DARK, |m| m.bar([x * 0.30, 0.0, h * 0.915], [-x * 0.05, 0.0, h * 0.95], 0.008));
            let (c, r) = (-x * 0.05, x * 0.92);
            let ring = |k: f32| -> Vec<P2> { circle(c, 0.0, r * k, 32) };
            // 布の笠と、中の電球
            let outer: Vec<(Vec<P2>, f32)> = vec![(ring(1.0), h * 0.80), (ring(0.74), h)];
            m.with(LINEN, |m| {
                let hole = |k: f32| ring(k - 0.02);
                m.prism(&outer[0].0, &[hole(1.0)], outer[0].1, outer[0].1 + 0.012);
            });
            m.loft(&[(ring(0.985), h * 0.808), (ring(0.74), h * 0.995)], LAMP);
            m.with(LINEN, |m| m.prism(&ring(0.76), &[ring(0.72)], h * 0.985, h));
        }
        Part::Globe => {
            let r = x.min(h * 0.4);
            rod(m, 0.0, 0.0, 0.05, h - 0.025, h, DARK);
            rod(m, 0.0, 0.0, 0.004, r * 1.98, h - 0.02, DARK);
            let layers: Vec<(Vec<P2>, f32)> = (0..=16).map(|i| {
                let a = PI * (i as f32 + 0.35) / 16.7;
                (circle(0.0, 0.0, x * a.sin().max(0.02), 32), r - r * a.cos())
            }).collect();
            m.loft(&layers, LAMP);
            rod(m, 0.0, 0.0, x * 0.16, r * 1.96, r * 2.0 + 0.03, FRAME_BRONZE);
        }
        Part::Candles => {
            // 3本立ての燭台
            rod(m, 0.0, 0.0, x * 0.72, 0.0, 0.018, FRAME_BRONZE);
            rod(m, 0.0, 0.0, 0.011, 0.018, h * 0.76, FRAME_BRONZE);
            m.with(FRAME_BRONZE, |m| m.bar([-x * 0.72, 0.0, h * 0.70], [x * 0.72, 0.0, h * 0.70], 0.008));
            for (k, top) in [(-0.72, 0.90), (0.0, 0.965), (0.72, 0.90)] {
                let c = x * k;
                rod(m, c, 0.0, 0.032, h * 0.70, h * 0.715, FRAME_BRONZE);
                rod(m, c, 0.0, 0.020, h * 0.715, h * top - 0.01, PAPER);
                blob(m, [c, 0.0, h * top + 0.012], [0.010, 0.010, h * 0.98 * 0.02 + 0.006], 5, LAMP);
            }
            cube(m, [-x, -y, 0.0], [x, y, 0.006], FRAME_BRONZE);
            cube(m, [-0.004, -0.004, h * 0.96], [0.004, 0.004, h], LAMP);
        }
        Part::Vase => {
            let r = x * 0.30;
            m.loft(&[(circle(0.0, 0.0, r * 0.62, 28), 0.0), (circle(0.0, 0.0, r, 28), h * 0.13), (circle(0.0, 0.0, r * 0.90, 28), h * 0.24), (circle(0.0, 0.0, r * 0.40, 28), h * 0.34), (circle(0.0, 0.0, r * 0.46, 28), h * 0.37)], CERAMIC);
            for i in 0..9u32 {
                let a = i as f32 * 2.399;
                let (r1, z1) = (0.45 + 0.50 * pick(i, 1), h * (0.68 + 0.30 * pick(i, 2)));
                let at = |t: f32| [a.cos() * x * r1 * t * t, a.sin() * y * r1 * t * t, h * 0.34 + (z1 - h * 0.34) * t];
                m.with(BARK, |m| {
                    m.bar(at(0.0), at(0.5), 0.0045);
                    m.bar(at(0.5), at(1.0), 0.003);
                });
                for k in 0..9 {
                    let c = at(0.35 + 0.65 * k as f32 / 8.0);
                    let b = k as f32 * 2.2 + i as f32;
                    m.leaf(c, [c[0] + b.cos() * 0.055, c[1] + b.sin() * 0.055, (c[2] + 0.025).min(h)], 0.014, LEAF);
                }
            }
        }
        Part::Piano => {
            // グランドピアノ。鍵盤が -y を向く。
            let (lo, hi) = (h * 0.38, h * 0.60);
            let body: Vec<P2> = vec![[-x, -y * 0.80], [x, -y * 0.80], [x, -y * 0.25], [x * 0.92, y * 0.05], [x * 0.62, y * 0.30], [x * 0.22, y * 0.52], [x * 0.02, y * 0.78], [-x * 0.18, y * 0.96], [-x * 0.52, y], [-x * 0.84, y * 0.95], [-x, y * 0.80]];
            m.with(BASE, |m| m.prism(&body, &[], lo, hi));
            // 譜面台と鍵盤
            cube(m, [-x, -y, lo + 0.02], [x, -y * 0.80, lo + 0.07], BASE);
            cube(m, [-x + 0.05, -y + 0.02, lo + 0.07], [x - 0.05, -y * 0.80, lo + 0.095], WHITE);
            let n = 36;
            for i in 0..n {
                if [2, 6].contains(&(i % 7)) { continue; }
                let c = -x + 0.05 + (x * 2.0 - 0.1) * (i as f32 + 1.0) / n as f32;
                cube(m, [c - 0.006, -y * 0.92, lo + 0.095], [c + 0.006, -y * 0.80, lo + 0.107], DARK);
            }
            cube(m, [-x * 0.55, -y * 0.70, hi], [x * 0.55, -y * 0.68, hi + h * 0.14], BASE);
            // 開いた屋根：左の縁を軸に持ち上げる
            let lid = |k: f32| -> Vec<[f32; 3]> {
                body.iter().map(|p| {
                    let u = (p[0] + x) / (2.0 * x);
                    [-x + u * 2.0 * x * 0.80, p[1].max(-y * 0.55), hi + 0.012 + u * (h - hi - 0.035) + k]
                }).collect()
            };
            m.with(BASE, |m| {
                let from = m.pos.len() as u32;
                let n = body.len() as u32;
                m.pos.extend(lid(0.0));
                m.pos.extend(lid(0.022));
                for i in 0..n {
                    let (a, b) = (from + i, from + (i + 1) % n);
                    m.idx.extend([a, b, b + n, a, b + n, a + n]);
                }
                for i in 1..n - 1 {
                    m.idx.extend([from, from + i + 1, from + i, from + n, from + n + i, from + n + i + 1]);
                }
            });
            m.with(BASE, |m| m.bar([x * 0.70, -y * 0.30, hi - 0.01], [x * 0.52, -y * 0.30, h - 0.10], 0.010));
            for (a, b) in [(-x * 0.86, -y * 0.66), (x * 0.86, -y * 0.66), (-x * 0.42, y * 0.74)] {
                m.loft(&[(circle(a, b, 0.028, 12), 0.0), (circle(a, b, 0.055, 12), lo)], BASE);
            }
        }
        Part::FirePit => {
            m.shell(&[(circle(0.0, 0.0, x * 0.55, 32), 0.0), (circle(0.0, 0.0, x * 0.60, 32), 0.03)], 0.02, DARK);
            m.with(BASE, |m| m.prism(&circle(0.0, 0.0, x, 32), &[circle(0.0, 0.0, x * 0.86, 32)], 0.03, h * 0.62));
            m.with(BASE, |m| m.prism(&circle(0.0, 0.0, x * 0.88, 32), &[], 0.03, h * 0.20));
            for i in 0..5 {
                let a = i as f32 / 5.0 * PI;
                let r = x * 0.62;
                m.with(BARK, |m| m.bar([a.cos() * r, a.sin() * r, h * 0.28], [-a.cos() * r * 0.4, -a.sin() * r * 0.4, h * 0.58], 0.030));
            }
            for i in 0..7u32 {
                let a = i as f32 * 2.399;
                let r = x * 0.34 * pick(i, 1);
                let top = h * (0.72 + 0.28 * pick(i, 2)) * if i == 0 { 1.0 } else { 0.94 };
                m.loft(&[(circle(a.cos() * r, a.sin() * r, 0.045, 8), h * 0.34), (circle(a.cos() * r, a.sin() * r, 0.060, 8), h * 0.46), (circle(a.cos() * r * 0.7, a.sin() * r * 0.7, 0.006, 8), if i == 0 { h } else { top })], LAMP);
            }
        }
        Part::DeskLamp => {
            rod(m, 0.0, 0.0, x * 0.60, 0.0, 0.015, FRAME_BRONZE);
            rod(m, 0.0, 0.0, 0.009, 0.015, h * 0.72, FRAME_BRONZE);
            m.shell(&[(circle(0.0, 0.0, x, 32), h * 0.60), (circle(0.0, 0.0, x * 0.90, 32), h * 0.80), (circle(0.0, 0.0, x * 0.45, 32), h * 0.96), (circle(0.0, 0.0, 0.01, 32), h)], 0.005, BASE);
            blob(m, [0.0, 0.0, h * 0.72], [x * 0.30, x * 0.30, x * 0.30], 2, LAMP);
        }
        _ => cube(m, [-x, -y, 0.0], [x, y, h], BASE),
    }
}
