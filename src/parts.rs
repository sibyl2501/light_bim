//! 家具、水まわり、設備、外構などの部品。寸法に合わせて形状を作る。
//! 原点は外接直方体の中心で、-y 側が正面、+y 側が背面（壁に付ける側）。

use crate::geometry::*;
use serde::{Deserialize, Serialize};
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[repr(u8)]
pub enum Part {
    Desk,
    OfficeChair,
    Table,
    DiningChair,
    Sofa,
    Bed,
    Shelf,
    Closet,
    TvBoard,
    Kitchen,
    Fridge,
    WashStand,
    Toilet,
    Bath,
    Washer,
    AirCon,
    Downlight,
    Pendant,
    CeilingLight,
    Elevator,
    Tree,
    Conifer,
    Shrub,
    PotPlant,
    Car,
    Person,
    Bench,
    Fence,
    Mirror,
    Counter,
}

/// 部品の分類
pub const GROUPS: [&str; 5] = ["家具", "水まわり", "設備・照明", "外構・植栽", "人・車"];

pub struct Info {
    pub part: Part,
    pub name: &'static str,
    pub group: usize,
    /// 幅、奥行き、高さ（mm）
    pub size: [f64; 3],
    /// 床から下端までの高さ（mm）
    pub lift: f64,
    /// 壁の近くに置くと、背面を壁に付ける
    pub wall: bool,
}

const fn info(part: Part, name: &'static str, group: usize, size: [f64; 3], lift: f64, wall: bool) -> Info {
    Info { part, name, group, size, lift, wall }
}

pub const PARTS: [Info; 30] = [
    info(Part::Desk, "机", 0, [1400.0, 700.0, 720.0], 0.0, true),
    info(Part::OfficeChair, "事務椅子", 0, [600.0, 600.0, 950.0], 0.0, false),
    info(Part::Table, "テーブル", 0, [1500.0, 850.0, 720.0], 0.0, false),
    info(Part::DiningChair, "椅子", 0, [450.0, 520.0, 800.0], 0.0, false),
    info(Part::Sofa, "ソファ", 0, [1900.0, 850.0, 780.0], 0.0, true),
    info(Part::Bed, "ベッド", 0, [1000.0, 2050.0, 850.0], 0.0, true),
    info(Part::Shelf, "本棚", 0, [900.0, 300.0, 1800.0], 0.0, true),
    info(Part::Closet, "収納", 0, [1800.0, 600.0, 2300.0], 0.0, true),
    info(Part::TvBoard, "テレビ台", 0, [1600.0, 400.0, 1150.0], 0.0, true),
    info(Part::Kitchen, "システムキッチン", 1, [2550.0, 650.0, 2300.0], 0.0, true),
    info(Part::Fridge, "冷蔵庫", 1, [650.0, 700.0, 1830.0], 0.0, true),
    info(Part::WashStand, "洗面化粧台", 1, [750.0, 550.0, 1900.0], 0.0, true),
    info(Part::Toilet, "洋式便器", 1, [400.0, 700.0, 850.0], 0.0, true),
    info(Part::Bath, "浴槽", 1, [1600.0, 800.0, 560.0], 0.0, true),
    info(Part::Washer, "洗濯機", 1, [600.0, 600.0, 1000.0], 0.0, true),
    info(Part::AirCon, "エアコン", 2, [800.0, 250.0, 290.0], 1950.0, true),
    info(Part::Downlight, "ダウンライト", 2, [120.0, 120.0, 40.0], 2360.0, false),
    info(Part::Pendant, "ペンダントライト", 2, [350.0, 350.0, 900.0], 1500.0, false),
    info(Part::CeilingLight, "シーリングライト", 2, [550.0, 550.0, 110.0], 2290.0, false),
    info(Part::Elevator, "エレベーター", 2, [1600.0, 1500.0, 2300.0], 0.0, true),
    info(Part::Tree, "広葉樹", 3, [4000.0, 4000.0, 6000.0], 0.0, false),
    info(Part::Conifer, "針葉樹", 3, [2200.0, 2200.0, 6500.0], 0.0, false),
    info(Part::Shrub, "低木", 3, [900.0, 900.0, 700.0], 0.0, false),
    info(Part::PotPlant, "観葉植物", 0, [600.0, 600.0, 1300.0], 0.0, false),
    info(Part::Car, "乗用車", 4, [1750.0, 4400.0, 1450.0], 0.0, false),
    info(Part::Person, "人物", 4, [500.0, 300.0, 1700.0], 0.0, false),
    info(Part::Bench, "ベンチ", 3, [1600.0, 450.0, 420.0], 0.0, false),
    info(Part::Fence, "フェンス", 3, [2000.0, 60.0, 1200.0], 0.0, false),
    info(Part::Mirror, "鏡", 1, [600.0, 30.0, 900.0], 1000.0, true),
    info(Part::Counter, "カウンター", 0, [1800.0, 600.0, 1000.0], 0.0, true),
];

impl Part {
    pub fn info(self) -> &'static Info {
        &PARTS[self as usize]
    }
    pub fn from_u8(v: u8) -> Option<Part> {
        PARTS.get(v as usize).map(|p| p.part)
    }
    /// 光る部品なら、光の強さ（W/sr/m² に相当する相対値）
    pub fn light(self) -> bool {
        matches!(self, Part::Downlight | Part::Pendant | Part::CeilingLight)
    }
}

/// 角を落とした直方体。クッションや家電の柔らかい角に使う。
fn soft(m: &mut Mesh, lo: [f32; 3], hi: [f32; 3], r: f32, mat: u8) {
    let r = r.min((hi[0] - lo[0]).min(hi[1] - lo[1]).min(hi[2] - lo[2]) * 0.3);
    let ring = |d: f32| {
        let (x0, y0, x1, y1) = (lo[0] + d, lo[1] + d, hi[0] - d, hi[1] - d);
        // 上下の面へ近づくほど、角の丸みも小さくする
        let r = r - d * 0.7;
        vec![[x0 + r, y0], [x1 - r, y0], [x1, y0 + r], [x1, y1 - r], [x1 - r, y1], [x0 + r, y1], [x0, y1 - r], [x0, y0 + r]]
    };
    let k = r * 0.3;
    m.loft(&[(ring(r), lo[2]), (ring(k), lo[2] + k), (ring(0.0), lo[2] + r), (ring(0.0), hi[2] - r), (ring(k), hi[2] - k), (ring(r), hi[2])], mat);
}

fn cube(m: &mut Mesh, lo: [f32; 3], hi: [f32; 3], mat: u8) {
    m.with(mat, |m| m.cuboid(lo, hi));
}

fn rod(m: &mut Mesh, x: f32, y: f32, r: f32, z0: f32, z1: f32, mat: u8) {
    m.with(mat, |m| m.cylinder(x, y, r, z0, z1, 16));
}

/// でこぼこのある球。葉の塊に使う。
fn blob(m: &mut Mesh, c: [f32; 3], r: [f32; 3], seed: u32, mat: u8) {
    let (rings, seg) = (11, 18);
    let bump = |i: usize, j: usize| {
        let h = (i as u32 * 73_856_093) ^ ((j % seg) as u32 * 19_349_663) ^ (seed * 83_492_791);
        0.86 + (h.wrapping_mul(2_654_435_761) >> 24) as f32 / 255.0 * 0.28
    };
    let mut layers = vec![];
    for i in 0..=rings {
        let a = PI * (i as f32 + 0.5) / (rings as f32 + 1.0) - PI / 2.0;
        let ring = (0..seg)
            .map(|j| {
                let t = j as f32 / seg as f32 * TAU;
                let k = bump(i, j) * a.cos();
                [c[0] + r[0] * k * t.cos(), c[1] + r[1] * k * t.sin()]
            })
            .collect();
        layers.push((ring, c[2] + r[2] * a.sin()));
    }
    m.loft(&layers, mat);
}

/// 部品の形状。必ず寸法どおりの直方体に収まる。
pub fn build(part: Part, sx: f32, sy: f32, sz: f32) -> Mesh {
    let mut m = Mesh::default();
    let (x, y) = (sx / 2.0, sy / 2.0);
    // 下端を 0 として作り、最後に中心へ移す
    shape(&mut m, part, x, y, sz);
    let (lo, hi) = m.bounds();
    let (c, h) = ((lo + hi) / 2.0, (hi - lo) / 2.0);
    let k = glam::Vec3::new(x, y, sz / 2.0) / h.max(glam::Vec3::splat(1e-6));
    for p in &mut m.pos {
        *p = ((glam::Vec3::from(*p) - c) * k).into();
    }
    m
}

fn shape(m: &mut Mesh, part: Part, x: f32, y: f32, h: f32) {
    match part {
        Part::Desk => {
            soft(m, [-x, -y, h - 0.03], [x, y, h], 0.006, WOOD);
            for s in [-1.0, 1.0] {
                let e = s * (x - 0.05);
                cube(m, [e - 0.02, -y + 0.05, 0.0], [e + 0.02, y - 0.05, h - 0.03], FRAME);
            }
            cube(m, [-x + 0.07, y - 0.08, h * 0.45], [x - 0.07, y - 0.06, h - 0.03], FRAME);
            soft(m, [x - 0.47, -y + 0.06, 0.1], [x - 0.09, y - 0.1, h - 0.05], 0.008, WHITE);
        }
        Part::OfficeChair => {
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
        Part::Table => {
            soft(m, [-x, -y, h - 0.035], [x, y, h], 0.01, WOOD);
            for (i, j) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                let (a, b) = (i * (x - 0.07), j * (y - 0.07));
                cube(m, [a - 0.03, b - 0.03, 0.0], [a + 0.03, b + 0.03, h - 0.035], WOOD);
            }
            cube(m, [-x + 0.1, -y + 0.06, h - 0.1], [x - 0.1, -y + 0.08, h - 0.035], WOOD);
            cube(m, [-x + 0.1, y - 0.08, h - 0.1], [x - 0.1, y - 0.06, h - 0.035], WOOD);
        }
        Part::DiningChair => {
            let seat = h * 0.55;
            soft(m, [-x, -y, seat - 0.04], [x, y - 0.04, seat], 0.015, CLOTH);
            for i in [-1.0, 1.0] {
                let a = i * (x - 0.025);
                cube(m, [a - 0.018, -y + 0.01, 0.0], [a + 0.018, -y + 0.046, seat - 0.04], WOOD);
                cube(m, [a - 0.018, y - 0.046, 0.0], [a + 0.018, y - 0.01, h], WOOD);
            }
            soft(m, [-x + 0.04, y - 0.04, h - 0.2], [x - 0.04, y - 0.015, h - 0.02], 0.008, WOOD);
        }
        Part::Sofa => {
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
        Part::Bed => {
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
        Part::Shelf => {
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
        Part::Closet => {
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
        Part::TvBoard => {
            let b = 0.42f32.min(h * 0.45);
            soft(m, [-x, -y, 0.06], [x, y, b], 0.006, WOOD);
            cube(m, [-x + 0.05, -y + 0.05, 0.0], [x - 0.05, y - 0.03, 0.07], DARK);
            let w = (x * 0.9).min((h - b) * 0.98);
            soft(m, [-w, -0.02, b + 0.06], [w, 0.02, h], 0.006, DARK);
            cube(m, [-w + 0.012, -0.022, b + 0.075], [w - 0.012, -0.019, h - 0.012], SCREEN);
            cube(m, [-0.15, -0.1, b], [0.15, 0.1, b + 0.012], DARK);
            cube(m, [-0.03, -0.015, b], [0.03, 0.015, b + 0.08], DARK);
        }
        Part::Kitchen => {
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
        Part::Fridge => {
            soft(m, [-x, -y + 0.05, 0.03], [x, y, h], 0.012, WHITE);
            cube(m, [-x + 0.03, -y + 0.08, 0.0], [x - 0.03, y - 0.03, 0.04], DARK);
            for (z0, z1) in [(0.05, h * 0.24), (h * 0.245, h * 0.44), (h * 0.445, h - 0.006)] {
                soft(m, [-x + 0.004, -y + 0.012, z0], [x - 0.004, -y + 0.049, z1], 0.01, WHITE);
                cube(m, [-x + 0.03, -y, z1 - 0.045], [x - 0.03, -y + 0.013, z1 - 0.03], CHROME);
            }
        }
        Part::WashStand => {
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
        Part::Toilet => {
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
        Part::Bath => {
            m.with(CERAMIC, |m| m.basin([-x, -y, 0.0], [x, y, h], [-x + 0.09, -y + 0.09], [x - 0.09, y - 0.09], h - 0.08));
        }
        Part::Washer => {
            soft(m, [-x, -y + 0.02, 0.03], [x, y, h - 0.02], 0.02, WHITE);
            cube(m, [-x + 0.04, -y + 0.06, 0.0], [x - 0.04, y - 0.04, 0.04], DARK);
            soft(m, [-x + 0.03, -y + 0.05, h - 0.021], [x - 0.03, y - 0.15, h], 0.01, SCREEN);
            cube(m, [-x + 0.06, -y, h * 0.86], [x - 0.06, -y + 0.021, h * 0.93], DARK);
        }
        Part::AirCon => {
            soft(m, [-x, -y, 0.03], [x, y, h], 0.035, WHITE);
            cube(m, [-x + 0.04, -y + 0.02, 0.0], [x - 0.04, y - 0.05, 0.031], WHITE);
            cube(m, [-x + 0.05, -y + 0.03, -0.004], [x - 0.05, -y + 0.09, 0.001], DARK);
        }
        Part::Downlight => {
            m.with(WHITE, |m| m.prism(&circle(0.0, 0.0, x, 28), &[circle(0.0, 0.0, x * 0.82, 28)], 0.0, 0.006));
            m.with(WHITE, |m| m.prism(&circle(0.0, 0.0, x * 0.9, 28), &[circle(0.0, 0.0, x * 0.82, 28)], 0.0061, h));
            m.with(LAMP, |m| m.cylinder(0.0, 0.0, x * 0.8, h * 0.35, h * 0.6, 28));
        }
        Part::Pendant => {
            let shade = (x * 1.1).min(h * 0.5);
            rod(m, 0.0, 0.0, 0.05, h - 0.03, h, DARK);
            rod(m, 0.0, 0.0, 0.004, shade * 0.9, h - 0.02, DARK);
            let ring = |r: f32| circle(0.0, 0.0, r, 32);
            // 下が開いた笠：外側と内側の面でできた薄い板
            m.shell(&[(ring(x), 0.0), (ring(x * 0.86), shade * 0.45), (ring(x * 0.5), shade * 0.8), (ring(x * 0.14), shade)], 0.006, DARK);
            blob(m, [0.0, 0.0, shade * 0.42], [x * 0.28, x * 0.28, x * 0.28], 0, LAMP);
        }
        Part::CeilingLight => {
            let ring = |r: f32| circle(0.0, 0.0, x * r, 40);
            m.loft(&[(ring(0.72), 0.0), (ring(0.93), h * 0.12), (ring(1.0), h * 0.4), (ring(1.0), h * 0.72)], LAMP);
            m.with(WHITE, |m| m.cylinder(0.0, 0.0, x * 0.9, h * 0.721, h, 40));
        }
        Part::Elevator => {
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
        Part::Tree => {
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
        Part::Conifer => {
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
        Part::Shrub => {
            blob(m, [0.0, 0.0, h * 0.48], [x * 0.8, y * 0.8, h * 0.48], 3, LEAF);
            for i in 0..5 {
                let a = i as f32 / 5.0 * TAU;
                blob(m, [a.cos() * x * 0.45, a.sin() * y * 0.45, h * 0.4], [x * 0.5, y * 0.5, h * 0.38], i + 7, LEAF);
            }
        }
        Part::PotPlant => {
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
        Part::Car => {
            // 長さ方向を y とし、横から見た輪郭を幅方向に押し出す。-y が前。
            let side = |k: f32| -> Vec<P2> {
                [[-1.0, 0.24], [-0.98, 0.45], [-0.55, 0.56], [-0.28, 0.6], [0.9, 0.62], [0.99, 0.5], [1.0, 0.26], [0.9, 0.17], [-0.9, 0.17]]
                    .map(|p| [p[0] * (y - (1.0 - k) * 0.05), p[1] * h]).to_vec()
            };
            let cabin = |k: f32| -> Vec<P2> {
                [[-0.42, 0.58], [-0.1, 0.96], [0.1, 1.0], [0.5, 0.97], [0.86, 0.6]].map(|p| [(0.2 + (p[0] - 0.2) * k) * y, (0.58 + (p[1] - 0.58) * k) * h]).to_vec()
            };
            m.across(&[(side(0.0), -x), (side(1.0), -x + 0.05), (side(1.0), x - 0.05), (side(0.0), x)], CAR);
            m.across(&[(cabin(0.93), -x + 0.17), (cabin(0.99), -x + 0.1), (cabin(0.99), x - 0.1), (cabin(0.93), x - 0.17)], SCREEN);
            m.across(&[(cabin(1.0).into_iter().map(|p| [p[0] * 0.6 + 0.09 * y, p[1]]).filter(|p| p[1] > h * 0.8).collect(), -x + 0.13), (cabin(1.0).into_iter().map(|p| [p[0] * 0.6 + 0.09 * y, p[1]]).filter(|p| p[1] > h * 0.8).collect(), x - 0.13)], CAR);
            let r = 0.31f32.min(h * 0.23);
            for (i, j) in [(-1.0, -0.62), (1.0, -0.62), (1.0, 0.62), (-1.0, 0.62)] {
                let ring = |k: f32| circle(j * y, r, r * k, 24);
                let (a, b) = if i < 0.0 { (-x + 0.002, -x + 0.2) } else { (x - 0.2, x - 0.002) };
                m.across(&[(ring(1.0), a), (ring(1.0), b)], RUBBER);
                let (a, b) = if i < 0.0 { (-x - 0.004, -x + 0.05) } else { (x - 0.05, x + 0.004) };
                m.across(&[(ring(0.62), a), (ring(0.62), b)], CHROME);
            }
            for i in [-1.0, 1.0] {
                let e = i * (x - 0.22);
                cube(m, [e - 0.14, -y - 0.002, h * 0.4], [e + 0.14, -y + 0.1, h * 0.46], WHITE);
                cube(m, [e - 0.12, y - 0.1, h * 0.45], [e + 0.12, y + 0.001, h * 0.52], DOOR);
            }
        }
        Part::Person => {
            let k = h / 1.7;
            let oval = |rx: f32, ry: f32, cx: f32| -> Vec<P2> {
                (0..18).map(|i| i as f32 / 18.0 * TAU).map(|a| [cx * k + rx * k * a.cos(), ry * k * a.sin()]).collect()
            };
            for s in [-1.0, 1.0] {
                m.loft(&[(oval(0.045, 0.11, s * 0.09), 0.0), (oval(0.05, 0.06, s * 0.09), 0.09 * k), (oval(0.062, 0.07, s * 0.085), 0.45 * k), (oval(0.085, 0.09, s * 0.08), 0.85 * k)], FIGURE);
                m.loft(&[(oval(0.04, 0.045, s * 0.235), 0.72 * k), (oval(0.045, 0.05, s * 0.225), 1.05 * k), (oval(0.055, 0.06, s * 0.2), 1.38 * k)], FIGURE);
            }
            m.loft(&[(oval(0.165, 0.11, 0.0), 0.78 * k), (oval(0.14, 0.1, 0.0), 1.05 * k), (oval(0.2, 0.12, 0.0), 1.36 * k), (oval(0.06, 0.06, 0.0), 1.45 * k), (oval(0.052, 0.055, 0.0), 1.51 * k)], FIGURE);
            m.loft(&[(oval(0.04, 0.05, 0.0), 1.465 * k), (oval(0.075, 0.09, 0.0), 1.52 * k), (oval(0.08, 0.1, 0.0), 1.6 * k), (oval(0.05, 0.065, 0.0), 1.68 * k), (oval(0.015, 0.02, 0.0), 1.7 * k)], FIGURE);
        }
        Part::Bench => {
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
        Part::Fence => {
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
        Part::Mirror => {
            cube(m, [-x, -y + 0.004, 0.0], [x, y, h], FRAME);
            cube(m, [-x + 0.012, -y, 0.012], [x - 0.012, -y + 0.0041, h - 0.012], MIRROR);
        }
        Part::Counter => {
            soft(m, [-x, -y, h - 0.04], [x, y, h], 0.006, WOOD);
            cube(m, [-x + 0.03, -y + 0.12, 0.0], [x - 0.03, -y + 0.15, h - 0.04], WHITE);
            for s in [-x + 0.03, 0.0, x - 0.06] {
                cube(m, [s, -y + 0.15, 0.0], [s + 0.03, y - 0.02, h - 0.04], WHITE);
            }
            cube(m, [-x + 0.06, -y + 0.15, h * 0.5], [x - 0.06, y - 0.05, h * 0.5 + 0.02], WHITE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_order_matches_enum() {
        for (i, p) in PARTS.iter().enumerate() {
            assert_eq!(p.part as usize, i, "{}", p.name);
            assert!(p.group < GROUPS.len());
        }
    }

    #[test]
    fn parts_are_closed_and_fit_their_size() {
        for p in &PARTS {
            for k in [1.0, 0.8, 1.5] {
                let s = p.size.map(|v| (v * k / 1000.0) as f32);
                let m = build(p.part, s[0], s[1], s[2]);
                assert_eq!(m.pos.len(), m.mat.len(), "{}", p.name);
                let (lo, hi) = m.bounds();
                let half = glam::Vec3::from(s) / 2.0;
                assert!((hi - half).abs().max_element() < 1e-4 && (lo + half).abs().max_element() < 1e-4, "{}", p.name);
                assert!(m.volume() > 0.0, "{} の面が内向き", p.name);
                let mut edges = std::collections::HashMap::<(u32, u32), i32>::new();
                for t in m.idx.chunks_exact(3) {
                    for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                        *edges.entry((a.min(b), a.max(b))).or_default() += if a < b { 1 } else { -1 };
                    }
                }
                let open: Vec<_> = edges.iter().filter(|e| *e.1 != 0).map(|(k, v)| (m.pos[k.0 as usize], m.pos[k.1 as usize], m.mat[k.0 as usize], *v)).take(4).collect();
                assert!(open.is_empty(), "{} に隙間がある: {open:?}", p.name);
                assert!(m.triangles() < 8000, "{}: {} 三角形", p.name, m.triangles());
            }
        }
    }
}
