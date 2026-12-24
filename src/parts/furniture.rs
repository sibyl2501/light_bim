//! 家具と、室内に置く物。作り方の決まりは parts/mod.rs にある。

use super::*;

/// 机
pub(super) fn desk(m: &mut Mesh, x: f32, y: f32, h: f32) {
    soft(m, [-x, -y, h - 0.03], [x, y, h], 0.006, WOOD);
    for s in [-1.0, 1.0] {
        let e = s * (x - 0.05);
        cube(m, [e - 0.02, -y + 0.05, 0.0], [e + 0.02, y - 0.05, h - 0.03], FRAME);
    }
    cube(m, [-x + 0.07, y - 0.08, h * 0.45], [x - 0.07, y - 0.06, h - 0.03], FRAME);
    soft(m, [x - 0.47, -y + 0.06, 0.1], [x - 0.09, y - 0.1, h - 0.05], 0.008, WHITE);
}

/// 事務椅子
pub(super) fn office_chair(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let seat = h * 0.47;
    soft(m, [-x * 0.8, -y * 0.75, seat - 0.07], [x * 0.8, y * 0.7, seat], 0.03, CLOTH);
    soft(m, [-x * 0.72, y * 0.62, seat + 0.1], [x * 0.72, y * 0.8, h], 0.03, CLOTH);
    cube(m, [-0.03, y * 0.55, seat - 0.05], [0.03, y * 0.64, seat + 0.25], DARK);
    rod(m, 0.0, 0.0, 0.03, 0.09, seat - 0.07, CHROME);
    for i in 0..5 {
        let a = i as f32 / 5.0 * TAU + 0.3;
        let (ex, ey) = (a.cos() * (x - 0.035), a.sin() * (y - 0.035));
        m.with(DARK, |m| m.bar([0.0, 0.0, 0.085], [ex, ey, 0.065], 0.02));
        rod(m, ex, ey, 0.028, 0.0, 0.05, RUBBER);
    }
    for s in [-1.0, 1.0] {
        soft(m, [s * x * 0.92 - 0.03, -y * 0.4, seat + 0.17], [s * x * 0.92 + 0.03, y * 0.4, seat + 0.2], 0.01, DARK);
        cube(m, [s * x * 0.86 - 0.012, -0.03, seat - 0.05], [s * x * 0.86 + 0.012, 0.03, seat + 0.18], DARK);
    }
}

/// テーブル
pub(super) fn table(m: &mut Mesh, x: f32, y: f32, h: f32) {
    soft(m, [-x, -y, h - 0.035], [x, y, h], 0.01, WOOD);
    for (i, j) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
        let (a, b) = (i * (x - 0.07), j * (y - 0.07));
        cube(m, [a - 0.03, b - 0.03, 0.0], [a + 0.03, b + 0.03, h - 0.035], WOOD);
    }
    cube(m, [-x + 0.1, -y + 0.06, h - 0.1], [x - 0.1, -y + 0.08, h - 0.035], WOOD);
    cube(m, [-x + 0.1, y - 0.08, h - 0.1], [x - 0.1, y - 0.06, h - 0.035], WOOD);
}

/// 椅子
pub(super) fn dining_chair(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let seat = h * 0.55;
    soft(m, [-x, -y, seat - 0.04], [x, y - 0.04, seat], 0.015, CLOTH);
    for i in [-1.0, 1.0] {
        let a = i * (x - 0.025);
        cube(m, [a - 0.018, -y + 0.01, 0.0], [a + 0.018, -y + 0.046, seat - 0.04], WOOD);
        cube(m, [a - 0.018, y - 0.046, 0.0], [a + 0.018, y - 0.01, h], WOOD);
    }
    soft(m, [-x + 0.04, y - 0.04, h - 0.2], [x - 0.04, y - 0.015, h - 0.02], 0.008, WOOD);
}

/// ソファ
pub(super) fn sofa(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let arm = 0.16;
    soft(m, [-x, -y, 0.08], [x, y, 0.26], 0.03, CLOTH);
    soft(m, [-x, y - 0.2, 0.2], [x, y, h], 0.06, CLOTH);
    for s in [-1.0, 1.0] {
        let (a, b) = if s < 0.0 { (-x, -x + arm) } else { (x - arm, x) };
        soft(m, [a, -y, 0.2], [b, y - 0.1, h * 0.75], 0.05, CLOTH);
    }
    let n = ((x * 2.0 - arm * 2.0) / 0.75).round().max(1.0) as i32;
    let w = (x * 2.0 - arm * 2.0) / n as f32;
    for i in 0..n {
        let a = -x + arm + w * i as f32;
        soft(m, [a + 0.004, -y - 0.0, 0.25], [a + w - 0.004, y - 0.2, 0.43], 0.045, CLOTH);
        soft(m, [a + 0.01, y - 0.34, 0.42], [a + w - 0.01, y - 0.17, h - 0.02], 0.06, CLOTH);
    }
    for (i, j) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
        rod(m, i * (x - 0.08), j * (y - 0.08), 0.02, 0.0, 0.09, WOOD);
    }
}

/// ベッド
pub(super) fn bed(m: &mut Mesh, x: f32, y: f32, h: f32) {
    soft(m, [-x, -y, 0.12], [x, y - 0.05, 0.3], 0.015, WOOD);
    soft(m, [-x, y - 0.06, 0.0], [x, y, h], 0.015, WOOD);
    soft(m, [-x + 0.03, -y + 0.03, 0.29], [x - 0.03, y - 0.06, 0.5], 0.05, LINEN);
    soft(m, [-x + 0.005, -y + 0.01, 0.36], [x - 0.005, y - 0.6, 0.54], 0.06, CLOTH);
    let n = if x > 0.65 { 2 } else { 1 };
    let w = (x * 2.0 - 0.2) / n as f32;
    for i in 0..n {
        let a = -x + 0.1 + w * i as f32;
        soft(m, [a + 0.03, y - 0.5, 0.49], [a + w - 0.03, y - 0.12, 0.61], 0.055, LINEN);
    }
    for (i, j) in [(-1.0, -1.0), (1.0, -1.0)] {
        cube(m, [i * (x - 0.06) - 0.03, j * (y - 0.08) - 0.03, 0.0], [i * (x - 0.06) + 0.03, j * (y - 0.08) + 0.03, 0.13], WOOD);
    }
}

/// 本棚
pub(super) fn shelf(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let t = 0.02;
    for s in [-x, x - t] {
        cube(m, [s, -y, 0.0], [s + t, y, h], WOOD);
    }
    cube(m, [-x + t, y - 0.01, 0.0], [x - t, y, h], WOOD);
    let n = (h / 0.33).round().max(2.0) as i32;
    for i in 0..=n {
        let z = (h - t) * i as f32 / n as f32;
        cube(m, [-x + t, -y + 0.005, z], [x - t, y - 0.01, z + t], WOOD);
    }
    // 本を並べる
    let colors = [DARK, CLOTH, WHITE, DOOR, LINEN, CAR];
    for i in 0..n {
        let z = (h - t) * i as f32 / n as f32 + t;
        let room = h / n as f32 - 0.06;
        let (mut a, mut k) = (-x + t + 0.01, i as usize * 7);
        let end = x - t - 0.05 - 0.13 * ((i * 5) % 4) as f32;
        while a < end {
            let w = 0.018 + (k * 37 % 5) as f32 * 0.006;
            let tall = room * (0.68 + (k * 53 % 7) as f32 * 0.045);
            cube(m, [a, -y + 0.05, z], [a + w, y - 0.03, z + tall], colors[k * 11 % 6]);
            a += w + 0.001;
            k += 1;
        }
    }
}

/// 収納
pub(super) fn closet(m: &mut Mesh, x: f32, y: f32, h: f32) {
    cube(m, [-x, -y + 0.022, 0.0], [x, y, h], WHITE);
    let n = (x * 2.0 / 0.5).round().max(1.0) as i32;
    let w = x * 2.0 / n as f32;
    for i in 0..n {
        let a = -x + w * i as f32;
        soft(m, [a + 0.002, -y + 0.002, 0.06], [a + w - 0.002, -y + 0.021, h - 0.02], 0.003, WHITE);
        let grip = if i % 2 == 0 { a + w - 0.05 } else { a + 0.035 };
        cube(m, [grip, -y, h * 0.42], [grip + 0.015, -y + 0.004, h * 0.55], CHROME);
    }
}

/// テレビ台
pub(super) fn tv_board(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let b = 0.42f32.min(h * 0.45);
    soft(m, [-x, -y, 0.06], [x, y, b], 0.006, WOOD);
    cube(m, [-x + 0.05, -y + 0.05, 0.0], [x - 0.05, y - 0.03, 0.07], DARK);
    let w = (x * 0.9).min((h - b) * 0.98);
    soft(m, [-w, -0.02, b + 0.06], [w, 0.02, h], 0.006, DARK);
    cube(m, [-w + 0.012, -0.022, b + 0.075], [w - 0.012, -0.019, h - 0.012], SCREEN);
    cube(m, [-0.15, -0.1, b], [0.15, 0.1, b + 0.012], DARK);
    cube(m, [-0.03, -0.015, b], [0.03, 0.015, b + 0.08], DARK);
}

/// 観葉植物
pub(super) fn pot_plant(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let pot = h * 0.26;
    let r = x * 0.5;
    m.loft(&[(circle(0.0, 0.0, r * 0.75, 24), 0.0), (circle(0.0, 0.0, r, 24), pot - 0.02), (circle(0.0, 0.0, r, 24), pot)], CERAMIC);
    for i in 0..3 {
        let a = i as f32 * 2.1;
        m.with(BARK, |m| m.bar([a.cos() * 0.03, a.sin() * 0.03, pot - 0.01], [a.cos() * x * 0.35, a.sin() * y * 0.35, h * 0.62], 0.01));
    }
    for i in 0..14 {
        let a = i as f32 * 2.399;
        let z = h * (0.5 + 0.035 * i as f32);
        let r = x * (0.62 - 0.02 * i as f32);
        m.leaf([a.cos() * r * 0.25, a.sin() * r * 0.25, z - 0.03], [a.cos() * r, a.sin() * r, z + 0.02 * h], 0.1 * x / 0.3, LEAF);
    }
}

/// 事務机 PC付き
pub(super) fn oa_desk(m: &mut Mesh, x: f32, y: f32, h: f32) {
    soft(m, [-x, -y, h * 0.62 - 0.025], [x, y, h * 0.62], 0.004, WHITE);
    let t = h * 0.62;
    for s in [-1.0, 1.0] {
        let e = s * (x - 0.03);
        cube(m, [e - 0.015, -y + 0.06, 0.02], [e + 0.015, y - 0.02, t - 0.025], FRAME_SILVER);
        cube(m, [e - 0.02, -y + 0.02, 0.0], [e + 0.02, y, 0.021], FRAME_SILVER);
    }
    cube(m, [x - 0.45, -y + 0.05, 0.05], [x - 0.06, y - 0.06, t - 0.03], WHITE);
    // モニター、キーボード、ノートと書類
    soft(m, [-0.28, y * 0.35, t + 0.12], [0.28, y * 0.35 + 0.025, h], 0.006, DARK);
    cube(m, [-0.27, y * 0.35 - 0.002, t + 0.135], [0.27, y * 0.35 + 0.001, h - 0.012], SCREEN);
    cube(m, [-0.03, y * 0.35 + 0.02, t], [0.03, y * 0.35 + 0.04, t + 0.25], DARK);
    soft(m, [-0.12, y * 0.2, t], [0.12, y * 0.7, t + 0.01], 0.003, DARK);
    soft(m, [-0.22, -y * 0.45, t], [0.2, -y * 0.1, t + 0.015], 0.003, DARK);
    cube(m, [x * 0.5, -y * 0.5, t], [x * 0.5 + 0.21, -y * 0.5 + 0.29, t + 0.02], PAPER);
}

/// 絵画
pub(super) fn painting(m: &mut Mesh, x: f32, y: f32, h: f32) {
    cube(m, [-x, -y * 0.2, 0.0], [x, y, h], WOOD);
    cube(m, [-x + 0.03, -y * 0.6, 0.03], [x - 0.03, -y * 0.19, h - 0.03], PAPER);
    let e = 0.03 + (x.min(h / 2.0) * 0.16);
    cube(m, [-x + e, -y, e], [x - e, -y * 0.59, h - e], CANVAS);
}

/// 彫刻
pub(super) fn sculpture(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let base = h * 0.32;
    cube(m, [-x * 0.72, -y * 0.72, 0.0], [x * 0.72, y * 0.72, base], WHITE);
    // ねじれながら立ち上がる石の彫刻
    let n = 26;
    let layers: Vec<(Vec<P2>, f32)> = (0..=n).map(|i| {
        let t = i as f32 / n as f32;
        let turn = t * 2.4;
        let r = 0.30 + 0.34 * (t * PI * 0.95).sin() * (1.0 - 0.25 * t);
        let ring = (0..28).map(|j| {
            let a = j as f32 / 28.0 * TAU;
            let q = r * (1.0 + 0.28 * (a * 2.0).cos());
            let (px, py) = (q * a.cos(), q * a.sin());
            [(px * turn.cos() - py * turn.sin() + 0.18 * (t * 3.0).sin()) * x, (px * turn.sin() + py * turn.cos()) * y]
        }).collect();
        (ring, base + (h - base) * t)
    }).collect();
    m.loft(&layers, CERAMIC);
}

/// 食卓の上の物
pub(super) fn dish(m: &mut Mesh, x: f32, y: f32, h: f32) {
    // 食卓の上：皿、カップ、花瓶
    for (i, j) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
        let (a, b) = (i * x * 0.62, j * (y - 0.12));
        m.loft(&[(circle(a, b, 0.07, 24), 0.0), (circle(a, b, 0.12, 24), 0.016), (circle(a, b, 0.115, 24), 0.018)], WHITE);
        rod(m, a + 0.17, b, 0.036, 0.0, 0.08, CERAMIC);
    }
    m.loft(&[(circle(0.0, 0.0, 0.035, 20), 0.0), (circle(0.0, 0.0, 0.06, 20), h * 0.2), (circle(0.0, 0.0, 0.025, 20), h * 0.42)], CERAMIC);
    for i in 0..7 {
        let a = i as f32 * 2.399;
        let r = 0.05 + 0.02 * (i % 3) as f32;
        m.leaf([0.0, 0.0, h * 0.4], [a.cos() * r * 2.4, a.sin() * r * 2.4, h * (0.72 + 0.04 * (i % 4) as f32)], 0.035, LEAF);
    }
    soft(m, [-x, -0.02, 0.0], [-x + 0.02, 0.02, 0.004], 0.001, PAPER);
    soft(m, [x - 0.02, -0.02, 0.0], [x, 0.02, 0.004], 0.001, PAPER);
}

/// カウンター
pub(super) fn counter(m: &mut Mesh, x: f32, y: f32, h: f32) {
    soft(m, [-x, -y, h - 0.04], [x, y, h], 0.006, WOOD);
    cube(m, [-x + 0.03, -y + 0.12, 0.0], [x - 0.03, -y + 0.15, h - 0.04], WHITE);
    for s in [-x + 0.03, 0.0, x - 0.06] {
        cube(m, [s, -y + 0.15, 0.0], [s + 0.03, y - 0.02, h - 0.04], WHITE);
    }
    cube(m, [-x + 0.06, -y + 0.15, h * 0.5], [x - 0.06, y - 0.05, h * 0.5 + 0.02], WHITE);
}

/// 会議テーブル
pub(super) fn meeting_table(m: &mut Mesh, x: f32, y: f32, h: f32) {
    soft(m, [-x, -y, h - 0.03], [x, y, h], 0.012, WOOD);
    for s in [-1.0, 1.0] {
        let e = s * (x * 0.62);
        cube(m, [e - 0.04, -y * 0.6, 0.03], [e + 0.04, y * 0.6, h - 0.03], DARK);
        cube(m, [e - 0.06, -y * 0.8, 0.0], [e + 0.06, y * 0.8, 0.031], DARK);
    }
    cube(m, [-x * 0.58, -0.03, h - 0.14], [x * 0.58, 0.03, h - 0.031], DARK);
    soft(m, [-0.2, -0.06, h - 0.001], [0.2, 0.06, h + 0.004], 0.002, CHROME);
}

/// ひとり掛けソファ
pub(super) fn armchair(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let arm = x * 0.26;
    soft(m, [-x, -y, 0.12], [x, y, 0.3], 0.04, CLOTH);
    soft(m, [-x, y - 0.18, 0.25], [x, y, h], 0.06, CLOTH);
    for s in [-1.0, 1.0] {
        let (a, b) = if s < 0.0 { (-x, -x + arm) } else { (x - arm, x) };
        soft(m, [a, -y, 0.25], [b, y - 0.1, h * 0.78], 0.06, CLOTH);
    }
    soft(m, [-x + arm + 0.005, -y + 0.01, 0.28], [x - arm - 0.005, y - 0.17, 0.45], 0.05, CLOTH);
    for (i, j) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
        rod(m, i * (x - 0.09), j * (y - 0.09), 0.018, 0.0, 0.13, WOOD);
    }
}

/// 食器棚
pub(super) fn cupboard(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let c = 0.85f32.min(h * 0.48);
    cube(m, [-x, -y + 0.022, 0.05], [x, y, c], WHITE);
    cube(m, [-x + 0.03, -y + 0.06, 0.0], [x - 0.03, y, 0.051], DARK);
    soft(m, [-x, -y, c], [x, y, c + 0.025], 0.004, WOOD);
    let top = c + 0.4f32.min((h - c) * 0.4);
    cube(m, [-x, -y + 0.12, top], [x, y, h], WHITE);
    for s in [-x, x - 0.02] {
        cube(m, [s, -y + 0.12, c + 0.025], [s + 0.02, y, top], WHITE);
    }
    let n = (x * 2.0 / 0.45).round().max(1.0) as i32;
    let w = x * 2.0 / n as f32;
    for i in 0..n {
        let a = -x + w * i as f32;
        for k in 0..3 {
            let (z0, z1) = (0.06 + (c - 0.07) * k as f32 / 3.0, 0.055 + (c - 0.07) * (k + 1) as f32 / 3.0);
            soft(m, [a + 0.002, -y + 0.003, z0], [a + w - 0.002, -y + 0.021, z1], 0.002, WHITE);
            cube(m, [a + w * 0.3, -y - 0.001, z1 - 0.03], [a + w * 0.7, -y + 0.004, z1 - 0.022], CHROME);
        }
        cube(m, [a + 0.002, -y + 0.1, top + 0.004], [a + w - 0.002, -y + 0.119, h - 0.004], FROST);
    }
}

/// 靴箱
pub(super) fn shoe_box(m: &mut Mesh, x: f32, y: f32, h: f32) {
    cube(m, [-x, -y + 0.022, 0.12], [x, y, h - 0.02], WOOD);
    soft(m, [-x, -y, h - 0.021], [x, y, h], 0.003, WHITE);
    cube(m, [-x + 0.06, -y + 0.08, 0.0], [x - 0.06, y - 0.02, 0.121], DARK);
    let n = (x * 2.0 / 0.4).round().max(1.0) as i32;
    let w = x * 2.0 / n as f32;
    for i in 0..n {
        let a = -x + w * i as f32;
        cube(m, [a + 0.002, -y + 0.004, 0.122], [a + w - 0.002, -y + 0.021, h - 0.024], WOOD);
    }
}

/// ロッカー
pub(super) fn locker(m: &mut Mesh, x: f32, y: f32, h: f32) {
    cube(m, [-x, -y + 0.015, 0.0], [x, y, h], CHROME);
    let n = (x * 2.0 / 0.3).round().max(1.0) as i32;
    let w = x * 2.0 / n as f32;
    for i in 0..n {
        let a = -x + w * i as f32;
        cube(m, [a + 0.004, -y + 0.004, 0.06], [a + w - 0.004, -y + 0.0151, h - 0.01], WHITE);
        cube(m, [a + w - 0.06, -y, h * 0.5], [a + w - 0.035, -y + 0.005, h * 0.56], DARK);
        for k in 0..4 {
            let z = h * 0.88 + 0.02 * k as f32;
            cube(m, [a + w * 0.3, -y + 0.002, z], [a + w * 0.7, -y + 0.0045, z + 0.006], DARK);
        }
    }
}

/// スツール
pub(super) fn stool(m: &mut Mesh, x: f32, y: f32, h: f32) {
    m.loft(&[(circle(0.0, 0.0, x * 0.95, 24), h - 0.05), (circle(0.0, 0.0, x, 24), h - 0.02), (circle(0.0, 0.0, x * 0.94, 24), h)], CLOTH);
    for i in 0..4 {
        let a = (i as f32 + 0.5) / 4.0 * TAU;
        m.with(WOOD, |m| m.bar([a.cos() * x * 0.6, a.sin() * y * 0.6, h - 0.05], [a.cos() * x * 0.92, a.sin() * y * 0.92, 0.0], 0.014));
    }
    m.with(CHROME, |m| m.prism(&circle(0.0, 0.0, x * 0.84, 24), &[circle(0.0, 0.0, x * 0.79, 24)], h * 0.3, h * 0.3 + 0.015));
}

/// 長椅子 背付き
pub(super) fn pew(m: &mut Mesh, x: f32, y: f32, h: f32) {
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

/// 書架 両面
pub(super) fn bookcase(m: &mut Mesh, x: f32, y: f32, h: f32) {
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

/// ラウンジチェア
pub(super) fn lounge(m: &mut Mesh, x: f32, y: f32, h: f32) {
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

/// 花瓶と枝
pub(super) fn vase(m: &mut Mesh, x: f32, y: f32, h: f32) {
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

/// グランドピアノ
pub(super) fn piano(m: &mut Mesh, x: f32, y: f32, h: f32) {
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
