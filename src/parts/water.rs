//! 水まわりと台所。作り方の決まりは parts/mod.rs にある。

use super::*;

/// システムキッチン
pub(super) fn kitchen(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let top = 0.85;
    cube(m, [-x, -y + 0.05, 0.0], [x, y, 0.1], DARK);
    cube(m, [-x, -y + 0.022, 0.09], [x, y, top - 0.04], WHITE);
    let n = (x * 2.0 / 0.6).round().max(2.0) as i32;
    let w = x * 2.0 / n as f32;
    for i in 0..n {
        let a = -x + w * i as f32;
        for (z0, z1) in [(0.1, 0.42), (0.424, 0.62), (0.624, top - 0.045)] {
            soft(m, [a + 0.002, -y + 0.004, z0], [a + w - 0.002, -y + 0.021, z1], 0.002, WHITE);
            cube(m, [a + w * 0.2, -y, z1 - 0.03], [a + w * 0.8, -y + 0.008, z1 - 0.02], CHROME);
        }
    }
    // 天板は流しの部分を抜く
    let (s0, s1) = (x * 0.12, (x * 0.12 + 0.75).min(x - 0.06));
    let (d0, d1) = (-y + 0.09, y - 0.13);
    let outer = vec![[-x, -y], [x, -y], [x, y], [-x, y]];
    let hole = vec![[s0, d0], [s1, d0], [s1, d1], [s0, d1]];
    m.with(STONE, |m| m.prism(&outer, &[hole], top - 0.035, top));
    m.with(CHROME, |m| m.prism(&[[s0 - 0.012, d0 - 0.012], [s1 + 0.012, d0 - 0.012], [s1 + 0.012, d1 + 0.012], [s0 - 0.012, d1 + 0.012]], &[vec![[s0, d0], [s1, d0], [s1, d1], [s0, d1]]], top - 0.2, top - 0.036));
    cube(m, [s0 - 0.012, d0 - 0.012, top - 0.21], [s1 + 0.012, d1 + 0.012, top - 0.198], CHROME);
    let f = (s0 + s1) / 2.0;
    rod(m, f, y - 0.07, 0.016, top, top + 0.24, CHROME);
    m.with(CHROME, |m| m.bar([f, y - 0.07, top + 0.235], [f, y - 0.29, top + 0.2], 0.013));
    // コンロ
    let c = -x * 0.55;
    soft(m, [c - 0.3, -y + 0.07, top], [c + 0.3, y - 0.09, top + 0.012], 0.004, SCREEN);
    for (a, b) in [(-0.15, -0.06), (0.15, -0.06), (0.0, 0.12)] {
        m.with(FRAME, |m| m.prism(&circle(c + a, b, 0.085, 24), &[circle(c + a, b, 0.08, 24)], top + 0.0121, top + 0.014));
    }
    // 吊戸棚と換気扇
    if h > 1.6 {
        cube(m, [c + 0.38, y - 0.36, h - 0.7], [x, y, h], WHITE);
        for i in 0..n {
            let a = c + 0.38 + (x - c - 0.38) * i as f32 / n as f32;
            let b = c + 0.38 + (x - c - 0.38) * (i + 1) as f32 / n as f32;
            soft(m, [a + 0.002, y - 0.38, h - 0.698], [b - 0.002, y - 0.361, h - 0.002], 0.002, WHITE);
        }
        soft(m, [c - 0.36, y - 0.6, h - 0.62], [c + 0.36, y, h - 0.55], 0.008, CHROME);
        cube(m, [c - 0.18, y - 0.32, h - 0.55], [c + 0.18, y, h], CHROME);
    }
}

/// 冷蔵庫
pub(super) fn fridge(m: &mut Mesh, x: f32, y: f32, h: f32) {
    soft(m, [-x, -y + 0.05, 0.03], [x, y, h], 0.012, WHITE);
    cube(m, [-x + 0.03, -y + 0.08, 0.0], [x - 0.03, y - 0.03, 0.04], DARK);
    for (z0, z1) in [(0.05, h * 0.24), (h * 0.245, h * 0.44), (h * 0.445, h - 0.006)] {
        soft(m, [-x + 0.004, -y + 0.012, z0], [x - 0.004, -y + 0.049, z1], 0.01, WHITE);
        cube(m, [-x + 0.03, -y, z1 - 0.045], [x - 0.03, -y + 0.013, z1 - 0.03], CHROME);
    }
}

/// 洗面化粧台
pub(super) fn wash_stand(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let top = 0.8f32.min(h * 0.6);
    cube(m, [-x, -y + 0.05, 0.06], [x, y, top - 0.06], WHITE);
    cube(m, [-x + 0.02, -y + 0.09, 0.0], [x - 0.02, y, 0.07], DARK);
    for s in [-1.0, 1.0] {
        let (a, b) = if s < 0.0 { (-x, 0.0) } else { (0.0, x) };
        soft(m, [a + 0.002, -y + 0.03, 0.07], [b - 0.002, -y + 0.049, top - 0.065], 0.002, WHITE);
        cube(m, [s * 0.05 - 0.007, -y + 0.015, top - 0.28], [s * 0.05 + 0.007, -y + 0.031, top - 0.15], CHROME);
    }
    m.with(CERAMIC, |m| {
        m.basin([-x, -y, top - 0.06], [x, y, top + 0.02], [-x + 0.06, -y + 0.05], [x - 0.06, y - 0.14], 0.14);
    });
    rod(m, 0.0, y - 0.08, 0.018, top + 0.02, top + 0.17, CHROME);
    m.with(CHROME, |m| m.bar([0.0, y - 0.08, top + 0.16], [0.0, y - 0.21, top + 0.12], 0.012));
    if h > top + 0.4 {
        soft(m, [-x, y - 0.14, top + 0.22], [x, y, h], 0.006, WHITE);
        cube(m, [-x + 0.02, y - 0.145, top + 0.24], [x - 0.02, y - 0.139, h - 0.1], MIRROR);
        cube(m, [-x + 0.08, y - 0.15, h - 0.07], [x - 0.08, y - 0.139, h - 0.03], WHITE);
    }
}

/// 洋式便器
pub(super) fn toilet(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let rim = h * 0.47;
    let oval = |k: f32, back: f32| -> Vec<P2> {
        (0..28).map(|i| i as f32 / 28.0 * TAU).map(|a| [x * 0.95 * k * a.cos(), -y * 0.42 + back + (if a.sin() < 0.0 { y * 0.58 } else { y * 0.5 }) * k * a.sin()]).collect()
    };
    m.loft(&[(oval(0.55, 0.06), 0.0), (oval(0.55, 0.05), rim * 0.35), (oval(0.86, 0.0), rim * 0.8), (oval(0.97, 0.0), rim - 0.02)], CERAMIC);
    m.loft(&[(oval(1.0, 0.0), rim - 0.019), (oval(1.0, 0.0), rim), (oval(0.96, 0.0), rim + 0.015), (oval(0.9, 0.0), rim + 0.022)], WHITE);
    soft(m, [-x * 0.62, y * 0.08, 0.0], [x * 0.62, y * 0.6, rim], 0.03, CERAMIC);
    soft(m, [-x * 0.95, y * 0.42, rim - 0.04], [x * 0.95, y, h - 0.03], 0.03, CERAMIC);
    soft(m, [-x, y * 0.38, h - 0.035], [x, y, h], 0.012, CERAMIC);
    rod(m, x * 0.97, y * 0.7, 0.012, h - 0.14, h - 0.09, CHROME);
}

/// 浴槽
pub(super) fn bath(m: &mut Mesh, x: f32, y: f32, h: f32) {
    m.with(CERAMIC, |m| m.basin([-x, -y, 0.0], [x, y, h], [-x + 0.09, -y + 0.09], [x - 0.09, y - 0.09], h - 0.08));
}

/// 洗濯機
pub(super) fn washer(m: &mut Mesh, x: f32, y: f32, h: f32) {
    soft(m, [-x, -y + 0.02, 0.03], [x, y, h - 0.02], 0.02, WHITE);
    cube(m, [-x + 0.04, -y + 0.06, 0.0], [x - 0.04, y - 0.04, 0.04], DARK);
    soft(m, [-x + 0.03, -y + 0.05, h - 0.021], [x - 0.03, y - 0.15, h], 0.01, SCREEN);
    cube(m, [-x + 0.06, -y, h * 0.86], [x - 0.06, -y + 0.021, h * 0.93], DARK);
}

/// 鏡
pub(super) fn mirror(m: &mut Mesh, x: f32, y: f32, h: f32) {
    cube(m, [-x, -y + 0.004, 0.0], [x, y, h], FRAME);
    cube(m, [-x + 0.012, -y, 0.012], [x - 0.012, -y + 0.0041, h - 0.012], MIRROR);
}

/// アイランドキッチン
pub(super) fn island(m: &mut Mesh, x: f32, y: f32, h: f32) {
    cube(m, [-x + 0.02, -y + 0.3, 0.0], [x - 0.02, y - 0.05, 0.1], DARK);
    cube(m, [-x + 0.01, -y + 0.25, 0.09], [x - 0.01, y - 0.021, h - 0.04], WHITE);
    let n = (x * 2.0 / 0.6).round().max(2.0) as i32;
    let w = (x * 2.0 - 0.02) / n as f32;
    for i in 0..n {
        let a = -x + 0.01 + w * i as f32;
        soft(m, [a + 0.002, y - 0.02, 0.1], [a + w - 0.002, y - 0.003, h - 0.045], 0.002, WHITE);
    }
    let (s0, s1, d0, d1) = (x * 0.15, (x * 0.15 + 0.75).min(x - 0.08), 0.02, y - 0.12);
    let frame = |e: f32| vec![[s0 - e, d0 - e], [s1 + e, d0 - e], [s1 + e, d1 + e], [s0 - e, d1 + e]];
    m.with(STONE, |m| m.prism(&[[-x, -y], [x, -y], [x, y], [-x, y]], &[frame(0.0)], h - 0.035, h));
    m.with(CHROME, |m| m.prism(&frame(0.012), &[frame(0.0)], h - 0.2, h - 0.036));
    cube(m, [s0 - 0.012, d0 - 0.012, h - 0.21], [s1 + 0.012, d1 + 0.012, h - 0.198], CHROME);
    soft(m, [-x * 0.8, 0.0, h - 0.001], [-x * 0.8 + 0.6, y - 0.08, h + 0.006], 0.003, SCREEN);
}

/// 小便器
pub(super) fn urinal(m: &mut Mesh, x: f32, y: f32, h: f32) {
    soft(m, [-x, -y + 0.1, h * 0.12], [x, y, h], 0.06, CERAMIC);
    m.with(CERAMIC, |m| m.basin([-x * 0.94, -y, h * 0.1], [x * 0.94, y * 0.2, h * 0.42], [-x * 0.8, -y + 0.03], [x * 0.8, y * 0.05], h * 0.25));
    cube(m, [-x * 0.55, -y + 0.095, h * 0.5], [x * 0.55, -y + 0.102, h * 0.86], WHITE);
    cube(m, [-x * 0.5, 0.0, 0.0], [x * 0.5, y, h * 0.13], CERAMIC);
    cube(m, [-0.03, -y + 0.09, h * 0.9], [0.03, -y + 0.101, h * 0.94], DARK);
}

/// トイレブース
pub(super) fn booth(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let t = 0.04;
    for s in [-x, x - t] {
        cube(m, [s, -y, 0.1], [s + t, y, h], WHITE);
        rod(m, s + t / 2.0, -y + 0.05, 0.018, 0.0, 0.101, CHROME);
        rod(m, s + t / 2.0, y - 0.05, 0.018, 0.0, 0.101, CHROME);
    }
    let door = 0.6f32.min(x * 1.5);
    cube(m, [-x + t, -y, 0.1], [x - t - door, -y + t, h], WHITE);
    cube(m, [x - t - door + 0.004, -y + 0.005, 0.12], [x - t - 0.004, -y + t - 0.005, h - 0.03], DOOR);
    cube(m, [x - t - door + 0.04, -y - 0.012, h * 0.48], [x - t - door + 0.07, -y + 0.006, h * 0.54], CHROME);
    cube(m, [-x, -y - 0.002, h - 0.028], [x, -y + t + 0.002, h], CHROME);
}

/// 洗面カウンター
pub(super) fn wash_counter(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let n = (x * 2.0 / 0.8).round().max(1.0) as i32;
    let w = x * 2.0 / n as f32;
    for i in 0..n {
        let c = -x + w * (i as f32 + 0.5);
        m.with(CERAMIC, |m| m.basin([c - w / 2.0 + 0.0005, -y, h - 0.12], [c + w / 2.0 - 0.0005, y, h], [c - 0.25f32.min(w * 0.4), -y + 0.07], [c + 0.25f32.min(w * 0.4), y - 0.16], 0.1));
        rod(m, c, y - 0.08, 0.016, h, h + 0.15, CHROME);
        m.with(CHROME, |m| m.bar([c, y - 0.08, h + 0.145], [c, y - 0.22, h + 0.11], 0.011));
    }
    cube(m, [-x, y - 0.06, 0.0], [x, y, h - 0.121], WHITE);
    for s in [-x, x - 0.03] {
        cube(m, [s, -y + 0.08, 0.35], [s + 0.03, y - 0.061, h - 0.121], WHITE);
    }
}
