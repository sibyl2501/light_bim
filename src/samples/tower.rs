//! 高層ビル2棟：段状に細くなる事務所ビルと、ねじれながら絞られるビル。

use super::{Kit, p, town};
use crate::build::{corners, grid_positions, twisted_side};
use crate::doc::*;
use glam::DVec2;

/// ビルの足元の街：広場、道路、車、人、周りの建物。lo〜hi は敷地の範囲。
fn city(k: &mut Kit, lo: DVec2, hi: DVec2) {
    k.flat("広場の石", lo, hi, -20.0);
    let far = 150_000.0;
    // 広場の外側の街区
    k.plate("歩道", &corners(p(lo.x - far, lo.y), p(hi.x + far, hi.y + far)), &[corners(lo, hi)], -30.0);
    let near = lo.y - 2200.0 - 13_000.0 - 2200.0;
    town::road(k, (lo.x - far, hi.x + far), near, 13_000.0, -30.0, &[
        ("乗用車 白", lo.x + 6000.0), ("ワゴン車 黒", lo.x + 21_000.0), ("乗用車 紺", hi.x - 9000.0), ("乗用車 赤", lo.x - 16_000.0), ("ワゴン車 白", hi.x + 14_000.0), ("乗用車 白", hi.x + 2000.0), ("乗用車 紺", lo.x - 34_000.0),
    ]);
    let mid = (lo.x + hi.x) / 2.0;
    town::crossing(k, mid - 2500.0, mid + 2500.0, near, 13_000.0, -30.0);
    k.flat("歩道", p(lo.x - far, near - far), p(hi.x + far, near), -30.0);
    let n = ((hi.x - lo.x) / 8000.0) as i32;
    for i in 0..=n {
        let x = lo.x + (hi.x - lo.x) * i as f64 / n as f64;
        if (x - mid).abs() > 6000.0 {
            k.put("街路樹", x, lo.y + 1500.0, -20.0, x / 70.0);
        }
        if i % 2 == 0 {
            k.put("街路灯", x + 3500.0, lo.y - 700.0, 100.0, 0.0);
            k.put("街路灯", x + 3500.0, near + 700.0, 100.0, 180.0);
        }
    }
    // 敷地の両脇と裏の通り。奥の街区も同じ間隔の通りで区切る。
    const STREET: f64 = 9000.0;
    const BLOCK: f64 = 46_000.0;
    let z = -18.0;
    let step = BLOCK + STREET;
    let side = |x: f64| x > lo.x - far && x + STREET < hi.x + far;
    let mut streets = vec![];
    for i in 0..4 {
        streets.extend([lo.x - 3000.0 - STREET - i as f64 * step, hi.x + 3000.0 + i as f64 * step]);
    }
    streets.retain(|x| side(*x));
    for x in &streets {
        k.flat("車道", p(*x, lo.y), p(*x + STREET, hi.y + far), z);
        k.flat("車道", p(*x, near - far), p(*x + STREET, near), z);
        let mut y = lo.y + 6000.0;
        while y < hi.y + 60_000.0 {
            k.flat("白線", p(*x + STREET / 2.0 - 75.0, y), p(*x + STREET / 2.0 + 75.0, y + 4000.0), z + 4.0);
            y += 10_000.0;
        }
    }
    // 街区ごとに建物を2棟ずつ。敷地に近いほど低くして、主役のビルを隠さない。
    streets.sort_by(f64::total_cmp);
    let names = ["街の建物 C", "街の建物 A", "街の建物 B", "街の建物 E", "街の建物 D"];
    let mut seed = 7usize;
    for w in streets.windows(2) {
        let (a, b) = (w[0] + STREET, w[1]);
        let count = ((b - a) / 27_000.0).max(1.0) as usize;
        for row in 0..10 {
            // 裏側の6列と、大通りの向かい側の4列
            let back = row < 6;
            let y = if back { hi.y + 16_000.0 + row as f64 * 27_000.0 } else { near - 17_000.0 - (row - 6) as f64 * 27_000.0 };
            // 敷地の横の街区は、敷地と同じ並びにも建てる
            for c in 0..count {
                seed = (seed * 73 + 41) % 1009;
                let x = a + (b - a) * (c as f64 + 0.5) / count as f64;
                let low = !back && row == 6;
                let n = if low { names[[2, 4, 1][seed % 3]] } else { names[seed % 5] };
                k.put(n, x, y, -30.0, 0.0);
            }
        }
        if a > hi.x || b < lo.x {
            let mut y = lo.y + 18_000.0;
            while y < hi.y {
                for c in 0..count {
                    seed = (seed * 73 + 41) % 1009;
                    k.put(names[seed % 5], a + (b - a) * (c as f64 + 0.5) / count as f64, y, -30.0, 0.0);
                }
                y += 27_000.0;
            }
        }
    }
    for (i, x) in streets.iter().enumerate() {
        for j in 0..7 {
            k.put("街路樹", x - 1200.0, lo.y + 8000.0 + j as f64 * 13_000.0, -30.0, (i * 50 + j * 31) as f64);
        }
        k.put(["乗用車 白", "ワゴン車 白", "乗用車 紺"][i % 3], x + 2400.0, lo.y + 24_000.0 + i as f64 * 3000.0, z, 180.0);
    }
}

/// 段状の高層ビルの、通り芯から外壁の面までの距離（mm）
const OUT: f64 = 620.0;

/// 段状の高層ビル。躯体は frames::tower が作る。
pub fn high_rise(k: &mut Kit, z: &[f64]) {
    let (xs, ys) = (grid_positions(&k.b.doc.data, true), grid_positions(&k.b.doc.data, false));
    let (n, d) = (xs.len(), ys[ys.len() - 1]);
    let floors = z.len() - 1;
    // edge は階ごとの右端の通り芯の位置で、下から数えて16番目と22番目の階で、1スパンずつ短くなる。
    let edge = |i: usize| xs[n - 1 - if i >= 21 { 2 } else if i >= 15 { 1 } else { 0 }];
    let core = corners(p(xs[2] - 125.0, ys[1] - 125.0), p(xs[4] + 125.0, ys[2] + 125.0));
    let ring = |e: f64, o: f64| corners(p(-o, -o), p(e + o, d + o));
    for i in 0..floors {
        let (z0, z1) = (z[i], z[i + 1]);
        let e = edge(i);
        let outer = ring(e, OUT);
        let ground = i == 0;
        for s in 0..4 {
            let (a, b) = (outer[s], outer[(s + 1) % 4]);
            k.glass(if ground { "CW 店先" } else { "CW 高層" }, a, b, (z0, z1), if ground { 2400.0 } else { 1200.0 }, if ground { 5200.0 } else { 3950.0 });
        }
        // 躯体の床の外側、天井、床の仕上げ、梁と天井裏を隠す帯
        k.plate("事務所の床", &ring(e, OUT - 130.0), &[ring(e, 0.0)], z1);
        k.plate("天井 岩綿板", &ring(e, OUT - 170.0), std::slice::from_ref(&core), z1 - 1000.0);
        k.plate(if ground { "石の床" } else { "タイルカーペット" }, &ring(e, OUT - 170.0), std::slice::from_ref(&core), z0 + 14.0);
        k.around("スパンドレル", &ring(e, OUT - 150.0), (z1 - 1010.0, z1 + if i + 1 == floors { 0.0 } else { 60.0 }), vec![], false);
        let g = z0 + 14.0;
        if ground {
            continue;
        }
        // 窓ぎわに机を並べる。階ごとに少し変える。
        high_rise_office(k, i, (e, d), g, z1);
        // 段の上のテラス
        if edge(i + 1).min(edge((i + 1).min(floors - 1))) < e && i + 1 < floors {
            let t = edge(i + 1);
            k.flat("屋上の緑", p(t + OUT + 900.0, 900.0), p(e - 600.0, d - 900.0), z1 + 150.0);
            for j in 0..7 {
                k.put("低木", (t + e) / 2.0 + 500.0, 2500.0 + j as f64 * 3300.0, z1 + 150.0, j as f64 * 40.0);
            }
            for (a, b) in [(p(t + OUT, -OUT + 100.0), p(e + OUT - 100.0, -OUT + 100.0)), (p(e + OUT - 100.0, -OUT + 100.0), p(e + OUT - 100.0, d + OUT - 100.0)), (p(e + OUT - 100.0, d + OUT - 100.0), p(t + OUT, d + OUT - 100.0))] {
                k.rail(a, b, z1, 1);
            }
        }
    }
    // ---- 1階のロビー ----
    high_rise_lobby(k, xs[3], ys[1], edge(0), z[1]);
    // ---- 屋上 ----
    let (top, e) = (z[floors], edge(floors - 1));
    k.flat("屋上の防水", p(-OUT + 150.0, -OUT + 150.0), p(e + OUT - 150.0, d + OUT - 150.0), top + 22.0);
    let r = ring(e, OUT);
    for s in 0..4 {
        k.glass("CW 高層", r[s], r[(s + 1) % 4], (top, top + 3600.0), 1200.0, 3600.0);
        let (a, b) = (r[s], r[(s + 1) % 4]);
        k.bar("笠木", a.extend(top + 3640.0), b.extend(top + 3640.0));
    }
    for i in 0..4 {
        k.put("キュービクル", 4500.0 + i as f64 * 5200.0, 5000.0, top + 22.0, 0.0);
        k.put("受水槽", 4500.0 + i as f64 * 5200.0, 20_000.0, top + 22.0, 0.0);
    }
    for i in 0..10 {
        k.put("室外機", 3500.0 + i as f64 * 2000.0, 12_600.0, top + 22.0, 0.0);
    }
    // ---- 広場 ----
    city(k, p(-22_000.0, -26_000.0), p(xs[n - 1] + 22_000.0, d + 16_000.0));
    high_rise_plaza(k, xs[n - 1]);
    // ---- 構図 ----
    k.shot("広場の夕景", [-19.5, -23.0, 1.7], 45.0, 24.0, |s| (s.month, s.day, s.hour, s.lens, s.clouds) = (10, 18, 16.3, 17.0, 0.5));
    k.shot("日暮れの街", [-104.0, -112.0, 62.0], 48.0, -3.0, |s| (s.month, s.day, s.hour, s.lens, s.clouds, s.exposure, s.glow) = (10, 18, 17.55, 28.0, 0.55, -0.75, 0.45));
    k.shot("ロビー", [2.6, 4.2, 1.7], 8.0, 3.0, |s| (s.month, s.day, s.hour, s.lens) = (10, 18, 15.4, 18.0));
    town::walkers(k, &[
        (19_000.0, -6000.0, 10.0), (21_500.0, -9500.0, -10.0), (22_600.0, -9200.0, -5.0), (25_000.0, -15_000.0, 170.0), (17_000.0, -13_000.0, 30.0), (33_000.0, -11_000.0, 80.0), (38_000.0, -10_600.0, 95.0),
        (8000.0, -7600.0, -80.0), (-4000.0, -9000.0, 90.0), (46_000.0, -5500.0, -100.0), (20_800.0, -20_500.0, 0.0), (23_000.0, -22_500.0, 180.0),
    ], -20.0);
}

/// 基準階の家具と照明。i は下から数えた階の番号で、机と観葉植物の並びを階ごとに変える。e と d は、その階の幅と奥行き（mm）。
fn high_rise_office(k: &mut Kit, i: usize, (e, d): (f64, f64), g: f64, z1: f64) {
    let mut x = 1600.0;
    let mut m = i;
    while x < e - 2500.0 {
        m += 1;
        if m % 4 != 0 {
            for (y, a) in [(2600.0, 0.0), (d - 2600.0, 180.0)] {
                let q = if a == 0.0 { -720.0 } else { 720.0 };
                k.put("事務机 PC付き", x, y, g, a);
                k.put("事務椅子", x, y + q, g, a + 180.0);
            }
        } else {
            k.put("観葉植物", x, 1200.0, g, 0.0);
        }
        x += 1900.0;
    }
    if i % 3 == 1 {
        k.put("会議テーブル", 3600.0, d / 2.0, g, 90.0);
        k.put("ソファ", e - 2600.0, d / 2.0, g, 90.0);
    }
    // 夜に窓の明かりとなる照明
    for x in [4000.0, e / 2.0, e - 4000.0] {
        for y in [3000.0, d - 3000.0] {
            k.put("照明パネル 大", x, y, z1 - 1063.0, 0.0);
        }
    }
    if i % 2 == 0 {
        town::walkers(k, &[(5200.0 + (i * 1700 % 9000) as f64, 4200.0, 80.0)], g);
    }
}

/// 1階のロビー：受付、ソファ、照明、観葉植物、大庇。x3 と y1 は、受付を置く通り芯の位置、z1 は2階の床の高さ（mm）。
fn high_rise_lobby(k: &mut Kit, x3: f64, y1: f64, e: f64, z1: f64) {
    let g = 14.0;
    k.put("受付カウンター", x3, y1 - 2600.0, g, 0.0);
    for x in [x3 - 1000.0, x3 + 1000.0] {
        k.put("人物 女性 白", x, y1 - 1700.0, g, 0.0);
    }
    for (x, y) in [(5000.0, 3500.0), (5000.0, 21_500.0), (e - 5000.0, 3500.0), (e - 5000.0, 21_500.0)] {
        k.flat("ラグ", p(x - 2200.0, y - 1800.0), p(x + 2200.0, y + 1800.0), g + 14.0);
        k.put("ソファ 生成り", x, y + 1200.0, g + 14.0, 0.0);
        k.put("ソファ 生成り", x, y - 1200.0, g + 14.0, 180.0);
        k.put("座卓", x, y, g + 14.0, 0.0);
    }
    for i in 0..8 {
        let x = 3600.0 + i as f64 * 5200.0;
        for y in [2200.0, 7000.0, 18_300.0, 23_000.0] {
            k.put("照明パネル", x, y, z1 - 1063.0, 0.0);
        }
    }
    for x in [1500.0, 14_000.0, 29_000.0, e - 1500.0] {
        k.put("観葉植物", x, 800.0, g, 0.0);
    }
    town::walkers(k, &[(12_000.0, 3000.0, 60.0), (17_500.0, 4200.0, 0.0), (26_000.0, 2600.0, -60.0), (33_000.0, 6000.0, 150.0), (22_500.0, 1800.0, 180.0)], g);
    k.put("大庇", x3, -OUT - 1600.0, 3600.0, 0.0);
}

/// 足元の広場：水盤、並木、ベンチ、草。east は東の端の通り芯の位置（mm）。
fn high_rise_plaza(k: &mut Kit, east: f64) {
    let pool = corners(p(2500.0, -17_500.0), p(15_500.0, -10_000.0));
    k.plate("広場の石", &corners(pool[0] - 500.0, pool[2] + 500.0), std::slice::from_ref(&pool), 330.0);
    k.flat("水面", pool[0], pool[2], 270.0);
    for i in 0..5 {
        for (y, side) in [(-8000.0, 0.0), (-14_000.0, 1.0)] {
            let x = 29_000.0 + i as f64 * 6200.0;
            k.put("株立ちの木", x + side * 2000.0, y, -20.0, i as f64 * 70.0);
            k.put("植栽の鉢", x + side * 2000.0 + 2800.0, y, -20.0, 0.0);
        }
    }
    for i in 0..4 {
        k.put("ベンチ", 4500.0 + i as f64 * 3200.0, -8800.0, -20.0, 0.0);
        k.put("街路樹", -12_000.0, -3000.0 + i as f64 * 8000.0, -20.0, i as f64 * 80.0);
        k.put("街路樹", east + 13_000.0, -3000.0 + i as f64 * 8000.0, -20.0, i as f64 * 50.0);
    }
    for i in 0..9 {
        // 水盤のまわりの草
        k.put(if i % 3 == 1 { "草花" } else { "穂のある草" }, 2200.0 + i as f64 * 1650.0, -19_000.0 - (i as f64 * 1.7).sin() * 300.0, -20.0, i as f64 * 51.0);
    }
    for (x, y) in [(33_500.0, -18_500.0), (40_500.0, -17_000.0), (27_000.0, -19_500.0)] {
        k.put("もみじ", x, y, -20.0, x / 60.0);
    }
}

/// ねじれた高層ビル。躯体とカーテンウォールは frames::twisted が作る。
pub fn spiral(k: &mut Kit, z: &[f64]) {
    let center = DVec2::splat(20_000.0);
    let floors = z.len() - 1;
    // 高さ n 階での輪郭。size は中心から角までの距離。
    let outline = |size: f64, n: f64| -> Vec<DVec2> {
        (0..4).flat_map(|i| {
            let mut q = twisted_side(i, size, n).points();
            q.pop();
            q
        }).collect()
    };
    let shaft: Vec<DVec2> = (0..48).map(|i| center + DVec2::from_angle(i as f64 / 48.0 * std::f64::consts::TAU) * 7130.0).collect();
    for i in 0..floors {
        let (n, z0, z1) = (i as f64, z[i], z[i + 1]);
        k.plate("天井 岩綿板", &outline(19_550.0, n + 0.8), std::slice::from_ref(&shaft), z1 - 800.0);
        k.plate(if i == 0 { "石の床" } else { "タイルカーペット" }, &outline(19_600.0, n), std::slice::from_ref(&shaft), z0 + 14.0);
        for s in 0..4 {
            // 梁と天井裏を隠す帯
            let q = twisted_side(s, 19_700.0, n + 1.0);
            k.shifted("スパンドレル", q.a, q.b, (z1 - 810.0, z1 - 10.0), vec![], 0.0, 0.12, false);
        }
        let g = z0 + 14.0;
        if i == 0 {
            continue;
        }
        for j in 0..8 {
            let q = center + DVec2::from_angle((3.6 * n).to_radians() + (j as f64 + 0.5) / 8.0 * std::f64::consts::TAU) * 11_000.0 * 0.99f64.powf(n);
            k.put("照明パネル 大", q.x, q.y, z1 - 863.0, 0.0);
        }
        // 外周に沿って机と人を置く
        let turn = (3.6 * n).to_radians();
        let shrink = 0.99f64.powf(n);
        for j in 0..16 {
            if (j + i) % 4 == 0 {
                continue;
            }
            let a = turn + (j as f64 + 0.5) / 16.0 * std::f64::consts::TAU;
            // 正方形に近い輪郭なので、向きによって半径を変える
            let c = ((a - turn) * 2.0).sin().abs();
            let r = (11_300.0 + 3400.0 * c) * shrink;
            let q = center + DVec2::from_angle(a) * r;
            let deg = a.to_degrees() - 90.0;
            k.put("事務机 PC付き", q.x, q.y, g, deg + 180.0);
            let s = center + DVec2::from_angle(a) * (r + 750.0);
            k.put("事務椅子", s.x, s.y, g, deg);
        }
    }
    // ---- ロビー ----
    for (n, x, y, a) in [
        ("受付カウンター", 20_000.0, 9600.0, 0.0), ("人物 女性 白", 20_000.0, 10_700.0, 0.0), ("ソファ 生成り", 10_000.0, 14_500.0, 90.0), ("ソファ 生成り", 10_000.0, 25_500.0, 90.0),
        ("ソファ 生成り", 30_000.0, 14_500.0, -90.0), ("ソファ 生成り", 30_000.0, 25_500.0, -90.0), ("座卓", 11_600.0, 14_500.0, 90.0), ("座卓", 28_400.0, 14_500.0, 90.0),
        ("彫刻 大", 13_500.0, 9500.0, 0.0), ("観葉植物", 27_000.0, 9000.0, 0.0), ("観葉植物", 8800.0, 20_000.0, 0.0),
    ] {
        k.put(n, x, y, 14.0, a);
    }
    for i in 0..16 {
        let q = center + DVec2::from_angle(i as f64 / 16.0 * std::f64::consts::TAU) * 10_800.0;
        k.put("照明パネル", q.x, q.y, z[1] - 863.0, 0.0);
    }
    town::walkers(k, &[(17_000.0, 8300.0, 30.0), (24_500.0, 8200.0, -40.0), (31_500.0, 20_000.0, 90.0)], 14.0);
    k.put("大庇", 20_000.0, 5200.0 - 1700.0, 2950.0, 0.0);
    // ---- 頂部：外壁を屋上の上まで延ばす ----
    let top = z[floors];
    let n = floors as f64;
    k.plate("屋上の防水", &outline(19_700.0, n), &[], top + 22.0);
    let cw = k.id("CW1 アルミ");
    for s in 0..4 {
        let q = twisted_side(s, 20_000.0, n);
        let (a, b, t) = (k.b.point(q.a.extend(top)), k.b.point(q.b.extend(top)), k.b.point(q.a.extend(top + 4200.0)));
        k.b.add(cw, Body::Curtain { a, b, top: t, offset: 0.0, bulge: 0.12, u: 1500.0, v: 4200.0 });
    }
    for (n, x, y) in [("キュービクル", 17_000.0, 17_000.0), ("キュービクル", 23_000.0, 17_000.0), ("受水槽", 17_000.0, 23_000.0), ("受水槽", 23_000.0, 23_000.0)] {
        k.put(n, x, y, top + 22.0, 0.0);
    }
    // ---- 広場 ----
    city(k, p(-22_000.0, -26_000.0), p(62_000.0, 62_000.0));
    spiral_plaza(k, center);
    // ---- 構図 ----
    k.shot("水の広場", [7.0, -24.5, 1.75], 72.0, 27.0, |s| (s.month, s.day, s.hour, s.lens, s.clouds) = (10, 18, 15.9, 15.0, 0.5));
    k.shot("日暮れの街", [-104.0, -98.0, 62.0], 44.0, -3.0, |s| (s.month, s.day, s.hour, s.lens, s.clouds, s.exposure, s.glow) = (10, 18, 17.55, 28.0, 0.55, -0.75, 0.45));
    k.shot("足元の夕景", [-9.5, -21.0, 1.6], 50.0, 12.0, |s| (s.month, s.day, s.hour, s.lens, s.clouds) = (10, 18, 16.4, 20.0, 0.45));
    town::walkers(k, &[(19_000.0, -9000.0, 0.0), (21_300.0, -12_500.0, 180.0), (20_300.0, -13_300.0, 175.0), (18_500.0, -18_000.0, 5.0)], 200.0);
    town::walkers(k, &[(8000.0, -2000.0, 70.0), (31_000.0, -3000.0, -60.0), (35_000.0, 1500.0, 30.0), (12_500.0, -23_500.0, 90.0), (28_000.0, -23_000.0, -90.0), (2000.0, 6000.0, 150.0)], -20.0);
}

/// ねじれた高層ビルの足元：円い水盤と芝生、入口へ渡る橋、並木、ベンチ、草。どれも、建物の中心 center からの距離で並べる。
fn spiral_plaza(k: &mut Kit, center: DVec2) {
    let circle = |r: f64| (0..64).map(|i| center + DVec2::from_angle(i as f64 / 64.0 * std::f64::consts::TAU) * r).collect::<Vec<_>>();
    k.plate("芝生", &circle(38_500.0), &[circle(31_500.0)], 60.0);
    k.plate("水面", &circle(30_500.0), &[circle(27_500.0)], 120.0);
    for (o, i) in [(31_000.0, 30_500.0), (27_500.0, 27_000.0)] {
        k.plate("広場の石", &circle(o), &[circle(i)], 180.0);
    }
    // 入口へ渡る橋
    k.flat("御影石の床", p(17_000.0, -20_000.0), p(23_000.0, -6500.0), 200.0);
    for i in 0..22 {
        let a = (i as f64 / 22.0 * 360.0 + 8.0).to_radians();
        let q = center + DVec2::from_angle(a) * 35_000.0;
        if (q.x - 20_000.0).abs() < 4500.0 && q.y < 0.0 {
            continue;
        }
        k.put(if i % 3 == 0 { "大きな木" } else { "街路樹" }, q.x, q.y, 60.0, i as f64 * 47.0);
    }
    for i in 0..10 {
        let q = center + DVec2::from_angle((i as f64 * 36.0 + 18.0).to_radians()) * 24_800.0;
        k.put("ベンチ", q.x, q.y, -20.0, i as f64 * 36.0 + 18.0 - 90.0);
    }
    for i in 0..26 {
        let a = (i as f64 / 26.0 * 360.0 + 3.0).to_radians();
        let q = center + DVec2::from_angle(a) * 32_300.0;
        if (q.x - 20_000.0).abs() > 4200.0 || q.y > 0.0 {
            k.put(if i % 3 == 1 { "草花" } else { "穂のある草" }, q.x, q.y, 60.0, i as f64 * 43.0);
        }
    }
}
