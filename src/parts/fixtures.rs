//! 窓まわりと構造金物。作り方の決まりは parts/mod.rs にある。

use super::*;

/// カーテン
pub(super) fn curtain(m: &mut Mesh, x: f32, y: f32, h: f32) {
    // ひだのある布を左右に寄せた姿と、レール
    m.with(CHROME, |m| m.cuboid([-x, -0.012, h - 0.03], [x, 0.012, h]));
    for s in [-1.0, 1.0] {
        let w = x * 0.42;
        let n = ((w / 0.028) as i32).max(6);
        let line = |t: f32| -> P2 {
            let e = s * (x - w * t);
            [e, (t * n as f32 * 0.5 * PI).sin() * y * 0.8]
        };
        let mut ring: Vec<P2> = (0..=n * 2).map(|i| line(i as f32 / (n * 2) as f32)).collect();
        let back: Vec<P2> = ring.iter().rev().map(|p| [p[0], p[1] + y * 0.12]).collect();
        ring.extend(back);
        m.with(LINEN, |m| m.prism(&ring, &[], 0.0, h - 0.028));
    }
}

/// ブラインド
pub(super) fn blind(m: &mut Mesh, x: f32, y: f32, h: f32) {
    cube(m, [-x, -y, h - 0.04], [x, y, h], WHITE);
    let n = (h / 0.045).round().max(3.0) as i32;
    for i in 0..n {
        let z = 0.02 + (h - 0.07) * i as f32 / n as f32;
        let s = vec![[-y * 0.8, z], [y * 0.8, z + 0.014], [y * 0.8, z + 0.0155], [-y * 0.8, z + 0.0015]];
        m.across(&[(s.clone(), -x + 0.01), (s, x - 0.01)], WHITE);
    }
    for s in [-x * 0.6, x * 0.6] {
        m.with(LINEN, |m| m.cuboid([s - 0.002, -0.002, 0.0], [s + 0.002, 0.002, h - 0.039]));
    }
    cube(m, [-x + 0.01, -y * 0.5, 0.0], [x - 0.01, y * 0.5, 0.012], WHITE);
}

/// 庇
pub(super) fn canopy(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let s = vec![[-y, h * 0.45], [y, h * 0.55], [y, h * 0.85], [-y, h * 0.75]];
    m.across(&[(s.clone(), -x), (s, x)], DARK);
    for e in [-x * 0.8, x * 0.8] {
        m.with(CHROME, |m| m.bar([e, -y * 0.6, h * 0.76], [e, y - 0.01, h - 0.01], 0.008));
        cube(m, [e - 0.03, y - 0.012, 0.0], [e + 0.03, y, h], CHROME);
    }
}

/// 柱脚
pub(super) fn base_plate(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let t = 0.032f32.min(h * 0.3);
    cube(m, [-x, -y, 0.0], [x, y, 0.03], STONE);
    cube(m, [-x * 0.97, -y * 0.97, 0.03], [x * 0.97, y * 0.97, 0.03 + t], GALV);
    for (i, j) in [(-1.0, -1.0), (0.0, -1.0), (1.0, -1.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0), (-1.0, 1.0), (-1.0, 0.0)] {
        let (a, b) = (i * x * 0.83, j * y * 0.83);
        rod(m, a, b, 0.018, 0.03 + t, h * 0.62, CHROME);
        m.with(CHROME, |m| m.prism(&circle(a, b, 0.032, 6), &[], 0.03 + t, 0.03 + t + 0.03));
    }
    for s in [-1.0, 1.0] {
        // 柱を四方から支えるリブ
        let (p, q) = (x * 0.62, x * 0.95);
        let rib = [[s * p, 0.03 + t], [s * q, 0.03 + t], [s * p, h]];
        let ring: Vec<P2> = rib.to_vec();
        m.stand(&ring, -0.008, 0.008, GALV);
        let ring: Vec<P2> = [[s * y * 0.62, 0.03 + t], [s * y * 0.95, 0.03 + t], [s * y * 0.62, h]].to_vec();
        m.across(&[(ring.clone(), -0.008), (ring, 0.008)], GALV);
    }
}

/// 梁継手
pub(super) fn splice(m: &mut Mesh, x: f32, y: f32, h: f32) {
    // 梁の継手：上下のフランジとウェブを挟む添え板と、高力ボルト。x が梁の長さの向き。
    let t = 0.016;
    for z in [0.012, h - 0.012 - t] {
        cube(m, [-x, -y, z], [x, y, z + t], GALV);
    }
    for s in [-1.0, 1.0] {
        let (a, b) = if s < 0.0 { (-0.03, -0.018) } else { (0.018, 0.03) };
        cube(m, [-x * 0.6, a, h * 0.14], [x * 0.6, b, h * 0.86], GALV);
    }
    let n = ((x * 2.0 - 0.08) / 0.08).floor().max(1.0) as i32;
    for i in 0..=n {
        let a = -x + 0.04 + (x * 2.0 - 0.08) * i as f32 / n as f32;
        for b in [-y * 0.65, y * 0.65] {
            m.with(CHROME, |m| {
                m.prism(&circle(a, b, 0.018, 6), &[], 0.0, 0.0121);
                m.prism(&circle(a, b, 0.018, 6), &[], h - 0.0121, h);
            });
        }
    }
}
