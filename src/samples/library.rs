//! ヴォールトの図書館：天辺を細く切り開いた、打放しのヴォールトを6つ並べる。

use super::solid::{P2, arc, cuboid, cut, join, prism};
use super::{Kit, p, town};
use crate::build::corners;
use crate::geometry::{BASE, FRAME_WHITE, GLASS};
use glam::DVec3;

/// ヴォールト1つの幅（柱の芯から芯まで）
const BAY: f64 = 7200.0;
const BAYS: usize = 6;

/// i 番目の柱間の中央の x
fn mid(i: usize) -> f64 {
    BAY * (i as f64 + 0.5)
}

/// 室内は y 0〜30m。南に吹き放ちの柱廊と水盤、北に書庫。
pub fn library(k: &mut Kit, z: &[f64]) {
    let f = z[1];
    let (depth, porch) = (30_000.0, -6600.0);
    let spring = f + 3500.0;
    let w = BAY * BAYS as f64;

    vaults(k, f, depth, porch, spring);

    // ---- 柱と側壁 ----
    for i in 0..=BAYS {
        for y in [porch + 350.0, 0.0, 10_000.0, 20_000.0, depth] {
            k.bar("打放し柱", DVec3::new(BAY * i as f64, y, f - 300.0), DVec3::new(BAY * i as f64, y, spring));
        }
    }
    for (x, s) in [(0.0, 1.0), (w, -1.0)] {
        for y in [0.0, 10_000.0, 20_000.0] {
            let (a, b) = (p(x, y + 300.0), p(x, y + 9700.0));
            let (a, b) = if s > 0.0 { (b, a) } else { (a, b) };
            k.free("石の壁", a, b, (f, spring - 260.0), vec![]);
            k.glass("CW 店先", a, b, (spring - 260.0, spring), 4700.0, 260.0);
        }
    }

    // ---- 床 ----
    k.flat("FS べた基礎", p(-600.0, porch - 100.0), p(w + 600.0, depth + 700.0), f - 40.0);
    k.flat("石の床", p(-600.0, porch - 100.0), p(w + 600.0, 0.0), f);
    for i in 0..BAYS {
        let x = BAY * i as f64;
        k.flat("フロア オーク", p(x + 420.0, 100.0), p(x + BAY - 420.0, depth - 100.0), f + 14.0);
        k.flat("石の床", p(x + if i == 0 { 100.0 } else { -420.0 }, 100.0), p(x + 420.0, depth - 100.0), f + 14.0);
    }
    k.flat("石の床", p(w - 420.0, 100.0), p(w - 100.0, depth - 100.0), f + 14.0);
    let g = f + 14.0;

    shelves(k, g);

    lounge(k, f, g, spring);

    garden(k, depth, porch, w);

    // ---- 構図 ----
    k.shot("水盤ごしの正面", [21.6, -41.0, 1.7], 90.0, 4.0, |s| (s.month, s.day, s.hour, s.lens, s.clouds) = (4, 5, 17.3, 27.0, 0.5));
    k.shot("桜並木と柱廊", [-5.2, -31.0, 1.6], 66.0, 6.0, |s| (s.month, s.day, s.hour, s.lens, s.clouds) = (4, 5, 9.2, 24.0, 0.4));
    k.shot("閲覧室", [18.0, 1.6, 1.65], 90.0, 9.0, |s| (s.month, s.day, s.hour, s.lens) = (4, 12, 11.6, 20.0));
    k.shot("書架とランプ", [15.2, 6.4, 1.4], 38.0, 0.5, |s| (s.month, s.day, s.hour, s.lens, s.blur, s.focus) = (4, 12, 17.7, 40.0, 0.35, 4.6));
    k.shot("日暮れの水盤", [8.0, -35.0, 1.4], 66.0, 5.0, |s| (s.month, s.day, s.hour, s.lens, s.clouds, s.exposure, s.glow) = (4, 5, 18.35, 24.0, 0.5, -0.75, 0.4));
}

/// ヴォールトの屋根、日光を跳ね返す板、妻側の壁とガラス
fn vaults(k: &mut Kit, f: f64, depth: f64, porch: f64, spring: f64) {
    let half = BAY / 2.0;
    let vault = |rx: f64, rz: f64| -> Vec<P2> { arc([0.0, 0.0], [rx, rz], 0.0, 180.0, 40).into_iter().map(|q| [spring + 300.0 + q[1], q[0]]).collect() };
    let outer = {
        let mut r = vault(half - 60.0, 2520.0);
        r.extend([[spring, -half + 60.0], [spring, half - 60.0]]);
        prism(0, 1, &r, porch, depth + 500.0)
    };
    let inner = {
        let mut r = vault(half - 320.0, 2300.0);
        r.extend([[spring - 100.0, -half + 320.0], [spring - 100.0, half - 320.0]]);
        prism(1, 1, &r, porch - 100.0, depth + 600.0)
    };
    // 隣のヴォールトとの間の樋を兼ねた梁
    let beams = join(&cuboid(0, [-half + 1.0, porch, spring], [-half + 420.0, depth + 500.0, spring + 460.0]), &cuboid(0, [half - 420.0, porch, spring], [half - 1.0, depth + 500.0, spring + 460.0]));
    // 天辺の切れ込み。4mごとに、つなぎを残す。
    let slits: Vec<_> = (0..7).map(|i| 600.0 + i as f64 * 4150.0).map(|y| cuboid(2, [-430.0, y, spring + 1500.0], [430.0, y + 3850.0, spring + 4000.0])).collect();
    let shell = cut(&join(&cut(&outer, &[inner]), &beams), &slits);
    let form = k.form(&shell, |_| BASE);
    // 切れ込みの下で日光を受け、天井へ跳ね返す板
    let wing = |s: f64| -> bim_kernel::Body {
        let edge: Vec<P2> = (0..=16).map(|i| i as f64 / 16.0).map(|t| [spring + 2150.0 - 330.0 * t * t, s * (120.0 + 960.0 * t)]).collect();
        let mut r = edge.clone();
        r.extend(edge.iter().rev().map(|q| [q[0] - 28.0, q[1]]));
        prism(0, 1, &r, 700.0, depth - 700.0)
    };
    let wings = [wing(1.0), wing(-1.0)].map(|b| k.form(&b, |_| FRAME_WHITE));
    // 妻側：ヴォールトの下に細いガラスを残した石の壁と、全面のガラス
    let lunette = |rx: f64, rz: f64, y: (f64, f64)| prism(0, 1, &vault(rx, rz), y.0, y.1);
    let stone = k.form(&lunette(half - 560.0, 2060.0, (depth, depth + 220.0)), |_| BASE);
    let ring = k.form(&lunette(half - 322.0, 2298.0, (depth + 100.0, depth + 114.0)), |_| GLASS);
    let front = k.form(&lunette(half - 322.0, 2298.0, (60.0, 74.0)), |_| GLASS);
    for i in 0..BAYS {
        let by = DVec3::new(mid(i), 0.0, 0.0);
        k.set("ヴォールト", form, by);
        k.set("ヴォールトの妻壁", stone, by);
        k.set("彫り込み窓のガラス", ring, by);
        k.set("彫り込み窓のガラス", front, by);
        for s in wings {
            k.set("反射板", s, by);
        }
        k.flat("天窓", p(mid(i) - 560.0, 400.0), p(mid(i) + 560.0, depth - 300.0), spring + 2920.0);
        k.glass("CW 店先", p(BAY * i as f64 + 300.0, 67.0), p(BAY * (i + 1) as f64 - 300.0, 67.0), (f, spring + 300.0), 2200.0, 3800.0);
        k.wall("石の壁", p(BAY * (i + 1) as f64 - 300.0, depth + 110.0), p(BAY * i as f64 + 300.0, depth + 110.0), (f, spring + 300.0), vec![]);
        // 妻の下枠
        k.bar("白い見切り 細", DVec3::new(BAY * i as f64 + 300.0, 67.0, spring + 330.0), DVec3::new(BAY * (i + 1) as f64 - 300.0, 67.0, spring + 330.0));
    }
}

/// 書架と読書机
fn shelves(k: &mut Kit, g: f64) {
    for i in [0, 1, 4, 5] {
        for r in 0..9 {
            for c in 0..3 {
                k.put("書架 両面", mid(i) - 1860.0 + c as f64 * 1860.0, 11_500.0 + r as f64 * 1950.0, g, 0.0);
            }
        }
    }
    for i in [2, 3] {
        // 中央の2列は、奥だけを書架にして見通しを残す
        for r in 0..3 {
            for x in [-1860.0, 1860.0] {
                k.put("書架 両面", mid(i) + x, 23_300.0 + r as f64 * 1950.0, g, 0.0);
            }
        }
        // 読書机
        for r in 0..5 {
            let y = 5200.0 + r as f64 * 3300.0;
            k.put("読書机", mid(i), y, g, 0.0);
            for x in [-800.0, 800.0] {
                k.put("卓上ランプ", mid(i) + x, y, g + 720.0, 0.0);
                k.put("椅子 生成り", mid(i) + x, y - 780.0, g, 180.0);
                k.put("椅子 生成り", mid(i) + x, y + 780.0, g, 0.0);
            }
        }
    }
}

/// 南の窓ぎわ：くつろぐ場所、受付、ピアノ
fn lounge(k: &mut Kit, f: f64, g: f64, spring: f64) {
    for (i, tint) in [(0, 0.0), (1, 25.0)] {
        k.flat("ラグ", p(mid(i) - 2300.0, 2200.0), p(mid(i) + 2300.0, 7200.0), g + 12.0);
        for (x, y, a) in [(-1500.0, 3300.0, 60.0), (1500.0, 3300.0, -60.0), (-1500.0, 6000.0, 120.0), (1500.0, 6000.0, -120.0)] {
            k.put("ラウンジチェア 茶革", mid(i) + x, y, g + 12.0, a + tint);
        }
        k.put("丸い机", mid(i), 4650.0, g + 12.0, 0.0);
        k.put("フロアランプ", mid(i) + 2500.0, 7100.0, g, 0.0);
        k.put("観葉植物", mid(i) - 2800.0, 900.0, g, 0.0);
    }
    k.put("受付カウンター", mid(4), 6500.0, g, 0.0);
    k.put("人物 女性 白", mid(4), 7300.0, g, 0.0);
    k.put("花瓶と枝", mid(4) + 1500.0, 6500.0, g + 1050.0, 0.0);
    k.put("グランドピアノ", mid(5) + 400.0, 4200.0, g, 200.0);
    k.put("ソファ 生成り", mid(5) - 2300.0, 7700.0, g, 90.0);
    for i in 0..BAYS {
        for r in 0..6 {
            k.put("球形ペンダント", mid(i) + if [2, 3].contains(&i) { 1900.0 } else { 0.0 }, 3000.0 + r as f64 * 4700.0, spring - 900.0, 0.0);
        }
    }
    town::walkers(k, &[(mid(2) + 2600.0, 3400.0, 20.0), (mid(3) - 2500.0, 11_500.0, 180.0), (mid(1) + 3000.0, 9900.0, 90.0), (mid(4) - 1000.0, 5200.0, 180.0)], g);
    town::walkers(k, &[(mid(1), -3200.0, 90.0), (mid(4) + 800.0, -4100.0, -80.0), (mid(3), -2000.0, 10.0)], f);
}

/// 庭：柱廊の前の水盤、桜並木、砂利
fn garden(k: &mut Kit, depth: f64, porch: f64, w: f64) {
    k.flat("芝生", p(-52_000.0, -62_000.0), p(w + 52_000.0, depth + 45_000.0), 0.0);
    for (i, s) in [200.0, 100.0].into_iter().enumerate() {
        let y = porch - 100.0 - 420.0 * i as f64;
        k.flat("広場の石", p(-600.0, y - 420.0), p(w + 600.0, y), s);
    }
    let walk = corners(p(-4000.0, -37_000.0), p(w + 4000.0, porch - 940.0));
    let pools = [corners(p(3600.0, -30_000.0), p(BAY * 2.5, -11_000.0)), corners(p(BAY * 3.5, -30_000.0), p(w - 3600.0, -11_000.0))];
    k.plate("砂利 白", &walk, &pools.clone(), 25.0);
    for q in &pools {
        k.plate("広場の石", &corners(q[0] - 260.0, q[2] + 260.0), std::slice::from_ref(q), 70.0);
        k.flat("水面", q[0], q[2], 20.0);
    }
    for i in 0..6 {
        for (x, n) in [(-2200.0, "桜"), (w + 2200.0, "桜")] {
            k.put(n, x, -11_500.0 - i as f64 * 4900.0, 25.0, i as f64 * 70.0);
        }
        k.flat("広場の石", p(BAY * 3.0 - 1500.0, -12_500.0 - i as f64 * 3300.0), p(BAY * 3.0 + 1500.0, -9700.0 - i as f64 * 3300.0), 45.0);
    }
    for (i, x) in [-12_000.0, -14_500.0, w + 12_000.0, w + 15_500.0].into_iter().enumerate() {
        for j in 0..4 {
            k.put("大きな木", x, -30_000.0 + j as f64 * 16_000.0 + i as f64 * 2600.0, 0.0, (i * 77 + j * 53) as f64);
        }
    }
    for i in 0..7 {
        k.put("大きな木", -6000.0 + i as f64 * 9500.0, depth + 13_000.0 + (i as f64 * 1.9).sin() * 2500.0, 0.0, i as f64 * 61.0);
    }
    for i in 0..4 {
        for x in [BAY * 2.5 + 1200.0, BAY * 3.5 - 1200.0] {
            k.put("行灯", x, -13_000.0 - i as f64 * 5000.0, 25.0, 0.0);
        }
        k.put("ベンチ", -1300.0, -14_000.0 - i as f64 * 4900.0, 25.0, 90.0);
        k.put("ベンチ", w + 1300.0, -14_000.0 - i as f64 * 4900.0, 25.0, -90.0);
    }
    for i in 0..18 {
        let x = -3400.0 + i as f64 * 2950.0;
        k.put(if i % 3 == 1 { "草花" } else { "穂のある草" }, x, -38_300.0 + (i as f64 * 1.3).sin() * 500.0, 0.0, i as f64 * 41.0);
    }
    town::walkers(k, &[(BAY * 3.0 + 300.0, -16_500.0, 170.0), (BAY * 3.0 - 500.0, -17_200.0, 175.0), (-3300.0, -20_000.0, 0.0), (w + 3300.0, -27_000.0, 180.0)], 47.0);
}
