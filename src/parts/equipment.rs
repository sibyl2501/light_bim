//! 設備と照明。作り方の決まりは parts/mod.rs にある。

use super::*;

/// エアコン
pub(super) fn air_con(m: &mut Mesh, x: f32, y: f32, h: f32) {
    soft(m, [-x, -y, 0.03], [x, y, h], 0.035, WHITE);
    cube(m, [-x + 0.04, -y + 0.02, 0.0], [x - 0.04, y - 0.05, 0.031], WHITE);
    cube(m, [-x + 0.05, -y + 0.03, -0.004], [x - 0.05, -y + 0.09, 0.001], DARK);
}

/// ダウンライト
pub(super) fn downlight(m: &mut Mesh, x: f32, h: f32) {
    m.with(WHITE, |m| m.prism(&circle(0.0, 0.0, x, 28), &[circle(0.0, 0.0, x * 0.82, 28)], 0.0, 0.006));
    m.with(WHITE, |m| m.prism(&circle(0.0, 0.0, x * 0.9, 28), &[circle(0.0, 0.0, x * 0.82, 28)], 0.0061, h));
    m.with(LAMP, |m| m.cylinder(0.0, 0.0, x * 0.8, h * 0.35, h * 0.6, 28));
}

/// ペンダントライト
pub(super) fn pendant(m: &mut Mesh, x: f32, h: f32) {
    let shade = (x * 1.1).min(h * 0.5);
    rod(m, 0.0, 0.0, 0.05, h - 0.03, h, DARK);
    rod(m, 0.0, 0.0, 0.004, shade * 0.9, h - 0.02, DARK);
    let ring = |r: f32| circle(0.0, 0.0, r, 32);
    // 下が開いた笠：外側と内側の面でできた薄い板
    m.shell(&[(ring(x), 0.0), (ring(x * 0.86), shade * 0.45), (ring(x * 0.5), shade * 0.8), (ring(x * 0.14), shade)], 0.006, DARK);
    blob(m, [0.0, 0.0, shade * 0.42], [x * 0.28, x * 0.28, x * 0.28], 0, LAMP);
}

/// シーリングライト
pub(super) fn ceiling_light(m: &mut Mesh, x: f32, h: f32) {
    let ring = |r: f32| circle(0.0, 0.0, x * r, 40);
    m.loft(&[(ring(0.72), 0.0), (ring(0.93), h * 0.12), (ring(1.0), h * 0.4), (ring(1.0), h * 0.72)], LAMP);
    m.with(WHITE, |m| m.cylinder(0.0, 0.0, x * 0.9, h * 0.721, h, 40));
}

/// エレベーター
pub(super) fn elevator(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let t = 0.04;
    cube(m, [-x, y - t, 0.0], [x, y, h], CHROME);
    for s in [-x, x - t] {
        cube(m, [s, -y, 0.0], [s + t, y - t, h], CHROME);
    }
    cube(m, [-x + t, -y, 0.0], [x - t, y - t, t], DARK);
    cube(m, [-x + t, -y, h - t], [x - t, y - t, h], WHITE);
    cube(m, [-x * 0.5, -y * 0.5, h - t - 0.012], [x * 0.5, y * 0.4, h - t - 0.001], LAMP);
    let d = x * 0.55;
    for s in [-1.0, 1.0] {
        let (a, b) = if s < 0.0 { (-d, -0.003) } else { (0.003, d) };
        cube(m, [a, -y + 0.001, t], [b, -y + 0.03, h - 0.2], CHROME);
        let (a, b) = if s < 0.0 { (-x + t, -d - 0.002) } else { (d + 0.002, x - t) };
        cube(m, [a, -y + 0.001, t], [b, -y + 0.04, h - t], CHROME);
    }
    cube(m, [-d - 0.002, -y + 0.001, h - 0.198], [d + 0.002, -y + 0.04, h - t], CHROME);
}

/// 照明パネル
pub(super) fn panel(m: &mut Mesh, x: f32, y: f32, h: f32) {
    m.with(WHITE, |m| m.prism(&[[-x, -y], [x, -y], [x, y], [-x, y]], &[vec![[-x + 0.02, -y + 0.02], [x - 0.02, -y + 0.02], [x - 0.02, y - 0.02], [-x + 0.02, y - 0.02]]], 0.0, h));
    cube(m, [-x + 0.021, -y + 0.021, h * 0.2], [x - 0.021, y - 0.021, h * 0.5], LAMP);
}

/// 消火栓箱
pub(super) fn hydrant(m: &mut Mesh, x: f32, y: f32, h: f32) {
    cube(m, [-x, -y + 0.004, 0.0], [x, y, h], WHITE);
    cube(m, [-x + 0.04, -y, 0.06], [x - 0.04, -y + 0.0041, h * 0.68], CHROME);
    m.across(&[(circle(-y + 0.01, h * 0.84, 0.05, 20), -0.05), (circle(-y + 0.01, h * 0.84, 0.05, 20), 0.05)], RED);
    cube(m, [x - 0.12, -y - 0.006, h * 0.36], [x - 0.07, -y + 0.001, h * 0.4], DARK);
}

/// 室外機
pub(super) fn condenser(m: &mut Mesh, x: f32, y: f32, h: f32) {
    soft(m, [-x, -y + 0.02, 0.05], [x, y, h], 0.012, WHITE);
    for s in [-x * 0.7, x * 0.6] {
        cube(m, [s, -y + 0.01, 0.0], [s + 0.08, y - 0.005, 0.051], DARK);
    }
    let (c, r) = (-x * 0.2, (h * 0.42).min(x * 0.6));
    let ring = |k: f32| circle(0.0, 0.0, r * k, 32).into_iter().map(|p| [p[0] + c, p[1] + 0.05 + (h - 0.05) / 2.0]).collect::<Vec<P2>>();
    for k in 1..=6 {
        // 送風口の丸い格子
        let (a, b) = (ring(k as f32 / 6.0), ring(k as f32 / 6.0 - 0.05));
        grille(m, &a, &b, -y, -y + 0.021);
    }
    cube(m, [c - r, -y + 0.018, 0.05 + (h - 0.05) / 2.0 - 0.006], [c + r, -y + 0.0205, 0.05 + (h - 0.05) / 2.0 + 0.006], DARK);
}

/// キュービクル
pub(super) fn cubicle(m: &mut Mesh, x: f32, y: f32, h: f32) {
    cube(m, [-x + 0.03, -y + 0.05, 0.0], [x - 0.03, y - 0.05, 0.15], STONE);
    cube(m, [-x + 0.02, -y + 0.03, 0.15], [x - 0.02, y - 0.03, h - 0.08], WHITE);
    m.across(&[(vec![[-y, h - 0.08], [y, h - 0.08], [y, h - 0.04], [0.0, h], [-y, h - 0.04]], -x), (vec![[-y, h - 0.08], [y, h - 0.08], [y, h - 0.04], [0.0, h], [-y, h - 0.04]], x)], GALV);
    let n = (x * 2.0 / 0.8).round().max(1.0) as i32;
    let w = (x * 2.0 - 0.06) / n as f32;
    for i in 0..n {
        let a = -x + 0.03 + w * i as f32;
        cube(m, [a + 0.006, -y + 0.015, 0.2], [a + w - 0.006, -y + 0.0301, h - 0.12], WHITE);
        cube(m, [a + w - 0.1, -y, h * 0.45], [a + w - 0.07, -y + 0.016, h * 0.55], CHROME);
        for k in 0..5 {
            cube(m, [a + w * 0.25, -y + 0.008, 0.3 + 0.03 * k as f32], [a + w * 0.65, -y + 0.0155, 0.312 + 0.03 * k as f32], DARK);
        }
    }
}

/// 受水槽
pub(super) fn tank(m: &mut Mesh, x: f32, y: f32, h: f32) {
    for s in [-x + 0.15, 0.0, x - 0.15] {
        cube(m, [s - 0.1, -y + 0.05, 0.0], [s + 0.1, y - 0.05, 0.5], STONE);
    }
    cube(m, [-x, -y, 0.5], [x, y, 0.6], GALV);
    let (nx, ny, nz) = ((x * 2.0).round().max(1.0) as i32, (y * 2.0).round().max(1.0) as i32, (h - 0.7).round().max(1.0) as i32);
    cube(m, [-x + 0.02, -y + 0.02, 0.6], [x - 0.02, y - 0.02, h - 0.06], LINEN);
    // パネルの継ぎ目
    for i in 0..=nx {
        let a = -x + 0.005 + (x * 2.0 - 0.04) * i as f32 / nx as f32;
        cube(m, [a, -y + 0.004, 0.6], [a + 0.03, y - 0.004, h - 0.05], WHITE);
    }
    for i in 0..=ny {
        let a = -y + 0.005 + (y * 2.0 - 0.04) * i as f32 / ny as f32;
        cube(m, [-x + 0.004, a, 0.6], [x - 0.004, a + 0.03, h - 0.05], WHITE);
    }
    for i in 1..nz {
        let z = 0.6 + (h - 0.66) * i as f32 / nz as f32;
        cube(m, [-x + 0.004, -y + 0.004, z - 0.015], [x - 0.004, y - 0.004, z + 0.015], WHITE);
    }
    rod(m, x * 0.5, y * 0.4, 0.3f32.min(y * 0.5), h - 0.07, h, WHITE);
}

/// 太陽光パネル
pub(super) fn solar(m: &mut Mesh, x: f32, y: f32, h: f32) {
    // 南（正面）へ傾けたパネル
    let low = 0.05f32.min(h * 0.4);
    let side = |z: f32, t: f32| vec![[-y, low + z], [y, h - t + z], [y, h + z], [-y, low + t + z]];
    m.across(&[(side(-0.012, 0.03), -x), (side(-0.012, 0.03), x)], CHROME);
    let n = (x * 2.0 / 0.17).round().max(1.0) as i32;
    for i in 0..n {
        let (a, b) = (-x + 0.02 + (x * 2.0 - 0.04) * i as f32 / n as f32, -x + 0.012 + (x * 2.0 - 0.04) * (i + 1) as f32 / n as f32);
        let k = |v: f32| low + 0.018 + (h - low - 0.03) * (v + y) / (y * 2.0);
        let s = vec![[-y + 0.02, k(-y + 0.02) - 0.004], [y - 0.02, k(y - 0.02) - 0.004], [y - 0.02, k(y - 0.02) + 0.001], [-y + 0.02, k(-y + 0.02) + 0.001]];
        m.across(&[(s.clone(), a), (s, b)], SCREEN);
    }
    for s in [-x * 0.7, x * 0.7] {
        cube(m, [s - 0.02, y - 0.09, 0.0], [s + 0.02, y - 0.05, h - 0.06], GALV);
        cube(m, [s - 0.02, -y + 0.05, 0.0], [s + 0.02, -y + 0.09, low + 0.01], GALV);
    }
}

/// エスカレーター
pub(super) fn escalator(m: &mut Mesh, x: f32, y: f32, h: f32) {
    // 正面（-y）が下の階。上の階は高さ h - 1.0。
    let (rise, flat) = (h - 1.0, 1.4f32.min(y * 0.25));
    let step = |v: f32| ((v + y - flat) / (y * 2.0 - flat * 2.0)).clamp(0.0, 1.0) * rise;
    let (a, b) = (-y + flat, y - flat);
    // 踏段を受けるトラス
    let truss = vec![[-y, 0.0], [a, 0.0], [b, (rise - 0.9).max(0.0)], [y, (rise - 0.9).max(0.0)], [y, rise], [b, rise], [a, 0.02], [-y, 0.02]];
    m.across(&[(truss.clone(), -x), (truss, x)], CHROME);
    let n = (rise / 0.2).ceil().max(1.0) as i32;
    for i in 0..n {
        let v0 = a + (b - a) * i as f32 / n as f32;
        let v1 = a + (b - a) * (i + 1) as f32 / n as f32;
        cube(m, [-x + 0.3, v0, step(v0) - 0.05], [x - 0.3, v1, step(v0) + 0.21], DARK);
    }
    for s in [-1.0, 1.0] {
        let (p, q) = if s < 0.0 { (-x, -x + 0.26) } else { (x - 0.26, x) };
        let skirt = |lift: f32| vec![[-y, 0.0], [a, 0.0], [b, rise], [y, rise], [y, rise + lift], [b, rise + lift], [a, lift], [-y, lift]];
        m.across(&[(skirt(0.3), p), (skirt(0.3), q)], CHROME);
        let g = (p + q) / 2.0;
        let glass = vec![[-y + 0.2, 0.29], [a, 0.29], [b, rise + 0.29], [y - 0.2, rise + 0.29], [y - 0.2, rise + 0.92], [b, rise + 0.92], [a, 0.92], [-y + 0.2, 0.92]];
        m.across(&[(glass.clone(), g - 0.006), (glass, g + 0.006)], GLASS);
        let belt = vec![[-y + 0.05, 0.9], [a, 0.9], [b, rise + 0.9], [y - 0.05, rise + 0.9], [y - 0.05, h], [b, h], [a, 1.0], [-y + 0.05, 1.0]];
        m.across(&[(belt.clone(), g - 0.04), (belt, g + 0.04)], RUBBER);
    }
}

/// ブラケットライト
pub(super) fn bracket(m: &mut Mesh, x: f32, y: f32, h: f32) {
    cube(m, [-x * 0.6, y - 0.02, h * 0.2], [x * 0.6, y, h * 0.8], CHROME);
    cube(m, [-0.012, 0.0, h * 0.42], [0.012, y - 0.019, h * 0.48], CHROME);
    let c = -y + x.min(y);
    let ring = |k: f32| circle(0.0, c, x.min(y) * k, 24);
    m.loft(&[(ring(0.75), 0.0), (ring(1.0), h * 0.3), (ring(1.0), h * 0.7), (ring(0.75), h)], LAMP);
}

/// フロアランプ
pub(super) fn floor_lamp(m: &mut Mesh, x: f32, h: f32) {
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

/// 球形ペンダント
pub(super) fn globe(m: &mut Mesh, x: f32, h: f32) {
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

/// 燭台
pub(super) fn candles(m: &mut Mesh, x: f32, y: f32, h: f32) {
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

/// 卓上ランプ
pub(super) fn desk_lamp(m: &mut Mesh, x: f32, h: f32) {
    rod(m, 0.0, 0.0, x * 0.60, 0.0, 0.015, FRAME_BRONZE);
    rod(m, 0.0, 0.0, 0.009, 0.015, h * 0.72, FRAME_BRONZE);
    m.shell(&[(circle(0.0, 0.0, x, 32), h * 0.60), (circle(0.0, 0.0, x * 0.90, 32), h * 0.80), (circle(0.0, 0.0, x * 0.45, 32), h * 0.96), (circle(0.0, 0.0, 0.01, 32), h)], 0.005, BASE);
    blob(m, [0.0, 0.0, h * 0.72], [x * 0.30, x * 0.30, x * 0.30], 2, LAMP);
}

/// 正面（-y）を向いた輪の形の格子。a が外、b が内の輪郭 (x, z)。
fn grille(m: &mut Mesh, a: &[P2], b: &[P2], y0: f32, y1: f32) {
    m.with(DARK, |m| m.ring_plate(a, b, y0, y1));
}
