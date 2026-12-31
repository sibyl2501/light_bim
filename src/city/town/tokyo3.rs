//! 第3新東京市。アニメ作品に出てくる架空の都市を題材に、昇降するビル、装甲の扉、地下の空洞という仕組みを取り入れて作った街。
//! 建物の外観と配置は、この中で決めたもので、作品の設定画を写したものではない。
//!
//! 地形は、箱根の芦ノ湖の北岸の標高データを使い、街の範囲だけを平らにする。北の平地には、低層の街と高架道路を作る。
//! 塔の外観は spire.rs、縦穴と扉は lift.rs、地下の空洞は geofront.rs、周りの地形と高架道路は hills.rs、低層の街は suburb.rs、
//! 動かない建物は blocks.rs、モノレールは mono.rs、電柱と鉄塔は wires.rs が作る。
//! 長さは m、時刻は秒。原点は街の中心で、高さ 0 は街の地盤（標高735m）。

use crate::city::Frame;
use crate::city::blocks::{Fixed, POOL};
use crate::city::common::{self, Area, Crowd};
use crate::city::deck::rings;
use crate::city::geofront::{self, CEILING, Hole};
use crate::city::gml::Rings;
use crate::city::hills::{self, Hills};
use crate::city::land::{self, Dem, Land};
use crate::city::lift::{Shaft, Trip};
use crate::city::mono::Mono;
use crate::city::night::Night;
use crate::city::osm::{Map, Way};
use crate::city::roads::{Net, widen};
use crate::city::shell::{self, Style};
use crate::city::site::{METAL, Yard, coat, mm, part, plain, snap};
use crate::city::soup::Soup;
use crate::city::spire;
use crate::city::street::{Mood, Spread, furnish, pick};
use crate::city::wires::Wires;
use crate::build::{Items, corners};
use crate::doc::*;
use crate::geometry::BASE;
use crate::parts::Part;
use crate::region::{self, Region};
use crate::render::Settings;
use anyhow::{Result, ensure};
use glam::{DVec2, DVec3, dvec2, dvec3};
use rayon::prelude::*;
use std::collections::BTreeMap;
use std::path::Path;

const HERE: Frame = Frame { lat: 35.2460, lon: 138.9895 };
const SOURCE: &str = "地理院タイル（標高タイル）を加工して作成。街、昇降する建物、地下の空洞は、アニメ作品の架空の都市「第3新東京市」を題材にした自作の形で、寸法と配置は推定";

/// 街の地盤の標高
pub const PLATE: f64 = 735.0;
/// 芦ノ湖の中の1点
pub const LAKE: DVec2 = dvec2(0.0, -1400.0);
/// 街の縁から、元の地形へなじませる幅
pub const BLEND: f64 = 150.0;
/// 歩道と敷地の舗装の高さ
pub const PAVED: f64 = 0.15;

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
pub fn away(p: DVec2) -> f64 {
    FLATS.iter().map(|(a, b)| ((p - (*a + *b) / 2.0).abs() - (*b - *a) / 2.0).max(DVec2::ZERO).length()).fold(f64::MAX, f64::min)
}

pub fn smooth(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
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
pub struct Lot {
    pub lo: DVec2,
    pub hi: DVec2,
    of: Use,
    pub seed: usize,
}

impl Lot {
    pub fn mid(&self) -> DVec2 {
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
    /// spire.rs の外観の番号。GUARD なら、迎撃の施設。
    kind: usize,
    seed: usize,
    number: String,
    trip: Trip,
}

/// 迎撃の施設に付ける番号。spire.rs の外観の番号と重ならない値にする。
const GUARD: usize = 99;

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
    82.0 + 118.0 * (-(d / 310.0).powi(2)).exp()
}

/// 双塔の高さ。地下に下げても、空洞の底の本部に届かない値にする。
const TWIN: f64 = 334.0;

/// 昇降する建物の配置。番号は、北西から順に付ける。
fn lifts(lots: &[Lot]) -> Vec<Lift> {
    let mut list: Vec<(DVec2, DVec2, DVec2, f64, usize)> = vec![];
    // 中央の区画には、双塔と、その周りの8棟を置く
    for x in [-1.0, 1.0] {
        list.push((dvec2(x * 34.0, 0.0), DVec2::Y, dvec2(17.0, 16.6), TWIN, 900 + (x > 0.0) as usize));
        list.push((dvec2(x * 108.0, 0.0), DVec2::Y, dvec2(18.0, 15.0), 205.0 - 22.0 * x, 902 + (x > 0.0) as usize));
        for i in 0..3 {
            let n = 904 + i + if x > 0.0 { 3 } else { 0 };
            list.push((dvec2(i as f64 - 1.0, x) * 87.0, DVec2::X, dvec2(16.0 + 4.0 * pick(n, 531), 16.0 + 4.0 * pick(n, 532)), 150.0 + 70.0 * pick(n, 533), n));
        }
    }
    for l in lots.iter().filter(|l| matches!(l.of, Use::Towers | Use::Guard)) {
        let (c, n) = (l.mid(), l.seed);
        let tall = |k: usize| height(c.length()) * (0.62 + 0.62 * pick(n * 7 + k, 534));
        let guard = l.of == Use::Guard;
        let r = if guard { 1.0 } else { pick(n, 535) };
        // 並べる向き d と、扉の開く向き e
        let (d, e) = if pick(n, 536) < 0.5 { (DVec2::X, DVec2::Y) } else { (DVec2::Y, DVec2::X) };
        if r < 0.10 {
            list.push((c, e, dvec2(24.0, 26.0), tall(0) * 1.15, n * 7));
        } else if r < 0.36 {
            for (k, s) in [(0, -1.0), (1, 1.0)] {
                list.push((c + d * s * 30.0, e, dvec2(20.0 + 8.0 * pick(n * 7 + k, 537), 15.0 + 5.0 * pick(n * 7 + k, 538)), tall(k), n * 7 + k));
            }
        } else {
            // 2棟ずつ2列に並べる。迎撃の施設がある街区では、そのうちの1棟を施設にする。
            for (k, (x, y)) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)].into_iter().enumerate() {
                let m = n * 7 + k;
                let small = guard && k == (pick(n, 540) * 4.0) as usize;
                let half = if small { dvec2(13.0, 13.0) } else { dvec2(11.5 + 3.5 * pick(m, 537), 12.5 + 6.0 * pick(m, 538)) };
                list.push((c + (d * x + e * y) * 31.0, e, half, if small { 40.0 + 14.0 * pick(n, 539) } else { tall(k) }, if small { n + 10_000 } else { m }));
            }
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
        let kind = if guard { GUARD } else if tall == TWIN { spire::TWIN } else { (pick(seed, 542) * spire::KINDS as f64) as usize };
        Lift { shaft: Shaft { at, along, half, top: PAVED }, tall, kind, seed, number: format!("{:02}", i + 1), trip }
    }).collect()
}

/// x と y の範囲の長方形
pub fn rect(x: (f64, f64), y: (f64, f64)) -> Vec<DVec2> {
    corners(dvec2(x.0, y.0), dvec2(x.1, y.1))
}

impl Lift {
    /// 縦穴の向きの位置から、街の位置へ
    fn place(&self, p: DVec2) -> DVec2 {
        self.shaft.at + self.shaft.along * p.x + self.shaft.along.perp() * p.y
    }

    /// 建物の部材を作り、その番号を返す
    fn body(&self, s: &mut Yard, roof: Id) -> Vec<Id> {
        // 縦穴の壁との間に、外壁の出の分のすき間を残す
        let h = self.shaft.half - if self.up() { 1.1 } else { 0.6 };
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
            let mut spire = spire::spire(self.kind, h, self.tall, self.seed);
            let mut walls: BTreeMap<Id, Soup> = BTreeMap::new();
            let mut top = Soup::default();
            for t in &spire.tiers {
                let ring: Vec<DVec2> = t.ring.iter().map(|p| self.place(*p)).collect();
                let style = if t.z.0 > 0.0 { Style { ground: t.look.style.floor, ..t.look.style } } else { t.look.style };
                let shell = shell::from_outline(&ring, &[], &style, (t.z.0 + z0, t.z.1 + z0), None);
                walls.entry(s.ty(coat(&t.look))).or_default().append(shell.wall);
                top.append(shell.top);
                if t.z.1 >= self.tall {
                    night.beacons(&ring, t.z.1 + z0);
                }
            }
            walls.insert(roof, top);
            for (t, m) in [
                (plain("塔の白い板", Role::Wall, Material::Steel, 1, spire::PLATE, METAL), &mut spire.white),
                (plain("塔の鏡面ガラス", Role::Wall, Material::Steel, 39, [186, 206, 226], METAL), &mut spire.mirror),
                (plain("塔の目地と設備", Role::Trim, Material::Steel, 1, [122, 134, 142], METAL), &mut spire.dark),
                (plain("塔のアンテナ", Role::Trim, Material::Steel, 1, [206, 210, 212], METAL), &mut spire.mast),
            ] {
                m.pos.iter_mut().for_each(|p| *p = self.place(p.truncate()).extend(p.z + z0));
                walls.entry(s.ty(t)).or_default().append(std::mem::take(m));
            }
            out.extend(walls.iter().filter_map(|(id, m)| s.lump(*id, m, along.to_angle())));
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

/// 住宅の街区の、奥の住宅へ入る道に沿って電柱を立てる点の並び
fn alleys(l: &Lot) -> Vec<Vec<DVec3>> {
    let size = l.hi - l.lo;
    let rows = (size.y / 15.5).floor();
    (0..rows as usize).filter(|j| j % 3 == 2).map(|j| {
        let y = l.lo.y + size.y / rows * (j as f64 + 0.18);
        (0..5).map(|i| dvec3(l.lo.x + 3.0 + (size.x - 6.0) * i as f64 / 4.0, y, PAVED)).collect()
    }).collect()
}

/// 敷地の舗装と芝生。道と縦穴の開口を除く。
fn yards(land: &Land, lots: &[Lot], lifts: &[Lift], patches: &[(DVec2, DVec2, Patch)]) -> (Soup, Soup) {
    // 敷地を調べる升目の1辺（m）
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
            if p.distance(l.mid()) > POOL + 5.0 && used.clear(p, 7.5) {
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
    let mut wires;
    let hills = Hills::new(Dem::load(HERE, land::WIDE, &land::tiles(dir, land::WIDE)?)?);
    println!("標高の読み込み {:.1}秒  湖面 {:.1}m", time.elapsed().as_secs_f32(), hills.lake + PLATE);
    let mut doc = common::create(out, HERE, SOURCE, &[("ジオフロントの底", geofront::FLOOR * 1000.0), ("ジオフロントの天井", CEILING * 1000.0), ("地面", 0.0)])?;
    let shots = shots(&mut doc);
    doc.commit("視点を保存", shots);

    let mut s = Yard::new(&mut doc, "地形", HERE);
    hills.build(&mut s)?;
    hills::tunnels(&mut s, &hills);
    let mut night = Night::default();
    hills.viaducts(&mut s, &mut night);
    common::lights(&mut s, &night);
    let items = s.b.items;
    doc.commit("箱根の地形を配置", items);

    let mut s = Yard::new(&mut doc, "北の平地の街", HERE);
    let mut night = Night::default();
    hills.suburb.build(&mut s, &mut night);
    common::lights(&mut s, &night);
    wires = Wires::default();
    hills.suburb.poles().iter().for_each(|l| wires.street(l));
    wires.pylons(&hills::pylons(&hills));
    let items = s.b.items;
    doc.commit("北の平地の街を配置", items);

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
            Use::Homes => {
                fixed.homes(l);
                alleys(l).iter().for_each(|l| wires.street(l));
            }
            Use::Shelter => fixed.shelter(l),
            Use::Mirrors => fixed.mirrors(l),
            Use::Park => fixed.pool(l),
            Use::Towers | Use::Guard => {}
        }
    }
    let patches = patches(&lots, &lifts);
    for (k, (a, b, _)) in patches.iter().enumerate().filter(|p| p.1.2 == Patch::Pavilion) {
        let inset = dvec2(1.0 + 3.0 * pick(k, 597), 1.0 + 3.0 * pick(k, 598));
        fixed.block(corners(*a + inset, *b - inset), 5.0 + 4.5 * (pick(k, 599) * 3.0).floor(), [2, 4, 0][(pick(k, 600) * 3.0) as usize]);
    }
    let mono = Mono { x: -150.0, reach: 738.0, high: 11.5 };
    // 交差点と、駅のある丁字路の中には、柱を立てない
    let streets = streets();
    let clear = |p: DVec2| streets.iter().filter(|r| !r.along_y && (r.from - 1.0..=r.to + 1.0).contains(&p.x)).all(|r| (p.y - r.pos).abs() > SIDE[r.rank] + 2.0);
    mono.build(&mut s, &mut fixed.night, clear, END);
    let mut taken = fixed.build(&mut s);
    // 駅の下の歩道には、木を植えない
    taken.push(rect((mono.x - 17.0, mono.x + 17.0), (-38.0, 38.0)));
    wires.build(&mut s);
    // 扉の縁の縞の上にも、人や木を置かない
    taken.extend(lifts.iter().map(|l| l.shaft.ring(1.2)));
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

/// 保存しておく視点。昼と夜の、時刻と写し方の設定を付ける。
fn shots(doc: &mut Doc) -> Items {
    let mut s = Yard::new(doc, "第3新東京市", HERE);
    let day = |s: &mut Settings, hour: f64| (s.hour, s.lens, s.haze) = (hour, 24.0, 0.08);
    // 空の青さが少し残る時刻にして、窓の明かりが白くつぶれないように露出を下げる
    let night = |s: &mut Settings| (s.hour, s.lens, s.haze, s.clouds, s.exposure, s.glow, s.dusk) = (17.8, 24.0, 0.08, 0.1, -1.8, 0.08, Some(true));
    // 街の西の、住宅の街区の道の上
    let old = lots().iter().filter(|l| l.of == Use::Homes && l.mid().x < -450.0).min_by(|a, b| a.mid().y.abs().total_cmp(&b.mid().y.abs())).map_or(DVec2::ZERO, |l| dvec2(l.lo.x + 4.0, alleys(l)[0][0].y + 2.6));
    let south = [-420.0, -1500.0, 380.0];
    s.shot("北の平地の上空から街を見る", [600.0, 2050.0, 190.0], -106.0, -5.5, |s| (s.month, s.day, s.hour, s.lens, s.haze, s.clouds) = (6, 21, 8.0, 34.0, 0.12, 0.45));
    s.shot("芦ノ湖の上空から街を見る", south, 74.0, -11.0, |s| day(s, 14.0));
    s.shot("東の山の上から", [1150.0, -620.0, 330.0], 152.0, -12.0, |s| day(s, 10.0));
    s.shot("古い町から塔を見上げる", [old.x as f32, old.y as f32, 6.5], (-old).to_angle().to_degrees() as f32, 14.0, |s| (s.hour, s.lens, s.haze, s.clouds) = (14.0, 35.0, 0.06, 0.5));
    s.shot("中央の区画の上空から", [-330.0, -420.0, 260.0], 52.0, -16.0, |s| day(s, 13.0));
    s.shot("大通りとモノレール", [-142.0, -262.0, 17.0], 95.0, 4.0, |s| (s.hour, s.lens, s.haze) = (10.0, 22.0, 0.08));
    s.shot("縦穴と扉", [-150.0, -150.0, 34.0], 48.0, -28.0, |s| day(s, 13.0));
    s.shot("夕方 芦ノ湖の上空から", south, 74.0, -11.0, |s| (s.hour, s.lens, s.haze, s.clouds) = (16.6, 24.0, 0.05, 0.5));
    s.shot("夜景 芦ノ湖の上空から", south, 74.0, -11.0, night);
    s.shot("夜景 北の平地の上空から", [600.0, 2050.0, 190.0], -106.0, -5.5, |s| {
        night(s);
        (s.lens, s.exposure) = (34.0, -1.0);
    });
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
}
