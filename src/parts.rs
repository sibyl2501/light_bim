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
    MeetingTable,
    Armchair,
    DoubleBed,
    Cupboard,
    ShoeBox,
    Locker,
    Stool,
    Island,
    Urinal,
    Booth,
    WashCounter,
    Hydrant,
    Condenser,
    Cubicle,
    Tank,
    Solar,
    Escalator,
    Bracket,
    Bollard,
    Parking,
    Gate,
    Ramp,
    Vending,
    Hedge,
    Clump,
    Stepping,
    Curtain,
    Blind,
    Canopy,
    Bicycle,
    BasePlate,
    Splice,
    Van,
    Walker,
    Woman,
    OaDesk,
    Painting,
    Sculpture,
    StreetLamp,
    Planter,
    City,
    Mailbox,
    Dish,
    Panel,
    Rock,
    Reeds,
    Flowers,
    Maple,
    Cherry,
    Pine,
    Lantern,
    Parasol,
    Pew,
    Bookcase,
    Lounge,
    FloorLamp,
    Globe,
    Candles,
    Vase,
    Piano,
    FirePit,
    DeskLamp,
}

/// 部品の分類
pub const GROUPS: [&str; 7] = ["家具", "水まわり", "設備・照明", "外構・植栽", "人・車", "窓まわり", "構造金物"];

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

pub const PARTS: [Info; 92] = [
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
    info(Part::MeetingTable, "会議テーブル", 0, [2400.0, 1200.0, 720.0], 0.0, false),
    info(Part::Armchair, "ひとり掛けソファ", 0, [800.0, 800.0, 760.0], 0.0, false),
    info(Part::DoubleBed, "ダブルベッド", 0, [1500.0, 2050.0, 850.0], 0.0, true),
    info(Part::Cupboard, "食器棚", 0, [900.0, 450.0, 1900.0], 0.0, true),
    info(Part::ShoeBox, "靴箱", 0, [1200.0, 380.0, 1000.0], 0.0, true),
    info(Part::Locker, "ロッカー", 0, [900.0, 500.0, 1800.0], 0.0, true),
    info(Part::Stool, "スツール", 0, [380.0, 380.0, 650.0], 0.0, false),
    info(Part::Island, "アイランドキッチン", 1, [2400.0, 950.0, 850.0], 0.0, false),
    info(Part::Urinal, "小便器", 1, [400.0, 400.0, 900.0], 0.0, true),
    info(Part::Booth, "トイレブース", 1, [950.0, 1500.0, 2000.0], 0.0, true),
    info(Part::WashCounter, "洗面カウンター", 1, [2400.0, 550.0, 850.0], 0.0, true),
    info(Part::Hydrant, "消火栓箱", 2, [750.0, 230.0, 1300.0], 0.0, true),
    info(Part::Condenser, "室外機", 2, [800.0, 320.0, 700.0], 0.0, true),
    info(Part::Cubicle, "キュービクル", 2, [2500.0, 1500.0, 2300.0], 0.0, false),
    info(Part::Tank, "受水槽", 2, [3000.0, 2000.0, 2700.0], 0.0, false),
    info(Part::Solar, "太陽光パネル", 2, [1700.0, 1100.0, 300.0], 0.0, false),
    info(Part::Escalator, "エスカレーター", 2, [1600.0, 11000.0, 5000.0], 0.0, false),
    info(Part::Bracket, "ブラケットライト", 2, [140.0, 180.0, 240.0], 1800.0, true),
    info(Part::Bollard, "庭園灯", 3, [180.0, 180.0, 800.0], 0.0, false),
    info(Part::Parking, "駐車区画", 3, [2500.0, 5000.0, 100.0], 0.0, false),
    info(Part::Gate, "門扉", 3, [1800.0, 100.0, 1200.0], 0.0, false),
    info(Part::Ramp, "スロープ", 3, [1200.0, 3600.0, 1100.0], 0.0, false),
    info(Part::Vending, "自動販売機", 3, [1000.0, 700.0, 1830.0], 0.0, true),
    info(Part::Hedge, "生垣", 3, [2000.0, 600.0, 1500.0], 0.0, false),
    info(Part::Clump, "株立ちの木", 3, [2600.0, 2600.0, 4200.0], 0.0, false),
    info(Part::Stepping, "飛石", 3, [550.0, 420.0, 50.0], 0.0, false),
    info(Part::Curtain, "カーテン", 5, [1900.0, 120.0, 2150.0], 30.0, true),
    info(Part::Blind, "ブラインド", 5, [1650.0, 60.0, 1200.0], 900.0, true),
    info(Part::Canopy, "庇", 5, [1800.0, 900.0, 300.0], 2200.0, true),
    info(Part::Bicycle, "自転車", 4, [560.0, 1750.0, 1050.0], 0.0, false),
    info(Part::BasePlate, "柱脚", 6, [800.0, 800.0, 260.0], 0.0, false),
    info(Part::Splice, "梁継手", 6, [700.0, 300.0, 724.0], 0.0, false),
    info(Part::Van, "ワゴン車", 4, [1700.0, 4700.0, 1850.0], 0.0, false),
    info(Part::Walker, "人物 歩く", 4, [560.0, 760.0, 1720.0], 0.0, false),
    info(Part::Woman, "人物 女性", 4, [480.0, 560.0, 1620.0], 0.0, false),
    info(Part::OaDesk, "事務机 PC付き", 0, [1400.0, 700.0, 1180.0], 0.0, true),
    info(Part::Painting, "絵画", 0, [1400.0, 50.0, 1000.0], 1100.0, true),
    info(Part::Sculpture, "彫刻", 0, [900.0, 900.0, 2100.0], 0.0, false),
    info(Part::StreetLamp, "街路灯", 3, [260.0, 1500.0, 5000.0], 0.0, false),
    info(Part::Planter, "植栽の鉢", 3, [1600.0, 600.0, 1100.0], 0.0, false),
    info(Part::City, "周辺の建物", 3, [16000.0, 14000.0, 24000.0], 0.0, false),
    info(Part::Mailbox, "郵便受け", 3, [360.0, 220.0, 1250.0], 0.0, false),
    info(Part::Dish, "食卓の上の物", 0, [1100.0, 700.0, 420.0], 720.0, false),
    info(Part::Panel, "照明パネル", 2, [600.0, 600.0, 50.0], 2350.0, false),
    info(Part::Rock, "景石", 3, [1400.0, 1000.0, 800.0], 0.0, false),
    info(Part::Reeds, "穂のある草", 3, [1100.0, 1100.0, 1400.0], 0.0, false),
    info(Part::Flowers, "草花", 3, [900.0, 900.0, 450.0], 0.0, false),
    info(Part::Maple, "もみじ", 3, [4200.0, 4200.0, 4600.0], 0.0, false),
    info(Part::Cherry, "桜", 3, [6500.0, 6500.0, 6200.0], 0.0, false),
    info(Part::Pine, "松", 3, [4200.0, 3600.0, 5000.0], 0.0, false),
    info(Part::Lantern, "行灯", 3, [260.0, 260.0, 520.0], 0.0, false),
    info(Part::Parasol, "日傘と机", 3, [2600.0, 2600.0, 2500.0], 0.0, false),
    info(Part::Pew, "長椅子 背付き", 0, [2400.0, 560.0, 860.0], 0.0, false),
    info(Part::Bookcase, "書架 両面", 0, [1800.0, 600.0, 2100.0], 0.0, false),
    info(Part::Lounge, "ラウンジチェア", 0, [820.0, 880.0, 880.0], 0.0, false),
    info(Part::FloorLamp, "フロアランプ", 2, [420.0, 390.0, 1550.0], 0.0, false),
    info(Part::Globe, "球形ペンダント", 2, [400.0, 400.0, 1200.0], 1500.0, false),
    info(Part::Candles, "燭台", 2, [340.0, 260.0, 1300.0], 0.0, false),
    info(Part::Vase, "花瓶と枝", 0, [700.0, 700.0, 1200.0], 0.0, false),
    info(Part::Piano, "グランドピアノ", 0, [1480.0, 1850.0, 1650.0], 0.0, false),
    info(Part::FirePit, "焚き火台", 3, [900.0, 900.0, 500.0], 0.0, false),
    info(Part::DeskLamp, "卓上ランプ", 2, [280.0, 280.0, 430.0], 720.0, false),
];

impl Part {
    pub fn info(self) -> &'static Info {
        &PARTS[self as usize]
    }
    pub fn from_u8(v: u8) -> Option<Part> {
        PARTS.get(v as usize).map(|p| p.part)
    }
    /// 主な部分の素材。符号の仕上げか色を変えると、この部分の見た目が変わる。
    pub fn main(self) -> Option<u8> {
        Some(match self {
            Part::Car | Part::Van => CAR,
            Part::Sofa | Part::Armchair | Part::OfficeChair | Part::DiningChair | Part::Bed | Part::DoubleBed | Part::Stool => CLOTH,
            Part::Person | Part::Walker | Part::Woman => CLOTH,
            Part::Curtain => LINEN,
            Part::Desk | Part::Table | Part::MeetingTable | Part::Shelf | Part::TvBoard | Part::ShoeBox | Part::Bench | Part::Fence => WOOD,
            Part::Closet | Part::Kitchen | Part::Island | Part::Cupboard | Part::Locker | Part::Booth => WHITE,
            Part::Sculpture => CERAMIC,
            Part::City => LINEN,
            Part::Canopy => DARK,
            Part::Pew | Part::Bookcase => WOOD,
            Part::Lounge => CLOTH,
            Part::Parasol => LINEN,
            Part::Rock => ROCK,
            Part::FirePit => DARK,
            Part::Piano => DARK,
            Part::DeskLamp => FRAME_BRONZE,
            _ => return None,
        })
    }

    /// 光る部品なら、光の強さ（W/sr/m² に相当する相対値）
    pub fn light(self) -> bool {
        matches!(self, Part::Downlight | Part::Pendant | Part::CeilingLight | Part::Bracket | Part::Bollard | Part::StreetLamp | Part::Panel
            | Part::Lantern | Part::FloorLamp | Part::Globe | Part::Candles | Part::FirePit | Part::DeskLamp)
    }
}

/// 角を落とした直方体。クッションや家電の柔らかい角に使う。
pub(crate) fn soft(m: &mut Mesh, lo: [f32; 3], hi: [f32; 3], r: f32, mat: u8) {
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

/// 正面（-y）を向いた輪の形の格子。a が外、b が内の輪郭 (x, z)。
fn grille(m: &mut Mesh, a: &[P2], b: &[P2], y0: f32, y1: f32) {
    m.with(DARK, |m| m.ring_plate(a, b, y0, y1));
}

/// 横（x）を向いた輪。a が外、b が内の輪郭 (y, z)。
fn grille_x(m: &mut Mesh, a: &[P2], b: &[P2], x0: f32, x1: f32, mat: u8) {
    m.with(mat, |m| {
        let from = m.pos.len();
        let tri = m.idx.len();
        m.ring_plate(a, b, x0, x1);
        // x と y を入れ替えると裏返るので、面の向きも戻す
        m.pos[from..].iter_mut().for_each(|p| p.swap(0, 1));
        m.idx[tri..].chunks_exact_mut(3).for_each(|t| t.swap(1, 2));
    });
}

pub(crate) fn cube(m: &mut Mesh, lo: [f32; 3], hi: [f32; 3], mat: u8) {
    m.with(mat, |m| m.cuboid(lo, hi));
}

pub(crate) fn rod(m: &mut Mesh, x: f32, y: f32, r: f32, z0: f32, z1: f32, mat: u8) {
    m.with(mat, |m| m.cylinder(x, y, r, z0, z1, 16));
}

/// 角を丸めた長方形の輪郭
fn round_rect(x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> Vec<P2> {
    let r = r.min((x1 - x0) / 2.0).min((y1 - y0) / 2.0);
    let mut out = vec![];
    for (k, (cx, cy)) in [(x1 - r, y1 - r), (x0 + r, y1 - r), (x0 + r, y0 + r), (x1 - r, y0 + r)].into_iter().enumerate() {
        for i in 0..=5 {
            let a = (k as f32 + i as f32 / 5.0) * PI / 2.0;
            out.push([cx + r * a.cos(), cy + r * a.sin()]);
        }
    }
    out
}

/// 点を通る滑らかな曲線（両端を含む）
fn curve(p: &[P2], n: usize) -> Vec<P2> {
    let at = |i: isize| p[i.clamp(0, p.len() as isize - 1) as usize];
    let mut out = vec![];
    for i in 0..p.len() - 1 {
        let (a, b, c, d) = (at(i as isize - 1), at(i as isize), at(i as isize + 1), at(i as isize + 2));
        for k in 0..n {
            let t = k as f32 / n as f32;
            out.push([0, 1].map(|j| 0.5 * (2.0 * b[j] + (c[j] - a[j]) * t + (2.0 * a[j] - 5.0 * b[j] + 4.0 * c[j] - d[j]) * t * t + (3.0 * b[j] - a[j] - 3.0 * c[j] + d[j]) * t * t * t)));
        }
    }
    out.push(p[p.len() - 1]);
    out
}

/// 乗用車とワゴン車。長さ方向が y で、-y が前。
fn car(m: &mut Mesh, part: Part, x: f32, y: f32, h: f32) {
    let van = part == Part::Van;
    let wheel = (h * 0.225).min(y * 0.16);
    let (front, rear) = (-y * 0.62, y * 0.60);
    // 横から見た車体の上の線：前から後ろへ、ボンネット、窓の下端、トランク
    let hood = if van { 0.60 } else { 0.56 };
    let line = curve(&[[-0.995, 0.30], [-0.985, 0.43], [-0.90, 0.51], [-0.55, hood], [-0.30, 0.61], [0.30, 0.63], [0.75, 0.635], [0.95, 0.60], [0.995, 0.46], [0.985, 0.30]], 5);
    let mut side: Vec<P2> = line.iter().map(|p| [p[0] * y, p[1] * h]).collect();
    // 下の線には、車輪の収まる切り欠きを付ける
    let arch = |c: f32| (0..=8).map(move |i| i as f32 / 8.0 * PI).map(move |a| [c + (wheel * 1.18) * a.cos(), wheel * 0.95 + (wheel * 1.16) * a.sin()]);
    side.push([y * 0.93, h * 0.15]);
    side.extend(arch(rear).filter(|p| p[1] > h * 0.15));
    side.extend(arch(front).filter(|p| p[1] > h * 0.15));
    side.push([-y * 0.93, h * 0.15]);
    let mid = h * 0.42;
    let at = |k: f32| -> Vec<P2> { side.iter().map(|p| [p[0] * (0.965 + 0.035 * k), mid + (p[1] - mid) * (0.90 + 0.10 * k)]).collect() };
    m.across(&[(at(0.0), -x), (at(0.6), -x + 0.03), (at(0.92), -x + 0.10), (at(1.0), -x + 0.22), (at(1.0), x - 0.22), (at(0.92), x - 0.10), (at(0.6), x - 0.03), (at(0.0), x)], CAR);
    cube(m, [-x + 0.12, -y * 0.9, h * 0.12], [x - 0.12, y * 0.9, h * 0.32], DARK);
    // 客室：窓の下端から屋根まで、少しずつ細くする
    let (belt, top) = (h * 0.60, h);
    let (f0, f1, r0, r1) = if van { (-0.50, -0.14, 0.93, 0.86) } else { (-0.40, -0.02, 0.76, 0.44) };
    let ring = |t: f32, grow: f32| {
        let inset = 0.05 + 0.13 * t - grow;
        round_rect(-x + inset, (f0 + (f1 - f0) * t) * y - grow, x - inset, (r0 + (r1 - r0) * t) * y + grow, 0.16)
    };
    let z = |t: f32| belt + (top - belt) * t;
    m.loft(&[(ring(0.0, 0.0), z(0.0) - 0.04), (ring(0.45, 0.0), z(0.45)), (ring(0.90, 0.0), z(0.90))], SCREEN);
    m.loft(&[(ring(0.86, 0.008), z(0.86)), (ring(0.93, 0.004), z(0.95)), (ring(1.0, -0.05), z(0.99)), (ring(1.0, -0.22), z(1.0))], CAR);
    // 窓の間の柱
    for s in [-1.0, 1.0] {
        for (a, b) in if van { vec![(0.02, 0.10), (0.48, 0.50)] } else { vec![(0.20, 0.20)] } {
            let (p, q) = ([s * (x - 0.045), a * y, z(0.0)], [s * (x - 0.165), b * y, z(0.88)]);
            m.with(DARK, |m| m.bar(p, q, 0.022));
        }
        for (a, b, c, d) in [(f0, f1, 0.0, 0.88), (r0, r1, 0.0, 0.88)] {
            let k = if a < 0.0 { 0.07 } else { -0.07 };
            let (p, q) = ([s * (x - 0.075), a * y + k, z(c)], [s * (x - 0.19), (a + (b - a) * d) * y + k, z(d)]);
            m.with(CAR, |m| m.bar(p, q, 0.03));
        }
        // 鏡、取っ手、灯火
        soft(m, [s * (x - 0.02) - 0.07, f0 * y * 0.72 - 0.05, belt], [s * (x - 0.02) + 0.07, f0 * y * 0.72 + 0.06, belt + 0.11], 0.03, CAR);
        for v in [-0.02, 0.36] {
            cube(m, [s * x - 0.012, v * y, h * 0.53], [s * x + 0.004, v * y + 0.13, h * 0.545], CHROME);
        }
        let e = s * (x - 0.21);
        soft(m, [e - 0.17, -y * 0.985, h * 0.40], [e + 0.17, -y * 0.93, h * 0.47], 0.02, WHITE);
        soft(m, [e - 0.15, y * 0.94, h * 0.46], [e + 0.15, y * 0.995, h * 0.55], 0.02, RED);
    }
    soft(m, [-x * 0.5, -y, h * 0.24], [x * 0.5, -y * 0.96, h * 0.36], 0.02, DARK);
    cube(m, [-0.17, -y - 0.002, h * 0.27], [0.17, -y + 0.01, h * 0.33], PAPER);
    cube(m, [-0.17, y - 0.02, h * 0.35], [0.17, y, h * 0.42], PAPER);
    for c in [front, rear] {
        for s in [-1.0, 1.0] {
            let tire = |k: f32| circle(c, wheel, wheel * k, 28);
            let (a, b) = if s < 0.0 { (-x + 0.015, -x + 0.21) } else { (x - 0.21, x - 0.015) };
            m.across(&[(tire(0.93), a), (tire(1.0), a + 0.025), (tire(1.0), b - 0.025), (tire(0.93), b)], RUBBER);
            let (a, b) = if s < 0.0 { (-x + 0.008, -x + 0.05) } else { (x - 0.05, x - 0.008) };
            m.across(&[(tire(0.64), a), (tire(0.64), b)], CHROME);
            for i in 0..5 {
                let t = (i as f32 / 5.0 + 0.1) * TAU;
                let (u, v) = (c + t.cos() * wheel * 0.36, wheel + t.sin() * wheel * 0.36);
                let (a, b) = if s < 0.0 { (-x + 0.004, -x + 0.02) } else { (x - 0.02, x - 0.004) };
                m.across(&[(circle(u, v, wheel * 0.12, 10), a), (circle(u, v, wheel * 0.12, 10), b)], DARK);
            }
        }
    }
}

/// 立っている人と歩いている人。stride は歩幅の半分（m）。
fn person(m: &mut Mesh, h: f32, stride: f32, skirt: bool) {
    let k = h / 1.7;
    let oval = |rx: f32, ry: f32, cx: f32, cy: f32| -> Vec<P2> {
        (0..20).map(|i| i as f32 / 20.0 * TAU).map(|a| [cx * k + rx * k * a.cos(), cy * k + ry * k * a.sin()]).collect()
    };
    let slim = if skirt { 0.88 } else { 1.0 };
    for s in [-1.0f32, 1.0] {
        let step = |z: f32| s * stride * (1.0 - z / 0.86).max(0.0);
        let legs = if skirt { SKIN } else { DENIM };
        // 靴、脚
        let f = step(0.03);
        m.loft(&[(oval(0.046, 0.125, s * 0.085, f - 0.035), 0.0), (oval(0.048, 0.125, s * 0.085, f - 0.035), 0.035 * k), (oval(0.040, 0.07, s * 0.085, f), 0.085 * k)], DARK);
        let leg = |z: f32, r: f32| (oval(r * slim, r * 1.08 * slim, s * (0.085 - 0.005 * z), step(z)), z * k);
        m.loft(&[leg(0.06, 0.042), leg(0.12, 0.045), leg(0.30, 0.060), leg(0.45, 0.056), leg(0.52, 0.060), leg(0.70, 0.078), leg(0.86, 0.088)], legs);
        // 腕：脚と逆に振る
        let swing = |z: f32| s * stride * 0.7 * ((1.38 - z) / 0.6).max(0.0) + 0.01;
        let arm = |z: f32, r: f32, x: f32| (oval(r * slim, r * 1.1 * slim, s * x * slim, swing(z)), z * k);
        m.loft(&[arm(0.92, 0.030, 0.250), arm(1.05, 0.036, 0.246), arm(1.16, 0.040, 0.236), arm(1.30, 0.050, 0.212), arm(1.385, 0.048, 0.180)], CLOTH);
        m.loft(&[arm(0.76, 0.018, 0.248), arm(0.80, 0.034, 0.250), arm(0.86, 0.032, 0.252), arm(0.93, 0.026, 0.250)], SKIN);
    }
    let body = |z: f32, rx: f32, ry: f32| (oval(rx * slim, ry * slim, 0.0, 0.0), z * k);
    if skirt {
        m.loft(&[body(0.50, 0.215, 0.175), body(0.70, 0.195, 0.155), body(0.90, 0.172, 0.125), body(1.02, 0.135, 0.100)], DENIM);
        m.loft(&[body(0.98, 0.142, 0.105), body(1.10, 0.135, 0.098), body(1.25, 0.168, 0.118), body(1.36, 0.185, 0.105), body(1.42, 0.120, 0.080), body(1.45, 0.062, 0.058)], CLOTH);
    } else {
        m.loft(&[body(0.80, 0.150, 0.110), body(0.90, 0.168, 0.118), body(0.96, 0.160, 0.112)], DENIM);
        m.loft(&[body(0.90, 0.176, 0.126), body(1.05, 0.164, 0.116), body(1.20, 0.184, 0.124), body(1.32, 0.200, 0.120), body(1.39, 0.170, 0.095), body(1.43, 0.100, 0.075), body(1.455, 0.062, 0.060)], CLOTH);
    }
    let head = |z: f32, rx: f32, ry: f32, cy: f32| (oval(rx, ry, 0.0, cy), z * k);
    m.loft(&[head(1.42, 0.050, 0.052, 0.0), head(1.475, 0.046, 0.050, -0.004), head(1.495, 0.056, 0.074, -0.016), head(1.53, 0.068, 0.090, -0.012), head(1.58, 0.074, 0.096, -0.006), head(1.63, 0.070, 0.092, -0.002), head(1.67, 0.050, 0.070, 0.0)], SKIN);
    // 髪：頭の後ろと上を覆う
    let low = if skirt { 1.40 } else { 1.53 };
    m.loft(&[head(low, 0.052, 0.040, 0.062), head(1.56, 0.078, 0.066, 0.040), head(1.61, 0.081, 0.090, 0.016), head(1.655, 0.074, 0.092, 0.004), head(1.685, 0.052, 0.068, 0.002), head(1.70, 0.018, 0.024, 0.002)], FRAME_BRONZE);
}

/// でこぼこのある球。葉の塊に使う。
pub(crate) fn blob(m: &mut Mesh, c: [f32; 3], r: [f32; 3], seed: u32, mat: u8) {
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
    if let Some(main) = part.main() {
        // 主な部分は、符号の色で描く
        m.mat.iter_mut().filter(|v| **v == main).for_each(|v| *v = BASE);
    }
    m
}

/// 部品の形。x、y は幅と奥行きの半分、h は高さ（m）。原点は底面の中央で、正面は -y の向き。
/// 続きは fittings.rs にある。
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
        Part::Car | Part::Van => car(m, part, x, y, h),
        Part::Person => person(m, h, 0.0, false),
        Part::Walker => person(m, h, 0.30, false),
        Part::Woman => person(m, h, 0.16, true),
        Part::OaDesk => {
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
        Part::Painting => {
            cube(m, [-x, -y * 0.2, 0.0], [x, y, h], WOOD);
            cube(m, [-x + 0.03, -y * 0.6, 0.03], [x - 0.03, -y * 0.19, h - 0.03], PAPER);
            let e = 0.03 + (x.min(h / 2.0) * 0.16);
            cube(m, [-x + e, -y, e], [x - e, -y * 0.59, h - e], CANVAS);
        }
        Part::Sculpture => {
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
        Part::StreetLamp => {
            m.loft(&[(circle(0.0, y * 0.75, 0.09, 16), 0.0), (circle(0.0, y * 0.75, 0.08, 16), 0.5), (circle(0.0, y * 0.75, 0.045, 16), h - 0.12)], DARK);
            m.with(DARK, |m| m.bar([0.0, y * 0.75, h - 0.14], [0.0, -y * 0.3, h - 0.06], 0.03));
            soft(m, [-x, -y, h - 0.09], [x, -y * 0.2, h], 0.02, DARK);
            cube(m, [-x * 0.8, -y * 0.92, h - 0.1], [x * 0.8, -y * 0.28, h - 0.088], LAMP);
        }
        Part::Planter => {
            let t = 0.04;
            m.with(STONE, |m| m.basin([-x, -y, 0.0], [x, y, h * 0.42], [-x + t, -y + t], [x - t, y - t], 0.08));
            let n = (x * 2.0 / 0.42).round().clamp(1.0, 8.0) as i32;
            for i in 0..n {
                let c = -x + x * 2.0 * (i as f32 + 0.5) / n as f32;
                blob(m, [c, 0.0, h * 0.64], [(x / n as f32) * 1.2, y * 0.95, h * 0.33], i as u32 + 120, LEAF);
            }
        }
        Part::City => {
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
        Part::Panel => {
            m.with(WHITE, |m| m.prism(&[[-x, -y], [x, -y], [x, y], [-x, y]], &[vec![[-x + 0.02, -y + 0.02], [x - 0.02, -y + 0.02], [x - 0.02, y - 0.02], [-x + 0.02, y - 0.02]]], 0.0, h));
            cube(m, [-x + 0.021, -y + 0.021, h * 0.2], [x - 0.021, y - 0.021, h * 0.5], LAMP);
        }
        Part::Mailbox => {
            rod(m, 0.0, 0.0, 0.03, 0.0, h * 0.72, DARK);
            soft(m, [-x, -y, h * 0.7], [x, y, h], 0.012, DARK);
            cube(m, [-x * 0.7, -y - 0.002, h * 0.9], [x * 0.7, -y + 0.004, h * 0.925], CHROME);
        }
        Part::Dish => {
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
        Part::MeetingTable => {
            soft(m, [-x, -y, h - 0.03], [x, y, h], 0.012, WOOD);
            for s in [-1.0, 1.0] {
                let e = s * (x * 0.62);
                cube(m, [e - 0.04, -y * 0.6, 0.03], [e + 0.04, y * 0.6, h - 0.03], DARK);
                cube(m, [e - 0.06, -y * 0.8, 0.0], [e + 0.06, y * 0.8, 0.031], DARK);
            }
            cube(m, [-x * 0.58, -0.03, h - 0.14], [x * 0.58, 0.03, h - 0.031], DARK);
            soft(m, [-0.2, -0.06, h - 0.001], [0.2, 0.06, h + 0.004], 0.002, CHROME);
        }
        Part::Armchair => {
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
        Part::DoubleBed => shape(m, Part::Bed, x, y, h),
        Part::Cupboard => {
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
        Part::ShoeBox => {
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
        Part::Locker => {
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
        Part::Stool => {
            m.loft(&[(circle(0.0, 0.0, x * 0.95, 24), h - 0.05), (circle(0.0, 0.0, x, 24), h - 0.02), (circle(0.0, 0.0, x * 0.94, 24), h)], CLOTH);
            for i in 0..4 {
                let a = (i as f32 + 0.5) / 4.0 * TAU;
                m.with(WOOD, |m| m.bar([a.cos() * x * 0.6, a.sin() * y * 0.6, h - 0.05], [a.cos() * x * 0.92, a.sin() * y * 0.92, 0.0], 0.014));
            }
            m.with(CHROME, |m| m.prism(&circle(0.0, 0.0, x * 0.84, 24), &[circle(0.0, 0.0, x * 0.79, 24)], h * 0.3, h * 0.3 + 0.015));
        }
        Part::Island => {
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
        Part::Urinal => {
            soft(m, [-x, -y + 0.1, h * 0.12], [x, y, h], 0.06, CERAMIC);
            m.with(CERAMIC, |m| m.basin([-x * 0.94, -y, h * 0.1], [x * 0.94, y * 0.2, h * 0.42], [-x * 0.8, -y + 0.03], [x * 0.8, y * 0.05], h * 0.25));
            cube(m, [-x * 0.55, -y + 0.095, h * 0.5], [x * 0.55, -y + 0.102, h * 0.86], WHITE);
            cube(m, [-x * 0.5, 0.0, 0.0], [x * 0.5, y, h * 0.13], CERAMIC);
            cube(m, [-0.03, -y + 0.09, h * 0.9], [0.03, -y + 0.101, h * 0.94], DARK);
        }
        Part::Booth => {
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
        Part::WashCounter => {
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
        Part::Hydrant => {
            cube(m, [-x, -y + 0.004, 0.0], [x, y, h], WHITE);
            cube(m, [-x + 0.04, -y, 0.06], [x - 0.04, -y + 0.0041, h * 0.68], CHROME);
            m.across(&[(circle(-y + 0.01, h * 0.84, 0.05, 20), -0.05), (circle(-y + 0.01, h * 0.84, 0.05, 20), 0.05)], RED);
            cube(m, [x - 0.12, -y - 0.006, h * 0.36], [x - 0.07, -y + 0.001, h * 0.4], DARK);
        }
        Part::Condenser => {
            soft(m, [-x, -y + 0.02, 0.05], [x, y, h], 0.012, WHITE);
            for s in [-x * 0.7, x * 0.6] {
                cube(m, [s, -y + 0.01, 0.0], [s + 0.08, y - 0.005, 0.051], DARK);
            }
            let (c, r) = (-x * 0.2, (h * 0.42).min(x * 0.6));
            let ring = |k: f32| circle(0.0, 0.0, r * k, 32).into_iter().map(|p| [p[0] + c, p[1] + 0.05 + (h - 0.05) / 2.0]).collect::<Vec<P2>>();
            for k in 1..=6 {
                // 送風口の丸い格子
                let (a, b) = (ring(k as f32 / 6.0), ring(k as f32 / 6.0 - 0.05));
                grille(m, &a, &b, -y, -y + 0.021);
            }
            cube(m, [c - r, -y + 0.018, 0.05 + (h - 0.05) / 2.0 - 0.006], [c + r, -y + 0.0205, 0.05 + (h - 0.05) / 2.0 + 0.006], DARK);
        }
        Part::Cubicle => {
            cube(m, [-x + 0.03, -y + 0.05, 0.0], [x - 0.03, y - 0.05, 0.15], STONE);
            cube(m, [-x + 0.02, -y + 0.03, 0.15], [x - 0.02, y - 0.03, h - 0.08], WHITE);
            m.across(&[(vec![[-y, h - 0.08], [y, h - 0.08], [y, h - 0.04], [0.0, h], [-y, h - 0.04]], -x), (vec![[-y, h - 0.08], [y, h - 0.08], [y, h - 0.04], [0.0, h], [-y, h - 0.04]], x)], GALV);
            let n = (x * 2.0 / 0.8).round().max(1.0) as i32;
            let w = (x * 2.0 - 0.06) / n as f32;
            for i in 0..n {
                let a = -x + 0.03 + w * i as f32;
                cube(m, [a + 0.006, -y + 0.015, 0.2], [a + w - 0.006, -y + 0.0301, h - 0.12], WHITE);
                cube(m, [a + w - 0.1, -y, h * 0.45], [a + w - 0.07, -y + 0.016, h * 0.55], CHROME);
                for k in 0..5 {
                    cube(m, [a + w * 0.25, -y + 0.008, 0.3 + 0.03 * k as f32], [a + w * 0.65, -y + 0.0155, 0.312 + 0.03 * k as f32], DARK);
                }
            }
        }
        Part::Tank => {
            for s in [-x + 0.15, 0.0, x - 0.15] {
                cube(m, [s - 0.1, -y + 0.05, 0.0], [s + 0.1, y - 0.05, 0.5], STONE);
            }
            cube(m, [-x, -y, 0.5], [x, y, 0.6], GALV);
            let (nx, ny, nz) = ((x * 2.0).round().max(1.0) as i32, (y * 2.0).round().max(1.0) as i32, (h - 0.7).round().max(1.0) as i32);
            cube(m, [-x + 0.02, -y + 0.02, 0.6], [x - 0.02, y - 0.02, h - 0.06], LINEN);
            // パネルの継ぎ目
            for i in 0..=nx {
                let a = -x + 0.005 + (x * 2.0 - 0.04) * i as f32 / nx as f32;
                cube(m, [a, -y + 0.004, 0.6], [a + 0.03, y - 0.004, h - 0.05], WHITE);
            }
            for i in 0..=ny {
                let a = -y + 0.005 + (y * 2.0 - 0.04) * i as f32 / ny as f32;
                cube(m, [-x + 0.004, a, 0.6], [x - 0.004, a + 0.03, h - 0.05], WHITE);
            }
            for i in 1..nz {
                let z = 0.6 + (h - 0.66) * i as f32 / nz as f32;
                cube(m, [-x + 0.004, -y + 0.004, z - 0.015], [x - 0.004, y - 0.004, z + 0.015], WHITE);
            }
            rod(m, x * 0.5, y * 0.4, 0.3f32.min(y * 0.5), h - 0.07, h, WHITE);
        }
        Part::Solar => {
            // 南（正面）へ傾けたパネル
            let low = 0.05f32.min(h * 0.4);
            let side = |z: f32, t: f32| vec![[-y, low + z], [y, h - t + z], [y, h + z], [-y, low + t + z]];
            m.across(&[(side(-0.012, 0.03), -x), (side(-0.012, 0.03), x)], CHROME);
            let n = (x * 2.0 / 0.17).round().max(1.0) as i32;
            for i in 0..n {
                let (a, b) = (-x + 0.02 + (x * 2.0 - 0.04) * i as f32 / n as f32, -x + 0.012 + (x * 2.0 - 0.04) * (i + 1) as f32 / n as f32);
                let k = |v: f32| low + 0.018 + (h - low - 0.03) * (v + y) / (y * 2.0);
                let s = vec![[-y + 0.02, k(-y + 0.02) - 0.004], [y - 0.02, k(y - 0.02) - 0.004], [y - 0.02, k(y - 0.02) + 0.001], [-y + 0.02, k(-y + 0.02) + 0.001]];
                m.across(&[(s.clone(), a), (s, b)], SCREEN);
            }
            for s in [-x * 0.7, x * 0.7] {
                cube(m, [s - 0.02, y - 0.09, 0.0], [s + 0.02, y - 0.05, h - 0.06], GALV);
                cube(m, [s - 0.02, -y + 0.05, 0.0], [s + 0.02, -y + 0.09, low + 0.01], GALV);
            }
        }
        Part::Escalator => {
            // 正面（-y）が下の階。上の階は高さ h - 1.0。
            let (rise, flat) = (h - 1.0, 1.4f32.min(y * 0.25));
            let step = |v: f32| ((v + y - flat) / (y * 2.0 - flat * 2.0)).clamp(0.0, 1.0) * rise;
            let (a, b) = (-y + flat, y - flat);
            // 踏段を受けるトラス
            let truss = vec![[-y, 0.0], [a, 0.0], [b, (rise - 0.9).max(0.0)], [y, (rise - 0.9).max(0.0)], [y, rise], [b, rise], [a, 0.02], [-y, 0.02]];
            m.across(&[(truss.clone(), -x), (truss, x)], CHROME);
            let n = (rise / 0.2).ceil().max(1.0) as i32;
            for i in 0..n {
                let v0 = a + (b - a) * i as f32 / n as f32;
                let v1 = a + (b - a) * (i + 1) as f32 / n as f32;
                cube(m, [-x + 0.3, v0, step(v0) - 0.05], [x - 0.3, v1, step(v0) + 0.21], DARK);
            }
            for s in [-1.0, 1.0] {
                let (p, q) = if s < 0.0 { (-x, -x + 0.26) } else { (x - 0.26, x) };
                let skirt = |lift: f32| vec![[-y, 0.0], [a, 0.0], [b, rise], [y, rise], [y, rise + lift], [b, rise + lift], [a, lift], [-y, lift]];
                m.across(&[(skirt(0.3), p), (skirt(0.3), q)], CHROME);
                let g = (p + q) / 2.0;
                let glass = vec![[-y + 0.2, 0.29], [a, 0.29], [b, rise + 0.29], [y - 0.2, rise + 0.29], [y - 0.2, rise + 0.92], [b, rise + 0.92], [a, 0.92], [-y + 0.2, 0.92]];
                m.across(&[(glass.clone(), g - 0.006), (glass, g + 0.006)], GLASS);
                let belt = vec![[-y + 0.05, 0.9], [a, 0.9], [b, rise + 0.9], [y - 0.05, rise + 0.9], [y - 0.05, h], [b, h], [a, 1.0], [-y + 0.05, 1.0]];
                m.across(&[(belt.clone(), g - 0.04), (belt, g + 0.04)], RUBBER);
            }
        }
        Part::Bracket => {
            cube(m, [-x * 0.6, y - 0.02, h * 0.2], [x * 0.6, y, h * 0.8], CHROME);
            cube(m, [-0.012, 0.0, h * 0.42], [0.012, y - 0.019, h * 0.48], CHROME);
            let c = -y + x.min(y);
            let ring = |k: f32| circle(0.0, c, x.min(y) * k, 24);
            m.loft(&[(ring(0.75), 0.0), (ring(1.0), h * 0.3), (ring(1.0), h * 0.7), (ring(0.75), h)], LAMP);
        }
        Part::Bollard => {
            rod(m, 0.0, 0.0, x * 0.75, 0.0, h * 0.8, DARK);
            rod(m, 0.0, 0.0, x, 0.0, 0.02, DARK);
            rod(m, 0.0, 0.0, x * 0.62, h * 0.8, h * 0.95, LAMP);
            rod(m, 0.0, 0.0, x, h * 0.95, h, DARK);
        }
        Part::Parking => {
            for s in [-x, x - 0.1] {
                cube(m, [s, -y, 0.0], [s + 0.1, y, h.min(0.004)], WHITE);
            }
            cube(m, [-x + 0.1, y - 0.1, 0.0], [x - 0.1, y, h.min(0.004)], WHITE);
            for s in [-1.0, 1.0] {
                let e = s * x * 0.5;
                soft(m, [e - 0.3, y - 0.95, 0.0], [e + 0.3, y - 0.8, h], 0.02, STONE);
            }
        }
        Part::Gate => {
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
        Part::Ramp => {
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
        Part::Vending => {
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
        Part::Hedge => {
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
        Part::Clump => {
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
        Part::Stepping => {
            let ring = |k: f32| -> Vec<P2> {
                (0..14).map(|i| {
                    let a = i as f32 / 14.0 * TAU;
                    let q = k * (0.86 + 0.14 * ((i * 5 % 7) as f32 / 6.0));
                    [x * q * a.cos(), y * q * a.sin()]
                }).collect()
            };
            m.loft(&[(ring(1.0), 0.0), (ring(1.0), h * 0.7), (ring(0.93), h)], STONE);
        }
        Part::Curtain => {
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
        Part::Blind => {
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
        Part::Canopy => {
            let s = vec![[-y, h * 0.45], [y, h * 0.55], [y, h * 0.85], [-y, h * 0.75]];
            m.across(&[(s.clone(), -x), (s, x)], DARK);
            for e in [-x * 0.8, x * 0.8] {
                m.with(CHROME, |m| m.bar([e, -y * 0.6, h * 0.76], [e, y - 0.01, h - 0.01], 0.008));
                cube(m, [e - 0.03, y - 0.012, 0.0], [e + 0.03, y, h], CHROME);
            }
        }
        Part::Bicycle => {
            let r = 0.33f32.min(h * 0.32);
            for v in [-y + r, y - r] {
                let ring = |k: f32| circle(v, r, r * k, 28);
                grille_x(m, &ring(1.0), &ring(0.9), -0.02, 0.02, RUBBER);
                m.across(&[(ring(0.1), -0.05), (ring(0.1), 0.05)], CHROME);
                for i in 0..6 {
                    let a = i as f32 / 6.0 * TAU;
                    m.with(CHROME, |m| m.bar([0.0, v, r], [0.0, v + a.cos() * r * 0.92, r + a.sin() * r * 0.92], 0.003));
                }
            }
            let (seat, head) = ([0.0, y * 0.22, h * 0.8], [0.0, -y + r * 1.5, h * 0.82]);
            let crank = [0.0, y * 0.05, r * 0.9];
            for (a, b) in [(crank, seat), (crank, head), (seat, head), (crank, [0.0, y - r, r]), (seat, [0.0, y - r, r]), (head, [0.0, -y + r, r]), (head, [0.0, -y + r * 1.65, h - 0.02])] {
                m.with(CAR, |m| m.bar(a, b, 0.016));
            }
            m.with(DARK, |m| m.bar([-x, -y + r * 1.8, h - 0.02], [x, -y + r * 1.8, h - 0.02], 0.014));
            soft(m, [-0.08, y * 0.1, h * 0.8], [0.08, y * 0.4, h * 0.86], 0.02, DARK);
            m.with(CHROME, |m| m.bar([-0.16, crank[1], crank[2] - 0.1], [0.16, crank[1], crank[2] + 0.1], 0.012));
        }
        Part::BasePlate => {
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
        Part::Splice => {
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
        _ => crate::fittings::shape(m, part, x, y, h),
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
