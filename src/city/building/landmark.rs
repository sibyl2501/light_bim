//! 図面と写真を参照した建物の、部分ごとの外観と、箱では表せない形。長さは m。
//!
//! 階の高さ、柱と方立の間隔、色は「新建築」に載っている図面と写真から読み取った。号は docs/verification/32.md にある。
//! 元のデータの壁を、高さで切り分け、向き、幅、位置で選んで、部分ごとの外観を付ける。

use crate::city::classic::lathe;
use crate::city::frame::Prism;
use crate::city::shell::{FINS, GLAZED, GRID, MASONRY, RIBBON, Relief, Style};
use crate::city::site::{METAL, SLAB, Skin, TILE, Yard, mm, plain, skin};
use crate::city::soup::{Soup, normal};
use crate::doc::*;
use crate::geometry::{BASE, TINT};
use crate::region::{self, Region};
use glam::{DVec2, DVec3, dvec2};

/// 建物の一部の外観。上から順に調べ、最初に当てはまったものを使う。
#[derive(Clone, Copy)]
pub struct Part {
    /// 建物の名前に含まれる言葉
    name: &'static str,
    /// 足元からの高さの範囲
    z: (f64, f64),
    /// 壁の向き（度。東が 0、北が 90）と、含める差
    face: (f64, f64),
    /// 壁の幅の範囲
    wide: (f64, f64),
    /// 壁の中心を含む円の、中心と半径。半径が 0 なら、どこでもよい。
    near: ([f64; 2], f64),
    pub skin: Skin,
    /// 階ごとに回る、色の違う帯：色、高さ、出
    pub trim: Option<([u8; 3], f64, f64)>,
}

const fn part(name: &'static str, z: (f64, f64), skin: Skin) -> Part {
    Part { name, z, face: (0.0, 180.0), wide: (0.0, f64::MAX), near: ([0.0; 2], 0.0), skin, trim: None }
}

impl Part {
    const fn face(self, deg: f64, within: f64) -> Part {
        Part { face: (deg, within), ..self }
    }
    const fn wide(self, lo: f64, hi: f64) -> Part {
        Part { wide: (lo, hi), ..self }
    }
    const fn near(self, x: f64, y: f64, r: f64) -> Part {
        Part { near: ([x, y], r), ..self }
    }
    const fn trim(self, tint: [u8; 3], tall: f64, out: f64) -> Part {
        Part { trim: Some((tint, tall, out)), ..self }
    }

    /// 建物の面 ring に、この外装を使うか。高さ、面の向き、幅、位置のすべてが条件に合えば使う。foot は建物の足元の高さ。
    fn holds(&self, ring: &[DVec3], foot: f64) -> bool {
        let n = normal(ring).normalize_or_zero();
        let (lo, hi) = ring.iter().fold((f64::MAX, f64::MIN), |(l, h), p| (l.min(p.z), h.max(p.z)));
        let mid = (lo + hi) / 2.0 - foot;
        let u = n.truncate().perp();
        let (a, b) = ring.iter().map(|p| p.truncate().dot(u)).fold((f64::MAX, f64::MIN), |(l, h), s| (l.min(s), h.max(s)));
        let turn = (n.y.atan2(n.x).to_degrees() - self.face.0 + 540.0).rem_euclid(360.0) - 180.0;
        let c = ring.iter().map(|p| p.truncate()).sum::<DVec2>() / ring.len() as f64;
        mid >= self.z.0 && mid <= self.z.1 && turn.abs() <= self.face.1 && b - a >= self.wide.0 && b - a < self.wide.1 && (self.near.1 == 0.0 || c.distance(self.near.0.into()) < self.near.1)
    }
}

/// 淀屋橋ステーションワンの花崗岩の色
const STONE: [u8; 3] = [134, 132, 126];

/// どの高さでも
const ALL: (f64, f64) = (-9.0, 999.0);

/// 位置（near）は、その建物を作る範囲の座標（梅田の建物は umeda.rs、ほかは osaka.rs と nakanoshima.rs の原点）
const PARTS: &[Part] = &[
    // 大阪ステーションシティ サウスゲートビルディング。南東の角は、床から天井までのガラスの円筒
    part("サウスゲート", (0.0, 62.0), skin(6, [150, 160, 164], METAL, GLAZED)).wide(0.0, 9.0).near(50.0, -133.0, 17.0),
    // 妻面は白いパネル。上の10層は小さな窓が4列、その下は中央に縦長の窓が2列
    part("サウスゲート", (80.0, 130.0), skin(1, [226, 226, 222], [1800.0, 1200.0], Style { bay: 7.0, pier: 5.6, band: 2.3, deep: 0.22, lift: 0.2, ..GRID })).wide(20.0, 46.0),
    part("サウスゲート", (62.0, 80.0), skin(1, [226, 226, 222], [1800.0, 1200.0], Style { bay: 12.0, pier: 10.6, band: 1.4, deep: 0.22, lift: 0.2, ..GRID })).wide(20.0, 46.0),
    part("サウスゲート", (0.0, 62.0), skin(1, [198, 197, 192], METAL, Style { bay: 7.2, pier: 5.0, band: 2.7, deep: 0.25, lift: 0.18, ..GRID })),
    // ノースゲートビルディング。低層部はベージュの外壁に横長の窓、高層部は横の線が強い薄いガラス
    // うめきた広場に面した広い面は、両脇の塔の間に、暗い色の横のルーバーが入る
    part("ノースゲート", (12.0, 58.0), skin(14, [88, 86, 84], METAL, Style { band: 1.6, lift: 0.5, ..RIBBON })).face(120.0, 25.0).wide(40.0, 200.0),
    part("ノースゲート", (0.0, 60.0), skin(31, [196, 172, 148], SLAB, Style { band: 3.1, lift: 0.3, ..RIBBON })),
    // 大阪梅田ツインタワーズ・ノース。足元は石、65m まではれんが色のタイルの柱型に白い帯、その上の2層は薄い緑のガラス、高層部は白い縦の材の間に小さな窓
    part("ツインタワーズ・ノース", (0.0, 11.0), skin(31, [186, 176, 160], SLAB, Style { bay: 6.4, pier: 2.6, band: 2.2, deep: 0.5, lift: 0.6, ..MASONRY })),
    part("ツインタワーズ・ノース", (11.0, 53.0), skin(8, [150, 112, 98], TILE, Style { bay: 1.6, pier: 0.8, band: 1.5, deep: 0.45, lift: 0.15, ..GRID })).trim([214, 208, 196], 0.7, 0.62),
    part("ツインタワーズ・ノース", (53.0, 64.0), skin(6, [176, 194, 184], METAL, Style { bay: 1.6, pier: 0.14, band: 0.6, deep: 0.3, ..GLAZED })),
    part("ツインタワーズ・ノース", (64.0, 200.0), skin(1, [222, 221, 215], METAL, Style { bay: 1.6, pier: 0.5, band: 1.9, deep: 0.55, lift: 0.12, ..FINS })),
    // 大阪梅田ツインタワーズ・サウス。低層部は、斜めに折れた白い板を市松に並べる
    part("ツインタワーズ・サウス 11階", ALL, skin(6, [150, 160, 166], METAL, Style { floor: 6.0, ground: 6.0, bay: 3.0, pier: 0.16, band: 0.7, ..GLAZED })),
    part("ツインタワーズ・サウス", (0.0, 7.5), skin(6, [120, 126, 130], METAL, Style { bay: 3.6, pier: 0.35, band: 0.8, ..GLAZED })),
    part("ツインタワーズ・サウス", (7.5, 49.6), skin(1, [228, 228, 224], METAL, Style { bay: 2.7, pier: 1.75, band: 0.4, deep: 0.6, lift: 0.08, relief: Relief::Slant, ..GRID })),
    // グランフロント大阪。低層部は縦のルーバー、高層部は深い青緑のガラス。南館の西面は白い水平のひさし、北館の北の棟は上半分がベージュの縦の材
    part("南館", (0.0, 47.5), skin(1, [186, 178, 166], METAL, Style { bay: 1.3, pier: 0.4, band: 1.6, deep: 0.55, lift: 0.12, ..GRID })).near(-159.0, 130.0, 72.0),
    part("北館", (0.0, 44.5), skin(1, [186, 178, 166], METAL, Style { bay: 1.3, pier: 0.4, band: 1.6, deep: 0.55, lift: 0.12, ..GRID })).near(-190.0, 316.0, 110.0),
    part("南館", (47.5, 200.0), skin(6, [118, 136, 138], METAL, Style { bay: 1.8, pier: 0.12, band: 0.7, deep: 0.3, ..GLAZED })).face(-170.0, 30.0).near(-159.0, 145.0, 60.0).trim([232, 234, 230], 0.28, 0.95),
    part("南館", (47.5, 200.0), skin(6, [118, 136, 138], METAL, Style { bay: 1.8, pier: 0.16, band: 0.8, deep: 0.35, lift: 0.12, ..GLAZED })).near(-159.0, 145.0, 60.0),
    part("北館", (100.0, 200.0), skin(1, [192, 178, 156], METAL, Style { bay: 1.8, pier: 0.6, band: 1.0, deep: 0.55, lift: 0.12, ..FINS })).near(-185.0, 381.0, 48.0),
    part("北館", (44.5, 200.0), skin(6, [118, 136, 138], METAL, Style { bay: 1.8, pier: 0.16, band: 0.8, deep: 0.35, lift: 0.12, ..GLAZED })).near(-190.0, 316.0, 110.0),
    // JPタワー大阪。2階までは透明なガラス、8階までは縦の細い材を階ごとにずらして並べ、9階と28階の機械室の高さに暗い帯が入る。
    // 北と南に張り出した棟は、縦の材が細かい。
    part("JPタワー大阪", (0.0, 11.5), skin(6, [184, 192, 194], METAL, Style { bay: 3.6, pier: 0.2, band: 0.5, ..GLAZED })).trim([224, 224, 220], 0.9, 0.7),
    part("JPタワー大阪", (11.5, 44.6), skin(1, [150, 149, 147], METAL, Style { bay: 1.2, pier: 0.42, band: 0.6, deep: 0.5, lift: 0.1, relief: Relief::Stagger, ..GRID })),
    part("JPタワー大阪", (44.6, 48.6), skin(6, [54, 58, 64], METAL, Style { bay: 3.6, pier: 0.2, band: 0.4, ..GLAZED })),
    part("JPタワー大阪 北", ALL, skin(6, [176, 182, 188], METAL, Style { bay: 0.9, pier: 0.18, band: 0.6, deep: 0.5, lift: 0.1, ..GLAZED })),
    part("JPタワー大阪 南", ALL, skin(6, [176, 182, 188], METAL, Style { bay: 0.9, pier: 0.18, band: 0.6, deep: 0.5, lift: 0.1, ..GLAZED })),
    part("JPタワー大阪", (139.0, 143.0), skin(6, [54, 58, 64], METAL, Style { bay: 3.6, pier: 0.2, band: 0.4, ..GLAZED })),
    part("JPタワー大阪", (143.0, 200.0), skin(6, [132, 156, 184], METAL, Style { bay: 3.6, pier: 0.14, band: 0.55, deep: 0.25, split: 0.08, ..GLAZED })),
    part("JPタワー大阪", (48.6, 139.0), skin(6, [126, 150, 178], METAL, Style { bay: 1.8, pier: 0.14, band: 0.7, deep: 0.35, ..GLAZED })),
    // イノゲート大阪。足元は暗く、6階までは白い帯の入ったガラス、その上は濃い青のガラス。北の広い面にだけ、縦のフィンが並ぶ
    part("イノゲート", (0.0, 7.0), skin(6, [66, 68, 72], METAL, Style { bay: 5.4, pier: 0.6, band: 0.9, ..GLAZED })),
    part("イノゲート", (7.0, 33.0), skin(6, [176, 184, 186], METAL, Style { bay: 2.7, pier: 0.14, band: 0.9, ..GLAZED })).trim([234, 235, 232], 1.1, 0.55),
    part("イノゲート", (33.0, 38.0), skin(6, [58, 62, 68], METAL, Style { bay: 1.8, pier: 0.2, band: 0.5, ..GLAZED })),
    part("イノゲート", (38.0, 130.0), skin(6, [186, 196, 204], METAL, Style { bay: 0.9, pier: 0.16, band: 0.5, deep: 0.6, lift: 0.1, ..GLAZED })).face(125.0, 20.0).wide(60.0, 200.0),
    part("イノゲート", (38.0, 130.0), skin(6, [84, 104, 128], METAL, Style { bay: 1.8, pier: 0.12, band: 0.8, deep: 0.2, ..GLAZED })),
    // 大阪富国生命ビル。60m あたりまでは、三角形に折れたガラス。頂部はガラスのスクリーン
    part("大阪富国生命", (0.0, 66.0), skin(6, [96, 110, 124], METAL, Style { bay: 7.2, pier: 0.16, band: 0.4, deep: 1.0, relief: Relief::Fold(66.0), ..GLAZED })),
    part("大阪富国生命", (122.0, 200.0), skin(6, [186, 200, 208], METAL, Style { bay: 1.8, pier: 0.1, band: 0.25, ..GLAZED })),
    part("大阪富国生命", (66.0, 122.0), skin(6, [96, 110, 124], METAL, Style { bay: 1.8, pier: 0.1, band: 0.8, ..GLAZED })),
    // HEP FIVE。足元は赤い壁、観覧車の抜ける西の面はガラス、ほかの壁は幅の狭い金属板が折れながら並ぶ
    part("HEP FIVE", (0.0, 47.0), skin(6, [176, 186, 192], METAL, Style { bay: 2.0, pier: 0.12, band: 0.35, ..GLAZED })).face(180.0, 80.0).near(294.5, 101.0, 11.5),
    part("HEP FIVE", (0.0, 7.5), skin(1, [150, 36, 50], METAL, Style { bay: 6.0, pier: 2.6, band: 2.6, deep: 0.3, lift: 0.4, ..GRID })),
    part("HEP FIVE", (7.5, 47.0), skin(22, [196, 197, 198], METAL, Style { bay: 1.5, pier: 0.75, band: 4.2, deep: 0.34, lift: 0.1, ..GRID })),
    // ブリーゼタワー。低層部は乳白色の横の板、高層部は南北がガラスで、東西は白いパネルに縦の暗い帯
    part("ブリーゼタワー", (0.0, 7.0), skin(6, [150, 160, 166], METAL, Style { bay: 3.2, pier: 0.2, band: 0.6, ..GLAZED })),
    part("ブリーゼタワー", (7.0, 47.0), skin(6, [216, 222, 222], [0.0, 600.0], Style { band: 3.3, lift: 0.22, ..RIBBON })),
    part("ブリーゼタワー", (47.0, 200.0), skin(1, [232, 233, 230], [1600.0, 1050.0], Style { bay: 5.4, pier: 3.9, band: 0.3, deep: 0.3, lift: 0.08, ..GRID })).face(20.0, 25.0),
    part("ブリーゼタワー", (47.0, 200.0), skin(1, [232, 233, 230], [1600.0, 1050.0], Style { bay: 5.4, pier: 3.9, band: 0.3, deep: 0.3, lift: 0.08, ..GRID })).face(-160.0, 25.0),
    part("ブリーゼタワー", (47.0, 200.0), skin(6, [178, 192, 200], METAL, Style { bay: 1.6, pier: 0.12, band: 0.9, deep: 0.2, ..GLAZED })),
    // ハービスOSAKA。低層部は白い石に小さな窓、中層は事務所の大きな窓、高層はホテルの格子
    part("ハービスOSAKA", (0.0, 45.0), skin(31, [212, 209, 202], SLAB, Style { bay: 3.2, pier: 2.1, band: 2.4, deep: 0.25, lift: 0.2, ..GRID })),
    part("ハービスOSAKA", (45.0, 108.0), skin(31, [196, 194, 188], SLAB, Style { bay: 6.4, pier: 1.1, band: 1.3, deep: 0.4, lift: 0.3, split: 0.2, ..GRID })),
    part("ハービスOSAKA", (108.0, 184.0), skin(31, [196, 194, 188], SLAB, Style { bay: 3.6, pier: 1.3, band: 1.6, deep: 0.35, lift: 0.4, ..GRID })),
    // 梅田ダイビル（PLATEAU の名前は、入っている会社のもの）。両端の御影石のコアの間に、青いガラス
    part("ＪＸＴＧ", ALL, skin(31, [150, 140, 132], SLAB, Style { bay: 6.0, pier: 4.8, band: 2.6, deep: 0.25, lift: 0.2, ..GRID })).face(40.0, 60.0).wide(0.0, 15.0),
    part("ＪＸＴＧ", ALL, skin(31, [150, 140, 132], SLAB, Style { bay: 6.0, pier: 4.8, band: 2.6, deep: 0.25, lift: 0.2, ..GRID })).wide(0.0, 15.0),
    part("ＪＸＴＧ", ALL, skin(6, [104, 132, 158], METAL, Style { bay: 1.6, pier: 0.12, band: 0.9, deep: 0.2, ..GLAZED })),
    // 梅新第一生命ビル。下の2層は透明なガラス
    part("梅新第一生命", (0.0, 9.0), skin(6, [186, 198, 200], METAL, Style { bay: 3.6, pier: 0.16, band: 0.35, ..GLAZED })),
    part("梅新第一生命", (9.0, 99.0), skin(6, [164, 186, 194], METAL, Style { bay: 1.8, pier: 0.12, band: 1.2, ..GLAZED })),
    // 淀屋橋ステーションワン。花崗岩で包んだ見付け 700mm の柱と梁の格子が、足元から頂部まで続く。1階と頂部は背が高い
    part("ステーションワン", (0.0, 9.0), skin(31, STONE, SLAB, Style { bay: 3.2, pier: 0.7, band: 0.5, deep: 0.7, lift: 0.6, ..GRID })),
    part("ステーションワン", (140.5, 160.0), skin(31, STONE, SLAB, Style { bay: 3.2, pier: 0.7, band: 0.5, deep: 0.7, lift: 0.6, ..GRID })),
    part("ステーションワン", ALL, skin(31, STONE, SLAB, Style { bay: 3.2, pier: 0.7, band: 1.0, deep: 0.7, lift: 0.65, ..GRID })),
    // 大阪証券取引所ビル。円筒の玄関の後ろに立つ、淡い金色の方立のガラス。南の面だけは白い石
    part("取引所 低層部", ALL, skin(31, [208, 204, 194], SLAB, Style { bay: 4.2, pier: 2.4, band: 2.2, deep: 0.35, lift: 0.3, ..MASONRY })),
    part("取引所", ALL, skin(31, [214, 212, 206], SLAB, Style { bay: 6.4, pier: 5.2, band: 3.0, deep: 0.15, lift: 0.12, ..GRID })).face(-105.0, 40.0),
    part("取引所", ALL, skin(6, [186, 182, 150], METAL, Style { bay: 1.6, pier: 0.12, band: 0.45, deep: 0.2, ..GLAZED })),
    // こども本の森 中之島。打放しの壁に、縦の細い窓が段ごとにずれて並ぶ。りんごのある西の端は、大きなガラス
    part("こども本の森", ALL, skin(6, [120, 122, 122], METAL, Style { bay: 1.8, pier: 0.12, band: 0.25, ..GLAZED })).near(258.0, -34.0, 7.5),
    part("こども本の森", ALL, skin(2, [176, 175, 170], [1800.0, 900.0], Style { bay: 3.0, pier: 2.62, band: 0.9, deep: 0.16, lift: 0.14, relief: Relief::Stagger, ..GRID })),
    // 大阪弁護士会館。焼き物の板で包んだ、見付け 450mm の柱と梁の格子が、ガラスの外に立つ。奥の低い棟は、窓の少ないれんが
    part("弁護士会館", (0.0, 18.0), skin(3, [96, 86, 80], [440.0, 85.0], Style { bay: 14.0, pier: 13.0, band: 3.0, deep: 0.15, lift: 0.1, ..GRID })).face(60.0, 100.0).near(243.0, 128.0, 24.0),
    part("弁護士会館", ALL, skin(8, [84, 73, 66], METAL, Style { bay: 2.7, pier: 0.45, band: 0.45, deep: 1.1, lift: 1.1, ..GRID })),
    // 中之島フェスティバルタワー。2階までは列柱、その上はれんが色の箱、9階から12階は白い水平のひさし、13階はくびれ
    part("フェスティバルタワー 東", (0.0, 12.0), skin(6, [70, 70, 72], METAL, Style { bay: 7.2, pier: 1.0, band: 1.0, deep: 0.6, ..GLAZED })),
    part("フェスティバルタワー 東", (12.0, 45.0), skin(8, [168, 150, 134], TILE, Style { bay: 9.0, pier: 7.4, band: 3.2, deep: 0.3, lift: 0.3, ..GRID })),
    part("フェスティバルタワー 東", (45.0, 67.5), skin(6, [226, 226, 222], METAL, Style { band: 1.5, lift: 1.1, ..RIBBON })),
    part("フェスティバルタワー 東", (67.5, 73.5), skin(6, [62, 66, 70], METAL, Style { bay: 3.6, pier: 0.3, band: 0.4, ..GLAZED })),
    part("フェスティバルタワー 東", (73.5, 210.0), skin(6, [204, 206, 204], METAL, Style { bay: 1.8, pier: 0.34, band: 1.1, deep: 0.5, lift: 0.15, ..GLAZED })),
    part("フェスティバルタワー 西", (0.0, 16.0), skin(6, [84, 88, 92], METAL, Style { bay: 7.2, pier: 0.9, band: 0.8, deep: 0.6, ..GLAZED })),
    part("フェスティバルタワー 西", (16.0, 158.0), skin(6, [204, 206, 204], METAL, Style { bay: 1.8, pier: 0.34, band: 1.1, deep: 0.5, lift: 0.15, ..GLAZED })),
    part("フェスティバルタワー 西", (158.0, 210.0), skin(6, [96, 116, 136], METAL, Style { bay: 1.8, pier: 0.14, band: 0.6, deep: 0.3, ..GLAZED })),
    // 中之島三井ビルディング。東西は石の柱型、27階から上と、曲面の南北の端はガラス
    part("中之島三井", (112.0, 200.0), skin(6, [116, 138, 160], METAL, Style { bay: 1.6, pier: 0.12, band: 0.8, lift: 0.3, ..GLAZED })),
    part("中之島三井", ALL, skin(31, [172, 170, 164], SLAB, Style { bay: 3.2, pier: 1.15, band: 1.2, deep: 0.6, lift: 0.3, ..FINS })).wide(6.0, 200.0),
    part("中之島三井", ALL, skin(6, [116, 138, 160], METAL, Style { bay: 1.6, pier: 0.1, band: 0.8, lift: 0.45, ..GLAZED })),
];

/// 建物の名前に合う部分の外観
#[derive(Clone, Default)]
pub struct Parts {
    list: Vec<&'static Part>,
    foot: f64,
}

/// 高さの範囲で切った面
pub fn slice(ring: &[DVec3], lo: f64, hi: f64) -> Vec<DVec3> {
    let mut r = ring.to_vec();
    for (at, up) in [(lo, 1.0), (hi, -1.0)] {
        let mut out: Vec<DVec3> = vec![];
        for i in 0..r.len() {
            let (a, b) = (r[i], r[(i + 1) % r.len()]);
            let (p, q) = ((a.z - at) * up, (b.z - at) * up);
            if p >= 0.0 {
                out.push(a);
            }
            if (p > 1e-9 && q < -1e-9) || (p < -1e-9 && q > 1e-9) {
                out.push(a.lerp(b, p / (p - q)));
            }
        }
        r = out;
    }
    r
}

impl Parts {
    /// foot は建物の足元の高さ
    pub fn of(name: &str, foot: f64) -> Parts {
        Parts { list: PARTS.iter().filter(|p| name.contains(p.name)).collect(), foot }
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// 中心が at にある建物の、高さ z の外観。向きや幅で変わる部分は使わない。
    pub fn storey(&self, at: DVec2, z: f64) -> Option<Skin> {
        let whole = |p: &&Part| p.face.1 >= 180.0 && p.wide == (0.0, f64::MAX) && (p.near.1 == 0.0 || at.distance(p.near.0.into()) < p.near.1);
        self.list.iter().copied().filter(whole).find(|p| (p.z.0..p.z.1).contains(&(z - self.foot))).map(|p| p.skin)
    }

    /// 壁を、外観の変わる高さで切り分ける
    pub fn split(&self, rings: &[Vec<DVec3>]) -> Vec<(Vec<Vec<DVec3>>, Option<&'static Part>)> {
        let (lo, hi) = rings[0].iter().fold((f64::MAX, f64::MIN), |(l, h), p| (l.min(p.z), h.max(p.z)));
        // 上下の端の近くでは切らない。細い帯だけが残るのを避けるため。
        let mut cuts: Vec<f64> = self.list.iter().flat_map(|p| [p.z.0, p.z.1]).map(|z| z + self.foot).filter(|z| *z > lo + 2.5 && *z < hi - 2.5).collect();
        cuts.extend([lo, hi]);
        cuts.sort_by(f64::total_cmp);
        cuts.dedup_by(|a, b| *a - *b < 0.01);
        cuts.windows(2).filter_map(|c| {
            let piece: Vec<Vec<DVec3>> = if cuts.len() == 2 { rings.to_vec() } else { rings.iter().map(|r| slice(r, c[0], c[1])).filter(|r| r.len() > 2).collect() };
            let part = self.list.iter().copied().find(|p| piece.first().is_some_and(|r| p.holds(r, self.foot)));
            (!piece.is_empty()).then_some((piece, part))
        }).collect()
    }
}

/// 足元のくぼみと、通り抜け
struct Cut {
    name: &'static str,
    /// 足元からの、天井の高さ
    z: f64,
    kind: Kind,
    /// くぼんだ所にも、上から続く柱を立てる
    posts: bool,
}

/// 足元の切り取り方
enum Kind {
    /// 全周を奥へ下げる
    Back(f64),
    /// 中の1点を通る帯を抜く：点、帯の向き（度）、帯の幅の半分、両側から抜く奥行き
    Band([f64; 2], f64, f64, f64),
}

/// 足元を切り取る建物。z は、切り取る高さの上端（m）。
const CUTS: &[Cut] = &[
    Cut { name: "NTTドコモ(関西支社)", z: 13.5, kind: Kind::Back(4.0), posts: false },
    Cut { name: "ＪＸＴＧ", z: 18.0, kind: Kind::Band([-1032.0, 622.0], -50.0, 17.0, 8.0), posts: true },
    // お初天神通りへ続く、南北の通り抜け
    Cut { name: "梅新第一生命", z: 10.0, kind: Kind::Band([-226.0, 560.0], 93.0, 6.5, 99.0), posts: false },
    // 低層部と高層部の間の、2層分のくぼみ。高層部の輪郭の下の方を細くする。
    Cut { name: "ステーションワン", z: 56.0, kind: Kind::Back(3.6), posts: true },
];

/// 足元を切り取った結果。長さは m。
pub struct Carved {
    /// 天井の高さ
    pub z: f64,
    /// 天井より下に残る部分と、切り取った部分
    pub rest: Vec<Region>,
    pub gone: Vec<Region>,
    posts: bool,
}

impl Carved {
    /// foot は建物の足元の高さ
    pub fn of(name: &str, outline: &[DVec2], foot: f64) -> Option<Carved> {
        let c = CUTS.iter().find(|c| name.contains(c.name) && !name.ends_with("低層部"))?;
        let whole = [Region { outline: mm(outline), holes: vec![] }];
        let gone = match c.kind {
            Kind::Back(d) => region::minus(&whole, &region::grow(&whole, -d * 1000.0)),
            Kind::Band(at, deg, half, deep) => {
                let (o, u) = (DVec2::from(at), DVec2::from_angle(deg.to_radians()));
                let band = [Region { outline: mm(&[(-200.0, -half), (200.0, -half), (200.0, half), (-200.0, half)].map(|p| o + u * p.0 + u.perp() * p.1)), holes: vec![] }];
                let band = region::meet(&whole, &band);
                // 帯の両端から deep までを抜き、間は残す
                let ends = outline.iter().map(|p| (*p - o).dot(u)).fold((f64::MAX, f64::MIN), |(l, h), s| (l.min(s), h.max(s)));
                let (a, b) = (ends.0 + deep, ends.1 - deep);
                if a < b {
                    let core = [Region { outline: mm(&[(a, -half - 1.0), (b, -half - 1.0), (b, half + 1.0), (a, half + 1.0)].map(|p| o + u * p.0 + u.perp() * p.1)), holes: vec![] }];
                    region::minus(&band, &core)
                } else {
                    band
                }
            }
        };
        let rest = region::minus(&whole, &gone);
        Some(Carved { z: foot + c.z, rest, gone, posts: c.posts })
    }

    /// 天井より下の壁（外周と穴）
    pub fn walls(&self, foot: f64) -> Vec<Vec<DVec3>> {
        self.rest.iter().flat_map(|r| std::iter::once(&r.outline).chain(&r.holes)).flat_map(|r| {
            let p: Vec<DVec2> = region::points(r).iter().map(|p| *p / 1000.0).collect();
            (0..p.len()).map(|i| (p[i], p[(i + 1) % p.len()])).filter(|(a, b)| a.distance(*b) > 0.05).map(|(a, b)| vec![a.extend(foot), b.extend(foot), b.extend(self.z), a.extend(self.z)]).collect::<Vec<_>>()
        }).collect()
    }

    /// 切り取った所の天井
    pub fn soffit(&self, out: &mut Soup) {
        for r in &self.gone {
            // 下を向くように、外周を逆順にする
            let ring = |r: &region::Ring| region::points(r).iter().rev().map(|p| (*p / 1000.0).extend(self.z)).collect::<Vec<_>>();
            out.face(&std::iter::once(&r.outline).chain(&r.holes).map(ring).collect::<Vec<_>>(), BASE);
        }
    }

    /// 切り取った所の床
    pub fn pave(&self, s: &mut Yard, z: f64) {
        let mut m = Soup::default();
        crate::city::deck::slab(&mut m, &self.gone, z, 0.8);
        let id = s.ty(plain("足元の舗装", Role::Floor, Material::Concrete, 31, [164, 160, 152], SLAB));
        s.lump(id, &m, 0.0);
    }

    /// 建物を分けた柱状の立体から、切り取った所を除く
    pub fn prisms(&self, list: Vec<Prism>) -> Vec<Prism> {
        let z = self.z * 1000.0;
        list.into_iter().flat_map(|p| {
            if p.z.0 > z - 1.0 {
                return vec![p];
            }
            let own = [Region { outline: p.ring.clone(), holes: vec![] }];
            let mut out: Vec<Prism> = region::meet(&own, &self.rest).into_iter().map(|r| Prism { ring: r.outline, z: (p.z.0, p.z.1.min(z)), over: p.over }).collect();
            if p.z.1 > z + 1.0 {
                out.push(Prism { ring: p.ring, z: (z, p.z.1), over: !self.posts });
            }
            out
        }).collect()
    }
}

/// 三角形に折れたガラスの面。o を左下とし、横 u と縦の大きさ size の範囲に、幅と高さが step の三角形を並べる。
/// 折れ目の点は、z の範囲の下にあるものほど、外へ出す。
#[allow(clippy::too_many_arguments)]
pub fn folds(out: &mut Soup, o: DVec3, u: DVec3, size: DVec2, n: DVec3, step: DVec2, deep: f64, z: (f64, f64)) {
    let (cols, rows) = ((size.x / step.x).round().max(1.0) as usize, (size.y / step.y).round().max(1.0) as usize);
    let at = |i: usize, j: usize| {
        let p = o + u * (size.x * i as f64 / cols as f64) + DVec3::Z * (size.y * j as f64 / rows as f64);
        let edge = i == 0 || i == cols || j == rows && p.z > z.1 - 1.0;
        let far = ((z.1 - p.z) / (z.1 - z.0)).clamp(0.0, 1.0);
        p + n * if edge { 0.05 } else if (i + j) % 2 == 0 { deep * (0.35 + 0.65 * far) } else { 0.12 }
    };
    for i in 0..cols {
        for j in 0..rows {
            let q = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
            let (a, b) = if (i + j) % 2 == 0 { ([q[0], q[1], q[2]], [q[0], q[2], q[3]]) } else { ([q[0], q[1], q[3]], [q[1], q[2], q[3]]) };
            for t in [a, b] {
                out.face(&[t.to_vec()], TINT);
                // 三角形の縁の枠
                for k in 0..3 {
                    let (p, d) = (t[k], t[(k + 1) % 3] - t[k]);
                    let side = n.cross(d).normalize_or_zero() * 0.07;
                    out.slab(p, d, side, n * 0.06, BASE);
                }
            }
        }
    }
}

/// 低層部の上に載る高層部の輪郭（mm）を、図面に合わせて直す
pub fn tower(name: &str, r: Region) -> Region {
    let cut = |c: &[DVec2]| region::minus(std::slice::from_ref(&r), &[Region { outline: mm(c), holes: vec![] }]).into_iter().max_by(|a, b| a.area().total_cmp(&b.area())).unwrap_or(r.clone());
    if name.contains("取引所") {
        // 円筒の玄関の上には、高層部を載せない
        return cut(&[dvec2(280.0, -300.0), dvec2(341.0, -300.0), dvec2(341.0, -180.0), dvec2(280.0, -180.0)]);
    }
    if name.contains("ステーションワン") {
        // 4つの角を斜めに落とす
        let p: Vec<DVec2> = region::points(&r.outline).iter().map(|p| *p / 1000.0).collect();
        let mut out = vec![];
        for i in 0..p.len() {
            let (a, b, c) = (p[(i + p.len() - 1) % p.len()], p[i], p[(i + 1) % p.len()]);
            let sharp = (b - a).normalize_or_zero().dot((c - b).normalize_or_zero()).abs() < 0.5 && b.distance(a) > 15.0 && b.distance(c) > 15.0;
            if sharp { out.extend([b + (a - b).normalize() * 8.0, b + (c - b).normalize() * 8.0]) } else { out.push(b) }
        }
        return Region { outline: mm(&out), holes: r.holes };
    }
    r
}

/// 箱では表せない形を加える。foot と high は、建物の足元と上端の高さ。
pub fn extras(s: &mut Yard, name: &str, outline: &[DVec2], foot: f64, high: f64) {
    let on = |x: f64, y: f64| crate::city::land::inside(dvec2(x, y), outline);
    use Material::{Concrete as RC, Panel as PN, Steel as ST};
    let mut add = |t: Type, m: &Soup| {
        let id = s.ty(t);
        s.lump(id, m, 0.0);
    };
    if name.contains("取引所 低層部") {
        // 1935年の市場館から残された、北西の角の円筒の玄関。3層分の付け柱の上に、小さな窓の並ぶ円筒が載る。
        let (c, r) = (dvec2(319.6, -231.4), 17.8);
        let (mut stone, mut dark) = (Soup::default(), Soup::default());
        lathe(&mut stone, c, 0.0, 56, &[(r + 0.1, foot - 0.5), (r + 0.1, foot + 2.2), (r - 0.25, foot + 2.3), (r - 0.25, foot + 16.6), (r + 0.75, foot + 16.7), (r + 0.75, foot + 17.6), (r + 0.3, foot + 17.8), (r + 0.3, foot + 21.4), (r + 0.5, foot + 21.5), (r + 0.5, foot + 22.2), (0.0, foot + 22.2)]);
        lathe(&mut stone, c, 0.0, 48, &[(13.4, foot + 22.0), (13.4, foot + 24.2), (13.0, foot + 24.4), (13.0, foot + 28.2), (13.5, foot + 28.4), (13.5, foot + 29.4), (12.6, foot + 30.0), (0.0, foot + 30.0)]);
        // 付け柱と窓は、道路に面した北西の側だけに並べる
        for k in 0..13 {
            let a = (60.0 + k as f64 * 13.0f64).to_radians();
            let d = DVec2::from_angle(a);
            stone.block((c + d * (r + 0.05)).extend(foot + 2.2), d, DVec3::new(-0.5, -0.75, 0.0), DVec3::new(0.65, 0.75, 14.5), BASE);
            if k < 12 {
                let d = DVec2::from_angle(a + 6.5f64.to_radians());
                dark.block((c + d * (r - 0.3)).extend(0.0), d, DVec3::new(0.0, -0.75, foot + 4.2), DVec3::new(0.12, 0.75, foot + 14.6), BASE);
                dark.block((c + d * (r + 0.25)).extend(0.0), d, DVec3::new(0.0, -0.6, foot + 18.4), DVec3::new(0.1, 0.6, foot + 20.6), BASE);
            }
        }
        for k in 0..24 {
            let d = DVec2::from_angle(k as f64 / 24.0 * std::f64::consts::TAU);
            dark.block((c + d * 12.96).extend(0.0), d, DVec3::new(0.0, -0.6, foot + 25.0), DVec3::new(0.1, 0.6, foot + 27.2), BASE);
        }
        add(plain("取引所の円筒 石", Role::Wall, RC, 31, [206, 201, 190], [900.0, 450.0]), &stone);
        add(plain("取引所の円筒 窓", Role::Object, PN, 1, [48, 50, 54], METAL), &dark);
    }
    if name.ends_with("ステーションワン") {
        // 低層部と高層部の間のくぼみに、外壁と同じ間隔で立つ柱
        let mut post = Soup::default();
        for i in 0..outline.len() {
            let (a, b) = (outline[i], outline[(i + 1) % outline.len()]);
            let (d, n) = ((b - a).normalize_or_zero(), (a.distance(b) / 3.2).round().max(1.0));
            for k in 0..n as usize {
                post.block(a.lerp(b, k as f64 / n).extend(0.0), d, DVec3::new(-0.35, -0.7, foot + 49.0), DVec3::new(0.35, 0.7, foot + 56.4), BASE);
            }
        }
        add(plain("ステーションワンの柱", Role::Column, RC, 31, STONE, SLAB), &post);
    }
    if name.contains("HEP FIVE") && on(330.0, 105.0) {
        // 西の入口に並ぶ、昇降機の円筒。上の方だけが赤い。
        let mut red = Soup::default();
        for y in [99.0, 92.0] {
            lathe(&mut red, dvec2(296.6, y), 0.0, 24, &[(3.6, foot + 34.5), (3.6, foot + 45.8), (0.0, foot + 45.8)]);
        }
        add(plain("HEP FIVE 赤い壁", Role::Wall, ST, 1, [156, 38, 54], METAL), &red);
    }
    if name.contains("ＪＸＴＧ") && on(-1032.0, 622.0) {
        // ピロティの中央に立つ、石で包んだ2本の大きな柱
        let (mut post, c, u) = (Soup::default(), dvec2(-1032.0, 622.0), DVec2::from_angle(40f64.to_radians()));
        for (a, b) in [(-6.0, 10.2), (6.0, 10.2), (-6.0, -10.2), (6.0, -10.2)] {
            post.column((c + u * a + u.perp() * b).extend(foot - 0.5), 1.25, 18.6, BASE);
        }
        add(plain("石の大柱", Role::Column, RC, 31, [150, 140, 132], SLAB), &post);
    }
    if name.contains("弁護士会館") && on(235.6, 113.3) {
        // 屋上の、円形のヘリポート
        let (mut disc, c) = (Soup::default(), dvec2(235.6, 113.3));
        lathe(&mut disc, c, 0.0, 40, &[(0.0, high + 2.2), (8.6, high + 2.2), (9.0, high + 2.5), (9.0, high + 3.0), (0.0, high + 3.0)]);
        for k in 0..8 {
            disc.column((c + DVec2::from_angle(k as f64 * 0.785) * 5.6).extend(high - 1.5), 0.16, 4.0, BASE);
        }
        add(plain("ヘリポート", Role::Roof, ST, 6, [176, 178, 178], METAL), &disc);
    }
    if name.contains("こども本の森") {
        // 東の端の円筒。直径 3.9m、高さ 12.35m。
        let mut tower = Soup::default();
        lathe(&mut tower, dvec2(291.1, -52.5), 0.0, 36, &[(2.25, foot - 0.5), (2.25, foot + 12.35), (1.95, foot + 12.35), (1.95, foot + 11.6), (0.0, foot + 11.6)]);
        add(plain("こども本の森の円筒", Role::Wall, RC, 2, [176, 175, 170], [1800.0, 900.0]), &tower);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 南を向いた壁
    fn wall(w: f64, z: (f64, f64)) -> Vec<Vec<DVec3>> {
        vec![vec![DVec3::new(0.0, 0.0, z.0), DVec3::new(w, 0.0, z.0), DVec3::new(w, 0.0, z.1), DVec3::new(0.0, 0.0, z.1)]]
    }

    fn area(r: &[Vec<DVec3>]) -> f64 {
        normal(&r[0]).length() / 2.0
    }

    #[test]
    fn walls_are_cut_where_the_look_changes() {
        let p = Parts::of("大阪富国生命ビル", 2.0);
        let list = p.split(&wall(30.0, (2.0, 134.0)));
        assert_eq!(list.len(), 3);
        assert!((list.iter().map(|l| area(&l.0)).sum::<f64>() - 30.0 * 132.0).abs() < 1e-6);
        assert!(list.iter().all(|l| l.1.is_some()) && list[0].1.unwrap().skin.style.relief == Relief::Fold(66.0));
        // 名前の違う建物は切らない
        assert!(Parts::of("ただのビル", 0.0).is_empty());
    }

    #[test]
    fn faces_choose_the_look() {
        let p = Parts::of("ブリーゼタワー", 0.0);
        let turn = |deg: f64| -> Vec<Vec<DVec3>> { wall(20.0, (60.0, 160.0)).iter().map(|r| r.iter().map(|q| DVec2::from_angle((deg + 90.0f64).to_radians()).rotate(q.truncate()).extend(q.z)).collect()).collect() };
        let look = |deg| p.split(&turn(deg))[0].1.unwrap().skin.finish;
        assert_eq!([look(110.0), look(20.0), look(-160.0), look(-70.0)], [6, 1, 1, 6]);
    }

    #[test]
    fn carved_buildings_keep_their_area() {
        let r = [dvec2(-260.0, 545.0), dvec2(-192.0, 545.0), dvec2(-192.0, 575.0), dvec2(-260.0, 575.0)];
        let c = Carved::of("梅新第一生命ビル", &r, 1.0).unwrap();
        let sum = |l: &[Region]| l.iter().map(Region::area).sum::<f64>() / 1e6;
        assert!((sum(&c.rest) + sum(&c.gone) - 68.0 * 30.0).abs() < 0.1 && c.rest.len() == 2 && c.gone.len() == 1);
        assert!((sum(&c.gone) / 30.0 - 13.0).abs() < 0.2, "{}", sum(&c.gone));
        // 通り抜けの上には、下に柱のない立体が載る
        let list = c.prisms(vec![Prism { ring: mm(&r), z: (1000.0, 71000.0), over: false }]);
        assert_eq!(list.iter().filter(|p| p.over).count(), 1);
        assert_eq!(list.len(), 3);
    }
}
