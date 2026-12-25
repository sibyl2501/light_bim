//! 家具、水まわり、設備、外構などの部品。寸法に合わせて形状を作る。
//! 形は分類ごとに分けてある：furniture.rs 家具、water.rs 水まわり、equipment.rs 設備と照明、outdoor.rs 外構と植栽、
//! people.rs 人と乗り物、fixtures.rs 窓まわりと構造金物。
//!
//! 原点は外接直方体の中心で、-y 側が正面、+y 側が背面（壁に付ける側）。

mod equipment;
pub(crate) mod figure;
mod fixtures;
mod furniture;
mod outdoor;
mod people;
mod urban;
mod water;

use crate::geometry::*;
use glam::Vec3;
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
    TrafficSignal,
    WalkSignal,
    NoEntry,
    Guardrail,
    GuidanceTile,
    WarningTile,
    BusShelter,
    Delineator,
    Grate,
    Footbridge,
    BridgePier,
    Boardwalk,
    QuayWall,
    MooringPost,
    DockFender,
    PromenadeRail,
}

/// 部品の分類
pub const GROUPS: [&str; 9] = ["家具", "水まわり", "設備・照明", "外構・植栽", "人・車", "窓まわり", "構造金物", "道路・交通", "橋・水辺"];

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

pub const PARTS: [Info; 108] = [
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
    info(Part::TrafficSignal, "車両用信号機", 7, [1300.0, 480.0, 5200.0], 0.0, false),
    info(Part::WalkSignal, "歩行者用信号機", 7, [350.0, 350.0, 3000.0], 0.0, false),
    info(Part::NoEntry, "車両進入禁止標識", 7, [600.0, 120.0, 2700.0], 0.0, false),
    info(Part::Guardrail, "ガードレール", 7, [4000.0, 240.0, 850.0], 0.0, false),
    info(Part::GuidanceTile, "誘導ブロック", 7, [300.0, 300.0, 40.0], 0.0, false),
    info(Part::WarningTile, "警告ブロック", 7, [300.0, 300.0, 40.0], 0.0, false),
    info(Part::BusShelter, "バス停上屋", 7, [4200.0, 1700.0, 2700.0], 0.0, false),
    info(Part::Delineator, "視線誘導柱", 7, [200.0, 200.0, 820.0], 0.0, false),
    info(Part::Grate, "側溝グレーチング", 7, [1000.0, 350.0, 45.0], 0.0, false),
    info(Part::Footbridge, "トラス歩道橋", 8, [12000.0, 3200.0, 2400.0], 0.0, false),
    info(Part::BridgePier, "橋脚", 8, [5000.0, 1500.0, 5500.0], 0.0, false),
    info(Part::Boardwalk, "遊歩道デッキ", 8, [4000.0, 2500.0, 320.0], 0.0, false),
    info(Part::QuayWall, "岸壁", 8, [4000.0, 1000.0, 3000.0], 0.0, false),
    info(Part::MooringPost, "係船柱", 8, [620.0, 450.0, 530.0], 0.0, false),
    info(Part::DockFender, "岸壁防舷材", 8, [500.0, 300.0, 1800.0], 0.0, false),
    info(Part::PromenadeRail, "水辺の転落防止柵", 8, [2000.0, 100.0, 1100.0], 0.0, false),
];

impl Part {
    pub fn urban(self) -> bool {
        matches!(self.info().group, 7 | 8)
    }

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

pub(crate) fn cube(m: &mut Mesh, lo: [f32; 3], hi: [f32; 3], mat: u8) {
    m.with(mat, |m| m.cuboid(lo, hi));
}

pub(crate) fn rod(m: &mut Mesh, x: f32, y: f32, r: f32, z0: f32, z1: f32, mat: u8) {
    m.with(mat, |m| m.cylinder(x, y, r, z0, z1, 16));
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
    let k = Vec3::new(x, y, sz / 2.0) / h.max(Vec3::splat(1e-6));
    for p in &mut m.pos {
        *p = ((Vec3::from(*p) - c) * k).into();
    }
    if let Some(main) = part.main() {
        // 主な部分は、符号の色で描く
        m.mat.iter_mut().filter(|v| **v == main).for_each(|v| *v = BASE);
    }
    m
}

/// 決まった順番で出る、0〜1 の値
fn pick(i: u32, k: u32) -> f32 {
    let mut v = i.wrapping_mul(0x9E37_79B1) ^ k.wrapping_mul(0x85EB_CA6B).wrapping_add(0x27D4_EB2F);
    v ^= v >> 15;
    v = v.wrapping_mul(0x2C1B_3C6D);
    v ^= v >> 13;
    (v >> 8) as f32 / 16_777_216.0
}

/// 部品の形。x、y は幅と奥行きの半分、h は高さ（m）。原点は底面の中央で、正面は -y の向き。
fn shape(m: &mut Mesh, part: Part, x: f32, y: f32, h: f32) {
    match part {
        Part::Desk => furniture::desk(m, x, y, h),
        Part::OfficeChair => furniture::office_chair(m, x, y, h),
        Part::Table => furniture::table(m, x, y, h),
        Part::DiningChair => furniture::dining_chair(m, x, y, h),
        Part::Sofa => furniture::sofa(m, x, y, h),
        Part::Bed => furniture::bed(m, x, y, h),
        Part::Shelf => furniture::shelf(m, x, y, h),
        Part::Closet => furniture::closet(m, x, y, h),
        Part::TvBoard => furniture::tv_board(m, x, y, h),
        Part::Kitchen => water::kitchen(m, x, y, h),
        Part::Fridge => water::fridge(m, x, y, h),
        Part::WashStand => water::wash_stand(m, x, y, h),
        Part::Toilet => water::toilet(m, x, y, h),
        Part::Bath => water::bath(m, x, y, h),
        Part::Washer => water::washer(m, x, y, h),
        Part::AirCon => equipment::air_con(m, x, y, h),
        Part::Downlight => equipment::downlight(m, x, h),
        Part::Pendant => equipment::pendant(m, x, h),
        Part::CeilingLight => equipment::ceiling_light(m, x, h),
        Part::Elevator => equipment::elevator(m, x, y, h),
        Part::Tree => outdoor::tree(m, x, y, h),
        Part::Conifer => outdoor::conifer(m, x, y, h),
        Part::Shrub => outdoor::shrub(m, x, y, h),
        Part::PotPlant => furniture::pot_plant(m, x, y, h),
        Part::Car | Part::Van => people::car(m, part, x, y, h),
        Part::Person => figure::figure(m, h, glam::Vec2::new(x, y), figure::Pose::Stand, false),
        Part::Bench => outdoor::bench(m, x, y, h),
        Part::Fence => outdoor::fence(m, x, y, h),
        Part::Mirror => water::mirror(m, x, y, h),
        Part::Counter => furniture::counter(m, x, y, h),
        Part::MeetingTable => furniture::meeting_table(m, x, y, h),
        Part::Armchair => furniture::armchair(m, x, y, h),
        Part::DoubleBed => furniture::bed(m, x, y, h),
        Part::Cupboard => furniture::cupboard(m, x, y, h),
        Part::ShoeBox => furniture::shoe_box(m, x, y, h),
        Part::Locker => furniture::locker(m, x, y, h),
        Part::Stool => furniture::stool(m, x, y, h),
        Part::Island => water::island(m, x, y, h),
        Part::Urinal => water::urinal(m, x, y, h),
        Part::Booth => water::booth(m, x, y, h),
        Part::WashCounter => water::wash_counter(m, x, y, h),
        Part::Hydrant => equipment::hydrant(m, x, y, h),
        Part::Condenser => equipment::condenser(m, x, y, h),
        Part::Cubicle => equipment::cubicle(m, x, y, h),
        Part::Tank => equipment::tank(m, x, y, h),
        Part::Solar => equipment::solar(m, x, y, h),
        Part::Escalator => equipment::escalator(m, x, y, h),
        Part::Bracket => equipment::bracket(m, x, y, h),
        Part::Bollard => outdoor::bollard(m, x, h),
        Part::Parking => outdoor::parking(m, x, y, h),
        Part::Gate => outdoor::gate(m, x, y, h),
        Part::Ramp => outdoor::ramp(m, x, y, h),
        Part::Vending => outdoor::vending(m, x, y, h),
        Part::Hedge => outdoor::hedge(m, x, y, h),
        Part::Clump => outdoor::clump(m, x, y, h),
        Part::Stepping => outdoor::stepping(m, x, y, h),
        Part::Curtain => fixtures::curtain(m, x, y, h),
        Part::Blind => fixtures::blind(m, x, y, h),
        Part::Canopy => fixtures::canopy(m, x, y, h),
        Part::Bicycle => people::bicycle(m, x, y, h),
        Part::BasePlate => fixtures::base_plate(m, x, y, h),
        Part::Splice => fixtures::splice(m, x, y, h),
        Part::Walker => figure::figure(m, h, glam::Vec2::new(x, y), figure::Pose::Walk, false),
        Part::Woman => figure::figure(m, h, glam::Vec2::new(x, y), figure::Pose::Stroll, false),
        Part::OaDesk => furniture::oa_desk(m, x, y, h),
        Part::Painting => furniture::painting(m, x, y, h),
        Part::Sculpture => furniture::sculpture(m, x, y, h),
        Part::StreetLamp => outdoor::street_lamp(m, x, y, h),
        Part::Planter => outdoor::planter(m, x, y, h),
        Part::City => outdoor::city(m, x, y, h),
        Part::Mailbox => outdoor::mailbox(m, x, y, h),
        Part::Dish => furniture::dish(m, x, y, h),
        Part::Panel => equipment::panel(m, x, y, h),
        Part::Rock => outdoor::rock(m, x, y, h),
        Part::Reeds => outdoor::reeds(m, x, y, h),
        Part::Flowers => outdoor::flowers(m, x, y, h),
        Part::Maple | Part::Cherry | Part::Pine => outdoor::fine_tree(m, part, x, y, h),
        Part::Lantern => outdoor::lantern(m, x, y, h),
        Part::Parasol => outdoor::parasol(m, x, y, h),
        Part::Pew => furniture::pew(m, x, y, h),
        Part::Bookcase => furniture::bookcase(m, x, y, h),
        Part::Lounge => furniture::lounge(m, x, y, h),
        Part::FloorLamp => equipment::floor_lamp(m, x, h),
        Part::Globe => equipment::globe(m, x, h),
        Part::Candles => equipment::candles(m, x, y, h),
        Part::Vase => furniture::vase(m, x, y, h),
        Part::Piano => furniture::piano(m, x, y, h),
        Part::FirePit => outdoor::fire_pit(m, x, h),
        Part::DeskLamp => equipment::desk_lamp(m, x, h),
        Part::TrafficSignal => urban::signal(m, false),
        Part::WalkSignal => urban::signal(m, true),
        Part::NoEntry => urban::no_entry(m),
        Part::Guardrail => urban::guardrail(m),
        Part::GuidanceTile => urban::tile(m, false),
        Part::WarningTile => urban::tile(m, true),
        Part::BusShelter => urban::shelter(m),
        Part::Delineator => urban::delineator(m),
        Part::Grate => urban::grate(m),
        Part::Footbridge => urban::bridge(m),
        Part::BridgePier => urban::pier(m),
        Part::Boardwalk => urban::deck(m),
        Part::QuayWall => urban::quay(m),
        Part::MooringPost => urban::mooring(m),
        Part::DockFender => urban::fender(m),
        Part::PromenadeRail => urban::railing(m),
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
                let half = Vec3::from(s) / 2.0;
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
