//! 街路樹、街灯、白線、横断歩道、人、車を、道路の形から決めて並べる。長さは m。
//! 本数や位置の実測データはないので、歩道の幅、車道の幅、交差点までの距離から、自然に見える所を選ぶ。

use crate::gml::Use;
use crate::land::{Cells, Curb, Land};
use crate::soup::Soup;
use light_bim::geometry::BASE;
use glam::{DVec2, DVec3};

/// 車線の幅
const LANE: f64 = 3.2;

/// 置く物の種類
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Thing {
    Tree,
    /// 敷地の中の、歩道沿いの木
    Yard,
    Hedge,
    Lamp,
    /// 中央分離帯の街灯
    Median,
    Person,
    Car,
    /// ガードレール。長さ 4m。
    Rail,
}

/// at は足元の点。angle は度で、部品の正面（-y）を回す角度。
#[derive(Clone, Copy, Debug)]
pub struct Spot {
    pub of: Thing,
    pub at: DVec3,
    pub angle: f64,
}

/// 番号から決まる、0〜1 の値。毎回同じ並びになる。
pub fn pick(i: usize, k: usize) -> f64 {
    let mut h = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (k as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    h = (h ^ (h >> 29)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 32;
    (h % 1_000_003) as f64 / 1_000_003.0
}

/// 置いた物どうしの間隔を保つための表
pub struct Spread {
    cells: Cells,
    list: Vec<DVec2>,
}

impl Spread {
    pub fn new() -> Spread {
        Spread { cells: Cells::new(10.0), list: vec![] }
    }
    pub fn clear(&self, p: DVec2, r: f64) -> bool {
        self.cells.near(p - r, p + r).into_iter().all(|i| self.list[i].distance(p) >= r)
    }
    pub fn add(&mut self, p: DVec2) {
        self.cells.add(p, p, self.list.len());
        self.list.push(p);
    }
}

/// 縁石の辺の上に 1m おきに取った点
fn walk_along(curbs: &[Curb]) -> impl Iterator<Item = (DVec2, &Curb)> {
    curbs.iter().flat_map(|c| {
        let n = c.a.distance(c.b).round().max(1.0) as usize;
        (0..n).map(move |i| (c.a.lerp(c.b, (i as f64 + 0.5) / n as f64), c))
    })
}

/// p から d の向きへ進み、用途が of でなくなるまでの距離と、その先の用途
fn across(land: &Land, p: DVec2, d: DVec2, of: Use) -> (f64, Option<Use>) {
    let mut t = 0.3;
    while t < 50.0 {
        let u = land.roads.of(p + d * t);
        if u != Some(of) {
            return (t, u);
        }
        t += 0.5;
    }
    (t, None)
}

/// 近くに交差点があるか
fn crossing_near(land: &Land, p: DVec2, r: f64) -> bool {
    (0..8).map(|i| p + DVec2::from_angle(i as f64 * std::f64::consts::FRAC_PI_4) * r).any(|q| land.roads.of(q) == Some(Use::Crossing))
}

/// 向き d へ進む物の、部品の角度
pub fn heading(d: DVec2) -> f64 {
    d.to_angle().to_degrees() + 90.0
}

/// 並べる物の選び方
#[derive(Clone, Copy)]
pub struct Mood {
    /// 敷地と歩道の境の、植え込みと木
    pub yards: bool,
    pub cars: bool,
    /// 人の多さ。1 で、歩道の人どうしが2〜14m離れる。
    pub crowd: f64,
}

/// 歩道と車道に置く物。blocked は、建物のある所。
pub fn furnish(land: &Land, trees: &[DVec2], mood: Mood, blocked: impl Fn(DVec2) -> bool) -> Vec<Spot> {
    let curbs = land.roads.curbs(Use::Carriage);
    let mut out = vec![];
    let mut used = Spread::new();
    let free = |p: DVec2, r: f64| !(0..8).map(|i| p + DVec2::from_angle(i as f64 * std::f64::consts::FRAC_PI_4) * r).any(&blocked);
    // 位置の分かっている木を先に植える
    for p in trees.iter().filter(|p| free(**p, 0.5) && p.cmpge(land.lo).all() && p.cmple(land.hi).all()) {
        used.add(*p);
        out.push(Spot { of: Thing::Tree, at: p.extend(land.roads.z(*p).unwrap_or_else(|| land.z(*p))), angle: pick(out.len(), 1) * 360.0 });
    }
    // 中央分離帯の街灯
    medians(land, &mut out);
    // 街灯、街路樹の順に、歩道の縁石側へ並べる。幅の狭い歩道には置かない。
    let (mut lamps, mut row) = (Spread::new(), Spread::new());
    for of in [Thing::Lamp, Thing::Tree] {
        for (p, c) in walk_along(&curbs) {
            let q = p + c.inward() * if of == Thing::Lamp { 0.7 } else { 1.1 };
            let (gap, own) = if of == Thing::Lamp { (28.0, &mut lamps) } else { (8.0, &mut row) };
            let wide = land.roads.of(p + c.inward() * 3.4) == Some(Use::Walk);
            if !wide || !own.clear(q, gap) || !used.clear(q, 3.0) || crossing_near(land, p, 7.0) || !free(q, 1.8) {
                continue;
            }
            let Some(z) = land.roads.z(q) else { continue };
            own.add(q);
            used.add(q);
            // 街灯の腕は車道へ向ける
            let angle = if of == Thing::Lamp { heading(-c.inward()) } else { pick(out.len(), 2) * 360.0 };
            out.push(Spot { of, at: q.extend(z), angle });
        }
    }
    // 敷地の側：歩道との境に植え込みを続け、その奥に木を並べる。ところどころを出入口として空ける。
    if mood.yards {
        yards(land, &free, &mut used, &mut out);
    }
    // 人：歩道の中ほど
    people(land, &curbs, mood.crowd, &free, &used, &mut out);
    // 車：左側通行なので、歩道を左に見て進む
    if mood.cars {
        cars(land, &curbs, &mut out);
    }
    out
}

/// 中央分離帯の街灯。分離帯の幅が 1〜7m の所に、36m 以上の間隔で立てる。
fn medians(land: &Land, out: &mut Vec<Spot>) {
    let mut posts = Spread::new();
    for (p, c) in walk_along(&land.roads.curbs_of(Use::Island, Use::Carriage)) {
        let (w, _) = across(land, p, c.inward(), Use::Island);
        let q = p + c.inward() * w / 2.0;
        if !(1.0..7.0).contains(&w) || crossing_near(land, q, 8.0) || !posts.clear(q, 36.0) {
            continue;
        }
        let Some(z) = land.roads.z(q) else { continue };
        posts.add(q);
        // 街灯の腕は1本なので、2本を背中合わせに立てる。支柱は、部品の中心から 0.8m 後ろにある。
        for side in [1.0, -1.0] {
            let d = c.inward() * side;
            out.push(Spot { of: Thing::Median, at: (q + d * 0.8).extend(z), angle: heading(d) });
        }
    }
}

/// 敷地と歩道の境の、植え込みと木。used は、ほかの木や街灯から離すための、置いた物の位置。
fn yards(land: &Land, free: &impl Fn(DVec2, f64) -> bool, used: &mut Spread, out: &mut Vec<Spot>) {
    let lots: Vec<Curb> = land.roads.edges(Use::Walk).into_iter().map(|(a, b)| Curb { a: a.truncate(), b: b.truncate() }).collect();
    let (mut hedge, mut yard) = (Spread::new(), Spread::new());
    for (p, c) in walk_along(&lots) {
        let side = -c.inward();
        let open = |t: f64| land.roads.at(p + side * t).is_none() && !land.dem.is_water(p + side * t);
        let gate = (p.dot(c.dir()) / 38.0).rem_euclid(1.0) < 0.2;
        if gate || ![0.4, 1.6, 3.0].iter().all(|t| open(*t)) {
            continue;
        }
        let q = p + side * 0.9;
        if hedge.clear(q, 2.1) && free(q, 1.3) {
            hedge.add(q);
            out.push(Spot { of: Thing::Hedge, at: q.extend(land.z(q)), angle: c.dir().to_angle().to_degrees() });
        }
        // 手前の列は続けて、奥の列はまばらに植える
        for (deep, every) in [(3.4, 1.0), (11.0, 0.55)] {
            let q = p + side * deep;
            let wanted = pick((q.x / 9.0).floor() as usize ^ (q.y / 9.0).floor() as usize, 13) < every;
            if wanted && open(deep) && open(deep + 3.0) && yard.clear(q, 7.5) && used.clear(q, 5.5) && free(q, 3.2) {
                yard.add(q);
                used.add(q);
                out.push(Spot { of: Thing::Yard, at: q.extend(land.z(q)), angle: pick(out.len(), 12) * 360.0 });
            }
        }
    }
}

/// 歩道の人。crowd（人の多さ）が大きいほど、選ぶ点を増やし、人どうしの間隔を詰める。
fn people(land: &Land, curbs: &[Curb], crowd: f64, free: &impl Fn(DVec2, f64) -> bool, used: &Spread, out: &mut Vec<Spot>) {
    let mut placed = Spread::new();
    for (i, (p, c)) in walk_along(curbs).enumerate().filter(|(i, _)| pick(*i, 3) < 0.10 * crowd) {
        let q = p + c.inward() * (1.8 + 2.0 * pick(i, 4));
        if land.roads.of(q) == Some(Use::Walk) && used.clear(q, 1.0) && placed.clear(q, 0.9 + 1.3 / crowd + 12.0 / crowd * pick(i, 5)) && free(q, 0.4) {
            let Some(z) = land.roads.z(q) else { continue };
            placed.add(q);
            let d = if pick(i, 6) < 0.5 { c.dir() } else { -c.dir() };
            out.push(Spot { of: Thing::Person, at: q.extend(z), angle: heading(d) + 30.0 * (pick(i, 7) - 0.5) });
        }
    }
}

/// 車道の車。縁石から中央までを、幅 LANE（m）の車線に分けて、どれかに置く。
fn cars(land: &Land, curbs: &[Curb], out: &mut Vec<Spot>) {
    let mut placed = Spread::new();
    for (i, (p, c)) in walk_along(curbs).enumerate().filter(|(i, _)| pick(*i, 8) < 0.12) {
        let (half, _) = half_width(land, p, c);
        let lanes = (half / LANE).floor() as usize;
        if lanes == 0 || crossing_near(land, p, 9.0) {
            continue;
        }
        let lane = (pick(i, 9) * lanes as f64) as usize;
        let q = p - c.inward() * (half * (lane as f64 + 0.5) / lanes as f64);
        let d = -c.inward().perp();
        let clear = [-3.4, 0.0, 3.4].iter().all(|t| land.roads.of(q + d * *t) == Some(Use::Carriage));
        if clear && placed.clear(q, 7.5) && placed.clear(q, 9.0 + 25.0 * pick(i, 10)) {
            let Some(z) = land.roads.z(q) else { continue };
            placed.add(q);
            out.push(Spot { of: Thing::Car, at: q.extend(z), angle: heading(d) });
        }
    }
}

/// 縁石から、進む向きが同じ車線の端までの幅と、中央線が要るか
fn half_width(land: &Land, p: DVec2, c: &Curb) -> (f64, bool) {
    let (w, next) = across(land, p, -c.inward(), Use::Carriage);
    // 向こう側も歩道なら、道路の全体が見えているので、半分に分ける。狭い道は一方通行とみなす。
    if next == Some(Use::Walk) && w > 5.5 { (w / 2.0, true) } else { (w, false) }
}

/// 白線を路面から浮かせる高さ。遠くから見ても、路面と重なってちらつかない値にする。
const PAINT: f64 = 0.016;

/// 路面に、中心が p、向きが d の、長方形の白線を引く。車道からはみ出すときは引かずに false を返す。
pub fn mark(land: &Land, out: &mut Soup, p: DVec2, d: DVec2, long: f64, wide: f64) -> bool {
    let (a, b) = (d * long / 2.0, d.perp() * wide / 2.0);
    let ring: Option<Vec<DVec3>> = [p - a - b, p + a - b, p + a + b, p - a + b]
        .iter()
        .map(|q| {
            let i = land.roads.at(*q).filter(|i| matches!(land.roads.list[*i].0, Use::Carriage | Use::Crossing))?;
            Some(q.extend(land.roads.height(i, *q) + PAINT))
        })
        .collect();
    let done = ring.is_some();
    if let Some(r) = ring {
        out.face(&[r], BASE);
    }
    done
}

/// 車線の境、中央線、横断歩道、停止線
pub fn lines(land: &Land) -> Soup {
    let mut out = Soup::default();
    let mut quad = |p, d, long, wide| mark(land, &mut out, p, d, long, wide);
    for (p, c) in walk_along(&land.roads.curbs(Use::Carriage)) {
        if crossing_near(land, p, 3.0) {
            continue;
        }
        let (half, center) = half_width(land, p, c);
        let lanes = (half / LANE).floor().max(1.0);
        let d = c.dir();
        // 道幅が変わる所では、線がずれて途切れるので引かない
        if [-6.0, -3.0, 3.0, 6.0].iter().any(|t| (half_width(land, p + d * *t, c).0 - half).abs() > 0.35) {
            continue;
        }
        for k in 1..lanes as usize {
            // 破線は、5m引いて5m空ける
            if p.dot(d).rem_euclid(10.0) < 5.0 {
                quad(p - c.inward() * (half * k as f64 / lanes), d, 1.02, 0.15);
            }
        }
        if center {
            quad(p - c.inward() * half, d, 1.02, 0.15);
        }
    }
    // 交差点の端：車道との境に停止線、その内側に横断歩道
    let ends = land.roads.edges(Use::Carriage).into_iter().map(|(a, b)| Curb { a: a.truncate(), b: b.truncate() });
    for e in ends.filter(|e| land.roads.of((e.a + e.b) / 2.0 - e.inward() * 0.3) == Some(Use::Crossing)) {
        let (d, n) = (e.dir(), e.a.distance(e.b));
        if n < 1.0 {
            continue;
        }
        let first = (e.a.dot(d) / 0.9).ceil() * 0.9 - e.a.dot(d);
        for k in 0..((n - first) / 0.9).max(0.0) as usize {
            let p = e.a + d * (first + k as f64 * 0.9 + 0.22);
            quad(p - e.inward() * 4.0, e.inward(), 4.0, 0.45);
        }
        for k in 0..n as usize {
            let p = e.a + d * (k as f64 + 0.5);
            // 停止線は、交差点へ入る側の車線だけに引く。交差点を見て左側、つまり d の側に当たる。
            let (left, right) = (across(land, p + e.inward() * 0.5, d, Use::Carriage).0, across(land, p + e.inward() * 0.5, -d, Use::Carriage).0);
            if left < right {
                quad(p + e.inward() * 0.4, d, 1.02, 0.4);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Frame;
    use crate::gml::Paved;
    use crate::land::Dem;

    /// 東西の道路。幅13mの車道の両側に、幅5mの歩道がある。
    fn street() -> Land {
        let p = |x: f64, y: f64| DVec3::new(x, y, 5.0);
        let strip = |of, y0, y1| Paved { of, lod: 3, rings: vec![vec![p(-100.0, y0), p(100.0, y0), p(100.0, y1), p(-100.0, y1)]] };
        let f = Frame { lat: 35.6742, lon: 139.7512 };
        let dem = Dem::new(f, 15, &[(29104, 12904, vec![0; 256 * 256 * 3])]).unwrap();
        Land::new(dem, vec![strip(Use::Walk, -5.0, 0.0), strip(Use::Carriage, 0.0, 13.0), strip(Use::Walk, 13.0, 18.0)], DVec2::splat(-120.0), DVec2::splat(120.0))
    }

    #[test]
    fn cars_keep_left_and_trees_stay_on_the_walk() {
        let land = street();
        let list = furnish(&land, &[DVec2::new(0.0, 40.0)], Mood { yards: true, cars: true, crowd: 1.0 }, |p| p.x > 60.0);
        let count = |t| list.iter().filter(|s| s.of == t).count();
        assert!(count(Thing::Tree) > 20 && count(Thing::Lamp) >= 5 && count(Thing::Person) > 3 && count(Thing::Car) > 5, "{} {} {} {}", count(Thing::Tree), count(Thing::Lamp), count(Thing::Person), count(Thing::Car));
        for s in &list {
            let p = s.at.truncate();
            match s.of {
                // 左側通行なので、北側の車線は東へ、南側の車線は西へ進む
                Thing::Car => assert!((s.angle.rem_euclid(360.0) - if p.y < 6.5 { 270.0 } else { 90.0 }).abs() < 1.0, "{p} {}", s.angle),
                Thing::Tree if p.y > 30.0 => {}
                Thing::Yard | Thing::Hedge => assert!(land.roads.of(p).is_none() && p.x < 61.0, "{p}"),
                _ => assert!(land.roads.of(p) == Some(Use::Walk) && p.x < 60.0, "{p}"),
            }
        }
    }

    #[test]
    fn lines_lie_on_the_carriageway() {
        let s = lines(&street());
        assert!(!s.idx.is_empty());
        assert!(s.pos.iter().all(|p| (0.0..13.0).contains(&p.y) && (p.z - 5.0 - PAINT).abs() < 1e-6));
    }
}
