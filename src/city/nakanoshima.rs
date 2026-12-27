//! 大阪の淀屋橋と中之島。範囲、建物ごとの外観、公園、船、視点を決める。
//!
//! 建物の外形と道路の輪郭は PLATEAU による。川、橋、車線、公園、樹木と、PLATEAU の測量より新しい建物は OpenStreetMap から作る。
//! 橋と川は river.rs、中央公会堂、図書館、日銀旧館は classic.rs で作る。
//! 窓割り、外壁の色、夜の照明は、実測ではなく、見た目が近くなるように選んだもの。

use super::classic::{self, Classic};
use super::deck::{rings, within};
use super::frame::{self, Prism};
use super::gml::{self, Rings, Use};
use super::land::{self, Cells, Dem, Land, bounds, inside};
use super::night::{Glow, Night};
use super::osm::Way;
use super::program;
use super::river::{self, Bridge, Form, Viaduct, drape};
use super::roads::{Net, steps};
use super::shell::{self, FINS, GLAZED, GRID, MASONRY, RIBBON, Style};
use super::site::{Body3, Plan, SLAB, Skin, TILE, Yard, center, fit, mm, part, plain, skin, snap};
use super::soup::{Soup, normal};
use super::street::{self, Mood, Spot, Spread, Thing, heading, pick};
use super::{Frame, osm};
use crate::build::Template;
use crate::doc::*;
use crate::geometry::{BASE, GLASS, WINDOW};
use crate::parts::Part;
use crate::region::{self, Region, Ring};
use anyhow::{Context, Result, ensure};
use glam::{DVec2, DVec3, dvec2};
use rayon::prelude::*;
use std::f64::consts::TAU;
use std::path::Path;

/// 原点。中之島の、市役所と中央公会堂の南の辺り。
const HERE: Frame = Frame { lat: 34.6935, lon: 135.5035 };
const SOURCE: &str = "3D都市モデル（Project PLATEAU）大阪市（2025年度）、地理院タイル（標高タイル）、© OpenStreetMap contributors（ODbL）を加工して作成。窓割り、外壁の色、橋の寸法、歴史的建築の細部などは推定";
/// 細かく作る範囲（m）。西は日本銀行、東は難波橋とばら園まで。
const LO: DVec2 = DVec2::new(-480.0, -330.0);
const HI: DVec2 = DVec2::new(530.0, 300.0);
/// 遠景として、外形だけを置く距離（m）
const FAR: f64 = 900.0;
/// これより広い建物には、柱、梁、床を作り、中の明かりが見えるようにする（m²）
const FRAMED: f64 = 420.0;

const METAL: [f64; 2] = [0.0; 2];

/// 名前の分かる建物の外観。名前の一部が合うものを、上から順に探す。
const KNOWN: &[(&str, Skin)] = &[
    // 明るい御影石。太い柱型の間に、奥まった窓が縦に並ぶ。
    ("大阪市役所", skin(31, [196, 190, 178], SLAB, Style { floor: 5.0, ground: 6.0, bay: 3.9, pier: 1.3, band: 1.5, deep: 1.1, lift: 0.7, ..GRID })),
    // 大きな石の面に、小さい窓が点々と並ぶ
    ("日本銀行", skin(31, [180, 173, 160], SLAB, Style { floor: 4.8, ground: 6.5, bay: 6.4, pier: 4.9, band: 3.3, deep: 0.3, lift: 0.24, ..GRID })),
    // 淀屋橋駅の東西の高層ビル。低層部は LOW で変える。
    ("ステーションワン", skin(6, [206, 206, 202], METAL, Style { floor: 4.4, ground: 8.0, bay: 3.2, pier: 0.75, band: 1.0, deep: 0.75, lift: 0.7, ..GRID })),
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

/// 範囲の西の外にあって、川からよく見える超高層ビルの外観：建物の中の1点と、外観
const SKYLINE: &[((f64, f64), Skin)] = &[
    // 中之島セントラルタワー：明るい格子
    ((-506.0, 32.0), skin(14, [178, 180, 178], METAL, Style { floor: 4.6, bay: 3.2, pier: 0.9, band: 1.5, deep: 0.5, lift: 0.4, ..GRID })),
    // 大阪三井物産ビル
    ((-560.0, 28.0), skin(6, [150, 166, 178], METAL, Style { floor: 4.3, bay: 1.8, pier: 0.14, band: 0.6, deep: 0.3, ..GLAZED })),
    // 中之島フェスティバルタワーと、ウエスト：灰褐色の横の帯
    ((-646.0, -3.0), skin(6, [138, 138, 134], METAL, Style { floor: 4.5, band: 1.6, lift: 0.4, ..RIBBON })),
    ((-734.0, -9.0), skin(6, [138, 138, 134], METAL, Style { floor: 4.5, band: 1.6, lift: 0.4, ..RIBBON })),
];

/// 低層部の外観が高層部と違う建物の、低層部の外観
const LOW: &[(&str, Skin)] = &[
    ("ステーションワン", skin(6, [206, 206, 202], METAL, Style { floor: 4.4, ground: 8.0, bay: 3.2, pier: 0.85, band: 1.1, deep: 0.9, lift: 0.8, ..GRID })),
    // 石のひさしが、各階に深く張り出す
    ("ゲートタワー", skin(31, [146, 145, 141], SLAB, Style { floor: 4.6, ground: 7.5, bay: 6.4, pier: 0.5, band: 1.0, deep: 0.5, lift: 1.1, ..GRID })),
    ("取引所", skin(31, [196, 188, 170], SLAB, Style { floor: 5.2, ground: 7.5, bay: 4.2, pier: 1.7, band: 1.8, deep: 0.8, lift: 0.3, ..MASONRY })),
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
    ("淀屋橋ステーションワン", (-190.0, -175.0), 50.0, 149.2, 3.5),
    // 低層部と高層部の境が分からないので、低層部は1階分だけにする
    ("日本生命淀屋橋ビル", (-111.0, -175.0), 9.0, 123.0, 1.5),
    ("大阪取引所", (340.0, -240.0), 25.0, 127.4, 9.0),
];

/// classic.rs で作る建物。同じ場所の、ほかの出典の建物は使わない。
const HALL: (f64, f64) = (46.0, 4.0);
const BANK: (f64, f64) = (-275.0, 30.0);
/// 図書館の中央の棟、北と南の翼棟、2つの渡り廊下
const LIBRARY: [(f64, f64); 5] = [(-31.0, 17.0), (-28.0, 48.0), (-31.0, -14.0), (-30.0, 40.0), (-32.5, -5.8)];

/// 青いりんごの彫刻の位置。写真の撮影位置から推定した。
const APPLE: DVec2 = DVec2::new(258.0, -24.5);

/// 橋ごとの形。径間の数と形は写真を見て決めた。大江橋は、両岸の歩道の下の短いアーチも数えている。
const FORMS: &[Form] = &[
    Form { name: "淀屋橋", bays: &[0.35, 1.6, 0.35], arch: true, rise: 0.9, stone: true, tint: [176, 170, 158], lamps: 13.0, comb: false, arcade: true, glow: Glow::Warm },
    Form { name: "大江橋", bays: &[0.7, 1.2, 1.2, 0.7], arch: true, rise: 0.8, stone: true, tint: [176, 170, 158], lamps: 18.0, comb: false, arcade: true, glow: Glow::Warm },
    Form { name: "水晶橋", bays: &[1.0, 1.0, 1.0, 1.0], arch: true, rise: 1.5, stone: true, tint: [184, 176, 158], lamps: 18.0, comb: true, arcade: false, glow: Glow::Warm },
    Form { name: "難波橋", bays: &[1.0, 1.4, 1.0], arch: true, rise: 0.6, stone: true, tint: [168, 164, 156], lamps: 14.0, comb: false, arcade: false, glow: Glow::Warm },
    Form { name: "栴檀木橋", bays: &[1.0, 1.2, 1.0], arch: false, rise: 0.8, stone: false, tint: [150, 142, 130], lamps: 14.0, comb: false, arcade: false, glow: Glow::Warm },
    Form { name: "鉾流橋", bays: &[1.0, 1.2, 1.0], arch: true, rise: 0.6, stone: true, tint: [172, 168, 158], lamps: 15.0, comb: false, arcade: false, glow: Glow::Warm },
    Form { name: "ばらぞの橋", bays: &[1.0], arch: true, rise: 1.2, stone: true, tint: [184, 180, 170], lamps: 12.0, comb: false, arcade: false, glow: Glow::Warm },
    Form { name: "中之島ガーデンブリッジ", bays: &[1.0, 1.2, 1.0], arch: false, rise: 0.8, stone: false, tint: [150, 164, 154], lamps: 16.0, comb: false, arcade: false, glow: Glow::Blue },
];
/// 夜に青く照らされる、大江橋から西の橋脚と護岸の範囲
fn blue(p: DVec2) -> bool {
    (-470.0..-248.0).contains(&p.x) && p.y > 60.0
}
const OTHER: Form = Form { name: "", bays: &[1.0, 1.0, 1.0], arch: false, rise: 0.5, stone: false, tint: [162, 160, 154], lamps: 16.0, comb: false, arcade: false, glow: Glow::Warm };

fn look(name: &str, i: usize) -> Skin {
    KNOWN.iter().find(|k| name.contains(k.0)).map_or(COMMON[(pick(i, 77) * COMMON.len() as f64) as usize], |k| k.1)
}

fn low(name: &str) -> Option<Skin> {
    LOW.iter().find(|l| name.contains(l.0) && name.ends_with("低層部")).map(|l| l.1)
}

fn inner(p: DVec2) -> bool {
    p.cmpgt(LO).all() && p.cmplt(HI).all()
}

fn area(r: &[DVec2]) -> f64 {
    crate::roof::area(r).abs()
}

fn footprint(b: &gml::Building) -> Vec<DVec2> {
    let r = if b.outline.len() >= 3 { &b.outline } else { &b.faces[0].rings[0] };
    r.iter().map(|p| p.truncate()).collect()
}

/// 高さの分からない建物の高さ
fn guess(b: &osm::Building) -> f64 {
    if b.name.contains("こども本の森") {
        return 11.5;
    }
    b.height.unwrap_or(match b.storeys {
        0 => 7.0,
        n => 1.5 + n as f64 * 3.7,
    })
}

/// 地図の建物のうち、点を含む輪郭
fn ring_at(map: &osm::Map, p: (f64, f64)) -> Option<Vec<DVec2>> {
    let p = dvec2(p.0, p.1);
    map.buildings.iter().filter(|b| inside(p, &b.outline)).min_by(|a, b| area(&a.outline).total_cmp(&area(&b.outline))).map(|b| b.outline.clone())
}

/// 2つの出典の建物をまとめる
fn plans(city: &[gml::Building], map: &osm::Map, own: &[Vec<DVec2>], land: &Land) -> Vec<Plan> {
    let mut out: Vec<Plan> = vec![];
    let mut cells = Cells::new(40.0);
    // 個別に作る建物と重なるものは除く
    let taken = |r: &[DVec2]| own.iter().any(|o| region::overlap(&mm(r), &mm(o)) > region::size(&mm(r)) * 0.3);
    let base = |r: &[DVec2]| r.iter().map(|p| land.z(*p)).fold(f64::MAX, f64::min);
    for (name, at, foot, high, back) in TOWERS {
        let Some(outline) = ring_at(map, *at) else { continue };
        let z = base(&outline);
        let whole = [Region { outline: mm(&outline), holes: vec![] }];
        let Some(top) = region::grow(&whole, -back * 1000.0).into_iter().max_by(|a, b| a.area().total_cmp(&b.area())) else { continue };
        let podium = format!("{name} 低層部");
        for (n, r, h) in [(podium.as_str(), outline, *foot), (name, rings(&top).remove(0), *high)] {
            let (lo, hi) = bounds(r.iter().copied());
            cells.add(lo, hi, out.len());
            out.push(Plan { skin: low(n).unwrap_or_else(|| look(n, 0)), name: n.into(), storeys: 0, outline: r, body: Body3::Raised(vec![], (z - 0.5, z + h)) });
        }
    }
    let special = out.len();
    let hits = |cells: &Cells, out: &[Plan], r: &[DVec2], upto: usize| -> f64 {
        let (lo, hi) = bounds(r.iter().copied());
        cells.near(lo, hi).into_iter().filter(|k| *k < upto).map(|k| region::overlap(&mm(r), &mm(&out[k].outline))).sum()
    };
    for (i, b) in city.iter().enumerate() {
        let outline = footprint(b);
        let size = area(&outline);
        if !inner(center(&outline)) || size < 12.0 || GONE.iter().any(|p| inside(dvec2(p.0, p.1), &outline)) || taken(&outline) || hits(&cells, &out, &outline, special) > size * 0.3e6 {
            continue;
        }
        let (lo, hi) = bounds(outline.iter().copied());
        cells.add(lo, hi, out.len());
        let name = ALIAS.iter().find(|a| b.name.is_empty() && inside(dvec2(a.0.0, a.0.1), &outline)).map_or(b.name.as_str(), |a| a.1).to_string();
        out.push(Plan { skin: look(&name, i), name, storeys: b.storeys, outline, body: Body3::Faces(b.faces.clone()) });
    }
    let known = out.len();
    for (i, b) in map.buildings.iter().enumerate() {
        if !inner(center(&b.outline)) || area(&b.outline) < 25.0 || taken(&b.outline) {
            continue;
        }
        let ring = mm(&b.outline);
        let (lo, hi) = bounds(b.outline.iter().copied());
        let near: Vec<(f64, usize)> = cells.near(lo, hi).into_iter().map(|k| (region::overlap(&ring, &mm(&out[k].outline)), k)).collect();
        if near.iter().map(|h| h.0).sum::<f64>() > region::size(&ring) * 0.3 {
            for (a, k) in near {
                // 同じ建物なら、名前だけを使う
                if (special..known).contains(&k) && !b.name.is_empty() && out[k].name.is_empty() && a > region::size(&mm(&out[k].outline)) * 0.5 {
                    out[k].skin = look(&b.name, k);
                    out[k].name = b.name.clone();
                }
            }
            continue;
        }
        let z = base(&b.outline);
        out.push(Plan { skin: look(&b.name, i + 5000), name: b.name.clone(), storeys: b.storeys, outline: b.outline.clone(), body: Body3::Raised(b.holes.clone(), (z - 0.5, z + guess(b))) });
    }
    out
}

/// 外壁の符号
fn coat(k: &Skin) -> Type {
    let name = format!("外壁 {} {:02x}{:02x}{:02x}", FINISHES[k.finish as usize - 1], k.tint[0], k.tint[1], k.tint[2]);
    plain(&name, Role::Wall, Material::Concrete, k.finish, k.tint, k.joint)
}

/// 建物の足元と上端の高さ
fn span(p: &Plan) -> (f64, f64) {
    match &p.body {
        Body3::Faces(f) => f.iter().flat_map(|f| &f.rings[0]).fold((f64::MAX, f64::MIN), |(l, h), q| (l.min(q.z), h.max(q.z))),
        Body3::Raised(_, z) => *z,
        Body3::Brick(z) => (*z, *z),
    }
}

/// 建物を、屋根の面ごとの柱状の立体に分ける（mm）
fn prisms(p: &Plan) -> Vec<Prism> {
    match &p.body {
        Body3::Faces(list) => {
            let low = span(p).0;
            list.iter().filter(|f| normal(&f.rings[0]).normalize_or_zero().z > 0.05).map(|f| {
                let z = f.rings[0].iter().map(|q| q.z).fold(f64::MAX, f64::min);
                // PLATEAU の屋根にはパラペットがないので、躯体の側で下げる分を足しておく
                Prism { ring: mm(&f.rings[0].iter().map(|q| q.truncate()).collect::<Vec<_>>()), z: (low * 1000.0, (z + shell::PARAPET.1) * 1000.0), over: false }
            }).collect()
        }
        Body3::Raised(_, z) => vec![Prism { ring: mm(&p.outline), z: (z.0 * 1000.0, z.1 * 1000.0), over: false }],
        Body3::Brick(_) => vec![],
    }
}

/// 街並み全体を out に作る
pub fn command(dir: &Path, out: &Path) -> Result<()> {
    ensure!(!out.exists(), "{} がすでにある", out.display());
    let time = std::time::Instant::now();
    let mut files: Vec<_> = std::fs::read_dir(dir).with_context(|| format!("{} を開けない", dir.display()))?.collect::<std::io::Result<Vec<_>>>()?.into_iter().map(|f| f.path()).collect();
    files.sort();
    let named = |p: &Path, end: &str| p.to_string_lossy().ends_with(end);
    let models = files.par_iter().filter(|p| named(p, ".gml") || named(p, ".gml.gz")).map(|p| gml::load(p, &HERE).with_context(|| format!("{} を読めない", p.display()))).collect::<Result<Vec<_>>>()?;
    let mut city = gml::Model::default();
    for m in models {
        city.buildings.extend(m.buildings);
        city.lots.extend(m.lots);
    }
    let mut map = osm::Map::default();
    for p in files.iter().filter(|p| named(p, ".json")) {
        let m = osm::parse(&std::fs::read_to_string(p)?, &HERE).with_context(|| format!("{} を読めない", p.display()))?;
        map.buildings.extend(m.buildings);
        map.trees.extend(m.trees);
        map.ways.extend(m.ways);
    }
    ensure!(!city.buildings.is_empty() && !map.ways.is_empty(), "{} に、建物の CityGML か OpenStreetMap の JSON がない", dir.display());
    println!("読み込み {:.1}秒  建物 {}（PLATEAU）{}（OpenStreetMap）  道路の輪郭 {}  樹木 {}", time.elapsed().as_secs_f32(), city.buildings.len(), map.buildings.len(), city.lots.len(), map.trees.len());

    let water = river::water(&map.ways, FAR + 50.0);
    ensure!(!water.is_empty(), "川の輪郭がない");
    let dry = || -> Result<Dem> {
        let mut d = Dem::load(HERE, &land::tiles(dir)?)?;
        d.drain(|p| within(p, &water));
        Ok(d)
    };
    let bridges = river::bridges(&map.ways, FORMS, OTHER, &dry()?);
    // 橋の上の道は、地上の道と同じ扱いにし、高さだけを橋に合わせる
    for w in map.ways.iter_mut().filter(|w| !w.tag("highway").is_empty() && !w.tag("bridge").is_empty() && w.line.len() > 1) {
        let mid = w.line[w.line.len() / 2 - 1].midpoint(w.line[w.line.len() / 2]);
        if !w.tag("highway").starts_with("motorway") && bridges.iter().any(|b| inside(mid, &b.span.ring)) {
            w.tags.insert("layer".into(), "0".into());
        }
    }
    let net = Net::new(&map.ways);
    let own: Vec<Vec<DVec2>> = std::iter::once(HALL).chain([BANK]).chain(LIBRARY).filter_map(|p| ring_at(&map, p)).collect();
    ensure!(own.len() == 7, "中央公会堂、日本銀行旧館、図書館の輪郭が揃っていない（{}）", own.len());
    // 道路を決める前に、建物の輪郭が要る。地面の高さは標高データだけで決める。
    let plans = plans(&city.buildings, &map, &own, &Land::new(dry()?, vec![], LO, HI));
    // 道路と歩道を作らない所：建物と、橋のない水面。穴のない形にするため、水面は細かく切る。
    let decks: Vec<Region> = region::union(&bridges.iter().map(|b| mm(&b.ring)).collect::<Vec<_>>());
    let open = region::minus(&water, &decks);
    let mut solid: Vec<Ring> = plans.iter().map(|p| mm(&p.outline)).chain(own.iter().map(|r| mm(r))).collect();
    let mut x = LO.x;
    while x < HI.x {
        for y in [LO.y, 0.0] {
            let cell = [Region { outline: mm(&[dvec2(x, y), dvec2(x + 40.0, y), dvec2(x + 40.0, y + 330.0), dvec2(x, y + 330.0)]), holes: vec![] }];
            solid.extend(region::meet(&open, &cell).into_iter().map(|r| r.outline));
        }
        x += 40.0;
    }
    let mut lots = city.lots.clone();
    lots.extend(bridges.iter().map(|b| vec![b.ring.iter().map(|p| p.extend(0.0)).collect()]));
    let paved = net.paved(&lots, &solid, LO, HI);
    let land = Land::bridged(dry()?, paved, bridges.iter().map(|b| b.span.clone()).collect(), LO, HI);
    let high = Viaduct::new(&map.ways, FAR);
    println!("建物 {}  橋 {}  道路の面 {}  {:.1}秒", plans.len(), bridges.len(), land.roads.list.len(), time.elapsed().as_secs_f32());

    let town = Town { land: &land, net: &net, plans: &plans, map: &map, water: &water, bridges: &bridges, high: &high, own: &own };
    let mut doc = Doc::open(out)?;
    crate::build::create(&mut doc, Template::Blank);
    let levels = [("水面", river::LEVEL * 1000.0), ("地面", 3000.0)].map(|(n, z)| (doc.new_id(), Some(Item::Level(Level { name: n.into(), z }))));
    doc.commit("階を作成", levels.into());
    let site = Site { latitude: Some(HERE.lat), longitude: Some(HERE.lon), north: 0.0, source: SOURCE.into(), ..Default::default() };
    let id = doc.new_id();
    doc.commit("敷地の位置と出典を記録", vec![(id, Some(Item::Site(site)))]);
    let items = town.compose(&mut doc, &city.buildings, &city.lots);
    doc.commit("淀屋橋と中之島の街並みを配置", items);
    println!("{} 部材  {:.1}秒", doc.data.elements.len(), time.elapsed().as_secs_f32());
    drop(doc);
    crate::save::forget(out)
}

struct Town<'a> {
    land: &'a Land,
    net: &'a Net,
    plans: &'a [Plan],
    map: &'a osm::Map,
    water: &'a [Region],
    bridges: &'a [Bridge],
    high: &'a Viaduct,
    own: &'a [Vec<DVec2>],
}

impl Town<'_> {
    /// 街並みの部材をすべて作る
    fn compose(&self, doc: &mut Doc, all: &[gml::Building], lots: &[Rings]) -> crate::build::Items {
        let mut s = Yard::new(doc, "中之島", HERE);
        let mut night = Night::default();
        self.ground(&mut s);
        self.river(&mut s, &mut night);
        self.greens(&mut s);
        self.buildings(&mut s, &mut night);
        self.classics(&mut s, &mut night);
        self.life(&mut s, &mut night);
        for (g, m) in &night.lit {
            let (name, tint) = g.tint();
            let id = s.ty(plain(&format!("照明 {name}"), Role::Object, Material::Panel, 41, tint, METAL));
            s.spread(id, m);
        }
        let id = s.ty(plain("照明の枠", Role::Object, Material::Steel, 1, [150, 152, 154], METAL));
        s.spread(id, &night.frame);
        self.distance(&mut s, all, lots);
        self.shots(&mut s);
        s.b.items
    }

    fn ways<'b>(&'b self, k: &'b str, v: &'b [&'b str]) -> impl Iterator<Item = &'b Way> {
        self.map.ways.iter().filter(move |w| v.contains(&w.tag(k)) && w.line.iter().any(|p| inner(*p)))
    }

    /// 建物のある所か
    fn blocked(&self) -> impl Fn(DVec2) -> bool + '_ {
        let list: Vec<&Vec<DVec2>> = self.plans.iter().map(|p| &p.outline).chain(self.own).collect();
        let mut foot = Cells::new(20.0);
        for (i, r) in list.iter().enumerate() {
            let (lo, hi) = bounds(r.iter().copied());
            foot.add(lo, hi, i);
        }
        move |p| foot.near(p, p).into_iter().any(|i| inside(p, list[i]))
    }

    /// 橋の上か
    fn aloft(&self, p: DVec2) -> bool {
        self.bridges.iter().any(|b| inside(p, &b.span.ring))
    }

    /// 建物、水面、橋のない地面か
    fn dry(&self, p: DVec2) -> bool {
        inner(p) && !within(p, self.water) && !self.aloft(p)
    }

    /// 地面、車道と歩道、白線
    fn ground(&self, s: &mut Yard) {
        use Material::{Concrete as RC, Panel as PN};
        let (stone, base) = river::ground(self.land, self.water);
        let id = s.ty(plain("敷地の舗装", Role::Site, RC, 34, [152, 147, 138], [300.0, 300.0]));
        s.spread(id, &stone);
        for (of, m) in self.land.paving() {
            let t = match of {
                Use::Carriage | Use::Crossing => plain("道路 アスファルト", Role::Site, RC, 33, [72, 73, 76], METAL),
                Use::Walk => plain("道路 歩道", Role::Site, RC, 34, [158, 148, 134], [300.0, 300.0]),
                Use::Island => plain("道路 交通島", Role::Site, RC, 2, [98, 98, 98], METAL),
            };
            let id = s.ty(t);
            s.spread(id, &m);
        }
        let id = s.ty(plain("道路の下地", Role::Site, RC, 33, [72, 73, 76], METAL));
        s.spread(id, &base);
        let id = s.ty(plain("道路 白線", Role::Site, PN, 1, [222, 222, 218], METAL));
        s.spread(id, &self.net.lines(self.land));
    }

    /// 水面、護岸、橋、高速道路、船
    fn river(&self, s: &mut Yard, night: &mut Night) {
        use Material::{Concrete as RC, Panel as PN, Steel as ST};
        let mut put = |t: Type, m: &Soup| {
            let id = s.ty(t);
            s.spread(id, m);
        };
        put(plain("川の水面", Role::Site, PN, 35, [30, 46, 42], METAL), &river::surface(self.water));
        let (wall, cap, rail) = river::banks(self.land, self.water, FAR + 50.0);
        put(plain("護岸", Role::Site, RC, 31, [128, 122, 110], [900.0, 450.0]), &wall);
        put(plain("護岸の笠石", Role::Site, RC, 31, [176, 172, 162], SLAB), &cap);
        put(plain("川沿いの柵", Role::Railing, ST, 1, [96, 100, 100], METAL), &rail);
        let mut iron = Soup::default();
        let mut dark = Soup::default();
        for b in self.bridges {
            let mut stone = b.body(&mut dark);
            let here = inner(b.span.a.midpoint(b.span.b));
            if here {
                b.parapet(&mut stone, &mut iron, night);
            }
            let t = b.form.tint;
            put(plain(&format!("橋 {:02x}{:02x}{:02x}", t[0], t[1], t[2]), Role::Beam, RC, 31, t, [1500.0, 750.0]), &stone);
        }
        put(plain("橋の灯具と鉄の高欄", Role::Railing, ST, 1, [52, 66, 58], METAL), &iron);
        put(plain("橋の小アーチの奥", Role::Object, RC, 2, [58, 56, 54], METAL), &dark);
        let blocked = self.blocked();
        let free = |p: DVec2| {
            let near = |r: f64| (0..8).map(move |i| p + DVec2::from_angle(i as f64 * TAU / 8.0) * r);
            !blocked(p) && !near(3.0).any(|q| self.aloft(q) || blocked(q)) && !near(2.4).any(|q| matches!(self.land.roads.of(q), Some(Use::Carriage | Use::Crossing)))
        };
        let foot = |p: DVec2| if within(p, self.water) { river::LEVEL - 1.5 } else { self.land.z(p) - 0.5 };
        let h = self.high.build(foot, free, blue, night);
        put(plain("高速道路の路面", Role::Floor, RC, 33, [82, 83, 86], METAL), &h.top);
        put(plain("高速道路の鋼の桁", Role::Beam, ST, 1, [206, 200, 166], METAL), &h.beam);
        put(plain("高速道路の橋脚", Role::Beam, RC, 2, [188, 184, 170], METAL), &h.body);
        put(plain("高速道路の遮音壁", Role::Railing, PN, 1, [214, 217, 212], METAL), &h.wall);
        put(plain("高速道路の遮音壁の線", Role::Railing, PN, 1, [96, 152, 118], METAL), &h.stripe);
        put(plain("道路 白線", Role::Site, PN, 1, [222, 222, 218], METAL), &h.line);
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
        let piers: Vec<Ring> = self.ways("man_made", &["pier"]).filter_map(|w| w.ring()).map(|r| mm(&r)).collect();
        let mut pier = Soup::default();
        super::deck::slab(&mut pier, &region::union(&piers), river::LEVEL + 0.7, 0.8);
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
                    night.of(Glow::Warm).block(p.extend(river::LEVEL + 2.5 * k), DVec2::from_angle(a), DVec3::new(9.0 * x * k - 1.2, -0.15, 0.0), DVec3::new(9.0 * x * k + 1.2, 0.15, 0.06), BASE);
                }
            }
        }
        put(plain("船 船体", Role::Object, ST, 1, [226, 226, 222], METAL), &hull);
        put(plain("船 ガラス", Role::Object, PN, 1, [190, 206, 210], METAL), &glass);
        put(plain("船 帯", Role::Object, ST, 1, [28, 72, 120], METAL), &trim);
    }

    /// 芝生、花壇、植え込み、公園の木
    fn greens(&self, s: &mut Yard) {
        use Material::Panel as PN;
        let solid: Vec<Region> = region::union(&self.plans.iter().map(|p| mm(&p.outline)).chain(self.own.iter().map(|r| mm(r))).collect::<Vec<_>>());
        let open = |list: Vec<Ring>| region::minus(&region::minus(&region::union(&list), &solid), self.water);
        let of = |k: &str, v: &[&str]| self.ways(k, v).filter_map(|w| w.ring()).collect::<Vec<_>>();
        let rings_of = |list: &[Vec<DVec2>]| list.iter().map(|r| mm(r)).collect::<Vec<_>>();
        let beds = of("landuse", &["flowerbed"]);
        let soil = open(rings_of(&beds));
        let mut grass = rings_of(&of("landuse", &["grass", "forest", "village_green"]));
        grass.extend(rings_of(&of("natural", &["wood", "shrubbery", "scrub"])));
        let grass = region::minus(&open(grass), &soil);
        let id = s.ty(plain("芝生", Role::Site, PN, 11, [98, 118, 62], METAL));
        s.spread(id, &drape(self.land, &grass, 0.10));
        let id = s.ty(plain("花壇の土", Role::Site, PN, 14, [92, 74, 56], METAL));
        s.spread(id, &drape(self.land, &soil, 0.12));
        let ponds: Vec<Ring> = self.ways("natural", &["water"]).filter(|w| w.tag("water") != "river").filter_map(|w| w.ring()).map(|r| mm(&r)).collect();
        let id = s.ty(plain("公園の池", Role::Site, PN, 35, [46, 66, 68], METAL));
        s.spread(id, &drape(self.land, &open(ponds), 0.11));

        let blocked = self.blocked();
        let mut used = Spread::new();
        self.map.trees.iter().for_each(|p| used.add(*p));
        let put = |s: &mut Yard, id: Id, p: DVec2, up: f64, angle: f64| s.b.object(id, (p.extend(self.land.roads.z(p).unwrap_or(self.land.z(p)) + up) * 1000.0).round(), angle);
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
        let bush = s.ty(part("低木", Part::Shrub, [1300.0, 1300.0, 900.0], None));
        let clear = |used: &Spread, p: DVec2, gap: f64| used.clear(p, gap) && !blocked(p) && !blocked(p + 2.0) && !blocked(p - 2.0) && self.land.roads.at(p).is_none() && self.dry(p) && !within(p, &self.high.list);
        for (k, v, gap, tree) in [("landuse", &["forest"][..], 5.0, true), ("natural", &["wood"][..], 6.0, true), ("landuse", &["grass"][..], 9.0, true), ("natural", &["shrubbery", "scrub"][..], 1.5, false)] {
            for r in self.ways(k, v).filter_map(|w| w.ring()) {
                let (lo, hi) = bounds(r.iter().copied());
                let size = ((hi - lo) / (gap * 0.6)).ceil();
                for i in 0..(size.x * size.y).min(4000.0) as usize {
                    n += 1;
                    let p = lo + (hi - lo) * dvec2(pick(n, 31), pick(n, 32));
                    // 広い芝生の中央は、空けておく
                    let mid = gap == 9.0 && area(&r) > 500.0 && (0..8).all(|i| inside(p + DVec2::from_angle(i as f64 * TAU / 8.0) * 6.0, &r));
                    if inside(p, &r) && !mid && clear(&used, p, gap * (0.75 + 0.4 * pick(i, 33))) {
                        used.add(p);
                        put(s, if tree { wood[(pick(n, 34) * 3.0) as usize] } else { bush }, p, 0.05, snap(pick(n, 35) * 360.0, 45.0));
                    }
                }
            }
        }
        for w in self.ways("natural", &["tree_row"]) {
            for (p, _) in steps(&w.line, 7.0) {
                if used.clear(p, 3.5) && !blocked(p) && self.dry(p) {
                    used.add(p);
                    n += 1;
                    put(s, wood[1], p, 0.0, snap(pick(n, 36) * 360.0, 45.0));
                }
            }
        }
        let hedge = s.ty(part("植え込み", Part::Hedge, [2100.0, 700.0, 900.0], None));
        for w in self.ways("barrier", &["hedge"]) {
            for (p, d) in steps(&w.line, 2.0) {
                if inner(p) && !within(p, self.water) {
                    put(s, hedge, p, 0.0, snap(d.to_angle().to_degrees(), 5.0));
                }
            }
        }
    }

    /// 建物の外壁、躯体、窓の明かり
    fn buildings(&self, s: &mut Yard, night: &mut Night) {
        let top = s.ty(plain("屋上", Role::Roof, Material::Concrete, 14, [150, 150, 146], METAL));
        let mut total = frame::Count::default();
        // 低層部と高層部に分かれた建物は、同じ組にする
        let mut sets: std::collections::BTreeMap<String, Vec<&Plan>> = Default::default();
        for (i, p) in self.plans.iter().enumerate() {
            let key = TOWERS.iter().find(|t| p.name.starts_with(t.0)).map_or_else(|| format!("{i:05}"), |t| t.0.into());
            sets.entry(key).or_default().push(p);
        }
        for (seed, of) in sets.into_values().enumerate() {
            let main = of.iter().copied().max_by(|a, b| span(a).1.total_cmp(&span(b).1)).expect("1棟以上ある");
            let (low, high) = of.iter().map(|p| span(p)).fold((f64::MAX, f64::MIN), |(l, h), s| (l.min(s.0), h.max(s.1)));
            let style = fit(main.skin.style, main.storeys, high - low);
            let foot = if matches!(main.body, Body3::Raised(..)) { low + 0.5 } else { low };
            let size = of.iter().map(|p| area(&p.outline)).fold(0.0, f64::max);
            let levels = shell::levels(&style, foot, high);
            let framed = size > FRAMED && !levels.is_empty() && !main.name.contains("こども本の森");
            for p in &of {
                self.shell(s, p, &Style { ground: style.ground, floor: style.floor, ..p.skin.style }, top, framed.then_some(&levels[..]));
                // 歩道に面した1階の上に、店先の光の帯を付ける
                let front = foot + style.ground.min(5.0) - 0.75;
                if span(p).0 < foot + 1.0 && high - foot > 6.0 && pick(seed, 94) < 0.6 {
                    night.band(if pick(seed, 95) < 0.6 { Glow::Warm } else { Glow::White }, &p.outline, (front, front + 0.16), 0.75, |q, out| matches!(self.land.roads.of(q + out * 2.5), Some(Use::Walk)));
                }
            }
            let tops: Vec<Prism> = of.iter().flat_map(|p| prisms(p)).collect();
            if high - foot > 60.0 {
                if let Some(q) = tops.iter().filter(|q| q.z.1 / 1000.0 > high - 18.0).max_by(|a, b| region::size(&a.ring).total_cmp(&region::size(&b.ring))) {
                    night.beacons(&region::points(&q.ring).into_iter().map(|p| p / 1000.0).collect::<Vec<_>>(), q.z.1 / 1000.0 - shell::PARAPET.1);
                }
            }
            if !framed {
                continue;
            }
            let mut floors = vec![self.land.z(center(&main.outline)).max(foot) + 0.12];
            floors.extend(&levels);
            let uses = program::usual(&main.name, size, floors.len(), seed);
            let body = frame::Body { prisms: tops, angle: shell::axis(&main.outline), floors: floors.iter().map(|z| (z * 1000.0).round()).collect(), voids: vec![], seed, uses, zones: vec![] };
            let n = frame::build(s, &body).0;
            total.columns += n.columns;
            total.beams += n.beams;
            total.slabs += n.slabs;
            total.walls += n.walls;
            total.stairs += n.stairs;
            lamps(night, &body, seed);
        }
        if let Some(p) = self.plans.iter().find(|p| p.name.contains("こども本の森")) {
            // 外へ張り出す、薄い屋根
            let mut eaves = Soup::default();
            super::deck::slab(&mut eaves, &region::grow(&[Region { outline: mm(&p.outline), holes: vec![] }], 1500.0), span(p).1 + 0.05, 0.4);
            let id = s.ty(plain("こども本の森の屋根", Role::Roof, Material::Concrete, 2, [184, 183, 178], METAL));
            s.lump(id, &eaves, 0.0);
            // 川沿いのテラスにある、青いりんごの彫刻
            let (at, z) = (APPLE, self.land.z(APPLE));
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
        println!("躯体  柱 {}  大梁 {}  床 {}  コアの壁 {}  階段 {}", total.columns, total.beams, total.slabs, total.walls, total.stairs);
    }

    /// 1棟の外壁と屋上
    fn shell(&self, s: &mut Yard, p: &Plan, style: &Style, top: Id, open: Option<&[f64]>) {
        let angle = shell::axis(&p.outline);
        let shell = match &p.body {
            Body3::Faces(f) => shell::from_faces(f, style, span(p).0, open),
            Body3::Raised(holes, z) => shell::from_outline(&p.outline, holes, style, *z, open),
            Body3::Brick(_) => return,
        };
        let id = s.ty(coat(&p.skin));
        s.lump(id, &shell.wall, angle);
        s.lump(top, &shell.top, angle);
    }

    /// 中央公会堂、日銀旧館、図書館
    fn classics(&self, s: &mut Yard, night: &mut Night) {
        use Material::{Concrete as RC, Panel as PN, Steel as ST};
        let z = |r: &[DVec2]| r.iter().map(|p| self.land.z(*p)).sum::<f64>() / r.len() as f64;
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
        let blocked = self.blocked();
        let land = self.land;
        let trees: Vec<DVec2> = self.map.trees.iter().copied().filter(|p| !within(*p, self.water) && !within(*p, &self.high.list)).collect();
        let mut list = street::furnish(land, &trees, Mood { yards: false, cars: false, crowd: 1.6 }, &blocked);
        // 橋には、専用の灯具があるので、木と街灯を置かない
        list.retain(|t| { let p = t.at.truncate(); matches!(t.of, Thing::Person | Thing::Car) || !self.aloft(p) && !within(p, &self.high.list) });
        // 御堂筋のいちょう並木は、ほかの街路樹と分ける
        let line: Vec<&Way> = self.ways("name", &["御堂筋"]).filter(|w| !w.tag("highway").is_empty()).collect();
        let near = |p: DVec2| line.iter().any(|w| w.line.windows(2).any(|q| { let d = q[1] - q[0]; p.distance(q[0] + d * ((p - q[0]).dot(d) / d.length_squared().max(1e-9)).clamp(0.0, 1.0)) < 30.0 }));
        let ginkgo = [("いちょう 高さ13m", 6200.0, 13_000.0), ("いちょう 高さ15m", 7000.0, 15_000.0)].map(|(n, w, h)| s.ty(part(n, Part::Tree, [w, w, h], Some([150, 152, 58]))));
        let (rows, mut list): (Vec<Spot>, Vec<Spot>) = list.into_iter().partition(|t| t.of == Thing::Tree && near(t.at.truncate()));
        for (i, t) in rows.iter().enumerate() {
            s.b.object(ginkgo[(pick(i, 44) * 2.0) as usize], (t.at * 1000.0).round(), snap(t.angle, 45.0));
        }
        list.extend(self.net.cars(land));
        list.extend(self.high.cars(inner));
        // 公園と川沿いの歩道の人と、低い庭園灯
        let paths = || self.ways("highway", &["footway", "pedestrian", "path"]).filter(|w| w.tag("tunnel").is_empty() && w.tag("footway").is_empty() && w.num("layer").unwrap_or(0.0) == 0.0);
        let post = s.ty(part("庭園灯", Part::Bollard, [160.0, 160.0, 900.0], None));
        let (mut crowd, mut used) = (Spread::new(), Spread::new());
        for (k, w) in paths().enumerate() {
            for (i, (p, d)) in steps(&w.line, 2.0).into_iter().enumerate() {
                let n = i + k * 1000 + 100_000;
                let q = p + d.perp() * (pick(n, 72) - 0.5) * 3.0;
                if pick(n, 71) < 0.09 && !blocked(q) && !matches!(land.roads.of(q), Some(Use::Carriage | Use::Crossing)) && self.dry(q) && crowd.clear(q, 1.6) {
                    crowd.add(q);
                    list.push(Spot { of: Thing::Person, at: q.extend(land.roads.z(q).unwrap_or(land.z(q))), angle: heading(DVec2::from_angle(pick(n, 74) * TAU)) });
                }
            }
            for (p, d) in steps(&w.line, 10.0) {
                let q = p + d.perp() * 1.9;
                if used.clear(q, 9.0) && !blocked(q) && land.roads.of(q).is_none() && self.dry(q) {
                    used.add(q);
                    s.b.object(post, (q.extend(land.z(q)) * 1000.0).round(), 0.0);
                }
            }
        }
        night.cars(&list);
        s.things(&list);
        let (cars, walks) = self.net.lights(land, &blocked);
        for (list, p) in [(cars, Part::TrafficSignal), (walks, Part::WalkSignal)] {
            let id = s.ty(part(p.info().name, p, p.info().size, None));
            for (q, a) in list {
                s.b.object(id, (q.extend(land.roads.z(q).unwrap_or(land.z(q))) * 1000.0).round(), snap(a, 5.0));
            }
        }
    }

    /// 範囲の外の街。高い建物だけに窓を付け、ほかは外形だけにする。
    fn distance(&self, s: &mut Yard, all: &[gml::Building], lots: &[Rings]) {
        use Material::Concrete as RC;
        let z = |p: DVec2| self.land.dem.z(p);
        const TINTS: [[u8; 3]; 5] = [[186, 182, 174], [168, 156, 140], [204, 202, 196], [150, 154, 158], [140, 130, 120]];
        let mut sets: Vec<(Soup, Soup)> = TINTS.iter().map(|_| Default::default()).collect();
        for (i, b) in all.iter().enumerate() {
            let c = center(&footprint(b));
            if inner(c) || c.length() > FAR {
                continue;
            }
            let (low, high) = b.faces.iter().flat_map(|f| &f.rings[0]).fold((f64::MAX, f64::MIN), |(l, h), q| (l.min(q.z), h.max(q.z)));
            if let Some((_, k)) = SKYLINE.iter().find(|t| inside(dvec2(t.0.0, t.0.1), &footprint(b))) {
                let shell = shell::from_faces(&b.faces, &fit(k.style, b.storeys, high - low), low, None);
                let id = s.ty(coat(k));
                s.lump(id, &shell.wall, 0.0);
                let id = s.ty(plain("遠景 屋上", Role::Roof, RC, 14, [148, 148, 144], METAL));
                s.lump(id, &shell.top, 0.0);
                continue;
            }
            let own = &mut sets[(pick(i, 81) * TINTS.len() as f64) as usize];
            if high - low > 40.0 {
                let shell = shell::from_faces(&b.faces, &fit(Style { floor: 4.0, band: 2.9, ..RIBBON }, b.storeys, high - low), low, None);
                own.0.append(shell.wall);
                own.1.append(shell.top);
            } else {
                for f in &b.faces {
                    let n = normal(&f.rings[0]).normalize_or_zero();
                    if n.z > -0.9 && f.side != gml::Side::Ground {
                        if n.z > 0.05 { &mut own.1 } else { &mut own.0 }.face(&f.rings, BASE);
                    }
                }
            }
        }
        let top = s.ty(plain("遠景 屋上", Role::Roof, RC, 14, [148, 148, 144], METAL));
        for (c, (wall, roof)) in TINTS.iter().zip(&sets) {
            let id = s.ty(plain(&format!("遠景 外壁 {:02x}{:02x}{:02x}", c[0], c[1], c[2]), Role::Wall, RC, 14, *c, METAL));
            for t in wall.tiles(220.0) {
                s.lump(id, &t, 0.0);
            }
            for t in roof.tiles(220.0) {
                s.lump(top, &t, 0.0);
            }
        }
        // 川を除いた地面と、道路
        let (mut ground, mut road) = (Soup::default(), Soup::default());
        const S: f64 = 30.0;
        let box_of = |lo: DVec2, hi: DVec2| Region { outline: mm(&[lo, dvec2(hi.x, lo.y), hi, dvec2(lo.x, hi.y)]), holes: vec![] };
        let mut cut = self.water.to_vec();
        cut.push(box_of(LO, HI));
        let n = (FAR / S).ceil() as i32;
        for x in -n..n {
            for y in -n..n {
                let o = dvec2(x as f64, y as f64) * S;
                if (o + S / 2.0).length() > FAR + 30.0 {
                    continue;
                }
                for r in region::minus(&[box_of(o, o + S)], &cut) {
                    ground.face(&rings(&r).iter().map(|r| r.iter().map(|p| p.extend(z(*p) - 0.25)).collect()).collect::<Vec<_>>(), BASE);
                }
            }
        }
        for r in lots {
            let c = center(&r[0].iter().map(|p| p.truncate()).collect::<Vec<_>>());
            if !inner(c) && c.length() < FAR {
                // 川の上の道路は、橋として少し持ち上げる
                let up = if within(c, self.water) { 1.2 } else { -0.05 };
                let mut ring: Vec<Vec<DVec3>> = r.iter().map(|r| r.iter().map(|p| p.truncate().extend(z(p.truncate()) + up)).collect()).collect();
                // 上を向く順にそろえる
                if normal(&ring[0]).z < 0.0 {
                    ring.iter_mut().for_each(|r| r.reverse());
                }
                road.face(&ring, BASE);
            }
        }
        for (t, m) in [(plain("遠景 地面", Role::Site, RC, 14, [146, 143, 136], METAL), &ground), (plain("遠景 道路", Role::Site, RC, 33, [84, 85, 88], METAL), &road)] {
            let id = s.ty(t);
            for t in m.tiles(440.0) {
                s.lump(id, &t, 0.0);
            }
        }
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
        for (i, p) in super::deck::posts(&region::grow(plate, -1600.0), b.angle, 4.2, |p| !within(p, &deep)).into_iter().enumerate() {
            // 最上階では、屋根の下に収める。天井が低すぎる所には置かない。
            let roof = tops.iter().filter(|t| inside(p, &t.0)).map(|t| t.1).fold(f64::MIN, f64::max);
            let z = z.min(roof - 0.9);
            if z < floor + 1.9 {
                continue;
            }
            // 部屋ごとに、まとめてつける
            let room = (dvec2(p.dot(a), p.dot(a.perp())) / 14.0).floor();
            let m = seed * 977 + k * 61 + (room.x + 40.0) as usize * 13 + (room.y + 40.0) as usize * 7;
            if pick(m, 401) < if k == 0 { 0.9 } else { 0.62 } && pick(i, 402) < 0.95 {
                night.strip(if pick(seed, 403) < 0.25 { Glow::Warm } else { Glow::White }, (p - a * 1.3).extend(z), (p + a * 1.3).extend(z), 0.3);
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
        assert!(look("大阪市役所", 0) != look("日本銀行(大阪支店)", 0));
        assert!(low("淀屋橋ゲートタワー 低層部").is_some() && low("淀屋橋ゲートタワー").is_none());
        assert!(KNOWN.iter().map(|k| k.1).chain(LOW.iter().map(|l| l.1)).chain(SKYLINE.iter().map(|k| k.1)).chain(COMMON).all(|k| (1..=FINISHES.len()).contains(&(k.finish as usize))));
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
        let prisms = vec![Prism { ring: ring(0.0), z: top(10.5), over: false }, Prism { ring: ring(30.0), z: top(12.0), over: false }];
        let body = frame::Body { prisms, angle: 0.0, floors: vec![0.0, 4000.0, 8000.0], voids: vec![], seed: 1, uses: vec![], zones: vec![] };
        let mut night = Night::default();
        lamps(&mut night, &body, 1);
        let all: Vec<DVec3> = night.lit.iter().flat_map(|(_, m)| m.pos.iter().copied()).collect();
        assert!(!all.is_empty() && all.iter().all(|p| p.z < if p.x < 28.0 { 10.5 } else { 12.0 } - 0.3));
        // 天井の低い部分の3階には置かない
        assert!(all.iter().any(|p| p.x > 32.0 && p.z > 8.5) && !all.iter().any(|p| p.x < 28.0 && p.z > 8.5));
    }
}
