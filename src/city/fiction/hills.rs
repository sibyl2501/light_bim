//! 第3新東京市の周りの地形：箱根の山と芦ノ湖、北の平地、街から下る高架道路、山へ入るトンネル、送電線の鉄塔の位置。長さは m。

use crate::city::land::Dem;
use crate::city::night::Night;
use crate::city::roads::steps;
use crate::city::site::{METAL, Yard, part, plain, snap};
use crate::city::soup::Soup;
use crate::city::street::{Spread, pick};
use crate::city::suburb::{Plain, Suburb};
use crate::city::terrain::{Relief, Ring, noise};
use crate::city::tokyo3::{BLEND, LAKE, PLATE, away, smooth};
use crate::city::viaduct::Viaduct;
use crate::build::corners;
use crate::doc::*;
use crate::geometry::BASE;
use crate::paint::FIRST;
use crate::parts::Part;
use anyhow::Result;
use glam::{DVec2, DVec3, dvec2, dvec3};

/// 北の平地に、低層の街を作る範囲
const NORTH: (DVec2, DVec2) = (dvec2(-620.0, 860.0), dvec2(1620.0, 2650.0));
/// 池のある緑地にする街区。街の中心から見て、手前に並ぶ位置を選ぶ。
const PONDS: [DVec2; 7] = [dvec2(330.0, 1130.0), dvec2(640.0, 1330.0), dvec2(-60.0, 1190.0), dvec2(260.0, 1640.0), dvec2(960.0, 1180.0), dvec2(-250.0, 1560.0), dvec2(820.0, 1900.0)];
/// 平地の上の高架の、地面からの高さ
const ABOVE: f64 = 9.0;

/// 街の周りの地形
pub struct Hills {
    pub dem: Dem,
    /// 湖の水面の高さ
    pub lake: f64,
    /// 北の平地の街
    pub suburb: Suburb,
    /// 北の平地へ下る道と、平地を東西に横切る道の中心線（高さを含む）。周りには森を作らない。
    roads: Vec<Vec<DVec3>>,
}

impl Hills {
    /// 標高のデータから、湖、平地の街、道の位置を決める
    pub fn new(mut dem: Dem) -> Hills {
        dem.lake(LAKE);
        dem.reshape(|_, z, _| z - PLATE);
        let plain = Plain::new(NORTH.0, NORTH.1, |p| dem.z(p));
        // 街から離れていて、傾きが緩く、元の地形からあまり離れない所だけを街区にする
        let fit = |p: DVec2| {
            let d = 25.0;
            let tilt = dvec2(plain.z(p + DVec2::X * d) - plain.z(p - DVec2::X * d), plain.z(p + DVec2::Y * d) - plain.z(p - DVec2::Y * d)).length() / (2.0 * d);
            away(p) > BLEND + 25.0 && !dem.is_water(p) && tilt < 0.10 && (dem.z(p) - plain.z(p)).abs() < 12.0
        };
        let blocks = Suburb::blocks(NORTH.0, NORTH.1, &PONDS, fit);
        let mut hills = Hills { lake: dem.z(LAKE), suburb: Suburb::new(plain, blocks), dem, roads: vec![] };
        hills.roads = vec![descent(&hills), across(&hills)];
        hills.suburb.lines = hills.roads.clone();
        hills
    }

    /// 街の縁と、北の平地の街になじませた、地面の高さ。平地の街では、道や敷地の下に隠れるように、少し下げる。
    pub fn z(&self, p: DVec2) -> f64 {
        let k = smooth(away(p) / BLEND);
        if k == 0.0 {
            return 0.0;
        }
        let z = self.dem.z(p) * k;
        let far = smooth((self.suburb.gap(p) - 58.0) / 90.0);
        if far == 1.0 { z } else { self.suburb.plain.z(p) - 1.5 + (z - self.suburb.plain.z(p) + 1.5) * far }
    }

    /// 湖の水面か。街の縁のすぐ外では、地盤の下が見えないように、陸として扱う。
    fn wet(&self, p: DVec2) -> bool {
        self.dem.is_water(p) && away(p) > 60.0
    }

    /// 地面の傾き（水平 1m あたりの高さの差）。前後と左右に D だけ離れた点の高さの差から求める。
    fn steep(&self, p: DVec2) -> f64 {
        const D: f64 = 15.0;
        dvec2(self.z(p + DVec2::X * D) - self.z(p - DVec2::X * D), self.z(p + DVec2::Y * D) - self.z(p - DVec2::Y * D)).length() / (2.0 * D)
    }

    /// 森の濃さ（0〜1）。急な所ほど濃く、平らな所は草地になる。
    fn forest(&self, p: DVec2) -> f64 {
        if self.wet(p) {
            return 0.0;
        }
        let road = if p.y < 760.0 { f64::MAX } else { self.roads.iter().flatten().map(|q| q.truncate().distance_squared(p)).fold(f64::MAX, f64::min).sqrt() };
        smooth((self.steep(p) - 0.05) / 0.10 + (noise(p, 170.0, 501) - 0.5) * 2.2) * smooth((away(p) - 6.0) / 30.0) * smooth((road - 20.0) / 14.0) * smooth((self.suburb.gap(p) - 24.0) / 22.0)
    }

    /// 森の木の高さを加えた、地形の上の面。水面の下では、湖の底まで下げる。
    fn top(&self, p: DVec2) -> f64 {
        if self.wet(p) {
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
        let shore = (0..8).filter(|i| self.wet(p + DVec2::from_angle(*i as f64 * std::f64::consts::FRAC_PI_4) * 14.0)).count() as f64 / 4.0;
        let c = grass.lerp(wood, f).lerp(rock, bare).lerp(dvec3(150.0, 142.0, 122.0), shore.min(1.0));
        c.to_array().map(|v| v.clamp(0.0, 255.0) as u8)
    }

    /// 地形と湖面、街の近くの木
    pub fn build(&self, s: &mut Yard) -> Result<()> {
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
        let wet = |x: i32, y: i32| (0..9).any(|i| self.wet((dvec2(x as f64, y as f64) + dvec2((i % 3) as f64, (i / 3) as f64) / 2.0) * S));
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
            if !(5.0..260.0).contains(&d) || self.wet(p) || self.suburb.gap(p) < 24.0 || pick(i, 513) > (0.18 + self.forest(p)) * (1.2 - d / 300.0) || !used.clear(p, 7.0) {
                continue;
            }
            used.add(p);
            s.b.object(wood[(pick(i, 514) * 3.0) as usize], (p.extend(self.z(p) - 0.3) * 1000.0).round(), snap(pick(i, 515) * 360.0, 45.0));
        }
    }
}

/// 折れ線の角を丸める。角ごとに2点へ置き換える処理を3回繰り返す。
fn smoothed(line: &[(f64, f64)]) -> Vec<DVec2> {
    let mut list: Vec<DVec2> = line.iter().map(|p| dvec2(p.0, p.1)).collect();
    for _ in 0..3 {
        let mut out = vec![list[0]];
        out.extend(list.windows(2).flat_map(|w| [w[0].lerp(w[1], 0.25), w[0].lerp(w[1], 0.75)]));
        out.push(list[list.len() - 1]);
        list = out;
    }
    list
}

/// 街の北の端から、橋で平地へ下り、西の山へ入るまでの道の中心線（高さを含む）
fn descent(hills: &Hills) -> Vec<DVec3> {
    let line = smoothed(&[
        (150.0, 800.0), (150.0, 1080.0), (110.0, 1260.0), (20.0, 1430.0), (-90.0, 1580.0), (-220.0, 1720.0), (-380.0, 1850.0), (-560.0, 1960.0), (-760.0, 2050.0), (-1000.0, 2120.0),
        (-1300.0, 2180.0), (-1700.0, 2230.0), (-2300.0, 2270.0),
    ]);
    let mut out = vec![line[0].extend(0.0)];
    for (p, _) in steps(&line, 10.0) {
        let (last, d) = (out[out.len() - 1], out.len() as f64 * 10.0);
        let ground = hills.z(p);
        if ground > last.z + 12.0 {
            break;
        }
        // 勾配は、下りが6%、上りが4%まで
        out.push(p.extend((ground + ABOVE).clamp(last.z - 0.06 * smooth(d / 120.0) * 10.0, last.z + 0.04 * smooth(d / 120.0) * 10.0)));
    }
    out
}

/// 西の山のトンネルを出て、平地を斜めに横切り、東の山のトンネルへ入る道の中心線
fn across(hills: &Hills) -> Vec<DVec3> {
    let line = smoothed(&[(-1100.0, 1080.0), (-560.0, 1250.0), (0.0, 1345.0), (420.0, 1470.0), (760.0, 1640.0), (1150.0, 1760.0), (1600.0, 1800.0), (2300.0, 1840.0)]);
    let list: Vec<DVec2> = steps(&line, 10.0).into_iter().map(|s| s.0).collect();
    // どの点でも、地面から ABOVE 以下で、勾配が4%を超えない高さのうち、最も高いもの
    let mut z: Vec<f64> = list.iter().map(|p| hills.z(*p) + ABOVE).collect();
    let n = z.len();
    (1..n).for_each(|i| z[i] = z[i].min(z[i - 1] + 0.4));
    (1..n).rev().for_each(|i| z[i - 1] = z[i - 1].min(z[i] + 0.4));
    // 平地の中の点から両側へ、山に深く入る手前まで
    let deep = |i: &usize| hills.z(list[*i]) > z[*i] + 12.0;
    let mid = (0..n).min_by(|a, b| list[*a].distance_squared(dvec2(420.0, 1470.0)).total_cmp(&list[*b].distance_squared(dvec2(420.0, 1470.0)))).unwrap_or(0);
    let (a, b) = ((0..mid).rev().find(deep).unwrap_or(0), (mid..n).find(deep).unwrap_or(n - 1));
    (a..=b).map(|i| list[i].extend(z[i])).collect()
}

/// 線を、左へ by だけ寄せる
fn shifted(line: &[DVec3], by: f64) -> Vec<DVec3> {
    let n = line.len();
    (0..n).map(|i| line[i] + ((line[(i + 1).min(n - 1)] - line[i.saturating_sub(1)]).truncate().normalize_or_zero().perp() * by).extend(0.0)).collect()
}

impl Hills {
    /// 高架道路。上りと下りを、別の高架に分ける。
    pub fn viaducts(&self, s: &mut Yard, night: &mut Night) {
        let mut list = vec![];
        for (line, (lanes, by)) in self.roads.iter().zip(SPLIT) {
            let mut back = shifted(line, -by);
            back.reverse();
            list.extend([(shifted(line, by), lanes), (back, lanes)]);
        }
        let v = Viaduct::along(list.into_iter());
        v.build(|p| self.z(p) - 0.5, |p| self.suburb.off_road(p, 3.0), |_| false, night).put(s);
        let cars = v.cars(|_| true);
        s.things(&cars);
        night.cars(&cars);
    }
}

/// 高架道路の、片側の車線の数と、中心から片側の高架の中心まで
const SPLIT: [(usize, f64); 2] = [(3, 6.4), (2, 4.75)];

/// 東西の道と、高架道路が山へ入る所の、トンネルの口
pub fn tunnels(s: &mut Yard, hills: &Hills) {
    let (mut wall, mut dark) = (Soup::default(), Soup::default());
    // 口の中央の点、山へ入る向き、幅の半分
    let mut list = [(-1.0, -150.0), (-1.0, 150.0), (1.0, -150.0), (1.0, 150.0)].map(|(x, y)| (dvec3(x * 808.0, y, 0.0), DVec2::X * x, 10.5)).to_vec();
    for (line, (_, by)) in hills.roads.iter().zip(SPLIT) {
        let mut end = |a: DVec3, b: DVec3| list.push((b, (b - a).truncate().normalize_or_zero(), by * 2.0 + 0.6));
        let n = line.len();
        end(line[n - 5], line[n - 1]);
        // 街から始まる道には、手前の口がない
        if hills.z(line[0].truncate()) > line[0].z + 3.0 {
            end(line[4], line[0]);
        }
    }
    for (at, d, w) in list {
        for (lo, hi) in [(dvec3(0.0, -w - 9.5, -1.0), dvec3(58.0, -w, 11.0)), (dvec3(0.0, w, -1.0), dvec3(58.0, w + 9.5, 11.0)), (dvec3(0.0, -w, 7.5), dvec3(58.0, w, 11.0))] {
            wall.block(at, d, lo, hi, BASE);
        }
        dark.block(at, d, dvec3(26.0, -w, -0.5), dvec3(27.0, w, 7.5), BASE);
        dark.block(at, d, dvec3(-1.0, -w, -0.5), dvec3(26.0, w, 0.0), BASE);
    }
    let id = s.ty(plain("トンネルの口", Role::Wall, Material::Concrete, 2, [138, 138, 130], METAL));
    s.spread(id, &wall);
    let id = s.ty(plain("トンネルの中", Role::Site, Material::Concrete, 33, [40, 41, 43], METAL));
    s.spread(id, &dark);
}

/// 東の山の稜線を越える、送電線の鉄塔の足元
pub fn pylons(hills: &Hills) -> Vec<DVec3> {
    let line = smoothed(&[(1050.0, -1250.0), (1180.0, -700.0), (1230.0, -200.0), (1290.0, 300.0), (1420.0, 760.0), (1760.0, 1180.0), (2150.0, 1500.0)]);
    steps(&line, 235.0).into_iter().map(|s| s.0).filter(|p| !hills.dem.is_water(*p) && hills.suburb.gap(*p) > 45.0).map(|p| p.extend(hills.z(p))).collect()
}
