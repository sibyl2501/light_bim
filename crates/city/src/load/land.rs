//! 地面の高さと、道路。標高データと道路の面から、地面、車道、歩道の立体を作る。長さは m。

use crate::gml::{Paved, Use};
use crate::soup::Soup;
use crate::Frame;
use light_bim::region::{self, Ring};
use anyhow::{Context, Result, ensure};
use glam::{DVec2, DVec3};
use rayon::prelude::*;
use std::collections::HashMap;
use std::path::Path;

/// 地理院タイルの標高（PNG形式）の、1枚の画素の数。横に x、縦に y の順で並ぶ。
const TILE: usize = 256;
/// 街並みに使う、5mメッシュのズームレベル
pub const FINE: u32 = 15;
/// 山地まで値がある、10mメッシュのズームレベル
pub const WIDE: u32 = 14;

/// これより狭い欠測は、水面ではなく、測れなかった所とみなす（画素数）
const POND: usize = 60;

#[derive(Clone)]
pub struct Dem {
    frame: Frame,
    zoom: u32,
    /// 左上のタイルの番号と、画素の数
    corner: (u32, u32),
    size: (usize, usize),
    z: Vec<f32>,
    water: Vec<bool>,
}

/// 経度と緯度から、タイル全体での画素の位置を求める（ウェブメルカトル）
pub fn pixel(zoom: u32, lat: f64, lon: f64) -> DVec2 {
    let n = (1u32 << zoom) as f64 * TILE as f64;
    let y = (1.0 - lat.to_radians().tan().asinh() / std::f64::consts::PI) / 2.0;
    DVec2::new((lon + 180.0) / 360.0 * n, y * n)
}

impl Dem {
    /// 高さの一定な、試験用の標高
    #[cfg(test)]
    pub fn flat(z: f32) -> Dem {
        Dem { frame: Frame { lat: 34.7, lon: 135.5 }, zoom: 15, corner: (0, 0), size: (2, 2), water: vec![false; 4], z: vec![z; 4] }
    }

    /// (x の番号, y の番号, 画素の RGB) の並びから作る
    pub fn new(frame: Frame, zoom: u32, tiles: &[(u32, u32, Vec<u8>)]) -> Result<Dem> {
        let (x0, y0) = (tiles.iter().map(|t| t.0).min().context("標高のタイルがない")?, tiles.iter().map(|t| t.1).min().unwrap_or(0));
        let (x1, y1) = (tiles.iter().map(|t| t.0).max().unwrap_or(0), tiles.iter().map(|t| t.1).max().unwrap_or(0));
        let size = ((x1 - x0 + 1) as usize * TILE, (y1 - y0 + 1) as usize * TILE);
        ensure!(size.0 * size.1 <= 64 << 20, "標高のタイルが離れすぎている");
        let mut z = vec![f32::NAN; size.0 * size.1];
        for (x, y, rgb) in tiles {
            ensure!(rgb.len() == TILE * TILE * 3, "標高のタイルの大きさが違う");
            let at = (y - y0) as usize * TILE * size.0 + (x - x0) as usize * TILE;
            for (i, c) in rgb.chunks_exact(3).enumerate() {
                // 0.01m単位の、符号付き24ビットの整数。2の23乗は、値がないことを表す。
                let v = (c[0] as i32) << 16 | (c[1] as i32) << 8 | c[2] as i32;
                if v != 1 << 23 {
                    z[at + i / TILE * size.0 + i % TILE] = if v < 1 << 23 { v } else { v - (1 << 24) } as f32 * 0.01;
                }
            }
        }
        let mut d = Dem { frame, zoom, corner: (x0, y0), size, water: vec![false; z.len()], z };
        d.fill();
        Ok(d)
    }

    /// tiles で集めた、ズームレベルが zoom のファイルから作る
    pub fn load(frame: Frame, zoom: u32, files: &[(u32, u32, std::path::PathBuf)]) -> Result<Dem> {
        let tiles = files.iter().map(|(x, y, p)| Ok((*x, *y, image::open(p).with_context(|| format!("{} を読めない", p.display()))?.to_rgb8().into_raw()))).collect::<Result<Vec<_>>>()?;
        Dem::new(frame, zoom, &tiles)
    }

    fn near(&self, i: usize) -> impl Iterator<Item = usize> + use<> {
        let (w, h) = self.size;
        let (x, y) = (i % w, i / w);
        [(x > 0, i.wrapping_sub(1)), (x + 1 < w, i + 1), (y > 0, i.wrapping_sub(w)), (y + 1 < h, i + w)].into_iter().filter(|n| n.0).map(|n| n.1)
    }

    /// 欠測を埋める。広い欠測は水面で、高さは岸のいちばん低い所に合わせる。
    fn fill(&mut self) {
        let mut seen = vec![false; self.z.len()];
        for start in 0..self.z.len() {
            if seen[start] || !self.z[start].is_nan() {
                continue;
            }
            let (mut pond, mut low, mut sum, mut n) = (vec![start], f32::MAX, 0.0, 0);
            seen[start] = true;
            let mut k = 0;
            while k < pond.len() {
                for j in self.near(pond[k]) {
                    if !self.z[j].is_nan() {
                        (low, sum, n) = (low.min(self.z[j]), sum + self.z[j], n + 1);
                    } else if !seen[j] {
                        seen[j] = true;
                        pond.push(j);
                    }
                }
                k += 1;
            }
            let wet = pond.len() >= POND;
            let z = if n == 0 { 0.0 } else if wet { low - 0.3 } else { sum / n as f32 };
            // 埋めた値を、続きの欠測の岸として数えないように、まとめて書く
            for i in pond {
                (self.z[i], self.water[i]) = (z, wet);
            }
        }
    }

    /// 川の中と欠測を、近い岸の高さで埋める。以後、z は水面の上でも岸の高さを返す。
    /// 画素（約4m）より細かい岸の形は、水面の輪郭を別に持って表す（river.rs）。
    pub fn drain(&mut self, wet: impl Fn(DVec2) -> bool + Sync) {
        let gone: Vec<bool> = (0..self.z.len()).into_par_iter().map(|i| self.water[i] || wet(self.place(i))).collect();
        self.water.fill(false);
        let mut front: Vec<usize> = (0..gone.len()).filter(|i| gone[*i]).collect();
        front.iter().for_each(|i| self.z[*i] = f32::NAN);
        while !front.is_empty() {
            let next: Vec<(usize, f32)> = front.iter().filter_map(|i| {
                let v: Vec<f32> = self.near(*i).map(|j| self.z[j]).filter(|z| !z.is_nan()).collect();
                (!v.is_empty()).then(|| (*i, v.iter().sum::<f32>() / v.len() as f32))
            }).collect();
            if next.is_empty() {
                front.iter().for_each(|i| self.z[*i] = 0.0);
                break;
            }
            next.into_iter().for_each(|(i, z)| self.z[i] = z);
            front.retain(|i| self.z[*i].is_nan());
        }
    }

    /// 点 p を含む、同じ高さの続く範囲を水面にする。10mメッシュの湖には欠測がなく、水面の高さが入っているため。
    pub fn lake(&mut self, p: DVec2) {
        let q = self.at(p);
        let start = self.index(q.x, q.y);
        let mut front = vec![start];
        self.water[start] = true;
        while let Some(i) = front.pop() {
            let next: Vec<usize> = self.near(i).filter(|j| !self.water[*j] && (self.z[*j] - self.z[start]).abs() < 0.05).collect();
            next.iter().for_each(|j| self.water[*j] = true);
            front.extend(next);
        }
    }

    /// 高さを変える。f は、画素の位置、今の高さ、水面かどうかから、新しい高さを返す。
    pub fn reshape(&mut self, f: impl Fn(DVec2, f64, bool) -> f64 + Sync) {
        self.z = (0..self.z.len()).into_par_iter().map(|i| f(self.place(i), self.z[i] as f64, self.water[i]) as f32).collect();
    }

    /// i 番目の画素の中心の、平面の位置
    fn place(&self, i: usize) -> DVec2 {
        let n = (1u32 << self.zoom) as f64 * TILE as f64;
        let x = (i % self.size.0) as f64 + 0.5 + self.corner.0 as f64 * TILE as f64;
        let y = (i / self.size.0) as f64 + 0.5 + self.corner.1 as f64 * TILE as f64;
        let lat = (std::f64::consts::PI * (1.0 - 2.0 * y / n)).sinh().atan().to_degrees();
        self.frame.plane(lat, x / n * 360.0 - 180.0)
    }

    /// 平面の位置の、画素での位置
    fn at(&self, p: DVec2) -> DVec2 {
        let (lat, lon) = self.frame.globe(p);
        pixel(self.zoom, lat, lon) - DVec2::new(self.corner.0 as f64, self.corner.1 as f64) * TILE as f64
    }

    fn index(&self, x: f64, y: f64) -> usize {
        let k = |v: f64, n: usize| v.max(0.0).min(n as f64 - 1.0) as usize;
        k(y, self.size.1) * self.size.0 + k(x, self.size.0)
    }

    pub fn is_water(&self, p: DVec2) -> bool {
        let q = self.at(p);
        self.water[self.index(q.x, q.y)]
    }

    /// 高さ。陸では、水面の画素を混ぜずに補間する。
    pub fn z(&self, p: DVec2) -> f64 {
        let q = self.at(p);
        let wet = self.water[self.index(q.x, q.y)];
        let (o, f) = ((q - 0.5).floor(), (q - 0.5).fract_gl());
        let (mut sum, mut all) = (0.0, 0.0);
        for (i, j) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
            let k = self.index(o.x + i, o.y + j);
            let w = (1.0 - (f.x - i).abs()) * (1.0 - (f.y - j).abs()) + 1e-6;
            if self.water[k] == wet {
                (sum, all) = (sum + w * self.z[k] as f64, all + w);
            }
        }
        sum / all
    }
}

/// 平面を区画に分け、近くのものだけを調べるための表
pub struct Cells {
    size: f64,
    map: HashMap<(i32, i32), Vec<u32>>,
}

impl Cells {
    pub fn new(size: f64) -> Cells {
        Cells { size, map: HashMap::new() }
    }
    fn key(&self, p: DVec2) -> (i32, i32) {
        ((p.x / self.size).floor() as i32, (p.y / self.size).floor() as i32)
    }
    pub fn add(&mut self, lo: DVec2, hi: DVec2, i: usize) {
        let (a, b) = (self.key(lo), self.key(hi));
        for x in a.0..=b.0 {
            for y in a.1..=b.1 {
                self.map.entry((x, y)).or_default().push(i as u32);
            }
        }
    }
    pub fn near(&self, lo: DVec2, hi: DVec2) -> Vec<usize> {
        let (a, b) = (self.key(lo), self.key(hi));
        let mut v: Vec<usize> = (a.0..=b.0).flat_map(|x| (a.1..=b.1).filter_map(move |y| self.map.get(&(x, y)))).flatten().map(|i| *i as usize).collect();
        v.sort_unstable();
        v.dedup();
        v
    }
}

pub fn bounds(r: impl Iterator<Item = DVec2>) -> (DVec2, DVec2) {
    r.fold((DVec2::MAX, DVec2::MIN), |(l, h), p| (l.min(p), h.max(p)))
}

/// 点が多角形の内側にあるか
pub fn inside(p: DVec2, ring: &[DVec2]) -> bool {
    let mut odd = false;
    for i in 0..ring.len() {
        let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            odd = !odd;
        }
    }
    odd
}

/// 縁石のある辺。車道と歩道の境目で、歩道は左側にある。
#[derive(Clone, Copy, Debug)]
pub struct Curb {
    pub a: DVec2,
    pub b: DVec2,
}

impl Curb {
    pub fn dir(&self) -> DVec2 {
        (self.b - self.a).normalize_or_zero()
    }
    /// 歩道の側を向く、長さ1の向き
    pub fn inward(&self) -> DVec2 {
        self.dir().perp()
    }
}

/// 道路の面。高さも決めてある。
pub struct Roads {
    /// 外周は反時計回り
    pub list: Vec<(Use, Vec<Vec<DVec3>>)>,
    cells: Cells,
}

/// 橋の路面。a から b へ向かって、両端の高さ z をつなぎ、中央を rise だけ高くする。
#[derive(Clone, Debug)]
pub struct Span {
    /// 橋の輪郭
    pub ring: Vec<DVec2>,
    pub a: DVec2,
    pub b: DVec2,
    pub z: (f64, f64),
    pub rise: f64,
}

impl Span {
    /// a から b までの、どこに当たるか（0〜1）
    pub fn along(&self, p: DVec2) -> f64 {
        let d = self.b - self.a;
        ((p - self.a).dot(d) / d.length_squared()).clamp(0.0, 1.0)
    }
    pub fn top(&self, t: f64) -> f64 {
        self.z.0 + (self.z.1 - self.z.0) * t + self.rise * 4.0 * t * (1.0 - t)
    }
}

pub struct Land {
    pub dem: Dem,
    pub lo: DVec2,
    pub hi: DVec2,
    pub roads: Roads,
    /// 高さの入った道路の点と、その検索の表
    marks: Vec<DVec3>,
    find: Cells,
    pub spans: Vec<Span>,
}

/// 標高データと道路の高さをなじませる幅（m）。道路の点は 3m おきなので、EDGE より近ければ道路の高さにそろえる。
const BLEND: f64 = 12.0;
const EDGE: f64 = 1.7;
/// 地面を分ける升目（m）
const CELL: f64 = 8.0;

fn flat(r: &[DVec3]) -> Vec<DVec2> {
    r.iter().map(|p| p.truncate()).collect()
}

fn mm(r: &[DVec2]) -> Ring {
    r.iter().map(|p| [p.x * 1000.0, p.y * 1000.0]).collect()
}

fn meters(r: &Ring) -> Vec<DVec2> {
    r.iter().map(|p| DVec2::from(*p) / 1000.0).collect()
}

fn square(lo: DVec2, s: f64) -> Vec<DVec2> {
    vec![lo, lo + DVec2::new(s, 0.0), lo + DVec2::splat(s), lo + DVec2::new(0.0, s)]
}

impl Land {
    /// lo〜hi の範囲の地面と道路
    pub fn new(dem: Dem, paved: Vec<Paved>, lo: DVec2, hi: DVec2) -> Land {
        Land::bridged(dem, paved, vec![], lo, hi)
    }

    /// 橋のある範囲の地面と道路。橋の上では、道路の高さを橋の路面に合わせる。
    pub fn bridged(dem: Dem, paved: Vec<Paved>, spans: Vec<Span>, lo: DVec2, hi: DVec2) -> Land {
        let inside = |p: &Paved| {
            let c = p.rings[0].iter().map(|q| q.truncate()).sum::<DVec2>() / p.rings[0].len() as f64;
            c.cmpge(lo).all() && c.cmple(hi).all()
        };
        let mut land = Land { dem, lo, hi, roads: Roads { list: vec![], cells: Cells::new(CELL) }, marks: vec![], find: Cells::new(BLEND), spans };
        let (high, low): (Vec<Paved>, Vec<Paved>) = paved.into_iter().filter(inside).partition(|p| p.lod >= 3);
        for r in high.iter().flat_map(|p| &p.rings) {
            for i in 0..r.len() {
                let (a, b) = (r[i], r[(i + 1) % r.len()]);
                let n = (a.distance(b) / 3.0).ceil().max(1.0);
                for k in 0..n as usize {
                    let q = a.lerp(b, k as f64 / n);
                    land.find.add(q.truncate(), q.truncate(), land.marks.len());
                    land.marks.push(q);
                }
            }
        }
        for p in high {
            land.roads.push(p.of, p.rings);
        }
        // 高さの入っていない面は、升目に切ってから地面に沿わせる
        let cut: Vec<_> = low
            .par_iter()
            .flat_map_iter(|p| {
                let rings: Vec<Ring> = p.rings.iter().map(|r| mm(&flat(r))).collect();
                let (a, b) = bounds(p.rings[0].iter().map(|q| q.truncate()));
                let (a, b) = ((a / CELL).floor().as_ivec2(), (b / CELL).floor().as_ivec2());
                let mut out = vec![];
                for x in a.x..=b.x {
                    for y in a.y..=b.y {
                        let cell = mm(&square(DVec2::new(x as f64, y as f64) * CELL, CELL));
                        for r in region::common(&rings[0], &rings[1..], &cell) {
                            out.push((p.of, std::iter::once(&r.outline).chain(&r.holes).map(meters).collect::<Vec<_>>()));
                        }
                    }
                }
                out
            })
            .collect();
        for (of, rings) in cut {
            let up = if matches!(of, Use::Walk | Use::Island) { 0.15 } else { 0.0 };
            let rings = rings.into_iter().map(|r| r.into_iter().map(|q| q.extend(land.z(q) + up)).collect()).collect();
            land.roads.push(of, rings);
        }
        land
    }

    /// 地面の高さ。道路の近くでは、道路の面に合わせる。
    pub fn z(&self, p: DVec2) -> f64 {
        if let Some(s) = self.spans.iter().find(|s| inside(p, &s.ring)) {
            return s.top(s.along(p));
        }
        let h = self.dem.z(p);
        let r = DVec2::splat(BLEND);
        let near = self.find.near(p - r, p + r).into_iter().map(|i| (self.marks[i].truncate().distance_squared(p), i)).min_by(|a, b| a.0.total_cmp(&b.0));
        match near {
            Some((d, i)) if d < BLEND * BLEND => h + (self.marks[i].z - h) * (1.0 - ((d.sqrt() - EDGE) / (BLEND - EDGE)).max(0.0)),
            _ => h,
        }
    }

    /// 道路でない所の地面。green は、土と芝生の所。
    pub fn ground(&self, green: impl Fn(DVec2) -> bool + Sync) -> (Soup, Soup, Soup, Soup) {
        let (a, b) = ((self.lo / CELL).floor().as_ivec2(), (self.hi / CELL).ceil().as_ivec2());
        let cells: Vec<(i32, i32)> = (a.x..b.x).flat_map(|x| (a.y..b.y).map(move |y| (x, y))).collect();
        let parts: Vec<[Soup; 4]> = cells
            .par_iter()
            .map(|(x, y)| {
                let mut out: [Soup; 4] = Default::default();
                let o = DVec2::new(*x as f64, *y as f64) * CELL;
                let wet = |p: DVec2| self.dem.is_water(p);
                let mixed = square(o, CELL).iter().chain([&(o + CELL / 2.0)]).filter(|p| wet(**p)).count() % 5 != 0;
                // 岸の近くだけ細かく分ける
                let n = if mixed { 4 } else { 1 };
                let s = CELL / n as f64;
                for i in 0..n * n {
                    let q = o + DVec2::new((i % n) as f64, (i / n) as f64) * s;
                    self.patch(q, s, &wet, &green, &mut out);
                }
                out
            })
            .collect();
        let mut all: [Soup; 4] = Default::default();
        for p in parts {
            all.iter_mut().zip(p).for_each(|(a, b)| a.append(b));
        }
        let [stone, grass, water, bank] = all;
        (stone, grass, water, bank)
    }

    /// 1つの升。out は、舗装、緑地、水面、石垣。
    fn patch(&self, q: DVec2, s: f64, wet: &impl Fn(DVec2) -> bool, green: &impl Fn(DVec2) -> bool, out: &mut [Soup; 4]) {
        let mid = q + s / 2.0;
        let cell = square(q, s);
        if wet(mid) {
            let z = self.dem.z(mid);
            out[2].face(&[cell.iter().map(|p| p.extend(z)).collect()], 0);
            return;
        }
        let near = self.roads.cells.near(q, q + s);
        let cut: Vec<Ring> = near.iter().map(|i| mm(&flat(&self.roads.list[*i].1[0]))).collect();
        let k = green(mid) as usize;
        let whole = [region::Region { outline: mm(&cell), holes: vec![] }];
        let list = if cut.is_empty() { whole.to_vec() } else { region::subtract(&mm(&cell), &[], &cut) };
        for r in list {
            let rings: Vec<Vec<DVec3>> = std::iter::once(&r.outline).chain(&r.holes).map(|r| meters(r).into_iter().map(|p| p.extend(self.z(p))).collect()).collect();
            out[k].face(&rings, 0);
        }
        // 水面との境目には、石垣を立てる
        for i in 0..4 {
            let (a, b) = (cell[i], cell[(i + 1) % 4]);
            let away = (a + b) / 2.0 - (b - a).perp() / 2.0;
            if wet(away) {
                let z = self.dem.z(away) - 0.5;
                out[3].face(&[vec![a.extend(z), b.extend(z), b.extend(self.z(b)), a.extend(self.z(a))]], 0);
            }
        }
    }

    /// 分離帯の芝生と、その周りの縁石。交差点の近くの島は舗装のままにする。
    pub fn median(&self) -> (Soup, Soup) {
        let (mut grass, mut stone) = (Soup::default(), Soup::default());
        let near = |mid: DVec2| (0..8).any(|i| self.roads.of(mid + DVec2::from_angle(i as f64 * std::f64::consts::FRAC_PI_4) * 9.0) == Some(Use::Crossing));
        for (_, rings) in self.roads.list.iter().filter(|r| r.0 == Use::Island) {
            if !near(rings[0].iter().map(|p| p.truncate()).sum::<DVec2>() / rings[0].len() as f64) {
                let up: Vec<Vec<DVec3>> = rings.iter().map(|r| r.iter().map(|p| *p + DVec3::Z * 0.05).collect()).collect();
                grass.face(&up, 0);
            }
        }
        for (a, b) in self.roads.edges(Use::Island) {
            let d = (b - a).truncate();
            stone.block(a, d.normalize_or_zero(), DVec3::new(-0.05, -0.02, -0.25), DVec3::new(d.length() + 0.05, 0.22, 0.1), 0);
        }
        (grass, stone)
    }

    /// 道路の下地。面と面の間のわずかなすき間から、下が見えないようにする。
    pub fn base(&self) -> Soup {
        let (a, b) = ((self.lo / CELL).floor().as_ivec2(), (self.hi / CELL).ceil().as_ivec2());
        let mut out = Soup::default();
        for x in a.x..b.x {
            for y in a.y..b.y {
                let q = square(DVec2::new(x as f64, y as f64) * CELL, CELL);
                if q.iter().chain([&((q[0] + q[2]) / 2.0)]).any(|p| self.roads.at(*p).is_some()) {
                    out.face(&[q.iter().map(|p| p.extend(self.z(*p) - 0.2)).collect()], 0);
                }
            }
        }
        out
    }

    /// 道路の面と、歩道や分離帯の縁の側面
    pub fn paving(&self) -> Vec<(Use, Soup)> {
        let mut out: Vec<(Use, Soup)> = vec![];
        for of in [Use::Carriage, Use::Crossing, Use::Walk, Use::Island] {
            let mut s = Soup::default();
            for (_, rings) in self.roads.list.iter().filter(|r| r.0 == of) {
                s.face(rings, 0);
            }
            if matches!(of, Use::Walk | Use::Island) {
                for (a, b) in self.roads.edges(of) {
                    let d = DVec3::Z * 0.3;
                    s.face(&[vec![a - d, b - d, b, a]], 0);
                }
            }
            out.push((of, s));
        }
        out
    }
}

impl Roads {
    fn push(&mut self, of: Use, mut rings: Vec<Vec<DVec3>>) {
        for (i, r) in rings.iter_mut().enumerate() {
            if (light_bim::roof::area(&flat(r)) > 0.0) != (i == 0) {
                r.reverse();
            }
        }
        // 真上から見て幅のない面は、段差の側面なので使わない
        if light_bim::roof::area(&flat(&rings[0])).abs() < 1e-3 {
            return;
        }
        let (lo, hi) = bounds(rings[0].iter().map(|p| p.truncate()));
        self.cells.add(lo, hi, self.list.len());
        self.list.push((of, rings));
    }

    /// lo〜hi の升にかかる道路の面の、外周と穴
    pub fn near(&self, lo: DVec2, hi: DVec2) -> Vec<Vec<Vec<DVec2>>> {
        self.cells.near(lo, hi).into_iter().map(|i| self.list[i].1.iter().map(|r| flat(r)).collect()).collect()
    }

    /// lo〜hi の升にかかる車道
    pub fn driven(&self, lo: DVec2, hi: DVec2) -> Vec<region::Region> {
        let of = self.cells.near(lo, hi).into_iter().map(|i| &self.list[i]).filter(|r| matches!(r.0, Use::Carriage | Use::Crossing));
        of.map(|(_, r)| region::Region { outline: mm(&flat(&r[0])), holes: r[1..].iter().map(|h| mm(&flat(h))).collect() }).collect()
    }

    /// その点の道路の面
    pub fn at(&self, p: DVec2) -> Option<usize> {
        self.cells.near(p, p).into_iter().find(|i| {
            let r = &self.list[*i].1;
            inside(p, &flat(&r[0])) && !r[1..].iter().any(|h| inside(p, &flat(h)))
        })
    }

    pub fn of(&self, p: DVec2) -> Option<Use> {
        self.at(p).map(|i| self.list[i].0)
    }

    /// 道路の面の高さ
    pub fn z(&self, p: DVec2) -> Option<f64> {
        self.at(p).map(|i| self.height(i, p))
    }

    /// i 番目の面の、p での高さ
    pub fn height(&self, i: usize, p: DVec2) -> f64 {
        let r = &self.list[i].1[0];
        // いちばん近い辺の高さを使う。面は小さく、ほぼ平らなので、差は数cmに収まる。
        let n = r.len();
        let hit = (0..n).map(|i| {
            let (a, b) = (r[i], r[(i + 1) % n]);
            let d = (b - a).truncate();
            let t = ((p - a.truncate()).dot(d) / d.length_squared().max(1e-12)).clamp(0.0, 1.0);
            let q = a.lerp(b, t);
            (q.truncate().distance(p).max(0.01).recip().powi(2), q.z)
        });
        let (sum, all) = hit.fold((0.0, 0.0), |s, h| (s.0 + h.0 * h.1, s.1 + h.0));
        sum / all
    }

    /// 同じ用途の面をまとめたときの、外周の辺
    pub fn edges(&self, of: Use) -> Vec<(DVec3, DVec3)> {
        let key = |p: DVec3| ((p.x * 100.0).round() as i64, (p.y * 100.0).round() as i64);
        let list: Vec<(DVec3, DVec3)> = self.list.iter().filter(|r| r.0 == of).flat_map(|r| &r.1).flat_map(|r| (0..r.len()).map(move |i| (r[i], r[(i + 1) % r.len()]))).collect();
        let all: std::collections::HashSet<_> = list.iter().map(|(a, b)| (key(*a), key(*b))).collect();
        list.into_iter().filter(|(a, b)| key(*a) != key(*b) && !all.contains(&(key(*b), key(*a)))).collect()
    }

    /// 歩道の外周のうち、外が of の辺
    pub fn curbs(&self, of: Use) -> Vec<Curb> {
        self.curbs_of(Use::Walk, of)
    }

    /// inner の外周のうち、外が of の辺
    pub fn curbs_of(&self, inner: Use, of: Use) -> Vec<Curb> {
        let list = self.edges(inner).into_iter().map(|(a, b)| Curb { a: a.truncate(), b: b.truncate() });
        list.filter(|c| self.of((c.a + c.b) / 2.0 - c.inward() * 0.3) == Some(of)).collect()
    }
}

/// 名前が dem_<ズームレベル>_x_y.png のファイルを集める
pub fn tiles(dir: &Path, zoom: u32) -> Result<Vec<(u32, u32, std::path::PathBuf)>> {
    let mut out = vec![];
    for f in std::fs::read_dir(dir)? {
        let p = f?.path();
        let name = p.file_stem().and_then(|n| n.to_str()).unwrap_or("").to_owned();
        let n: Vec<u32> = name.strip_prefix(&format!("dem_{zoom}_")).into_iter().flat_map(|n| n.split('_')).filter_map(|n| n.parse().ok()).collect();
        if let [x, y] = n[..] {
            out.push((x, y, p));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: Frame = Frame { lat: 35.6742, lon: 139.7512 };

    /// 高さを式で決めたタイル1枚。NaN は欠測。
    fn dem(z: impl Fn(usize, usize) -> f64) -> Dem {
        let c = pixel(FINE, HERE.lat, HERE.lon) / TILE as f64;
        let rgb = (0..TILE * TILE).flat_map(|i| {
            let v = z(i % TILE, i / TILE);
            let n = if v.is_nan() { 1 << 23 } else { ((v * 100.0).round() as i32) & 0xff_ffff };
            [(n >> 16) as u8, (n >> 8) as u8, n as u8]
        });
        Dem::new(HERE, FINE, &[(c.x as u32, c.y as u32, rgb.collect())]).unwrap()
    }

    fn strip(of: Use, lod: u8, y: (f64, f64), z: f64) -> Paved {
        let p = |x: f64, y: f64| DVec3::new(x, y, z);
        Paved { of, lod, rings: vec![vec![p(-40.0, y.0), p(40.0, y.0), p(40.0, y.1), p(-40.0, y.1)]] }
    }

    #[test]
    fn drained_rivers_keep_the_height_of_the_bank() {
        // 西の岸は 3m、東の岸は 5m。間の川は欠測。
        let mut d = dem(|x, _| if x < 100 { 3.0 } else if x < 140 { f64::NAN } else { 5.0 });
        let at = |d: &Dem, x: usize| d.place(TILE * 100 + x);
        let (west, east, mid) = (at(&d, 101), at(&d, 138), at(&d, 120));
        assert!(d.is_water(mid));
        d.drain(|_| false);
        assert!(!d.is_water(mid) && (d.z(west) - 3.0).abs() < 0.05 && (d.z(east) - 5.0).abs() < 0.05, "{} {}", d.z(west), d.z(east));
        assert!((3.0..=5.0).contains(&d.z(mid)));
        // 橋の範囲では、路面の高さになる
        let ring = light_bim::build::corners(mid - 10.0, mid + 10.0);
        let span = Span { ring, a: mid - DVec2::X * 10.0, b: mid + DVec2::X * 10.0, z: (6.0, 6.0), rise: 1.0 };
        let land = Land::bridged(d, vec![], vec![span], mid - 50.0, mid + 50.0);
        assert!((land.z(mid) - 7.0).abs() < 1e-6 && land.z(mid + DVec2::X * 20.0) < 5.1);
    }

    #[test]
    fn lakes_are_flat_areas_and_stay_when_the_land_is_reshaped() {
        // 西の 80 画素が湖、その東に 5m の岸。離れた所に、湖と同じ高さの低い土地がある。
        let mut d = dem(|x, _| if !(80..200).contains(&x) { 3.0 } else { 8.0 });
        let at = |d: &Dem, x: usize| d.place(TILE * 100 + x);
        let (lake, shore, far) = (at(&d, 40), at(&d, 120), at(&d, 230));
        d.lake(lake);
        assert!(d.is_water(lake) && !d.is_water(shore) && !d.is_water(far));
        d.reshape(|_, z, wet| if wet { z } else { z + 10.0 });
        assert!((d.z(lake) - 3.0).abs() < 1e-4 && (d.z(shore) - 18.0).abs() < 1e-4 && (d.z(far) - 13.0).abs() < 1e-4);
    }

    #[test]
    fn missing_heights_become_water_or_are_filled() {
        let d = dem(|x, y| if x < 40 || (x, y) == (100, 100) { f64::NAN } else { -1.5 + 0.1 * (x - 40) as f64 });
        assert_eq!(d.water.iter().filter(|w| **w).count(), 40 * TILE);
        assert!((d.z[0] - -1.8).abs() < 1e-4, "{}", d.z[0]);
        assert!((d.z[100 * TILE + 100] - 4.5).abs() < 1e-3);
    }

    #[test]
    fn heights_are_read_at_the_right_place() {
        // 1画素は、この緯度で約3.88m
        let d = dem(|x, y| 10.0 + x as f64 * 0.1 + y as f64 * 0.05);
        let (a, b, c) = (d.z(DVec2::ZERO), d.z(DVec2::new(38.8, 0.0)), d.z(DVec2::new(0.0, 38.8)));
        assert!((b - a - 1.0).abs() < 0.02 && (c - a + 0.5).abs() < 0.02, "{a} {b} {c}");
    }

    #[test]
    fn ground_and_roads_cover_the_area_once() {
        for lod in [2, 3] {
            let paved = vec![strip(Use::Carriage, lod, (-6.0, 6.0), 9.0), strip(Use::Walk, lod, (6.0, 10.0), 9.15), strip(Use::Walk, lod, (-10.0, -6.0), 9.15)];
            let land = Land::new(dem(|_, _| 8.0), paved, DVec2::splat(-48.0), DVec2::splat(48.0));
            let (stone, grass, water, bank) = land.ground(|p| p.x > 0.0);
            let road: f64 = land.paving().iter().map(|p| p.1.seen_from_above()).sum();
            let total = stone.seen_from_above() + grass.seen_from_above() + road;
            assert!((total - 96.0 * 96.0).abs() < 0.5, "{total}");
            assert!((road - 1600.0).abs() < 0.5 && water.idx.is_empty() && bank.idx.is_empty(), "{road}");
            // 地面は、道路の脇では道路の高さ、離れると標高データの高さ
            if lod == 3 {
                assert!((land.z(DVec2::new(0.0, 10.0)) - 9.15).abs() < 0.01 && (land.z(DVec2::new(0.0, 30.0)) - 8.0).abs() < 0.01);
            }
        }
    }

    #[test]
    fn curbs_have_the_walk_on_the_left() {
        let paved = vec![strip(Use::Carriage, 3, (-6.0, 6.0), 9.0), strip(Use::Walk, 3, (6.0, 10.0), 9.15), strip(Use::Walk, 3, (-10.0, -6.0), 9.15)];
        let land = Land::new(dem(|_, _| 8.0), paved, DVec2::splat(-48.0), DVec2::splat(48.0));
        let c = land.roads.curbs(Use::Carriage);
        assert_eq!(c.len(), 2);
        assert!(c.iter().all(|c| land.roads.of((c.a + c.b) / 2.0 + c.inward()) == Some(Use::Walk)));
        assert!((land.roads.z(DVec2::new(3.0, 0.0)).unwrap() - 9.0).abs() < 1e-6 && land.roads.z(DVec2::new(0.0, 20.0)).is_none());
    }
}
