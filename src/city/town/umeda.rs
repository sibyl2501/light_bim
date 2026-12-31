//! 大阪・梅田の大阪駅の周辺。範囲、建物ごとの外観、大屋根、観覧車、視点を決める。
//!
//! 建物の外形は PLATEAU による。PLATEAU の測量より新しい建物と、道路の車線、線路、デッキは OpenStreetMap から作る。
//! 窓割り、外壁の色、看板、車、人は、実測ではなく、見た目が近くなるように選んだもの。

use crate::city::canopy;
use crate::city::common::{self, Area, Crowd, Gather, Set};
use crate::city::deck::{self, rings, within};
use crate::city::far::Far;
use crate::city::frame::{self, Void};
use crate::city::gml::{self, Rings, Use};
use crate::city::land::{Land, bounds, inside};
use crate::city::night::{Glow, Night};
use crate::city::osm::Way;
use crate::city::roads::{Net, steps, widen};
use crate::city::rooftop;
use crate::city::landmark::{self, Carved, Parts};
use crate::city::shell::{self, FINS, GLAZED, GRID, Look, RIBBON, Style};
use crate::city::river;
use crate::city::site::{Body3, METAL, Plan, SLAB, Skin, TILE, Yard, center, choose, mm, part, plain, skin, snap};
use crate::city::small::Maker;
use crate::city::soup::Soup;
use crate::city::source::Source;
use crate::city::station::{self, Hall, bar};
use crate::city::street::{self, Mood, Spread, Thing, pick};
use crate::city::train;
use crate::city::wheel::{self, WHEEL};
use crate::city::window::Stock;
use crate::city::interior::Fitter;
use crate::city::program::{self, Program};
use crate::city::{Frame, osm, tower};
use crate::doc::*;
use crate::geometry::{BASE, GLASS};
use crate::parts::Part;
use crate::region::{self, Region, Ring};
use anyhow::{Result, ensure};
use glam::{DVec2, DVec3, dvec2};
use std::path::Path;

/// 原点。大阪駅の北、ヨドバシ梅田の南の辺り。
pub const HERE: Frame = Frame { lat: 34.7030, lon: 135.4965 };
const SOURCE: &str = "3D都市モデル（Project PLATEAU）大阪市（2025年度）、地理院タイル（標高タイル）、© OpenStreetMap contributors（ODbL）を加工して作成。窓割り、外壁の色、看板などは推定";
/// 細かく作る範囲（m）
pub const LO: DVec2 = DVec2::new(-410.0, -410.0);
pub const HI: DVec2 = DVec2::new(410.0, 410.0);
/// 遠景として、外形だけを置く距離（m）
const FAR: f64 = 900.0;

/// 床の高さ（m）。歩行者デッキ、その上の階のデッキ、線路の高架、ホーム。
pub const DECK: f64 = 6.6;
const UPPER: f64 = 12.2;
const RAIL: f64 = 7.6;
const PLATFORM: f64 = 8.9;

/// 大阪駅前第1、第2、第4ビル。暗い灰色の細い格子に、窓が隙間なく並ぶ。第1ビルは、写真がないので同じとみなす。
pub const OFFICE: Skin = skin(14, [112, 111, 108], METAL, Style { floor: 3.8, ground: 6.0, bay: 1.6, pier: 0.3, band: 1.3, deep: 0.3, lift: 0.15, ..GRID });
/// ハービスOSAKA とハービスENT
pub const HARBIS: Skin = skin(31, [172, 170, 164], SLAB, Style { floor: 4.2, ground: 7.0, bay: 3.2, pier: 1.1, band: 1.7, ..GRID });

/// 名前の分かる建物の外観。名前の一部が合うものを、上から順に探す。
const KNOWN: &[(&str, Skin)] = &[
    ("グラングリーン", skin(6, [112, 121, 128], METAL, Style { floor: 4.3, bay: 3.2, pier: 0.25, band: 0.7, deep: 0.35, lift: 0.2, ..GLAZED })),
    ("南館 ゲート", skin(6, [108, 116, 122], METAL, Style { floor: 4.4, bay: 3.2, pier: 0.3, band: 0.7, deep: 0.45, lift: 0.18, ..GLAZED })),
    ("南館 サウス", skin(31, [170, 158, 144], SLAB, Style { floor: 4.2, bay: 3.6, pier: 0.9, band: 1.2, ..GRID })),
    ("ヨドバシ梅田タワー", skin(31, [186, 180, 170], SLAB, Style { floor: 3.4, bay: 3.4, pier: 0.8, band: 1.1, deep: 0.3, lift: 0.22, ..GRID })),
    ("ノースゲート", skin(6, [184, 190, 194], METAL, Style { floor: 4.3, bay: 3.2, pier: 0.3, band: 1.1, deep: 0.4, lift: 0.25, ..GLAZED })),
    ("サウスゲート", skin(31, [214, 213, 208], SLAB, Style { floor: 3.7, band: 1.7, lift: 0.4, gable: 46.0, ..RIBBON })),
    ("ツインタワーズ・ノース", skin(31, [200, 192, 178], SLAB, Style { floor: 4.3, bay: 3.2, pier: 0.7, band: 1.0, deep: 0.5, lift: 0.15, ..FINS })),
    ("ツインタワーズ・サウス", skin(6, [186, 198, 208], METAL, Style { floor: 4.4, bay: 1.8, pier: 0.32, band: 0.9, deep: 0.45, lift: 0.1, ..GLAZED })),
    ("阪急グランドビル", skin(31, [190, 182, 170], SLAB, Style { bay: 3.0, pier: 1.0, band: 1.4, ..GRID })),
    ("HEP FIVE", skin(22, [206, 202, 194], METAL, Style { floor: 4.6, ground: 6.0, band: 3.7, lift: 0.22, ..RIBBON })),
    ("HEP NAVIO", skin(22, [150, 151, 154], METAL, Style { floor: 4.6, ground: 6.0, band: 3.5, lift: 0.25, ..RIBBON })),
    ("大阪富国生命", skin(6, [158, 172, 182], METAL, Style { bay: 1.8, pier: 0.1, band: 0.3, ..GLAZED })),
    ("大阪駅前第", OFFICE),
    ("ヒルトン", skin(31, [226, 226, 222], SLAB, Style { floor: 3.4, ground: 6.0, band: 1.9, lift: 0.35, ..RIBBON })),
    ("ハービス", HARBIS),
    ("イノゲート", skin(6, [206, 210, 212], METAL, Style { floor: 4.4, bay: 3.2, pier: 0.2, band: 1.2, deep: 0.3, lift: 0.35, ..GLAZED })),
    ("JPタワー", skin(6, [180, 188, 194], METAL, Style { floor: 4.4, bay: 3.2, pier: 0.35, band: 0.8, deep: 0.5, lift: 0.2, ..GLAZED })),
    ("大阪第一生命", skin(31, [148, 147, 144], SLAB, Style { floor: 3.9, ground: 6.0, band: 2.0, lift: 0.3, ..RIBBON })),
    ("NTTドコモ", skin(6, [96, 108, 120], METAL, Style { floor: 4.2, bay: 1.7, pier: 0.16, band: 0.9, deep: 0.3, lift: 0.12, ..GLAZED })),
    ("DTタワー", skin(6, [96, 108, 120], METAL, Style { floor: 4.2, bay: 1.7, pier: 0.16, band: 0.6, deep: 0.45, lift: 0.12, ..GLAZED })),
    ("OIT", skin(6, [186, 196, 202], METAL, GLAZED)),
    ("JRE梅田スクエア", skin(14, [136, 138, 138], METAL, Style { floor: 4.0, band: 1.5, lift: 0.4, ..RIBBON })),
    ("ヤンマー", skin(6, [150, 164, 160], METAL, GLAZED)),
    ("EST", skin(22, [176, 170, 162], METAL, RIBBON)),
    ("大阪梅田", skin(31, [176, 164, 146], SLAB, Style { floor: 5.0, ground: 6.0, bay: 5.0, pier: 1.2, band: 1.8, ..GRID })),
    ("ヨドバシ", skin(1, [170, 173, 175], METAL, Style { floor: 5.0, ground: 7.0, bay: 1.5, pier: 0.9, band: 3.4, deep: 0.35, lift: 0.12, ..GRID })),
    // グランフロント大阪。白い縦の材と、薄い緑のガラス
    ("北館", skin(6, [208, 212, 210], METAL, Style { floor: 4.3, bay: 1.8, pier: 0.18, band: 0.9, deep: 0.45, lift: 0.12, ..GLAZED })),
    ("南館", skin(6, [208, 212, 210], METAL, Style { floor: 4.3, bay: 1.8, pier: 0.18, band: 0.9, deep: 0.45, lift: 0.12, ..GLAZED })),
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
    choose(KNOWN, &COMMON, name, i)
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

/// 地上のデッキに当たる歩道か
fn aloft(w: &Way) -> bool {
    matches!(w.tag("highway"), "footway" | "pedestrian" | "corridor") && w.layer() >= 1.0 && matches!(w.tag("bridge"), "yes" | "covered")
}

impl Above {
    /// 地図の線から、デッキ、高架の線路とホーム、高架の道路の範囲を求める
    fn new(ways: &[Way], net: &Net) -> Above {
        let near = |p: &DVec2| p.x.abs() < 460.0 && p.y.abs() < 460.0;
        let floor = |low: f64, top: f64| {
            let of = |w: &&Way| (low..top).contains(&w.layer()) && w.line.iter().any(near);
            let mut list: Vec<Ring> = ways.iter().filter(of).filter(|w| w.tag("man_made") == "bridge").filter_map(|w| w.ring()).map(|r| mm(&r)).collect();
            list.extend(ways.iter().filter(of).filter(|w| aloft(w)).flat_map(|w| widen(&w.line, w.num("width").unwrap_or(4.0) / 2.0)));
            region::union(&list)
        };
        let up = |w: &&Way| w.tag("railway") == "rail" && w.tag("tunnel").is_empty() && (w.layer() >= 1.0 || !w.tag("bridge").is_empty()) && w.line.iter().any(near);
        let tracks: Vec<Vec<DVec2>> = ways.iter().filter(up).map(|w| w.line.clone()).collect();
        let stand: Vec<Ring> = ways.iter().filter(|w| w.tag("railway") == "platform" && w.layer() >= 1.0).filter_map(|w| w.ring()).map(|r| mm(&r)).collect();
        let mut rail: Vec<Ring> = tracks.iter().flat_map(|l| widen(l, 3.1)).collect();
        rail.extend(stand.iter().cloned());
        let road: Vec<Ring> = net.roads.iter().filter(|r| r.layer > 0).flat_map(|r| widen(&r.line, r.half + 0.8)).collect();
        Above { deck: floor(1.0, 2.0), upper: floor(2.0, 9.0), rail: region::union(&rail), tracks, platform: region::union(&stand), road: region::union(&road) }
    }
}

/// 2つの出典の建物をまとめる
fn plans(city: &[gml::Building], map: &osm::Map, above: &Above, guests: &[Vec<DVec2>], land: &Land) -> Vec<Plan> {
    let within = |c: DVec2| c.cmpgt(LO).all() && c.cmplt(HI).all();
    let mut out = Gather::new();
    let floors: Vec<Region> = [&above.deck, &above.upper, &above.rail].into_iter().flatten().cloned().collect();
    let roofs: Vec<Region> = region::union(&map.ways.iter().filter(|w| w.tag("building") == "roof").filter_map(|w| w.ring()).map(|r| mm(&r)).collect::<Vec<_>>());
    let share = |r: &Ring, list: &[Region]| {
        let own = [Region { outline: r.clone(), holes: vec![] }];
        region::meet(&own, list).iter().map(Region::area).sum::<f64>() / region::size(r).max(1.0)
    };
    for (i, b) in city.iter().enumerate() {
        let outline = b.footprint();
        if !within(center(&outline)) || GONE.iter().any(|p| inside(dvec2(p.0, p.1), &outline)) {
            continue;
        }
        let top = b.faces.iter().flat_map(|f| &f.rings[0]).map(|p| p.z).fold(f64::MIN, f64::max);
        let ring = mm(&outline);
        // デッキ、ホームの上屋、柱だけの屋根が、箱として入っている。これらは別に作る。
        if (top < 20.0 && share(&ring, &floors) > 0.5 && area(&ring) < 9000.0) || (top < 9.0 && share(&ring, &roofs) > 0.5) || area(&ring) < 12.0 {
            continue;
        }
        // 観覧車は別に作る
        let faces = b.faces.iter().filter(|f| !WHEEL.covers(f)).cloned().collect();
        out.add(Plan { skin: look(&b.name, i), name: b.name.clone(), storeys: b.storeys, usage: b.usage, outline, body: Body3::Faces(faces) });
    }
    let known = out.list.len();
    for (i, b) in map.buildings.iter().enumerate() {
        if !within(center(&b.outline)) || crate::roof::area(&b.outline) < 25.0 || SPECIAL.iter().any(|n| b.name.replace("大阪駅前", "").contains(n)) {
            continue;
        }
        let ring = mm(&b.outline);
        // 大屋根は canopy で作る。大きな山の真下を含む輪郭が、普通の建物としても入っている。
        if inside(canopy::arch(), &b.outline) || guests.iter().any(|g| region::overlap(&ring, &mm(g)) > region::size(&ring) * 0.3) {
            continue;
        }
        if out.covers(b, 0..known, look) || share(&ring, &floors) > 0.6 {
            continue;
        }
        let z = b.outline.iter().map(|p| land.z(*p)).fold(f64::MAX, f64::min);
        out.list.push(Plan { skin: look(&b.name, i + 5000), name: b.name.clone(), storeys: b.storeys, usage: 0, outline: b.outline.clone(), body: Body3::Raised(b.holes.clone(), (z - 0.5, z + b.tall())) });
    }
    out.list
}

/// 部分ごとの高さから、個別に作る建物。名前の一部で探すが、「大阪駅前第4ビル」などは大阪駅に含めない。
const SPECIAL: [&str; 5] = ["JPタワー大阪", "ツインタワーズ・サウス", "大阪駅", "南館 ゲートタワー", "南館 サウスタワー"];

/// 大阪梅田ツインタワーズ・サウス。base は、高層部のある西の街区の輪郭と高さ、others は同じ建物のほかの低層部。
/// 高層部は、北の角だけが小さく欠けた直方体。縦横の比と欠けの大きさは、竹中工務店の資料（国土交通省 サステナブル建築物等先導事業の
/// 完了プロジェクト紹介、10ページ）の基準階の図から、縮尺は無柱の事務室の面積（日建連表彰2023の資料にある 3,500m²）から求めた。
/// 点は、街区の西の角からの距離（m）。1つ目が線路に平行な向き、2つ目が奥へ向かう向き。
const TOWER: [(f64, f64); 6] = [(2.0, 1.7), (85.5, 1.7), (85.5, 6.5), (97.6, 6.5), (97.6, 51.7), (2.0, 51.7)];

fn hanshin(base: &Plan, others: &[Plan]) -> Vec<Plan> {
    let Body3::Raised(_, (foot, _)) = base.body else { return vec![] };
    // 北西の壁に沿った向きを u、奥へ向かう向きを v とする。原点は街区の西の角。
    let r = &base.outline;
    let west = r.iter().copied().min_by(|a, b| a.x.total_cmp(&b.x)).unwrap_or_default();
    let u = r.iter().map(|p| *p - west).max_by(|a, b| (a.y + a.x * 0.6).total_cmp(&(b.y + b.x * 0.6))).unwrap_or(DVec2::X).normalize();
    let at = |x: f64, y: f64| west + u * x - u.perp() * y;
    let plan = |name: &str, outline: Vec<DVec2>, z: (f64, f64)| Plan { name: format!("ツインタワーズ・サウス{name}"), storeys: 0, usage: 0, outline, skin: base.skin, body: Body3::Raised(vec![], (foot + z.0, foot + z.1)) };
    let ring = |list: &[(f64, f64)]| list.iter().rev().map(|p| at(p.0, p.1)).collect::<Vec<_>>();
    let mut out = vec![
        plan("", ring(&TOWER), (0.0, 188.9)),
        plan(" 低層", r.clone(), (0.0, 49.5)),
    ];
    // 低層部の上の、外周から下がった階。上は庭園になっている。
    let whole: Vec<_> = others.iter().filter(|p| p.name.starts_with("ツインタワーズ・サウス")).map(|p| &p.outline).chain([r]).map(|r| mm(r)).collect();
    let back = region::grow(&region::union(&whole), -8000.0).into_iter().max_by(|a, b| a.area().total_cmp(&b.area()));
    out.extend(back.map(|b| plan(" 11階", rings(&b).remove(0), (48.0, 62.0))));
    out
}

/// 部分ごとに、範囲と高さの分かっている建物。at を含む輪郭のうち、いちばん小さいものを使う。建物全体の輪郭にも、いちばん高い部分の高さが付いているため。
fn towers(ways: &[Way], land: &Land) -> Vec<Plan> {
    let find = |at: (f64, f64), levels: &str| {
        let list = ways.iter().filter(|w| !w.tag("building:part").is_empty() || !w.tag("building").is_empty()).filter(|w| w.tag("building:levels") == levels || w.tag("height") == levels);
        list.filter_map(|w| w.ring()).filter(|r| inside(dvec2(at.0, at.1), r)).min_by(|a, b| crate::roof::area(a).abs().total_cmp(&crate::roof::area(b).abs()))
    };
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
            Some(Plan { skin: look(name, 0), name: name.into(), storeys: 0, usage: 0, outline, body: Body3::Raised(vec![], (if z0 == 0.0 { z - 0.5 } else { z + z0 }, z + z1)) })
        })
        .collect();
    if let Some(i) = out.iter().position(|p| p.name == "ツインタワーズ・サウス") {
        let p = out.swap_remove(i);
        out.extend(hanshin(&p, &out));
    }
    out
}

/// 高層部の壁の上端に付ける、光の帯
fn crown(night: &mut Night, p: &Plan, high: f64) {
    match &p.body {
        Body3::Faces(f) => {
            let tops: Vec<(f64, Vec<DVec2>)> = f.iter().filter(|f| crate::city::soup::normal(&f.rings[0]).normalize_or_zero().z > 0.95).map(|f| (f.rings[0][0].z, f.rings[0].iter().map(|q| q.truncate()).collect())).collect();
            for f in f.iter().filter(|f| width(f) > 3.0) {
                let r = &f.rings[0];
                let n = crate::city::soup::normal(r).normalize_or_zero();
                let top = r.iter().map(|q| q.z).fold(f64::MIN, f64::max);
                if n.z.abs() < 0.05 && top > high - 16.0 && span_of(f) > 12.0 {
                    let at = r.iter().filter(|q| q.z > top - 0.3).map(|q| q.truncate()).collect::<Vec<_>>();
                    let u = n.truncate().perp();
                    let (lo, hi) = at.iter().fold((f64::MAX, f64::MIN), |(l, h), q| (l.min(q.dot(u)), h.max(q.dot(u))));
                    let foot = n.truncate() * at[0].dot(n.truncate());
                    // 向かいに同じ高さの屋根がある壁は、光庭の内側なので付けない
                    let mid = foot + u * (lo + hi) / 2.0;
                    let court = (1..=20).any(|k| tops.iter().any(|t| t.0 > top - 3.0 && inside(mid + n.truncate() * k as f64 * 2.0, &t.1)));
                    if hi - lo > 2.0 && !court {
                        night.of(Glow::White).block(foot.extend(top - 1.2), u, DVec3::new(lo + 0.2, -0.75, 0.0), DVec3::new(hi - 0.2, -0.62, 0.45), BASE);
                    }
                }
            }
        }
        Body3::Raised(_, z) if z.1 > high - 16.0 => night.band(Glow::White, &p.outline, (z.1 - 1.2, z.1 - 0.75), 0.7, |_, _| true),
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

/// 街並み全体を out に作る。single があれば、代わりに主要な建物を1棟ずつ out のフォルダに作る。
pub fn command(dir: &Path, out: &Path, single: Option<&str>, dxf: bool) -> Result<()> {
    ensure!(single.is_some() || !out.exists(), "{} がすでにある", out.display());
    let time = std::time::Instant::now();
    let source = Source::load(&[dir], HERE)?;
    if let Some(only) = single {
        return raise(&source, true, |town| town.towers(out, only, dxf))?;
    }
    let mut doc = common::create(out, HERE, SOURCE, &[("T.P. -2m", -2000.0), ("歩行者デッキ", DECK * 1000.0)])?;
    let items = items(&mut doc, &source, true, &mut Stock::default())?;
    doc.commit("梅田の街並みを配置", items);
    common::finish(doc, out, time)
}

/// 街並みの部材。alone でなければ、遠景を作らず、隣の範囲の建物が入り込む所に道路や木を置かない。
pub fn items(doc: &mut Doc, source: &Source, alone: bool, stock: &mut Stock) -> Result<crate::build::Items> {
    raise(source, alone, |town| town.compose(doc, &source.city.buildings, &source.city.lots, alone, stock))
}

/// 建物、道路、地面を求めて、make に渡す
fn raise<T>(source: &Source, alone: bool, make: impl FnOnce(&Town) -> T) -> Result<T> {
    let Source { city, map, .. } = source;
    let net = Net::new(&map.ways, &city.lots);
    let above = Above::new(&map.ways, &net);
    let guests = if alone { vec![] } else { common::guests(&city.buildings, LO, HI) };
    // 道路を決める前に、建物の輪郭が要る。地面の高さは標高データだけで決める。
    let bare = Land::new(source.dem()?, vec![], LO, HI);
    let mut plans = plans(&city.buildings, map, &above, &guests, &bare);
    plans.extend(towers(&map.ways, &bare));
    let solid: Vec<Ring> = plans.iter().filter(|p| !p.name.ends_with("道路の上")).map(|p| mm(&p.outline)).chain(guests.iter().map(|r| mm(r))).collect();
    let paved = net.paved(&city.lots, &solid, LO, HI, false);
    let land = Land::new(bare.dem, paved, LO, HI);
    println!("梅田  建物 {}  道路の面 {}", plans.len(), land.roads.list.len());
    Ok(make(&Town { area: Area { land: &land, net: &net, plans: &plans, map, taken: &guests }, above: &above }))
}

/// 1棟として扱う建物の組と、その階の構成
struct Block<'a> {
    set: Set<'a>,
    /// 2階から上の床の高さ（m）
    levels: Vec<f64>,
    uses: Vec<crate::city::plan::Use>,
    known: Option<&'static Program>,
}

struct Town<'a> {
    area: Area<'a>,
    above: &'a Above,
}

impl Town<'_> {
    /// 街並みの部材をすべて作る
    fn compose(&self, doc: &mut Doc, all: &[gml::Building], lots: &[Rings], alone: bool, stock: &mut Stock) -> crate::build::Items {
        let mut s = Yard::new(doc, "梅田", HERE);
        let mut night = Night::default();
        self.ground(&mut s);
        self.greens(&mut s, &mut night);
        self.buildings(&mut s, &mut night, stock);
        self.station(&mut s, &mut night);
        self.decks(&mut s, &mut night);
        wheel::build(&mut s, &mut night);
        self.life(&mut s, &mut night);
        common::lights(&mut s, &night);
        if alone {
            self.distance(&mut s, all, lots);
        }
        self.shots(&mut s);
        s.b.items
    }

    /// 地面、車道と歩道、白線
    fn ground(&self, s: &mut Yard) {
        let land = self.area.land;
        self.area.ground(s, &land.ground(|_| false).0, &land.base(), [[150, 146, 138], [152, 144, 132]]);
    }

    /// 芝生、植え込み、水面、公園の木
    fn greens(&self, s: &mut Yard, night: &mut Night) {
        use Material::Panel as PN;
        let solid: Vec<Region> = region::union(&self.area.plans.iter().map(|p| mm(&p.outline)).collect::<Vec<_>>());
        let open = |list: Vec<Ring>| region::minus(&region::union(&list), &solid);
        let of = |k: &str, v: &[&str]| self.area.ways(k, v).filter_map(|w| w.ring()).map(|r| mm(&r)).collect::<Vec<_>>();
        let mut grass = of("landuse", &["grass", "forest", "village_green"]);
        grass.extend(of("natural", &["grassland", "wood", "shrubbery", "scrub"]));
        let water = open(of("natural", &["water"]));
        let grass = region::minus(&open(grass), &water);
        let id = s.ty(plain("芝生", Role::Site, PN, 11, [96, 116, 62], METAL));
        s.spread(id, &river::drape(self.area.land, &grass, 0.10));
        let id = s.ty(plain("公園の水面", Role::Site, PN, 35, [46, 66, 68], METAL));
        s.spread(id, &river::drape(self.area.land, &water, 0.08));
        // 水面の縁を照らす、細い光
        for w in &water {
            night.edge(Glow::White, std::slice::from_ref(w), self.area.land.z(center(&rings(w)[0])) + 0.1, |p| p.abs().max_element() > 408.0);
        }
        let wood = [("公園の木 高さ7m", 5000.0, 7000.0), ("公園の木 高さ9m", 6200.0, 9000.0), ("公園の木 高さ5.5m", 4200.0, 5500.0)].map(|(n, w, h)| s.ty(part(n, Part::Tree, [w, w, h], None)));
        let blocked = self.area.blocked();
        let mut used = Spread::new();
        for p in &self.area.map.trees {
            used.add(*p);
        }
        let mut n = 0;
        let free = |p: DVec2| !blocked(p) && !blocked(p + 2.0) && !blocked(p - 2.0) && self.area.inner(p);
        self.area.grove(s, wood, (600.0, 7.0), &mut used, &mut n, free);
        // 並木と生け垣は、線に沿って並べる
        for w in self.area.ways("natural", &["tree_row"]) {
            for (p, _) in steps(&w.line, 6.5) {
                if used.clear(p, 3.0) && !blocked(p) {
                    used.add(p);
                    s.b.object(wood[1], (p.extend(self.area.land.roads.z(p).unwrap_or(self.area.land.z(p))) * 1000.0).round(), snap(pick(n, 36) * 360.0, 45.0));
                }
            }
        }
        let hedge = s.ty(part("植え込み", Part::Hedge, [2100.0, 700.0, 900.0], None));
        for w in self.area.ways("barrier", &["hedge"]) {
            for (p, d) in steps(&w.line, 2.0) {
                s.b.object(hedge, (p.extend(self.area.land.roads.z(p).unwrap_or(self.area.land.z(p))) * 1000.0).round(), snap(d.to_angle().to_degrees(), 5.0));
            }
        }
    }

    /// 建物を組に分け、階の高さと用途を決める
    fn blocks(&self) -> Vec<Block<'_>> {
        let team = |p: &Plan| TEAMS.iter().copied().find(|n| p.name.starts_with(n) && !p.name.starts_with("大阪駅前"));
        common::sets(self.area.plans, team).into_iter().map(|set| {
            // 調べた建物では、実際の階の数に合わせる
            let known = program::find(&set.main.name);
            let (levels, uses) = known.map_or_else(|| {
                let z = shell::levels(&set.style, set.foot, set.high);
                let u = program::usual(&set.main.name, set.size, z.len() + 1, set.seed);
                (z, u)
            }, |p| p.stack(set.foot, set.high));
            Block { set, levels, uses, known }
        }).collect()
    }

    /// 躯体の範囲と階、吹き抜け、用途
    fn body(&self, b: Block) -> frame::Body {
        let within = |at: DVec2| b.set.of.iter().any(|p| inside(at, &p.outline));
        let mut voids: Vec<Void> = VOIDS.iter().filter(|v| within(v.1.into())).map(|v| Void { at: DVec2::from(v.1) * 1000.0, size: DVec2::from(v.2) * 1000.0, floors: v.3, sky: v.4, gate: false }).collect();
        // 時空の広場から、ノースゲートビルディングを北へ抜ける開口
        for (at, size, floors) in Hall::new().gates() {
            if within(at) && b.levels.len() > 7 {
                voids.push(Void { at: at * 1000.0, size: size * 1000.0, floors, sky: false, gate: true });
            }
        }
        frame::Body { voids, zones: b.known.map_or(vec![], |p| p.zones()), ..b.set.body(self.area.land, &b.levels, b.uses) }
    }

    /// 主要な建物を、1棟ずつのファイルと図面にする。only があれば、名前にその言葉を含む建物だけを作る。
    fn towers(&self, dir: &Path, only: &str, dxf: bool) -> Result<()> {
        std::fs::create_dir_all(dir)?;
        let mut best: std::collections::BTreeMap<&str, Block> = Default::default();
        for b in self.blocks() {
            let Some(p) = b.known.filter(|p| p.title.contains(only)) else { continue };
            if best.get(p.title).is_none_or(|a| a.set.size < b.set.size) {
                best.insert(p.title, b);
            }
        }
        ensure!(!best.is_empty(), "「{only}」という建物はない");
        let mut lots: Vec<tower::Lot> = best.into_iter().map(|(title, b)| {
            let (main, foot) = (b.set.main, b.set.foot);
            let body = self.body(b);
            // 高さによって外観が違う建物では、階ごとに、その高さの外壁を付ける
            let parts = Parts::of(&main.name, foot);
            let skins = body.floors.iter().map(|z| parts.storey(center(&main.outline), z / 1000.0 + 2.5).unwrap_or(main.skin)).collect();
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
    fn buildings(&self, s: &mut Yard, night: &mut Night, stock: &mut Stock) {
        use Material::Concrete as RC;
        let top = s.ty(plain("屋上", Role::Roof, RC, 14, [150, 150, 146], METAL));
        let mut total = frame::Count::default();
        let mut fitter = Fitter::default();
        let mut small = Maker::new(self.area.land, self.area.plans, true, stock);
        let mut roof = rooftop::Maker::default();
        for block in self.blocks() {
            let set = &block.set;
            let (of, main, foot, high, seed) = (&set.of, set.main, set.foot, set.high, set.seed);
            // 小さな建物と低い建物には、躯体を作らない
            let framed = set.size > 60.0 && !block.levels.is_empty();
            let known = block.known.is_some() || KNOWN.iter().any(|k| main.name.contains(k.0));
            let little = of.len() == 1 && small.takes(main, high - foot, known);
            if little {
                let i = self.area.plans.iter().position(|p| std::ptr::eq(p, main)).expect("一覧にある建物");
                small.build(s, i, foot, &block.levels, framed, top);
            } else {
                for p in of {
                    self.shell(s, p, &set.style_of(p), foot, top, framed.then_some(&block.levels[..]));
                    landmark::extras(s, &p.name, &p.outline, foot, p.span().1);
                    set.shopfront(night, self.area.land, p);
                }
            }
            if high - foot > 60.0 {
                // 上から 18m の間にある屋根のうち、いちばん広いものの角に付ける
                let tops = of.iter().flat_map(|p| p.prisms().into_iter().map(|q| (if matches!(p.body, Body3::Faces(_)) { q.z.1 / 1000.0 - shell::PARAPET.1 } else { q.z.1 / 1000.0 }, q)));
                if let Some((z, q)) = tops.filter(|t| t.0 > high - 18.0).max_by(|a, b| region::size(&a.1.ring).total_cmp(&region::size(&b.1.ring))) {
                    night.beacons(&region::points(&q.ring).into_iter().map(|p| p / 1000.0).collect::<Vec<_>>(), z);
                }
                // 写真にある、屋上の縁に沿った光。一部の高層ビルに付ける。
                if !main.name.is_empty() && pick(seed, 96) < 0.45 || main.name.contains("サウスゲート") {
                    of.iter().for_each(|q| crown(night, q, high));
                }
            }
            if !framed && !little {
                small.crest(s, set, None);
            }
            if framed {
                let (site, whole) = (rooftop::Site::of(set), set.clone());
                let body = self.body(block);
                let (n, bones) = frame::build(s, &body);
                if !little {
                    let bare = roof.build(s, night, &site, &body, bones.as_ref());
                    small.crest(s, &whole, Some(bare));
                }
                if let Some(b) = &bones {
                    fitter.fit(s, &body, b);
                    fitter.people.extend(crate::city::plaza::build(s, &body, b));
                }
                total += n;
            }
        }
        let (shapes, faces) = fitter.weight();
        println!("内装  区画 {}  家具 {}  人 {}  立体 {shapes}  三角形 {:.1}百万", fitter.bays, fitter.pieces, fitter.people.len(), faces as f64 / 1e6);
        s.things(&fitter.people);
        println!("{total}");
        small.finish(s);
        println!("屋上 {}  設備 {}", roof.roofs, roof.units);
    }

    /// 1棟の外壁と屋上。foot は、低層部などを合わせた建物全体の足元の高さ。
    fn shell(&self, s: &mut Yard, p: &Plan, style: &Style, foot: f64, top: Id, open: Option<&[f64]>) {
        let angle = shell::axis(&p.outline);
        let cut = Carved::of(&p.name, &p.outline, foot);
        let look = Look { style: *style, parts: Parts::of(&p.name, foot), cut: cut.as_ref(), plain: open.is_some(), clear: true };
        let shell = match &p.body {
            Body3::Faces(f) => {
                let mut list: Vec<gml::Face> = f.clone();
                if p.name.contains("ノースゲート") {
                    list = Hall::new().open(list);
                }
                // ガラスの屋根になっている所は、屋上の面に穴をあける
                for (_, at, size, ..) in VOIDS.iter().filter(|v| v.4) {
                    let (c, h, a) = (DVec2::from(*at), DVec2::from(*size) / 2.0, DVec2::from_angle(angle));
                    for f in list.iter_mut().filter(|f| crate::city::soup::normal(&f.rings[0]).normalize_or_zero().z > 0.95) {
                        if inside(c, &f.rings[0].iter().map(|q| q.truncate()).collect::<Vec<_>>()) {
                            let z = f.rings[0][0].z;
                            f.rings.push([(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|q| (c + a.rotate(h * dvec2(q.0, q.1))).extend(z)).to_vec());
                        }
                    }
                }
                let mut b = shell::dressed(&list, &look, p.span().0, open);
                if inside(WHEEL.c.truncate(), &p.outline) {
                    wheel::patch(&mut b.top);
                }
                b
            }
            Body3::Raised(holes, z) => shell::raised(&p.outline, holes, &look, *z, open),
            Body3::Brick(_) => return,
        };
        common::clad(s, self.area.land, p, &shell, cut.as_ref(), foot, top);
    }

    /// 線路の高架、ホーム、大屋根、電車
    fn station(&self, s: &mut Yard, night: &mut Night) {
        use Material::{Concrete as RC, Panel as PN, Steel as ST};
        let hall = Hall::new();
        let ring = hall.ring();
        let a = self.above;
        let blocked = self.area.blocked();
        let range = [Region { outline: mm(&[LO, dvec2(HI.x, LO.y), HI, dvec2(LO.x, HI.y)]), holes: vec![] }];
        let solid: Vec<Region> = region::union(&self.area.plans.iter().map(|p| mm(&p.outline)).collect::<Vec<_>>());
        let rail = region::minus(&region::meet(&a.rail, &range), &solid);
        let (mut slab, mut wall) = (Soup::default(), Soup::default());
        deck::slab(&mut slab, &rail, RAIL, 1.3);
        deck::guard(&mut wall, &rail, RAIL, 1.4, 0.22, |p| blocked(p) || inside(p, &ring));
        // 高架の下は店舗。道路の通る所は空けて、柱を立てる。
        let mut streets: Vec<Ring> = self.area.net.roads.iter().filter(|r| r.layer == 0).flat_map(|r| widen(&r.line, r.half + 4.0)).collect();
        streets.extend(self.area.land.roads.list.iter().map(|r| mm(&r.1[0].iter().map(|p| p.truncate()).collect::<Vec<_>>())));
        let streets = region::union(&streets);
        let shops = region::minus(&rail, &streets);
        let look = Style { floor: 6.0, ground: 6.0, bay: 5.0, pier: 0.9, band: 1.4, deep: 0.3, lift: 0.25, ..GRID };
        for r in shops.iter().filter(|r| r.area() > 6e6) {
            let mut r = rings(r);
            let o = r.remove(0);
            wall.append(shell::from_outline(&o, &r, &look, (-0.8, RAIL - 1.3), None).wall);
        }
        let axis = hall.u.to_angle();
        let land = self.area.land;
        for p in deck::posts(&region::meet(&rail, &streets), axis, 9.0, |p| land.roads.of(p) == Some(Use::Walk)) {
            wall.column(p.extend(land.z(p)), 0.55, RAIL - 1.3 - land.z(p), BASE);
        }
        let mut put = |t: Type, m: &Soup| {
            let id = s.ty(t);
            s.spread(id, m);
        };
        put(plain("高架の床", Role::Floor, RC, 2, [150, 148, 142], METAL), &slab);
        put(plain("高架の壁", Role::Wall, RC, 2, [172, 168, 160], METAL), &wall);
        // 線路
        let (mut bed, mut iron) = (Soup::default(), Soup::default());
        let seen = |p: DVec2| self.area.inner(p) && !blocked(p);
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
        put(plain("線路の道床", Role::Site, RC, 32, [112, 102, 92], METAL), &bed);
        put(plain("レール", Role::Object, ST, 39, [150, 140, 130], METAL), &iron);
        // ホームと、大屋根の外の上屋
        let mut floor = Soup::default();
        let stand = region::minus(&region::meet(&a.platform, &range), &solid);
        deck::slab(&mut floor, &stand, PLATFORM, 1.2);
        // 点字ブロックの黄色い線と、縁の白い線
        let (mut yellow, mut edge) = (Soup::default(), Soup::default());
        deck::guard(&mut yellow, &region::grow(&stand, -1100.0), PLATFORM, 0.012, 0.3, |_| false);
        deck::guard(&mut edge, &region::grow(&stand, -60.0), PLATFORM, 0.012, 0.12, |_| false);
        put(plain("ホームの点字ブロック", Role::Site, PN, 1, [226, 186, 48], METAL), &yellow);
        put(plain("道路 白線", Role::Site, PN, 1, [222, 222, 218], METAL), &edge);
        put(plain("ホームの床", Role::Floor, RC, 34, [168, 164, 156], [300.0, 300.0]), &floor);
        station::build(s, night, &stand, PLATFORM, &blocked);
        let free = |p: DVec2| self.area.inner(p) && !blocked(p) && within(p, &a.rail);
        train::build(s, &a.tracks, RAIL, free);
    }

    /// 歩行者デッキ、階段、道路の高架、柱だけの屋根、うめきた公園の大屋根
    fn decks(&self, s: &mut Yard, night: &mut Night) {
        use Material::{Concrete as RC, Panel as PN, Steel as ST};
        let blocked = self.area.blocked();
        let range = [Region { outline: mm(&[LO, dvec2(HI.x, LO.y), HI, dvec2(LO.x, HI.y)]), holes: vec![] }];
        let solid: Vec<Region> = region::union(&self.area.plans.iter().map(|p| mm(&p.outline)).collect::<Vec<_>>());
        let a = self.above;
        let (mut floor, mut rail, mut post, mut step) = (Soup::default(), Soup::default(), Soup::default(), Soup::default());
        let land = self.area.land;
        // 階段の、デッキにつながる端を調べる
        let ends: Vec<(DVec2, f64)> = self.area.map.ways.iter().filter(|w| aloft(w)).flat_map(|w| w.line.iter().map(|p| (*p, if w.layer() >= 2.0 { UPPER } else { DECK }))).collect();
        let low: Vec<DVec2> = self.area.map.ways.iter().filter(|w| !w.tag("highway").is_empty() && w.tag("highway") != "steps" && w.layer() == 0.0 && w.tag("tunnel").is_empty()).flat_map(|w| w.line.clone()).collect();
        let under: Vec<DVec2> = self.area.map.ways.iter().filter(|w| !w.tag("highway").is_empty() && (w.layer() < 0.0 || w.tag("level").starts_with('-'))).flat_map(|w| w.line.clone()).collect();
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
        for w in self.area.ways("highway", &["steps"]).filter(|w| w.line.len() >= 2 && w.tag("tunnel").is_empty() && w.layer() >= 0.0) {
            let (p, q) = (w.line[0], w.line[w.line.len() - 1]);
            let (Some(z0), Some(z1)) = (on(p), on(q)) else { continue };
            // 段差の小さい外構の階段は作らず、地面の傾きで表す
            if (z1 - z0).abs() < 2.0 || train::length(&w.line) < 3.0 {
                continue;
            }
            deck::stairs(&mut step, &mut rail, &w.line, w.num("width").unwrap_or(2.6).clamp(1.8, 6.0), (z0, z1));
            landing.extend([p, q]);
        }
        for (list, z) in [(&a.deck, DECK), (&a.upper, UPPER)] {
            let list = region::minus(&region::meet(list, &range), &solid);
            deck::slab(&mut floor, &list, z, 0.9);
            deck::guard(&mut rail, &list, z, 1.15, 0.05, |p| blocked(p) || landing.iter().any(|q| q.distance(p) < 2.6));
            night.edge(Glow::White, &list, z, |p| blocked(p) || landing.iter().any(|q| q.distance(p) < 2.6));
            night.rows(Glow::White, &list, DVec2::from_angle(0.52), z - 0.95, dvec2(4.0, 7.0), 0.14);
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
        for r in self.area.net.roads.iter().filter(|r| r.layer > 0) {
            for (p, d) in steps(&r.line, 28.0) {
                if self.area.inner(p) && !blocked(p) {
                    side.block(p.extend(0.0), d, DVec3::new(-0.9, -1.1, 0.0), DVec3::new(0.9, 1.1, z - 1.6), BASE);
                }
            }
        }
        // 柱だけの屋根。バス停や地下鉄の出入口が多い。
        let mut cover = Soup::default();
        for w in self.area.ways("building", &["roof"]) {
            let Some(r) = w.ring() else { continue };
            let c = center(&r);
            if blocked(c) || inside(c, &Hall::new().ring()) || within(c, &a.rail) {
                continue;
            }
            let base = if w.layer() >= 1.0 { if within(c, &a.deck) { DECK } else { land.z(c) + 3.0 } } else { land.z(c) };
            deck::shelter(&mut cover, &r, base, if crate::roof::area(&r) > 250.0 { 5.0 } else { 3.0 });
        }
        // うめきた公園の大屋根
        let (mut white, mut thin) = (Soup::default(), Soup::default());
        let bulb = s.ty(part("ダウンライト 屋外 昼白色", Part::CoolDownlight, [240.0, 240.0, 120.0], None));
        for w in self.area.map.ways.iter().filter(|w| w.tag("roof:shape") == "dome") {
            if let Some(r) = w.ring() {
                let z = land.z(center(&r));
                canopy::canopy(&r, z, &mut white, &mut thin);
                for p in deck::posts(&[Region { outline: mm(&r), holes: vec![] }], 0.4, 7.5, |p| land.roads.of(p).is_none() && canopy::swell(p, 0.0).0 > 6.0) {
                    s.b.object(bulb, (p.extend(z + canopy::swell(p, 0.0).1 - 0.5) * 1000.0).round(), 0.0);
                }
            }
        }
        for (t, m) in [
            (plain("デッキの床", Role::Floor, RC, 34, [176, 170, 158], [300.0, 300.0]), &floor), (plain("ガラスの手すり", Role::Railing, PN, 1, [196, 210, 212], METAL), &rail),
            (plain("デッキの柱", Role::Column, RC, 2, [176, 174, 168], METAL), &post), (plain("デッキの階段", Role::Stair, RC, 34, [164, 158, 148], METAL), &step),
            (plain("高架の路面", Role::Floor, RC, 33, [76, 77, 80], METAL), &top), (plain("道路の高架", Role::Beam, RC, 2, [168, 166, 160], METAL), &side),
            (plain("上屋", Role::Roof, ST, 24, [178, 182, 184], METAL), &cover), (plain("うめきた公園の大屋根", Role::Roof, ST, 1, [236, 238, 238], METAL), &white),
            (plain("うめきた公園の大屋根の柱", Role::Column, ST, 1, [232, 234, 234], METAL), &thin),
        ] {
            let id = s.ty(t);
            s.spread(id, m);
        }
    }

    /// 街路樹、街灯、信号機、人、車
    fn life(&self, s: &mut Yard, night: &mut Night) {
        let blocked = self.area.blocked();
        let land = self.area.land;
        let a = self.above;
        // 高架とデッキの下には、木と街灯を置かない
        let roofed = |p: DVec2| within(p, &a.rail) || within(p, &a.deck) || within(p, &a.road);
        let trees: Vec<DVec2> = self.area.map.trees.iter().copied().filter(|p| !roofed(*p)).collect();
        let mut list = street::furnish(land, &trees, Mood { yards: false, cars: false, crowd: 3.0 }, &blocked);
        // 駅前の広い道路と広場には、街路樹が少ない
        let plaza = |p: DVec2| p.x.abs() < 180.0 && (-330.0..-90.0).contains(&p.y);
        list.retain(|t| t.of == Thing::Person || !(roofed(t.at.truncate()) || t.of == Thing::Tree && plaza(t.at.truncate()) && (t.at.x * 0.137 + t.at.y * 0.071).fract().abs() < 0.8));
        list.extend(self.area.net.cars(land, false));
        // 広場とデッキの上の人
        let hall = Hall::new();
        let mut crowd = Crowd::new();
        for (k, (r, z)) in [(&a.deck, DECK), (&a.upper, UPPER)].into_iter().chain(hall.floors().iter().map(|f| (&f.0, f.1))).chain([(&a.platform, PLATFORM)]).enumerate() {
            for (i, p) in deck::posts(r, 0.3, 3.0, |p| !blocked(p) && self.area.inner(p)).into_iter().enumerate() {
                let n = i + k * 10_000;
                if pick(n, 71) < 0.16 {
                    crowd.stand(p + dvec2(pick(n, 72), pick(n, 73)) - 0.5, z, n);
                }
            }
        }
        let free = |p: DVec2| !blocked(p) && self.area.inner(p);
        self.area.people(&mut crowd, 0.12, free);
        self.area.bollards(s, 9.0, |p| free(p) && !roofed(p));
        list.extend(crowd.list);
        night.cars(&list);
        s.things(&list);
        self.area.signals(s, &blocked, |_| true);
    }

    /// 範囲の外の街
    fn distance(&self, s: &mut Yard, all: &[gml::Building], lots: &[Rings]) {
        Far { dem: &self.area.land.dem, water: &[], bridges: &[], areas: &[(LO, HI)], at: DVec2::ZERO, reach: FAR, tall: 40.0, skyline: &[] }.build(s, all, lots, &self.area.map.ways);
    }

    /// 保存した視点：位置（m）、向きと仰角（度）、時刻やレンズ
    fn shots(&self, s: &mut Yard) {
        s.shot("上空から 南西", [-420.0, -520.0, 330.0], 52.0, -27.0, |s| (s.hour, s.lens, s.haze) = (13.5, 24.0, 0.15));
        s.shot("大阪駅の南口", [30.0, -240.0, 14.0], 118.0, 12.0, |s| (s.hour, s.lens, s.haze) = (13.0, 19.0, 0.4));
        s.shot("大屋根の下", [70.0, -45.0, 17.0], 200.0, 4.0, |s| (s.hour, s.lens, s.haze) = (12.0, 18.0, 0.2));
        s.shot("時空の広場", [-53.6, -77.5, 26.4], 114.0, 17.0, |s| (s.hour, s.lens, s.haze) = (12.5, 20.0, 0.1));
        s.shot("ホームと連絡橋", [-122.5, -56.5, 25.5], -27.0, -4.0, |s| (s.hour, s.lens, s.haze) = (13.0, 22.0, 0.1));
        s.shot("ノースゲートビルディングの開口", [-133.0, 63.0, 17.0], -60.0, 10.0, |s| (s.hour, s.lens, s.haze) = (14.0, 22.0, 0.1));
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
        s.shot("屋上 ツインタワーズ・サウス", [190.0, -290.0, 255.0], 133.2, -31.4, |s| (s.hour, s.lens, s.haze) = (13.0, 28.0, 0.1));
        s.shot("屋上 ツインタワーズ・サウスの広場", [225.0, -285.0, 115.0], 119.7, -33.8, |s| (s.hour, s.lens, s.haze) = (13.0, 28.0, 0.1));
        s.shot("屋上 ツインタワーズ・ノース", [285.0, -165.0, 255.0], 129.5, -31.1, |s| (s.hour, s.lens, s.haze) = (13.0, 28.0, 0.1));
        s.shot("屋上 大阪駅の天空の農園", [-85.0, -75.0, 125.0], 111.9, -34.2, |s| (s.hour, s.lens, s.haze) = (13.0, 24.0, 0.1));
        s.shot("屋上 大阪駅の風の広場", [-150.0, 75.0, 100.0], -81.9, -31.9, |s| (s.hour, s.lens, s.haze) = (13.0, 24.0, 0.1));
        s.shot("屋上 大阪駅の太陽の広場", [95.0, -190.0, 110.0], 143.6, -29.7, |s| (s.hour, s.lens, s.haze) = (13.0, 24.0, 0.1));
        s.shot("屋上 グランフロント大阪のテラスガーデン", [-290.0, 350.0, 105.0], -42.7, -34.1, |s| (s.hour, s.lens, s.haze) = (13.0, 24.0, 0.1));
        s.shot("屋上 HEP FIVE", [250.0, 190.0, 130.0], -45.0, -33.6, |s| (s.hour, s.lens, s.haze) = (13.0, 24.0, 0.1));
        s.shot("夜景 屋上 大阪駅の広場", [-190.0, 90.0, 120.0], -50.5, -27.8, |s| (s.hour, s.lens, s.haze, s.exposure, s.glow) = (18.6, 24.0, 0.1, -1.3, 0.1));
        s.shot("夜景 屋上 駅前の高層ビル", [-250.0, -440.0, 230.0], 42.8, -16.6, |s| (s.hour, s.lens, s.haze, s.exposure, s.glow) = (18.6, 24.0, 0.1, -1.3, 0.1));
        s.shot("夜景 屋上 ツインタワーズ・サウス", [190.0, -290.0, 255.0], 133.2, -31.4, |s| (s.hour, s.lens, s.haze, s.exposure, s.glow) = (18.6, 28.0, 0.1, -1.3, 0.1));
        s.shot("夜景 屋上 ツインタワーズ・サウスの広場", [225.0, -285.0, 115.0], 119.7, -33.8, |s| (s.hour, s.lens, s.haze, s.exposure, s.glow) = (18.6, 28.0, 0.1, -1.3, 0.1));
        s.shot("夜景 上空から", [-420.0, -520.0, 330.0], 52.0, -27.0, |s| (s.hour, s.lens, s.haze, s.clouds, s.exposure, s.glow) = (18.6, 24.0, 0.2, 0.1, -1.3, 0.1));
        s.shot("夜景 大屋根の下", [70.0, -45.0, 17.0], 200.0, 4.0, |s| (s.hour, s.lens, s.haze, s.exposure, s.glow) = (19.0, 18.0, 0.1, -1.3, 0.1));
        s.shot("夜景 時空の広場", [-53.6, -77.5, 26.4], 114.0, 17.0, |s| (s.hour, s.lens, s.haze, s.exposure, s.glow) = (19.3, 20.0, 0.1, -1.5, 0.1));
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
}
