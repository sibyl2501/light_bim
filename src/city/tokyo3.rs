//! 第3新東京市。アニメ作品に出てくる架空の都市を題材に、昇降するビル、装甲の扉、地下の空洞という仕組みを取り入れて作った街。
//! 建物の外観と配置は、この中で決めたもので、作品の設定画を写したものではない。
//!
//! 地形は、箱根の芦ノ湖の北岸の標高データを使い、街の範囲だけを平らにする。
//! 縦穴と扉は lift.rs、地下の空洞は geofront.rs、広い地形は terrain.rs が作る。
//! 長さは m、時刻は秒。原点は街の中心で、高さ 0 は街の地盤（標高735m）。

use super::Frame;
use super::common::{self, Area, Crowd};
use super::deck::rings;
use super::geofront::{self, CEILING, Hole};
use super::gml::Rings;
use super::land::{self, Dem, Land};
use super::lift::{Shaft, Trip};
use super::night::Night;
use super::osm::{Map, Way};
use super::roads::{Net, steps, widen};
use super::shell::{self, FINS, GLAZED, GRID, RIBBON, Style};
use super::site::{METAL, SLAB, Skin, TILE, Yard, coat, mm, part, plain, skin, snap};
use super::soup::Soup;
use super::street::{Mood, Spread, furnish, pick};
use super::terrain::{Relief, Ring, noise};
use crate::build::{Items, corners};
use crate::doc::*;
use crate::geometry::BASE;
use crate::paint::FIRST;
use crate::parts::Part;
use crate::region::{self, Region};
use crate::render::Settings;
use anyhow::{Result, ensure};
use glam::{DVec2, DVec3, dvec2, dvec3};
use rayon::prelude::*;
use std::path::Path;

const HERE: Frame = Frame { lat: 35.2460, lon: 138.9895 };
const SOURCE: &str = "地理院タイル（標高タイル）を加工して作成。街、昇降する建物、地下の空洞は、アニメ作品の架空の都市「第3新東京市」を題材にした自作の形で、寸法と配置は推定";

/// 街の地盤の標高
const PLATE: f64 = 735.0;
/// 芦ノ湖の中の1点
const LAKE: DVec2 = dvec2(0.0, -1400.0);
/// 街の縁から、元の地形へなじませる幅
const BLEND: f64 = 150.0;
/// 歩道と敷地の舗装の高さ
const PAVED: f64 = 0.15;

/// 幅の広い道の位置と、外周の道の位置
const MAIN: [f64; 4] = [-450.0, -150.0, 150.0, 450.0];
const EDGE: f64 = 745.0;
/// 道の中心線から敷地の縁まで：幅の広い道、外周の道、細い道
const SIDE: [f64; 3] = [17.0, 12.0, 7.5];

/// 平らにする範囲。中央の十字形と、西、東、北へ出る道の口。
const FLATS: [(DVec2, DVec2); 7] = [
    (dvec2(-760.0, -470.0), dvec2(760.0, 470.0)),
    (dvec2(-470.0, -760.0), dvec2(470.0, 760.0)),
    (dvec2(-810.0, 130.0), dvec2(-760.0, 170.0)),
    (dvec2(-810.0, -170.0), dvec2(-760.0, -130.0)),
    (dvec2(760.0, 130.0), dvec2(810.0, 170.0)),
    (dvec2(760.0, -170.0), dvec2(810.0, -130.0)),
    (dvec2(130.0, 760.0), dvec2(170.0, 800.0)),
];

/// 平らにする範囲までの距離。中なら 0。
fn away(p: DVec2) -> f64 {
    FLATS.iter().map(|(a, b)| ((p - (*a + *b) / 2.0).abs() - (*b - *a) / 2.0).max(DVec2::ZERO).length()).fold(f64::MAX, f64::min)
}

fn smooth(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 街の周りの地形
struct Hills {
    dem: Dem,
    /// 湖の水面の高さ
    lake: f64,
    /// 北の平地へ下る道の中心線（高さを含む）。周りには森を作らない。
    road: Vec<DVec3>,
}

impl Hills {
    fn new(mut dem: Dem) -> Hills {
        dem.lake(LAKE);
        dem.reshape(|_, z, _| z - PLATE);
        let mut hills = Hills { lake: dem.z(LAKE), dem, road: vec![] };
        hills.road = viaduct(&hills);
        hills
    }

    /// 街の縁になじませた、地面の高さ
    fn z(&self, p: DVec2) -> f64 {
        let k = smooth(away(p) / BLEND);
        if k == 0.0 { 0.0 } else { self.dem.z(p) * k }
    }

    fn steep(&self, p: DVec2) -> f64 {
        const D: f64 = 15.0;
        dvec2(self.z(p + DVec2::X * D) - self.z(p - DVec2::X * D), self.z(p + DVec2::Y * D) - self.z(p - DVec2::Y * D)).length() / (2.0 * D)
    }

    /// 森の濃さ（0〜1）。急な所ほど濃く、平らな所は草地になる。
    fn forest(&self, p: DVec2) -> f64 {
        if self.dem.is_water(p) {
            return 0.0;
        }
        let road = if p.y < 760.0 { f64::MAX } else { self.road.iter().map(|q| q.truncate().distance_squared(p)).fold(f64::MAX, f64::min).sqrt() };
        smooth((self.steep(p) - 0.05) / 0.10 + (noise(p, 170.0, 501) - 0.5) * 2.2) * smooth((away(p) - 6.0) / 30.0) * smooth((road - 16.0) / 14.0)
    }

    /// 森の木の高さを加えた、地形の上の面。水面の下では、湖の底まで下げる。
    fn top(&self, p: DVec2) -> f64 {
        if self.dem.is_water(p) {
            return self.lake - 5.0;
        }
        let f = self.forest(p);
        self.z(p) + if f == 0.0 { 0.0 } else { f * (5.0 + 5.0 * noise(p, 13.0, 502) + 4.0 * noise(p, 45.0, 503)) }
    }

    /// 上から見た色
    fn color(&self, p: DVec2) -> [u8; 3] {
        let f = self.forest(p);
        let (dark, pale) = (dvec3(38.0, 60.0, 30.0), dvec3(72.0, 92.0, 44.0));
        // 木の茂みごとの明暗と、尾根や谷ごとの色の違い
        let crown = 0.72 + 0.5 * noise(p, 6.5, 504) + 0.14 * noise(p, 2.6, 505);
        let wood = dark.lerp(pale, 0.65 * noise(p, 120.0, 506) + 0.35 * noise(p, 31.0, 507)) * crown;
        let grass = dvec3(104.0, 118.0, 60.0).lerp(dvec3(138.0, 134.0, 78.0), noise(p, 90.0, 508)) * (0.9 + 0.2 * noise(p, 5.0, 509));
        let rock = dvec3(120.0, 112.0, 98.0) * (0.75 + 0.5 * noise(p, 9.0, 510));
        let bare = smooth((self.steep(p) - 1.05) / 0.35);
        // 岸の砂地
        let shore = (0..8).filter(|i| self.dem.is_water(p + DVec2::from_angle(*i as f64 * std::f64::consts::FRAC_PI_4) * 14.0)).count() as f64 / 4.0;
        let c = grass.lerp(wood, f).lerp(rock, bare).lerp(dvec3(150.0, 142.0, 122.0), shore.min(1.0));
        c.to_array().map(|v| v.clamp(0.0, 255.0) as u8)
    }

    /// 地形と湖面、街の近くの木
    fn build(&self, s: &mut Yard) -> Result<()> {
        const RINGS: [Ring; 3] = [Ring { half: 1200.0, cell: 10.0, dots: 2048 }, Ring { half: 3600.0, cell: 40.0, dots: 2048 }, Ring { half: 5160.0, cell: 120.0, dots: 1536 }];
        let relief = Relief { at: DVec2::ZERO, rings: &RINGS, z: &|p| self.top(p), shown: &|p| away(p) > 0.0, color: &|p| self.color(p), slot: FIRST, hem: 1.2 };
        for (k, sheet) in relief.build()?.into_iter().enumerate() {
            s.drape(&format!("箱根の地形 {}mの升目", RINGS[k].cell), sheet, FIRST + k as u8);
        }
        // 下に敷く粗い地形。遠くから見て、区画の間に細いすき間ができたときに、空の色が見えないようにする。
        // 離れた所では深く敷き、街の近くでは、地下の空洞の壁と重ならないように浅く敷く。
        let under = |p: DVec2, reach: f64, low: f64| (0..9).map(|i| self.top(p + (dvec2((i % 3) as f64, (i / 3) as f64) - 1.0) * reach)).fold(f64::MAX, f64::min) - low;
        let far = Relief { rings: &[Ring { half: 5160.0, cell: 120.0, dots: 256 }], z: &|p| under(p, 60.0, 10.0), shown: &|p| away(p) > 170.0, slot: FIRST + 3, hem: 0.35, ..relief };
        let near = Relief { rings: &[Ring { half: 1000.0, cell: 40.0, dots: 256 }], z: &|p| under(p, 20.0, 6.0), shown: &|p| (0.1..230.0).contains(&away(p)), slot: FIRST + 4, ..far };
        for (name, r) in [("遠く", &far), ("街の近く", &near)] {
            s.drape(&format!("箱根の地形の下敷き {name}"), r.build()?.remove(0), r.slot);
        }
        let id = s.ty(plain("芦ノ湖の水面", Role::Site, Material::Concrete, 35, [40, 70, 84], METAL));
        for t in self.water().tiles(1000.0) {
            s.lump(id, &t, 0.0);
        }
        self.trees(s);
        Ok(())
    }

    /// 湖の水面。岸では、地形の下に少し入り込ませる。
    fn water(&self) -> Soup {
        const S: f64 = 40.0;
        let n = (5160.0 / S) as i32;
        let wet = |x: i32, y: i32| (0..9).any(|i| self.dem.is_water((dvec2(x as f64, y as f64) + dvec2((i % 3) as f64, (i / 3) as f64) / 2.0) * S));
        let mut out = Soup::default();
        for y in -n..n {
            for x in (-n..n).filter(|x| wet(*x, y)) {
                let o = dvec2(x as f64, y as f64) * S;
                out.face(&[corners(o, o + S).into_iter().map(|p| p.extend(self.lake)).collect()], BASE);
            }
        }
        out
    }

    /// 街の縁から見える斜面の木。森の面より少し高いものを混ぜて、輪郭に凹凸を付ける。
    fn trees(&self, s: &mut Yard) {
        let wood = [("山の木 高さ10m", Part::Tree, 7500.0, 10_000.0), ("山の木 高さ14m", Part::Tree, 9000.0, 14_000.0), ("山の杉 高さ16m", Part::Conifer, 6000.0, 16_000.0)].map(|(n, p, w, h)| s.ty(part(n, p, [w, w, h], None)));
        let mut used = Spread::new();
        for i in 0..26_000 {
            let p = dvec2(pick(i, 511) - 0.5, pick(i, 512) - 0.5) * 2150.0;
            let d = away(p);
            if !(5.0..260.0).contains(&d) || self.dem.is_water(p) || pick(i, 513) > (0.18 + self.forest(p)) * (1.2 - d / 300.0) || !used.clear(p, 7.0) {
                continue;
            }
            used.add(p);
            s.b.object(wood[(pick(i, 514) * 3.0) as usize], (p.extend(self.z(p) - 0.3) * 1000.0).round(), snap(pick(i, 515) * 360.0, 45.0));
        }
    }
}

/// 南北か東西に延びる道
struct Street {
    /// true なら x = pos の、南北の道
    along_y: bool,
    pos: f64,
    from: f64,
    to: f64,
    /// 道の種類。SIDE の番号。
    rank: usize,
}

impl Street {
    fn at(&self, t: f64) -> DVec2 {
        if self.along_y { dvec2(self.pos, t) } else { dvec2(t, self.pos) }
    }
    fn lanes(&self) -> usize {
        [6, 4, 2][self.rank]
    }
    /// 車道の幅の半分。roads.rs の車線の幅に合わせる。
    fn half(&self) -> f64 {
        self.lanes() as f64 * 1.5 + 0.4
    }
}

/// 街の道：300m おきの幅の広い道、外周の道、その間の細い道
fn streets() -> Vec<Street> {
    let mut out = vec![];
    for along_y in [true, false] {
        let mut add = |pos, from, to, rank| out.push(Street { along_y, pos, from, to, rank });
        for pos in MAIN {
            // 東西の道の2本はトンネルへ、南北の道の1本は橋へつながる
            let (from, to) = if !along_y && pos.abs() == 150.0 { (-805.0, 805.0) } else if along_y && pos == 150.0 { (-EDGE, 800.0) } else { (-EDGE, EDGE) };
            add(pos, from, to, 0);
        }
        for pos in [-EDGE, EDGE] {
            add(pos, -450.0, 450.0, 1);
        }
        for pos in [-300.0, 300.0] {
            add(pos, -EDGE, EDGE, 2);
        }
        for pos in [-600.0, 600.0] {
            add(pos, -450.0, 450.0, 2);
        }
        // 中央の区画には、車の道を通さない
        add(0.0, -EDGE, -150.0, 2);
        add(0.0, 150.0, EDGE, 2);
    }
    out
}

/// 道の中心線、横断歩道、信号機を、地図の線の形にする
fn ways(list: &[Street]) -> Vec<Way> {
    let way = |tags: &[(&str, &str)], line: Vec<DVec2>| Way { tags: tags.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), line };
    let mut out = vec![];
    for a in list {
        let mut stops = vec![a.from, a.to];
        for b in list.iter().filter(|b| b.along_y != a.along_y) {
            if !(a.from..=a.to).contains(&b.pos) || !(b.from..=b.to).contains(&a.pos) {
                continue;
            }
            stops.push(b.pos);
            let p = a.at(b.pos);
            if a.along_y && a.rank < 2 && b.rank < 2 {
                out.push(way(&[("highway", "traffic_signals")], vec![p]));
            }
            // 道 a を渡る横断歩道。細い道との交差点では、細い道だけに付ける。
            for (sign, more) in [(-1.0, b.pos > a.from), (1.0, b.pos < a.to)] {
                if more && (a.rank == 2 || b.rank < 2) {
                    let c = a.at(b.pos + sign * (b.half() + 4.6));
                    let n = (a.at(1.0) - a.at(0.0)).perp() * (a.half() + 0.5);
                    out.push(way(&[("highway", "footway"), ("footway", "crossing")], vec![c - n, c + n]));
                }
            }
        }
        stops.sort_by(f64::total_cmp);
        stops.dedup();
        let kind = ["primary", "secondary", "residential"][a.rank];
        out.push(way(&[("highway", kind), ("lanes", &a.lanes().to_string())], stops.into_iter().map(|t| a.at(t)).collect()));
    }
    out
}

/// 街区の使い方
#[derive(Clone, Copy, PartialEq, Debug)]
enum Use {
    /// 昇降するビル
    Towers,
    /// 迎撃のときに地下から上がる施設と、昇降するビル
    Guard,
    Park,
    /// 中層の建物
    Blocks,
    Homes,
    /// 厚い壁の避難所
    Shelter,
    /// 湖に面した、太陽光を集める施設
    Mirrors,
}

/// 道に囲まれた街区。lo〜hi は、歩道を除いた範囲。
struct Lot {
    lo: DVec2,
    hi: DVec2,
    of: Use,
    seed: usize,
}

impl Lot {
    fn mid(&self) -> DVec2 {
        (self.lo + self.hi) / 2.0
    }
}

/// 150m おきの街区。中央の区画は plaza が作るので除く。
fn lots() -> Vec<Lot> {
    // 街区の縁：道の位置と、道の種類
    let edge = |v: f64| if v.abs() == 750.0 { EDGE.copysign(v) - SIDE[1].copysign(v) } else { v };
    let side = |v: f64| if MAIN.contains(&v) { SIDE[0] } else if v.abs() == 750.0 { 0.0 } else { SIDE[2] };
    let mut out = vec![];
    for (i, j) in (0..10).flat_map(|j| (0..10).map(move |i| (i, j))) {
        let o = dvec2(i as f64, j as f64) * 150.0 - 750.0;
        let c = (o + 75.0).abs();
        if c.min_element() > 450.0 || c.max_element() < 150.0 {
            continue;
        }
        let seed = i + j * 10;
        let (lo, hi) = (dvec2(edge(o.x) + side(o.x), edge(o.y) + side(o.y)), dvec2(edge(o.x + 150.0) - side(o.x + 150.0), edge(o.y + 150.0) - side(o.y + 150.0)));
        let r = pick(seed, 521);
        let of = if c.max_element() < 450.0 {
            if r < 0.09 { Use::Park } else if r < 0.34 { Use::Guard } else { Use::Towers }
        } else if j < 2 {
            if r < 0.6 { Use::Mirrors } else { Use::Park }
        } else if r < 0.12 {
            Use::Park
        } else if r < 0.22 {
            Use::Shelter
        } else if r < 0.55 {
            Use::Homes
        } else {
            Use::Blocks
        };
        out.push(Lot { lo, hi, of, seed });
    }
    out
}

/// 昇降するビルの足元の広場に置くもの
#[derive(Clone, Copy, PartialEq, Debug)]
enum Patch {
    /// 木のある芝生
    Lawn,
    /// 舗装の上の並木
    Trees,
    /// 低い店や待合所
    Pavilion,
}

/// 縦穴と、開いた扉の縁を避けて、広場に並べる区画（範囲と種類）
fn patches(lots: &[Lot], lifts: &[Lift]) -> Vec<(DVec2, DVec2, Patch)> {
    let core = lots.iter().filter(|l| matches!(l.of, Use::Towers | Use::Guard)).map(|l| (l.lo, l.hi));
    let keep: Vec<_> = lifts.iter().map(|l| mm(&l.shaft.ring(6.0))).collect();
    let mut out = vec![];
    for (lo, hi) in core.chain([(dvec2(-133.0, -133.0), dvec2(133.0, 133.0))]) {
        let n = ((hi - lo) / 21.0).round();
        let step = (hi - lo) / n;
        for (i, j) in (0..n.x as usize).flat_map(|i| (0..n.y as usize).map(move |j| (i, j))) {
            let o = lo + step * dvec2(i as f64, j as f64);
            let (a, b) = (o + 2.5, o + step - 2.5);
            let r = pick((a.x + 5000.0) as usize * 131 + (a.y + 5000.0) as usize, 591);
            let of = if r < 0.40 { Patch::Lawn } else if r < 0.58 { Patch::Trees } else if r < 0.72 { Patch::Pavilion } else { continue };
            if keep.iter().all(|k| region::overlap(k, &mm(&corners(a, b))) == 0.0) {
                out.push((a, b, of));
            }
        }
    }
    out
}

/// 1回の再生の長さと、時刻表：収容、迎撃の施設が上がる、下がる、復帰
const END: f64 = 84.0;

/// 地下と地上の間を動く建物
struct Lift {
    shaft: Shaft,
    tall: f64,
    /// 外観の番号。GUARD なら、迎撃の施設。
    kind: usize,
    number: String,
    trip: Trip,
}

const GUARD: usize = 6;

impl Lift {
    /// 地上に出ているのが、ふだんの状態か
    fn up(&self) -> bool {
        self.kind != GUARD
    }
    /// 動く高さ。屋上の設備まで扉の下に収まり、低いビルも空洞の天井から下がって見える値。
    fn drop(&self) -> f64 {
        self.tall + 36.0
    }
}

/// 街の中央からの距離 d での、ビルの高さの目安
fn height(d: f64) -> f64 {
    62.0 + 150.0 * (-(d / 300.0).powi(2)).exp()
}

/// 昇降する建物の配置。番号は、北西から順に付ける。
fn lifts(lots: &[Lot]) -> Vec<Lift> {
    let mut list: Vec<(DVec2, DVec2, DVec2, f64, usize)> = vec![];
    // 中央の区画には、いちばん高いビルを9棟まとめる
    for (i, j) in (0..3).flat_map(|j| (0..3).map(move |i| (i, j))) {
        let (c, n) = (dvec2(i as f64 - 1.0, j as f64 - 1.0) * 86.0, 900 + i + j * 3);
        let half = if (i, j) == (1, 1) { dvec2(23.0, 23.0) } else { dvec2(18.0 + 4.0 * pick(n, 531), 17.0 + 4.0 * pick(n, 532)) };
        let tall = if (i, j) == (1, 1) { 245.0 } else { 150.0 + 62.0 * pick(n, 533) };
        list.push((c, if (i + j) % 2 == 0 { DVec2::X } else { DVec2::Y }, half, tall, n));
    }
    for l in lots.iter().filter(|l| matches!(l.of, Use::Towers | Use::Guard)) {
        let (c, n) = (l.mid(), l.seed);
        let tall = |k: usize| height(c.length()) * (0.78 + 0.5 * pick(n * 7 + k, 534));
        let guard = l.of == Use::Guard;
        if !guard && pick(n, 535) < 0.2 {
            list.push((c, DVec2::X, dvec2(25.0, 27.0), tall(0) * 1.12, n));
            continue;
        }
        // 2棟を、東西か南北に並べる。扉は、並ぶ向きと直角に開く。
        let (d, e) = if pick(n, 536) < 0.5 { (DVec2::X, DVec2::Y) } else { (DVec2::Y, DVec2::X) };
        for (k, s) in [(0, -1.0), (1, 1.0)] {
            let small = guard && k == 1;
            let half = if small { dvec2(14.0, 13.0) } else { dvec2(20.0 + 9.0 * pick(n * 7 + k, 537), 14.0 + 5.0 * pick(n * 7 + k, 538)) };
            list.push((c + d * s * 30.0, e, half, if small { 40.0 + 14.0 * pick(n, 539) } else { tall(k) }, if small { n + 10_000 } else { n * 7 + k }));
        }
    }
    list.sort_by(|a, b| b.0.y.total_cmp(&a.0.y).then(a.0.x.total_cmp(&b.0.x)));
    list.into_iter().enumerate().map(|(i, (at, along, half, tall, seed))| {
        let guard = seed >= 10_000;
        let (far, late) = ((at.length() / 640.0).min(1.0), pick(seed, 541));
        let trip = if guard {
            Trip { leave: 32.0 + 3.0 * late, run: 4.5, back: 47.0 + 2.0 * late }
        } else {
            // 外側のビルから順に下り、内側のビルから順に戻る
            Trip { leave: 3.0 + 6.5 * (1.0 - far) + 1.5 * late, run: 8.0 + tall / 26.0, back: 55.0 + 6.0 * far + 1.5 * late }
        };
        let kind = if guard { GUARD } else if tall > 225.0 { 4 } else { (pick(seed, 542) * GUARD as f64) as usize };
        Lift { shaft: Shaft { at, along, half, top: PAVED }, tall, kind, number: format!("{:02}", i + 1), trip }
    }).collect()
}

const BLUE: Skin = skin(6, [112, 136, 152], METAL, Style { floor: 4.0, bay: 1.8, pier: 0.14, band: 0.9, ..GLAZED });
const PALE: Skin = skin(14, [214, 214, 208], SLAB, Style { floor: 4.0, band: 1.9, lift: 0.5, ..RIBBON });
const SLATE: Skin = skin(14, [74, 82, 92], METAL, Style { floor: 4.0, bay: 3.0, pier: 0.8, band: 1.3, deep: 0.7, ..FINS });
const STONE: Skin = skin(31, [176, 172, 162], SLAB, Style { floor: 4.0, bay: 3.4, pier: 1.3, band: 1.8, ..GRID });
const WHITE: Skin = skin(1, [226, 230, 230], METAL, Style { floor: 4.0, bay: 3.6, pier: 0.5, band: 1.5, deep: 0.5, ..FINS });
const STEEL: Skin = skin(6, [150, 158, 160], METAL, Style { floor: 4.0, bay: 2.4, pier: 0.2, band: 1.4, ..GLAZED });

/// 角を cut だけ落とした長方形
fn octagon(h: DVec2, cut: f64) -> Vec<DVec2> {
    let (x, y, c) = (h.x, h.y, cut);
    [(c - x, -y), (x - c, -y), (x, c - y), (x, y - c), (x - c, y), (c - x, y), (-x, y - c), (-x, c - y)].map(|p| dvec2(p.0, p.1)).to_vec()
}

fn rect(x: (f64, f64), y: (f64, f64)) -> Vec<DVec2> {
    corners(dvec2(x.0, y.0), dvec2(x.1, y.1))
}

/// 外観 kind のビルの、段ごとの輪郭（縦穴の向きを x とした位置）、高さの範囲、仕上げ
fn tiers(kind: usize, h: DVec2, tall: f64) -> Vec<(Vec<DVec2>, (f64, f64), Skin)> {
    let whole = rect((-h.x, h.x), (-h.y, h.y));
    match kind {
        0 => vec![(octagon(h, 4.0), (0.0, tall), BLUE)],
        // 横に続く窓の棟と、その脇の設備の塔
        1 => vec![(rect((-h.x, h.x - 7.0), (-h.y, h.y)), (0.0, tall), PALE), (rect((h.x - 7.0, h.x), (-h.y * 0.6, h.y * 0.6)), (0.0, tall + 4.0), SLATE)],
        2 => vec![(whole, (0.0, tall), SLATE)],
        // 上の段を内側に寄せる
        3 => vec![(whole, (0.0, tall * 0.56), STONE), (octagon(h - 4.5, 3.0), (tall * 0.56, tall), BLUE)],
        4 => vec![(octagon(h, h.min_element() * 0.42), (0.0, tall * 0.8), WHITE), (octagon(h - 5.0, h.min_element() * 0.34), (tall * 0.8, tall), STEEL)],
        // 高さの違う2棟を、途中の階でつなぐ
        _ => vec![(rect((-h.x, -2.5), (-h.y, h.y)), (0.0, tall), STEEL), (rect((2.5, h.x), (-h.y, h.y)), (0.0, tall * 0.84), PALE), (rect((-2.5, 2.5), (-h.y * 0.5, h.y * 0.5)), (0.0, tall * 0.7), SLATE)],
    }
}

impl Lift {
    /// 縦穴の向きの位置から、街の位置へ
    fn place(&self, p: DVec2) -> DVec2 {
        self.shaft.at + self.shaft.along * p.x + self.shaft.along.perp() * p.y
    }

    /// 建物の部材を作り、その番号を返す
    fn body(&self, s: &mut Yard, roof: Id) -> Vec<Id> {
        let h = self.shaft.half - 0.6;
        let along = self.shaft.along;
        // 迎撃の施設は、下がった位置に作る
        let z0 = PAVED - if self.up() { 0.0 } else { self.drop() };
        let mut out = vec![];
        let mut night = Night::default();
        let mut deck = Soup::default();
        // 足元の台。地下から見上げると、底の面と補強の梁が見える。
        deck.block(self.shaft.at.extend(z0), along, (-h).extend(-5.0), h.extend(0.0), BASE);
        deck.face(&[[(-1.0, -1.0), (-1.0, 1.0), (1.0, 1.0), (1.0, -1.0)].map(|(x, y)| self.place(h * dvec2(x, y)).extend(z0 - 5.0)).to_vec()], BASE);
        if self.up() {
            for (k, (ring, z, look)) in tiers(self.kind, h, self.tall).into_iter().enumerate() {
                let ring: Vec<DVec2> = ring.into_iter().map(|p| self.place(p)).collect();
                let style = if z.0 > 0.0 { Style { ground: look.style.floor, ..look.style } } else { look.style };
                let shell = shell::from_outline(&ring, &[], &style, (z.0 + z0, z.1 + z0), None);
                let id = s.ty(coat(&look));
                out.extend(s.lump(id, &shell.wall, along.to_angle()));
                out.extend(s.lump(roof, &shell.top, along.to_angle()));
                if k == 0 || z.1 >= self.tall {
                    night.beacons(&ring, z.1 + z0);
                }
            }
        } else {
            out.extend(self.guard(s, h, z0));
        }
        let id = s.ty(plain("昇降するビルの台", Role::Girder, Material::Steel, 1, [70, 74, 80], METAL));
        out.extend(s.lump(id, &deck, along.to_angle()));
        for (g, m) in &night.lit {
            let (name, tint) = g.tint();
            let id = s.ty(plain(&format!("照明 {name}"), Role::Object, Material::Panel, 41, tint, METAL));
            out.extend(s.lump(id, m, 0.0));
        }
        out
    }

    /// 迎撃の施設：格子状の発射口のある箱と、屋上の砲塔
    fn guard(&self, s: &mut Yard, h: DVec2, z0: f64) -> Vec<Id> {
        let (at, a, tall) = (self.shaft.at.extend(z0), self.shaft.along, self.tall);
        let (mut wall, mut dark, mut gun) = (Soup::default(), Soup::default(), Soup::default());
        let core = h - dvec2(2.0, 0.6);
        wall.block(at, a, (-core).extend(0.0), core.extend(tall - 8.0), BASE);
        for x in [-1.0, 1.0] {
            // 発射口：前後の面に、深い枠を格子に並べる
            let (n, m) = (5, ((tall - 16.0) / 4.4) as usize);
            for (i, j) in (0..n).flat_map(|i| (0..m).map(move |j| (i, j))) {
                let step = core.y * 2.0 / n as f64;
                let (y, z) = (-core.y + (i as f64 + 0.5) * step, 5.0 + (j as f64 + 0.5) * 4.4);
                let side = |out: &mut Soup, w: f64, deep: f64| {
                    let (p, q) = (x * core.x, x * (core.x + deep));
                    out.block(at, a, dvec3(p.min(q), y - step * w, z - 4.4 * w), dvec3(p.max(q), y + step * w, z + 4.4 * w), BASE);
                };
                side(&mut dark, 0.36, 0.25);
                // 上と両脇の枠
                for (dy, dz, w, t) in [(-0.44, 0.0, 0.05, 0.46), (0.44, 0.0, 0.05, 0.46), (0.0, 0.44, 0.46, 0.05)] {
                    let (p, q) = (x * core.x, x * (core.x + 1.3));
                    wall.block(at, a, dvec3(p.min(q), y + step * (dy - w), z + 4.4 * (dz - t)), dvec3(p.max(q), y + step * (dy + w), z + 4.4 * (dz + t)), BASE);
                }
            }
        }
        // 屋上の砲塔。2本の砲身を、縦穴の向きに出す。
        for y in [-0.5, 0.5] {
            let c = at + (a.perp() * core.y * y).extend(tall - 8.0);
            gun.column(c, 4.2, 2.4, BASE);
            gun.block(c, a, dvec3(-4.0, -3.0, 2.4), dvec3(3.0, 3.0, 5.6), BASE);
            for d in [-1.3, 1.3] {
                gun.block(c, a, dvec3(3.0, d - 0.35, 3.6), dvec3(10.0, d + 0.35, 4.3), BASE);
            }
        }
        [(plain("迎撃の施設 外壁", Role::Wall, Material::Steel, 14, [96, 106, 98], METAL), wall), (plain("迎撃の施設 発射口", Role::Wall, Material::Steel, 5, [28, 30, 32], METAL), dark), (plain("迎撃の施設 砲塔", Role::Object, Material::Steel, 1, [66, 74, 72], METAL), gun)]
            .into_iter().filter_map(|(t, m)| { let id = s.ty(t); s.lump(id, &m, a.to_angle()) }).collect()
    }

    /// 建物と扉を置き、動きを付ける
    fn build(&self, s: &mut Yard, roof: Id, plate: [Id; 2]) {
        let up = self.up();
        let name = if up { "昇降ビル" } else { "迎撃施設" };
        let body = self.body(s, roof);
        s.motion(&format!("{name} {}", self.number), body, self.trip.poses(if up { -self.drop() } else { self.drop() }, END));
        let turns = if up { self.trip.after() } else { self.trip.around() };
        for (side, text) in [(-1.0, "1枚目"), (1.0, "2枚目")] {
            let (a, b) = self.shaft.door(side, !up, &self.number);
            let members = [(plate[0], a), (plate[1], b)].iter().filter_map(|(t, m)| s.lump(*t, m, self.shaft.along.to_angle())).collect();
            s.motion(&format!("{name} {} の扉 {text}", self.number), members, self.shaft.swing(side, !up, &turns, END));
        }
    }
}

/// 動かない建物の立体。仕上げごとにまとめる。
struct Fixed {
    walls: Vec<(Skin, Soup)>,
    top: Soup,
    tiles: Soup,
    glass: Soup,
    mirror: Soup,
    frame: Soup,
    night: Night,
    /// 建物の輪郭。人や木を置かない所。
    taken: Vec<Vec<DVec2>>,
}

const COMMON: [Skin; 8] = [
    skin(14, [204, 200, 190], SLAB, Style { floor: 3.3, bay: 0.0, band: 1.3, lift: 0.9, ..RIBBON }),
    skin(8, [150, 116, 92], TILE, Style { floor: 3.4, bay: 3.4, pier: 1.6, band: 1.7, ..GRID }),
    skin(31, [186, 182, 172], SLAB, Style { floor: 3.7, ..GRID }),
    skin(14, [150, 158, 162], METAL, Style { floor: 3.7, ..RIBBON }),
    skin(6, [140, 158, 164], METAL, Style { floor: 3.8, ..GLAZED }),
    skin(14, [222, 220, 214], SLAB, Style { floor: 3.3, bay: 0.0, band: 1.2, lift: 0.8, ..RIBBON }),
    skin(8, [108, 100, 92], TILE, Style { floor: 3.5, bay: 3.2, pier: 1.4, band: 1.6, ..GRID }),
    skin(2, [168, 166, 160], SLAB, Style { floor: 4.0, bay: 5.0, pier: 1.8, band: 2.4, ..GRID }),
];

impl Fixed {
    fn new() -> Fixed {
        Fixed { walls: COMMON.iter().map(|k| (*k, Soup::default())).collect(), top: Soup::default(), tiles: Soup::default(), glass: Soup::default(), mirror: Soup::default(), frame: Soup::default(), night: Night::default(), taken: vec![] }
    }

    fn block(&mut self, ring: Vec<DVec2>, tall: f64, look: usize) {
        let (skin, out) = &mut self.walls[look];
        let shell = shell::from_outline(&ring, &[], &skin.style, (PAVED, PAVED + tall), None);
        out.append(shell.wall);
        self.top.append(shell.top);
        self.taken.push(ring);
    }

    /// 中層の建物を、街区の縁に沿って並べる。中央は中庭にする。
    fn blocks(&mut self, l: &Lot) {
        let size = l.hi - l.lo;
        let n = (size / dvec2(27.0, 25.0)).floor();
        let step = size / n;
        for (i, j) in (0..n.x as usize).flat_map(|i| (0..n.y as usize).map(move |j| (i, j))) {
            let edge = i == 0 || j == 0 || i + 1 == n.x as usize || j + 1 == n.y as usize;
            let k = l.seed * 100 + i * 10 + j;
            if !edge || pick(k, 551) < 0.08 {
                continue;
            }
            let o = l.lo + step * dvec2(i as f64, j as f64);
            let gap = dvec2(1.6 + 2.0 * pick(k, 552), 1.6 + 2.0 * pick(k, 553));
            let tall = 9.0 + 30.0 * pick(k, 554).powi(2);
            self.block(corners(o + gap, o + step - gap), tall, (pick(k, 555) * COMMON.len() as f64) as usize);
        }
    }

    /// 切妻屋根の住宅を並べる
    fn homes(&mut self, l: &Lot) {
        let size = l.hi - l.lo;
        let n = (size / dvec2(13.5, 15.5)).floor();
        let step = size / n;
        for (i, j) in (0..n.x as usize).flat_map(|i| (0..n.y as usize).map(move |j| (i, j))) {
            let k = l.seed * 400 + i * 20 + j;
            // 3列ごとに、奥の住宅へ入る道を空ける
            if j % 3 == 2 || pick(k, 561) < 0.06 {
                continue;
            }
            let c = l.lo + step * dvec2(i as f64 + 0.5, j as f64 + 0.5);
            let h = dvec2(3.9 + 0.9 * pick(k, 562), 3.4 + 0.8 * pick(k, 563));
            let a = if pick(k, 564) < 0.7 { DVec2::X } else { DVec2::Y };
            let (eave, rise) = (if pick(k, 565) < 0.8 { 5.8 } else { 3.2 }, 1.6);
            let at = c.extend(PAVED);
            let own = &mut self.walls[[0, 5, 2, 3][(pick(k, 566) * 4.0) as usize]].1;
            own.block(at, a, (-h).extend(0.0), h.extend(eave), BASE);
            let p = |x: f64, y: f64, z: f64| at + (a * x + a.perp() * y).extend(z);
            for s in [-1.0, 1.0] {
                let gable = [p(s * h.x, -s * h.y, eave), p(s * h.x, s * h.y, eave), p(s * h.x, 0.0, eave + rise)];
                own.face(&[gable.to_vec()], BASE);
                let (e, y) = (h.x + 0.5, h.y + 0.5);
                let low = eave - rise * 0.5 / h.y;
                let slope = [p(-s * e, s * y, low), p(s * e, s * y, low), p(s * e, 0.0, eave + rise), p(-s * e, 0.0, eave + rise)];
                let list: Vec<DVec3> = slope.iter().rev().copied().collect();
                self.tiles.face(&[list], BASE);
                // 軒先の厚みと、軒の裏
                self.tiles.slab(p(-e, s * (h.y - 0.1) - 0.0, low - 0.12), (a * 2.0 * e).extend(0.0), (a.perp() * s * 0.6).extend(0.0), DVec3::Z * 0.12, BASE);
                // 窓
                for f in 0..(eave / 2.7) as usize {
                    for x in [-0.45, 0.4] {
                        let z = 0.9 + f as f64 * 2.8;
                        let (u, w) = ((a * -s * 1.7).extend(0.0), (a.perp() * s * 0.04).extend(0.0));
                        self.glass.slab(p(x * h.x * 1.2 + s * 0.85, s * h.y, z), u, DVec3::Z * 1.3, w, crate::geometry::WINDOW);
                    }
                }
            }
            self.taken.push(rect((-h.x, h.x), (-h.y, h.y)).into_iter().map(|q| c + a * q.x + a.perp() * q.y).collect());
        }
    }

    /// 壁の厚い、半分が地下に埋まった避難所
    fn shelter(&mut self, l: &Lot) {
        for s in [-1.0, 1.0] {
            let c = l.mid() + dvec2(0.0, s * 28.0);
            let (h, tall) = (dvec2(44.0, 18.0), 8.5);
            let low = rect((-h.x, h.x), (-h.y, h.y)).into_iter().map(|p| c + p).collect::<Vec<_>>();
            let up: Vec<DVec2> = rect((4.0 - h.x, h.x - 4.0), (4.0 - h.y, h.y - 4.0)).into_iter().map(|p| c + p).collect();
            let own = &mut self.walls[7].1;
            for i in 0..4 {
                let j = (i + 1) % 4;
                own.face(&[vec![low[i].extend(PAVED), low[j].extend(PAVED), up[j].extend(tall), up[i].extend(tall)]], BASE);
            }
            own.face(&[up.iter().map(|p| p.extend(tall)).collect()], BASE);
            // 出入口の、前に張り出した枠と、厚い扉
            for x in [-24.0, 0.0, 24.0] {
                let at = (c + dvec2(x, -h.y - 1.0)).extend(PAVED);
                own.block(at, DVec2::X, dvec3(-5.5, 0.0, 0.0), dvec3(5.5, 7.0, 6.2), BASE);
                self.frame.block(at, DVec2::X, dvec3(-3.8, -0.3, 0.0), dvec3(3.8, 0.0, 4.8), BASE);
                let red = self.night.of(super::night::Glow::Red);
                red.block(at, DVec2::X, dvec3(-3.8, -0.35, 5.1), dvec3(3.8, 0.0, 5.4), BASE);
            }
            self.taken.push(low);
        }
    }

    /// 太陽光を集める塔：細い塔の上に、南へ傾けた鏡の板を並べた大きな枠を載せる
    fn mirrors(&mut self, l: &Lot) {
        let size = l.hi - l.lo;
        for (i, j) in (0..3).flat_map(|i| (0..2).map(move |j| (i, j))) {
            let k = l.seed * 10 + i * 2 + j;
            let c = l.lo + size * dvec2((i as f64 + 0.5) / 3.0, 0.27 + 0.46 * j as f64);
            let tall = 24.0 + 12.0 * pick(k, 571) + 14.0 * j as f64;
            self.block(rect((-5.0, 5.0), (-4.0, 4.0)).into_iter().map(|p| c + p).collect(), tall, 4);
            // 枠の中の位置：u は東、v は北へ上る向き、w は枠の表の向き
            let lean = 0.62_f64;
            let (u, v) = (DVec3::X, dvec3(0.0, lean.cos(), lean.sin()));
            let w = u.cross(v);
            let mid = c.extend(tall + 9.0);
            let at = |x: f64, y: f64, z: f64| mid + u * x + v * y + w * z;
            const PANE: DVec2 = dvec2(6.4, 5.4);
            for (x, y) in (-2..3).flat_map(|x| (-1..2).map(move |y| (x as f64, y as f64))) {
                let o = dvec2(x, y) * PANE - PANE / 2.0 + 0.25;
                self.mirror.slab(at(o.x, o.y, 0.0), u * (PANE.x - 0.5), v * (PANE.y - 0.5), w * 0.2, BASE);
                // 板の裏
                let back = [at(o.x, o.y, 0.0), at(o.x, o.y + PANE.y - 0.5, 0.0), at(o.x + PANE.x - 0.5, o.y + PANE.y - 0.5, 0.0), at(o.x + PANE.x - 0.5, o.y, 0.0)];
                self.frame.face(&[back.to_vec()], BASE);
            }
            for y in [-1.0, 1.0] {
                self.frame.slab(at(-16.0, y * 2.7 - 0.3, -0.9), u * 32.0, v * 0.6, w * 0.85, BASE);
            }
            for x in [-10.0, 0.0, 10.0] {
                self.frame.slab(at(x - 0.3, -8.1, -0.9), u * 0.6, v * 16.2, w * 0.85, BASE);
            }
            // 塔の上の、枠を支える柱
            self.frame.column(c.extend(tall - 1.0), 1.5, 9.4, BASE);
        }
    }

    fn build(self, s: &mut Yard) -> Vec<Vec<DVec2>> {
        for (k, m) in &self.walls {
            let id = s.ty(coat(k));
            m.tiles(160.0).iter().for_each(|t| _ = s.lump(id, t, 0.0));
        }
        use Material::{Concrete as RC, Steel};
        for (t, m) in [
            (plain("屋上", Role::Roof, RC, 14, [150, 150, 146], METAL), &self.top),
            (plain("住宅の屋根", Role::Roof, RC, 28, [78, 84, 92], METAL), &self.tiles),
            (plain("住宅の窓", Role::Curtain, Steel, 6, [206, 214, 220], METAL), &self.glass),
            (plain("集光塔の鏡", Role::Curtain, Steel, 39, [118, 146, 168], METAL), &self.mirror),
            (plain("鋼の枠と扉", Role::Trim, Steel, 1, [92, 98, 104], METAL), &self.frame),
        ] {
            let id = s.ty(t);
            m.tiles(160.0).iter().for_each(|t| _ = s.lump(id, t, 0.0));
        }
        common::lights(s, &self.night);
        self.taken
    }
}

/// 敷地の舗装と芝生。道と縦穴の開口を除く。
fn yards(land: &Land, lots: &[Lot], lifts: &[Lift], patches: &[(DVec2, DVec2, Patch)]) -> (Soup, Soup) {
    const S: f64 = 50.0;
    let one = |r: &[DVec2]| Region { outline: mm(r), holes: vec![] };
    let flat: Vec<_> = FLATS.iter().map(|(a, b)| mm(&corners(*a, *b))).collect();
    let flat = region::union(&flat);
    let holes: Vec<Region> = lifts.iter().map(|l| one(&l.shaft.ring(0.0))).collect();
    let park = lots.iter().filter(|l| l.of == Use::Park).map(|l| (l.lo, l.hi));
    let green: Vec<Region> = park.chain(patches.iter().filter(|p| p.2 == Patch::Lawn).map(|p| (p.0, p.1))).map(|(a, b)| one(&corners(a, b))).collect();
    let cells: Vec<DVec2> = (-17..17).flat_map(|x| (-17..17).map(move |y| dvec2(x as f64, y as f64) * S)).collect();
    let parts: Vec<(Soup, Soup)> = cells.par_iter().map(|o| {
        let cell = region::meet(&[one(&corners(*o, *o + S))], &flat);
        let mut cut: Vec<Region> = land.roads.near(*o, *o + S).iter().map(|r| Region { outline: mm(&r[0]), holes: r[1..].iter().map(|h| mm(h)).collect() }).collect();
        cut.extend(holes.iter().cloned());
        let rest = region::minus(&cell, &cut);
        let face = |list: Vec<Region>| {
            let mut out = Soup::default();
            list.iter().for_each(|r| out.face(&rings(r).iter().map(|r| r.iter().map(|p| p.extend(PAVED)).collect()).collect::<Vec<_>>(), BASE));
            out
        };
        (face(region::minus(&rest, &green)), face(region::meet(&rest, &green)))
    }).collect();
    let mut out = (Soup::default(), Soup::default());
    for (a, b) in parts {
        out.0.append(a);
        out.1.append(b);
    }
    out
}

/// 街の北の端から、橋で平地へ下り、西の山へ入るまでの道の中心線（高さを含む）
fn viaduct(hills: &Hills) -> Vec<DVec3> {
    let line = [
        (150.0, 800.0), (150.0, 1080.0), (110.0, 1260.0), (20.0, 1430.0), (-90.0, 1580.0), (-220.0, 1720.0), (-380.0, 1850.0), (-560.0, 1960.0), (-760.0, 2050.0), (-1000.0, 2120.0),
        (-1300.0, 2180.0), (-1700.0, 2230.0), (-2300.0, 2270.0),
    ].map(|p| dvec2(p.0, p.1));
    let mut out = vec![line[0].extend(0.0)];
    for (p, _) in steps(&line, 10.0) {
        let (last, d) = (out[out.len() - 1], out.len() as f64 * 10.0);
        let ground = hills.z(p);
        if ground > last.z + 12.0 {
            break;
        }
        // 平地では、地面より少し高い盛土の上を通す
        let want = ground + 3.5;
        // 勾配は、下りが6%、上りが4%まで
        out.push(p.extend(want.clamp(last.z - 0.06 * smooth(d / 120.0) * 10.0, last.z + 0.04 * smooth(d / 120.0) * 10.0)));
    }
    out
}

fn bridge(s: &mut Yard, hills: &Hills) {
    let line = &hills.road;
    let (mut top, mut side) = (Soup::default(), Soup::default());
    const H: f64 = 10.2;
    let edge = |i: usize, y: f64, z: f64| {
        let d = (line[(i + 1).min(line.len() - 1)] - line[i.saturating_sub(1)]).truncate().normalize_or_zero();
        (line[i].truncate() + d.perp() * y).extend(line[i].z + z)
    };
    for i in 0..line.len() - 1 {
        let quad = |out: &mut Soup, a: (f64, f64), b: (f64, f64)| out.face(&[vec![edge(i, a.0, a.1), edge(i + 1, a.0, a.1), edge(i + 1, b.0, b.1), edge(i, b.0, b.1)]], BASE);
        quad(&mut top, (-H, 0.0), (H, 0.0));
        for k in [-1.0, 1.0] {
            // 地面に近い所では、側面を地面まで下ろして、盛土の擁壁にする
            let deep = line[i].z - hills.z(edge(i, H * k, 0.0).truncate());
            let foot = if deep < 7.0 { -deep.max(0.0) - 3.0 } else { -2.0 };
            for (a, b) in [((H * k, foot), (H * k, 1.0)), ((H * k, 1.0), ((H - 0.3) * k, 1.0)), (((H - 0.3) * k, 1.0), ((H - 0.3) * k, 0.0))] {
                if k < 0.0 { quad(&mut side, b, a) } else { quad(&mut side, a, b) }
            }
        }
        quad(&mut side, (H, -2.0), (-H, -2.0));
        // 橋脚
        let p = line[i];
        let low = hills.z(p.truncate());
        if i % 4 == 2 && p.z - low > 4.0 {
            let d = (line[i + 1] - p).truncate().normalize_or_zero();
            side.block(p, d, dvec3(-1.3, -3.2, low - 2.0 - p.z), dvec3(1.3, 3.2, -3.4), BASE);
            side.block(p, d, dvec3(-1.6, -H + 1.0, -3.4), dvec3(1.6, H - 1.0, -2.0), BASE);
        }
    }
    let id = s.ty(plain("高架の路面", Role::Floor, Material::Concrete, 33, [76, 77, 80], METAL));
    s.spread(id, &top);
    let id = s.ty(plain("道路の高架", Role::Beam, Material::Concrete, 2, [168, 166, 160], METAL));
    s.spread(id, &side);
}

/// 東西の道と、北へ下る道が山へ入る所の、トンネルの口
fn tunnels(s: &mut Yard, hills: &Hills) {
    let (mut wall, mut dark) = (Soup::default(), Soup::default());
    // 口の中央の点と、山へ入る向き
    let mut list = [(-1.0, -150.0), (-1.0, 150.0), (1.0, -150.0), (1.0, 150.0)].map(|(x, y)| (dvec3(x * 808.0, y, 0.0), DVec2::X * x)).to_vec();
    if let [.., a, _, _, _, b] = hills.road[..] {
        list.push((a, (b - a).truncate().normalize_or_zero()));
    }
    for (at, d) in list {
        for (lo, hi) in [(dvec3(0.0, -20.0, -1.0), dvec3(58.0, -10.5, 11.0)), (dvec3(0.0, 10.5, -1.0), dvec3(58.0, 20.0, 11.0)), (dvec3(0.0, -10.5, 7.5), dvec3(58.0, 10.5, 11.0))] {
            wall.block(at, d, lo, hi, BASE);
        }
        dark.block(at, d, dvec3(26.0, -10.5, -0.5), dvec3(27.0, 10.5, 7.5), BASE);
        dark.block(at, d, dvec3(-1.0, -10.5, -0.5), dvec3(26.0, 10.5, 0.0), BASE);
    }
    let id = s.ty(plain("トンネルの口", Role::Wall, Material::Concrete, 2, [138, 138, 130], METAL));
    s.spread(id, &wall);
    let id = s.ty(plain("トンネルの中", Role::Site, Material::Concrete, 33, [40, 41, 43], METAL));
    s.spread(id, &dark);
}

/// 道、舗装、信号、街路樹、人と車
fn town(s: &mut Yard, land: &Land, net: &Net, map: &Map, lots: &[Lot], lifts: &[Lift], patches: &[(DVec2, DVec2, Patch)], taken: &[Vec<DVec2>]) {
    let (stone, lawn) = yards(land, lots, lifts, patches);
    let area = Area { land, net, plans: &[], map, taken };
    area.ground(s, &stone, &land.base(), [[164, 162, 156], [150, 148, 142]]);
    let id = s.ty(plain("公園の芝生", Role::Site, Material::Concrete, 11, [92, 118, 58], METAL));
    s.spread(id, &lawn);
    let blocked = area.blocked();
    let list = furnish(land, &[], Mood { yards: false, cars: false, crowd: 0.7 }, &blocked);
    s.things(&list);
    let cars = net.cars(land, false);
    s.things(&cars);
    let mut night = Night::default();
    night.cars(&cars);
    common::lights(s, &night);
    area.signals(s, &blocked, |_| true);
    // 公園の木と、ビルの足元の人
    let wood = [("公園の木 高さ8m", 6500.0, 8000.0), ("公園の木 高さ12m", 8500.0, 12_000.0)].map(|(n, w, h)| s.ty(part(n, Part::Tree, [w, w, h], None)));
    let mut used = Spread::new();
    for l in lots.iter().filter(|l| l.of == Use::Park) {
        for i in 0..260 {
            let n = l.seed * 300 + i;
            let p = l.lo + (l.hi - l.lo) * dvec2(pick(n, 581), pick(n, 582));
            // 中央の広場を空ける
            if p.distance(l.mid()) > 26.0 && used.clear(p, 7.5) {
                used.add(p);
                s.b.object(wood[(pick(n, 583) < 0.5) as usize], (p.extend(PAVED) * 1000.0).round(), snap(pick(n, 584) * 360.0, 45.0));
            }
        }
    }
    for (k, (a, b, of)) in patches.iter().enumerate().filter(|p| p.1.2 != Patch::Pavilion) {
        for (i, (x, y)) in [(0.22, 0.22), (0.78, 0.24), (0.25, 0.77), (0.76, 0.76)].into_iter().enumerate() {
            // 並木は大きさをそろえ、芝生では、木の大きさと位置を変える
            let (n, plain) = (k * 4 + i, *of == Patch::Trees);
            let p = *a + (*b - *a) * (dvec2(x, y) + if plain { DVec2::ZERO } else { dvec2(pick(n, 592) - 0.5, pick(n, 593) - 0.5) * 0.25 });
            if plain || pick(n, 594) < 0.7 {
                used.add(p);
                s.b.object(wood[(!plain && pick(n, 595) < 0.4) as usize], (p.extend(PAVED) * 1000.0).round(), snap(pick(n, 596) * 360.0, 45.0));
            }
        }
    }
    let mut crowd = Crowd::new();
    let mut place = |lo: DVec2, hi: DVec2, seed: usize, many: usize| {
        for i in 0..many {
            let p = lo + (hi - lo) * dvec2(pick(seed + i, 585), pick(seed + i, 586));
            if !blocked(p) && used.clear(p, 2.0) {
                crowd.stand(p, PAVED, seed + i);
            }
        }
    };
    lots.iter().filter(|l| matches!(l.of, Use::Park | Use::Towers | Use::Guard)).for_each(|l| place(l.lo, l.hi, l.seed * 1000, 14));
    place(dvec2(-130.0, -130.0), dvec2(130.0, 130.0), 990_000, 110);
    s.things(&crowd.list);
}

/// 標高タイルのフォルダ dir から、街を out に作る
pub fn command(dir: &Path, out: &Path) -> Result<()> {
    ensure!(!out.exists(), "{} がすでにある", out.display());
    let time = std::time::Instant::now();
    let hills = Hills::new(Dem::load(HERE, land::WIDE, &land::tiles(dir, land::WIDE)?)?);
    println!("標高の読み込み {:.1}秒  湖面 {:.1}m", time.elapsed().as_secs_f32(), hills.lake + PLATE);
    let mut doc = common::create(out, HERE, SOURCE, &[("ジオフロントの底", geofront::FLOOR * 1000.0), ("ジオフロントの天井", CEILING * 1000.0), ("地面", 0.0)])?;
    let shots = shots(&mut doc);
    doc.commit("視点を保存", shots);

    let mut s = Yard::new(&mut doc, "地形", HERE);
    hills.build(&mut s)?;
    bridge(&mut s, &hills);
    tunnels(&mut s, &hills);
    let items = s.b.items;
    doc.commit("箱根の地形を配置", items);

    let lots = lots();
    let lifts = lifts(&lots);
    let holes: Vec<Hole> = lifts.iter().map(|l| (l.shaft, PAVED - l.drop() - 8.0)).collect();
    let mut s = Yard::new(&mut doc, "ジオフロント", HERE);
    geofront::build(&mut s, &holes);
    let items = s.b.items;
    doc.commit("地下の空洞を配置", items);

    let mut s = Yard::new(&mut doc, "第3新東京市", HERE);
    let mut fixed = Fixed::new();
    for l in &lots {
        match l.of {
            Use::Blocks => fixed.blocks(l),
            Use::Homes => fixed.homes(l),
            Use::Shelter => fixed.shelter(l),
            Use::Mirrors => fixed.mirrors(l),
            Use::Towers | Use::Guard | Use::Park => {}
        }
    }
    let patches = patches(&lots, &lifts);
    for (k, (a, b, _)) in patches.iter().enumerate().filter(|p| p.1.2 == Patch::Pavilion) {
        let inset = dvec2(1.0 + 3.0 * pick(k, 597), 1.0 + 3.0 * pick(k, 598));
        fixed.block(corners(*a + inset, *b - inset), 5.0 + 4.5 * (pick(k, 599) * 3.0).floor(), [2, 4, 7][(pick(k, 600) * 3.0) as usize]);
    }
    let mut taken = fixed.build(&mut s);
    // 扉の縁の縞の上にも、人や木を置かない
    taken.extend(lifts.iter().map(|l| l.shaft.ring(1.2)));
    let streets = streets();
    let map = Map { ways: ways(&streets), ..Default::default() };
    let sites: Vec<Rings> = streets.iter().flat_map(|r| widen(&[r.at(r.from), r.at(r.to)], SIDE[r.rank])).map(|r| vec![region::points(&r).into_iter().map(|p| (p / 1000.0).extend(0.0)).collect()]).collect();
    let net = Net::new(&map.ways, &sites);
    const TILE: f64 = 384.0;
    let tiles: Vec<DVec2> = (-3..3).flat_map(|x| (-3..3).map(move |y| dvec2(x as f64, y as f64) * TILE)).collect();
    let paved = tiles.par_iter().flat_map_iter(|o| net.paved(&sites, &[], *o, *o + TILE, false)).collect();
    let mut flat = hills.dem.clone();
    flat.reshape(|_, _, _| 0.0);
    let land = Land::new(flat, paved, DVec2::splat(-816.0), DVec2::splat(816.0));
    town(&mut s, &land, &net, &map, &lots, &lifts, &patches, &taken);
    let items = s.b.items;
    doc.commit("動かない建物と道を配置", items);

    let mut s = Yard::new(&mut doc, "昇降ビル", HERE);
    let roof = s.ty(plain("屋上", Role::Roof, Material::Concrete, 14, [150, 150, 146], METAL));
    let plate = [s.ty(plain("装甲の扉", Role::Floor, Material::Steel, 14, [112, 118, 122], METAL)), s.ty(plain("扉の印と番号", Role::Trim, Material::Steel, 1, [226, 178, 36], METAL))];
    let (mut yellow, mut black) = (Soup::default(), Soup::default());
    for l in &lifts {
        l.shaft.rim(&mut yellow, &mut black);
        l.build(&mut s, roof, plate);
    }
    s.spread(plate[1], &yellow);
    let id = s.ty(plain("縦穴の縁の縞", Role::Trim, Material::Steel, 1, [30, 31, 33], METAL));
    s.spread(id, &black);
    let items = s.b.items;
    doc.commit("昇降する建物を配置", items);
    println!("昇降する建物 {}棟（うち迎撃の施設 {}）  動き {}  1回の再生 {END}秒", lifts.len(), lifts.iter().filter(|l| !l.up()).count(), doc.data.motions.len());
    common::finish(doc, out, time)
}

fn shots(doc: &mut Doc) -> Items {
    let mut s = Yard::new(doc, "第3新東京市", HERE);
    let day = |s: &mut Settings, hour: f64| (s.hour, s.lens, s.haze) = (hour, 24.0, 0.08);
    // 空の青さが少し残る時刻にして、窓の明かりが白くつぶれないように露出を下げる
    let night = |s: &mut Settings| (s.hour, s.lens, s.haze, s.clouds, s.exposure, s.glow, s.dusk) = (17.8, 24.0, 0.08, 0.1, -1.8, 0.08, Some(true));
    let south = [-420.0, -1500.0, 380.0];
    s.shot("芦ノ湖の上空から街を見る", south, 74.0, -14.0, |s| day(s, 14.0));
    s.shot("東の山の上から", [1150.0, -620.0, 330.0], 152.0, -14.0, |s| day(s, 10.0));
    s.shot("中央の区画の上空から", [-330.0, -420.0, 260.0], 52.0, -24.0, |s| day(s, 13.0));
    s.shot("中央の大通り", [146.0, -420.0, 1.9], 97.0, 13.0, |s| (s.hour, s.lens, s.haze) = (13.0, 20.0, 0.2));
    s.shot("縦穴と扉", [-150.0, -150.0, 34.0], 48.0, -28.0, |s| day(s, 13.0));
    s.shot("夕方 芦ノ湖の上空から", south, 74.0, -14.0, |s| (s.hour, s.lens, s.haze, s.clouds) = (16.6, 24.0, 0.05, 0.5));
    s.shot("夜景 芦ノ湖の上空から", south, 74.0, -14.0, night);
    s.shot("夜景 中央の大通り", [146.0, -420.0, 1.9], 97.0, 13.0, night);
    let under = |s: &mut Settings| (s.hour, s.lens, s.haze, s.exposure, s.clouds, s.glow) = (20.0, 20.0, 0.0, -1.2, 0.0, 0.05);
    s.shot("ジオフロントから天井を見上げる", [620.0, -560.0, -470.0], 138.0, 22.0, under);
    s.shot("ジオフロントの全体", [-820.0, 420.0, -250.0], -26.0, -6.0, under);
    // 地形、道、空洞の壁を隠して、地上と地下を横から一度に見る
    s.hide = 1 << Role::Site as u32 | 1 << Role::Footing as u32;
    s.shot("地上と地下の断面", [-260.0, -2000.0, -130.0], 82.0, -3.5, |s| (s.hour, s.lens, s.haze) = (12.0, 24.0, 0.0));
    s.b.items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifts_fit_in_their_lots_and_do_not_meet() {
        let lots = lots();
        assert_eq!(lots.len(), 36 - 4 + 48);
        let list = lifts(&lots);
        let rings: Vec<_> = list.iter().map(|l| mm(&l.shaft.ring(1.0))).collect();
        for (i, a) in rings.iter().enumerate() {
            assert!(rings[..i].iter().all(|b| region::overlap(a, b) == 0.0), "{i}");
        }
        let block = |p: DVec2| p.abs().max_element() < 133.0 || lots.iter().any(|l| p.cmpge(l.lo).all() && p.cmple(l.hi).all());
        assert!(list.iter().flat_map(|l| l.shaft.ring(0.8)).all(block));
        assert!(list.iter().any(|l| l.up()) && list.iter().any(|l| !l.up()));
    }

    #[test]
    fn everything_returns_before_the_end() {
        for l in lifts(&lots()) {
            let t = l.trip;
            let turns = if l.up() { t.after() } else { t.around() };
            // 時刻は、前から順に進む。迎撃の施設は、ビルが収まって扉が閉じてから上がる。
            let list = l.shaft.swing(1.0, !l.up(), &turns, END);
            assert!(list.windows(2).all(|p| p[0].at < p[1].at), "{t:?}");
            assert!(t.leave > 0.0 && t.leave + t.run < t.back && t.back + t.run < END - 1.0, "{t:?}");
        }
        let (up, guard): (Vec<_>, Vec<_>) = lifts(&lots()).into_iter().partition(Lift::up);
        let last = up.iter().map(|l| l.trip.leave + l.trip.run).fold(0.0, f64::max);
        assert!(guard.iter().all(|g| g.trip.leave > last - 4.0), "{last}");
        // 地下に収まったビルの下端は、空洞の底の本部より上にある
        assert!(up.iter().all(|l| -l.drop() - 13.0 > geofront::FLOOR + 130.0));
    }

    #[test]
    fn streets_meet_at_shared_points() {
        let list = ways(&streets());
        let roads: Vec<&Way> = list.iter().filter(|w| !w.tag("lanes").is_empty()).collect();
        let shared = |p: DVec2| roads.iter().filter(|w| w.line.contains(&p)).count();
        assert_eq!((shared(dvec2(150.0, 150.0)), shared(dvec2(0.0, 150.0)), shared(dvec2(0.0, 0.0)), shared(dvec2(450.0, 745.0))), (2, 2, 0, 2));
        assert!(roads.iter().flat_map(|w| &w.line).all(|p| away(*p) == 0.0));
    }

    #[test]
    fn the_plate_is_flat_and_blends_into_the_hills() {
        assert_eq!((away(DVec2::ZERO), away(dvec2(760.0, 470.0)), away(dvec2(600.0, 600.0))), (0.0, 0.0, 130.0));
        assert!(smooth(0.0) == 0.0 && smooth(1.0) == 1.0);
    }

    #[test]
    fn towers_stay_inside_the_shaft() {
        for kind in 0..GUARD {
            let h = dvec2(20.0, 14.0);
            for (ring, z, _) in tiers(kind, h, 120.0) {
                assert!(crate::roof::area(&ring) > 0.0 && crate::roof::is_simple(&ring), "{kind}");
                assert!(ring.iter().all(|p| p.x.abs() <= h.x + 1e-9 && p.y.abs() <= h.y + 1e-9) && z.1 <= 124.0);
            }
        }
    }
}
