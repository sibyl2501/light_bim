//! 木造の住宅：家具と庭のある平屋の仕上げと、2階建て。

use super::{Kit, hole, p};
use crate::build::{RoofKind, StairShape, Stairs, corners, default_roof};
use crate::doc::*;
use glam::{DVec2, DVec3};

/// 平屋（frames::home）に、小物と庭を加える
pub fn finish_home(k: &mut Kit, z: &[f64]) {
    let f = z[1];
    let (w, d) = (10_010.0, 7280.0);
    // 室内の小物
    k.put("食卓の上の物", 1900.0, 4350.0, f + 720.0, 0.0);
    k.flat("ラグ", p(1150.0, 500.0), p(3700.0, 2500.0), f + 14.0);
    k.put("座卓", 1950.0, 1500.0, f + 14.0, 90.0);
    k.put("絵画", 5000.0, 3565.0, f + 1100.0, 0.0);
    k.put("絵画 小", 85.0 + 20.0, 6250.0, f + 1350.0, 90.0);
    k.put("絵画 縦", 9900.0, 2600.0 + 1700.0, f + 1000.0, -90.0);
    for x in [1900.0, 8275.0] {
        k.put("カーテン 白 2.7m", x, 150.0, f + 20.0, 180.0);
    }
    k.put("カーテン 白 1.8m", 5075.0, 150.0, f + 20.0, 180.0);
    k.flat("土間タイル", p(3700.0, 6100.0), p(6310.0, 7200.0), f + 4.0);
    k.flat("白いタイル", p(6430.0, 4610.0), p(9930.0, 7200.0), f + 4.0);
    // 庭：建物の周りの砂利、石を組んだ池のない枯れた流れ、草の植え込み、焚き火の広場
    k.plate("砂利 白", &corners(p(-900.0, -2500.0), p(w + 900.0, d + 900.0)), &[corners(p(-90.0, -90.0), p(w + 90.0, d + 90.0))], 25.0);
    for i in 0..7 {
        let t = i as f64;
        k.put("飛石", 5200.0 + (t * 1.1).sin() * 320.0 - t * 330.0, -2850.0 - t * 640.0, 0.0, t * 37.0);
    }
    // 焚き火を囲む椅子
    let (cx, cy) = (2300.0, -8000.0);
    let round: Vec<DVec2> = (0..40).map(|i| p(cx, cy) + DVec2::from_angle(i as f64 / 40.0 * std::f64::consts::TAU) * 2300.0).collect();
    k.plate("砂利 白", &round, &[], 25.0);
    k.put("焚き火台", cx, cy, 25.0, 0.0);
    for (a, n) in [(20.0f64, "ラウンジチェア 茶革"), (95.0, "ラウンジチェア 茶革"), (170.0, "ラウンジチェア 茶革")] {
        let q = p(cx, cy) + DVec2::from_angle(a.to_radians()) * 1600.0;
        k.put(n, q.x, q.y, 25.0, a - 90.0);
    }
    for (n, x, y, a) in [
        ("景石 大", -3300.0, -2600.0, 20.0), ("景石", -1900.0, -2300.0, 80.0), ("景石", -4300.0, -3700.0, 200.0), ("景石", 8300.0, -4300.0, 130.0), ("景石 大", 9700.0, -4900.0, 10.0),
        ("株立ちの木", 8900.0, -6300.0, 0.0), ("株立ちの木", -1900.0, 2900.0, 70.0), ("大きな木", -6900.0, -8900.0, 30.0), ("大きな木", 15_000.0, 13_500.0, 80.0), ("大きな木", -8000.0, 14_000.0, 150.0),
        ("低木", 7300.0, -4600.0, 0.0), ("低木", -1300.0, -1300.0, 0.0), ("低木", w + 1500.0, 400.0, 40.0), ("低木", 7600.0, d + 1500.0, 20.0),
        ("行灯", 5900.0, -3300.0, 0.0), ("行灯", 4100.0, -5300.0, 0.0), ("行灯", 3200.0, d + 2300.0, 0.0), ("行灯", 3200.0, d + 4600.0, 0.0),
        ("室外機", w + 420.0, 5000.0, 90.0), ("郵便受け", 6900.0, d + 5200.0, 180.0), ("自転車", 8600.0, d + 1500.0, 20.0), ("人物 女性 白", 3400.0, -6100.0, 190.0),
    ] {
        k.put(n, x, y, 0.0, a);
    }
    for i in 0..15 {
        let t = i as f64;
        let (x, y) = if i < 8 { (-4600.0 + t * 520.0 + (t * 2.1).sin() * 300.0, -4900.0 - (t * 1.7).cos() * 500.0) } else { (6900.0 + (t - 8.0) * 620.0, -5400.0 - (t * 1.3).sin() * 500.0) };
        k.put(if i % 3 == 1 { "草花" } else { "穂のある草" }, x, y, 0.0, t * 53.0);
    }
    for i in 0..9 {
        k.put("生垣", -8600.0, -9600.0 + i as f64 * 1950.0, 0.0, 90.0);
        k.put("生垣", w + 8500.0, -9600.0 + i as f64 * 1950.0, 0.0, 90.0);
    }
    for i in 0..14 {
        k.put("生垣 低い", -7600.0 + i as f64 * 1950.0, -10_600.0, 0.0, 0.0);
    }
    // 室内の明かり
    k.put("フロアランプ", 560.0, 380.0, f, 0.0);
    k.put("花瓶と枝", 3900.0, 480.0, f, 0.0);
    // ---- 構図 ----
    k.shot("庭の夕景", [-3.4, -8.6, 1.45], 52.0, 4.0, |s| (s.month, s.day, s.hour, s.lens, s.clouds) = (11, 8, 15.9, 24.0, 0.5));
    k.shot("日暮れと焚き火", [6.6, -11.2, 1.35], 112.0, 5.0, |s| (s.month, s.day, s.hour, s.lens, s.clouds, s.exposure, s.glow) = (11, 8, 16.95, 26.0, 0.55, -0.75, 0.4));
    k.shot("朝の居間", [5.35, 2.75, 1.75], 192.0, -4.0, |s| (s.month, s.day, s.hour, s.lens) = (11, 8, 9.2, 19.0));
    k.flat("ブロック舗装", p(w - 900.0, d + 1000.0), p(w + 6500.0, d + 6000.0), 22.0);
}

/// 軸組の1本の線。holes は (始まり, 終わり, 下端の高さ, 上端の高さ)。
struct Line {
    p: DVec2,
    q: DVec2,
    holes: Vec<(f64, f64, f64, f64)>,
}

impl Kit<'_, '_> {
    /// 1階分の軸組：柱、間柱、窓台とまぐさ、筋かい、上の梁。done は、ほかの階から通っている柱の位置。
    fn frame(&mut self, lines: &[Line], (z0, z1): (f64, f64), done: &mut Vec<DVec2>, outer: usize) {
        for (n, l) in lines.iter().enumerate() {
            let len = l.p.distance(l.q);
            let d = (l.q - l.p) / len;
            let inside = |s: f64| l.holes.iter().any(|h| s > h.0 + 20.0 && s < h.1 - 20.0);
            let mut stops: Vec<f64> = (0..).map(|i| i as f64 * 1820.0).take_while(|s| *s < len - 500.0).chain([len]).collect();
            // ほかの線が突き当たる所と、開口の両脇にも柱を立てる
            for o in lines {
                for e in [o.p, o.q] {
                    let s = (e - l.p).dot(d);
                    if (e - l.p).perp_dot(d).abs() < 1.0 && s > -1.0 && s < len + 1.0 {
                        stops.push(s);
                    }
                }
            }
            stops.extend(l.holes.iter().flat_map(|h| [h.0 - 55.0, h.1 + 55.0]).filter(|s| *s > 300.0 && *s < len - 300.0));
            stops.retain(|s| !inside(*s) || *s < 1.0 || *s > len - 1.0);
            stops.sort_by(f64::total_cmp);
            stops.dedup_by(|a, b| (*a - *b).abs() < 240.0);
            for s in &stops {
                let c = (l.p + d * *s).round();
                if !done.iter().any(|o| o.distance(c) < 200.0) {
                    done.push(c);
                    self.bar("管柱", c.extend(z0), c.extend(z1));
                }
            }
            self.bar("胴差・桁", l.p.extend(z1), l.q.extend(z1));
            for (i, w) in stops.windows(2).enumerate() {
                let m = ((w[1] - w[0]) / 455.0).round().max(1.0) as i32;
                for j in 1..m {
                    let s = w[0] + (w[1] - w[0]) * j as f64 / m as f64;
                    let c = l.p + d * s;
                    match l.holes.iter().find(|h| s > h.0 - 60.0 && s < h.1 + 60.0) {
                        None => self.bar("間柱", c.extend(z0), c.extend(z1)),
                        Some(h) => {
                            // 開口の上と下だけに入れる
                            if h.2 - 105.0 - z0 > 250.0 {
                                self.bar("間柱", c.extend(z0), c.extend(h.2 - 105.0));
                            }
                            if z1 - 240.0 - h.3 - 105.0 > 200.0 {
                                self.bar("間柱", c.extend(h.3 + 105.0), c.extend(z1));
                            }
                        }
                    }
                }
                let clear = !l.holes.iter().any(|h| h.0 < w[1] && h.1 > w[0]);
                if n < outer && clear && (i == 0 || i + 2 == stops.len()) && w[1] - w[0] > 700.0 {
                    let (a, b) = (l.p + d * w[0], l.p + d * w[1]);
                    let (a, b) = if i == 0 { (a, b) } else { (b, a) };
                    self.bar("筋かい", a.extend(z0 + 60.0), b.extend(z1 - 300.0));
                }
            }
            for h in &l.holes {
                let at = |s: f64, z: f64| (l.p + d * s).extend(z);
                if h.2 - z0 > 300.0 {
                    self.bar("窓台・まぐさ", at(h.0, h.2 - 53.0), at(h.1, h.2 - 53.0));
                }
                self.bar("窓台・まぐさ", at(h.0, h.3 + 53.0), at(h.1, h.3 + 53.0));
            }
        }
    }
}

/// 間仕切り：始点、終点、開口
type Partition = (DVec2, DVec2, Vec<Opening>);

/// 木造2階建て。南（y の小さい側）に庭、北に玄関と道路。
pub fn villa(k: &mut Kit, z: &[f64]) {
    let (w, d) = (10_010.0, 7280.0);
    let (f1, f2, eave) = (z[1], z[2], z[3]);
    let ring = corners(DVec2::ZERO, p(w, d));
    let (black, frost) = ((0, 0), (0, 1));
    let base = f1 - 160.0;

    // ---- 開口（壁の下端からの高さ）。1階の床は下端から160mm、2階は40mm上 ----
    use Fill::{Awning, Door, GlassDoor, Open, SlideDoor, Sliding, Window};
    let first = vec![
        vec![hole(900.0, 160.0, 2600.0, 2200.0, Sliding, black), hole(4200.0, 160.0, 2600.0, 2200.0, Sliding, black), hole(7900.0, 160.0, 1700.0, 2000.0, Sliding, black)],
        vec![hole(1500.0, 1060.0, 1650.0, 1100.0, Sliding, black), hole(5500.0, 1660.0, 700.0, 500.0, Awning, black)],
        vec![
            Opening { flip: 2 | set_fitting_look(0, 0, 0), ..hole(3500.0, 160.0, 950.0, 2300.0, Door, black) }, hole(4600.0, 260.0, 320.0, 2000.0, Window, frost),
            hole(5950.0, 1700.0, 800.0, 900.0, Window, black), hole(7700.0, 1560.0, 700.0, 500.0, Awning, frost), hole(8900.0, 1360.0, 700.0, 700.0, Awning, frost),
        ],
        vec![hole(700.0, 1360.0, 600.0, 800.0, Awning, frost), hole(3300.0, 1160.0, 1200.0, 800.0, Sliding, black), hole(5500.0, 1060.0, 1000.0, 1100.0, Sliding, black)],
    ];
    let second = vec![
        vec![hole(1000.0, 40.0, 2600.0, 2100.0, Sliding, black), hole(5000.0, 40.0, 1700.0, 2100.0, Sliding, black), hole(7750.0, 40.0, 1700.0, 2100.0, Sliding, black)],
        vec![hole(1300.0, 940.0, 1200.0, 1100.0, Sliding, black), hole(5400.0, 940.0, 900.0, 1000.0, Awning, black)],
        vec![hole(900.0, 940.0, 900.0, 1000.0, Awning, black), hole(3700.0, 940.0, 1200.0, 900.0, Sliding, black), hole(5950.0, 1000.0, 800.0, 900.0, Window, black), hole(8300.0, 1340.0, 600.0, 600.0, Awning, frost)],
        vec![hole(700.0, 1340.0, 600.0, 600.0, Awning, frost), hole(4600.0, 940.0, 1200.0, 1100.0, Sliding, black)],
    ];

    // ---- 間仕切り：(始点, 終点, 開口) ----
    let (y1, y2) = (4550.0, 3640.0);
    let (x1, x2, x3) = (2730.0, 4550.0, 7280.0);
    let inner1: Vec<Partition> = vec![
        (p(90.0, y1), p(w - 90.0, y1), vec![hole(1400.0, 0.0, 800.0, 2050.0, SlideDoor, (4, 0)), hole(2900.0, 0.0, 1350.0, 2150.0, Open, black), hole(5350.0, 0.0, 850.0, 2100.0, GlassDoor, (4, 0)), hole(8100.0, 0.0, 800.0, 2050.0, SlideDoor, (4, 0))]),
        (p(x3, 90.0), p(x3, y1 - 65.0), vec![hole(1700.0, 0.0, 1700.0, 2050.0, SlideDoor, (4, 0))]),
        (p(x1, y1 + 65.0), p(x1, d - 90.0), vec![hole(500.0, 0.0, 750.0, 2050.0, Door, (4, 0))]),
        (p(x2, y1 + 65.0), p(x2, d - 90.0), vec![hole(120.0, 0.0, 1100.0, 2150.0, Open, black)]),
        (p(x3, y1 + 65.0), p(x3, d - 90.0), vec![hole(500.0, 0.0, 750.0, 2050.0, Open, black)]),
    ];
    let inner2: Vec<Partition> = vec![
        (p(90.0, y2), p(w - 90.0, y2), vec![hole(3200.0, 0.0, 800.0, 2050.0, Door, (4, 0)), hole(5500.0, 0.0, 800.0, 2050.0, Door, (4, 0)), hole(8000.0, 0.0, 800.0, 2050.0, Door, (4, 0))]),
        (p(x2, 90.0), p(x2, y2 - 65.0), vec![]),
        (p(x3, 90.0), p(x3, y2 - 65.0), vec![]),
        (p(90.0, y1), p(x1 - 65.0, y1), vec![hole(1300.0, 0.0, 750.0, 2050.0, Door, (4, 0))]),
        (p(x2 + 65.0, y1), p(w - 90.0, y1), vec![hole(700.0, 0.0, 850.0, 2050.0, SlideDoor, (4, 0)), hole(3500.0, 0.0, 800.0, 2050.0, SlideDoor, (4, 0))]),
        (p(x1, y1 - 65.0), p(x1, d - 90.0), vec![]),
        (p(x2, y1 - 65.0), p(x2, d - 90.0), vec![]),
        (p(x3, y1 + 65.0), p(x3, d - 90.0), vec![]),
    ];

    // ---- 基礎と軸組 ----
    villa_frame(k, (w, d), (f1, f2, eave), ([x1, x2, x3], [y1, y2]), [&first, &second], [&inner1, &inner2]);

    // ---- 床と天井 ----
    let ceil = f1 + 2400.0 + 12.0;
    villa_floors(k, (w, d), (f1, f2, ceil), [x1, x2, x3], y1);

    // ---- 壁と屋根 ----
    k.around("外壁 焼杉", &ring, (base, f2), first, false);
    k.around("外壁 白い塗り壁", &ring, (f2, eave), second, true);
    for (a, b, o) in inner1 {
        k.free("間仕切り 大壁", a, b, (f1, ceil), o);
    }
    for (a, b, o) in inner2 {
        k.free("間仕切り 大壁", a, b, (f2 + 39.0, f2 + 2452.0), o);
    }
    let mut roof = default_roof(k.ty);
    (roof.kind, roof.pitch, roof.eaves, roof.verge, roof.board) = (RoofKind::Gable, 4.5, 800.0, 600.0, k.id("瓦屋根"));
    let from = k.b.items.len();
    k.b.roof(&roof, DVec2::ZERO, p(w, d), eave);
    k.b.keep_roof(from, &roof, &ring, eave);

    // ---- 階段とバルコニー ----
    villa_balcony(k, w, (f1, f2), (x1, y1));

    villa_downstairs(k, d, f1, y1, x2, x3);

    villa_upstairs(k, d, f2, y2);

    villa_rooms(k, w, d, y1, y2, x1, x2, x3);

    villa_garden(k, w, d, f1);

    // ---- 構図 ----
    k.shot("庭から", [-5.2, -10.2, 1.5], 55.0, 7.0, |s| (s.month, s.day, s.hour, s.lens, s.clouds) = (11, 12, 15.6, 24.0, 0.5));
    k.shot("日暮れの庭", [-6.4, -9.4, 1.4], 50.0, 6.0, |s| (s.month, s.day, s.hour, s.lens, s.clouds, s.exposure, s.glow) = (11, 12, 16.9, 24.0, 0.55, -0.75, 0.4));
    k.shot("居間と食堂", [6.95, 0.55, 2.0], 146.0, -4.0, |s| (s.month, s.day, s.hour, s.lens) = (11, 12, 10.2, 18.0));
    k.shot("通りから", [-2.6, 20.4, 1.6], -50.0, 6.0, |s| (s.month, s.day, s.hour, s.lens, s.clouds) = (6, 20, 17.2, 24.0, 0.4));
}

/// 基礎と軸組：べた基礎、土台、通し柱、管柱、間柱、筋かい、梁。柱は開口を避けて立てるので、外壁 outer と間仕切り inner の開口の位置を使う。
/// f1、f2、eave は1階と2階の床、軒の高さ。x1〜x3 と y1、y2 は間仕切りの通りの位置（mm）。
// Rust の文法：(w, d): (f64, f64) のように、引数の所で組や配列を分解して、それぞれに名前を付けられる。
fn villa_frame(k: &mut Kit, (w, d): (f64, f64), (f1, f2, eave): (f64, f64, f64), ([x1, x2, x3], [y1, y2]): ([f64; 3], [f64; 2]), [first, second]: [&[Vec<Opening>]; 2], [inner1, inner2]: [&[Partition]; 2]) {
    let v = |x: f64, y: f64, z: f64| DVec3::new(x, y, z);
    let ring = corners(DVec2::ZERO, p(w, d));
    let base = f1 - 160.0;
    let span = |o: &[Opening], z: f64| o.iter().map(|o| (o.at, o.at + o.w, z + o.sill, z + o.sill + o.h)).collect::<Vec<_>>();
    let sides: Vec<(DVec2, DVec2)> = (0..4).map(|i| (ring[i], ring[(i + 1) % 4])).collect();
    // 間仕切りの芯。外壁の芯まで延ばす。
    let core = |list: &[Partition], z: f64| -> Vec<Line> {
        list.iter().map(|(a, b, o)| {
            let snap = |c: DVec2| p(near(c.x, &[0.0, x1, x2, x3, w]), near(c.y, &[0.0, y2, y1, d]));
            let (s, e) = (snap(*a), snap(*b));
            let shift = a.distance(s);
            Line { p: s, q: e, holes: o.iter().map(|o| (o.at + shift, o.at + shift + o.w, z + o.sill, z + o.sill + o.h)).collect() }
        }).collect()
    };
    let sill = f1 - 40.0;
    let mut low: Vec<Line> = sides.iter().zip(first).map(|(s, o)| Line { p: s.0, q: s.1, holes: span(o, base) }).collect();
    low.extend(core(inner1, f1));
    for l in &low {
        k.wall("基礎立上り", l.p, l.q, (-100.0, sill - 120.0), vec![]);
        k.bar("土台", l.p.extend(sill), l.q.extend(sill));
    }
    k.flat("FS べた基礎", p(-75.0, -75.0), p(w + 75.0, d + 75.0), -100.0);
    let mut done = vec![];
    for c in &ring {
        k.bar("通し柱", c.extend(sill), c.extend(eave));
        done.push(*c);
    }
    let through = done.clone();
    k.frame(&low, (sill, f2), &mut done, 4);
    // 2階の壁を受ける梁と、床を受ける梁。階段の上は抜く。
    let mut high: Vec<Line> = sides.iter().zip(second).map(|(s, o)| Line { p: s.0, q: s.1, holes: span(o, f2) }).collect();
    high.extend(core(inner2, f2 + 40.0));
    for (a, b) in [(p(0.0, y2), p(x3, y2)), (p(x3, y2), p(w, y2)), (p(x2, 0.0), p(x2, y2))] {
        k.bar("胴差・桁", a.extend(f2), b.extend(f2));
    }
    for x in [910.0, 1820.0, 2730.0, 3640.0, 5460.0, 6370.0, 8190.0, 9100.0] {
        k.bar("床梁", v(x, 0.0, f2), v(x, y2, f2));
        k.bar("床梁", v(x, y2, f2), v(x, y1, f2));
        if !(x1..=x2).contains(&x) {
            k.bar("床梁", v(x, y1, f2), v(x, d, f2));
        }
    }
    let mut done = through;
    k.frame(&high, (f2, eave), &mut done, 4);
    for x in [1820.0, 5460.0, 9100.0] {
        k.bar("床梁", v(x, 0.0, eave), v(x, y2, eave));
        k.bar("床梁", v(x, y2, eave), v(x, y1, eave));
        k.bar("床梁", v(x, y1, eave), v(x, d, eave));
    }
}

/// 床と天井。部屋ごとに、板張り、畳、タイルを張り分ける。ceil は1階の天井の高さ（mm）。
fn villa_floors(k: &mut Kit, (w, d): (f64, f64), (f1, f2, ceil): (f64, f64, f64), [x1, x2, x3]: [f64; 3], y1: f64) {
    let stair = corners(p(x1 + 65.0, y1 + 20.0), p(x2 - 65.0, d - 90.0));
    let inside = corners(p(0.0, 0.0), p(w, d));
    k.plate("構造用合板 床", &inside, &[], f1 - 16.0);
    k.plate("構造用合板 床", &inside, std::slice::from_ref(&stair), f2 + 24.0);
    k.flat("フロア オーク", p(90.0, 90.0), p(x3 - 65.0, y1 - 65.0), f1);
    k.flat("畳敷き", p(x3 + 65.0, 90.0), p(w - 90.0, y1 - 65.0), f1);
    k.flat("白いタイル", p(90.0, y1 + 65.0), p(x1 - 65.0, d - 90.0), f1);
    k.flat("フロア オーク", p(x1 + 65.0, y1 + 65.0), p(x2 - 65.0, d - 90.0), f1);
    k.flat("フロア オーク", p(x2 + 65.0, y1 + 65.0), p(x3 - 65.0, d - 1500.0), f1);
    k.flat("土間タイル", p(x2 + 65.0, d - 1500.0), p(w - 90.0, d - 90.0), f1 - 1.0);
    k.flat("フロア オーク", p(x3 + 65.0, y1 + 65.0), p(w - 90.0, d - 1500.0), f1);
    k.plate("フロア ウォールナット", &corners(p(90.0, 90.0), p(w - 90.0, d - 90.0)), std::slice::from_ref(&stair), f2 + 39.0);
    k.flat("天井 板張り", p(90.0, 90.0), p(x3 - 65.0, y1 - 65.0), ceil);
    k.flat("天井 板張り", p(x3 + 65.0, 90.0), p(w - 90.0, y1 - 65.0), ceil);
    k.flat("天井 白", p(90.0, y1 + 65.0), p(x1 - 65.0, d - 90.0), ceil);
    k.flat("天井 白", p(x2 + 65.0, y1 + 65.0), p(w - 90.0, d - 90.0), ceil);
    k.flat("天井 白", p(90.0, 90.0), p(w - 90.0, d - 90.0), f2 + 40.0 + 2400.0 + 12.0);
}

/// 折り返しの階段と、木の縦格子の手すりを付けたバルコニー。bx、by はバルコニーの南西の角（mm）。
fn villa_balcony(k: &mut Kit, w: f64, (f1, f2): (f64, f64), (x1, y1): (f64, f64)) {
    let v = |x: f64, y: f64, z: f64| DVec3::new(x, y, z);
    let s = Stairs { ty: k.id("木の階段"), shape: StairShape::Turn, width: 780.0, left: false, rail: None, steps: 0 };
    k.b.stairs(&s, v(x1 + 65.0 + 400.0, y1 + 180.0, f1), p(x1 + 465.0, y1 + 180.0 + 1500.0), f2 + 39.0);
    k.rail(p(x1 + 110.0, y1 + 20.0), p(x1 + 900.0, y1 + 20.0), f2 + 39.0, 0);
    let (bx, by) = (4700.0, -1500.0);
    k.flat("ウッドデッキ", p(bx, by), p(w + 90.0, -95.0), f2 + 20.0);
    for x in [bx + 60.0, 7400.0, w + 30.0] {
        k.bar("バルコニー柱", v(x, by + 60.0, 0.0), v(x, by + 60.0, f2 - 20.0));
        k.bar("大引", v(x, by, f2 - 20.0), v(x, -95.0, f2 - 20.0));
    }
    for y in [by + 60.0, -700.0] {
        k.bar("大引", v(bx, y, f2 - 20.0), v(w + 90.0, y, f2 - 20.0));
    }
    // 木の縦格子の手すり
    let n = ((w + 90.0 - bx) / 110.0) as i32;
    for i in 0..=n {
        let x = bx + 25.0 + (w + 90.0 - bx - 50.0) * i as f64 / n as f64;
        k.bar("木の縦格子", v(x, by + 25.0, f2 - 100.0), v(x, by + 25.0, f2 + 1120.0));
    }
    for (a, b) in [(v(bx, by + 25.0, f2 + 1160.0), v(w + 90.0, by + 25.0, f2 + 1160.0)), (v(bx + 25.0, by, f2 + 1160.0), v(bx + 25.0, -95.0, f2 + 1160.0)), (v(w + 65.0, by, f2 + 1160.0), v(w + 65.0, -95.0, f2 + 1160.0))] {
        k.bar("笠木", a, b);
    }
    for (x, m) in [(bx + 25.0, 12), (w + 65.0, 12)] {
        for i in 1..m {
            let y = by + (by.abs() - 95.0) * i as f64 / m as f64;
            k.bar("木の縦格子", v(x, y, f2), v(x, y, f2 + 1120.0));
        }
    }
}

/// 1階の家具と照明
fn villa_downstairs(k: &mut Kit, d: f64, f1: f64, y1: f64, x2: f64, x3: f64) {
    k.put("システムキッチン", 90.0 + 325.0, 3080.0, f1, 90.0);
    k.put("冷蔵庫", 90.0 + 350.0, 1400.0, f1, 90.0);
    k.put("食器棚", 90.0 + 225.0, 620.0, f1, 90.0);
    k.put("食卓", 2350.0, 3000.0, f1, 90.0);
    k.put("食卓の上の物", 2350.0, 3000.0, f1 + 720.0, 90.0);
    for (x, y, a) in [(1650.0, 2550.0, 90.0), (1650.0, 3400.0, 90.0), (3050.0, 2550.0, -90.0), (3050.0, 3400.0, -90.0)] {
        k.put("椅子 生成り", x, y, f1, a);
    }
    for y in [2550.0, 3400.0] {
        k.put("ペンダントライト", 2350.0, y, f1 + 1500.0, 0.0);
    }
    k.flat("ラグ", p(3950.0, 600.0), p(6500.0, 2700.0), f1 + 14.0);
    k.put("ソファ 生成り", 4350.0, 1700.0, f1 + 14.0, 90.0);
    k.put("座卓", 5450.0, 1650.0, f1 + 14.0, 90.0);
    k.put("テレビ台", x3 - 65.0 - 200.0, 1000.0, f1, -90.0);
    k.put("ひとり掛け 茶革", 5300.0, 3150.0, f1, 0.0);
    k.put("観葉植物", 6850.0, 420.0, f1, 0.0);
    k.put("本棚", 6500.0, y1 - 65.0 - 150.0, f1, 0.0);
    k.put("絵画", 3600.0 + 700.0, y1 - 65.0 - 25.0, f1 + 1250.0, 0.0);
    for x in [2200.0, 5500.0] {
        k.put("カーテン 白 2.7m", x, 165.0, f1 + 20.0, 180.0);
    }
    for (x, y) in [(4200.0, 1000.0), (6100.0, 1000.0), (4200.0, 2600.0), (6100.0, 2600.0), (1000.0, 2300.0), (1000.0, 3700.0), (5800.0, 6000.0), (8600.0, 2300.0)] {
        k.put("ダウンライト", x, y, f1 + 2360.0, 0.0);
    }
    k.put("座卓", 8650.0, 2200.0, f1, 0.0);
    k.put("絵画 縦", 9000.0, y1 - 65.0 - 25.0, f1 + 800.0, 0.0);
    k.put("靴箱", x2 + 65.0 + 190.0, 6350.0, f1, 90.0);
    k.put("鏡", x3 - 65.0 - 15.0, 6700.0, f1 + 700.0, -90.0);
    k.put("洗面化粧台", 90.0 + 275.0, 5100.0, f1, 90.0);
    k.put("洗濯機", 90.0 + 300.0, 5900.0, f1, 90.0);
    k.put("浴槽", 1300.0, d - 90.0 - 400.0, f1, 0.0);
    k.put("棚 収納", 8600.0, d - 90.0 - 300.0, f1, 0.0);
}

/// 2階の家具と照明
fn villa_upstairs(k: &mut Kit, d: f64, f2: f64, y2: f64) {
    let g = f2 + 39.0;
    k.put("ベッド 青灰", 1400.0, 1400.0, g, 90.0);
    k.put("棚 収納", 1400.0, y2 - 65.0 - 300.0, g, 0.0);
    k.put("ひとり掛け 茶革", 3900.0, 700.0, g, -120.0);
    k.put("カーテン 白 2.7m", 2300.0, 165.0, g + 10.0, 180.0);
    for x in [5850.0, 8600.0] {
        k.put("カーテン 白 1.8m", x, 165.0, g + 10.0, 180.0);
    }
    k.put("ベッド 生成り", 5200.0, 2450.0, g, 0.0);
    k.put("机", 6850.0, 1600.0, g, -90.0);
    k.put("事務椅子", 6200.0, 1600.0, g, 90.0);
    k.put("ベッド", 9350.0, 2450.0, g, 0.0);
    k.put("本棚", 7430.0 + 65.0, 1200.0, g, 90.0);
    k.put("机", 5900.0, d - 90.0 - 350.0, g, 0.0);
    k.put("事務椅子", 5900.0, 6250.0, g, 180.0);
    k.put("本棚", 6900.0, 5400.0, g, -90.0);
    k.put("洋式便器", 1300.0, d - 90.0 - 350.0, g, 0.0);
    for (x, y) in [(2300.0, 1900.0), (5900.0, 1900.0), (8650.0, 1900.0), (5900.0, 5900.0)] {
        k.put("シーリングライト", x, y, g + 2290.0, 0.0);
    }
}

/// 部屋の名前と範囲
fn villa_rooms(k: &mut Kit, w: f64, d: f64, y1: f64, y2: f64, x1: f64, x2: f64, x3: f64) {
    let level = |k: &Kit, n: usize| k.b.doc.data.sorted_levels()[n].0;
    let (l1, l2) = (level(k, 1), level(k, 2));
    for (n, a, b) in [
        ("居間・食堂・台所", p(0.0, 0.0), p(x3, y1)), ("和室", p(x3, 0.0), p(w, y1)), ("洗面・浴室", p(0.0, y1), p(x1, d)), ("階段", p(x1, y1), p(x2, d)),
        ("玄関", p(x2, y1), p(x3, d)), ("収納", p(x3, y1), p(w, d)),
    ] {
        k.room(l1, n, a, b, 2400.0);
    }
    for (n, a, b) in [
        ("主寝室", p(0.0, 0.0), p(x2, y2)), ("子ども室1", p(x2, 0.0), p(x3, y2)), ("子ども室2", p(x3, 0.0), p(w, y2)), ("廊下", p(0.0, y2), p(w, y1)),
        ("便所", p(0.0, y1), p(x1, d)), ("書斎", p(x2, y1), p(x3, d)), ("納戸", p(x3, y1), p(w, d)),
    ] {
        k.room(l2, n, a, b, 2400.0);
    }
}

/// 庭と、前の道路
fn villa_garden(k: &mut Kit, w: f64, d: f64, f1: f64) {
    k.flat("芝生", p(-13_000.0, -14_000.0), p(w + 13_000.0, d + 5000.0), 0.0);
    k.plate("砂利 白", &corners(p(-700.0, -800.0), p(w + 700.0, d + 700.0)), &[corners(p(-90.0, -90.0), p(w + 90.0, d + 90.0))], 25.0);
    k.flat("ウッドデッキ", p(500.0, -2100.0), p(4550.0, -110.0), f1 - 60.0);
    crate::trim::deck(k.b, k.ty, p(500.0, -2100.0), p(4550.0, -110.0), f1 - 100.0, 0.0);
    // 玄関の土間、踏み段、庇、アプローチ
    k.flat("広場の石", p(4900.0, d + 90.0), p(7200.0, d + 1500.0), f1 - 160.0);
    k.flat("広場の石", p(4900.0, d + 1500.0), p(7200.0, d + 1850.0), 230.0);
    k.flat("広場の石", p(5300.0, d + 1850.0), p(6800.0, d + 5000.0), 30.0);
    k.put("庇 玄関", 6030.0, d + 90.0 + 550.0, f1 + 2350.0, 180.0);
    k.put("ブラケットライト", 5100.0, d + 90.0 + 90.0, f1 + 1700.0, 180.0);
    k.flat("ブロック舗装", p(w - 1600.0, d + 700.0), p(w + 5200.0, d + 5000.0), 22.0);
    k.put("乗用車 紺", w + 2600.0, d + 2700.0, 22.0, 0.0);
    k.put("自転車", 8000.0, d + 1300.0, 25.0, 100.0);
    k.put("郵便受け", 4700.0, d + 4300.0, 0.0, 180.0);
    k.put("室外機", w + 320.0, 4900.0, 25.0, 90.0);
    super::town::road(k, (-40_000.0, 50_000.0), d + 5000.0, 6500.0, 0.0, &[("乗用車 白", -9000.0), ("ワゴン車 黒", 21_000.0)]);
    for i in 0..11 {
        k.put("生垣", -12_300.0, -13_000.0 + i as f64 * 1950.0, 0.0, 90.0);
        k.put("生垣", w + 12_300.0, -13_000.0 + i as f64 * 1950.0, 0.0, 90.0);
    }
    for i in 0..17 {
        k.put("生垣", -11_000.0 + i as f64 * 1950.0, -13_600.0, 0.0, 0.0);
    }
    for (n, x, y, a) in [
        ("大きな木", -8600.0, -9500.0, 0.0), ("もみじ", 9300.0, -4700.0, 40.0), ("株立ちの木", 3600.0, d + 2900.0, 0.0), ("広葉樹", w + 8000.0, -8500.0, 90.0),
        ("広葉樹", -8000.0, 4500.0, 200.0), ("松", w + 9000.0, 3000.0, 0.0), ("低木", 5600.0, -2600.0, 0.0), ("低木", 7700.0, -5900.0, 0.0),
        ("低木", -1400.0, -900.0, 20.0), ("低木", 4300.0, d + 1400.0, 0.0), ("景石 大", 7400.0, -3700.0, 160.0), ("景石", 10_900.0, -3000.0, 40.0), ("景石", -1300.0, -2700.0, 100.0),
        ("日傘と机", -5000.0, -3000.0, 20.0), ("人物 女性 白", 3300.0, -4200.0, 150.0), ("人物 歩く 緑", 5900.0, d + 3600.0, 180.0), ("行灯", 5100.0, d + 2600.0, 0.0), ("行灯", 5000.0, -3000.0, 0.0),
        ("行灯", 1500.0, -4700.0, 0.0), ("行灯", 7000.0, d + 3700.0, 0.0),
    ] {
        k.put(n, x, y, 0.0, a);
    }
    for i in 0..14 {
        let t = i as f64;
        let (x, y) = if i < 7 { (6500.0 + t * 780.0, -6700.0 - (t * 1.6).sin() * 450.0) } else { (-3200.0 + (t - 7.0) * 420.0, -2000.0 - (t * 2.2).sin() * 350.0) };
        k.put(if i % 3 == 0 { "草花" } else { "穂のある草" }, x, y, 0.0, t * 61.0);
    }
    // 道路ぎわの石積みの塀
    k.wall("石積みの塀", p(4700.0, d + 4700.0), p(-9500.0, d + 4700.0), (-100.0, 900.0), vec![]);
    k.put("フロアランプ", 3900.0, 480.0, f1, 0.0);
    k.put("花瓶と枝", 5450.0, 1650.0, f1 + 394.0, 0.0);
    for i in 0..5 {
        let t = i as f64;
        k.put("飛石", 2300.0 + (t * 1.4).sin() * 250.0, -2700.0 - t * 700.0, 0.0, t * 41.0);
    }
}

/// いちばん近い通りの位置
fn near(v: f64, list: &[f64]) -> f64 {
    list.iter().copied().min_by(|a, b| (a - v).abs().total_cmp(&(b - v).abs())).filter(|n| (n - v).abs() < 130.0).unwrap_or(v)
}
