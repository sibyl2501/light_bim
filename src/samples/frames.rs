//! 構造だけの見本4棟と、平屋の住宅の躯体。仕上げと家具は、ほかのファイルで加える。長さは mm。

use crate::build::*;
use crate::doc::*;
use crate::path::Path;
use glam::{DVec2, DVec3};
use std::collections::HashMap;

/// 躯体だけの見本：木造2階建ての軸組
pub fn house(b: &mut Builder, ty: &HashMap<String, Id>, z: &[f64]) {
    let v = |x: f64, y: f64, z: f64| DVec3::new(x, y, z);
    let (xs, ys) = (grid_positions(&b.doc.data, true), grid_positions(&b.doc.data, false));
    let (w, d) = (xs[xs.len() - 1], ys[ys.len() - 1]);
    // 外周と、間仕切りの下に当たる通り。間仕切りは X3 と Y2。
    let lines: Vec<([f64; 2], [f64; 2])> = vec![
        ([0.0, 0.0], [w, 0.0]), ([w, 0.0], [w, d]), ([w, d], [0.0, d]), ([0.0, d], [0.0, 0.0]),
        ([xs[2], 0.0], [xs[2], d]), ([0.0, ys[1]], [w, ys[1]]),
    ];
    let sill = z[1] - 40.0;
    for (p, q) in &lines {
        b.wall(ty["基礎立上り"], v(p[0], p[1], -100.0), (*q).into(), sill - 120.0, vec![]);
        b.member(ty["土台"], v(p[0], p[1], sill), v(q[0], q[1], sill));
    }
    let ring = corners(DVec2::splat(-75.0), DVec2::new(w + 75.0, d + 75.0));
    b.slab(ty["FS べた基礎"], v(0.0, 0.0, -100.0), ring, DVec2::ZERO);
    b.slab(ty["構造用合板 床"], v(0.0, 0.0, z[1] - 16.0), corners(DVec2::ZERO, DVec2::new(w, d)), DVec2::ZERO);

    let corner = |x: f64, y: f64| (x == 0.0 || x == w) && (y == 0.0 || y == d);
    for storey in 0..2 {
        let (z0, z1) = ([sill, z[2]][storey], z[storey + 2]);
        let mut done: Vec<DVec2> = vec![];
        for (n, (p, q)) in lines.iter().enumerate() {
            let (p, q) = (DVec2::from(*p), DVec2::from(*q));
            let len = p.distance(q);
            let mut stops: Vec<f64> = (0..).map(|i| i as f64 * 1820.0).take_while(|t| *t < len - 400.0).collect();
            // 通り芯との交点にも柱を立てる
            stops.extend(xs.iter().chain(&ys).map(|g| g - if (q - p).x != 0.0 { p.x } else { p.y }).map(f64::abs));
            stops.retain(|t| *t <= len + 0.5);
            stops.push(len);
            stops.sort_by(f64::total_cmp);
            stops.dedup_by(|a, b| (*a - *b).abs() < 500.0);
            for t in &stops {
                let c = p.lerp(q, t / len);
                let c = DVec2::new(c.x.round(), c.y.round());
                if done.iter().any(|o| o.distance(c) < 300.0) {
                    continue;
                }
                done.push(c);
                if !corner(c.x, c.y) {
                    b.member(ty["管柱"], c.extend(z0), c.extend(z1));
                } else if storey == 0 {
                    b.member(ty["通し柱"], c.extend(z0), c.extend(z[3]));
                }
            }
            b.member(ty["胴差・桁"], p.extend(z1), q.extend(z1));
            for (k, s) in stops.windows(2).enumerate() {
                let (a, c) = (p.lerp(q, s[0] / len), p.lerp(q, s[1] / len));
                b.spread(ty["間柱"], [a.extend(z0), c.extend(z0)], [a.extend(z1), c.extend(z1)], 455.0, false);
                // 外周の角に近い区画に筋かいを入れる
                if n < 4 && (k == 0 || k + 2 == stops.len()) {
                    let (l, r) = if k == 0 { (a, c) } else { (c, a) };
                    b.member(ty["筋かい"], l.extend(z0 + 60.0), r.extend(z1 - 300.0));
                }
            }
        }
        if storey == 0 {
            let mut x = 1820.0;
            while x < w - 100.0 {
                if (x - xs[2]).abs() > 300.0 {
                    b.member(ty["床梁"], v(x, 0.0, z1), v(x, ys[1], z1));
                    b.member(ty["床梁"], v(x, ys[1], z1), v(x, d, z1));
                }
                x += 1820.0;
            }
            b.slab(ty["構造用合板 床"], v(0.0, 0.0, z1 + 24.0), corners(DVec2::ZERO, DVec2::new(w, d)), DVec2::ZERO);
        }
    }
    let mut x = 1820.0;
    while x < w - 100.0 {
        if (x - xs[2]).abs() > 300.0 {
            b.member(ty["床梁"], v(x, 0.0, z[3]), v(x, d, z[3]));
        }
        x += 1820.0;
    }
    let roof = default_roof(ty);
    let from = b.items.len();
    b.roof(&roof, DVec2::ZERO, DVec2::new(w, d), z[3]);
    b.keep_roof(from, &roof, &corners(DVec2::ZERO, DVec2::new(w, d)), z[3]);
}

/// 躯体だけの見本：RC造。通り芯に柱、梁、床を並べる。
pub fn concrete(b: &mut Builder, ty: &HashMap<String, Id>, z: &[f64]) {
    let v = |x: f64, y: f64, z: f64| DVec3::new(x, y, z);
    let (xs, ys) = (grid_positions(&b.doc.data, true), grid_positions(&b.doc.data, false));
    for x in &xs {
        for y in &ys {
            b.member(ty["F1 独立基礎"], v(*x, *y, -2000.0), v(*x, *y, -1200.0));
            b.member(ty["C1"], v(*x, *y, -1200.0), v(*x, *y, 0.0));
        }
    }
    b.beams_on_grid(ty["FG1 基礎梁"], 0.0);
    for (i, w) in z.windows(2).enumerate() {
        b.columns_on_grid(ty[if i < 3 { "C1" } else { "C2" }], w[0], w[1]);
        b.beams_on_grid(ty[if i < 3 { "G1" } else { "G2" }], w[1]);
        for (k, x) in xs.windows(2).enumerate() {
            for (j, y) in ys.windows(2).enumerate() {
                let mid = (x[0] + x[1]) / 2.0;
                b.member(ty["B1"], v(mid, y[0], w[1]), v(mid, y[1], w[1]));
                // 階段室の床は抜く
                if (k, j) != (0, 1) || i + 2 == z.len() {
                    b.slab(ty["S18"], v(x[0], y[0], w[1]), corners(DVec2::new(x[0], y[0]), DVec2::new(x[1], y[1])), DVec2::ZERO);
                }
            }
        }
        b.slab(ty["S18"], v(0.0, 0.0, w[0]), corners(DVec2::new(xs[0], ys[1]), DVec2::new(1500.0, ys[2])), DVec2::ZERO);
        // 両妻面と階段室まわりの耐震壁
        let door = vec![Opening { at: 1200.0, sill: 0.0, w: 1000.0, h: 2100.0, fill: Fill::Door, flip: 0 }];
        b.wall(ty["EW25"], v(xs[0], ys[1], w[0]), DVec2::new(xs[0], ys[2]), w[1], vec![]);
        b.wall(ty["EW25"], v(xs[4], ys[0], w[0]), DVec2::new(xs[4], ys[1]), w[1], vec![Opening { at: 2500.0, sill: 900.0, w: 2400.0, h: 1200.0, fill: Fill::Window, flip: 0 }]);
        b.wall(ty["W18"], v(xs[1], ys[1], w[0]), DVec2::new(xs[1], ys[2]), w[1], door);
        if i + 2 < z.len() {
            let (from, to) = (b.point(v(1500.0, ys[2] - 1600.0, w[0])), b.point(v(5900.0, ys[2] - 1600.0, w[1])));
            b.add(ty["ST15"], Body::Stair { a: from, b: to, width: 1500.0, steps: 0 });
        }
    }
}

/// 躯体だけの見本：高層ビル。上の階ほど段状に細くなる。
pub fn tower(b: &mut Builder, ty: &HashMap<String, Id>, z: &[f64]) {
    let v = |x: f64, y: f64, z: f64| DVec3::new(x, y, z);
    let (xs, ys) = (grid_positions(&b.doc.data, true), grid_positions(&b.doc.data, false));
    let (nx, ny) = (xs.len(), ys.len());
    for x in &xs {
        for y in &ys {
            b.member(ty["F1 独立基礎"], v(*x, *y, -2400.0), v(*x, *y, -1200.0));
            b.member(ty["SC1"], v(*x, *y, -1200.0), v(*x, *y, 0.0));
        }
    }
    b.beams_on_grid(ty["FG1 基礎梁"], 0.0);
    b.slabs_on_grid(ty["DS 合成スラブ"], 0.0);
    for (i, w) in z.windows(2).enumerate() {
        // 上層は両端を1スパンずつ段々に縮める
        let cut = if i >= 21 { 2 } else if i >= 15 { 1 } else { 0 };
        let above = if i + 1 >= 21 { 2 } else if i + 1 >= 15 { 1 } else { 0 };
        let used = &xs[..nx - cut];
        let column = ty[if i < 12 { "SC1" } else { "SC2" }];
        let girder = ty[if i < 12 { "SG1" } else { "SG2" }];
        for x in used {
            for y in &ys {
                b.member(column, v(*x, *y, w[0]), v(*x, *y, w[1]));
            }
            for y in ys.windows(2) {
                b.member(girder, v(*x, y[0], w[1]), v(*x, y[1], w[1]));
            }
        }
        for (k, x) in used.windows(2).enumerate() {
            for y in &ys {
                b.member(girder, v(x[0], *y, w[1]), v(x[1], *y, w[1]));
            }
            let core = (2..4).contains(&k);
            for (j, y) in ys.windows(2).enumerate() {
                for t in [1.0, 2.0] {
                    let gx = x[0] + (x[1] - x[0]) * t / 3.0;
                    b.member(ty["SB1"], v(gx, y[0], w[1]), v(gx, y[1], w[1]));
                }
                let (p, q) = (DVec2::new(x[0], y[0]), DVec2::new(x[1], y[1]));
                // コアの片側はエレベーターの吹き抜け
                if !(core && j == 1 && k == 2) || i + 2 == z.len() {
                    b.slab(ty["DS 合成スラブ"], p.extend(w[1]), corners(p, q), DVec2::ZERO);
                }
            }
        }
        // コアの壁
        let door = || vec![Opening { at: 2800.0, sill: 0.0, w: 1100.0, h: 2200.0, fill: Fill::Door, flip: 0 }];
        for (p, q, o) in [
            ([xs[2], ys[1]], [xs[3], ys[1]], door()), ([xs[3], ys[1]], [xs[4], ys[1]], door()),
            ([xs[2], ys[2]], [xs[3], ys[2]], door()), ([xs[3], ys[2]], [xs[4], ys[2]], door()),
            ([xs[2], ys[1]], [xs[2], ys[2]], vec![]), ([xs[4], ys[1]], [xs[4], ys[2]], vec![]),
        ] {
            b.wall(ty["EW25"], v(p[0], p[1], w[0]), q.into(), w[1], o);
        }
        // 階段：コアの右半分
        let (y0, y1) = (ys[1] + 1000.0, ys[2] - 1000.0);
        let x = if i % 2 == 0 { xs[3] + 1500.0 } else { xs[3] + 3200.0 };
        let (from, to) = if i % 2 == 0 { (y0, y1) } else { (y1, y0) };
        let (from, to) = (b.point(v(x, from, w[0])), b.point(v(x, to, w[1])));
        b.add(ty["ST15"], Body::Stair { a: from, b: to, width: 1400.0, steps: 0 });
        // 妻面は2層ごとに向きを変えるブレース
        for x in [xs[0], used[used.len() - 1]] {
            let (l, r) = (ys[1], ys[2]);
            let (p, q) = if i % 2 == 0 { (l, r) } else { (r, l) };
            b.member(ty["SV1"], v(x, p, w[0]), v(x, q, w[1]));
        }
        // セットバックした階の外周に、斜めの柱を立てて上の層を支える
        if above > cut {
            let edge = xs[nx - 1 - cut];
            for y in &ys[..ny] {
                b.member(ty["SV2 鋼管"], v(edge, *y, w[0]), v(xs[nx - 1 - above], *y, w[1]));
            }
        }
    }
}

/// 躯体だけの見本：1階ごとに回転しながら絞られる高層ビル
pub fn twisted(b: &mut Builder, ty: &HashMap<String, Id>, z: &[f64]) {
    let center = DVec2::splat(20_000.0);
    let twist = Twist { angle: 3.6, scale: 0.99, center };
    let round = |p: DVec2| (p * 1000.0).round() / 1000.0;
    // 角の位置。size は中心から角までの距離。
    let corner = |i: usize, size: f64, k: f64| round(twist.at(center + DVec2::from_angle((45.0 + 90.0 * i as f64).to_radians()) * size, k));
    let bulge = 0.12;
    let side = |i: usize, size: f64, k: f64| Path::new(corner(i, size, k), corner((i + 1) % 4, size, k), bulge);
    let third = (Path::new(DVec2::ZERO, DVec2::X, bulge).theta / 12.0).tan();
    let (edge, inner, core) = (20_000.0, 18_400.0, 7000.0);
    let floor = |k: f64| (0..4).flat_map(|i| {
        let mut p = side(i, edge, k).points();
        p.pop();
        p
    }).map(round).collect::<Vec<_>>();
    // 柱は、各辺を3等分した点に立てる
    let column = |i: usize, k: f64| {
        let s = side(i / 3, inner, k);
        round(s.point(s.len() * (i % 3) as f64 / 3.0))
    };
    let shaft: Vec<[f64; 2]> = (0..48).map(|i| round(center + DVec2::from_angle(i as f64 / 48.0 * std::f64::consts::TAU) * (core - 200.0)).into()).collect();
    b.slab(ty["FS べた基礎"], center.extend(0.0), floor(0.0), DVec2::ZERO);
    for (n, w) in z.windows(2).enumerate() {
        let (k0, k1) = (n as f64, n as f64 + 1.0);
        for i in 0..12 {
            b.member(ty["C3 円柱"], column(i, k0).extend(w[0]), column(i, k1).extend(w[1]));
            let (p, q) = (column(i, k1), column((i + 1) % 12, k1));
            let (pa, pb) = (b.point(p.extend(w[1])), b.point(q.extend(w[1])));
            b.add(ty["SG2"], Body::Member { a: pa, b: pb, roll: 0.0, align: Align::Top, bulge: third, arch: 0.0 });
            let from = round(center + (p - center).normalize() * core);
            b.member(ty["SB1"], from.extend(w[1]), p.extend(w[1]));
        }
        let slab = b.slab(ty["DS 合成スラブ"], center.extend(w[1]), floor(k1), DVec2::ZERO);
        if n + 2 < z.len() {
            if let Some((_, Some(Item::Element(Element { body: Body::Slab { holes, .. }, .. })))) = b.items.iter_mut().find(|i| i.0 == slab) {
                holes.push(shaft.clone());
            }
        }
        for i in 0..4 {
            let s = side(i, edge, k0);
            let (a, c, top) = (b.point(s.a.extend(w[0])), b.point(s.b.extend(w[0])), b.point(s.a.extend(w[1])));
            b.add(ty["CW1 アルミ"], Body::Curtain { a, b: c, top, offset: 0.0, bulge, u: 1500.0, v: 1350.0 });
        }
        for sign in [1.0, -1.0] {
            let p = DVec2::new(core * sign, 0.0);
            let door = vec![Opening { at: core * std::f64::consts::FRAC_PI_2 - 600.0, sill: 0.0, w: 1200.0, h: 2200.0, fill: Fill::Door, flip: 0 }];
            let id = b.wall(ty["EW25"], (center - p).extend(w[0]), center + p, w[1], door);
            if let Some((_, Some(Item::Element(Element { body: Body::Wall { bulge, .. }, .. })))) = b.items.iter_mut().find(|i| i.0 == id) {
                *bulge = 1.0;
            }
        }
        let run = if n % 2 == 0 { 2800.0 } else { -2800.0 };
        let y = if n % 2 == 0 { 900.0 } else { -900.0 };
        let (a, c) = (b.point((center + DVec2::new(-run, y)).extend(w[0])), b.point((center + DVec2::new(run, y)).extend(w[1])));
        b.add(ty["ST15"], Body::Stair { a, b: c, width: 1500.0, steps: 0 });
    }
}

/// 仕上げと家具のある平屋。南側（y の小さい側）に庭を置く。
pub fn home(b: &mut Builder, ty: &HashMap<String, Id>, z: &[f64]) {
    let v = |x: f64, y: f64, z: f64| DVec3::new(x, y, z);
    let (xs, ys) = (grid_positions(&b.doc.data, true), grid_positions(&b.doc.data, false));
    let (w, d) = (xs[3], ys[3]);
    let (floor, eave) = (z[1], z[2]);
    let hall = ys[1];
    let ring = |g: f64| corners(DVec2::splat(-g), DVec2::new(w + g, d + g));
    b.slab(ty["FS べた基礎"], v(0.0, 0.0, floor - 15.0), ring(90.0), DVec2::ZERO);
    b.slab(ty["芝生"], v(0.0, 0.0, 0.0), corners(DVec2::new(-9000.0, -11_000.0), DVec2::new(w + 9000.0, d + 6000.0)), DVec2::ZERO);
    // 地面から土台までの基礎
    let edge = ring(0.0);
    for i in 0..4 {
        let (p, q) = (edge[i], edge[(i + 1) % 4]);
        b.wall(ty["基礎立上り"], v(p.x, p.y, -100.0), q, floor - 215.0, vec![]);
    }
    let (door, slide, glass, fixed, open) = (Fill::Door, Fill::SlideDoor, Fill::Sliding, Fill::Window, Fill::Casement);
    let hole = |at: f64, sill: f64, w: f64, h: f64, fill: Fill, flip: u8| Opening { at, sill, w, h, fill, flip };
    let (outer, inner) = ("外壁 白い塗り壁 150", "間仕切り 壁紙仕上げ");
    let mut wall = |t: &str, p: [f64; 2], q: [f64; 2], o: Vec<Opening>| {
        b.wall(ty[t], v(p[0], p[1], floor), q.into(), eave, o);
    };
    // 外壁（反時計回り。左が室内）
    wall(outer, [0.0, 0.0], [w, 0.0], vec![
        hole(600.0, 0.0, 2600.0, 2100.0, glass, 0), hole(4200.0, 0.0, 1750.0, 2100.0, glass, 0), hole(7000.0, 0.0, 2550.0, 2100.0, glass, 0),
    ]);
    wall(outer, [w, 0.0], [w, d], vec![hole(1300.0, 900.0, 1200.0, 1100.0, open, 0), hole(5300.0, 1300.0, 700.0, 700.0, open, 0)]);
    wall(outer, [w, d], [0.0, d], vec![
        hole(1300.0, 1300.0, 700.0, 700.0, open, 0), hole(4600.0, 0.0, 950.0, 2200.0, door, 2), hole(5650.0, 300.0, 350.0, 1900.0, fixed, 0),
        hole(7600.0, 1100.0, 1650.0, 900.0, glass, 0),
    ]);
    wall(outer, [0.0, d], [0.0, 0.0], vec![hole(900.0, 1100.0, 1200.0, 900.0, open, 0), hole(5000.0, 700.0, 1400.0, 1300.0, glass, 0)]);
    // 間仕切り：西側は居間と台所の一室。中央の北が玄関、東の北が水まわり、東の南が寝室。
    wall(inner, [xs[1], hall], [xs[1], d], vec![hole(700.0, 0.0, 800.0, 2000.0, slide, 0)]);
    wall(inner, [xs[2], 0.0], [xs[2], d], vec![hole(2650.0, 0.0, 800.0, 2000.0, slide, 0), hole(4000.0, 0.0, 750.0, 2000.0, slide, 1)]);
    wall(inner, [xs[1], hall], [xs[2], hall], vec![hole(300.0, 0.0, 800.0, 2000.0, door, 0)]);
    wall(inner, [xs[2], hall], [w, hall], vec![]);
    wall(inner, [xs[2] + 1820.0, hall], [xs[2] + 1820.0, d], vec![hole(500.0, 0.0, 700.0, 2000.0, slide, 0)]);
    let room = |x0: f64, y0: f64, x1: f64, y1: f64| corners(DVec2::new(x0, y0), DVec2::new(x1, y1));
    b.slab(ty["フロア オーク"], v(0.0, 0.0, floor), room(0.0, 0.0, w, d), DVec2::ZERO);
    b.slab(ty["天井"], v(0.0, 0.0, floor + 2412.0), room(0.0, 0.0, w, d), DVec2::ZERO);
    let deck = room(300.0, -1900.0, xs[2] - 200.0, -100.0);
    b.slab(ty["ウッドデッキ"], v(0.0, 0.0, floor - 40.0), deck, DVec2::ZERO);
    crate::trim::deck(b, ty, DVec2::new(300.0, -1900.0), DVec2::new(xs[2] - 200.0, -100.0), floor - 80.0, 0.0);
    b.slab(ty["広場の石"], v(0.0, 0.0, 20.0), room(xs[1] + 200.0, d + 100.0, xs[2] - 200.0, d + 6000.0), DVec2::ZERO);
    b.slab(ty["広場の石"], v(0.0, 0.0, floor - 170.0), room(xs[1] + 300.0, d + 90.0, xs[2] - 300.0, d + 1400.0), DVec2::ZERO);
    b.slab(ty["広場の石"], v(0.0, 0.0, 180.0), room(xs[1] + 300.0, d + 1400.0, xs[2] - 300.0, d + 1700.0), DVec2::ZERO);
    let mut roof = default_roof(ty);
    (roof.pitch, roof.eaves, roof.board) = (3.0, 750.0, ty["金属屋根"]);
    for (p, q) in [([0.0, 0.0], [w, 0.0]), ([w, 0.0], [w, d]), ([w, d], [0.0, d]), ([0.0, d], [0.0, 0.0])] {
        b.member(ty["胴差・桁"], v(p[0], p[1], eave), v(q[0], q[1], eave));
    }
    let mut x = 1820.0;
    while x < w - 100.0 {
        b.member(ty["床梁"], v(x, 0.0, eave), v(x, d, eave));
        x += 1820.0;
    }
    let from = b.items.len();
    let _ = b.hip_roof(&roof, &ring(0.0), eave);
    b.keep_roof(from, &roof, &ring(0.0), eave);

    furnish_home(b, ty, &xs, (d, hall), floor);
    let level = b.doc.data.sorted_levels()[1].0;
    let split = xs[2] + 1820.0;
    let lroom = vec![[0.0, 0.0], [xs[2], 0.0], [xs[2], hall], [xs[1], hall], [xs[1], d], [0.0, d]];
    for (name, outline) in [
        ("居間・食堂・台所", lroom),
        ("玄関", room(xs[1], hall, xs[2], d).into_iter().map(Into::into).collect()),
        ("寝室", room(xs[2], 0.0, w, hall).into_iter().map(Into::into).collect()),
        ("洗面脱衣", room(xs[2], hall, split, d).into_iter().map(Into::into).collect()),
        ("便所・浴室", room(split, hall, w, d).into_iter().map(Into::into).collect()),
    ] {
        let id = b.doc.new_id();
        b.items.push((id, Some(Item::Room({
            let mut r = Room { level, name: name.into(), outline, ..Room::default() };
            r.seed = Some(r.center().into());
            r
        }))));
    }
}

/// 平屋の家具、設備、照明と、庭の木と車。hall は、南の部屋と北の水まわりを分ける通り芯の位置、floor は床の高さ（mm）。
fn furnish_home(b: &mut Builder, ty: &HashMap<String, Id>, xs: &[f64], (d, hall): (f64, f64), floor: f64) {
    let v = |x: f64, y: f64, z: f64| DVec3::new(x, y, z);
    let w = xs[3];
    let mut put = |t: &str, x: f64, y: f64, lift: f64, angle: f64| {
        b.object(ty[t], v(x, y, lift), angle);
    };
    // 居間・食堂・台所
    put("システムキッチン", 1500.0, d - 75.0 - 325.0, floor, 0.0);
    put("冷蔵庫", 3140.0, d - 75.0 - 350.0, floor, 0.0);
    put("テーブル", 1900.0, 4350.0, floor, 0.0);
    for (x, y, a) in [(1500.0, 3780.0, 180.0), (2300.0, 3780.0, 180.0), (1500.0, 4920.0, 0.0), (2300.0, 4920.0, 0.0)] {
        put("椅子 生成り", x, y, floor, a);
    }
    put("ソファ 生成り", 560.0, 1500.0, floor, 90.0);
    put("観葉植物", 500.0, 2950.0, floor, 0.0);
    put("テレビ台", xs[1] + 2200.0, 1500.0, floor, -90.0);
    put("本棚", xs[1] + 1900.0, hall - 210.0, floor, 0.0);
    put("ペンダントライト", 1900.0, 4350.0, floor + 1500.0, 0.0);
    put("シーリングライト", 2900.0, 1700.0, floor + 2290.0, 0.0);
    put("エアコン", 78.0 + 125.0, 3000.0, floor + 2050.0, 90.0);
    // 玄関と廊下
    put("ダウンライト", (xs[1] + xs[2]) / 2.0, d - 1300.0, floor + 2360.0, 0.0);
    // 寝室
    put("ベッド 青灰", w - 1300.0, 1200.0, floor, -90.0);
    put("机", xs[2] + 900.0, hall - 410.0, floor, 0.0);
    put("事務椅子", xs[2] + 900.0, hall - 1050.0, floor, 180.0);
    put("収納", w - 1000.0, hall - 360.0, floor, 0.0);
    put("シーリングライト", xs[2] + 1820.0, 1700.0, floor + 2290.0, 0.0);
    // 水まわり
    put("洗面化粧台", xs[2] + 1000.0, d - 75.0 - 275.0, floor, 0.0);
    put("洗濯機", xs[2] + 380.0, hall + 370.0, floor, 180.0);
    put("洋式便器", w - 1500.0 + 850.0, hall + 410.0, floor, 180.0);
    put("浴槽", w - 75.0 - 850.0, d - 75.0 - 400.0, floor, 0.0);
    put("ダウンライト", xs[2] + 900.0, hall + 1800.0, floor + 2360.0, 0.0);
    // 庭
    for (t, x, y, a) in [
        ("もみじ", -2300.0, -4300.0, 20.0), ("広葉樹", w + 4600.0, -5400.0, 140.0), ("松", -4600.0, 5200.0, 0.0),
        ("乗用車 白", w + 2600.0, d + 1600.0, 180.0),
    ] {
        put(t, x, y, 0.0, a);
    }
}
