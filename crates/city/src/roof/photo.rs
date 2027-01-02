//! 空中写真から読み取った、屋上の設備、ヘリポート、床の色の配置。
//!
//! 国土地理院の地図（地理院地図）の写真を画面で見て、位置と大きさを読み取った。写真そのものは使っていない。
//! 高い建物の屋根は、写真では外側へずれて写るので、3D都市モデルの屋根の輪郭に重ねてから読んだ。
//! 位置の誤差は 1〜3m ほど。設備の種類と高さは、写真の見え方からの推定。
//! 写真より後に建った建物は入れていない。

use crate::deck;
use crate::frame::{self, Body};
use crate::land::bounds;
use crate::night::Night;
use crate::rooftop::{Maker, Pad, Parts, Rect, Roof, Sign, Unit, louver_box, rescue, sheet};
use crate::site::{METAL, Yard, plain};
use crate::soup::Soup;
use crate::street::{Spot, Thing, pick};
use light_bim::doc::*;
use light_bim::geometry::BASE;
use light_bim::region::{self, Region};
use glam::{DVec2, DVec3, dvec2, dvec3};
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};

/// 写真から読み取った、屋上の色
type Tint = [u8; 3];
const ORANGE: Tint = [204, 168, 128];
const WHITE: Tint = [222, 220, 212];
const BROWN: Tint = [150, 118, 90];
const UMBER: Tint = [112, 106, 98];
const SLATE: Tint = [78, 88, 98];
const SILVER: Tint = [158, 166, 176];
const PINK: Tint = [210, 194, 192];
const COPPER: Tint = [124, 150, 138];
const TURF: Tint = [66, 84, 50];
const RED: Tint = [186, 92, 86];
const LIME: Tint = [150, 182, 108];

/// 屋上の物の種類
#[derive(Clone, Copy)]
enum Kind {
    /// ヘリポートや緊急救助用スペースの床。色と、円いかどうか。
    Pad(Tint, bool),
    /// 同じ設備を、範囲いっぱいに並べる
    Rows(Unit),
    /// 箱型の設備や機械室。高さと色。
    Block(f64, Tint),
    /// 床の色
    Paint(Tint),
    /// 範囲の中の、緩く傾いた屋根の色
    Slope(Tint),
    /// 植え込み
    Plant,
    /// 駐車場
    Cars,
    /// 屋根を覆う格子の枠
    Grid,
}

/// 種類、中心（m）、大きさ（建物の東西に近い向き、南北に近い向き）
struct Item(Kind, (f64, f64), (f64, f64));

/// 1棟の読み取り
pub struct Survey {
    name: &'static str,
    /// 建物の中にある点。同じ名前の別の建物と区別する。
    at: (f64, f64),
    /// 床の色。なければ、保護コンクリートの色のまま。
    pub floor: Option<Tint>,
    /// 建物の向き（度）。低層部と向きの違う建物だけに入れる。
    turn: Option<f64>,
    items: &'static [Item],
}

use Kind::*;
use Unit::*;

/// 写真から読み取った屋上の一覧
const SURVEYS: [Survey; 32] = [
    // 梅田
    Survey { name: "北館", at: (-170.0, 260.0), floor: None, turn: None, items: &[
        Item(Pad(WHITE, false), (-181.0, 377.0), (26.0, 19.0)),
        Item(Rows(Chiller), (-180.0, 361.0), (26.0, 5.5)),
        Item(Rows(Air), (-178.0, 397.0), (24.0, 5.5)),
        Item(Rows(Fan), (-199.0, 380.0), (3.5, 34.0)),
        Item(Pad(ORANGE, false), (-187.0, 259.0), (20.0, 23.0)),
        Item(Rows(Tower), (-182.0, 281.0), (14.0, 12.0)),
        Item(Rows(Air), (-166.0, 274.0), (8.0, 22.0)),
        Item(Rows(Air), (-171.0, 255.0), (6.5, 16.0)),
        Item(Rows(Tower), (-183.0, 241.0), (22.0, 6.5)),
        Item(Rows(Fan), (-181.0, 234.5), (24.0, 3.0)),
    ] },
    Survey { name: "南館", at: (-159.0, 147.0), floor: Some(SILVER), turn: None, items: &[
        Item(Rows(Air), (-164.0, 147.0), (6.5, 26.0)),
        Item(Block(3.0, WHITE), (-154.0, 157.0), (9.0, 8.0)),
        Item(Block(3.0, WHITE), (-150.0, 143.0), (10.0, 10.0)),
        Item(Rows(Chiller), (-160.0, 167.5), (24.0, 3.5)),
        Item(Rows(Fan), (-143.0, 128.0), (12.0, 3.0)),
    ] },
    Survey { name: "ノースゲートビルディング", at: (-190.0, -30.0), floor: None, turn: None, items: &[
        Item(Pad(SLATE, false), (-184.5, -50.0), (17.5, 21.0)),
        Item(Rows(Chiller), (-40.7, 18.1), (115.0, 5.4)),
        Item(Rows(Chiller), (-44.3, 24.3), (115.0, 5.4)),
        Item(Paint(TURF), (-78.0, 31.5), (20.0, 18.0)),
    ] },
    Survey { name: "サウスゲートビルディング", at: (5.0, -105.0), floor: Some(SILVER), turn: None, items: &[
        Item(Rows(Tower), (8.0, -124.0), (9.0, 13.0)),
        Item(Rows(Tower), (-30.0, -145.0), (9.0, 13.0)),
    ] },
    Survey { name: "大阪梅田ツインタワーズ・ノース", at: (210.0, -70.0), floor: Some(SLATE), turn: None, items: &[
        Item(Pad(ORANGE, false), (211.0, -74.0), (24.0, 24.0)),
        Item(Rows(Chiller), (212.0, -57.0), (56.0, 3.2)),
        Item(Rows(Air), (211.0, -91.5), (18.0, 6.5)),
        Item(Rows(Chiller), (196.0, -91.5), (9.0, 3.2)),
        Item(Rows(Chiller), (226.0, -91.5), (9.0, 3.2)),
        Item(Paint(ORANGE), (176.0, -68.0), (7.0, 20.0)),
        Item(Paint(ORANGE), (245.0, -62.0), (7.0, 16.0)),
        Item(Block(3.2, SLATE), (183.0, -75.0), (5.0, 12.0)),
        Item(Rows(Air), (227.5, -66.0), (6.5, 6.5)),
        Item(Rows(Air), (227.5, -83.0), (6.5, 6.5)),
    ] },
    Survey { name: "大阪富国生命ビル", at: (340.0, -80.0), floor: Some(SILVER), turn: None, items: &[
        Item(Pad(ORANGE, false), (340.3, -78.5), (23.0, 23.0)),
        Item(Rows(Tower), (317.5, -81.0), (9.0, 20.5)),
        Item(Rows(Chiller), (357.0, -78.0), (6.5, 20.0)),
    ] },
    Survey { name: "阪急グランドビル", at: (238.0, 25.0), floor: Some(BROWN), turn: None, items: &[
        Item(Rows(Tower), (229.0, 28.0), (5.0, 13.0)),
        Item(Rows(Tower), (238.0, 28.0), (5.0, 13.0)),
        Item(Rows(Tower), (247.0, 28.0), (5.0, 13.0)),
        Item(Rows(Fan), (238.0, 17.5), (22.0, 3.0)),
        Item(Rows(Air), (228.0, 5.0), (6.5, 9.0)),
        Item(Rows(Chiller), (227.5, -13.0), (6.5, 14.0)),
        Item(Rows(Fan), (246.0, -5.0), (8.0, 3.0)),
    ] },
    Survey { name: "HEP NAVIO", at: (315.0, 40.0), floor: None, turn: None, items: &[
        Item(Paint(UMBER), (305.0, -2.0), (26.0, 24.0)),
        Item(Rows(Chiller), (298.5, 42.0), (3.5, 24.0)),
        Item(Rows(Fan), (299.0, 62.0), (4.0, 6.0)),
    ] },
    // 屋上の駐車場と、4列の赤い屋根
    Survey { name: "大阪梅田駅", at: (190.0, 140.0), floor: None, turn: None, items: &[
        Item(Slope(RED), (180.0, 226.0), (96.0, 104.0)),
        Item(Cars, (165.0, 320.0), (84.0, 64.0)),
        Item(Rows(Fan), (183.0, 152.0), (30.0, 3.0)),
        Item(Rows(Chiller), (222.0, 142.0), (3.5, 16.0)),
    ] },
    Survey { name: "大阪工業大学梅田キャンパス", at: (345.0, 272.0), floor: Some(SILVER), turn: None, items: &[
        Item(Pad(SLATE, false), (339.0, 274.5), (19.0, 15.0)),
        Item(Rows(Chiller), (323.0, 270.0), (3.5, 18.0)),
        Item(Rows(Chiller), (366.5, 273.0), (6.5, 16.0)),
    ] },
    Survey { name: "ヤンマー本社ビル", at: (275.0, 262.0), floor: Some(SILVER), turn: None, items: &[
        Item(Pad(PINK, true), (269.0, 247.0), (15.0, 15.0)),
        Item(Paint(BROWN), (272.5, 262.0), (4.5, 13.0)),
        Item(Rows(Air), (280.5, 256.0), (6.5, 12.0)),
        Item(Rows(Chiller), (276.5, 269.0), (3.5, 9.0)),
    ] },
    Survey { name: "ABC-MART梅田ビル", at: (275.0, 195.0), floor: Some(UMBER), turn: None, items: &[
        Item(Rows(Air), (270.0, 204.0), (7.0, 9.0)),
        Item(Block(3.4, WHITE), (280.0, 205.0), (5.0, 15.0)),
        Item(Rows(Fan), (274.0, 187.0), (10.5, 17.0)),
        Item(Block(2.6, PINK), (289.0, 178.5), (6.0, 6.0)),
    ] },
    Survey { name: "ハービスENT", at: (-190.0, -370.0), floor: Some(SILVER), turn: None, items: &[
        Item(Pad(SLATE, true), (-220.5, -393.0), (27.0, 27.0)),
        Item(Paint(BROWN), (-162.0, -347.0), (24.0, 17.0)),
        Item(Paint(BROWN), (-160.0, -373.0), (30.0, 20.0)),
        Item(Rows(Air), (-179.5, -346.0), (6.5, 18.0)),
        Item(Rows(Air), (-146.5, -347.0), (6.5, 18.0)),
        Item(Rows(Chiller), (-160.0, -333.5), (24.0, 3.5)),
    ] },
    Survey { name: "ヒルトンプラザ ウエスト", at: (-108.0, -345.0), floor: Some(SLATE), turn: None, items: &[
        Item(Rows(Tower), (-108.5, -331.0), (10.0, 13.0)),
        Item(Rows(Tower), (-108.5, -361.0), (10.0, 13.0)),
    ] },
    Survey { name: "ヒルトンプラザ イースト", at: (-48.0, -340.0), floor: Some(SILVER), turn: Some(-1.7), items: &[
        Item(Paint(SLATE), (-46.5, -348.0), (12.0, 23.0)),
        Item(Rows(Tower), (-46.5, -348.0), (10.0, 20.0)),
        Item(Rows(Fan), (-41.0, -317.0), (2.5, 5.5)),
    ] },
    Survey { name: "大阪駅前第4ビル", at: (220.0, -350.0), floor: Some(BROWN), turn: Some(0.0), items: &[
        Item(Rows(Tower), (219.5, -338.0), (32.0, 6.5)),
        Item(Rows(Tower), (225.0, -361.0), (32.0, 6.5)),
        Item(Rows(Chiller), (242.0, -337.5), (8.0, 6.0)),
        Item(Rows(Air), (197.0, -342.0), (7.0, 12.0)),
        Item(Rows(Air), (198.0, -360.0), (7.0, 9.0)),
        Item(Rows(Air), (247.0, -348.0), (7.0, 12.0)),
        Item(Rows(Air), (247.0, -361.0), (7.0, 6.5)),
    ] },
    Survey { name: "株式会社NTTドコモ(関西支社)", at: (110.0, -350.0), floor: Some(SILVER), turn: None, items: &[
        Item(Pad(SLATE, false), (110.0, -350.0), (16.8, 22.0)),
        Item(Rows(Air), (102.0, -334.0), (13.5, 6.5)),
        Item(Rows(Air), (119.0, -366.5), (13.5, 6.5)),
    ] },
    Survey { name: "E-MA", at: (185.0, -265.0), floor: None, turn: None, items: &[
        Item(Pad(ORANGE, false), (182.0, -255.5), (14.0, 14.0)),
        Item(Rows(Air), (191.0, -266.0), (6.5, 13.5)),
        Item(Rows(Air), (182.5, -271.0), (6.5, 13.0)),
        Item(Rows(Chiller), (174.0, -266.0), (3.5, 26.0)),
    ] },
    Survey { name: "大和ハウス大阪ビル", at: (-345.0, -378.0), floor: None, turn: None, items: &[
        Item(Pad(PINK, false), (-343.5, -377.5), (9.5, 10.0)),
        Item(Block(2.4, WHITE), (-352.0, -366.5), (7.0, 6.5)),
        Item(Block(2.4, WHITE), (-335.0, -387.5), (7.0, 6.5)),
        Item(Rows(Chiller), (-357.0, -383.0), (6.5, 26.0)),
    ] },
    // 中之島
    Survey { name: "新 ダイビル", at: (-385.0, 240.0), floor: Some(SILVER), turn: None, items: &[
        Item(Pad(ORANGE, false), (-383.0, 242.3), (24.0, 16.0)),
        Item(Rows(Chiller), (-395.0, 229.0), (15.0, 3.2)),
        Item(Rows(Chiller), (-371.5, 229.0), (16.0, 3.2)),
        Item(Rows(Fan), (-415.0, 236.0), (3.0, 22.0)),
        Item(Rows(Air), (-404.5, 242.0), (6.5, 13.0)),
        Item(Block(3.6, SLATE), (-363.5, 246.5), (10.0, 8.0)),
        Item(Rows(Air), (-359.0, 237.0), (13.5, 6.0)),
    ] },
    Survey { name: "堂島 関電 ビルディング", at: (-70.0, 218.0), floor: None, turn: None, items: &[
        Item(Rows(Tower), (-76.0, 209.0), (27.0, 6.5)),
        Item(Block(3.0, WHITE), (-60.0, 218.0), (5.0, 6.0)),
        Item(Block(2.6, SILVER), (-70.0, 219.5), (9.0, 8.0)),
        Item(Rows(Air), (-83.5, 221.0), (6.5, 6.5)),
        Item(Rows(Chiller), (-74.0, 231.0), (20.0, 3.5)),
    ] },
    Survey { name: "堂島 ビルディング", at: (-170.0, 230.0), floor: Some(SILVER), turn: None, items: &[
        Item(Rows(Tower), (-160.0, 241.0), (14.0, 12.5)),
        Item(Block(2.8, WHITE), (-178.0, 235.0), (2.5, 14.0)),
        Item(Rows(Air), (-173.0, 224.0), (7.0, 6.5)),
        Item(Block(3.2, WHITE), (-164.0, 211.0), (8.0, 6.0)),
        Item(Rows(Air), (-175.0, 209.0), (7.0, 10.0)),
        Item(Block(3.0, SILVER), (-175.0, 259.0), (8.0, 9.0)),
    ] },
    // 緑色の屋根と、縁を回る植え込み
    Survey { name: "大阪市役所", at: (-120.0, 25.0), floor: None, turn: None, items: &[
        Item(Paint(COPPER), (-111.0, 6.0), (92.0, 8.0)),
        Item(Paint(COPPER), (-111.0, 37.0), (92.0, 6.0)),
        Item(Paint(BROWN), (-164.0, 23.0), (8.0, 34.0)),
        Item(Block(4.2, UMBER), (-125.0, 22.0), (22.0, 20.0)),
        Item(Block(2.4, BROWN), (-146.0, 22.0), (8.0, 15.0)),
        Item(Block(2.6, WHITE), (-106.0, 19.0), (6.0, 12.0)),
        Item(Rows(Chiller), (-88.0, 22.0), (20.0, 11.0)),
        Item(Plant, (-118.0, 50.0), (88.0, 4.0)),
        Item(Plant, (-118.0, -2.0), (88.0, 3.0)),
    ] },
    Survey { name: "本館", at: (60.0, 245.0), floor: Some(WHITE), turn: None, items: &[
        Item(Rows(Chiller), (47.0, 250.0), (32.0, 6.5)),
        Item(Block(3.0, SILVER), (68.0, 246.0), (6.0, 6.5)),
        Item(Rows(Air), (80.0, 243.0), (13.5, 6.0)),
    ] },
    Survey { name: "別館", at: (153.0, 231.0), floor: Some(UMBER), turn: None, items: &[
        Item(Rows(Air), (143.0, 233.0), (7.0, 9.5)),
        Item(Rows(Tower), (154.0, 231.0), (5.0, 7.0)),
        Item(Rows(Tower), (165.0, 229.0), (9.0, 7.0)),
    ] },
    Survey { name: "住友ビルディング", at: (-385.0, -163.0), floor: Some(PINK), turn: None, items: &[
        Item(Block(4.6, WHITE), (-385.0, -163.0), (22.0, 48.0)),
        Item(Rows(Air), (-404.0, -131.0), (13.5, 9.5)),
        Item(Rows(Air), (-366.0, -130.0), (13.5, 9.5)),
        Item(Rows(Tower), (-403.5, -178.0), (5.0, 13.0)),
        Item(Rows(Tower), (-365.0, -182.0), (9.0, 20.0)),
        Item(Rows(Air), (-401.0, -193.0), (13.5, 6.5)),
        Item(Rows(Chiller), (-383.0, -199.5), (44.0, 3.0)),
    ] },
    Survey { name: "淀屋橋 odona", at: (-307.0, -262.0), floor: Some(SILVER), turn: None, items: &[
        Item(Paint(ORANGE), (-330.0, -237.0), (11.0, 13.0)),
        Item(Paint(ORANGE), (-328.0, -283.0), (12.0, 17.0)),
        Item(Rows(Air), (-309.0, -237.5), (13.5, 9.5)),
        Item(Rows(Air), (-293.0, -237.5), (13.5, 9.5)),
        Item(Block(3.0, SLATE), (-326.0, -249.0), (8.0, 8.0)),
        Item(Rows(Tower), (-310.0, -285.5), (18.0, 7.0)),
        Item(Rows(Air), (-292.0, -285.0), (13.5, 9.5)),
        // 東側の、一段低い屋根の庭
        Item(Plant, (-270.0, -243.0), (13.0, 25.0)),
        Item(Plant, (-270.0, -281.0), (13.0, 25.0)),
    ] },
    Survey { name: "日本生命本店本館", at: (-200.0, -255.0), floor: Some(SILVER), turn: None, items: &[
        Item(Block(2.8, SLATE), (-205.0, -262.0), (7.0, 25.0)),
        Item(Block(3.0, WHITE), (-200.0, -285.0), (2.8, 17.0)),
        Item(Rows(Chiller), (-182.0, -262.0), (6.5, 34.0)),
        Item(Plant, (-205.0, -232.0), (6.0, 7.0)),
    ] },
    Survey { name: "大阪淀屋橋郵便局", at: (-120.0, -270.0), floor: Some(SILVER), turn: None, items: &[
        Item(Paint(WHITE), (-141.0, -270.0), (13.0, 50.0)),
        Item(Paint(ORANGE), (-143.0, -268.0), (9.0, 17.0)),
        Item(Paint(SLATE), (-112.0, -270.0), (41.0, 33.0)),
        Item(Grid, (-112.0, -270.0), (41.0, 33.0)),
        Item(Rows(Tower), (-111.0, -245.5), (40.0, 6.5)),
        Item(Rows(Tower), (-111.0, -293.0), (40.0, 6.5)),
    ] },
    Survey { name: "トレードピア淀屋橋", at: (60.0, -280.0), floor: Some(BROWN), turn: None, items: &[
        Item(Rows(Air), (60.0, -271.0), (20.0, 3.4)),
        Item(Rows(Air), (60.0, -289.0), (20.0, 3.4)),
    ] },
    Survey { name: "大阪取引所", at: (362.0, -246.0), floor: Some(SILVER), turn: None, items: &[
        Item(Pad(LIME, false), (353.0, -246.0), (20.0, 19.0)),
        Item(Rows(Air), (372.0, -252.0), (13.5, 6.0)),
    ] },
    // 元のデータに名前のない、高さ126mの建物
    Survey { name: "", at: (309.0, 85.0), floor: None, turn: None, items: &[
        Item(Pad(WHITE, false), (305.0, 79.5), (25.0, 22.0)),
        Item(Paint(BROWN), (321.0, 73.0), (6.0, 24.0)),
        Item(Rows(Air), (314.0, 96.0), (13.5, 6.0)),
    ] },
];

/// 建物 name で、点 at が輪郭の中にある読み取り
/// 屋上の配置を写真から読み取ってある建物か。outline は m。
pub fn known(name: &str, outline: &[DVec2]) -> bool {
    SURVEYS.iter().any(|s| s.name == name && crate::land::inside(s.at.into(), outline))
}

pub fn find(name: &str, b: &Body) -> Option<&'static Survey> {
    SURVEYS.iter().find(|s| s.name == name && b.prisms.iter().any(|p| Region { outline: p.ring.clone(), holes: vec![] }.contains(DVec2::from(s.at) * 1000.0)))
}

/// 読み取った物を置いた結果
#[derive(Default)]
pub struct Laid {
    /// 物を置いた範囲。建物の向き（Body::angle）に合わせた座標。
    pub used: Vec<Rect>,
    /// 物を置いた屋根の番号
    pub roofs: Vec<usize>,
}

/// 建物の向きを、東西に近い向きに直した角度
fn east(angle: f64) -> f64 {
    (angle + FRAC_PI_4).rem_euclid(FRAC_PI_2) - FRAC_PI_4
}

/// 長さ room に、長さ one の物を並べる数
fn count(room: f64, one: f64) -> usize {
    ((room + 0.6) / one).floor().max(0.0) as usize
}

/// 置く先の屋根。物の位置は、e の向きに回した座標で調べる。
struct Tops<'a> {
    list: &'a [Roof],
    /// 屋根ごとの、縁から 0.7m 内側の範囲（mm）
    inside: Vec<Vec<Region>>,
    /// 並べる向きの角度（ラジアン）と、その向きの単位ベクトル
    e: f64,
    u: DVec2,
}

impl Tops<'_> {
    /// c を中心とする大きさ d の範囲。ほかの物との重なりを調べるのに使う。
    fn rect(&self, c: DVec2, d: DVec2) -> Rect {
        Rect { c: dvec2(c.dot(self.u), c.dot(self.u.perp())), h: d / 2.0 }
    }

    /// 同じ範囲を、街の座標（mm）の輪郭にしたもの
    fn ring(&self, c: DVec2, d: DVec2) -> Region {
        Region { outline: [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)].map(|q| ((c + self.u.rotate(d * DVec2::from(q))) * 1000.0).into()).to_vec(), holes: vec![] }
    }

    /// c を中心とする大きさ d の物が、全体で載る屋根の番号
    fn level(&self, c: DVec2, d: DVec2) -> Option<usize> {
        // 物の幅と奥行きをそれぞれ4等分した、5×5 の点で調べる。値は物の大きさに対する割合。
        const T: [f64; 5] = [-0.5, -0.25, 0.0, 0.25, 0.5];
        (0..self.list.len()).find(|i| T.iter().all(|x| T.iter().all(|y| frame::within((c + self.u.rotate(d * dvec2(*x, *y))) * 1000.0, &self.inside[*i]))))
    }
}

impl Laid {
    /// r の範囲に、置いた物がないか
    fn free(&self, r: &Rect) -> bool {
        self.used.iter().all(|o| !r.meets(o, 0.05))
    }

    /// 緊急救助用スペースなどの、印のある台。tint は床の色、round は円い印にするか。
    fn pad(&mut self, p: &mut Parts, night: &mut Night, on: &Tops, (c, d): (DVec2, DVec2), tint: Tint, round: bool) {
        let list = on.list;
        let area = on.ring(c, d);
        let under: Vec<(usize, f64)> = (0..list.len()).map(|i| (i, frame::area(&region::meet(&list[i].open, std::slice::from_ref(&area))))).filter(|q| q.1 > 1.0).collect();
        let Some(top) = under.iter().map(|q| list[q.0].z).max_by(f64::total_cmp) else { return };
        let Some(most) = under.iter().max_by(|a, b| a.1.total_cmp(&b.1)) else { return };
        let z = list[most.0].z;
        // 元のデータに台の形があれば、その上に載せる。なければ、脚で浮かせる。
        let up = if frame::area(&list[most.0].open) < d.x * d.y * 2.6 { 1.6 } else { 4.4 } + (top - z);
        rescue(p, night, c, on.u, z, Pad { size: d, top: up, tint, round, sign: Sign::H });
        self.used.push(on.rect(c, d + 0.6));
        self.roofs.extend(under.iter().map(|q| q.0));
    }

    /// 同じ設備を、範囲 d の中に並べられるだけ並べる
    fn units(&mut self, m: &mut Maker, s: &mut Yard, on: &Tops, (c, d): (DVec2, DVec2), unit: Unit) {
        let list = on.list;
        let one = unit.size().truncate() + dvec2(0.4, 0.5);
        // 多く並ぶ方の向きにする
        let fit = |t: bool| { let o = if t { dvec2(one.y, one.x) } else { one }; (o, count(d.x, o.x), count(d.y, o.y)) };
        let turn = { let (p, q) = (fit(false), fit(true)); q.1 * q.2 > p.1 * p.2 };
        let (o, nx, ny) = fit(turn);
        for i in 0..nx * ny {
            let q = dvec2((i % nx) as f64 - (nx - 1) as f64 / 2.0, (i / nx) as f64 - (ny - 1) as f64 / 2.0);
            // 余った長さは、間隔に回す
            let step = o.max(d / dvec2(nx as f64, ny as f64));
            let at = c + on.u.rotate(q * step);
            let r = on.rect(at, o - 0.1);
            let Some(k) = on.level(at, o - 0.3).filter(|_| self.free(&r)) else { continue };
            m.put(s, unit, at.extend(list[k].z + 0.07), on.e + if turn { FRAC_PI_2 } else { 0.0 });
            self.used.push(r);
            self.roofs.push(k);
        }
    }

    /// 植え込み。土と縁、その上の低い木を置く。seed は、木の種類と向きを選ぶ乱数の種。
    fn plant(&mut self, on: &Tops, (c, d): (DVec2, DVec2), seed: usize, soil: &mut Soup, curb: &mut Soup, spots: &mut Vec<Spot>) {
        for (k, r) in on.list.iter().enumerate() {
            let bed = region::meet(&on.inside[k], &[on.ring(c, d)]);
            if frame::area(&bed) < 6.0 {
                continue;
            }
            sheet(soil, &bed, r.z + 0.36);
            deck::guard(curb, &bed, r.z, 0.4, 0.15, |_| false);
            for (i, q) in deck::posts(&bed, on.e, 2.6, |_| true).into_iter().enumerate() {
                let i = i + seed;
                spots.push(Spot { of: if pick(i, 741) < 0.2 { Thing::Yard } else { Thing::Hedge }, at: q.extend(r.z + 0.34), angle: on.e.to_degrees() + if pick(i, 742) < 0.5 { 0.0 } else { 90.0 } });
            }
            let (lo, hi) = bounds(bed.iter().flat_map(|r| region::points(&r.outline)).map(|q| dvec2(q.dot(on.u), q.dot(on.u.perp())) / 1000.0));
            self.used.push(Rect { c: (lo + hi) / 2.0, h: (hi - lo) / 2.0 });
            self.roofs.push(k);
        }
    }

    /// 屋上の駐車場。区画の白線と車を置く。
    fn cars(&mut self, on: &Tops, (c, d): (DVec2, DVec2), line: &mut Soup, spots: &mut Vec<Spot>) {
        // 幅 2.5m、奥行き 5m の区画を、6m の車路の両側に並べる
        for j in 0..count(d.y, 8.0) {
            let (y, side) = (-d.y / 2.0 + 8.0 * j as f64 + if j % 2 == 0 { 2.5 } else { 2.5 + 3.0 }, if j % 2 == 0 { 0.0 } else { 180.0 });
            for i in 0..count(d.x, 2.5) {
                let at = c + on.u.rotate(dvec2(-d.x / 2.0 + 2.5 * (i as f64 + 0.5), y));
                let Some(k) = on.level(at, dvec2(2.5, 5.0)).filter(|_| self.free(&on.rect(at, dvec2(2.4, 5.0)))) else { continue };
                let z = on.list[k].z;
                for x in [-1.25, 1.25] {
                    line.block(at.extend(z), on.u, dvec3(x - 0.05, -2.5, 0.07), dvec3(x + 0.05, 2.5, 0.08), BASE);
                }
                if pick(j * 100 + i, 743) < 0.55 {
                    spots.push(Spot { of: Thing::Car, at: at.extend(z + 0.07), angle: on.e.to_degrees() + side });
                }
                self.roofs.push(k);
            }
        }
    }

    /// 屋上を覆う、格子の枠とその柱
    fn grid(&mut self, on: &Tops, (c, d): (DVec2, DVec2), frame_: &mut Soup) {
        let Some(k) = on.level(c, d) else { return };
        let o = c.extend(on.list[k].z);
        let h = d / 2.0;
        for (n, axis, from, to) in [(count(d.x, 2.0), true, h.x, h.y), (count(d.y, 2.0), false, h.y, h.x)] {
            for i in 0..=n {
                let t = -from + from * 2.0 * i as f64 / n as f64;
                let (lo, hi) = if axis { (dvec3(t - 0.06, -to, 3.0), dvec3(t + 0.06, to, 3.25)) } else { (dvec3(-to, t - 0.06, 2.8), dvec3(to, t + 0.06, 3.0)) };
                frame_.block(o, on.u, lo, hi, BASE);
            }
        }
        for q in deck::posts(&[on.ring(c, d - 0.4)], on.e, 6.0, |_| true) {
            frame_.block(q.extend(on.list[k].z), on.u, dvec3(-0.1, -0.1, 0.05), dvec3(0.1, 0.1, 2.8), BASE);
        }
        self.used.push(on.rect(c, d));
        self.roofs.push(k);
    }
}

/// 読み取った物を屋上に置く。slant は、緩く傾いた屋根の面。
#[allow(clippy::too_many_arguments)]
pub fn lay(m: &mut Maker, s: &mut Yard, night: &mut Night, p: &mut Parts, list: &[Roof], b: &Body, slant: &[Vec<DVec3>], survey: &Survey) -> Laid {
    let mut out = Laid::default();
    let e = survey.turn.map_or_else(|| east(b.angle), f64::to_radians);
    let (u, a) = (DVec2::from_angle(e), DVec2::from_angle(b.angle));
    let on = Tops { list, inside: list.iter().map(|r| region::grow(&r.open, -700.0)).collect(), e, u };
    let (mut soil, mut curb, mut line, mut frame_, mut spots) = (Soup::default(), Soup::default(), Soup::default(), Soup::default(), vec![]);
    for (n, Item(of, c, d)) in survey.items.iter().enumerate() {
        let (c, d) = (DVec2::from(*c), DVec2::from(*d));
        match *of {
            Pad(tint, round) => out.pad(p, night, &on, (c, d), tint, round),
            Rows(unit) => out.units(m, s, &on, (c, d), unit),
            Block(tall, tint) => {
                let r = on.rect(c, d);
                let Some(k) = on.level(c, d).filter(|_| out.free(&r)) else { continue };
                louver_box(p, c, u, d / 2.0, list[k].z, tall, tint);
                out.used.push(r);
                out.roofs.push(k);
            }
            Paint(tint) => {
                for (k, r) in list.iter().enumerate() {
                    let area = region::meet(&region::grow(&r.open, -1100.0), &[on.ring(c, d)]);
                    // 目地の上に重ねる
                    sheet(p.tint(tint), &area, r.z + 0.07 + 0.004 * n as f64);
                    // 庭や広場が大きな割合を占める屋根には、推定の設備を置かない
                    if frame::area(&area) > frame::area(&r.open) * 0.12 {
                        out.roofs.push(k);
                    }
                }
            }
            Slope(tint) => {
                for f in slant {
                    let mid = f.iter().map(|q| q.truncate()).sum::<DVec2>() / f.len() as f64;
                    if (mid - c).dot(u).abs() > d.x / 2.0 || (mid - c).dot(u.perp()).abs() > d.y / 2.0 {
                        continue;
                    }
                    p.tint(tint).face(&[f.iter().map(|q| *q + DVec3::Z * 0.06).collect()], BASE);
                    out.roofs.extend((0..list.len()).filter(|i| frame::within(mid * 1000.0, &list[*i].open)));
                }
            }
            Plant => out.plant(&on, (c, d), n * 1000 + survey.name.len(), &mut soil, &mut curb, &mut spots),
            Cars => out.cars(&on, (c, d), &mut line, &mut spots),
            Grid => out.grid(&on, (c, d), &mut frame_),
        }
    }
    use Material::{Concrete as RC, Steel as ST};
    for (t, m) in [
        (plain("屋上広場 植栽の土", Role::Site, RC, 11, [92, 108, 66], METAL), &soil),
        (plain("屋上広場 植え込みの縁", Role::Site, RC, 14, [150, 150, 146], METAL), &curb),
        (plain("屋上 駐車場の白線", Role::Roof, RC, 1, [226, 226, 222], METAL), &line),
        (plain("屋上 格子の枠", Role::Beam, ST, 40, [150, 154, 156], METAL), &frame_),
    ] {
        let id = s.ty(t);
        s.lump(id, m, b.angle);
    }
    s.things(&spots);
    // 建物の向き（Body::angle）に合わせた座標に直す
    for r in &mut out.used {
        let (x, y) = (dvec2(u.dot(a), u.dot(a.perp())), dvec2(u.perp().dot(a), u.perp().dot(a.perp())));
        *r = Rect { c: x * r.c.x + y * r.c.y, h: x.abs() * r.h.x + y.abs() * r.h.y };
    }
    out.roofs.sort_unstable();
    out.roofs.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surveys_are_near_their_buildings() {
        for (i, s) in SURVEYS.iter().enumerate() {
            assert!(SURVEYS[..i].iter().all(|o| o.name != s.name), "{} が2つある", s.name);
            for Item(_, c, d) in s.items {
                assert!(d.0 > 2.0 && d.1 > 2.0, "{} の大きさ", s.name);
                assert!(DVec2::from(*c).distance(s.at.into()) < 210.0, "{} の位置 {c:?}", s.name);
            }
        }
    }

    #[test]
    fn directions_are_turned_to_the_east() {
        for (from, to) in [(10.0, 10.0), (100.0, 10.0), (-80.0, 10.0), (129.0, 39.0), (170.0, -10.0)] {
            assert!((east(f64::to_radians(from)).to_degrees() - to).abs() < 1e-9);
        }
    }
}
