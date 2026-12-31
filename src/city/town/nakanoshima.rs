//! 大阪の淀屋橋と中之島。範囲、建物ごとの外観、公園、船、視点を決める。
//!
//! 建物の外形と道路の輪郭は PLATEAU による。川、橋、車線、公園、樹木と、PLATEAU の測量より新しい建物は OpenStreetMap から作る。
//! 橋と川は river.rs、中央公会堂、図書館、日銀旧館は classic.rs で作る。
//! 窓割り、外壁の色、夜の照明は、実測ではなく、見た目が近くなるように選んだもの。

use crate::city::bridge::{self, Bridge, Form, Kind, Lamp, Mark, PLAIN, Rail, Works};
use crate::city::classic::{self, Classic};
use crate::city::common::{self, Area, Crowd, Gather, Set};
use crate::city::deck::{rings, within};
use crate::city::frame;
use crate::city::gml::{self, Rings, Use};
use crate::city::far::Far;
use crate::city::land::{Dem, Land, bounds, inside};
use crate::city::landmark::{self, Carved, Parts};
use crate::city::night::{Glow, Night, floor_glow};
use crate::city::osm::Way;
use crate::city::program;
use crate::city::river::{self, drape};
use crate::city::roads::{Net, steps};
use crate::city::rooftop;
use crate::city::source::Source;
use crate::city::shell::{self, FINS, GLAZED, GRID, Look, MASONRY, RIBBON, Style};
use crate::city::site::{Body3, METAL, Plan, SLAB, Skin, TILE, Yard, center, choose, mm, part, plain, skin, snap};
use crate::city::small::{self, Maker};
use crate::city::soup::Soup;
use crate::city::street::{self, Mood, Spot, Spread, Thing, pick};
use crate::city::viaduct::Viaduct;
use crate::city::window::Stock;
use crate::city::{Frame, osm};
use crate::doc::*;
use crate::geometry::{BASE, GLASS, WINDOW};
use crate::parts::Part;
use crate::region::{self, Region, Ring};
use anyhow::{Result, ensure};
use glam::{DVec2, DVec3, dvec2};
use std::f64::consts::TAU;
use std::path::Path;

/// 原点。中之島の、市役所と中央公会堂の南の辺り。
pub const HERE: Frame = Frame { lat: 34.6935, lon: 135.5035 };
const SOURCE: &str = "3D都市モデル（Project PLATEAU）大阪市（2025年度）、地理院タイル（標高タイル）、© OpenStreetMap contributors（ODbL）を加工して作成。橋の長さと幅は大阪市の公開資料（橋の紹介、施設一覧表）による。窓割り、外壁の色、橋の高欄や灯具、歴史的建築の細部などは推定";
/// 細かく作る範囲（m）。西は日本銀行、東は難波橋とばら園まで。
const LO: DVec2 = DVec2::new(-480.0, -330.0);
const HI: DVec2 = DVec2::new(530.0, 300.0);
/// 遠景として、外形だけを置く距離（m）
const FAR: f64 = 900.0;
/// これより広い建物には、柱、梁、床を作り、中の明かりが見えるようにする（m²）
const FRAMED: f64 = 420.0;

/// 名前の分かる建物の外観。名前の一部が合うものを、上から順に探す。
const KNOWN: &[(&str, Skin)] = &[
    // 明るい御影石。各階を回る石の帯と、間隔の狭い柱型の間に、奥まった窓が並ぶ。
    ("大阪市役所", skin(31, [196, 190, 178], SLAB, Style { floor: 4.2, ground: 6.0, bay: 3.4, pier: 0.85, band: 1.15, deep: 0.7, lift: 0.85, ..GRID })),
    // 大きな石の面に、小さい窓が点々と並ぶ
    ("日本銀行", skin(31, [180, 173, 160], SLAB, Style { floor: 4.8, ground: 6.5, bay: 6.4, pier: 4.9, band: 3.3, deep: 0.3, lift: 0.24, ..GRID })),
    // 淀屋橋駅の東西の高層ビル。低層部は LOW で変える。
    ("ステーションワン", skin(31, [134, 132, 126], SLAB, Style { floor: 4.4, ground: 8.0, bay: 3.2, pier: 0.75, band: 1.0, deep: 0.75, lift: 0.7, ..GRID })),
    ("ゲートタワー", skin(6, [188, 188, 184], METAL, Style { floor: 4.4, bay: 3.2, pier: 0.45, band: 1.1, deep: 0.6, lift: 0.7, ..GRID })),
    ("日本生命淀屋橋", skin(6, [176, 172, 164], METAL, Style { floor: 4.6, bay: 3.2, pier: 0.5, band: 0.8, deep: 0.6, lift: 0.2, ..GLAZED })),
    // 平らな石の壁に、小さい窓
    ("日本生命本店", skin(31, [206, 192, 164], SLAB, Style { floor: 4.8, ground: 7.0, bay: 3.9, pier: 2.2, band: 2.4, deep: 0.25, lift: 0.2, ..GRID })),
    ("三井住友銀行", skin(31, [198, 172, 126], SLAB, Style { floor: 5.2, ground: 7.5, bay: 4.4, pier: 2.7, band: 2.7, deep: 0.4, lift: 0.3, ..MASONRY })),
    ("住友ビルディング", skin(31, [186, 184, 178], SLAB, Style { floor: 4.3, ground: 6.0, bay: 3.2, pier: 0.9, band: 1.5, deep: 0.5, ..GRID })),
    ("odona", skin(6, [172, 184, 190], METAL, Style { floor: 4.3, bay: 1.8, pier: 0.14, band: 0.5, deep: 0.3, ..GLAZED })),
    // 白いひさしが各階を回り、暗い窓との横縞になる
    ("新 ダイビル", skin(6, [212, 212, 208], METAL, Style { floor: 4.4, ground: 7.0, band: 0.95, lift: 1.3, ..RIBBON })),
    ("堂島浜タワー", skin(6, [74, 112, 152], METAL, Style { floor: 4.2, bay: 1.6, pier: 0.12, band: 0.5, deep: 0.25, ..GLAZED })),
    ("大阪中之島ビル", skin(14, [214, 212, 204], METAL, Style { floor: 4.0, bay: 5.4, pier: 0.8, band: 1.9, deep: 0.35, lift: 0.4, ..GRID })),
    ("高等裁判所", skin(14, [112, 93, 75], METAL, Style { floor: 4.0, bay: 3.2, pier: 0.4, band: 1.3, deep: 0.9, lift: 0.95, ..GRID })),
    ("新館", skin(8, [200, 188, 166], TILE, Style { floor: 4.0, bay: 3.4, pier: 1.2, band: 1.9, ..GRID })),
    ("別館", skin(8, [200, 188, 166], TILE, Style { floor: 4.0, bay: 3.4, pier: 1.2, band: 1.9, ..GRID })),
    ("あいおい", skin(6, [150, 158, 160], METAL, Style { floor: 4.0, bay: 1.6, pier: 0.14, band: 0.5, deep: 0.3, ..GLAZED })),
    ("取引所", skin(6, [168, 180, 184], METAL, Style { floor: 4.3, bay: 3.0, pier: 0.4, band: 0.9, deep: 0.35, ..GLAZED })),
    ("東洋陶磁", skin(8, [112, 84, 68], TILE, Style { floor: 4.6, ground: 5.0, bay: 9.0, pier: 6.6, band: 2.6, deep: 0.2, lift: 0.15, ..GRID })),
    // ほとんど窓のない打放しの壁。細長い開口が、ところどころにある。
    ("こども本の森", skin(2, [176, 175, 170], [1800.0, 900.0], Style { floor: 5.2, ground: 0.8, bay: 12.0, pier: 8.4, band: 4.5, deep: 0.3, lift: 0.3, ..GRID })),
    ("弁護士会館", skin(8, [140, 88, 70], TILE, Style { floor: 4.3, bay: 3.0, pier: 0.8, band: 1.2, deep: 0.4, ..GRID })),
    ("本館", skin(31, [176, 166, 150], SLAB, Style { floor: 4.4, bay: 3.4, pier: 1.1, band: 1.7, ..GRID })),
    ("北浜ミッドタワー", skin(14, [206, 202, 194], METAL, Style { floor: 3.3, band: 1.3, lift: 0.8, ..RIBBON })),
    ("大阪倶楽部", skin(31, [178, 158, 128], SLAB, MASONRY)),
    ("北浜レトロ", skin(3, [150, 72, 52], TILE, MASONRY)),
];

const FESTIVAL: Skin = skin(6, [204, 206, 204], METAL, Style { floor: 4.3, bay: 1.8, pier: 0.34, band: 1.1, deep: 0.5, lift: 0.15, ..GLAZED });
const AQUA: Skin = skin(1, [172, 154, 126], METAL, Style { floor: 4.2, bay: 1.6, pier: 0.5, band: 1.0, deep: 0.6, lift: 0.12, ..FINS });

/// 範囲の西の外にあって、遠くからよく見える高層ビル：建物の中の1点、landmark.rs で部分ごとの外観を探すときの名前、外観
pub const SKYLINE: &[((f64, f64), &str, Skin)] = &[
    // 中之島セントラルタワー：明るい格子
    ((-506.0, 32.0), "", skin(14, [178, 180, 178], METAL, Style { floor: 4.6, bay: 3.2, pier: 0.9, band: 1.5, deep: 0.5, lift: 0.4, ..GRID })),
    // 大阪三井物産ビル
    ((-560.0, 28.0), "", skin(6, [150, 166, 178], METAL, Style { floor: 4.3, bay: 1.8, pier: 0.14, band: 0.6, deep: 0.3, ..GLAZED })),
    ((-646.0, -3.0), "中之島フェスティバルタワー 東", FESTIVAL),
    ((-734.0, -9.0), "中之島フェスティバルタワー 西", FESTIVAL),
    ((-863.0, -38.0), "中之島三井ビルディング", skin(31, [172, 170, 164], SLAB, Style { floor: 4.1, ..FINS })),
    // アクア堂島：ブロンズ色の縦の材が密に並ぶ3棟
    ((-665.0, 189.0), "", AQUA),
    ((-601.0, 202.0), "", AQUA),
    // 梅田スカイビル：青いガラスとアルミの板。2棟をつなぐ頂部の形は、元のデータによる。
    ((-1264.0, 1309.0), "", skin(6, [126, 152, 174], METAL, Style { floor: 4.0, bay: 3.6, pier: 0.5, band: 1.3, deep: 0.15, lift: 0.12, ..GLAZED })),
];

/// 低層部の外観が高層部と違う建物の、低層部の外観
const LOW: &[(&str, Skin)] = &[
    // 石のひさしが、各階に深く張り出す
    ("ゲートタワー", skin(31, [146, 145, 141], SLAB, Style { floor: 4.6, ground: 7.5, bay: 6.4, pier: 0.5, band: 1.0, deep: 0.5, lift: 1.1, ..GRID })),
];

/// 名前の分からない建物の外観。写真に合わせて、灰色の石と黒いガラスを多くする。
const COMMON: [Skin; 13] = [
    skin(31, [186, 180, 170], SLAB, GRID),
    skin(8, [160, 146, 130], TILE, GRID),
    skin(14, [206, 203, 196], METAL, RIBBON),
    skin(6, [160, 170, 176], METAL, GLAZED),
    skin(8, [122, 108, 98], TILE, RIBBON),
    skin(31, [158, 156, 152], SLAB, FINS),
    skin(8, [196, 188, 174], TILE, GRID),
    skin(8, [92, 86, 82], TILE, GRID),
    skin(6, [140, 152, 160], METAL, Style { bay: 3.0, pier: 0.3, band: 0.9, ..GLAZED }),
    skin(31, [198, 192, 180], SLAB, Style { floor: 4.0, bay: 3.0, pier: 0.8, band: 1.3, deep: 0.5, ..GRID }),
    skin(8, [126, 88, 72], TILE, GRID),
    skin(6, [62, 66, 70], METAL, Style { bay: 2.4, pier: 0.2, band: 0.7, ..GLAZED }),
    skin(14, [78, 76, 74], METAL, Style { band: 1.3, lift: 0.7, ..RIBBON }),
];

/// 名前のない建物のうち、外観をそろえるもの：建物の中の1点と、KNOWN の名前
const ALIAS: &[((f64, f64), &str)] = &[((-305.0, 35.0), "日本銀行")];

/// PLATEAU の測量の後に建て替わった建物の中の1点。この点を含む PLATEAU の建物は使わない。
const GONE: &[(f64, f64)] = &[
    // 淀屋橋ゲートタワー（2025年12月竣工）の敷地
    (-311.0, -147.0), (-282.0, -153.0), (-287.0, -195.0), (-265.0, -140.0), (-262.0, -165.0), (-265.0, -120.0), (-268.0, -150.0), (-272.0, -128.0),
    // 日本生命淀屋橋ビル（25階、高さ123m）の敷地
    (-107.0, -180.0),
    // 淀屋橋ステーションワン（2025年開業）の敷地
    (-186.0, -146.0), (-186.0, -200.0),
];

/// 低層部の上に、奥へ下がった高層部が載る建物：名前、輪郭の中の1点、低層部の高さ、全体の高さ、下がる距離（m）。
/// 全体の高さと輪郭は OpenStreetMap による。低層部の高さは、御堂筋の軒の線（50m）に合わせた推定。
const TOWERS: &[(&str, (f64, f64), f64, f64, f64)] = &[
    ("淀屋橋ゲートタワー", (-290.0, -165.0), 50.0, 135.0, 4.0),
    ("淀屋橋ステーションワン", (-190.0, -175.0), 50.0, 149.2, 0.6),
    // 低層部と高層部の境が分からないので、低層部は1階分だけにする
    ("日本生命淀屋橋ビル", (-111.0, -175.0), 9.0, 123.0, 1.5),
    ("大阪取引所", (340.0, -240.0), 22.0, 127.4, 6.0),
];

/// classic.rs で作る建物。同じ場所の、ほかの出典の建物は使わない。
const HALL: (f64, f64) = (46.0, 4.0);
const BANK: (f64, f64) = (-275.0, 30.0);
/// 図書館の中央の棟、北と南の翼棟、2つの渡り廊下
const LIBRARY: [(f64, f64); 5] = [(-31.0, 17.0), (-28.0, 48.0), (-31.0, -14.0), (-30.0, 40.0), (-32.5, -5.8)];

/// こども本の森の、張り出した屋根の上の面を、壁の上からどれだけ高くするか
const EAVES: f64 = 0.05;
/// 青いりんごの彫刻の位置。写真の撮影位置から推定した。
const APPLE: DVec2 = DVec2::new(258.0, -24.5);

/// 橋ごとの形。橋長、幅員、桁かアーチかの別、完成年は、大阪市「橋の紹介」と「橋梁施設一覧表」（2026年3月末）による。
/// 径間の数は、同じ資料に書かれているもの（筑前橋、常安橋、玉江橋、天神橋、錦橋、葭屋橋）のほかは、写真を見て決めた。大江橋は、両岸の歩道の下の短いアーチも数えている。
const FORMS: &[Form] = &[
    // 堂島川
    Form { name: "玉江橋 上流側", at: Some((-1358.0, -80.0)), wide: 13.0, bays: GERBER, rail: Rail::Tube, glow: Some(Glow::White), ..PLAIN },
    Form { name: "玉江橋 下流側", at: Some((-1372.0, -88.0)), wide: 12.25, bays: GERBER, rail: Rail::Tube, glow: Some(Glow::White), ..PLAIN },
    Form { name: "田蓑橋", wide: 14.7, bays: DECK, steel: [120, 142, 150], rail: Rail::Picket, ..PLAIN },
    Form { name: "渡辺橋", at: Some((-701.0, 110.0)), wide: 29.0, bays: DECK, steel: [176, 178, 172], rail: Rail::Tube, every: 20.0, ..PLAIN },
    Form { name: "中之島ガーデンブリッジ", bays: DECK, rise: 0.8, steel: [150, 164, 154], rail: Rail::Picket, lamp: Lamp::Post, every: 16.0, glow: Some(Glow::Blue), foot: true, ..PLAIN },
    Form { name: "大江橋", bays: &[(0.7, Kind::Stone), (1.2, Kind::Stone), (1.2, Kind::Stone), (0.7, Kind::Stone)], ..YODOYA },
    Form { name: "水晶橋", bays: &[(1.0, Kind::Stone), (1.0, Kind::Stone), (1.0, Kind::Stone), (1.0, Kind::Stone)], tint: [184, 176, 158], comb: 9, ..WEIR },
    Form { name: "鉾流橋", bays: GERBER, rise: 0.6, tint: [172, 168, 158], steel: [92, 112, 104], rail: Rail::Picket, lamp: Lamp::Post, every: 15.0, glow: Some(Glow::White), ..PLAIN },
    Form { name: "難波橋 堂島川", at: Some((362.0, -30.0)), bays: GERBER, ..LIONS },
    // 土佐堀川
    Form { name: "難波橋 土佐堀川", at: Some((301.0, -146.0)), bays: &[(1.0, Kind::Stone), (1.4, Kind::Stone), (1.0, Kind::Stone)], ..LIONS },
    Form { name: "筑前橋", wide: 14.6, bays: GERBER, steel: [104, 124, 128], rail: Rail::Picket, lamp: Lamp::Post, every: 17.0, ..PLAIN },
    Form { name: "肥後橋", at: Some((-670.0, -94.0)), wide: 29.0, bays: &[(0.7, Kind::Girder(0.0)), (1.3, Kind::Girder(0.0)), (0.7, Kind::Girder(0.0))], steel: [168, 164, 150], rail: Rail::Tube, lamp: Lamp::Post, every: 11.0, ..PLAIN },
    Form { name: "錦橋", ends: Some([(-610.8, -69.5), (-605.2, -124.3)]), wide: 10.55, bays: &[(0.85, Kind::Stone), (1.0, Kind::Stone), (1.0, Kind::Stone), (0.85, Kind::Stone)], comb: 6, ..WEIR },
    YODOYA,
    Form { name: "栴檀木橋", bays: DECK, rise: 0.8, tint: [158, 150, 138], steel: [138, 128, 114], lamp: Lamp::Post, every: 14.0, ..PLAIN },
    Form { name: "ばらぞの橋", bays: &[(1.0, Kind::Stone)], rise: 1.2, tint: [184, 180, 170], rail: Rail::Baluster, lamp: Lamp::Post, every: 12.0, foot: true, ..PLAIN },
    // 2つの川と、中之島の東の端をまたぐ
    Form { name: "天神橋", wide: 22.0, bays: &[(0.45, Kind::Stone), (1.0, Kind::Rib), (1.0, Kind::Rib), (1.0, Kind::Rib), (0.45, Kind::Stone)], rise: 1.0, tint: [176, 170, 156], steel: [128, 150, 146], rail: Rail::Crest, lamp: Lamp::Globes, every: 19.0, glow: Some(Glow::White), ..PLAIN },
    // 東横堀川
    Form { name: "葭屋橋", bays: &[(1.0, Kind::Girder(0.0)), (1.0, Kind::Girder(0.0))], ..PLAIN },
    Form { name: "今橋", bays: DECK, ..PLAIN },
    Form { name: "高麗橋", at: Some((557.0, -462.0)), wide: 13.0, bays: &[(1.0, Kind::Stone), (1.0, Kind::Stone), (1.0, Kind::Stone)], tint: [178, 172, 158], rail: Rail::Baluster, lamp: Lamp::Onion, every: 7.0, ..PLAIN },
    Form { name: "平野橋", at: Some((569.0, -663.0)), wide: 12.7, bays: &[(1.0, Kind::Rib)], steel: [122, 148, 158], rail: Rail::Picket, lamp: Lamp::Post, ..PLAIN },
    Form { name: "大手橋", at: Some((574.0, -790.0)), wide: 10.0, bays: DECK, ..PLAIN },
];
/// 桁の深さがほぼ一定の3径間と、橋脚の上で桁が深くなる3径間（ゲルバー桁など）
const DECK: &[(f64, Kind)] = &[(1.0, Kind::Girder(0.1)), (1.2, Kind::Girder(0.1)), (1.0, Kind::Girder(0.1))];
const GERBER: &[(f64, Kind)] = &[(1.0, Kind::Girder(0.55)), (1.25, Kind::Girder(0.55)), (1.0, Kind::Girder(0.55))];
/// 淀屋橋と、同じ設計の大江橋
const YODOYA: Form = Form { name: "淀屋橋", bays: &[(0.35, Kind::Stone), (1.6, Kind::Stone), (0.35, Kind::Stone)], rise: 0.85, tint: [176, 170, 158], rail: Rail::Arcade, lamp: Lamp::Post, every: 15.0, mark: Mark::Lantern, glow: Some(Glow::White), ..PLAIN };
/// 川の堰として造られた、歩く人のための石張りの橋
const WEIR: Form = Form { rise: 1.5, tint: [182, 172, 152], rail: Rail::Baluster, lamp: Lamp::Post, every: 18.0, glow: Some(Glow::White), foot: true, ..PLAIN };
/// 難波橋。ライオンの像は、中之島から遠い方の端に置く。
const LIONS: Form = Form { rise: 0.6, tint: [168, 164, 156], steel: [140, 152, 150], rail: Rail::Crest, lamp: Lamp::Globes, every: 14.0, mark: Mark::Lion(335.0, -90.0), glow: Some(Glow::White), ..PLAIN };
/// 夜に青く照らされる、大江橋から西の橋脚と護岸の範囲
fn blue(p: DVec2) -> bool {
    (-470.0..-248.0).contains(&p.x) && p.y > 60.0
}

/// 1回に組み立てる範囲。中之島のほかに、梅田との間の街でも使う（osaka.rs）。
pub struct Place {
    pub name: &'static str,
    pub lo: DVec2,
    pub hi: DVec2,
    /// 川と高速道路を作る、原点からの距離
    pub reach: f64,
    /// 名前の分かる建物の外観
    pub known: &'static [(&'static str, Skin)],
    /// 名前のない建物に付ける名前：建物の中の1点と、known の名前
    pub alias: &'static [((f64, f64), &'static str)],
    /// 歩道の人の多さ
    pub crowd: f64,
    /// 壁から突き出す看板を付けるか
    pub signs: bool,
    /// 川、橋、高速道路、歴史的建築を作るか
    pub river: bool,
    /// 遠景を作るか。作らないときは、隣の範囲の建物が入り込む所に、道路や木を置かない。
    pub alone: bool,
}

/// 淀屋橋と中之島の範囲
pub const ISLAND: Place = Place { name: "中之島", lo: LO, hi: HI, reach: FAR, known: KNOWN, alias: ALIAS, crowd: 1.6, signs: false, river: true, alone: true };

impl Place {
    fn inner(&self, p: DVec2) -> bool {
        p.cmpgt(self.lo).all() && p.cmplt(self.hi).all()
    }

    fn look(&self, name: &str, i: usize) -> Skin {
        look(self.known, name, i)
    }
}

fn look(known: &[(&str, Skin)], name: &str, i: usize) -> Skin {
    choose(known, &COMMON, name, i)
}

fn low(name: &str) -> Option<Skin> {
    LOW.iter().find(|l| name.contains(l.0) && name.ends_with("低層部")).map(|l| l.1)
}

fn area(r: &[DVec2]) -> f64 {
    crate::roof::area(r).abs()
}

/// 地図の建物の高さ
fn tall(b: &osm::Building) -> f64 {
    if b.name.contains("こども本の森") { 11.5 } else { b.tall() }
}

/// 地図の建物のうち、点を含む輪郭
fn ring_at(map: &osm::Map, p: (f64, f64)) -> Option<Vec<DVec2>> {
    let p = dvec2(p.0, p.1);
    map.buildings.iter().filter(|b| inside(p, &b.outline)).min_by(|a, b| area(&a.outline).total_cmp(&area(&b.outline))).map(|b| b.outline.clone())
}

/// 2つの出典の建物をまとめる
fn plans(city: &[gml::Building], map: &osm::Map, own: &[Vec<DVec2>], land: &Land, place: &Place) -> Vec<Plan> {
    let (inner, look) = (|p: DVec2| place.inner(p), |name: &str, i: usize| place.look(name, i));
    let mut out = Gather::new();
    // 個別に作る建物と重なるものは除く
    let taken = |r: &[DVec2]| own.iter().any(|o| region::overlap(&mm(r), &mm(o)) > region::size(&mm(r)) * 0.3);
    let base = |r: &[DVec2]| r.iter().map(|p| land.z(*p)).fold(f64::MAX, f64::min);
    for (name, at, foot, high, back) in TOWERS.iter().filter(|t| inner(dvec2(t.1.0, t.1.1))) {
        let Some(outline) = ring_at(map, *at) else { continue };
        let z = base(&outline);
        let whole = [Region { outline: mm(&outline), holes: vec![] }];
        let whole = if name.contains("ステーションワン") { [landmark::tower(name, whole[0].clone())] } else { whole };
        let outline = rings(&whole[0]).remove(0);
        let Some(top) = region::grow(&whole, -back * 1000.0).into_iter().max_by(|a, b| a.area().total_cmp(&b.area())) else { continue };
        let top = if name.contains("ステーションワン") { top } else { landmark::tower(name, top) };
        let podium = format!("{name} 低層部");
        for (n, r, h) in [(podium.as_str(), outline, *foot), (name, rings(&top).remove(0), *high)] {
            out.add(Plan { skin: low(n).unwrap_or_else(|| look(n, 0)), name: n.into(), storeys: 0, usage: 0, outline: r, body: Body3::Raised(vec![], (z - 0.5, z + h)) });
        }
    }
    let special = out.list.len();
    for (i, b) in city.iter().enumerate() {
        let outline = b.footprint();
        let size = area(&outline);
        if !inner(center(&outline)) || size < 12.0 || GONE.iter().any(|p| inside(dvec2(p.0, p.1), &outline)) || taken(&outline) || out.overlaps(&outline).iter().filter(|h| h.1 < special).map(|h| h.0).sum::<f64>() > size * 0.3e6 {
            continue;
        }
        let name = place.alias.iter().find(|a| b.name.is_empty() && inside(dvec2(a.0.0, a.0.1), &outline)).map_or(b.name.as_str(), |a| a.1).to_string();
        out.add(Plan { skin: look(&name, i), name, storeys: b.storeys, usage: b.usage, outline, body: Body3::Faces(b.faces.clone()) });
    }
    let known = out.list.len();
    for (i, b) in map.buildings.iter().enumerate() {
        if !inner(center(&b.outline)) || area(&b.outline) < 25.0 || taken(&b.outline) || out.covers(b, special..known, look) {
            continue;
        }
        let z = base(&b.outline);
        out.list.push(Plan { skin: look(&b.name, i + 5000), name: b.name.clone(), storeys: b.storeys, usage: 0, outline: b.outline.clone(), body: Body3::Raised(b.holes.clone(), (z - 0.5, z + tall(b))) });
    }
    out.list
}

/// 街並み全体を out に作る
pub fn command(dir: &Path, out: &Path) -> Result<()> {
    ensure!(!out.exists(), "{} がすでにある", out.display());
    let time = std::time::Instant::now();
    let source = Source::load(&[dir], HERE)?;
    let mut doc = common::create(out, HERE, SOURCE, &[("水面", river::LEVEL * 1000.0), ("地面", 3000.0)])?;
    let items = raise(&mut doc, &source, &ISLAND, &|_| None, &mut Stock::default())?;
    doc.commit("淀屋橋と中之島の街並みを配置", items);
    common::finish(doc, out, time)
}

/// 川の水面と、水面を除いて岸の高さで埋めた標高
pub fn shore(source: &Source, reach: f64) -> Result<(Vec<Region>, Dem)> {
    let water = river::water(&source.map.ways, reach + 50.0);
    ensure!(!water.is_empty(), "川の輪郭がない");
    let mut d = source.dem()?;
    d.drain(|p| within(p, &water));
    Ok((water, d))
}

/// 川を渡る橋
pub fn crossings(ways: &[Way], water: &[Region], dem: &Dem) -> Vec<Bridge> {
    let mut list = bridge::bridges(ways, FORMS, PLAIN, dem);
    // 梅田のデータも合わせて読むと、歩行者デッキや道路の高架が混じる
    list.retain(|b| region::meet(&[Region { outline: mm(&b.ring), holes: vec![] }], water).iter().map(Region::area).sum::<f64>() > 60e6);
    list
}

/// 点の上に道路の高架があれば、その下の空きの高さ（m）
pub type Over<'a> = &'a dyn Fn(DVec2) -> Option<f64>;

/// place の範囲の部材をすべて作る。over は、別に作る高架の位置。stock は、ほかの範囲とも共有する窓。
pub fn raise(doc: &mut Doc, source: &Source, place: &Place, over: Over, stock: &mut Stock) -> Result<crate::build::Items> {
    let (water, dem) = shore(source, place.reach)?;
    let (city, mut map) = (&source.city, source.map.clone());
    let bridges = if place.river { crossings(&map.ways, &water, &dem) } else { vec![] };
    // 橋の上の道は、地上の道と同じ扱いにし、高さだけを橋に合わせる
    for w in map.ways.iter_mut().filter(|w| !w.tag("highway").is_empty() && !w.tag("bridge").is_empty() && w.line.len() > 1) {
        let mid = w.line[w.line.len() / 2 - 1].midpoint(w.line[w.line.len() / 2]);
        if !w.tag("highway").starts_with("motorway") && bridges.iter().any(|b| inside(mid, &b.span.ring)) {
            w.tags.insert("layer".into(), "0".into());
        }
    }
    let net = Net::new(&map.ways, &city.lots);
    let own: Vec<Vec<DVec2>> = if place.river { std::iter::once(HALL).chain([BANK]).chain(LIBRARY).filter_map(|p| ring_at(&map, p)).collect() } else { vec![] };
    ensure!(!place.river || own.len() == 7, "中央公会堂、日本銀行旧館、図書館の輪郭が揃っていない（{}）", own.len());
    let guests = if place.alone { vec![] } else { common::guests(&city.buildings, place.lo, place.hi) };
    // 道路を決める前に、建物の輪郭が要る。地面の高さは標高データだけで決める。
    let bare = Land::new(dem, vec![], place.lo, place.hi);
    let taken: Vec<Vec<DVec2>> = own.iter().chain(&guests).cloned().collect();
    let plans = plans(&city.buildings, &map, &taken, &bare, place);
    // 道路と歩道を作らない所：建物と、橋のない水面。穴のない形にするため、水面は細かく切る。
    let decks: Vec<Region> = region::union(&bridges.iter().map(|b| mm(&b.ring)).collect::<Vec<_>>());
    let open = region::minus(&water, &decks);
    let mut solid: Vec<Ring> = plans.iter().map(|p| mm(&p.outline)).chain(taken.iter().map(|r| mm(r))).collect();
    let mut x = LO.x;
    while place.river && x < HI.x {
        for y in [LO.y, 0.0] {
            let cell = [Region { outline: mm(&[dvec2(x, y), dvec2(x + 40.0, y), dvec2(x + 40.0, y + 330.0), dvec2(x, y + 330.0)]), holes: vec![] }];
            solid.extend(region::meet(&open, &cell).into_iter().map(|r| r.outline));
        }
        x += 40.0;
    }
    let mut lots = city.lots.clone();
    lots.extend(bridges.iter().map(|b| vec![b.ring.iter().map(|p| p.extend(0.0)).collect()]));
    let paved = net.paved(&lots, &solid, place.lo, place.hi, false);
    let land = Land::bridged(bare.dem, paved, bridges.iter().map(|b| b.span.clone()).collect(), place.lo, place.hi);
    let high = Viaduct::new(&map.ways, place.reach, |p| land.dem.z(p));
    println!("{}  建物 {}  橋 {}  道路の面 {}", place.name, plans.len(), bridges.len(), land.roads.list.len());
    let area = Area { land: &land, net: &net, plans: &plans, map: &map, taken: &taken };
    let town = Town { place, area, water: &water, bridges: &bridges, high: &high, own: &own, over };
    Ok(town.compose(doc, &city.buildings, &city.lots, stock))
}

struct Town<'a> {
    place: &'a Place,
    area: Area<'a>,
    water: &'a [Region],
    bridges: &'a [Bridge],
    high: &'a Viaduct,
    /// classic.rs で個別に作る建物の輪郭
    own: &'a [Vec<DVec2>],
    over: Over<'a>,
}

impl Town<'_> {
    /// 街並みの部材をすべて作る
    fn compose(&self, doc: &mut Doc, all: &[gml::Building], lots: &[Rings], stock: &mut Stock) -> crate::build::Items {
        let mut s = Yard::new(doc, self.place.name, HERE);
        let mut night = Night::default();
        self.ground(&mut s);
        if self.place.river {
            self.river(&mut s, &mut night);
        }
        self.greens(&mut s);
        self.buildings(&mut s, &mut night, stock);
        if self.place.river {
            self.classics(&mut s, &mut night);
        }
        self.life(&mut s, &mut night);
        common::lights(&mut s, &night);
        if self.place.alone {
            Far { dem: &self.area.land.dem, water: self.water, bridges: self.bridges, areas: &[(LO, HI)], at: DVec2::ZERO, reach: FAR, tall: 40.0, skyline: SKYLINE }.build(&mut s, all, lots, &self.area.map.ways);
        }
        if self.place.river {
            self.shots(&mut s);
        }
        s.b.items
    }

    /// 橋の上か
    fn aloft(&self, p: DVec2) -> bool {
        self.bridges.iter().any(|b| inside(p, &b.span.ring))
    }

    /// 建物、水面、橋のない地面か
    fn dry(&self, p: DVec2) -> bool {
        self.place.inner(p) && !within(p, self.water) && !self.aloft(p)
    }

    /// 地面、車道と歩道、白線
    fn ground(&self, s: &mut Yard) {
        let (stone, base) = river::ground(self.area.land, self.water);
        self.area.ground(s, &stone, &base, [[152, 147, 138], [158, 148, 134]]);
    }

    /// 水面、護岸、橋、高速道路、船
    fn river(&self, s: &mut Yard, night: &mut Night) {
        use Material::{Concrete as RC, Panel as PN, Steel as ST};
        let mut put = |t: Type, m: &Soup| {
            let id = s.ty(t);
            s.spread(id, m);
        };
        put(plain("川の水面", Role::Site, PN, 35, [30, 46, 42], METAL), &river::surface(self.water));
        let (wall, cap, rail) = river::banks(self.area.land, self.water, self.place.reach + 50.0);
        put(plain("護岸", Role::Site, RC, 31, [128, 122, 110], [900.0, 450.0]), &wall);
        put(plain("護岸の笠石", Role::Site, RC, 31, [176, 172, 162], SLAB), &cap);
        put(plain("川沿いの柵", Role::Railing, ST, 1, [96, 100, 100], METAL), &rail);
        let mut rest = Works::default();
        for b in self.bridges {
            let mut w = Works { iron: std::mem::take(&mut rest.iron), bright: std::mem::take(&mut rest.bright), dark: std::mem::take(&mut rest.dark), road: std::mem::take(&mut rest.road), ..Works::default() };
            b.body(&mut w);
            b.parapet(&mut w, night);
            let named = |s: &str, t: [u8; 3]| format!("{s} {:02x}{:02x}{:02x}", t[0], t[1], t[2]);
            put(plain(&named("橋", b.form.tint), Role::Beam, RC, 31, b.form.tint, [1500.0, 750.0]), &w.stone);
            put(plain(&named("橋の鋼材", b.form.steel), Role::Beam, ST, 1, b.form.steel, METAL), &w.steel);
            rest = w;
        }
        put(plain("橋の灯具と鉄の高欄", Role::Railing, ST, 1, [52, 66, 58], METAL), &rest.iron);
        put(plain("橋の明るい金属の高欄", Role::Railing, ST, 1, [188, 192, 194], METAL), &rest.bright);
        put(plain("遠景 道路", Role::Site, RC, 33, [72, 73, 76], METAL), &rest.road);
        put(plain("橋の小アーチの奥", Role::Object, RC, 2, [58, 56, 54], METAL), &rest.dark);
        let blocked = self.area.blocked();
        let free = |p: DVec2| {
            let near = |r: f64| (0..8).map(move |i| p + DVec2::from_angle(i as f64 * TAU / 8.0) * r);
            !blocked(p) && !near(3.0).any(|q| self.aloft(q) || blocked(q)) && !near(2.4).any(|q| matches!(self.area.land.roads.of(q), Some(Use::Carriage | Use::Crossing)))
        };
        let foot = |p: DVec2| if within(p, self.water) { river::LEVEL - 1.5 } else { self.area.land.z(p) - 0.5 };
        let high = self.high.build(foot, free, blue, night);
        // 大江橋から西の、中之島の側の護岸を照らす青い光
        for r in self.water.iter().flat_map(rings) {
            for i in 0..r.len() {
                let (a, b) = (r[i], r[(i + 1) % r.len()]);
                let n = (b - a).normalize_or_zero().perp();
                // 川は左にある。北を向く護岸だけにする。
                if n.y > 0.7 && blue(a) && blue(b) && !self.aloft((a + b) / 2.0) {
                    river::beam(night.of(Glow::Blue), (a + n * 0.02).extend(river::LEVEL), (b + n * 0.02).extend(river::LEVEL), 0.08, (1.7, 1.85));
                }
            }
        }
        // 船着場
        let piers: Vec<Ring> = self.area.ways("man_made", &["pier"]).filter_map(|w| w.ring()).map(|r| mm(&r)).collect();
        let mut pier = Soup::default();
        crate::city::deck::slab(&mut pier, &region::union(&piers), river::LEVEL + 0.7, 0.8);
        put(plain("船着場", Role::Floor, RC, 34, [150, 146, 138], METAL), &pier);
        // 水上バスと、観光船
        let boats = [(dvec2(-150.0, -62.0), -0.10, 1.0), (dvec2(190.0, -110.0), 3.05, 0.8), (dvec2(40.0, 104.0), 2.75, 0.8)];
        let (mut hull, mut glass, mut trim) = (Soup::default(), Soup::default(), Soup::default());
        for (p, a, k) in boats {
            // 船首、船尾、両側が水の上にある所にだけ置く
            let d = DVec2::from_angle(a) * k;
            if [d * 12.0, d * -11.0, d.perp() * 4.0, d.perp() * -4.0].iter().all(|q| within(p + *q, self.water)) {
                boat(&mut hull, &mut glass, &mut trim, p, DVec2::from_angle(a), k);
                for x in [-0.6, 0.0, 0.6] {
                    night.of(Glow::White).block(p.extend(river::LEVEL + 2.5 * k), DVec2::from_angle(a), DVec3::new(9.0 * x * k - 1.2, -0.15, 0.0), DVec3::new(9.0 * x * k + 1.2, 0.15, 0.06), BASE);
                }
            }
        }
        put(plain("船 船体", Role::Object, ST, 1, [226, 226, 222], METAL), &hull);
        put(plain("船 ガラス", Role::Object, PN, 1, [190, 206, 210], METAL), &glass);
        put(plain("船 帯", Role::Object, ST, 1, [28, 72, 120], METAL), &trim);
        high.put(s);
    }

    /// 芝生、花壇、植え込み、公園の木
    fn greens(&self, s: &mut Yard) {
        use Material::Panel as PN;
        let solid: Vec<Region> = region::union(&self.area.plans.iter().map(|p| mm(&p.outline)).chain(self.own.iter().map(|r| mm(r))).collect::<Vec<_>>());
        let open = |list: Vec<Ring>| region::minus(&region::minus(&region::union(&list), &solid), self.water);
        let of = |k: &str, v: &[&str]| self.area.ways(k, v).filter_map(|w| w.ring()).collect::<Vec<_>>();
        let rings_of = |list: &[Vec<DVec2>]| list.iter().map(|r| mm(r)).collect::<Vec<_>>();
        let beds = of("landuse", &["flowerbed"]);
        let soil = open(rings_of(&beds));
        let mut grass = rings_of(&of("landuse", &["grass", "forest", "village_green"]));
        grass.extend(rings_of(&of("natural", &["wood", "shrubbery", "scrub"])));
        let grass = region::minus(&open(grass), &soil);
        let id = s.ty(plain("芝生", Role::Site, PN, 11, [98, 118, 62], METAL));
        s.spread(id, &drape(self.area.land, &grass, 0.10));
        let id = s.ty(plain("花壇の土", Role::Site, PN, 14, [92, 74, 56], METAL));
        s.spread(id, &drape(self.area.land, &soil, 0.12));
        let ponds: Vec<Ring> = self.area.ways("natural", &["water"]).filter(|w| w.tag("water") != "river").filter_map(|w| w.ring()).map(|r| mm(&r)).collect();
        let id = s.ty(plain("公園の池", Role::Site, PN, 35, [46, 66, 68], METAL));
        s.spread(id, &drape(self.area.land, &open(ponds), 0.11));

        let blocked = self.area.blocked();
        let mut used = Spread::new();
        self.area.map.trees.iter().for_each(|p| used.add(*p));
        let put = |s: &mut Yard, id: Id, p: DVec2, up: f64, angle: f64| s.b.object(id, (p.extend(self.area.land.roads.z(p).unwrap_or(self.area.land.z(p)) + up) * 1000.0).round(), angle);
        // ばら園などの花
        let flowers = [("ばら 赤", [196, 44, 58]), ("ばら 桃", [232, 142, 160]), ("ばら 白", [240, 234, 222]), ("ばら 黄", [234, 196, 70])].map(|(n, c)| s.ty(part(n, Part::Flowers, [1500.0, 900.0, 750.0], Some(c))));
        let mut n = 0;
        for (k, r) in beds.iter().enumerate() {
            let (lo, hi) = bounds(r.iter().copied());
            let step = 1.5;
            let size = ((hi - lo) / step).ceil();
            for i in 0..(size.x * size.y).min(2500.0) as usize {
                let q = lo + step * dvec2((i % size.x as usize) as f64 + 0.5, (i / size.x as usize) as f64 + 0.5);
                n += 1;
                if inside(q, r) && self.dry(q) && !blocked(q) && used.clear(q, 0.9) {
                    put(s, flowers[(pick(k * 7 + i / 6, 41) * 4.0) as usize], q, 0.05, snap(pick(n, 42) * 360.0, 45.0));
                }
            }
        }
        let wood = [("公園の木 高さ7m", 5000.0, 7000.0), ("公園の木 高さ9m", 6400.0, 9000.0), ("公園の木 高さ12m", 8400.0, 12_000.0)].map(|(n, w, h)| s.ty(part(n, Part::Tree, [w, w, h], None)));
        let free = |p: DVec2| !blocked(p) && !blocked(p + 2.0) && !blocked(p - 2.0) && self.dry(p) && !within(p, &self.high.list);
        self.area.grove(s, wood, (500.0, 6.0), &mut used, &mut n, free);
        for w in self.area.ways("natural", &["tree_row"]) {
            for (p, _) in steps(&w.line, 7.0) {
                if used.clear(p, 3.5) && !blocked(p) && self.dry(p) {
                    used.add(p);
                    n += 1;
                    put(s, wood[1], p, 0.0, snap(pick(n, 36) * 360.0, 45.0));
                }
            }
        }
        let hedge = s.ty(part("植え込み", Part::Hedge, [2100.0, 700.0, 900.0], None));
        for w in self.area.ways("barrier", &["hedge"]) {
            for (p, d) in steps(&w.line, 2.0) {
                if self.place.inner(p) && !within(p, self.water) {
                    put(s, hedge, p, 0.0, snap(d.to_angle().to_degrees(), 5.0));
                }
            }
        }
    }

    /// 建物の外壁、躯体、窓の明かり
    fn buildings(&self, s: &mut Yard, night: &mut Night, stock: &mut Stock) {
        let top = s.ty(plain("屋上", Role::Roof, Material::Concrete, 14, [150, 150, 146], METAL));
        let mut total = frame::Count::default();
        let mut roof = rooftop::Maker::default();
        let mut small = Maker::new(self.area.land, self.area.plans, self.place.signs, stock);
        for (seed, set) in common::sets(self.area.plans, |p| TOWERS.iter().find(|t| p.name.starts_with(t.0)).map(|t| t.0)).into_iter().enumerate() {
            let set = Set { seed, ..set };
            let (main, foot, high) = (set.main, set.foot, set.high);
            if set.of.len() == 1 && small.takes(main, high - foot, self.place.known.iter().any(|k| main.name.contains(k.0)) || main.name.contains("こども本の森")) {
                let i = self.area.plans.iter().position(|p| std::ptr::eq(p, main)).expect("一覧にある建物");
                let floors = small::levels(small.kind(main, i), main.storeys, foot, high);
                small.build(s, i, foot, &floors, false, top);
                continue;
            }
            let levels = shell::levels(&set.style, foot, high);
            let framed = set.size > FRAMED && !levels.is_empty() && !main.name.contains("こども本の森");
            for p in &set.of {
                self.shell(s, p, &set.style_of(p), foot, top, framed.then_some(&levels[..]));
                landmark::extras(s, &p.name, &p.outline, foot, p.span().1);
                if pick(seed, 94) < 0.6 {
                    set.shopfront(night, self.area.land, p);
                }
            }
            if high - foot > 60.0 {
                if let Some(q) = set.prisms().iter().filter(|q| q.z.1 / 1000.0 > high - 18.0).max_by(|a, b| region::size(&a.ring).total_cmp(&region::size(&b.ring))) {
                    night.beacons(&region::points(&q.ring).into_iter().map(|p| p / 1000.0).collect::<Vec<_>>(), q.z.1 / 1000.0 - shell::PARAPET.1);
                }
            }
            if !framed {
                // 上に張り出す屋根を重ねる建物では、その上の面に置く
                let over = main.name.contains("こども本の森").then(|| rooftop::Bare { roofs: crate::city::gear::roofs(main, main.span().1 + EAVES), taken: vec![], placed: false });
                small.crest(s, &set, over);
                continue;
            }
            let uses = program::usual(&main.name, set.size, levels.len() + 1, seed);
            let body = set.body(self.area.land, &levels, uses);
            let (n, bones) = frame::build(s, &body);
            total += n;
            let bare = roof.build(s, night, &rooftop::Site::of(&set), &body, bones.as_ref());
            small.crest(s, &set, Some(bare));
            lamps(night, &body, seed);
        }
        small.finish(s);
        if let Some(p) = self.area.plans.iter().find(|p| p.name.contains("こども本の森")) {
            // 外へ張り出す、薄い屋根
            let mut eaves = Soup::default();
            crate::city::deck::slab(&mut eaves, &region::grow(&[Region { outline: mm(&p.outline), holes: vec![] }], 1500.0), p.span().1 + EAVES, 0.4);
            let id = s.ty(plain("こども本の森の屋根", Role::Roof, Material::Concrete, 2, [184, 183, 178], METAL));
            s.lump(id, &eaves, 0.0);
            // 川沿いのテラスにある、青いりんごの彫刻
            let (at, z) = (APPLE, self.area.land.z(APPLE));
            let (mut apple, mut stem) = (Soup::default(), Soup::default());
            classic::lathe(&mut apple, at, 0.0, 28, &(0..=20).map(|i| {
                let t = i as f64 / 20.0 * std::f64::consts::PI;
                // 上と下がくぼんだ、りんごの輪郭
                (1.3 * t.sin().max(0.0) * (1.0 + 0.12 * (-t.cos()).max(0.0)), z + 1.25 - 1.2 * t.cos() * (1.0 - 0.28 * t.cos().abs().powi(6)))
            }).collect::<Vec<_>>());
            stem.column(at.extend(z + 1.9), 0.05, 0.75, BASE);
            for (n, c, m) in [("青りんご", [92, 158, 40], &apple), ("青りんごの軸", [70, 52, 36], &stem)] {
                let id = s.ty(plain(n, Role::Object, Material::Panel, 1, c, METAL));
                s.lump(id, m, 0.0);
            }
        }
        println!("{total}");
        println!("屋上 {}  設備 {}", roof.roofs, roof.units);
    }

    /// 1棟の外壁と屋上。foot は、低層部などを合わせた建物全体の足元の高さ。
    fn shell(&self, s: &mut Yard, p: &Plan, style: &Style, foot: f64, top: Id, open: Option<&[f64]>) {
        let cut = Carved::of(&p.name, &p.outline, foot);
        let look = Look { style: *style, parts: Parts::of(&p.name, foot), cut: cut.as_ref(), plain: open.is_some(), clear: true };
        let shell = match &p.body {
            Body3::Faces(f) => shell::dressed(f, &look, p.span().0, open),
            Body3::Raised(holes, z) => shell::raised(&p.outline, holes, &look, *z, open),
            Body3::Brick(_) => return,
        };
        // 低層部の上のくぼみには、舗装が要らない
        common::clad(s, self.area.land, p, &shell, cut.as_ref().filter(|c| c.z < foot + 20.0), foot, top);
    }

    /// 中央公会堂、日銀旧館、図書館
    fn classics(&self, s: &mut Yard, night: &mut Night) {
        use Material::{Concrete as RC, Panel as PN, Steel as ST};
        let z = |r: &[DVec2]| r.iter().map(|p| self.area.land.z(*p)).sum::<f64>() / r.len() as f64;
        let [hall, bank, main, north, south, ..] = self.own else { return };
        let list = [classic::hall(hall, z(hall), night), classic::bank(bank, z(bank), night), classic::library(&[main.clone(), north.clone(), south.clone()], z(main), night)];
        for (name, tint, c) in [("公会堂", [186, 182, 170], &list[0]), ("日銀旧館", [158, 158, 154], &list[1]), ("図書館", [166, 162, 152], &list[2])] {
            let Classic { brick, stone, copper, slate, iron } = c;
            for (t, m) in [
                (plain("歴史的建築 赤れんが", Role::Wall, RC, 3, [156, 80, 62], [215.0, 65.0]), brick), (plain(&format!("歴史的建築 石 {name}"), Role::Wall, RC, 31, tint, [900.0, 450.0]), stone),
                (plain("歴史的建築 緑青の屋根", Role::Roof, ST, 10, [112, 144, 128], METAL), copper), (plain("歴史的建築 スレートの屋根", Role::Roof, RC, 28, [92, 96, 98], METAL), slate),
                (plain("歴史的建築 窓枠と扉", Role::Object, PN, 1, [70, 66, 58], METAL), iron),
            ] {
                let id = s.ty(t);
                s.lump(id, m, 0.0);
            }
        }
        // 図書館の渡り廊下
        let look = Style { floor: 4.6, ground: 4.6, bay: 3.0, pier: 1.4, band: 1.8, ..MASONRY };
        for r in &self.own[5..] {
            let b = shell::from_outline(r, &[], &look, (z(r) - 0.5, z(r) + 12.0), None);
            let id = s.ty(plain("歴史的建築 石 図書館", Role::Wall, RC, 31, [166, 162, 152], [900.0, 450.0]));
            s.lump(id, &b.wall, 0.0);
            s.lump(id, &b.top, 0.0);
        }
    }

    /// 街路樹、街灯、信号機、人、車
    fn life(&self, s: &mut Yard, night: &mut Night) {
        let blocked = self.area.blocked();
        let land = self.area.land;
        let trees: Vec<DVec2> = self.area.map.trees.iter().copied().filter(|p| !within(*p, self.water) && !within(*p, &self.high.list)).collect();
        let mut list = street::furnish(land, &trees, Mood { yards: false, cars: false, crowd: self.place.crowd }, &blocked);
        // 橋には、専用の灯具があるので、木と街灯を置かない
        list.retain(|t| { let p = t.at.truncate(); matches!(t.of, Thing::Person | Thing::Car) || !self.aloft(p) && !within(p, &self.high.list) });
        // 御堂筋のいちょう並木は、ほかの街路樹と分ける
        let line: Vec<&Way> = self.area.ways("name", &["御堂筋"]).filter(|w| !w.tag("highway").is_empty()).collect();
        let near = |p: DVec2| line.iter().any(|w| w.line.windows(2).any(|q| { let d = q[1] - q[0]; p.distance(q[0] + d * ((p - q[0]).dot(d) / d.length_squared().max(1e-9)).clamp(0.0, 1.0)) < 30.0 }));
        let ginkgo = [("いちょう 高さ13m", 6200.0, 13_000.0), ("いちょう 高さ15m", 7000.0, 15_000.0)].map(|(n, w, h)| s.ty(part(n, Part::Tree, [w, w, h], Some([150, 152, 58]))));
        let (rows, mut list): (Vec<Spot>, Vec<Spot>) = list.into_iter().partition(|t| t.of == Thing::Tree && (self.over)(t.at.truncate()).is_none() && near(t.at.truncate()));
        for (i, t) in rows.iter().enumerate() {
            s.b.object(ginkgo[(pick(i, 44) * 2.0) as usize], (t.at * 1000.0).round(), snap(t.angle, 45.0));
        }
        list.extend(self.area.net.cars(land, false));
        // 高架の下には、高さの足りる所にだけ、人と車を置く
        list.retain(|t| (self.over)(t.at.truncate()).is_none_or(|h| h > 5.0 && matches!(t.of, Thing::Person | Thing::Car)));
        list.extend(self.high.cars(|p| self.place.inner(p)));
        // 公園と川沿いの歩道の人と、低い庭園灯
        let free = |p: DVec2| !blocked(p) && self.dry(p);
        let mut crowd = Crowd::new();
        self.area.people(&mut crowd, 0.09, free);
        self.area.bollards(s, 10.0, free);
        list.extend(crowd.list);
        night.cars(&list);
        s.things(&list);
        self.area.signals(s, &blocked, |p| (self.over)(p).is_none());
    }

    /// 保存した視点：位置（m）、向きと仰角（度）、時刻やレンズ
    fn shots(&self, s: &mut Yard) {
        s.shot("上空から 東を見る", [-430.0, -70.0, 150.0], 8.0, -20.0, |s| (s.hour, s.lens, s.haze) = (13.5, 24.0, 0.2));
        s.shot("上空から 西を見る", [330.0, -30.0, 105.0], 174.0, -20.0, |s| (s.hour, s.lens, s.haze) = (10.0, 24.0, 0.2));
        s.shot("中央公会堂の正面", [112.0, 0.4, 4.6], 178.0, 9.0, |s| (s.hour, s.lens, s.haze) = (9.5, 26.0, 0.2));
        s.shot("淀屋橋と土佐堀川", [-120.0, -66.0, 4.6], 178.0, 4.0, |s| (s.hour, s.lens, s.haze) = (10.0, 26.0, 0.3));
        s.shot("御堂筋 淀屋橋の上", [-236.0, -20.0, 5.6], -92.0, 7.0, |s| (s.hour, s.lens, s.haze) = (13.0, 22.0, 0.3));
        s.shot("水晶橋と高速道路", [-104.0, 128.0, 4.2], -2.0, 4.0, |s| (s.hour, s.lens, s.haze) = (14.0, 26.0, 0.3));
        s.shot("日本銀行旧館", [-206.0, 26.0, 4.8], 176.0, 6.0, |s| (s.hour, s.lens, s.haze) = (9.5, 24.0, 0.2));
        s.shot("図書館と中央公会堂", [-58.0, -50.0, 24.0], 68.0, -14.0, |s| (s.hour, s.lens, s.haze) = (13.0, 24.0, 0.2));
        s.shot("ばら園と難波橋", [482.0, -88.0, 14.0], 172.0, -6.0, |s| (s.hour, s.lens, s.haze) = (10.0, 22.0, 0.3));
        s.shot("淀屋橋から西を見る", [-246.0, -61.0, 6.2], 166.0, 10.0, |s| (s.hour, s.lens, s.haze) = (13.5, 26.0, 0.1));
        s.shot("青りんごと堂島川", [250.5, -28.5, 3.9], 30.0, 6.0, |s| (s.hour, s.lens, s.haze) = (13.5, 24.0, 0.1));
        s.shot("夜景 大江橋から西を見る", [-234.0, 142.0, 6.4], 172.0, 8.0, |s| (s.hour, s.lens, s.haze, s.exposure, s.glow) = (18.6, 26.0, 0.1, -1.2, 0.1));
        s.shot("こども本の森", [232.0, -66.0, 4.8], 40.0, 7.0, |s| (s.hour, s.lens, s.haze) = (13.5, 24.0, 0.1));
        s.shot("夕方 土佐堀川", [8.0, -78.0, 5.6], 178.0, 4.0, |s| (s.hour, s.lens, s.haze, s.glow) = (17.0, 26.0, 0.6, 0.3));
        s.shot("屋上 淀屋橋ステーションワン", [-120.0, -245.0, 195.0], 134.2, -23.8, |s| (s.hour, s.lens, s.haze) = (13.0, 28.0, 0.1));
        s.shot("屋上 淀屋橋の上空から", [-330.0, -420.0, 250.0], 55.2, -26.6, |s| (s.hour, s.lens, s.haze) = (13.0, 24.0, 0.1));
        s.shot("夜景 屋上 淀屋橋の上空から", [-330.0, -420.0, 250.0], 55.2, -26.6, |s| (s.hour, s.lens, s.haze, s.exposure, s.glow) = (18.6, 24.0, 0.1, -1.3, 0.1));
        s.shot("夜景 屋上 淀屋橋ステーションワン", [-120.0, -245.0, 195.0], 134.2, -23.8, |s| (s.hour, s.lens, s.haze, s.exposure, s.glow) = (18.6, 28.0, 0.1, -1.3, 0.1));
        s.shot("夜景 上空から", [-430.0, -70.0, 150.0], 8.0, -20.0, |s| (s.hour, s.lens, s.haze, s.clouds, s.exposure, s.glow) = (18.4, 24.0, 0.2, 0.1, -1.2, 0.1));
        s.shot("夜景 中央公会堂", [112.0, 0.4, 4.6], 178.0, 9.0, |s| (s.hour, s.lens, s.haze, s.exposure, s.glow) = (18.2, 26.0, 0.1, -1.2, 0.1));
        s.shot("夜景 水晶橋", [-104.0, 128.0, 4.2], -2.0, 4.0, |s| (s.hour, s.lens, s.haze, s.exposure, s.glow) = (18.2, 26.0, 0.1, -1.2, 0.1));
        s.shot("夜景 土佐堀川", [8.0, -78.0, 5.6], 178.0, 4.0, |s| (s.hour, s.lens, s.haze, s.exposure, s.glow) = (18.2, 26.0, 0.1, -1.2, 0.1));
    }
}

/// 窓の明かり：天井の下の、線状の照明。外から見える、外壁に近い所にだけ並べる。階の3割ほどは消しておく。
fn lamps(night: &mut Night, b: &frame::Body, seed: usize) {
    let a = DVec2::from_angle(b.angle);
    let tops: Vec<(Vec<DVec2>, f64)> = b.prisms.iter().map(|p| (region::points(&p.ring).into_iter().map(|q| q / 1000.0).collect(), p.z.1 / 1000.0 - shell::PARAPET.1)).collect();
    for (k, plate) in frame::plates(b).iter().enumerate() {
        let Some(above) = b.floors.get(k + 1).copied().or_else(|| b.floors.get(k).map(|z| z + 4000.0)) else { continue };
        let (floor, z) = (b.floors[k] / 1000.0, above / 1000.0 - 1.05);
        let deep = region::grow(plate, -9000.0);
        // 全体のついた階、一部だけの階、ほとんど消えた階がある
        let busy = if k == 0 { 0.95 } else { [0.97, 0.97, 0.9, 0.55, 0.3, 0.05][(pick(seed * 61 + k, 403) * 6.0) as usize] };
        for (i, p) in crate::city::deck::posts(&region::grow(plate, -1600.0), b.angle, 4.2, |p| !within(p, &deep)).into_iter().enumerate() {
            // 最上階では、屋根の下に収める。天井が低すぎる所には置かない。
            let roof = tops.iter().filter(|t| inside(p, &t.0)).map(|t| t.1).fold(f64::MIN, f64::max);
            let z = z.min(roof - 0.9);
            if z < floor + 1.9 {
                continue;
            }
            // 部屋ごとに、まとめてつける
            let room = (dvec2(p.dot(a), p.dot(a.perp())) / 14.0).floor();
            let m = seed * 977 + k * 61 + (room.x + 40.0) as usize * 13 + (room.y + 40.0) as usize * 7;
            if pick(m, 401) < busy && pick(i, 402) < 0.95 {
                night.strip(floor_glow(seed, k), (p - a * 1.3).extend(z), (p + a * 1.3).extend(z), 0.3);
            }
        }
    }
}

/// 背の低い遊覧船。p は中心、d は進む向き、k は大きさの比。
fn boat(hull: &mut Soup, glass: &mut Soup, trim: &mut Soup, p: DVec2, d: DVec2, k: f64) {
    let z = river::LEVEL;
    let at = |x: f64, y: f64, h: f64| (p + d.rotate(dvec2(x, y) * k)).extend(z + h * k);
    let shape = [(-11.0, -2.4), (7.0, -2.4), (10.5, -1.2), (12.0, 0.0), (10.5, 1.2), (7.0, 2.4), (-11.0, 2.4)];
    for i in 0..shape.len() {
        let (a, b) = (shape[i], shape[(i + 1) % shape.len()]);
        let quad = |s: f64, z0: f64, z1: f64| vec![at(a.0 * s, a.1 * s, z0), at(b.0 * s, b.1 * s, z0), at(b.0 * s, b.1 * s, z1), at(a.0 * s, a.1 * s, z1)];
        hull.face(&[quad(1.0, -0.3, 1.1)], BASE);
        trim.face(&[quad(1.006, 0.6, 0.85)], BASE);
    }
    hull.face(&[shape.map(|q| at(q.0, q.1, 1.1)).to_vec()], BASE);
    let block = |s: &mut Soup, lo: (f64, f64, f64), hi: (f64, f64, f64), mat: u8| s.block(p.extend(z), d, DVec3::new(lo.0, lo.1, lo.2) * k, DVec3::new(hi.0, hi.1, hi.2) * k, mat);
    block(glass, (-9.5, -2.0, 1.1), (6.5, 2.0, 2.5), GLASS);
    block(hull, (-9.9, -2.15, 2.5), (6.9, 2.15, 2.68), BASE);
    for x in 0..9 {
        for y in [-2.03, 1.97] {
            block(hull, (-9.5 + x as f64 * 1.98, y, 1.1), (-9.4 + x as f64 * 1.98, y + 0.06, 2.5), BASE);
        }
    }
    block(hull, (-8.0, -1.6, 1.12), (5.4, 1.6, 1.5), BASE);
    block(trim, (6.5, -1.5, 1.1), (7.6, 1.5, 1.7), WINDOW);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_choose_the_look() {
        assert!(look(KNOWN, "大阪市役所", 0) != look(KNOWN, "日本銀行(大阪支店)", 0));
        assert!(low("淀屋橋ゲートタワー 低層部").is_some() && low("淀屋橋ゲートタワー").is_none());
        assert!(KNOWN.iter().map(|k| k.1).chain(LOW.iter().map(|l| l.1)).chain(SKYLINE.iter().map(|k| k.2)).chain(COMMON).all(|k| (1..=FINISHES.len()).contains(&(k.finish as usize))));
    }

    #[test]
    fn boats_float_on_the_water() {
        let (mut a, mut b, mut c) = (Soup::default(), Soup::default(), Soup::default());
        boat(&mut a, &mut b, &mut c, DVec2::ZERO, DVec2::X, 1.0);
        let low = a.pos.iter().map(|p| p.z).fold(f64::MAX, f64::min);
        assert!(low < river::LEVEL && a.pos.iter().all(|p| p.z < river::LEVEL + 3.0) && !b.idx.is_empty());
    }

    #[test]
    fn lamps_stay_below_the_roof() {
        // 3階の床から屋根までが 2.5m しかない部分と、4m ある部分
        let ring = |x: f64| mm(&crate::build::corners(dvec2(x, 0.0), dvec2(x + 30.0, 30.0)));
        let top = |z: f64| (0.0, (z + shell::PARAPET.1) * 1000.0);
        let prisms = vec![frame::Prism { ring: ring(0.0), z: top(10.5), over: false }, frame::Prism { ring: ring(30.0), z: top(12.0), over: false }];
        let body = frame::Body { prisms, angle: 0.0, floors: vec![0.0, 4000.0, 8000.0], voids: vec![], seed: 1, uses: vec![], zones: vec![] };
        let mut night = Night::default();
        lamps(&mut night, &body, 1);
        let all: Vec<DVec3> = night.lit.values().flat_map(|m| m.pos.iter().copied()).collect();
        assert!(!all.is_empty() && all.iter().all(|p| p.z < if p.x < 28.0 { 10.5 } else { 12.0 } - 0.3));
        // 天井の低い部分の3階には置かない
        assert!(all.iter().any(|p| p.x > 32.0 && p.z > 8.5) && !all.iter().any(|p| p.x < 28.0 && p.z > 8.5));
    }
}
