//! 外構と植栽、街並み。レンダリングで使う植栽の細かい形は foliage.rs にある。作り方の決まりは parts/mod.rs にある。

use super::*;

/// 広葉樹
pub(super) fn tree(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let crown = h * 0.33;
    m.loft(&[(circle(0.0, 0.0, 0.02 * h, 10), 0.0), (circle(0.01 * h, 0.0, 0.015 * h, 10), crown), (circle(0.0, 0.01 * h, 0.007 * h, 10), h * 0.72)], BARK);
    for i in 0..5 {
        let a = i as f32 * 2.4;
        let (r, z) = (x * 0.42, h * (0.4 + 0.05 * i as f32));
        m.with(BARK, |m| m.bar([0.0, 0.0, z - h * 0.06], [a.cos() * r, a.sin() * r * y / x, z + h * 0.1], 0.006 * h));
    }
    let mid = (h + crown) / 2.0;
    blob(m, [0.0, 0.0, mid + h * 0.05], [x * 0.62, y * 0.62, (h - crown) * 0.42], 1, LEAF);
    for i in 0..15 {
        let a = i as f32 * 2.399;
        let t = i as f32 / 14.0;
        // 上と下では幹に近づけ、全体を丸くまとめる
        let r = 0.62 * (1.0 - (2.0 * t - 0.9).powi(2)).max(0.12).sqrt();
        let z = mid + (h - crown) * (0.34 - 0.62 * t);
        let k = 0.27 + 0.05 * ((i * 5) % 3) as f32;
        blob(m, [a.cos() * x * r, a.sin() * y * r, z], [x * k, y * k, (h - crown) * 0.17], i as u32 + 2, LEAF);
    }
}

/// 針葉樹
pub(super) fn conifer(m: &mut Mesh, x: f32, y: f32, h: f32) {
    rod(m, 0.0, 0.0, 0.016 * h, 0.0, h * 0.3, BARK);
    let n = 6;
    for i in 0..n {
        let t = i as f32 / n as f32;
        let (r, z) = (x * (1.0 - t * 0.82), h * (0.1 + 0.8 * t));
        let star = |k: f32| -> Vec<P2> {
            (0..22).map(|j| {
                let a = (j as f32 + i as f32 * 0.5) / 22.0 * TAU;
                let q = r * k * if j % 2 == 0 { 1.0 } else { 0.8 };
                [q * a.cos(), q * a.sin() * y / x]
            }).collect()
        };
        m.loft(&[(star(0.9), z), (star(1.0), z + h * 0.015), (star(0.5), z + h * 0.12), (star(0.05), (z + h * 0.24).min(h))], LEAF);
    }
}

/// 低木
pub(super) fn shrub(m: &mut Mesh, x: f32, y: f32, h: f32) {
    blob(m, [0.0, 0.0, h * 0.48], [x * 0.8, y * 0.8, h * 0.48], 3, LEAF);
    for i in 0..5 {
        let a = i as f32 / 5.0 * TAU;
        blob(m, [a.cos() * x * 0.45, a.sin() * y * 0.45, h * 0.4], [x * 0.5, y * 0.5, h * 0.38], i + 7, LEAF);
    }
}

/// ベンチ
pub(super) fn bench(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let n = 5;
    for i in 0..n {
        let d = y * 2.0 / n as f32;
        let a = -y + d * i as f32;
        soft(m, [-x, a + 0.006, h - 0.035], [x, a + d - 0.006, h], 0.006, WOOD);
    }
    for s in [-1.0, 1.0] {
        let e = s * (x - 0.25);
        cube(m, [e - 0.03, -y + 0.04, 0.0], [e + 0.03, y - 0.04, h - 0.036], DARK);
    }
}

/// 街路灯
pub(super) fn street_lamp(m: &mut Mesh, x: f32, y: f32, h: f32) {
    m.loft(&[(circle(0.0, y * 0.75, 0.09, 16), 0.0), (circle(0.0, y * 0.75, 0.08, 16), 0.5), (circle(0.0, y * 0.75, 0.045, 16), h - 0.12)], DARK);
    m.with(DARK, |m| m.bar([0.0, y * 0.75, h - 0.14], [0.0, -y * 0.3, h - 0.06], 0.03));
    soft(m, [-x, -y, h - 0.09], [x, -y * 0.2, h], 0.02, DARK);
    cube(m, [-x * 0.8, -y * 0.92, h - 0.1], [x * 0.8, -y * 0.28, h - 0.088], LAMP_WHITE);
}

/// 植栽の鉢
pub(super) fn planter(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let t = 0.04;
    m.with(STONE, |m| m.basin([-x, -y, 0.0], [x, y, h * 0.42], [-x + t, -y + t], [x - t, y - t], 0.08));
    let n = (x * 2.0 / 0.42).round().clamp(1.0, 8.0) as i32;
    for i in 0..n {
        let c = -x + x * 2.0 * (i as f32 + 0.5) / n as f32;
        blob(m, [c, 0.0, h * 0.64], [(x / n as f32) * 1.2, y * 0.95, h * 0.33], i as u32 + 120, LEAF);
    }
}

/// 周辺の建物
pub(super) fn city(m: &mut Mesh, x: f32, y: f32, h: f32) {
    // 周辺の建物：柱と腰壁で囲んだ窓が、階ごとに並ぶ。1階は高くし、屋上に設備を載せる。
    let base = 4.6f32.min(h * 0.3);
    let top = h - 3.4f32.min(h * 0.12);
    let n = ((top - base) / 3.7).round().clamp(1.0, 60.0) as i32;
    let s = (top - base) / n as f32;
    let e = 0.32;
    // 窓の面は1つの箱にし、帯と柱をその前に出す
    cube(m, [-x + e, -y + e, 0.0], [x - e, y - e, top - 0.2], WINDOW);
    m.with(LINEN, |m| {
        let ring = |d: f32| vec![[-x + d, -y + d], [x - d, -y + d], [x - d, y - d], [-x + d, y - d]];
        for i in 0..=n {
            let z = base + s * i as f32;
            let (a, b) = if i == n { (z - 0.35, z + 0.9) } else { (z - 0.45, z + 0.75) };
            m.prism(&ring(0.06), &[ring(e + 0.02)], a, b.min(top + 0.9));
        }
        m.prism(&ring(e), &[], top - 0.2, top);
        let bays = |w: f32| (w * 2.0 / 3.6).round().max(1.0) as i32;
        for i in 0..=bays(x) {
            let c = -x + 0.22 + (x * 2.0 - 0.44) * i as f32 / bays(x) as f32;
            m.cuboid([c - 0.22, -y, 0.0], [c + 0.22, -y + e + 0.01, top]);
            m.cuboid([c - 0.22, y - e - 0.01, 0.0], [c + 0.22, y, top]);
        }
        for i in 1..bays(y) {
            let c = -y + 0.22 + (y * 2.0 - 0.44) * i as f32 / bays(y) as f32;
            m.cuboid([-x, c - 0.22, 0.0], [-x + e + 0.01, c + 0.22, top]);
            m.cuboid([x - e - 0.01, c - 0.22, 0.0], [x, c + 0.22, top]);
        }
        // 階段室と設備の置き場
        m.cuboid([-x * 0.45, -y * 0.1, top - 0.01], [x * 0.15, y * 0.55, h]);
    });
    for i in 0..3 {
        let c = x * (0.35 + 0.18 * i as f32);
        cube(m, [c - 0.7, -y * 0.4, top - 0.01], [c + 0.7, y * 0.05, top + 1.5f32.min(h - top)], GALV);
    }
    cube(m, [-x * 0.3, -y - 0.0, base - 1.1], [x * 0.3, -y + 0.3, base - 0.9], DARK);
}

/// 郵便受け
pub(super) fn mailbox(m: &mut Mesh, x: f32, y: f32, h: f32) {
    rod(m, 0.0, 0.0, 0.03, 0.0, h * 0.72, DARK);
    soft(m, [-x, -y, h * 0.7], [x, y, h], 0.012, DARK);
    cube(m, [-x * 0.7, -y - 0.002, h * 0.9], [x * 0.7, -y + 0.004, h * 0.925], CHROME);
}

/// フェンス
pub(super) fn fence(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let n = (x * 2.0 / 1.0).round().max(1.0) as i32;
    for i in 0..=n {
        let a = -x + 0.02 + (x * 2.0 - 0.04) * i as f32 / n as f32;
        cube(m, [a - 0.02, -y, 0.0], [a + 0.02, y, h], FRAME);
    }
    let rows = (h / 0.12).floor().max(2.0) as i32;
    for i in 0..rows {
        let z = 0.06 + (h - 0.1) * i as f32 / (rows - 1) as f32;
        cube(m, [-x, -y * 0.35, z - 0.035], [x, y * 0.35, z + 0.035], WOOD);
    }
}

/// 庭園灯。lamp は光る面の素材（電球色か白）。
pub(super) fn bollard(m: &mut Mesh, x: f32, h: f32, lamp: u8) {
    rod(m, 0.0, 0.0, x * 0.75, 0.0, h * 0.8, DARK);
    rod(m, 0.0, 0.0, x, 0.0, 0.02, DARK);
    rod(m, 0.0, 0.0, x * 0.62, h * 0.8, h * 0.95, lamp);
    rod(m, 0.0, 0.0, x, h * 0.95, h, DARK);
}

/// 駐車区画
pub(super) fn parking(m: &mut Mesh, x: f32, y: f32, h: f32) {
    for s in [-x, x - 0.1] {
        cube(m, [s, -y, 0.0], [s + 0.1, y, h.min(0.004)], WHITE);
    }
    cube(m, [-x + 0.1, y - 0.1, 0.0], [x - 0.1, y, h.min(0.004)], WHITE);
    for s in [-1.0, 1.0] {
        let e = s * x * 0.5;
        soft(m, [e - 0.3, y - 0.95, 0.0], [e + 0.3, y - 0.8, h], 0.02, STONE);
    }
}

/// 門扉
pub(super) fn gate(m: &mut Mesh, x: f32, y: f32, h: f32) {
    for s in [-x, x - 0.08] {
        cube(m, [s, -y, 0.0], [s + 0.08, y, h], FRAME);
    }
    for (a, b) in [(-x + 0.09, -0.005), (0.005, x - 0.09)] {
        for z in [0.08, h - 0.12] {
            cube(m, [a, -y * 0.5, z], [b, y * 0.5, z + 0.05], FRAME);
        }
        let n = ((b - a) / 0.11).round().max(2.0) as i32;
        for i in 0..=n {
            let c = a + (b - a - 0.03) * i as f32 / n as f32;
            cube(m, [c, -y * 0.35, 0.1], [c + 0.03, y * 0.35, h - 0.09], WOOD);
        }
    }
}

/// スロープ
pub(super) fn ramp(m: &mut Mesh, x: f32, y: f32, h: f32) {
    // 正面（-y）から奥へ上る。手すりの高さ 0.8m を含む。
    let rise = (h - 0.8).max(0.05);
    let s = vec![[-y, 0.0], [y, 0.0], [y, rise], [-y, 0.01]];
    m.across(&[(s.clone(), -x), (s, x)], STONE);
    let at = |v: f32| 0.01 + (rise - 0.01) * (v + y) / (y * 2.0);
    let n = (y * 2.0 / 1.2).ceil().max(1.0) as i32;
    for s in [-x + 0.04, x - 0.04] {
        for i in 0..=n {
            let v = -y + 0.05 + (y * 2.0 - 0.1) * i as f32 / n as f32;
            rod(m, s, v, 0.017, at(v) - 0.005, at(v) + 0.76, CHROME);
        }
        for z in [0.5, 0.775] {
            m.with(CHROME, |m| m.bar([s, -y + 0.02, at(-y) + z], [s, y - 0.02, at(y) + z], 0.018));
        }
    }
}

/// 自動販売機
pub(super) fn vending(m: &mut Mesh, x: f32, y: f32, h: f32) {
    soft(m, [-x, -y + 0.03, 0.03], [x, y, h], 0.015, WHITE);
    cube(m, [-x + 0.03, -y + 0.07, 0.0], [x - 0.03, y - 0.03, 0.04], DARK);
    cube(m, [-x + 0.05, -y + 0.012, h * 0.5], [x - 0.05, -y + 0.031, h * 0.95], SCREEN);
    for r in 0..3 {
        for i in 0..8 {
            let a = -x + 0.09 + (x * 2.0 - 0.2) * i as f32 / 8.0;
            let z = h * 0.53 + h * 0.14 * r as f32;
            cube(m, [a, -y + 0.004, z], [a + 0.06, -y + 0.0125, z + 0.13], [RED, CAR, WHITE, LEAF][(r + i) as usize % 4]);
        }
    }
    cube(m, [-x + 0.12, -y, h * 0.1], [x - 0.3, -y + 0.031, h * 0.22], DARK);
    cube(m, [x - 0.22, -y + 0.006, h * 0.3], [x - 0.1, -y + 0.031, h * 0.45], CHROME);
}

/// 生垣
pub(super) fn hedge(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let n = (x * 2.0 / 0.55).round().clamp(1.0, 8.0) as i32;
    for i in 0..n {
        let c = -x + x * 2.0 * (i as f32 + 0.5) / n as f32;
        let w = x / n as f32;
        rod(m, c, 0.0, 0.015, 0.0, h * 0.4, BARK);
        for k in 0..2 {
            blob(m, [c, 0.0, h * (0.32 + 0.36 * k as f32)], [w * 1.25, y * 0.9, h * 0.3], (i * 3 + k) as u32 + 40, LEAF);
        }
    }
}

/// 株立ちの木
pub(super) fn clump(m: &mut Mesh, x: f32, y: f32, h: f32) {
    // 株立ち：根元から何本も立ち上がる木
    for i in 0..5 {
        let a = i as f32 * 2.399;
        let (r, top) = (x * (0.22 + 0.07 * (i % 3) as f32), h * (0.62 + 0.06 * (i % 3) as f32));
        m.with(BARK, |m| m.bar([a.cos() * 0.06, a.sin() * 0.06, 0.0], [a.cos() * r, a.sin() * r, top], 0.006 * h));
    }
    for i in 0..14 {
        let a = i as f32 * 2.399;
        let t = i as f32 / 13.0;
        let r = 0.6 * (1.0 - (2.0 * t - 1.0).powi(2)).max(0.1).sqrt();
        blob(m, [a.cos() * x * r, a.sin() * y * r, h * (0.45 + 0.44 * t)], [x * 0.3, y * 0.3, h * 0.09], i as u32 + 80, LEAF);
    }
}

/// 飛石
pub(super) fn stepping(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let ring = |k: f32| -> Vec<P2> {
        (0..14).map(|i| {
            let a = i as f32 / 14.0 * TAU;
            let q = k * (0.86 + 0.14 * ((i * 5 % 7) as f32 / 6.0));
            [x * q * a.cos(), y * q * a.sin()]
        }).collect()
    };
    m.loft(&[(ring(1.0), 0.0), (ring(1.0), h * 0.7), (ring(0.93), h)], STONE);
}

/// 景石
pub(super) fn rock(m: &mut Mesh, x: f32, y: f32, h: f32) {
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

/// 穂のある草
pub(super) fn reeds(m: &mut Mesh, x: f32, y: f32, h: f32) {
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

/// 草花
pub(super) fn flowers(m: &mut Mesh, x: f32, y: f32, h: f32) {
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

/// もみじ、桜、松
pub(super) fn fine_tree(m: &mut Mesh, part: Part, x: f32, y: f32, h: f32) {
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

/// 行灯
pub(super) fn lantern(m: &mut Mesh, x: f32, y: f32, h: f32) {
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

/// 日傘と机
pub(super) fn parasol(m: &mut Mesh, x: f32, y: f32, h: f32) {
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

/// 焚き火台
pub(super) fn fire_pit(m: &mut Mesh, x: f32, h: f32) {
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
