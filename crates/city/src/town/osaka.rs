//! 梅田から淀屋橋、中之島までの、つながった街並み。
//!
//! 大阪駅の周辺は umeda.rs、淀屋橋と中之島は nakanoshima.rs の部材をそのまま使い、同じ原点に合わせて並べる。
//! 2つの範囲の間（桜橋、曽根崎新地、北新地、西天満）は、nakanoshima.rs の処理に範囲と外観を渡して作る。
//! 長さは m。原点は中之島と同じ。

use crate::common;
use crate::deck;
use crate::far::Far;
use crate::nakanoshima::{self, HERE, ISLAND, Place, SKYLINE};
use crate::osm::Way;
use crate::overpass::{self, Overpass};
use crate::river;
use crate::roads::{steps, widen};
use crate::shell::{GLAZED, GRID, RIBBON, Style};
use crate::site::{METAL, SLAB, Skin, TILE, Yard, plain, skin};
use crate::soup::Soup;
use crate::source::Source;
use crate::street::{Spot, Spread, Thing, heading, pick};
use crate::umeda;
use crate::window::Stock;
use light_bim::build::Items;
use light_bim::doc::*;
use light_bim::geometry::BASE;
use light_bim::render::{Settings, town};
use anyhow::{Result, ensure};
use glam::{DVec2, DVec3, dvec2};
use std::collections::HashMap;
use std::path::Path;

const SOURCE: &str = "3D都市モデル（Project PLATEAU）大阪市（2025年度）、地理院タイル（標高タイル、写真）、© OpenStreetMap contributors（ODbL）を加工して作成。橋の長さと幅は大阪市の公開資料（橋の紹介、施設一覧表）による。窓割りと外壁の色は推定。梅田、中之島、その間の街を合わせたもの";

/// 川と高速道路を作る、原点からの距離
const REACH: f64 = 1500.0;
/// 遠景の中心と半径
const MIDDLE: DVec2 = dvec2(-260.0, 565.0);
const FAR: f64 = 1250.0;

/// 間の街の、名前の分かる建物の外観。写真のあるものは、色と窓割りを写真に合わせた。ほかは推定。
const KNOWN: &[(&str, Skin)] = &[
    // 白い外壁に、正方形に近い窓が並ぶ
    ("大阪駅前第3", skin(31, [218, 216, 210], SLAB, Style { floor: 4.0, ground: 9.0, bay: 3.2, pier: 1.5, band: 2.0, deep: 0.4, lift: 0.4, ..GRID })),
    // 第1、第2ビル。PLATEAU の名前は、第2ビルに入っている役所のもの。
    ("大阪駅前第", umeda::OFFICE),
    ("大阪労働局", umeda::OFFICE),
    ("ハービス", umeda::HARBIS),
    // 梅田新道の交差点に面した、角の丸い建物と、その西の濃い灰色のホテル
    ("梅田新道の角の丸いビル", skin(31, [184, 179, 168], SLAB, Style { floor: 4.1, ground: 8.5, band: 2.2, lift: 0.2, ..RIBBON })),
    ("ル・フレール", skin(31, [112, 112, 114], SLAB, Style { floor: 3.8, band: 1.7, lift: 0.3, ..RIBBON })),
    ("PLAZA UMESHIN", skin(8, [124, 62, 50], TILE, Style { floor: 3.8, bay: 3.4, pier: 2.0, band: 2.3, ..GRID })),
    ("幸田 ビル", skin(8, [122, 64, 52], TILE, Style { floor: 3.9, ground: 6.0, bay: 6.2, pier: 1.0, band: 2.2, deep: 0.3, lift: 0.4, split: 0.25, ..GRID })),
    ("梅新 スクエア", skin(6, [172, 178, 178], METAL, Style { floor: 3.8, bay: 1.8, pier: 0.12, band: 1.1, ..GLAZED })),
    ("国道 ビル", skin(14, [92, 95, 100], METAL, Style { floor: 3.8, bay: 3.4, pier: 1.5, band: 2.1, ..GRID })),
    ("ブリーゼタワー", skin(6, [196, 204, 208], METAL, Style { floor: 4.3, bay: 1.8, pier: 0.16, band: 0.5, deep: 0.4, lift: 0.12, ..GLAZED })),
    ("フェニックスタワ", skin(31, [168, 164, 156], SLAB, Style { floor: 4.2, ground: 8.0, band: 1.7, lift: 0.5, ..RIBBON })),
    ("御堂筋フロントタワー", skin(6, [150, 166, 176], METAL, Style { floor: 4.3, bay: 3.2, pier: 0.2, band: 0.7, deep: 0.35, ..GLAZED })),
    ("リゾート トラスト", skin(31, [194, 184, 168], SLAB, Style { floor: 3.7, bay: 3.4, pier: 1.1, band: 1.4, ..GRID })),
    ("梅新第一生命", skin(6, [156, 170, 168], METAL, Style { floor: 4.0, ground: 8.0, bay: 1.9, pier: 0.12, band: 0.9, ..GLAZED })),
    ("モントレ", skin(8, [188, 160, 128], TILE, Style { floor: 3.3, bay: 3.2, pier: 1.6, band: 1.6, ..GRID })),
    ("エルシエント", skin(8, [196, 186, 168], TILE, Style { floor: 3.2, bay: 3.0, pier: 1.4, band: 1.5, ..GRID })),
    ("総領事館", skin(31, [186, 184, 176], SLAB, Style { floor: 3.9, ground: 9.0, band: 2.3, lift: 0.35, ..RIBBON })),
    ("レジデンスタワー", skin(14, [208, 204, 196], METAL, Style { floor: 3.2, band: 1.2, lift: 0.9, ..RIBBON })),
    ("宇治電", skin(6, [168, 178, 184], METAL, GLAZED)),
    ("NTT", skin(8, [178, 170, 156], TILE, Style { bay: 3.4, pier: 1.8, band: 2.1, ..GRID })),
];

/// 梅田の原点の位置
fn station() -> DVec2 {
    let p = HERE.plane(umeda::HERE.lat, umeda::HERE.lon);
    (p * 1000.0).round() / 1000.0
}

/// 名前のない建物のうち、外観の分かるもの：建物の中の1点と、KNOWN の名前
const ALIAS: &[((f64, f64), &str)] = &[((-388.0, 590.0), "大阪駅前第3ビル"), ((-300.0, 487.0), "梅田新道の角の丸いビル")];

/// 国道1号をまたぐ、梅田新道の交差点と、その東の交差点の歩道橋
const OVERPASSES: [overpass::Form; 2] = [
    overpass::Form { lo: dvec2(-262.0, 495.0), hi: dvec2(-215.0, 552.0), girder: [134, 158, 184], rail: [134, 158, 184] },
    overpass::Form { lo: dvec2(-180.0, 470.0), hi: dvec2(-90.0, 560.0), girder: [44, 54, 74], rail: [124, 36, 44] },
];

/// 間の街を作る範囲。地図のデータがある所を、梅田と中之島の縁に合わせた3つの長方形に分ける。
fn places() -> [Place; 3] {
    let (south, west, north) = (station() + umeda::LO, station().x + umeda::LO.x, ISLAND.hi.y);
    let place = |name, signs: bool, lo, hi| Place { name, lo, hi, reach: REACH, known: KNOWN, alias: ALIAS, crowd: if signs { 3.5 } else { 2.0 }, signs, river: false, alone: false };
    const EDGE: (f64, f64) = (-560.0, 20.0);
    [
        place("曽根崎新地と北新地", true, dvec2(EDGE.0, north), dvec2(EDGE.1, south.y)),
        place("桜橋", false, dvec2(west, 450.0), dvec2(EDGE.0, south.y)),
        place("西天満", false, dvec2(EDGE.1, north), dvec2(ISLAND.hi.x, 452.0)),
    ]
}

/// 部材と視点を by（m）だけ動かす。視点の名前の前には name を付ける。
fn shift(items: &mut Items, by: DVec2, name: &str) {
    for (_, i) in items {
        match i {
            Some(Item::Element(e)) => *e = light_bim::edit::moved(e, |p| p + by * 1000.0),
            Some(Item::Scenery(s)) => {
                (s.eye[0], s.eye[1]) = (s.eye[0] + by.x as f32, s.eye[1] + by.y as f32);
                s.name = format!("{name} {}", s.name);
            }
            _ => {}
        }
    }
}

/// 地上から高架へ上る道路。新御堂筋と、その坂道。
struct Ramps {
    /// 中心線（高さを含む）と、道の幅の半分
    lines: Vec<(Vec<DVec3>, f64)>,
}

/// 高架の高さと、坂の勾配
const HIGH: f64 = 8.5;
const SLOPE: f64 = 0.06;

impl Ramps {
    /// 高架の高さは、地上の道につながる点からの道のりで決める
    fn new(ways: &[Way], ground: impl Fn(DVec2) -> f64, free: impl Fn(DVec2) -> bool) -> Ramps {
        let key = |p: DVec2| ((p.x * 20.0).round() as i64, (p.y * 20.0).round() as i64);
        let street = |w: &&Way| !w.tag("highway").is_empty() && w.tag("tunnel").is_empty() && w.line.len() > 1;
        let raised = |w: &Way| w.num("layer").unwrap_or(0.0) >= 1.0 && !w.tag("bridge").is_empty();
        let high: Vec<&Way> = ways.iter().filter(street).filter(|w| raised(w) && matches!(w.tag("highway"), "trunk" | "trunk_link")).collect();
        let low: std::collections::HashSet<_> = ways.iter().filter(street).filter(|w| !raised(w) && w.tag("highway").starts_with(['t', 'p', 's'])).flat_map(|w| &w.line).map(|p| key(*p)).collect();
        // 点の間は 4m おきに分けて、坂の途中の高さを滑らかにする
        let lines: Vec<(Vec<DVec2>, f64)> = high.iter().map(|w| {
            let mut l = vec![w.line[0]];
            for s in w.line.windows(2) {
                let n = (s[0].distance(s[1]) / 4.0).ceil().max(1.0);
                l.extend((1..=n as usize).map(|k| s[0].lerp(s[1], k as f64 / n)));
            }
            (l, w.num("lanes").unwrap_or(if w.tag("highway").ends_with("link") { 1.0 } else { 2.0 }) * 1.6 + 0.9)
        }).collect();
        let mut far: HashMap<(i64, i64), f64> = HashMap::new();
        for p in lines.iter().flat_map(|l| &l.0) {
            far.insert(key(*p), if low.contains(&key(*p)) { 0.0 } else { f64::MAX });
        }
        // 地図のデータの端で切れている坂道は、そこで地上に下りるものとする
        let ends: Vec<_> = lines.iter().flat_map(|(l, _)| [l[0], l[l.len() - 1]]).map(key).collect();
        for e in ends.iter().filter(|e| lines.iter().flat_map(|l| &l.0).filter(|p| key(**p) == **e).count() == 1) {
            far.insert(*e, 0.0);
        }
        // 道のりが変わらなくなるまで、両向きに伝える
        loop {
            let mut done = true;
            for (l, _) in &lines {
                for s in l.windows(2).chain(l.windows(2).rev()) {
                    let d = s[0].distance(s[1]);
                    for (a, b) in [(s[0], s[1]), (s[1], s[0])] {
                        let next = far[&key(a)] + d;
                        if next < far[&key(b)] - 1e-6 {
                            far.insert(key(b), next);
                            done = false;
                        }
                    }
                }
            }
            if done {
                break;
            }
        }
        let top = |p: DVec2| ground(p) + (far[&key(p)] * SLOPE).min(HIGH);
        let mut out = vec![];
        for (l, half) in &lines {
            // 作る範囲の外と、梅田の範囲を通る部分を除く
            for run in l.split(|p| !free(*p)).filter(|r| r.len() > 1) {
                out.push((run.iter().map(|p| p.extend(top(*p))).collect(), *half));
            }
        }
        Ramps { lines: out }
    }

    /// 点の上に高架があれば、地面から桁の下までの高さ
    fn over(&self, p: DVec2, ground: impl Fn(DVec2) -> f64) -> Option<f64> {
        let hit = |l: &Vec<DVec3>, half: f64| l.iter().filter(|q| q.truncate().distance_squared(p) < (half + 2.0).powi(2)).map(|q| q.z).reduce(f64::min);
        self.lines.iter().filter_map(|(l, half)| hit(l, *half)).reduce(f64::min).map(|z| z - 1.2 - ground(p))
    }

    /// 走っている車
    fn cars(&self) -> Vec<Spot> {
        let (mut out, mut used) = (vec![], Spread::new());
        for (j, (l, half)) in self.lines.iter().enumerate() {
            let lanes = ((half - 0.9) / 1.6).round() as usize;
            for (i, s) in l.windows(2).enumerate().filter(|s| s.0 % 2 == 0) {
                let d = (s[1] - s[0]).truncate().normalize_or_zero();
                for k in 0..lanes {
                    let n = i * 8 + k + j * 4001;
                    let q = s[0] + (d.perp() * (lanes as f64 / 2.0 - k as f64 - 0.5) * 3.2).extend(0.06);
                    if pick(n, 311) < 0.16 && used.clear(q.truncate(), 2.4) && [-5.0, 5.0].iter().all(|t| used.clear(q.truncate() + d * *t, 2.6)) {
                        used.add(q.truncate());
                        out.push(Spot { of: Thing::Car, at: q, angle: heading(d) });
                    }
                }
            }
        }
        out
    }

    /// 路面、桁と橋脚と高欄
    fn build(&self, ground: impl Fn(DVec2) -> f64, open: impl Fn(DVec2) -> bool) -> (Soup, Soup) {
        let (mut top, mut side) = (Soup::default(), Soup::default());
        for (l, half) in &self.lines {
            let flat: Vec<DVec2> = l.iter().map(|p| p.truncate()).collect();
            // 折れ目で、左右の縁がずれないように、前後の向きの平均で縁を求める
            let edge = |i: usize, y: f64, z: f64| {
                let d = (flat[(i + 1).min(l.len() - 1)] - flat[i.saturating_sub(1)]).normalize_or_zero();
                (flat[i] + d.perp() * y).extend(l[i].z + z)
            };
            for i in 0..l.len() - 1 {
                let quad = |out: &mut Soup, a: (f64, f64), b: (f64, f64)| out.face(&[vec![edge(i, a.0, a.1), edge(i + 1, a.0, a.1), edge(i + 1, b.0, b.1), edge(i, b.0, b.1)]], BASE);
                let h = *half;
                quad(&mut top, (-h, 0.06), (h, 0.06));
                for k in [-1.0, 1.0] {
                    // 高欄：外側、上端、内側
                    let (o, n) = (h * k, (h - 0.25) * k);
                    let walls = [((o, -1.2), (o, 0.95)), ((o, 0.95), (n, 0.95)), ((n, 0.95), (n, 0.0))];
                    for (a, b) in walls {
                        if k < 0.0 { quad(&mut side, b, a) } else { quad(&mut side, a, b) }
                    }
                }
                quad(&mut side, (h, -1.2), (-h, -1.2));
            }
            for (p, d) in steps(&flat, 30.0) {
                let z = l.iter().min_by(|a, b| a.truncate().distance(p).total_cmp(&b.truncate().distance(p))).map_or(0.0, |q| q.z);
                if z - ground(p) > 3.5 && open(p) {
                    side.block(p.extend(0.0), d, DVec3::new(-0.8, -half * 0.45, ground(p) - 0.5), DVec3::new(0.8, half * 0.45, z - 1.1), BASE);
                }
            }
        }
        (top, side)
    }
}

/// 梅田のデータのフォルダと、中之島のデータのフォルダから、つながった街並みを out に作る。
/// more は、範囲の外の道路のために加える、地図のデータのフォルダ。photo は、屋上の色を読む空中写真のフォルダ。
pub fn command(umeda: &Path, island: &Path, more: Option<&Path>, photo: Option<&Path>, out: &Path) -> Result<()> {
    ensure!(!out.exists(), "{} がすでにある", out.display());
    let time = std::time::Instant::now();
    let source = Source::load(&[island, umeda].into_iter().chain(more).chain(photo).collect::<Vec<_>>(), HERE)?;
    let mut doc = common::create(out, HERE, SOURCE, &[("T.P. -2m", -2000.0), ("水面", river::LEVEL * 1000.0), ("地面", 3000.0), ("歩行者デッキ", umeda::DECK * 1000.0)])?;

    // 範囲ごとに確定する。同じ名前の符号は、後の範囲でも共有される。
    let (water, dem) = nakanoshima::shore(&source, REACH)?;
    let (lo, hi) = (station() + umeda::LO, station() + umeda::HI);
    // 梅田の範囲の高架は umeda.rs、川の橋は nakanoshima.rs が作る
    let free = |p: DVec2| p.distance(MIDDLE) < FAR && p.y > ISLAND.hi.y && !(p.cmpgt(lo).all() && p.cmplt(hi).all());
    let ramps = Ramps::new(&source.map.ways, |p| dem.z(p), free);
    let walks: Vec<Overpass> = OVERPASSES.iter().map(|f| Overpass::new(f, &source.map.ways, |p| dem.z(p))).collect();
    let over = |p: DVec2| walks.iter().filter_map(|w| w.over(p)).chain(ramps.over(p, |q| dem.z(q))).reduce(f64::min);
    let shots = shots(&mut doc);
    doc.commit("視点を保存", shots);
    let mut stock = Stock::default();
    let mut items = nakanoshima::raise(&mut doc, &source, &Place { reach: REACH, alone: false, ..ISLAND }, &over, &mut stock)?;
    shift(&mut items, DVec2::ZERO, "中之島");
    doc.commit("淀屋橋と中之島の街並みを配置", items);
    let places = places();
    for p in &places {
        let items = nakanoshima::raise(&mut doc, &source, p, &over, &mut stock)?;
        doc.commit(&format!("{}の街並みを配置", p.name), items);
    }
    let mut items = umeda::items(&mut doc, &Source::load(&[umeda].into_iter().chain(photo).collect::<Vec<_>>(), umeda::HERE)?, false, &mut stock)?;
    shift(&mut items, station(), "梅田");
    doc.commit("梅田の街並みを配置", items);
    let areas: Vec<(DVec2, DVec2)> = places.iter().map(|p| (p.lo, p.hi)).chain([(ISLAND.lo, ISLAND.hi), (lo, hi)]).collect();
    let items = around(&mut doc, &source, &ramps, &walks, &Far { dem: &dem, roofs: &source.roofs, water: &water, bridges: &nakanoshima::crossings(&source.map.ways, &water, &dem), areas: &areas, at: MIDDLE, reach: FAR, tall: 14.0, skyline: SKYLINE });
    doc.commit("高架の道路と、範囲の外の街を配置", items);
    common::finish(doc, out, time)
}

/// 新御堂筋の高架、歩道橋、全体の遠景
fn around(doc: &mut Doc, source: &Source, ramps: &Ramps, walks: &[Overpass], far: &Far) -> Items {
    let dem = far.dem;
    let mut s = Yard::new(doc, "大阪", HERE);
    let roads: Vec<_> = source.map.ways.iter().filter(|w| matches!(w.tag("highway"), "trunk" | "primary" | "secondary" | "tertiary" | "residential" | "unclassified") && w.num("layer").unwrap_or(0.0) == 0.0 && w.line.len() > 1 && w.line.iter().any(|p| ramps.lines.iter().any(|l| l.0.iter().any(|q| q.truncate().distance(*p) < 60.0)))).flat_map(|w| widen(&w.line, 4.0)).collect();
    let roads = light_bim::region::union(&roads);
    let (top, side) = ramps.build(|p| dem.z(p), |p| !deck::within(p, &roads));
    println!("高架の道路 {}本", ramps.lines.len());
    for (t, m) in [(plain("高架の路面", Role::Floor, Material::Concrete, 33, [76, 77, 80], METAL), &top), (plain("道路の高架", Role::Beam, Material::Concrete, 2, [168, 166, 160], METAL), &side)] {
        let id = s.ty(t);
        s.spread(id, m);
    }
    s.things(&ramps.cars());
    walks.iter().for_each(|w| w.build(&mut s));
    far.build(&mut s, &source.city.buildings, &source.city.lots, &source.map.ways);
    s.b.items
}

/// 全体と、間の街の視点
fn shots(doc: &mut Doc) -> Items {
    let mut s = Yard::new(doc, "大阪", HERE);
    // 上空からの視点では、範囲の外に想像の街並みを並べて、街が途切れて見えないようにする
    let day = |s: &mut Settings, hour: f64| (s.hour, s.lens, s.haze, s.town) = (hour, 24.0, 0.2, town::LOW);
    let night = |s: &mut Settings| (s.hour, s.lens, s.haze, s.clouds, s.exposure, s.glow, s.town) = (18.5, 24.0, 0.2, 0.1, -1.3, 0.1, town::LOW);
    let (south, north) = ([-60.0, -420.0, 330.0], [-760.0, 1500.0, 430.0]);
    s.shot("中之島の上空から梅田を見る", south, 111.0, -17.0, |s| day(s, 13.5));
    s.shot("梅田の上空から中之島を見る", north, -64.0, -21.0, |s| day(s, 10.0));
    s.shot("北新地の上空から", [-330.0, 250.0, 95.0], 112.0, -20.0, |s| day(s, 13.5));
    s.shot("御堂筋 梅田新道から北を見る", [-222.0, 372.0, 12.0], 107.0, 7.0, |s| (s.hour, s.lens, s.haze) = (13.0, 22.0, 0.2));
    s.shot("北新地 新地本通", [-470.0, 427.4, 3.9], -17.0, 9.0, |s| (s.hour, s.lens, s.haze) = (12.0, 22.0, 0.1));
    s.shot("新御堂筋の高架", [-138.0, 545.0, 19.0], 95.0, -1.0, |s| (s.hour, s.lens, s.haze) = (13.0, 22.0, 0.2));
    s.shot("うめきた公園の大屋根", [-1010.0, 1190.0, 45.0], -52.0, -10.0, |s| (s.hour, s.lens, s.haze) = (13.0, 20.0, 0.15));
    s.shot("阪急と御堂筋", [-575.0, 870.0, 60.0], 33.0, 4.0, |s| (s.hour, s.lens, s.haze) = (13.0, 18.0, 0.15));
    s.shot("北浜の大阪取引所", [283.0, -196.0, 22.0], -44.0, 6.0, |s| (s.hour, s.lens, s.haze) = (13.0, 20.0, 0.15));
    s.shot("難波橋と天神橋の上空から", [200.0, -90.0, 60.0], 5.0, -17.0, |s| day(s, 13.0));
    s.shot("錦橋と高速道路", [-560.0, -96.0, 7.0], 176.0, 3.0, |s| (s.hour, s.lens, s.haze, s.town) = (10.0, 24.0, 0.1, town::LOW));
    // 高層部の直方体の全体が見える、南東の上空から見る
    s.shot("大阪梅田ツインタワーズ・サウス", [-250.0, 680.0, 170.0], 158.0, -9.0, |s| (s.hour, s.lens, s.haze, s.town) = (13.0, 24.0, 0.1, town::LOW));
    // 屋上。位置は梅田の座標から移す。
    let up = |x: f64, y: f64, z: f32| [(station().x + x) as f32, (station().y + y) as f32, z];
    s.shot("屋上 ツインタワーズ・サウスの広場", up(225.0, -285.0, 115.0), 119.7, -33.8, |s| (s.hour, s.lens, s.haze) = (13.0, 24.0, 0.1));
    s.shot("屋上 大阪駅の天空の農園", up(-85.0, -75.0, 125.0), 111.9, -34.2, |s| (s.hour, s.lens, s.haze) = (13.0, 24.0, 0.1));
    s.shot("屋上 大阪駅の風の広場", up(-150.0, 75.0, 100.0), -81.9, -31.9, |s| (s.hour, s.lens, s.haze) = (13.0, 24.0, 0.1));
    s.shot("屋上 グランフロント大阪のテラスガーデン", up(-290.0, 350.0, 105.0), -42.7, -34.1, |s| (s.hour, s.lens, s.haze) = (13.0, 24.0, 0.1));
    s.shot("屋上 大阪駅とグランフロント大阪の上空", up(-330.0, -90.0, 290.0), 32.0, -35.3, |s| (s.hour, s.lens, s.haze) = (13.0, 24.0, 0.1));
    s.shot("屋上 ツインタワーズ・ノースと富国生命ビル", up(250.0, -260.0, 300.0), 90.0, -42.0, |s| (s.hour, s.lens, s.haze) = (13.0, 24.0, 0.1));
    s.shot("屋上 阪急の駅の赤い屋根と駐車場", up(262.0, 195.0, 100.0), 143.0, -36.0, |s| (s.hour, s.lens, s.haze) = (13.0, 24.0, 0.1));
    s.shot("屋上 御堂筋の淀屋橋", [-180.0, -440.0, 230.0], 103.6, -31.1, |s| (s.hour, s.lens, s.haze) = (13.0, 24.0, 0.1));
    s.shot("夜景 屋上 大阪駅の広場", up(-190.0, 90.0, 120.0), -50.5, -27.8, |s| (s.hour, s.lens, s.haze, s.exposure, s.glow) = (18.6, 24.0, 0.1, -1.3, 0.1));
    s.shot("夜景 屋上 駅前の高層ビル", up(-250.0, -440.0, 230.0), 42.8, -16.6, |s| (s.hour, s.lens, s.haze, s.exposure, s.glow) = (18.6, 24.0, 0.1, -1.3, 0.1));
    s.shot("夜景 中之島の上空から梅田を見る", south, 111.0, -17.0, night);
    s.shot("夜景 難波橋と天神橋の上空から", [200.0, -90.0, 60.0], 5.0, -17.0, night);
    s.shot("夜景 北新地の上空から", [-330.0, 250.0, 95.0], 112.0, -20.0, night);
    s.shot("北新地の屋根の上から", [-372.0, 392.0, 34.0], 128.0, -12.0, |s| (s.hour, s.lens, s.haze) = (11.0, 28.0, 0.1));
    s.shot("夜景 北新地の屋根の上から", [-372.0, 392.0, 34.0], 128.0, -12.0, |s| (s.hour, s.lens, s.haze, s.exposure, s.glow) = (18.6, 28.0, 0.1, -1.3, 0.1));
    s.shot("夜景 北新地 新地本通", [-470.0, 427.4, 3.9], -17.0, 9.0, |s| (s.hour, s.lens, s.haze, s.exposure, s.glow) = (18.6, 22.0, 0.1, -1.3, 0.1));
    s.b.items
}

#[cfg(test)]
mod tests {
    use super::*;

    fn way(tags: &[(&str, &str)], line: &[(f64, f64)]) -> Way {
        Way { tags: tags.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), line: line.iter().map(|p| dvec2(p.0, p.1)).collect() }
    }

    #[test]
    fn places_fill_the_gap_without_overlap() {
        let list = places();
        let station = (station() + umeda::LO, station() + umeda::HI);
        let all: Vec<_> = list.iter().map(|p| (p.lo, p.hi)).chain([(ISLAND.lo, ISLAND.hi), station]).collect();
        for (i, a) in all.iter().enumerate() {
            assert!(a.0.cmplt(a.1).all());
            for b in &all[..i] {
                let common = a.1.min(b.1) - a.0.max(b.0);
                assert!(common.min_element() <= 1e-6, "{a:?} {b:?}");
            }
        }
        // 中央の範囲は、南で中之島に、北で梅田に接する
        assert!((list[0].lo.y - ISLAND.hi.y).abs() < 1e-6 && (list[0].hi.y - station.0.y).abs() < 1e-6);
        assert!((station.0.y - 643.8).abs() < 2.0, "{}", station.0.y);
    }

    #[test]
    fn ramps_climb_from_the_street_and_leave_out_other_areas() {
        let up = [("highway", "trunk_link"), ("layer", "2"), ("bridge", "yes"), ("lanes", "2")];
        let ways = [way(&[("highway", "trunk")], &[(-50.0, 0.0), (0.0, 0.0)]), way(&up, &[(0.0, 0.0), (100.0, 0.0), (400.0, 0.0)]), way(&up, &[(400.0, 0.0), (600.0, 0.0)])];
        let r = Ramps::new(&ways, |_| 2.0, |p| p.x < 300.0);
        assert_eq!(r.lines.len(), 1);
        let l = &r.lines[0].0;
        let at = |x: f64| l.iter().min_by(|a, b| (a.x - x).abs().total_cmp(&(b.x - x).abs())).unwrap().z;
        assert!((at(0.0) - 2.0).abs() < 1e-9 && (at(100.0) - 8.0).abs() < 0.3 && (at(280.0) - 2.0 - HIGH).abs() < 1e-9);
        assert!(l.windows(2).all(|s| (s[1].z - s[0].z).abs() <= s[0].truncate().distance(s[1].truncate()) * SLOPE + 1e-9));
        // 坂の低い所の下は狭く、横に離れた所の上には何もない
        assert!(r.over(dvec2(20.0, 1.0), |_| 2.0).unwrap() < 1.0 && r.over(dvec2(250.0, 1.0), |_| 2.0).unwrap() > 7.0 && r.over(dvec2(250.0, 12.0), |_| 2.0).is_none());
        let (top, side) = r.build(|_| 2.0, |_| true);
        // 点は 4m おきなので、切った端は 296m か 300m になる
        assert!((top.seen_from_above() - 298.0 * 8.2).abs() < 20.0, "{}", top.seen_from_above());
        assert!(side.pos.iter().map(|p| p.z).fold(f64::MAX, f64::min) < 1.6);
        assert!(!r.cars().is_empty());
    }

    #[test]
    fn shifted_items_keep_their_shape() {
        let file = std::env::temp_dir().join(format!("light-bim-shift-{}.lbim", std::process::id()));
        let _ = std::fs::remove_file(&file);
        {
            let mut doc = Doc::open(&file).unwrap();
            light_bim::build::create(&mut doc, light_bim::build::Template::Blank);
            let mut s = Yard::new(&mut doc, "試験", HERE);
            let id = s.ty(plain("床", Role::Floor, Material::Concrete, 1, [200; 3], METAL));
            let mut m = Soup::default();
            m.block(DVec3::new(3.0, 4.0, 0.0), DVec2::X, DVec3::splat(-1.0), DVec3::splat(1.0), BASE);
            s.lump(id, &m, 0.0);
            s.shot("上空から", [1.0, 2.0, 3.0], 0.0, 0.0, |_| {});
            let mut items = s.b.items;
            shift(&mut items, dvec2(-600.0, 1000.0), "梅田");
            let at = items.iter().find_map(|i| i.1.as_ref()?.element().map(|e| e.body.clone()));
            let Some(Body::Mesh { at, .. }) = at else { panic!() };
            assert_eq!((at.x, at.y), (-597_000.0, 1_004_000.0));
            let eye = items.iter().find_map(|i| if let Some(Item::Scenery(s)) = &i.1 { Some((s.eye, s.name.clone())) } else { None }).unwrap();
            assert_eq!(eye, ([-599.0, 1002.0, 3.0], "梅田 上空から".to_string()));
        }
        light_bim::save::forget(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
    }
}
