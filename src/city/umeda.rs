//! 大阪・梅田の大阪駅の周辺。範囲、建物ごとの外観、大屋根、観覧車、視点を決める。
//!
//! 建物の外形は PLATEAU による。PLATEAU の測量より新しい建物と、道路の車線、線路、デッキは OpenStreetMap から作る。
//! 窓割り、外壁の色、看板、車、人は、実測ではなく、見た目が近くなるように選んだもの。

use super::deck::{self, rings, within};
use super::frame::{self, Prism, Void};
use super::gml::{self, Rings, Use};
use super::land::{self, Cells, Dem, Land, bounds, inside};
use super::night::{Glow, Night};
use super::osm::Way;
use super::roads::{Net, steps, widen};
use super::shell::{self, FINS, GLAZED, GRID, RIBBON, Style};
use super::site::{Body3, Plan, SLAB, Skin, TILE, Yard, center, fit, mm, part, plain, skin, snap};
use super::soup::Soup;
use super::street::{self, Mood, Spot, Spread, Thing, heading, pick};
use super::interior::Fitter;
use super::program::{self, Program};
use super::{Frame, osm, tower};
use crate::build::Template;
use crate::doc::*;
use crate::geometry::{BASE, GLASS, LAMP, PAPER, SCREEN, WHITE, WINDOW};
use crate::parts::Part;
use crate::region::{self, Region, Ring};
use anyhow::{Context, Result, ensure};
use glam::{DVec2, DVec3, dvec2};
use rayon::prelude::*;
use std::f64::consts::TAU;
use std::path::Path;

/// 原点。大阪駅の北、ヨドバシ梅田の南の辺り。
const HERE: Frame = Frame { lat: 34.7030, lon: 135.4965 };
const SOURCE: &str = "3D都市モデル（Project PLATEAU）大阪市（2025年度）、地理院タイル（標高タイル）、© OpenStreetMap contributors（ODbL）を加工して作成。窓割り、外壁の色、看板などは推定";
/// 細かく作る範囲（m）
const LO: DVec2 = DVec2::new(-410.0, -410.0);
const HI: DVec2 = DVec2::new(410.0, 410.0);
/// 遠景として、外形だけを置く距離（m）
const FAR: f64 = 900.0;

/// 床の高さ（m）。歩行者デッキ、その上の階のデッキ、線路の高架、ホーム。
const DECK: f64 = 6.6;
const UPPER: f64 = 12.2;
const RAIL: f64 = 7.6;
const PLATFORM: f64 = 8.9;

const METAL: [f64; 2] = [0.0; 2];

/// 名前の分かる建物の外観。名前の一部が合うものを、上から順に探す。
const KNOWN: &[(&str, Skin)] = &[
    ("グラングリーン", skin(6, [150, 160, 166], METAL, Style { floor: 4.3, bay: 3.2, pier: 0.25, band: 0.7, deep: 0.35, lift: 0.2, ..GLAZED })),
    ("南館 ゲート", skin(6, [142, 150, 156], METAL, Style { floor: 4.4, bay: 3.2, pier: 0.3, band: 0.7, deep: 0.45, lift: 0.18, ..GLAZED })),
    ("南館 サウス", skin(31, [170, 158, 144], SLAB, Style { floor: 4.2, bay: 3.6, pier: 0.9, band: 1.2, ..GRID })),
    ("ヨドバシ梅田タワー", skin(31, [186, 180, 170], SLAB, Style { floor: 3.4, bay: 3.4, pier: 0.8, band: 1.1, deep: 0.3, lift: 0.22, ..GRID })),
    ("ノースゲート", skin(6, [184, 190, 194], METAL, Style { floor: 4.3, bay: 3.2, pier: 0.3, band: 1.1, deep: 0.4, lift: 0.25, ..GLAZED })),
    ("サウスゲート", skin(31, [204, 200, 192], SLAB, Style { floor: 3.9, bay: 3.6, pier: 1.1, band: 1.6, ..GRID })),
    ("ツインタワーズ・ノース", skin(31, [200, 192, 178], SLAB, Style { floor: 4.3, bay: 3.2, pier: 0.7, band: 1.0, deep: 0.5, lift: 0.15, ..FINS })),
    ("ツインタワーズ・サウス", skin(6, [206, 210, 212], METAL, Style { floor: 4.4, bay: 3.0, pier: 0.35, band: 0.7, deep: 0.6, lift: 0.15, ..GLAZED })),
    ("阪急グランドビル", skin(31, [190, 182, 170], SLAB, Style { bay: 3.0, pier: 1.0, band: 1.4, ..GRID })),
    ("HEP FIVE", skin(22, [206, 202, 194], METAL, Style { floor: 4.6, ground: 6.0, band: 3.7, lift: 0.22, ..RIBBON })),
    ("HEP NAVIO", skin(22, [150, 151, 154], METAL, Style { floor: 4.6, ground: 6.0, band: 3.5, lift: 0.25, ..RIBBON })),
    ("大阪富国生命", skin(6, [158, 172, 182], METAL, Style { bay: 1.8, pier: 0.1, band: 0.3, ..GLAZED })),
    ("大阪駅前第", skin(8, [120, 110, 100], TILE, Style { bay: 3.0, pier: 0.9, band: 1.7, ..GRID })),
    ("ヒルトン", skin(31, [226, 226, 222], SLAB, Style { floor: 3.4, ground: 6.0, band: 1.9, lift: 0.35, ..RIBBON })),
    ("ハービス", skin(31, [196, 174, 154], SLAB, Style { bay: 3.2, pier: 1.1, band: 1.5, ..GRID })),
    ("イノゲート", skin(6, [206, 210, 212], METAL, Style { floor: 4.4, bay: 3.2, pier: 0.2, band: 1.2, deep: 0.3, lift: 0.35, ..GLAZED })),
    ("JPタワー", skin(6, [180, 188, 194], METAL, Style { floor: 4.4, bay: 3.2, pier: 0.35, band: 0.8, deep: 0.5, lift: 0.2, ..GLAZED })),
    ("大阪第一生命", skin(6, [162, 172, 178], METAL, GLAZED)),
    ("DTタワー", skin(6, [168, 178, 186], METAL, Style { floor: 4.2, bay: 1.7, pier: 0.16, band: 0.6, deep: 0.45, lift: 0.12, ..GLAZED })),
    ("OIT", skin(6, [186, 196, 202], METAL, GLAZED)),
    ("ヤンマー", skin(6, [150, 164, 160], METAL, GLAZED)),
    ("EST", skin(22, [176, 170, 162], METAL, RIBBON)),
    ("大阪梅田", skin(31, [176, 164, 146], SLAB, Style { floor: 5.0, ground: 6.0, bay: 5.0, pier: 1.2, band: 1.8, ..GRID })),
    ("ヨドバシ", skin(1, [170, 173, 175], METAL, Style { floor: 5.0, ground: 7.0, bay: 1.5, pier: 0.9, band: 3.4, deep: 0.35, lift: 0.12, ..GRID })),
    // グランフロント大阪。白い縦の材と、薄い緑のガラス
    ("北館", skin(6, [208, 212, 210], METAL, Style { floor: 4.3, bay: 1.8, pier: 0.18, band: 0.9, deep: 0.45, lift: 0.12, ..GLAZED })),
    ("南館", skin(6, [208, 212, 210], METAL, Style { floor: 4.3, bay: 1.8, pier: 0.18, band: 0.9, deep: 0.45, lift: 0.12, ..GLAZED })),
];

/// 低層部の外観が高層部と違う建物：名前、低層部の上端（m）、外観。上端がこの高さより低い壁に使う。
const LOW: &[(&str, f64, Skin)] = &[
    // ベージュの外壁に、横に長い窓
    // 窓の少ない、灰白色のパネル
    ("サウスゲート", 74.0, skin(1, [198, 197, 192], METAL, Style { floor: 4.6, ground: 8.0, bay: 7.2, pier: 5.0, band: 2.7, deep: 0.25, lift: 0.18, ..GRID })),
    ("ツインタワーズ・ノース", 64.0, skin(31, [214, 202, 188], SLAB, Style { floor: 5.0, ground: 7.0, bay: 4.6, pier: 2.4, band: 2.7, deep: 0.3, lift: 0.4, ..GRID })),
    ("ノースゲート", 66.0, skin(31, [194, 172, 146], SLAB, Style { floor: 5.0, ground: 7.0, band: 3.1, lift: 0.3, ..RIBBON })),
    // 縦のルーバー
    ("南館", 58.0, skin(1, [186, 178, 166], METAL, Style { floor: 5.0, ground: 6.5, bay: 1.3, pier: 0.4, band: 1.6, deep: 0.55, lift: 0.12, ..GRID })),
    ("北館", 58.0, skin(1, [186, 178, 166], METAL, Style { floor: 5.0, ground: 6.5, bay: 1.3, pier: 0.4, band: 1.6, deep: 0.55, lift: 0.12, ..GRID })),
    // 白い縦の板を、階ごとに互い違いに並べる
    ("ツインタワーズ・サウス", 52.0, skin(1, [226, 226, 222], METAL, Style { floor: 5.2, ground: 7.0, bay: 2.4, pier: 1.15, band: 0.5, deep: 0.7, lift: 0.1, stagger: true, ..GRID })),
];

/// 名前の分からない建物の外観。商業地なので、明るいタイルとガラスを混ぜる。
const COMMON: [Skin; 10] = [
    skin(31, [190, 186, 178], SLAB, GRID),
    skin(8, [178, 162, 142], TILE, GRID),
    skin(14, [210, 208, 202], METAL, RIBBON),
    skin(6, [166, 174, 180], METAL, GLAZED),
    skin(8, [140, 126, 114], TILE, RIBBON),
    skin(31, [164, 160, 156], SLAB, FINS),
    skin(8, [206, 196, 180], TILE, GRID),
    skin(8, [110, 104, 100], TILE, GRID),
    skin(14, [196, 190, 176], METAL, GRID),
    skin(22, [150, 154, 158], METAL, RIBBON),
];

/// PLATEAU の測量の後に建ったか、作り直す建物の中の1点。この点を含む PLATEAU の建物は使わない。
const GONE: &[(f64, f64)] = &[
    // JPタワー大阪、ツインタワーズ・サウス、グラングリーン大阪 南館、大阪マルビル（解体済み）
    (-210.0, -280.0), (-270.0, -300.0), (-240.0, -245.0), (-213.0, -257.0), (112.0, -215.0), (174.0, -191.0), (147.0, -189.0), (229.0, -245.0), (-400.0, -91.0), (-425.0, -64.0), (35.0, -346.0),
    // 大阪駅の大屋根と、うめきた公園の大屋根
    (-44.0, -70.0), (-316.0, 59.0), (-373.0, 68.0),
];

fn look(name: &str, i: usize) -> Skin {
    KNOWN.iter().find(|k| name.contains(k.0)).map_or(COMMON[(pick(i, 77) * COMMON.len() as f64) as usize], |k| k.1)
}

/// 高さの分からない建物の高さ
fn guess(b: &osm::Building) -> f64 {
    b.height.unwrap_or(match b.storeys {
        0 => 7.0,
        n => 1.5 + n as f64 * 3.7,
    })
}

fn area(r: &Ring) -> f64 {
    region::size(r) / 1e6
}

/// 元のデータから取り出した、地上より上の面
struct Above {
    /// 歩行者デッキ
    deck: Vec<Region>,
    upper: Vec<Region>,
    /// 線路の高架と、その上の線路。ホームを含む。
    rail: Vec<Region>,
    tracks: Vec<Vec<DVec2>>,
    platform: Vec<Region>,
    /// 道路の高架
    road: Vec<Region>,
}

fn high(w: &Way) -> f64 {
    w.num("layer").unwrap_or(0.0)
}

/// 地上のデッキに当たる歩道か
fn aloft(w: &Way) -> bool {
    matches!(w.tag("highway"), "footway" | "pedestrian" | "corridor") && high(w) >= 1.0 && matches!(w.tag("bridge"), "yes" | "covered")
}

impl Above {
    /// 地図の線から、デッキ、高架の線路とホーム、高架の道路の範囲を求める
    fn new(ways: &[Way], net: &Net) -> Above {
        let near = |p: &DVec2| p.x.abs() < 460.0 && p.y.abs() < 460.0;
        let floor = |low: f64, top: f64| {
            let of = |w: &&Way| (low..top).contains(&high(w)) && w.line.iter().any(near);
            let mut list: Vec<Ring> = ways.iter().filter(of).filter(|w| w.tag("man_made") == "bridge").filter_map(|w| w.ring()).map(|r| mm(&r)).collect();
            list.extend(ways.iter().filter(of).filter(|w| aloft(w)).flat_map(|w| widen(&w.line, w.num("width").unwrap_or(4.0) / 2.0)));
            region::union(&list)
        };
        let up = |w: &&Way| w.tag("railway") == "rail" && w.tag("tunnel").is_empty() && (high(w) >= 1.0 || !w.tag("bridge").is_empty()) && w.line.iter().any(near);
        let tracks: Vec<Vec<DVec2>> = ways.iter().filter(up).map(|w| w.line.clone()).collect();
        let stand: Vec<Ring> = ways.iter().filter(|w| w.tag("railway") == "platform" && high(w) >= 1.0).filter_map(|w| w.ring()).map(|r| mm(&r)).collect();
        let mut rail: Vec<Ring> = tracks.iter().flat_map(|l| widen(l, 3.1)).collect();
        rail.extend(stand.iter().cloned());
        let road: Vec<Ring> = net.roads.iter().filter(|r| r.layer > 0).flat_map(|r| widen(&r.line, r.half + 0.8)).collect();
        Above { deck: floor(1.0, 2.0), upper: floor(2.0, 9.0), rail: region::union(&rail), tracks, platform: region::union(&stand), road: region::union(&road) }
    }
}

/// 2つの出典の建物をまとめる
fn plans(city: &[gml::Building], map: &osm::Map, above: &Above, land: &Land) -> Vec<Plan> {
    let within = |c: DVec2| c.cmpgt(LO).all() && c.cmplt(HI).all();
    let mut out: Vec<Plan> = vec![];
    let mut cells = Cells::new(40.0);
    let floors: Vec<Region> = [&above.deck, &above.upper, &above.rail].into_iter().flatten().cloned().collect();
    let roofs: Vec<Region> = region::union(&map.ways.iter().filter(|w| w.tag("building") == "roof").filter_map(|w| w.ring()).map(|r| mm(&r)).collect::<Vec<_>>());
    let share = |r: &Ring, list: &[Region]| {
        let own = [Region { outline: r.clone(), holes: vec![] }];
        region::meet(&own, list).iter().map(Region::area).sum::<f64>() / region::size(r).max(1.0)
    };
    for (i, b) in city.iter().enumerate() {
        let outline = footprint(b);
        if !within(center(&outline)) || GONE.iter().any(|p| inside(dvec2(p.0, p.1), &outline)) {
            continue;
        }
        let top = b.faces.iter().flat_map(|f| &f.rings[0]).map(|p| p.z).fold(f64::MIN, f64::max);
        let ring = mm(&outline);
        // デッキ、ホームの上屋、柱だけの屋根が、箱として入っている。これらは別に作る。
        if (top < 20.0 && share(&ring, &floors) > 0.5 && area(&ring) < 9000.0) || (top < 9.0 && share(&ring, &roofs) > 0.5) || area(&ring) < 12.0 {
            continue;
        }
        let (lo, hi) = bounds(outline.iter().copied());
        cells.add(lo, hi, out.len());
        out.push(Plan { skin: look(&b.name, i), name: b.name.clone(), storeys: b.storeys, outline, body: Body3::Faces(b.faces.clone()) });
    }
    let known = out.len();
    for (i, b) in map.buildings.iter().enumerate() {
        if !within(center(&b.outline)) || crate::roof::area(&b.outline) < 25.0 || SPECIAL.iter().any(|n| b.name.contains(n)) {
            continue;
        }
        let ring = mm(&b.outline);
        let (lo, hi) = bounds(b.outline.iter().copied());
        let hits: Vec<(f64, usize)> = cells.near(lo, hi).into_iter().map(|k| (region::overlap(&ring, &mm(&out[k].outline)), k)).collect();
        if hits.iter().map(|h| h.0).sum::<f64>() > region::size(&ring) * 0.3 {
            for (a, k) in hits {
                // 同じ建物なら、名前だけを使う。棟に分かれている建物では、それぞれの棟に付ける。
                if k < known && !b.name.is_empty() && out[k].name.is_empty() && a > region::size(&mm(&out[k].outline)) * 0.5 {
                    out[k].skin = look(&b.name, k);
                    out[k].name = b.name.clone();
                }
            }
            continue;
        }
        if share(&ring, &floors) > 0.6 {
            continue;
        }
        let z = b.outline.iter().map(|p| land.z(*p)).fold(f64::MAX, f64::min);
        out.push(Plan { skin: look(&b.name, i + 5000), name: b.name.clone(), storeys: b.storeys, outline: b.outline.clone(), body: Body3::Raised(b.holes.clone(), (z - 0.5, z + guess(b))) });
    }
    out
}

/// 部分ごとの高さから、個別に作る建物
const SPECIAL: [&str; 5] = ["JPタワー大阪", "ツインタワーズ・サウス", "大阪駅", "南館 ゲートタワー", "南館 サウスタワー"];

/// 部分ごとに、範囲と高さの分かっている建物。at を含む輪郭を使う。
fn towers(ways: &[Way], land: &Land) -> Vec<Plan> {
    let find = |at: (f64, f64), levels: &str| ways.iter().filter(|w| !w.tag("building:part").is_empty() || !w.tag("building").is_empty()).filter(|w| w.tag("building:levels") == levels || w.tag("height") == levels).filter_map(|w| w.ring()).find(|r| inside(dvec2(at.0, at.1), r));
    let list = [
        ("JPタワー大阪 低層", (-215.0, -262.0), "2", 0.0, 11.0), ("JPタワー大阪 中層", (-215.0, -262.0), "44", 11.0, 44.0), ("JPタワー大阪", (-210.0, -258.0), "188", 44.0, 188.0),
        ("JPタワー大阪 北", (-229.0, -238.0), "136.5", 44.0, 136.5), ("JPタワー大阪 南", (-194.0, -272.0), "136.5", 44.0, 136.5),
        ("ツインタワーズ・サウス", (105.0, -215.0), "188.9", 0.0, 188.9), ("ツインタワーズ・サウス 東", (237.0, -250.0), "9", 0.0, 49.0), ("ツインタワーズ・サウス 北", (160.0, -185.0), "9", 0.0, 49.0),
        // 南北の道路の上に建つ部分。1階は道路になっている。
        ("ツインタワーズ・サウス 道路の上", (196.0, -206.0), "9", 7.0, 49.0),
        ("南館 ゲートタワー", (-385.0, -75.0), "39", 0.0, 175.0), ("南館 サウスタワー", (-425.0, -140.0), "39", 0.0, 175.0),
    ];
    let mut out: Vec<Plan> = list.into_iter()
        .filter_map(|(name, at, key, z0, z1)| {
            let outline = find(at, key)?;
            let z = land.z(center(&outline));
            Some(Plan { skin: look(name, 0), name: name.into(), storeys: 0, outline, body: Body3::Raised(vec![], (if z0 == 0.0 { z - 0.5 } else { z + z0 }, z + z1)) })
        })
        .collect();
    // 阪神百貨店の上の高層部は、低層部の輪郭より奥に下がっている。写真では、道路に面した側で 10m ほど。
    if let Some(p) = out.iter_mut().find(|p| p.name == "ツインタワーズ・サウス") {
        let whole = [Region { outline: mm(&p.outline), holes: vec![] }];
        let back = region::grow(&whole, -10_000.0).into_iter().max_by(|a, b| a.area().total_cmp(&b.area()));
        if let (Some(back), Body3::Raised(_, z)) = (back, &p.body) {
            let body = Body3::Raised(vec![], (z.0, z.0 + 49.5));
            let low = std::mem::replace(&mut p.outline, rings(&back).remove(0));
            let skin = p.skin;
            out.push(Plan { name: "ツインタワーズ・サウス 低層".into(), storeys: 0, outline: low, skin, body });
        }
    }
    out
}

/// 外壁の符号
fn coat(k: &Skin) -> Type {
    let name = format!("外壁 {} {:02x}{:02x}{:02x}", FINISHES[k.finish as usize - 1], k.tint[0], k.tint[1], k.tint[2]);
    plain(&name, Role::Wall, Material::Concrete, k.finish, k.tint, k.joint)
}

/// 日が沈むと光る面の符号
fn glow(name: &str, tint: [u8; 3]) -> Type {
    plain(&format!("照明 {name}"), Role::Object, Material::Panel, 41, tint, [0.0; 2])
}

/// 高層部の壁の上端に付ける、光の帯
fn crown(night: &mut Night, p: &Plan, high: f64) {
    match &p.body {
        Body3::Faces(f) => {
            for f in f.iter().filter(|f| width(f) > 3.0 && !WHEEL.covers(f)) {
                let r = &f.rings[0];
                let n = super::soup::normal(r).normalize_or_zero();
                let top = r.iter().map(|q| q.z).fold(f64::MIN, f64::max);
                if n.z.abs() < 0.05 && top > high - 16.0 && span_of(f) > 12.0 {
                    let at = r.iter().filter(|q| q.z > top - 0.3).map(|q| q.truncate()).collect::<Vec<_>>();
                    let u = n.truncate().perp();
                    let (lo, hi) = at.iter().fold((f64::MAX, f64::MIN), |(l, h), q| (l.min(q.dot(u)), h.max(q.dot(u))));
                    let foot = n.truncate() * at[0].dot(n.truncate());
                    if hi - lo > 2.0 {
                        night.of(Glow::Warm).block(foot.extend(top - 1.2), u, DVec3::new(lo + 0.2, -0.75, 0.0), DVec3::new(hi - 0.2, -0.62, 0.45), BASE);
                    }
                }
            }
        }
        Body3::Raised(_, z) if z.1 > high - 16.0 => night.band(Glow::Warm, &p.outline, (z.1 - 1.2, z.1 - 0.75), 0.7, |_, _| true),
        _ => {}
    }
}

/// 壁の面の、幅と高さ
fn width(f: &gml::Face) -> f64 {
    let (lo, hi) = bounds(f.rings[0].iter().map(|p| p.truncate()));
    lo.distance(hi)
}

fn span_of(f: &gml::Face) -> f64 {
    let (lo, hi) = f.rings[0].iter().fold((f64::MAX, f64::MIN), |(l, h), q| (l.min(q.z), h.max(q.z)));
    hi - lo
}

/// 建物の足元と上端の高さ
fn span(p: &Plan) -> (f64, f64) {
    match &p.body {
        Body3::Faces(f) => f.iter().filter(|f| !WHEEL.covers(f)).flat_map(|f| &f.rings[0]).fold((f64::MAX, f64::MIN), |(l, h), q| (l.min(q.z), h.max(q.z))),
        Body3::Raised(_, z) => *z,
        Body3::Brick(z) => (*z, *z),
    }
}

/// 建物を、屋根の面ごとの柱状の立体に分ける（mm）
fn prisms(p: &Plan) -> Vec<Prism> {
    match &p.body {
        Body3::Faces(list) => {
            let low = span(p).0;
            let up = |f: &&gml::Face| super::soup::normal(&f.rings[0]).normalize_or_zero().z > 0.05 && !WHEEL.covers(f);
            list.iter().filter(up).map(|f| {
                let z = f.rings[0].iter().map(|q| q.z).fold(f64::MAX, f64::min);
                // PLATEAU の屋根にはパラペットがないので、躯体の側で下げる分を足しておく
                Prism { ring: mm(&f.rings[0].iter().map(|q| q.truncate()).collect::<Vec<_>>()), z: (low * 1000.0, (z + shell::PARAPET.1) * 1000.0), over: false }
            }).collect()
        }
        Body3::Raised(_, z) => vec![Prism { ring: mm(&p.outline), z: (z.0 * 1000.0, z.1 * 1000.0), over: p.name.ends_with("道路の上") }],
        Body3::Brick(_) => vec![],
    }
}

/// 低層部と高層部などが別の輪郭になっている建物。同じ組にまとめて、階の高さと柱の位置をそろえる。
const TEAMS: [&str; 7] = ["JPタワー大阪", "ツインタワーズ・サウス", "大阪駅", "南館 ゲートタワー", "南館 サウスタワー", "大阪梅田ツインタワーズ・ノース", "ヨドバシ梅田タワー"];

/// 吹き抜け：名前、中心、大きさ（m）、下端の階と、抜ける最後の階（1階は 0）。
/// 階の範囲と、旧大阪中央郵便局の大きさは資料による。ナレッジプラザは、3D都市モデルにある低い屋根の範囲と柱の列に合わせた。
/// ほかの位置と大きさは推定。最後は、上がガラスの屋根かどうか。
const VOIDS: &[(&str, [f64; 2], [f64; 2], (usize, usize), bool)] = &[
    ("ナレッジプラザ", [-184.79, 320.98], [24.13, 33.2], (0, 7), true),
    ("祝祭広場", [225.0, -75.0], [26.0, 24.0], (8, 11), false),
    ("HEP FIVE の吹き抜け", [318.0, 98.0], [14.0, 16.0], (0, 5), false),
    ("KITTE 大阪のアトリウム", [-228.0, -262.0], [24.0, 28.0], (0, 3), false),
];

fn footprint(b: &gml::Building) -> Vec<DVec2> {
    let r = if b.outline.len() >= 3 { &b.outline } else { &b.faces[0].rings[0] };
    r.iter().map(|p| p.truncate()).collect()
}

/// 太さのある線材。a から b へ、幅 w、高さ h。
fn bar(out: &mut Soup, a: DVec3, b: DVec3, w: f64, h: f64) {
    let d = b - a;
    let side = if d.truncate().length() > 1e-6 { DVec3::Z.cross(d).normalize() } else { DVec3::X };
    let up = d.cross(side).normalize_or_zero();
    // 押し出す向きを下にして、作られない裏の面を上に回す
    out.slab(a - side * w / 2.0 + up * h / 2.0, d, side * w, -up * h, BASE);
}

/// 大阪駅の大屋根。南西の角を原点とし、線路に沿う向きを u、北へ向かう向きを v とする（m）。
struct Hall {
    o: DVec2,
    u: DVec2,
    v: DVec2,
    size: DVec2,
}

const HALL: ([f64; 2], [f64; 2], [f64; 2]) = ([-105.9, -156.6], [50.0, -60.8], [-158.5, -71.7]);
/// 屋根の高さ。南が低く、北が高い。
const HALL_Z: (f64, f64) = (33.0, 48.5);

impl Hall {
    fn new() -> Hall {
        let (o, a, b) = (DVec2::from(HALL.0), DVec2::from(HALL.1), DVec2::from(HALL.2));
        Hall { o, u: (a - o).normalize(), v: (b - o).normalize(), size: dvec2(a.distance(o), b.distance(o)) }
    }
    fn at(&self, u: f64, v: f64) -> DVec2 {
        self.o + self.u * u + self.v * v
    }
    fn top(&self, v: f64) -> f64 {
        HALL_Z.0 + (HALL_Z.1 - HALL_Z.0) * v / self.size.y
    }
    fn ring(&self) -> Vec<DVec2> {
        vec![self.at(0.0, 0.0), self.at(self.size.x, 0.0), self.at(self.size.x, self.size.y), self.at(0.0, self.size.y)]
    }

    /// 屋根の金属の面、ガラスの面、鉄骨
    fn roof(&self) -> (Soup, Soup, Soup) {
        let (mut metal, mut glass, mut steel) = (Soup::default(), Soup::default(), Soup::default());
        const BAYS: usize = 16;
        let step = self.size.x / BAYS as f64;
        let p = |u: f64, v: f64, dz: f64| self.at(u, v).extend(self.top(v) + dz);
        let sheet = |out: &mut Soup, u0: f64, u1: f64, mat: u8| {
            let (v0, v1) = (-3.0, self.size.y);
            let (a, b, c, d) = (p(u0, v0, 0.0), p(u1, v0, 0.0), p(u1, v1, 0.0), p(u0, v1, 0.0));
            let low = DVec3::Z * 0.35;
            out.face(&[vec![a, b, c, d]], mat);
            out.face(&[vec![d - low, c - low, b - low, a - low]], mat);
            out.face(&[vec![a - low, b - low, b, a]], mat);
        };
        for i in 0..BAYS {
            let u = i as f64 * step;
            sheet(&mut metal, u, u + step * 0.36, BASE);
            sheet(&mut glass, u + step * 0.36, u + step * 0.64, GLASS);
            sheet(&mut metal, u + step * 0.64, u + step, BASE);
        }
        // 線路をまたぐトラス。中ほどほど、せいが高い。
        for i in 0..=BAYS {
            let u = (i as f64 * step).clamp(0.3, self.size.x - 0.3);
            const N: usize = 14;
            let v = |k: usize| self.size.y * k as f64 / N as f64;
            let low = |k: usize| p(u, v(k), -1.6 - 4.2 * (k as f64 / N as f64 * std::f64::consts::PI).sin());
            for k in 0..N {
                let (a, b) = (p(u, v(k), -0.6), p(u, v(k + 1), -0.6));
                bar(&mut steel, a, b, 0.5, 0.5);
                bar(&mut steel, low(k), low(k + 1), 0.45, 0.45);
                if k % 2 == 0 { bar(&mut steel, low(k), b, 0.22, 0.22) } else { bar(&mut steel, a, low(k + 1), 0.22, 0.22) }
                bar(&mut steel, low(k), a, 0.2, 0.2);
            }
            // 南側の柱は1つおきに立ち、上で2本に分かれる
            if i % 2 == 0 {
                let q = p(u, 1.0, -9.0);
                steel.column(self.at(u, 1.0).extend(0.5), 0.6, q.z - 0.5, BASE);
                for s in [-1.0, 1.0] {
                    bar(&mut steel, q, p((u + s * step * 0.9).clamp(0.3, self.size.x - 0.3), 2.0, -1.0), 0.45, 0.45);
                }
            }
        }
        // つなぎの梁
        for k in 0..=7 {
            let v = (self.size.y * k as f64 / 7.0).clamp(0.3, self.size.y - 0.3);
            bar(&mut steel, p(0.0, v, -0.7), p(self.size.x, v, -0.7), 0.35, 0.5);
        }
        (metal, glass, steel)
    }

    /// 線路をまたぐ2つの床：3階の連絡橋と、5階の広場。範囲と高さ。
    fn floors(&self) -> [(Vec<Region>, f64); 2] {
        let plate = |u0: f64, u1: f64, v0: f64| vec![Region { outline: mm(&[self.at(u0, v0), self.at(u1, v0), self.at(u1, self.size.y + 1.0), self.at(u0, self.size.y + 1.0)]), holes: vec![] }];
        let mid = self.size.x * 0.52;
        [(plate(mid - 13.0, mid + 13.0, -16.0), 14.6), (plate(mid - 19.0, mid + 19.0, 6.0), 23.0)]
    }
}

/// HEP FIVE の観覧車。中心、輪の向き、半径は、PLATEAU の屋根の点から求めた。
struct Wheel {
    c: DVec3,
    d: DVec2,
    r: f64,
}

const WHEEL: Wheel = Wheel { c: DVec3::new(330.6, 109.7, 60.0), d: DVec2::new(0.99774, 0.06717), r: 33.0 };

impl Wheel {
    /// 赤い骨組みとゴンドラ、白い支柱
    fn build(&self, foot: f64) -> (Soup, Soup) {
        let (mut red, mut white) = (Soup::default(), Soup::default());
        let n = self.d.perp();
        const N: usize = 52;
        let at = |i: usize, r: f64, s: f64| {
            let a = i as f64 / N as f64 * TAU;
            self.c + (self.d * a.cos() * r + n * s).extend(a.sin() * r)
        };
        for s in [-1.5, 1.5] {
            for i in 0..N {
                bar(&mut red, at(i, self.r, s), at(i + 1, self.r, s), 0.35, 0.35);
                bar(&mut red, at(i, self.r - 3.0, s), at(i + 1, self.r - 3.0, s), 0.25, 0.25);
                let (a, b) = if i % 2 == 0 { (self.r, self.r - 3.0) } else { (self.r - 3.0, self.r) };
                bar(&mut red, at(i, a, s), at(i + 1, b, s), 0.14, 0.14);
                if i % 4 == 0 {
                    bar(&mut red, self.c + (n * s).extend(0.0), at(i, self.r - 3.0, s), 0.22, 0.22);
                }
            }
        }
        for i in 0..N {
            bar(&mut red, at(i, self.r, -1.5), at(i, self.r, 1.5), 0.2, 0.2);
            let q = at(i, self.r + 0.6, 0.0) - DVec3::Z * 1.9;
            red.block(q, self.d, DVec3::new(-0.75, -0.95, 0.0), DVec3::new(0.75, 0.95, 1.9), BASE);
            red.block(q + DVec3::Z * 0.75, self.d, DVec3::new(-0.78, -0.98, 0.0), DVec3::new(0.78, 0.98, 0.85), WINDOW);
        }
        // 軸と、両側の三角の支柱
        bar(&mut white, self.c - (n * 3.6).extend(0.0), self.c + (n * 3.6).extend(0.0), 1.6, 1.6);
        for s in [-3.4, 3.4] {
            for x in [-9.0, 9.0] {
                bar(&mut white, (self.c.truncate() + self.d * x + n * s * 1.25).extend(foot), self.c + (n * s).extend(0.0), 1.0, 1.0);
            }
        }
        (red, white)
    }
    /// 建物の屋根のうち、観覧車の形に当たる面か
    fn covers(&self, f: &gml::Face) -> bool {
        let r = &f.rings[0];
        let top = r.iter().map(|p| p.z).fold(f64::MIN, f64::max);
        top > 56.0 && r.iter().all(|p| (p.truncate() - self.c.truncate()).dot(self.d.perp()).abs() < 7.0)
    }
}

/// うめきた公園の大屋根：縁が低く、内側がなだらかに盛り上がる、薄く白い屋根と細い柱
fn dome(ring: &[DVec2], z: f64, roof: &mut Soup, post: &mut Soup) {
    let edge = |p: DVec2| (0..ring.len()).map(|i| {
        let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
        let d = b - a;
        p.distance(a + d * ((p - a).dot(d) / d.length_squared().max(1e-9)).clamp(0.0, 1.0))
    }).fold(f64::MAX, f64::min);
    let height = |p: DVec2| z + 4.0 + 6.2 * (1.0 - (-edge(p) / 7.0).exp());
    let (lo, hi) = bounds(ring.iter().copied());
    const S: f64 = 1.5;
    let (a, b) = ((lo / S).floor().as_ivec2(), (hi / S).ceil().as_ivec2());
    let shape = mm(ring);
    for x in a.x..b.x {
        for y in a.y..b.y {
            let o = dvec2(x as f64, y as f64) * S;
            for r in region::common(&shape, &[], &mm(&[o, o + dvec2(S, 0.0), o + S, o + dvec2(0.0, S)])) {
                for part in rings(&r).iter().take(1) {
                    let up: Vec<DVec3> = part.iter().map(|p| p.extend(height(*p))).collect();
                    let down: Vec<DVec3> = up.iter().rev().map(|p| *p - DVec3::Z * 0.12).collect();
                    // 曲面なので、三角形に分けてから加える
                    for i in 1..up.len() - 1 {
                        roof.face(&[vec![up[0], up[i], up[i + 1]]], BASE);
                        roof.face(&[vec![down[0], down[i], down[i + 1]]], BASE);
                    }
                }
            }
        }
    }
    for p in deck::posts(&[Region { outline: shape, holes: vec![] }], 0.4, 6.5, |p| edge(p) > 1.0) {
        post.column(p.extend(z), 0.07, height(p) - z - 0.1, BASE);
    }
}

/// 地面に沿わせた面。広い面は升目に切る。
fn drape(land: &Land, list: &[Region], up: f64) -> Soup {
    const S: f64 = 12.0;
    let mut out = Soup::default();
    for r in list {
        let (lo, hi) = bounds(region::points(&r.outline).into_iter().map(|p| p / 1000.0));
        let (a, b) = ((lo.max(LO) / S).floor().as_ivec2(), (hi.min(HI) / S).ceil().as_ivec2());
        for x in a.x..b.x {
            for y in a.y..b.y {
                let o = dvec2(x as f64, y as f64) * S;
                for c in region::common(&r.outline, &r.holes, &mm(&[o, o + dvec2(S, 0.0), o + S, o + dvec2(0.0, S)])) {
                    out.face(&rings(&c).iter().map(|r| r.iter().map(|p| p.extend(land.z(*p) + up)).collect()).collect::<Vec<_>>(), BASE);
                }
            }
        }
    }
    out
}

/// 電車1両。原点は、レールの上の、車両の中央。
fn car(line: bool) -> (Soup, Soup) {
    let (mut body, mut band) = (Soup::default(), Soup::default());
    let x = DVec2::X;
    body.block(DVec3::ZERO, x, DVec3::new(-9.6, -1.4, 0.95), DVec3::new(9.6, 1.4, 3.6), BASE);
    body.block(DVec3::ZERO, x, DVec3::new(-9.4, -1.15, 3.6), DVec3::new(9.4, 1.15, 3.8), BASE);
    for x0 in [-6.6, 6.6] {
        body.block(DVec3::ZERO, x, DVec3::new(x0 - 1.7, -1.1, 0.1), DVec3::new(x0 + 1.7, 1.1, 0.95), SCREEN);
        body.block(DVec3::ZERO, x, DVec3::new(x0 - 1.5, -0.8, 3.8), DVec3::new(x0 + 1.5, 0.8, 4.05), BASE);
    }
    for s in [-1.0, 1.0] {
        body.block(DVec3::ZERO, x, DVec3::new(-9.2, s * 1.405 - 0.01, 1.95), DVec3::new(9.2, s * 1.405 + 0.01, 2.85), WINDOW);
        if line {
            band.block(DVec3::ZERO, x, DVec3::new(-9.6, s * 1.41 - 0.01, 1.55), DVec3::new(9.6, s * 1.41 + 0.01, 1.85), BASE);
            band.block(DVec3::ZERO, x, DVec3::new(-9.6, s * 1.41 - 0.01, 2.95), DVec3::new(9.6, s * 1.41 + 0.01, 3.1), BASE);
        }
    }
    (body, band)
}

/// 端のつながる線路をつなぐ。分岐では、向きの変わらない方へ進む。
fn joined(tracks: &[Vec<DVec2>]) -> Vec<Vec<DVec2>> {
    let mut left: Vec<Vec<DVec2>> = tracks.to_vec();
    let mut out = vec![];
    while let Some(mut l) = left.pop() {
        for _ in 0..2 {
            loop {
                let (e, d) = (l[l.len() - 1], (l[l.len() - 1] - l[l.len() - 2]).normalize_or_zero());
                let ahead = |t: &Vec<DVec2>| {
                    let n = t.len();
                    if t[0].distance(e) < 0.05 { (t[1] - t[0]).normalize_or_zero().dot(d) } else if t[n - 1].distance(e) < 0.05 { (t[n - 2] - t[n - 1]).normalize_or_zero().dot(d) } else { -1.0 }
                };
                let Some((i, s)) = left.iter().enumerate().map(|(i, t)| (i, ahead(t))).max_by(|a, b| a.1.total_cmp(&b.1)) else { break };
                if s < 0.97 {
                    break;
                }
                let mut t = left.swap_remove(i);
                if t[0].distance(e) >= 0.05 {
                    t.reverse();
                }
                l.extend(&t[1..]);
            }
            l.reverse();
        }
        out.push(l);
    }
    out.sort_by(|a, b| length(b).total_cmp(&length(a)));
    out
}

fn length(l: &[DVec2]) -> f64 {
    l.windows(2).map(|s| s[0].distance(s[1])).sum()
}

/// 街並み全体を out に作る。single があれば、代わりに主要な建物を1棟ずつ out のフォルダに作る。
pub fn command(dir: &Path, out: &Path, single: Option<&str>, dxf: bool) -> Result<()> {
    ensure!(single.is_some() || !out.exists(), "{} がすでにある", out.display());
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

    let net = Net::new(&map.ways);
    let above = Above::new(&map.ways, &net);
    // 道路を決める前に、建物の輪郭が要る。地面の高さは標高データだけで決める。
    let bare = Land::new(Dem::load(HERE, &land::tiles(dir)?)?, vec![], LO, HI);
    let mut plans = plans(&city.buildings, &map, &above, &bare);
    plans.extend(towers(&map.ways, &bare));
    let solid: Vec<Ring> = plans.iter().filter(|p| !p.name.ends_with("道路の上")).map(|p| mm(&p.outline)).collect();
    let paved = net.paved(&city.lots, &solid, LO, HI);
    let land = Land::new(Dem::load(HERE, &land::tiles(dir)?)?, paved, LO, HI);
    println!("建物 {}  道路の面 {}  {:.1}秒", plans.len(), land.roads.list.len(), time.elapsed().as_secs_f32());

    let town = Town { land: &land, net: &net, above: &above, plans: &plans, map: &map };
    if let Some(only) = single {
        return town.towers(out, only, dxf);
    }
    let mut doc = Doc::open(out)?;
    crate::build::create(&mut doc, Template::Blank);
    let levels = [("T.P. -2m", -2000.0), ("歩行者デッキ", DECK * 1000.0)].map(|(n, z)| (doc.new_id(), Some(Item::Level(Level { name: n.into(), z }))));
    doc.commit("階を作成", levels.into());
    let site = Site { latitude: Some(HERE.lat), longitude: Some(HERE.lon), north: 0.0, source: SOURCE.into(), ..Default::default() };
    let id = doc.new_id();
    doc.commit("敷地の位置と出典を記録", vec![(id, Some(Item::Site(site)))]);
    let items = town.compose(&mut doc, &city.buildings, &city.lots);
    doc.commit("梅田の街並みを配置", items);
    println!("{} 部材  {:.1}秒", doc.data.elements.len(), time.elapsed().as_secs_f32());
    drop(doc);
    crate::save::forget(out)
}

/// 1棟として扱う建物の組
struct Set<'a> {
    of: Vec<&'a Plan>,
    /// いちばん高い部分
    main: &'a Plan,
    /// 足元と屋上の高さ（m）
    foot: f64,
    high: f64,
    style: Style,
    /// いちばん広い部分の面積（m²）
    size: f64,
    levels: Vec<f64>,
    uses: Vec<super::plan::Use>,
    known: Option<&'static Program>,
    seed: usize,
}

struct Town<'a> {
    land: &'a Land,
    net: &'a Net,
    above: &'a Above,
    plans: &'a [Plan],
    map: &'a osm::Map,
}

impl Town<'_> {
    /// 街並みの部材をすべて作る
    fn compose(&self, doc: &mut Doc, all: &[gml::Building], lots: &[Rings]) -> crate::build::Items {
        let mut s = Yard::new(doc, "梅田", HERE);
        let mut night = Night::default();
        self.ground(&mut s);
        self.greens(&mut s, &mut night);
        self.buildings(&mut s, &mut night);
        self.station(&mut s, &mut night);
        self.decks(&mut s, &mut night);
        self.wheel(&mut s, &mut night);
        self.life(&mut s, &mut night);
        for (g, m) in &night.lit {
            let (name, tint) = g.tint();
            let id = s.ty(glow(name, tint));
            s.spread(id, m);
        }
        let id = s.ty(plain("照明の枠", Role::Object, Material::Steel, 1, [150, 152, 154], [0.0; 2]));
        s.spread(id, &night.frame);
        self.distance(&mut s, all, lots);
        self.shots(&mut s);
        s.b.items
    }

    fn ways<'b>(&'b self, k: &'b str, v: &'b [&'b str]) -> impl Iterator<Item = &'b Way> {
        self.map.ways.iter().filter(move |w| v.contains(&w.tag(k)) && w.line.iter().any(|p| p.cmpgt(LO).all() && p.cmplt(HI).all()))
    }

    fn blocked(&self) -> impl Fn(DVec2) -> bool + '_ {
        let mut foot = Cells::new(20.0);
        for (i, p) in self.plans.iter().enumerate() {
            let (lo, hi) = bounds(p.outline.iter().copied());
            foot.add(lo, hi, i);
        }
        move |p| foot.near(p, p).into_iter().any(|i| inside(p, &self.plans[i].outline))
    }

    /// 地面、車道と歩道、白線
    fn ground(&self, s: &mut Yard) {
        use Material::{Concrete as RC, Panel as PN};
        let (stone, ..) = self.land.ground(|_| false);
        let id = s.ty(plain("敷地の舗装", Role::Site, RC, 34, [150, 146, 138], [300.0, 300.0]));
        s.spread(id, &stone);
        for (of, m) in self.land.paving() {
            let t = match of {
                Use::Carriage | Use::Crossing => plain("道路 アスファルト", Role::Site, RC, 33, [72, 73, 76], [0.0; 2]),
                Use::Walk => plain("道路 歩道", Role::Site, RC, 34, [152, 144, 132], [300.0, 300.0]),
                Use::Island => plain("道路 交通島", Role::Site, RC, 2, [98, 98, 98], [0.0; 2]),
            };
            let id = s.ty(t);
            s.spread(id, &m);
        }
        let id = s.ty(plain("道路の下地", Role::Site, RC, 33, [72, 73, 76], [0.0; 2]));
        s.spread(id, &self.land.base());
        let id = s.ty(plain("道路 白線", Role::Site, PN, 1, [222, 222, 218], [0.0; 2]));
        s.spread(id, &self.net.lines(self.land));
    }

    /// 芝生、植え込み、水面、公園の木
    fn greens(&self, s: &mut Yard, night: &mut Night) {
        use Material::Panel as PN;
        let solid: Vec<Region> = region::union(&self.plans.iter().map(|p| mm(&p.outline)).collect::<Vec<_>>());
        let open = |list: Vec<Ring>| region::minus(&region::union(&list), &solid);
        let of = |k: &str, v: &[&str]| self.ways(k, v).filter_map(|w| w.ring()).map(|r| mm(&r)).collect::<Vec<_>>();
        let mut grass = of("landuse", &["grass", "forest", "village_green"]);
        grass.extend(of("natural", &["grassland", "wood", "shrubbery", "scrub"]));
        let water = open(of("natural", &["water"]));
        let grass = region::minus(&open(grass), &water);
        let id = s.ty(plain("芝生", Role::Site, PN, 11, [96, 116, 62], [0.0; 2]));
        s.spread(id, &drape(self.land, &grass, 0.10));
        let id = s.ty(plain("公園の水面", Role::Site, PN, 35, [46, 66, 68], [0.0; 2]));
        s.spread(id, &drape(self.land, &water, 0.08));
        // 水面の縁を照らす、細い光
        for w in &water {
            night.edge(Glow::White, std::slice::from_ref(w), self.land.z(center(&rings(w)[0])) + 0.1, |p| p.abs().max_element() > 408.0);
        }
        let wood = [("公園の木 高さ7m", 5000.0, 7000.0), ("公園の木 高さ9m", 6200.0, 9000.0), ("公園の木 高さ5.5m", 4200.0, 5500.0)].map(|(n, w, h)| s.ty(part(n, Part::Tree, [w, w, h], None)));
        let bush = s.ty(part("低木", Part::Shrub, [1300.0, 1300.0, 900.0], None));
        let blocked = self.blocked();
        let mut used = Spread::new();
        for p in &self.map.trees {
            used.add(*p);
        }
        let mut n = 0;
        for (k, v, gap, tree) in [("landuse", &["forest"][..], 5.0, true), ("natural", &["wood"][..], 6.0, true), ("landuse", &["grass"][..], 9.0, true), ("natural", &["shrubbery", "scrub"][..], 1.5, false)] {
            for r in self.ways(k, v).filter_map(|w| w.ring()) {
                let (lo, hi) = bounds(r.iter().copied());
                let size = ((hi - lo) / (gap * 0.6)).ceil();
                for i in 0..(size.x * size.y).min(4000.0) as usize {
                    n += 1;
                    let p = lo + (hi - lo) * dvec2(pick(n, 31), pick(n, 32));
                    // 広い芝生の中央は、空けておく
                    let mid = gap == 9.0 && region::size(&mm(&r)) > 6e8 && (0..8).all(|i| inside(p + DVec2::from_angle(i as f64 * TAU / 8.0) * 7.0, &r));
                    if inside(p, &r) && !mid && used.clear(p, gap * (0.75 + 0.4 * pick(i, 33))) && !blocked(p) && !blocked(p + 2.0) && !blocked(p - 2.0) && self.land.roads.at(p).is_none() && p.cmpgt(LO).all() && p.cmplt(HI).all() {
                        used.add(p);
                        let id = if tree { wood[(pick(n, 34) * 3.0) as usize] } else { bush };
                        s.b.object(id, (p.extend(self.land.z(p) + 0.05) * 1000.0).round(), snap(pick(n, 35) * 360.0, 45.0));
                    }
                }
            }
        }
        // 並木と生け垣は、線に沿って並べる
        for w in self.ways("natural", &["tree_row"]) {
            for (p, _) in steps(&w.line, 6.5) {
                if used.clear(p, 3.0) && !blocked(p) {
                    used.add(p);
                    s.b.object(wood[1], (p.extend(self.land.roads.z(p).unwrap_or(self.land.z(p))) * 1000.0).round(), snap(pick(n, 36) * 360.0, 45.0));
                }
            }
        }
        let hedge = s.ty(part("植え込み", Part::Hedge, [2100.0, 700.0, 900.0], None));
        for w in self.ways("barrier", &["hedge"]) {
            for (p, d) in steps(&w.line, 2.0) {
                s.b.object(hedge, (p.extend(self.land.roads.z(p).unwrap_or(self.land.z(p))) * 1000.0).round(), snap(d.to_angle().to_degrees(), 5.0));
            }
        }
    }

    /// 建物を組に分け、階の高さと用途を決める
    fn sets(&self) -> Vec<Set<'_>> {
        let mut sets: std::collections::BTreeMap<String, Vec<usize>> = Default::default();
        for (i, p) in self.plans.iter().enumerate() {
            let key = TEAMS.iter().find(|n| p.name.starts_with(**n)).map_or_else(|| format!("{i:05}"), |n| n.to_string());
            sets.entry(key).or_default().push(i);
        }
        sets.into_values().map(|list| {
            let seed = list[0];
            let of: Vec<&Plan> = list.iter().map(|i| &self.plans[*i]).collect();
            let main = of.iter().copied().max_by(|a, b| span(a).1.total_cmp(&span(b).1)).expect("1棟以上ある");
            let (low, high) = of.iter().map(|p| span(p)).fold((f64::MAX, f64::MIN), |(l, h), s| (l.min(s.0), h.max(s.1)));
            let style = fit(main.skin.style, main.storeys, high - low);
            let foot = if matches!(main.body, Body3::Raised(..)) { low + 0.5 } else { low };
            let size: f64 = of.iter().map(|p| crate::roof::area(&p.outline).abs()).fold(0.0, f64::max);
            // 階の高さと用途。調べた建物では、実際の階の数に合わせる。
            let known = program::find(&main.name);
            let (levels, uses) = known.map_or_else(|| {
                let z = shell::levels(&style, foot, high);
                let u = program::usual(&main.name, size, z.len() + 1, seed);
                (z, u)
            }, |p| p.stack(foot, high));
            Set { of, main, foot, high, style, size, levels, uses, known, seed }
        }).collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn body(&self, of: &[&Plan], main: &Plan, foot: f64, levels: &[f64], uses: Vec<super::plan::Use>, known: Option<&Program>, seed: usize) -> frame::Body {
        let mut floors = vec![self.land.z(center(&main.outline)).max(foot) + 0.12];
        floors.extend(levels);
        frame::Body {
            prisms: of.iter().flat_map(|p| prisms(p)).collect(),
            angle: shell::axis(&main.outline),
            floors: floors.iter().map(|z| (z * 1000.0).round()).collect(),
            voids: VOIDS.iter().filter(|v| of.iter().any(|p| inside(DVec2::from(v.1), &p.outline))).map(|v| Void { at: DVec2::from(v.1) * 1000.0, size: DVec2::from(v.2) * 1000.0, floors: v.3, sky: v.4 }).collect(),
            seed,
            uses,
            zones: known.map_or(vec![], |p| p.zones()),
        }
    }

    /// 主要な建物を、1棟ずつのファイルと図面にする。only があれば、名前にその言葉を含む建物だけを作る。
    fn towers(&self, dir: &Path, only: &str, dxf: bool) -> Result<()> {
        std::fs::create_dir_all(dir)?;
        let mut best: std::collections::BTreeMap<&str, Set> = Default::default();
        for s in self.sets() {
            let Some(p) = s.known.filter(|p| p.title.contains(only)) else { continue };
            if best.get(p.title).is_none_or(|b| b.size < s.size) {
                best.insert(p.title, s);
            }
        }
        ensure!(!best.is_empty(), "「{only}」という建物はない");
        let mut lots: Vec<tower::Lot> = best.into_iter().map(|(title, s)| {
            let low = LOW.iter().find(|l| s.main.name.contains(l.0));
            let body = self.body(&s.of, s.main, s.foot, &s.levels, s.uses, s.known, s.seed);
            // 低層部の外観が違う建物では、その高さまでの階に低層部の外壁を付ける
            let skins = body.floors.iter().map(|z| low.filter(|l| z / 1000.0 + 2.5 < l.1).map_or(s.main.skin, |l| l.2)).collect();
            tower::Lot { title, body, skins, here: HERE, source: SOURCE.into() }
        }).collect();
        lots.sort_by_key(|l| program::PROGRAMS.iter().position(|p| p.title == l.title));
        for l in &lots {
            let path = dir.join(format!("{}.lbim", l.title));
            ensure!(!path.exists(), "{} がすでにある", path.display());
            let doc = l.build(&path)?;
            l.draw(&doc, dir, dxf)?;
            drop(doc);
            crate::save::forget(&path)?;
        }
        Ok(())
    }

    /// 建物の外壁、躯体、内装、屋上の照明
    fn buildings(&self, s: &mut Yard, night: &mut Night) {
        use Material::Concrete as RC;
        let top = s.ty(plain("屋上", Role::Roof, RC, 14, [150, 150, 146], [0.0; 2]));
        let mut total = frame::Count::default();
        let mut fitter = Fitter::default();
        for Set { of, main, foot, high, style, size, levels, uses, known, seed } in self.sets() {
            // 小さな建物と低い建物には、躯体を作らない
            let framed = size > 60.0 && !levels.is_empty();
            for p in &of {
                self.shell(s, p, &Style { ground: style.ground, floor: style.floor, ..p.skin.style }, top, framed.then_some(&levels[..]));
                // 歩道に面した1階の上に、店先の光の帯を付ける
                let front = foot + style.ground.min(5.0) - 0.75;
                if span(p).0 < foot + 1.0 && high - foot > 6.0 {
                    night.band(if pick(seed, 95) < 0.6 { Glow::Warm } else { Glow::White }, &p.outline, (front, front + 0.16), 0.75, |q, out| matches!(self.land.roads.of(q + out * 2.5), Some(Use::Walk)));
                }
            }
            if high - foot > 60.0 {
                // 上から 18m の間にある屋根のうち、いちばん広いものの角に付ける
                let tops = of.iter().flat_map(|p| prisms(p).into_iter().map(|q| (if matches!(p.body, Body3::Faces(_)) { q.z.1 / 1000.0 - shell::PARAPET.1 } else { q.z.1 / 1000.0 }, q)));
                if let Some((z, q)) = tops.filter(|t| t.0 > high - 18.0).max_by(|a, b| region::size(&a.1.ring).total_cmp(&region::size(&b.1.ring))) {
                    night.beacons(&region::points(&q.ring).into_iter().map(|p| p / 1000.0).collect::<Vec<_>>(), z);
                }
                // 写真にある、屋上の縁に沿った光。一部の高層ビルに付ける。
                if !main.name.is_empty() && pick(seed, 96) < 0.45 || main.name.contains("サウスゲート") {
                    for q in &of {
                        crown(night, q, high);
                    }
                }
            }
            if framed {
                let body = self.body(&of, main, foot, &levels, uses, known, seed);
                let (n, bones) = frame::build(s, &body);
                if let Some(b) = &bones {
                    fitter.fit(s, &body, b);
                    fitter.people.extend(super::plaza::build(s, &body, b));
                }
                total.columns += n.columns;
                total.beams += n.beams;
                total.slabs += n.slabs;
                total.walls += n.walls;
                total.stairs += n.stairs;
            }
        }
        let (shapes, faces) = fitter.weight();
        println!("内装  区画 {}  家具 {}  人 {}  立体 {shapes}  三角形 {:.1}百万", fitter.bays, fitter.pieces, fitter.people.len(), faces as f64 / 1e6);
        s.things(&fitter.people);
        println!("躯体  柱 {}  大梁 {}  床 {}  コアの壁 {}  階段 {}", total.columns, total.beams, total.slabs, total.walls, total.stairs);
        self.signs(s);
    }

    /// 1棟の外壁と屋上
    fn shell(&self, s: &mut Yard, p: &Plan, style: &Style, top: Id, open: Option<&[f64]>) {
        let angle = shell::axis(&p.outline);
        let mut k = p.skin;
        let mut style = *style;
        let low = LOW.iter().find(|l| p.name.contains(l.0));
        if let (Some(l), Body3::Raised(_, z)) = (low, &p.body) {
            if z.1 < l.1 {
                k = l.2;
                style = Style { floor: style.floor, ground: style.ground, ..k.style };
            }
        }
        let style = &style;
        let shell = match &p.body {
            Body3::Faces(f) => {
                let mut list: Vec<gml::Face> = f.iter().filter(|f| !WHEEL.covers(f)).cloned().collect();
                if let Some(l) = low {
                    let (under, over): (Vec<_>, Vec<_>) = list.into_iter().partition(|f| {
                        let r = &f.rings[0];
                        super::soup::normal(r).normalize_or_zero().z.abs() < 0.05 && r.iter().map(|q| q.z).fold(f64::MIN, f64::max) < l.1
                    });
                    // サウスゲートビルの角の、曲面の部分は、床から天井までのガラスになっている
                    let (bay, under): (Vec<_>, Vec<_>) = under.into_iter().partition(|f| {
                        let tip = p.outline.iter().copied().max_by(|a, b| (a.x - a.y).total_cmp(&(b.x - b.y))).unwrap_or_default();
                        p.name.contains("サウスゲート") && width(f) < 9.0 && span_of(f) > 8.0 && center(&f.rings[0].iter().map(|q| q.truncate()).collect::<Vec<_>>()).distance(tip) < 24.0
                    });
                    let b = shell::from_faces(&bay, &Style { floor: style.floor, ground: style.ground, ..GLAZED }, span(p).0, open);
                    let id = s.ty(coat(&skin(6, [150, 160, 164], METAL, GLAZED)));
                    s.lump(id, &b.wall, angle);
                    let b = shell::from_faces(&under, &Style { floor: style.floor, ground: style.ground, ..l.2.style }, span(p).0, open);
                    let id = s.ty(coat(&l.2));
                    s.lump(id, &b.wall, angle);
                    list = over;
                }
                // ガラスの屋根になっている所は、屋上の面に穴をあける
                for (_, at, size, ..) in VOIDS.iter().filter(|v| v.4) {
                    let (c, h, a) = (DVec2::from(*at), DVec2::from(*size) / 2.0, DVec2::from_angle(angle));
                    for f in list.iter_mut().filter(|f| super::soup::normal(&f.rings[0]).normalize_or_zero().z > 0.95) {
                        if inside(c, &f.rings[0].iter().map(|q| q.truncate()).collect::<Vec<_>>()) {
                            let z = f.rings[0][0].z;
                            f.rings.push([(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|q| (c + a.rotate(h * dvec2(q.0, q.1))).extend(z)).to_vec());
                        }
                    }
                }
                let whole = f.iter().all(|f| !WHEEL.covers(f));
                let mut b = shell::from_faces(&list, style, span(p).0, open);
                if !whole {
                    // 観覧車の形を除いた所を、屋上の床でふさぐ
                    b.top.block(WHEEL.c.with_z(0.0), WHEEL.d, DVec3::new(-36.0, -4.6, 44.6), DVec3::new(36.0, 4.6, 45.3), BASE);
                }
                b
            }
            Body3::Raised(holes, z) => shell::from_outline(&p.outline, holes, style, *z, open),
            Body3::Brick(_) => return,
        };
        let id = s.ty(coat(&k));
        s.lump(id, &shell.wall, angle);
        s.lump(top, &shell.top, angle);
    }

    /// 商業ビルの、道路に面した壁から突き出す縦長の看板
    fn signs(&self, s: &mut Yard) {
        const TINTS: [[u8; 3]; 8] = [[196, 40, 36], [24, 78, 148], [232, 176, 30], [30, 120, 72], [236, 234, 228], [214, 92, 28], [40, 40, 44], [150, 36, 92]];
        let mut lots: Vec<Soup> = (0..TINTS.len()).map(|_| Soup::default()).collect();
        for (i, p) in self.plans.iter().enumerate() {
            let Body3::Faces(f) = &p.body else { continue };
            let tall = f.iter().flat_map(|f| &f.rings[0]).map(|q| q.z).fold(f64::MIN, f64::max);
            let size = crate::roof::area(&p.outline).abs();
            if !(12.0..56.0).contains(&tall) || !(60.0..1100.0).contains(&size) || pick(i, 51) < 0.35 {
                continue;
            }
            let ccw = crate::roof::area(&p.outline) > 0.0;
            for k in 0..p.outline.len() {
                let (mut a, mut b) = (p.outline[k], p.outline[(k + 1) % p.outline.len()]);
                if !ccw {
                    (a, b) = (b, a);
                }
                let (d, l) = ((b - a).normalize_or_zero(), a.distance(b));
                let out = -d.perp();
                if l < 6.0 || self.land.roads.of((a + b) / 2.0 + out * 2.0) != Some(Use::Walk) {
                    continue;
                }
                let n = i * 31 + k;
                let own = &mut lots[(pick(n, 52) * TINTS.len() as f64) as usize];
                let (wide, z0) = (0.9 + 0.5 * pick(n, 53), 4.8);
                let z1 = z0 + (tall - z0 - 2.0) * (0.45 + 0.5 * pick(n, 54));
                let at = a + d * if pick(n, 55) < 0.5 { 0.6 } else { l - 0.6 };
                own.block(at.extend(0.0), out, DVec3::new(0.35, -0.16, z0), DVec3::new(0.35 + wide, 0.16, z1), BASE);
                // 文字に見える、明るい四角
                let step = wide * 0.95;
                for j in 0..((z1 - z0) / step) as usize {
                    if pick(n * 64 + j, 56) < 0.8 {
                        let z = z1 - (j as f64 + 0.85) * step;
                        own.block(at.extend(0.0), out, DVec3::new(0.35 + wide * 0.2, -0.175, z), DVec3::new(0.35 + wide * 0.8, 0.175, z + step * 0.62), if pick(n, 57) < 0.5 { PAPER } else { WHITE });
                    }
                }
                break;
            }
        }
        for (c, m) in TINTS.iter().zip(&lots) {
            let id = s.ty(plain(&format!("看板 {:02x}{:02x}{:02x}", c[0], c[1], c[2]), Role::Wall, Material::Panel, 41, *c, [0.0; 2]));
            s.spread(id, m);
        }
    }

    /// 線路の高架、ホーム、大屋根、電車
    fn station(&self, s: &mut Yard, night: &mut Night) {
        use Material::{Concrete as RC, Panel as PN, Steel as ST};
        let hall = Hall::new();
        let ring = hall.ring();
        let a = self.above;
        let blocked = self.blocked();
        let range = [Region { outline: mm(&[LO, dvec2(HI.x, LO.y), HI, dvec2(LO.x, HI.y)]), holes: vec![] }];
        let solid: Vec<Region> = region::union(&self.plans.iter().map(|p| mm(&p.outline)).collect::<Vec<_>>());
        let rail = region::minus(&region::meet(&a.rail, &range), &solid);
        let (mut slab, mut wall) = (Soup::default(), Soup::default());
        deck::slab(&mut slab, &rail, RAIL, 1.3);
        deck::guard(&mut wall, &rail, RAIL, 1.4, 0.22, |p| blocked(p) || inside(p, &ring));
        // 高架の下は店舗。道路の通る所は空けて、柱を立てる。
        let mut streets: Vec<Ring> = self.net.roads.iter().filter(|r| r.layer == 0).flat_map(|r| widen(&r.line, r.half + 4.0)).collect();
        streets.extend(self.land.roads.list.iter().map(|r| mm(&r.1[0].iter().map(|p| p.truncate()).collect::<Vec<_>>())));
        let streets = region::union(&streets);
        let shops = region::minus(&rail, &streets);
        let look = Style { floor: 6.0, ground: 6.0, bay: 5.0, pier: 0.9, band: 1.4, deep: 0.3, lift: 0.25, ..GRID };
        for r in shops.iter().filter(|r| r.area() > 6e6) {
            let mut r = rings(r);
            let o = r.remove(0);
            wall.append(shell::from_outline(&o, &r, &look, (-0.8, RAIL - 1.3), None).wall);
        }
        let axis = hall.u.to_angle();
        let land = self.land;
        for p in deck::posts(&region::meet(&rail, &streets), axis, 9.0, |p| land.roads.of(p) == Some(Use::Walk)) {
            wall.column(p.extend(land.z(p)), 0.55, RAIL - 1.3 - land.z(p), BASE);
        }
        let mut put = |t: Type, m: &Soup| {
            let id = s.ty(t);
            s.spread(id, m);
        };
        put(plain("高架の床", Role::Floor, RC, 2, [150, 148, 142], [0.0; 2]), &slab);
        put(plain("高架の壁", Role::Wall, RC, 2, [172, 168, 160], [0.0; 2]), &wall);
        // 線路
        let (mut bed, mut iron) = (Soup::default(), Soup::default());
        let seen = |p: DVec2| p.cmpgt(LO).all() && p.cmplt(HI).all() && !blocked(p);
        deck::slab(&mut bed, &region::minus(&region::meet(&region::union(&a.tracks.iter().flat_map(|l| widen(l, 1.6)).collect::<Vec<_>>()), &range), &solid), RAIL + 0.22, 0.2);
        for l in &a.tracks {
            for w in l.windows(2) {
                let n = (w[0].distance(w[1]) / 20.0).ceil().max(1.0) as usize;
                for k in 0..n {
                    let (p, q) = (w[0].lerp(w[1], k as f64 / n as f64), w[0].lerp(w[1], (k + 1) as f64 / n as f64));
                    if seen((p + q) / 2.0) {
                        let side = (q - p).normalize_or_zero().perp();
                        for x in [-0.53, 0.53] {
                            bar(&mut iron, (p + side * x).extend(RAIL + 0.31), (q + side * x).extend(RAIL + 0.31), 0.07, 0.16);
                        }
                    }
                }
            }
        }
        put(plain("線路の道床", Role::Site, RC, 32, [112, 102, 92], [0.0; 2]), &bed);
        put(plain("レール", Role::Object, ST, 39, [150, 140, 130], [0.0; 2]), &iron);
        // ホームと、大屋根の外の上屋
        let mut floor = Soup::default();
        let stand = region::minus(&region::meet(&a.platform, &range), &solid);
        deck::slab(&mut floor, &stand, PLATFORM, 1.2);
        // 点字ブロックの黄色い線と、縁の白い線
        let (mut yellow, mut edge) = (Soup::default(), Soup::default());
        deck::guard(&mut yellow, &region::grow(&stand, -1100.0), PLATFORM, 0.012, 0.3, |_| false);
        deck::guard(&mut edge, &region::grow(&stand, -60.0), PLATFORM, 0.012, 0.12, |_| false);
        put(plain("ホームの点字ブロック", Role::Site, PN, 1, [226, 186, 48], [0.0; 2]), &yellow);
        put(plain("道路 白線", Role::Site, PN, 1, [222, 222, 218], [0.0; 2]), &edge);
        put(plain("ホームの床", Role::Floor, RC, 34, [168, 164, 156], [300.0, 300.0]), &floor);
        let out = region::minus(&stand, &[Region { outline: mm(&ring), holes: vec![] }]);
        let (mut cover, mut post) = (Soup::default(), Soup::default());
        deck::slab(&mut cover, &out, PLATFORM + 3.9, 0.3);
        for p in deck::posts(&out, axis, 10.0, |_| true) {
            post.column(p.extend(PLATFORM), 0.16, 3.6, BASE);
        }
        // ホームの上屋の下と、大屋根の下のホームに、線状の照明を並べる
        night.rows(Glow::White, &out, hall.u, PLATFORM + 3.55, dvec2(5.0, 5.0), 0.25);
        let below = region::meet(&stand, &[Region { outline: mm(&ring), holes: vec![] }]);
        night.rows(Glow::White, &below, hall.u, PLATFORM + 3.9, dvec2(5.0, 5.0), 0.25);
        put(plain("ホームの上屋", Role::Roof, ST, 25, [196, 198, 198], [0.0; 2]), &cover);
        // 大屋根
        let (metal, glass, steel) = hall.roof();
        // 大屋根のトラスに沿った光。広場と線路を照らす。
        for i in 0..=16 {
            for k in 0..9 {
                let (u, v) = ((i as f64 / 16.0 * hall.size.x).clamp(0.8, hall.size.x - 0.8), hall.size.y * (k as f64 + 0.25) / 9.0);
                let z = hall.top(v) - 6.4;
                night.strip(Glow::Warm, hall.at(u, v).extend(z), hall.at(u, v + 5.5).extend(z + 0.8), 0.45);
            }
        }
        put(plain("大屋根 金属の面", Role::Roof, ST, 24, [198, 202, 204], [0.0; 2]), &metal);
        put(plain("大屋根 明かりを通す面", Role::Roof, PN, 1, [214, 224, 226], [0.0; 2]), &glass);
        post.append(steel);
        put(plain("大屋根の鉄骨", Role::Beam, ST, 1, [216, 218, 216], [0.0; 2]), &post);
        let (mut slab, mut rail) = (Soup::default(), Soup::default());
        for (r, z) in hall.floors() {
            deck::slab(&mut slab, &r, z, 1.4);
            night.edge(Glow::Warm, &r, z, &blocked);
            night.rows(Glow::White, &r, hall.v, z - 1.45, dvec2(6.0, 6.0), 0.3);
            deck::guard(&mut rail, &r, z, 1.2, 0.05, &blocked);
        }
        rail.mat.fill(GLASS);
        put(plain("駅の連絡橋と広場", Role::Floor, RC, 31, [186, 180, 168], SLAB), &slab);
        // 連絡橋の両側のガラスの壁と、広場の両側に並ぶ円筒形の灯柱
        let [(_, low), (_, high)] = hall.floors();
        let (mid, mut wall, mut frame) = (hall.size.x * 0.52, Soup::default(), Soup::default());
        for side in [-1.0, 1.0] {
            let at = |v: f64| hall.at(mid + side * 12.9, v);
            wall.block(at(-15.0).extend(low), hall.v, DVec3::new(0.0, -0.03, 0.0), DVec3::new(hall.size.y + 14.0, 0.03, 6.6), GLASS);
            for k in 0..=((hall.size.y + 14.0) / 3.0) as usize {
                frame.block(at(-15.0 + k as f64 * 3.0).extend(low), hall.v, DVec3::new(-0.06, -0.12, 0.0), DVec3::new(0.06, 0.12, 6.7), BASE);
            }
            for k in 0..11 {
                let p = hall.at(mid + side * 17.6, 10.0 + k as f64 * 8.2);
                frame.column(p.extend(high), 0.09, 3.3, BASE);
                frame.column(p.extend(high + 4.15), 0.34, 0.08, BASE);
                night.of(Glow::Warm).column(p.extend(high + 3.3), 0.24, 0.85, BASE);
            }
        }
        put(plain("連絡橋のガラスの壁", Role::Curtain, PN, 1, [196, 210, 212], [0.0; 2]), &wall);
        put(plain("連絡橋の枠と灯柱", Role::Object, ST, 1, [150, 152, 154], [0.0; 2]), &frame);
        // 広場の中央の、金色の時計
        let c = hall.at(hall.size.x * 0.52, hall.size.y * 0.5);
        let mut clock = Soup::default();
        clock.column(c.extend(23.0), 0.9, 0.5, BASE);
        clock.column(c.extend(23.5), 0.25, 4.6, BASE);
        clock.block(c.extend(28.1), hall.u, DVec3::new(-0.8, -0.8, 0.0), DVec3::new(0.8, 0.8, 1.6), BASE);
        for d in [DVec2::X, DVec2::Y, -DVec2::X, -DVec2::Y] {
            let n = hall.u.rotate(d);
            clock.block((c + n * 0.81).extend(28.3), n, DVec3::new(-0.01, -0.6, 0.0), DVec3::new(0.01, 0.6, 1.2), LAMP);
        }
        put(plain("金の時計", Role::Object, ST, 6, [206, 166, 72], [0.0; 2]), &clock);
        put(plain("ガラスの手すり", Role::Railing, PN, 1, [196, 210, 212], [0.0; 2]), &rail);
        self.trains(s);
    }

    /// 駅に停まっている電車
    fn trains(&self, s: &mut Yard) {
        use Material::Steel as ST;
        let lines = joined(&self.above.tracks);
        let blocked = self.blocked();
        // 阪急の線路は、駅ビルの北の端から先に見えている。JR との境は、大阪梅田駅の南の端。
        let hankyu = |p: DVec2| p.y > 260.0 && p.x < 260.0;
        let silver = s.ty(plain("電車 銀", Role::Object, ST, 39, [196, 198, 200], [0.0; 2]));
        let maroon = s.ty(plain("電車 マルーン", Role::Object, ST, 6, [92, 32, 34], [0.0; 2]));
        let bands = [[226, 98, 28], [30, 92, 168], [226, 98, 28], [92, 134, 60]].map(|c: [u8; 3]| s.ty(plain(&format!("電車の帯 {:02x}{:02x}{:02x}", c[0], c[1], c[2]), Role::Object, ST, 1, c, [0.0; 2])));
        let gray = s.ty(plain("電車の屋根", Role::Object, ST, 22, [150, 152, 154], [0.0; 2]));
        let mut used = Spread::new();
        let mut n = 0;
        for (i, l) in lines.iter().enumerate().filter(|(_, l)| length(l) > 150.0) {
            let at: Vec<(DVec2, DVec2)> = steps(l, 20.0);
            let cars = 8.min(at.len());
            // 始まりの位置をずらし、2本に1本だけに電車を置く
            if pick(i, 61) < 0.45 {
                continue;
            }
            let from = (pick(i, 62) * (at.len() - cars) as f64) as usize;
            for (p, d) in &at[from..from + cars] {
                let whole = [-9.5, 0.0, 9.5].iter().all(|t| {
                    let q = *p + *d * *t;
                    q.cmpgt(LO).all() && q.cmplt(HI).all() && !blocked(q) && within(q, &self.above.rail)
                });
                if !whole || !used.clear(*p, 3.4) {
                    continue;
                }
                used.add(*p);
                used.add(*p + *d * 7.0);
                used.add(*p - *d * 7.0);
                let own = hankyu(*p);
                let (body, band) = car(!own);
                let place = |m: &Soup| Soup { pos: m.pos.iter().map(|q| (*p + d.rotate(q.truncate())).extend(q.z + RAIL + 0.39)).collect(), ..m.clone() };
                s.lump(if own { maroon } else { silver }, &place(&body), d.to_angle());
                s.lump(if own { gray } else { bands[i % bands.len()] }, &place(&band), d.to_angle());
                n += 1;
            }
        }
        println!("電車 {n}両");
    }

    /// 歩行者デッキ、階段、道路の高架、柱だけの屋根、うめきた公園の大屋根
    fn decks(&self, s: &mut Yard, night: &mut Night) {
        use Material::{Concrete as RC, Panel as PN, Steel as ST};
        let blocked = self.blocked();
        let range = [Region { outline: mm(&[LO, dvec2(HI.x, LO.y), HI, dvec2(LO.x, HI.y)]), holes: vec![] }];
        let solid: Vec<Region> = region::union(&self.plans.iter().map(|p| mm(&p.outline)).collect::<Vec<_>>());
        let a = self.above;
        let (mut floor, mut rail, mut post, mut step) = (Soup::default(), Soup::default(), Soup::default(), Soup::default());
        let land = self.land;
        // 階段の、デッキにつながる端を調べる
        let ends: Vec<(DVec2, f64)> = self.map.ways.iter().filter(|w| aloft(w)).flat_map(|w| w.line.iter().map(|p| (*p, if high(w) >= 2.0 { UPPER } else { DECK }))).collect();
        let low: Vec<DVec2> = self.map.ways.iter().filter(|w| !w.tag("highway").is_empty() && w.tag("highway") != "steps" && high(w) == 0.0 && w.tag("tunnel").is_empty()).flat_map(|w| w.line.clone()).collect();
        let under: Vec<DVec2> = self.map.ways.iter().filter(|w| !w.tag("highway").is_empty() && (high(w) < 0.0 || w.tag("level").starts_with('-'))).flat_map(|w| w.line.clone()).collect();
        let on = |p: DVec2| -> Option<f64> {
            if let Some(e) = ends.iter().find(|e| e.0.distance(p) < 0.05) {
                return Some(e.1);
            }
            if under.iter().any(|q| q.distance(p) < 0.05) {
                return None;
            }
            low.iter().any(|q| q.distance(p) < 0.05).then(|| land.roads.z(p).unwrap_or(land.z(p)))
        };
        let mut landing: Vec<DVec2> = vec![];
        for w in self.ways("highway", &["steps"]).filter(|w| w.line.len() >= 2 && w.tag("tunnel").is_empty() && high(w) >= 0.0) {
            let (p, q) = (w.line[0], w.line[w.line.len() - 1]);
            let (Some(z0), Some(z1)) = (on(p), on(q)) else { continue };
            // 段差の小さい外構の階段は作らず、地面の傾きで表す
            if (z1 - z0).abs() < 2.0 || length(&w.line) < 3.0 {
                continue;
            }
            deck::stairs(&mut step, &mut rail, &w.line, w.num("width").unwrap_or(2.6).clamp(1.8, 6.0), (z0, z1));
            landing.extend([p, q]);
        }
        for (list, z) in [(&a.deck, DECK), (&a.upper, UPPER)] {
            let list = region::minus(&region::meet(list, &range), &solid);
            deck::slab(&mut floor, &list, z, 0.9);
            deck::guard(&mut rail, &list, z, 1.15, 0.05, |p| blocked(p) || landing.iter().any(|q| q.distance(p) < 2.6));
            night.edge(Glow::Warm, &list, z, |p| blocked(p) || landing.iter().any(|q| q.distance(p) < 2.6));
            night.rows(Glow::Warm, &list, DVec2::from_angle(0.52), z - 0.95, dvec2(4.0, 7.0), 0.14);
            for p in deck::posts(&list, 0.52, 11.0, |p| !matches!(land.roads.of(p), Some(Use::Carriage | Use::Crossing)) && !within(p, &a.rail)) {
                post.column(p.extend(land.z(p)), 0.35, z - 0.9 - land.z(p), BASE);
            }
        }
        rail.mat.fill(GLASS);
        // 道路の高架
        let road = region::meet(&a.road, &range);
        let (mut top, mut side) = (Soup::default(), Soup::default());
        let z = 10.5;
        deck::slab(&mut top, &road, z, 0.12);
        deck::slab(&mut side, &road, z - 0.12, 1.5);
        deck::guard(&mut side, &road, z, 1.0, 0.25, |_| false);
        for r in self.net.roads.iter().filter(|r| r.layer > 0) {
            for (p, d) in steps(&r.line, 28.0) {
                if p.cmpgt(LO).all() && p.cmplt(HI).all() && !blocked(p) {
                    side.block(p.extend(0.0), d, DVec3::new(-0.9, -1.1, 0.0), DVec3::new(0.9, 1.1, z - 1.6), BASE);
                }
            }
        }
        // 柱だけの屋根。バス停や地下鉄の出入口が多い。
        let mut cover = Soup::default();
        for w in self.ways("building", &["roof"]) {
            let Some(r) = w.ring() else { continue };
            let c = center(&r);
            if blocked(c) || inside(c, &Hall::new().ring()) || within(c, &a.rail) {
                continue;
            }
            let base = if high(w) >= 1.0 { if within(c, &a.deck) { DECK } else { land.z(c) + 3.0 } } else { land.z(c) };
            deck::shelter(&mut cover, &r, base, if crate::roof::area(&r) > 250.0 { 5.0 } else { 3.0 });
        }
        // うめきた公園の大屋根
        let (mut white, mut thin) = (Soup::default(), Soup::default());
        let bulb = s.ty(part("ダウンライト 屋外", Part::Downlight, [240.0, 240.0, 120.0], None));
        for w in self.map.ways.iter().filter(|w| w.tag("roof:shape") == "dome") {
            if let Some(r) = w.ring() {
                let z = land.z(center(&r));
                dome(&r, z, &mut white, &mut thin);
                for p in deck::posts(&[Region { outline: mm(&r), holes: vec![] }], 0.4, 7.5, |p| land.roads.of(p).is_none()) {
                    s.b.object(bulb, (p.extend(z + 4.6) * 1000.0).round(), 0.0);
                }
            }
        }
        for (t, m) in [
            (plain("デッキの床", Role::Floor, RC, 34, [176, 170, 158], [300.0, 300.0]), &floor), (plain("ガラスの手すり", Role::Railing, PN, 1, [196, 210, 212], [0.0; 2]), &rail),
            (plain("デッキの柱", Role::Column, RC, 2, [176, 174, 168], [0.0; 2]), &post), (plain("デッキの階段", Role::Stair, RC, 34, [164, 158, 148], [0.0; 2]), &step),
            (plain("高架の路面", Role::Floor, RC, 33, [76, 77, 80], [0.0; 2]), &top), (plain("道路の高架", Role::Beam, RC, 2, [168, 166, 160], [0.0; 2]), &side),
            (plain("上屋", Role::Roof, ST, 24, [178, 182, 184], [0.0; 2]), &cover), (plain("うめきた公園の大屋根", Role::Roof, ST, 1, [236, 238, 238], [0.0; 2]), &white),
            (plain("うめきた公園の大屋根の柱", Role::Column, ST, 1, [232, 234, 234], [0.0; 2]), &thin),
        ] {
            let id = s.ty(t);
            s.spread(id, m);
        }
    }

    /// HEP FIVE の観覧車と、その照明
    fn wheel(&self, s: &mut Yard, night: &mut Night) {
        let (red, white) = WHEEL.build(45.3);
        let angle = WHEEL.d.to_angle();
        let id = s.ty(plain("観覧車", Role::Object, Material::Steel, 1, [196, 34, 40], [0.0; 2]));
        s.lump(id, &red, angle);
        // 骨組みに並ぶ電球と、内側の輪の赤い光
        let n = WHEEL.d.perp();
        for i in 0..104 {
            let a = DVec2::from_angle(i as f64 / 104.0 * TAU);
            for side in [-1.75, 1.75] {
                let at = |r: f64| WHEEL.c + (WHEEL.d * a.x * r + n * side).extend(a.y * r);
                night.of(Glow::White).block(at(WHEEL.r) - DVec3::Z * 0.12, WHEEL.d, DVec3::new(-0.12, -0.12, 0.0), DVec3::new(0.12, 0.12, 0.24), BASE);
                if i % 8 == 0 {
                    for k in 1..12 {
                        night.of(Glow::Red).block(at(k as f64 * 2.5) - DVec3::Z * 0.15, WHEEL.d, DVec3::new(-0.15, -0.1, 0.0), DVec3::new(0.15, 0.1, 0.3), BASE);
                    }
                }
            }
        }
        let id = s.ty(plain("観覧車の支柱", Role::Object, Material::Steel, 1, [222, 222, 220], [0.0; 2]));
        s.lump(id, &white, angle);
    }

    /// 街路樹、街灯、信号機、人、車
    fn life(&self, s: &mut Yard, night: &mut Night) {
        let blocked = self.blocked();
        let land = self.land;
        let a = self.above;
        // 高架とデッキの下には、木と街灯を置かない
        let roofed = |p: DVec2| within(p, &a.rail) || within(p, &a.deck) || within(p, &a.road);
        let trees: Vec<DVec2> = self.map.trees.iter().copied().filter(|p| !roofed(*p)).collect();
        let mut list = street::furnish(land, &trees, Mood { yards: false, cars: false, crowd: 3.0 }, &blocked);
        // 駅前の広い道路と広場には、街路樹が少ない
        let plaza = |p: DVec2| p.x.abs() < 180.0 && (-330.0..-90.0).contains(&p.y);
        list.retain(|t| t.of == Thing::Person || !(roofed(t.at.truncate()) || t.of == Thing::Tree && plaza(t.at.truncate()) && (t.at.x * 0.137 + t.at.y * 0.071).fract().abs() < 0.8));
        list.extend(self.net.cars(land));
        // 広場とデッキの上の人
        let hall = Hall::new();
        let mut crowd = Spread::new();
        let mut stand = |p: DVec2, z: f64, i: usize| {
            if crowd.clear(p, 1.6) {
                crowd.add(p);
                list.push(Spot { of: Thing::Person, at: p.extend(z), angle: heading(DVec2::from_angle(pick(i, 74) * TAU)) });
            }
        };
        for (k, (r, z)) in [(&a.deck, DECK), (&a.upper, UPPER)].into_iter().chain(hall.floors().iter().map(|f| (&f.0, f.1))).chain([(&a.platform, PLATFORM)]).enumerate() {
            for (i, p) in deck::posts(r, 0.3, 3.0, |p| !blocked(p) && p.cmpgt(LO).all() && p.cmplt(HI).all()).into_iter().enumerate() {
                let n = i + k * 10_000;
                if pick(n, 71) < 0.16 {
                    stand(p + dvec2(pick(n, 72), pick(n, 73)) - 0.5, z, n);
                }
            }
        }
        for (k, w) in self.ways("highway", &["footway", "pedestrian", "path"]).filter(|w| high(w) == 0.0 && w.tag("tunnel").is_empty() && w.tag("footway").is_empty()).enumerate() {
            for (i, (p, d)) in steps(&w.line, 2.0).into_iter().enumerate() {
                let n = i + k * 1000 + 100_000;
                let q = p + d.perp() * (pick(n, 72) - 0.5) * 3.0;
                if pick(n, 71) < 0.12 && !blocked(q) && !matches!(land.roads.of(q), Some(Use::Carriage | Use::Crossing)) && q.cmpgt(LO).all() && q.cmplt(HI).all() {
                    stand(q, land.roads.z(q).unwrap_or(land.z(q)), n);
                }
            }
        }
        // 公園と広場の歩道に、低い庭園灯を並べる
        let post = s.ty(part("庭園灯", Part::Bollard, [160.0, 160.0, 900.0], None));
        let mut used = Spread::new();
        for w in self.ways("highway", &["footway", "pedestrian", "path"]).filter(|w| high(w) == 0.0 && w.tag("tunnel").is_empty() && w.tag("footway").is_empty()) {
            for (p, d) in steps(&w.line, 9.0) {
                let q = p + d.perp() * 1.9;
                if used.clear(q, 8.0) && !blocked(q) && !roofed(q) && land.roads.of(q).is_none() && q.cmpgt(LO).all() && q.cmplt(HI).all() {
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
        let within = |c: DVec2| c.cmpgt(LO).all() && c.cmplt(HI).all();
        let z = |p: DVec2| self.land.dem.z(p);
        const TINTS: [[u8; 3]; 5] = [[186, 182, 174], [168, 156, 140], [204, 202, 196], [150, 154, 158], [140, 130, 120]];
        let mut sets: Vec<(Soup, Soup)> = TINTS.iter().map(|_| Default::default()).collect();
        for (i, b) in all.iter().enumerate() {
            let c = center(&footprint(b));
            // 角が作る範囲に少しかかる建物も、外の建物として置く
            if within(c) || c.length() > FAR {
                continue;
            }
            let (low, high) = b.faces.iter().flat_map(|f| &f.rings[0]).fold((f64::MAX, f64::MIN), |(l, h), q| (l.min(q.z), h.max(q.z)));
            let own = &mut sets[(pick(i, 81) * TINTS.len() as f64) as usize];
            if high - low > 40.0 {
                let shell = shell::from_faces(&b.faces, &fit(Style { floor: 4.0, band: 2.9, ..RIBBON }, b.storeys, high - low), low, None);
                own.0.append(shell.wall);
                own.1.append(shell.top);
            } else {
                for f in &b.faces {
                    let n = super::soup::normal(&f.rings[0]).normalize_or_zero();
                    if n.z > -0.9 && f.side != gml::Side::Ground {
                        if n.z > 0.05 { &mut own.1 } else { &mut own.0 }.face(&f.rings, BASE);
                    }
                }
            }
        }
        let top = s.ty(plain("遠景 屋上", Role::Roof, RC, 14, [148, 148, 144], [0.0; 2]));
        for (c, (wall, roof)) in TINTS.iter().zip(&sets) {
            let id = s.ty(plain(&format!("遠景 外壁 {:02x}{:02x}{:02x}", c[0], c[1], c[2]), Role::Wall, RC, 14, *c, [0.0; 2]));
            for t in wall.tiles(220.0) {
                s.lump(id, &t, 0.0);
            }
            for t in roof.tiles(220.0) {
                s.lump(top, &t, 0.0);
            }
        }
        // 地面と道路
        let (mut ground, mut road) = (Soup::default(), Soup::default());
        const S: f64 = 41.0;
        let n = (FAR / S).ceil() as i32;
        for x in -n..n {
            for y in -n..n {
                let o = dvec2(x as f64, y as f64) * S;
                if within(o + S / 2.0) || (o + S / 2.0).length() > FAR + 30.0 {
                    continue;
                }
                ground.face(&[[o, o + dvec2(S, 0.0), o + S, o + dvec2(0.0, S)].map(|p| p.extend(z(p) - 0.25)).to_vec()], BASE);
            }
        }
        for r in lots {
            let c = center(&r[0].iter().map(|p| p.truncate()).collect::<Vec<_>>());
            if !within(c) && c.length() < FAR {
                let mut up: Vec<Vec<DVec3>> = r.iter().map(|r| r.iter().map(|p| p.truncate().extend(z(p.truncate()) - 0.05)).collect()).collect();
                // 上を向く順にそろえる
                if super::soup::normal(&up[0]).z < 0.0 {
                    up.iter_mut().for_each(|r| r.reverse());
                }
                road.face(&up, BASE);
            }
        }
        for (t, m) in [(plain("遠景 地面", Role::Site, RC, 14, [146, 143, 136], [0.0; 2]), &ground), (plain("遠景 道路", Role::Site, RC, 33, [84, 85, 88], [0.0; 2]), &road)] {
            let id = s.ty(t);
            for t in m.tiles(440.0) {
                s.lump(id, &t, 0.0);
            }
        }
    }

    /// 保存した視点：位置（m）、向きと仰角（度）、時刻やレンズ
    fn shots(&self, s: &mut Yard) {
        s.shot("上空から 南西", [-420.0, -520.0, 330.0], 52.0, -27.0, |s| (s.hour, s.lens, s.haze) = (13.5, 24.0, 0.15));
        s.shot("大阪駅の南口", [30.0, -240.0, 14.0], 118.0, 12.0, |s| (s.hour, s.lens, s.haze) = (13.0, 19.0, 0.4));
        s.shot("大屋根の下", [70.0, -45.0, 17.0], 200.0, 4.0, |s| (s.hour, s.lens, s.haze) = (12.0, 18.0, 0.2));
        s.shot("うめきたの芝生から", [-352.0, 128.0, 1.9], 14.0, 15.0, |s| (s.hour, s.lens, s.haze) = (14.5, 20.0, 0.4));
        s.shot("HEP FIVE の観覧車", [232.0, 205.0, 92.0], -44.0, -12.0, |s| (s.hour, s.lens, s.haze) = (14.0, 18.0, 0.3));
        // 外壁と屋根を隠して、躯体だけを見る視点
        s.hide = [Role::Wall, Role::Roof, Role::Curtain, Role::Ceiling, Role::Object].iter().map(|r| 1 << *r as u32).sum();
        s.shot("躯体 上空から", [-420.0, -520.0, 330.0], 52.0, -27.0, |s| (s.hour, s.lens, s.haze) = (13.5, 24.0, 0.1));
        s.shot("躯体 ナレッジプラザの吹き抜け", [-176.6, 333.4, 1.7], 240.0, 30.0, |s| (s.hour, s.lens, s.haze) = (12.0, 16.0, 0.0));
        // 外壁と天井だけを隠して、家具の並ぶ室内を見渡す視点
        s.hide = [Role::Wall, Role::Roof, Role::Curtain, Role::Ceiling].iter().map(|r| 1 << *r as u32).sum();
        s.shot("内装 上空から", [88.0, -72.0, 112.0], 8.0, -30.0, |s| (s.hour, s.lens, s.haze) = (15.5, 20.0, 0.0));
        s.hide = 0;
        s.shot("室内 ナレッジプラザ", [-176.6, 333.4, 1.7], 240.0, 30.0, |s| (s.hour, s.lens, s.haze, s.exposure) = (16.2, 13.0, 0.0, -0.5));
        s.shot("室内 ナレッジプラザの2階から", [-174.0, 310.5, 7.4], 134.0, 18.0, |s| (s.hour, s.lens, s.haze, s.exposure) = (16.2, 13.0, 0.0, -0.5));
        s.shot("室内 百貨店の売場", [175.0, 20.0, 18.4], 40.0, -6.0, |s| (s.hour, s.lens, s.haze) = (13.0, 16.0, 0.0));
        s.shot("室内 高層階の事務室", [181.2, -88.0, 113.9], 60.0, -5.0, |s| (s.hour, s.lens, s.haze) = (13.0, 15.0, 0.0));
        s.shot("室内 ファッションの店", [-150.0, 118.0, 13.3], 50.0, -6.0, |s| (s.hour, s.lens, s.haze) = (13.0, 15.0, 0.0));
        s.shot("室内 映画館", [175.0, -246.0, 43.8], -60.0, -6.0, |s| (s.hour, s.lens, s.haze) = (13.0, 15.0, 0.0));
        s.shot("夜景 上空から", [-420.0, -520.0, 330.0], 52.0, -27.0, |s| (s.hour, s.lens, s.haze, s.clouds, s.exposure, s.glow) = (18.6, 24.0, 0.2, 0.1, -1.3, 0.1));
        s.shot("夜景 大屋根の下", [70.0, -45.0, 17.0], 200.0, 4.0, |s| (s.hour, s.lens, s.haze, s.exposure, s.glow) = (19.0, 18.0, 0.1, -1.3, 0.1));
        s.shot("夜景 南口の交差点", [30.0, -240.0, 14.0], 118.0, 12.0, |s| (s.hour, s.lens, s.haze, s.exposure, s.glow) = (18.3, 19.0, 0.2, -1.3, 0.1));
        s.shot("夜景 HEP FIVE の観覧車", [232.0, 205.0, 92.0], -44.0, -12.0, |s| (s.hour, s.lens, s.haze, s.exposure, s.glow) = (18.6, 18.0, 0.2, -1.3, 0.1));
        s.shot("夜景 うめきたの芝生", [-352.0, 128.0, 1.9], 14.0, 15.0, |s| (s.hour, s.lens, s.haze, s.exposure, s.glow) = (18.2, 20.0, 0.2, -1.3, 0.1));
        s.shot("阪急前の交差点", [150.0, -150.0, 9.0], 62.0, 12.0, |s| (s.hour, s.lens, s.haze) = (13.0, 20.0, 0.4));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_choose_the_look() {
        assert!(look("グラングリーン大阪 北館", 0) != look("北館", 0));
        assert!(look("南館 ゲートタワー", 0) != look("南館", 0));
        assert!(KNOWN.iter().map(|k| k.1).chain(COMMON).all(|k| (1..=FINISHES.len()).contains(&(k.finish as usize))));
    }

    #[test]
    fn the_station_roof_rises_to_the_north() {
        let h = Hall::new();
        assert!((h.u.dot(h.v)).abs() < 0.02 && (h.size - dvec2(183.0, 99.9)).abs().max_element() < 1.0, "{}", h.size);
        let (metal, glass, steel) = h.roof();
        let cover = metal.seen_from_above() + glass.seen_from_above();
        // 南へ 3m 張り出した分を含む
        assert!((cover - h.size.x * (h.size.y + 3.0)).abs() < 5.0, "{cover}");
        assert!(steel.pos.iter().all(|p| p.z < HALL_Z.1 && p.z > 0.0));
    }

    #[test]
    fn the_wheel_stands_on_the_roof() {
        let (red, white) = WHEEL.build(45.3);
        let top = red.pos.iter().map(|p| p.z).fold(f64::MIN, f64::max);
        assert!((93.0..97.0).contains(&top) && white.pos.iter().all(|p| p.z > 44.0), "{top}");
        let bottom = red.pos.iter().map(|p| p.z).fold(f64::MAX, f64::min);
        assert!(bottom > 23.0, "{bottom}");
    }

    #[test]
    fn tracks_are_joined_straight_ahead() {
        let l = |v: &[(f64, f64)]| v.iter().map(|p| dvec2(p.0, p.1)).collect::<Vec<_>>();
        // 分岐では、まっすぐな線路につながる
        let j = joined(&[l(&[(0.0, 0.0), (100.0, 0.0)]), l(&[(200.0, 0.0), (100.0, 0.0)]), l(&[(100.0, 0.0), (180.0, 60.0)])]);
        assert_eq!(j.iter().map(|l| length(l).round()).collect::<Vec<_>>(), [200.0, 100.0]);
    }

    #[test]
    fn domes_cover_their_outline() {
        let ring: Vec<DVec2> = (0..24).map(|i| DVec2::from_angle(i as f64 / 24.0 * TAU) * 12.0).collect();
        let (mut roof, mut post) = (Soup::default(), Soup::default());
        dome(&ring, 1.0, &mut roof, &mut post);
        assert!((roof.seen_from_above() - crate::roof::area(&ring)).abs() < 0.5, "{}", roof.seen_from_above());
        assert!(!post.idx.is_empty() && roof.pos.iter().all(|p| (4.8..11.3).contains(&p.z)));
    }
}
