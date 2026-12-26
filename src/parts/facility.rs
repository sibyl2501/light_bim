//! 店舗、事務所、駅、劇場などに置く部品。作り方の決まりは parts/mod.rs にある。

use super::*;

/// 四隅の脚
fn legs(m: &mut Mesh, x: f32, y: f32, z: f32, r: f32, mat: u8) {
    for (i, j) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
        cube(m, [i * (x - r) - r, j * (y - r) - r, 0.0], [i * (x - r) + r, j * (y - r) + r, z], mat);
    }
}

/// 商品の色
const GOODS: [u8; 7] = [RED, CAR, PAPER, DENIM, LINEN, DARK, CLOTH];

/// 棚板の上に、箱入りの商品を並べる。a と b は奥行きの範囲。
fn goods(m: &mut Mesh, x: f32, (a, b): (f32, f32), z: f32, tall: f32, seed: u32) {
    let n = (x * 2.0 / 0.2).floor().max(1.0) as u32;
    let w = x * 2.0 / n as f32;
    for i in 0..n {
        let k = seed * 31 + i / 2;
        if pick(k, 3) < 0.1 {
            continue;
        }
        let at = -x + w * i as f32;
        cube(m, [at + 0.012, a, z], [at + w - 0.012, b, z + tall * (0.55 + 0.4 * pick(k, 2))], GOODS[(pick(k, 1) * 7.0) as usize % 7]);
    }
}

/// 陳列棚。両面なら中央の板の両側に、片面なら手前にだけ商品を並べる。
fn shelves(m: &mut Mesh, x: f32, y: f32, h: f32, both: bool) {
    let mid = if both { 0.0 } else { y - 0.02 };
    cube(m, [-x, -y, 0.0], [x, y, 0.14], WHITE);
    cube(m, [-x, mid - 0.018, 0.14], [x, mid + 0.018, h], WHITE);
    let n = ((h - 0.14) / 0.38).round().max(2.0) as u32;
    let step = (h - 0.16) / n as f32;
    for i in 0..n {
        let z = 0.14 + step * i as f32;
        for s in if both { &[-1.0f32, 1.0][..] } else { &[-1.0][..] } {
            // 上の棚ほど浅くする
            let deep = 1.0 - 0.25 * i as f32 / n as f32;
            let edge = if both { s * y * deep } else { mid - (mid + y) * deep };
            let (a, b) = (edge.min(mid + s * 0.02), edge.max(mid + s * 0.02));
            if i > 0 {
                cube(m, [-x + 0.005, a, z], [x - 0.005, b, z + 0.02], WHITE);
            }
            goods(m, x - 0.03, (a + 0.03, b - 0.03), z + 0.0205, step - 0.08, i * 7 + (*s > 0.0) as u32 * 53);
        }
    }
}

/// 陳列棚 両面
pub(super) fn gondola(m: &mut Mesh, x: f32, y: f32, h: f32) {
    shelves(m, x, y, h, true);
}

/// 陳列棚 壁付け
pub(super) fn wall_shelf(m: &mut Mesh, x: f32, y: f32, h: f32) {
    shelves(m, x, y, h, false);
}

/// 服の掛かったハンガーラック
pub(super) fn rack(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let bar = h - 0.02;
    for s in [-1.0, 1.0] {
        let e = s * (x - 0.02);
        cube(m, [e - 0.014, -0.014, 0.02], [e + 0.014, 0.014, h], CHROME);
        cube(m, [e - 0.02, -y, 0.0], [e + 0.02, y, 0.03], CHROME);
    }
    cube(m, [-x + 0.03, -0.012, bar - 0.024], [x - 0.03, 0.012, bar], CHROME);
    let n = ((x * 2.0 - 0.2) / 0.062) as u32;
    for i in 0..n {
        // 同じ服が4着ずつ続く
        let k = i / 4;
        let c = -x + 0.1 + 0.062 * i as f32;
        let (w, long) = (y * (0.72 + 0.2 * pick(k, 5)), (h - 0.3) * (0.52 + 0.36 * pick(k, 6)));
        let top = bar - 0.09;
        let coat = vec![[-w, top - 0.1], [-0.05, top], [0.05, top], [w, top - 0.1], [w * 0.94, top - long], [-w * 0.94, top - long]];
        m.across(&[(coat.clone(), c), (coat, c + 0.036)], GOODS[(pick(k, 7) * 7.0) as usize % 7]);
        cube(m, [c + 0.014, -0.004, top - 0.002], [c + 0.020, 0.004, bar - 0.0245], CHROME);
    }
}

/// ガラスの陳列ケース
pub(super) fn showcase(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let c = h * 0.55;
    soft(m, [-x, -y, 0.06], [x, y, c], 0.006, WHITE);
    cube(m, [-x + 0.03, -y + 0.04, 0.0], [x - 0.03, y - 0.04, 0.061], DARK);
    let t = 0.006;
    for (lo, hi) in [([-x, -y], [x, -y + t]), ([-x, y - t], [x, y]), ([-x, -y + t], [-x + t, y - t]), ([x - t, -y + t], [x, y - t])] {
        cube(m, [lo[0], lo[1], c + 0.001], [hi[0], hi[1], h - 0.012], GLASS);
    }
    cube(m, [-x, -y, h - 0.0115], [x, y, h], GLASS);
    let n = (x * 2.0 / 0.24).round() as u32;
    for i in 0..n {
        let a = -x + x * 2.0 * (i as f32 + 0.5) / n as f32;
        cube(m, [a - 0.06, -y * 0.5, c + 0.001], [a + 0.06, y * 0.2, c + 0.05], [LINEN, DARK, PAPER][i as usize % 3]);
        cube(m, [a - 0.02, -y * 0.25, c + 0.0505], [a + 0.02, -y * 0.05, c + 0.085], CHROME);
    }
}

/// 畳んだ服や小物を載せた陳列台
pub(super) fn display_table(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let top = h - 0.12;
    soft(m, [-x, -y, top - 0.05], [x, y, top], 0.006, WOOD);
    legs(m, x - 0.03, y - 0.03, top - 0.05, 0.025, DARK);
    let (nx, ny) = (((x * 2.0) / 0.36).floor() as u32, ((y * 2.0) / 0.42).floor() as u32);
    for i in 0..nx {
        for j in 0..ny {
            let k = i * 7 + j * 3;
            let (a, b) = (-x + x * 2.0 * (i as f32 + 0.5) / nx as f32, -y + y * 2.0 * (j as f32 + 0.5) / ny as f32);
            let tall = 0.12 * (0.35 + 0.65 * pick(k, 8));
            soft(m, [a - 0.13, b - 0.16, top + 0.0005], [a + 0.13, b + 0.16, if k == 0 { h } else { top + tall }], 0.012, GOODS[(pick(k, 9) * 7.0) as usize % 7]);
        }
    }
}

/// レジカウンター
pub(super) fn register(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let top = h - 0.27;
    soft(m, [-x, -y, top - 0.04], [x, y, top], 0.006, WOOD);
    cube(m, [-x + 0.02, -y + 0.03, 0.0], [x - 0.02, y - 0.12, top - 0.0405], WHITE);
    // 画面、レシートの印刷機、カードの読み取り機
    cube(m, [-0.30, 0.02, top + 0.0005], [-0.02, y * 0.7, top + 0.05], DARK);
    cube(m, [-0.18, 0.09, top + 0.0505], [-0.14, 0.13, h - 0.2], DARK);
    soft(m, [-0.34, 0.07, h - 0.24], [0.02, 0.0895, h], 0.005, DARK);
    cube(m, [-0.32, 0.0896, h - 0.225], [0.0, 0.0935, h - 0.015], SCREEN);
    soft(m, [0.10, 0.0, top + 0.0005], [0.26, y * 0.6, top + 0.13], 0.008, WHITE);
    soft(m, [0.34, -y * 0.6, top + 0.0005], [0.43, -y * 0.1, top + 0.045], 0.006, DARK);
}

/// 服を着せた人形
pub(super) fn mannequin(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let from = m.mat.len();
    figure::figure(m, h, glam::Vec2::new(x, y), figure::Pose::Stand, false);
    // 肌を、つやのない白にする
    m.mat[from..].iter_mut().filter(|v| matches!(**v, SKIN | LIP | HAIR)).for_each(|v| *v = WHITE);
}

/// 1本脚の丸テーブル
pub(super) fn cafe_table(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let oval = |k: f32| -> Vec<P2> { circle(0.0, 0.0, 1.0, 28).into_iter().map(|p| [p[0] * x * k, p[1] * y * k]).collect() };
    m.loft(&[(oval(0.985), h - 0.028), (oval(1.0), h - 0.02), (oval(1.0), h - 0.006), (oval(0.985), h)], WOOD);
    rod(m, 0.0, 0.0, 0.028, 0.0205, h - 0.0285, DARK);
    m.loft(&[(oval(0.62), 0.0), (oval(0.62), 0.012), (oval(0.12), 0.02)], DARK);
}

/// 壁付けの長椅子
pub(super) fn banquette(m: &mut Mesh, x: f32, y: f32, h: f32) {
    cube(m, [-x, -y + 0.07, 0.0], [x, y, 0.3], WOOD);
    cube(m, [-x, y - 0.1, 0.3005], [x, y, h], WOOD);
    let n = (x * 2.0 / 0.6).round().max(1.0) as u32;
    let w = x * 2.0 / n as f32;
    for i in 0..n {
        let a = -x + w * i as f32;
        soft(m, [a + 0.003, -y, 0.3005], [a + w - 0.003, y - 0.1005, 0.44], 0.035, CLOTH);
        soft(m, [a + 0.003, y - 0.18, 0.4405], [a + w - 0.003, y - 0.1005, h - 0.04], 0.03, CLOTH);
    }
}

/// 厨房の調理台、こんろ、排気フード
pub(super) fn range(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let top = 0.85f32.min(h * 0.42);
    cube(m, [-x, -y + 0.02, 0.1], [x, y, top], CHROME);
    legs(m, x - 0.02, y - 0.03, 0.0995, 0.02, CHROME);
    for i in 0..3 {
        let c = -x * 0.62 + x * 0.42 * i as f32;
        for j in [-0.4, 0.35] {
            m.with(DARK, |m| m.prism(&circle(c, j * y, 0.12, 20), &[circle(c, j * y, 0.085, 20)], top + 0.0005, top + 0.03));
        }
        cube(m, [c - 0.025, -y, top - 0.12], [c + 0.025, -y + 0.0195, top - 0.07], DARK);
    }
    // 鍋
    m.loft(&[(circle(-x * 0.62, y * 0.35, 0.13, 24), top + 0.031), (circle(-x * 0.62, y * 0.35, 0.13, 24), top + 0.24)], CHROME);
    cube(m, [x * 0.45, -y * 0.7, top + 0.0005], [x * 0.95, y * 0.6, top + 0.02], WOOD);
    cube(m, [-x, y - 0.02, top + 0.0005], [x, y, h - 0.4005], CHROME);
    let hood = |k: f32| -> Vec<P2> { vec![[-x * k, y - y * 2.0 * k], [x * k, y - y * 2.0 * k], [x * k, y], [-x * k, y]] };
    m.loft(&[(hood(1.0), h - 0.4), (hood(1.0), h - 0.28), (hood(0.6), h)], CHROME);
}

/// 食品の冷蔵ケース
pub(super) fn chilled(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let back = y * 0.55;
    cube(m, [-x, -y, 0.0], [x, y, 0.42], WHITE);
    cube(m, [-x, back, 0.4205], [x, y, h], WHITE);
    for s in [-x, x - 0.03] {
        let side = vec![[-y, 0.4205], [back - 0.0005, 0.4205], [back - 0.0005, h - 0.1005], [-y * 0.35, h - 0.1005], [-y, 0.7]];
        m.across(&[(side.clone(), s), (side, s + 0.03)], WHITE);
    }
    cube(m, [-x, -y * 0.45, h - 0.1], [x, back - 0.0005, h], WHITE);
    cube(m, [-x + 0.05, -y * 0.40, h - 0.112], [x - 0.05, -y * 0.25, h - 0.1005], LAMP);
    let n = 4;
    let step = (h - 0.55) / n as f32;
    for i in 0..n {
        let z = 0.4205 + step * i as f32;
        let edge = -y * (0.85 - 0.16 * i as f32);
        if i > 0 {
            cube(m, [-x + 0.031, edge, z], [x - 0.031, back - 0.001, z + 0.018], CHROME);
        }
        goods(m, x - 0.06, (edge + 0.03, back - 0.03), z + if i > 0 { 0.0185 } else { 0.0005 }, step * 0.62, i * 11 + 3);
    }
}

/// 机のあいだに立てる低い仕切り
pub(super) fn screen(m: &mut Mesh, x: f32, y: f32, h: f32) {
    soft(m, [-x, -y * 0.5, 0.05], [x, y * 0.5, h], 0.006, CLOTH);
    for s in [-1.0, 1.0] {
        let e = s * (x - 0.12);
        cube(m, [e - 0.03, -y, 0.0], [e + 0.03, y, 0.0495], CHROME);
    }
}

/// 脚の付いた大型モニター
pub(super) fn monitor(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let low = h - (x * 2.0 * 0.58).min(h * 0.6);
    soft(m, [-x, -0.03, low], [x, 0.03, h], 0.006, DARK);
    cube(m, [-x + 0.015, -0.0345, low + 0.02], [x - 0.015, -0.0305, h - 0.015], SCREEN);
    for s in [-1.0, 1.0] {
        let e = s * x * 0.45;
        cube(m, [e - 0.025, 0.031, 0.0405], [e + 0.025, 0.07, low + 0.3], CHROME);
        cube(m, [e - 0.03, -y, 0.0], [e + 0.03, y, 0.04], CHROME);
    }
    cube(m, [-x * 0.45 + 0.026, 0.035, low - 0.2], [x * 0.45 - 0.026, 0.065, low - 0.15], CHROME);
}

/// 複合機
pub(super) fn copier(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let b = h * 0.62;
    soft(m, [-x, -y + 0.03, 0.03], [x, y, b], 0.01, WHITE);
    cube(m, [-x + 0.04, -y + 0.08, 0.0], [x - 0.04, y - 0.04, 0.0295], DARK);
    for i in 0..4 {
        let z = 0.06 + (b * 0.72) * i as f32 / 4.0;
        soft(m, [-x + 0.015, -y + 0.012, z], [x - 0.015, -y + 0.0295, z + b * 0.165], 0.003, WHITE);
        cube(m, [-0.1, -y + 0.004, z + b * 0.12], [0.1, -y + 0.0115, z + b * 0.14], DARK);
    }
    cube(m, [-x + 0.02, -y * 0.5, b + 0.0005], [-x + 0.12, y, h * 0.8], WHITE);
    cube(m, [-x + 0.1205, y * 0.4, b + 0.0005], [x, y, h * 0.8], WHITE);
    soft(m, [-x, -y * 0.75, h * 0.8 + 0.0005], [x, y, h * 0.86], 0.006, WHITE);
    soft(m, [-x + 0.02, -y * 0.55, h * 0.86 + 0.0005], [x - 0.02, y, h], 0.012, WHITE);
    soft(m, [x * 0.1, -y, h * 0.81], [x * 0.95, -y * 0.755, h * 0.85], 0.004, SCREEN);
}

/// エレベーター乗場の扉。壁の開口に合わせて置く。
pub(super) fn lift_door(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let (jamb, head) = (0.09, 0.16);
    for s in [-x, x - jamb] {
        cube(m, [s, -y, 0.0], [s + jamb, y, h], CHROME);
    }
    cube(m, [-x + jamb + 0.0005, -y, h - head], [x - jamb - 0.0005, y, h], CHROME);
    for (a, b) in [(-x + jamb + 0.0005, -0.002), (0.002, x - jamb - 0.0005)] {
        cube(m, [a, y * 0.1, 0.0], [b, y * 0.6, h - head - 0.0005], FRAME_SILVER);
    }
    // 階の表示と、呼びボタン
    cube(m, [-0.13, -y - 0.004, h - head * 0.75], [0.13, -y - 0.0005, h - head * 0.3], SCREEN);
    cube(m, [x - jamb * 0.8, -y - 0.006, h * 0.44], [x - jamb * 0.2, -y - 0.0005, h * 0.53], DARK);
}

/// 自動改札機
pub(super) fn fare_gate(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let c = h * 0.94;
    soft(m, [-x, -y, 0.0], [x, y, c], 0.05, CHROME);
    for s in [-1.0, 1.0] {
        let e = s * y * 0.72;
        cube(m, [-x * 0.7, e - 0.12, c + 0.0005], [x * 0.7, e + 0.12, c + 0.02], CAR);
        cube(m, [-x * 0.4, e * 0.55 - 0.08, c + 0.0005], [x * 0.4, e * 0.55 + 0.08, h], SCREEN);
    }
}

/// 券売機、現金自動預払機
pub(super) fn ticket_machine(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let b = h * 0.42;
    cube(m, [-x, -y, 0.0], [x, y, b], CHROME);
    cube(m, [-x, -y * 0.45, b + 0.0005], [x, y, h], WHITE);
    let desk = vec![[-y, b + 0.0005], [-y * 0.4505, b + 0.0005], [-y * 0.4505, b + 0.09]];
    m.across(&[(desk.clone(), -x), (desk, x)], CHROME);
    cube(m, [-x * 0.75, -y * 0.45 - 0.012, h * 0.52], [x * 0.35, -y * 0.45 - 0.0005, h * 0.74], SCREEN);
    cube(m, [x * 0.5, -y * 0.45 - 0.01, h * 0.55], [x * 0.85, -y * 0.45 - 0.0005, h * 0.70], DARK);
    cube(m, [-x, -y * 0.45 - 0.008, h * 0.84], [x, -y * 0.45 - 0.0005, h * 0.98], CAR);
}

/// 劇場の椅子。1脚の幅は約 0.52m で、幅に合わせて並べる。
pub(super) fn theater(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let n = (x * 2.0 / 0.52).round().max(1.0) as u32;
    let w = x * 2.0 / n as f32;
    for i in 0..=n {
        let e = (-x + w * i as f32).clamp(-x + 0.025, x - 0.025);
        cube(m, [e - 0.025, -y * 0.55, 0.0], [e + 0.025, y * 0.35, 0.58], DARK);
        soft(m, [e - 0.025, -y * 0.75, 0.5805], [e + 0.025, y * 0.35, 0.62], 0.008, WOOD);
    }
    for i in 0..n {
        let (a, b) = (-x + w * i as f32 + 0.052, -x + w * (i + 1) as f32 - 0.052);
        soft(m, [a, -y, 0.34], [b, y * 0.45, 0.46], 0.035, CLOTH);
        let back = |t: f32| vec![[y * 0.46 + t, 0.40], [y * 0.62 + t, 0.40], [y + t - 0.03, h], [y * 0.84 + t - 0.03, h]];
        m.across(&[(back(0.0), a - 0.02), (back(0.0), b + 0.02)], CLOTH);
    }
}

/// ランニングマシン
pub(super) fn treadmill(m: &mut Mesh, x: f32, y: f32, h: f32) {
    soft(m, [-x, -y, 0.03], [x, y, 0.16], 0.015, DARK);
    cube(m, [-x * 0.62, -y + 0.1, 0.1605], [x * 0.62, y * 0.62, 0.175], RUBBER);
    for s in [-1.0, 1.0] {
        let e = s * (x - 0.05);
        m.with(CHROME, |m| m.bar([e, y * 0.72, 0.15], [e, y * 0.86, h * 0.82], 0.03));
        m.with(CHROME, |m| m.bar([e, y * 0.80, h * 0.62], [e, y * 0.15, h * 0.62], 0.022));
        cube(m, [e - 0.04, -y * 0.9, 0.0], [e + 0.04, -y * 0.8, 0.0295], RUBBER);
        cube(m, [e - 0.04, y * 0.8, 0.0], [e + 0.04, y * 0.9, 0.0295], RUBBER);
    }
    soft(m, [-x, y * 0.78, h * 0.76], [x, y * 0.95, h], 0.012, DARK);
    cube(m, [-x * 0.6, y * 0.78 - 0.006, h * 0.80], [x * 0.6, y * 0.78 - 0.0005, h * 0.97], SCREEN);
}

/// ナイトテーブル
pub(super) fn night_table(m: &mut Mesh, x: f32, y: f32, h: f32) {
    soft(m, [-x, -y + 0.012, 0.12], [x, y, h - 0.02], 0.006, WOOD);
    soft(m, [-x, -y, h - 0.0195], [x, y, h], 0.004, WOOD);
    legs(m, x - 0.02, y - 0.02, 0.1195, 0.014, DARK);
    cube(m, [-x + 0.01, -y + 0.004, h * 0.55], [x - 0.01, -y + 0.0115, h - 0.05], WOOD);
    cube(m, [-0.04, -y + 0.0005, h * 0.72], [0.04, -y + 0.0035, h * 0.74], CHROME);
}

/// 立て型の案内板
pub(super) fn signage(m: &mut Mesh, x: f32, y: f32, h: f32) {
    cube(m, [-x, -y, 0.0], [x, y, 0.04], CHROME);
    soft(m, [-x, -y * 0.28, 0.0405], [x, y * 0.28, h], 0.01, DARK);
    for s in [-1.0, 1.0] {
        let e = s * y * 0.28;
        cube(m, [-x + 0.03, e.min(e + s * 0.004) + s * 0.0005, h * 0.28], [x - 0.03, e.max(e + s * 0.004) + s * 0.0005, h - 0.04], SCREEN);
    }
}

/// 待合の椅子。1脚の幅は約 0.55m で、幅に合わせて並べる。
pub(super) fn waiting(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let n = (x * 2.0 / 0.55).round().max(1.0) as u32;
    let w = x * 2.0 / n as f32;
    cube(m, [-x, -0.03, 0.3], [x, 0.03, 0.36], CHROME);
    for s in [-1.0, 1.0] {
        let e = s * x * 0.72;
        cube(m, [e - 0.025, -0.025, 0.0305], [e + 0.025, 0.025, 0.2995], CHROME);
        cube(m, [e - 0.025, -y, 0.0], [e + 0.025, y, 0.03], CHROME);
    }
    for i in 0..n {
        let (a, b) = (-x + w * i as f32 + 0.025, -x + w * (i + 1) as f32 - 0.025);
        soft(m, [a, -y, 0.3605], [b, y * 0.62, 0.42], 0.015, CLOTH);
        let back = vec![[y * 0.64, 0.42], [y * 0.78, 0.42], [y, h], [y * 0.86, h]];
        m.across(&[(back.clone(), a), (back, b)], CLOTH);
    }
}

/// 天井に埋め込む空調機
pub(super) fn ceiling_unit(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let r = |k: f32| vec![[-x * k, -y * k], [x * k, -y * k], [x * k, y * k], [-x * k, y * k]];
    m.with(WHITE, |m| m.prism(&r(1.0), &[r(0.58)], 0.0, h));
    cube(m, [-x * 0.57, -y * 0.57, h * 0.3], [x * 0.57, y * 0.57, h * 0.8], WHITE);
    for i in 0..9 {
        let c = -y * 0.5 + y * i as f32 / 8.0;
        cube(m, [-x * 0.52, c - 0.008, h * 0.1], [x * 0.52, c + 0.008, h * 0.2995], DARK);
    }
    for (a, b) in [([-0.75, -0.90], [0.75, -0.80]), ([-0.75, 0.80], [0.75, 0.90]), ([-0.90, -0.75], [-0.80, 0.75]), ([0.80, -0.75], [0.90, 0.75])] {
        cube(m, [a[0] * x, a[1] * y, -0.004], [b[0] * x, b[1] * y, -0.0005], DARK);
    }
}

/// ゲーム機
pub(super) fn arcade(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let side = vec![[-y, 0.0], [y, 0.0], [y, h], [-y * 0.35, h], [-y * 0.35, h * 0.88], [y * 0.05, h * 0.84], [-y * 0.15, h * 0.56], [-y, h * 0.50]];
    m.across(&[(side.clone(), -x), (side.clone(), -x + 0.03)], CAR);
    m.across(&[(side.clone(), x - 0.03), (side.clone(), x)], CAR);
    let body: Vec<P2> = side.iter().map(|p| [p[0] + if p[0] < y * 0.5 { 0.02 } else { 0.0 }, p[1]]).collect();
    m.across(&[(body.clone(), -x + 0.0305), (body, x - 0.0305)], DARK);
    let glass = vec![[y * 0.04, h * 0.82], [y * 0.0705, h * 0.82], [-y * 0.10, h * 0.585], [-y * 0.13, h * 0.585]];
    m.across(&[(glass.clone(), -x + 0.06), (glass, x - 0.06)], SCREEN);
    cube(m, [-x + 0.04, -y * 0.35 + 0.004, h * 0.89], [x - 0.04, -y * 0.35 + 0.0195, h * 0.985], LAMP);
    for (i, mat) in [RED, WHITE, RED].into_iter().enumerate() {
        rod(m, -x * 0.1 + 0.11 * i as f32, -y * 0.62, 0.022, h * 0.515, h * 0.55, mat);
    }
    rod(m, -x * 0.55, -y * 0.62, 0.012, h * 0.51, h * 0.585, CHROME);
}
