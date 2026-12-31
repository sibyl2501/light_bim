//! 車道と歩道が分かれていない3D都市モデルのために、OpenStreetMap の道路の中心線と車線の数から、車道、歩道、交差点、
//! 路面の線、車の並びを作る。長さは m。多角形の演算（region.rs）だけは mm で行う。

use crate::city::gml::{Paved, Rings, Use};
use crate::city::land::{Cells, Land, bounds, inside};
use crate::city::osm::Way;
use crate::city::site::mm;
use crate::city::soup::Soup;
use crate::city::street::{Spot, Spread, Thing, heading, mark, pick};
use crate::region::{self, Region, Ring};
use glam::DVec2;
use rayon::prelude::*;
use std::collections::HashMap;
use std::f64::consts::TAU;

/// 車線の幅
const LANE: f64 = 3.0;
/// 歩道の幅の目安。3D都市モデルに道路の輪郭がない所で使う。
const WALK: f64 = 3.0;
/// 遠景で、幅の広い道の縁から、歩道として扱う幅
const SIDE: f64 = 9.0;
/// 道路の面を分ける大きさ
const PIECE: f64 = 48.0;

/// 道1本
pub struct Road {
    pub line: Vec<DVec2>,
    pub lanes: usize,
    pub oneway: bool,
    /// 高架の階層。地上は 0。
    pub layer: i32,
    /// 信号や停止線のある、幅の広い道か
    pub main: bool,
    /// 遠景でも歩道を分ける、広さのある道か
    walks: bool,
    /// 車線の数が、地図に書いてあるか
    told: bool,
    pub half: f64,
}

/// lanes 車線の道の、中心線から車道の縁まで
fn half(lanes: usize) -> f64 {
    (lanes as f64 * LANE / 2.0 + 0.4).max(2.3)
}

impl Road {
    /// 道路の種類から、車線の数と幅を決める。歩道や地下の道など、車道として扱わないものは None。
    fn read(w: &Way) -> Option<Road> {
        let kind = w.tag("highway");
        let one = w.tag("oneway") == "yes";
        let (lanes, main) = match kind {
            "trunk" | "primary" => (if one { 3 } else { 4 }, true),
            "secondary" | "tertiary" => (2, true),
            "unclassified" | "residential" | "service" | "motorway_link" | "trunk_link" | "primary_link" | "tertiary_link" => (1, false),
            _ => return None,
        };
        // 地下の道と、駐車場の中の通路は除く。建物の下をくぐる幅の広い道は、地上の道として扱う。
        let under = !w.tag("tunnel").is_empty() && !(main && w.tag("tunnel") == "building_passage");
        if under || w.tag("service") == "parking_aisle" || w.line.len() < 2 {
            return None;
        }
        let layer = w.num("layer").map_or(0, |n| n as i32);
        if layer < 0 {
            return None;
        }
        let told = w.num("lanes");
        let lanes = told.map_or(lanes, |n| n as usize).clamp(1, 10);
        Some(Road { line: w.line.clone(), lanes, oneway: one, layer, main, walks: main, told: told.is_some(), half: half(lanes) })
    }

    /// 1つの向きの車線の数と、中心線からの位置（左が正）。左側通行とする。
    fn ways(&self) -> Vec<(f64, Vec<f64>)> {
        let at = |k: usize| (self.lanes as f64 / 2.0 - k as f64 - 0.5) * LANE;
        if self.oneway {
            return vec![(1.0, (0..self.lanes).map(at).collect())];
        }
        let left = self.lanes.div_ceil(2);
        vec![(1.0, (0..left).map(at).collect()), (-1.0, (left..self.lanes).map(at).collect())]
    }

    /// 1m おきの点と、その向き
    fn steps(&self) -> Vec<(DVec2, DVec2)> {
        steps(&self.line, 1.0)
    }
}

/// 折れ線の上の、およそ gap おきの点と、その向き
pub fn steps(line: &[DVec2], gap: f64) -> Vec<(DVec2, DVec2)> {
    let mut out = vec![];
    let mut next = gap / 2.0;
    for s in line.windows(2) {
        let (d, l) = ((s[1] - s[0]).normalize_or_zero(), s[0].distance(s[1]));
        while next < l {
            out.push((s[0] + d * next, d));
            next += gap;
        }
        next -= l;
    }
    out
}

fn disc(c: DVec2, r: f64) -> Ring {
    mm(&(0..16).map(|i| c + DVec2::from_angle(i as f64 / 16.0 * TAU) * r).collect::<Vec<_>>())
}

/// 折れ線を、両側に half ずつ広げた多角形の集まり。重なったまま返す。
pub fn widen(line: &[DVec2], half: f64) -> Vec<Ring> {
    let mut out: Vec<Ring> = line.iter().map(|p| disc(*p, half)).collect();
    for s in line.windows(2) {
        let n = (s[1] - s[0]).normalize_or_zero().perp() * half;
        if n != DVec2::ZERO {
            out.push(mm(&[s[0] - n, s[1] - n, s[1] + n, s[0] + n]));
        }
    }
    out
}

/// p から線分までの距離
fn gap(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let d = b - a;
    p.distance(a + d * ((p - a).dot(d) / d.length_squared().max(1e-9)).clamp(0.0, 1.0))
}

/// 線の端がつながっているかを比べるための、5cm 単位の座標
pub fn key(p: DVec2) -> (i64, i64) {
    ((p.x * 20.0).round() as i64, (p.y * 20.0).round() as i64)
}

/// 道の交わる所
struct Joint {
    at: DVec2,
    r: f64,
    /// 信号があるか、幅の広い道どうしが交わるか。ほかの交差点では、広い道の線は途切れない。
    busy: bool,
}

/// 道と交差点のつながり。車線や横断歩道の線、信号の位置を決めるのに使う。
pub struct Net {
    pub roads: Vec<Road>,
    joints: Vec<Joint>,
    /// 横断歩道の中心線
    zebra: Vec<(DVec2, DVec2)>,
    /// 信号機のある点
    signals: Vec<DVec2>,
}

/// 道路の敷地の輪郭。道の幅を測るために使う。
struct Widths {
    list: Vec<Vec<DVec2>>,
    cells: Cells,
}

impl Widths {
    fn new(lots: &[Rings]) -> Widths {
        let list: Vec<Vec<DVec2>> = lots.iter().map(|r| r[0].iter().map(|p| p.truncate()).collect()).collect();
        let mut cells = Cells::new(20.0);
        for (i, r) in list.iter().enumerate() {
            let (lo, hi) = bounds(r.iter().copied());
            cells.add(lo, hi, i);
        }
        Widths { list, cells }
    }

    /// 道に沿って測った幅の、中央の値。測れなければ None。
    fn of(&self, line: &[DVec2]) -> Option<f64> {
        let on = |p: DVec2| self.cells.near(p, p).into_iter().any(|i| inside(p, &self.list[i]));
        let mut all: Vec<f64> = steps(line, 6.0).into_iter().filter(|s| on(s.0)).map(|(p, d)| {
            [1.0, -1.0].iter().map(|k| (1..50).map(|i| i as f64 * 0.5).find(|t| !on(p + d.perp() * *k * *t)).unwrap_or(25.0)).sum()
        }).collect();
        all.sort_by(f64::total_cmp);
        all.get(all.len() / 2).copied()
    }
}

impl Net {
    /// 道路の中心線から、交差点、横断歩道、信号機の位置を求める。
    /// 車線の数が地図に書かれていない道は、道路の敷地 lots の幅から決める。
    pub fn new(ways: &[Way], lots: &[Rings]) -> Net {
        let mut roads: Vec<Road> = ways.iter().filter_map(Road::read).collect();
        let wide = Widths::new(lots);
        roads.par_iter_mut().filter(|r| r.layer == 0).for_each(|r| {
            let Some(w) = wide.of(&r.line) else { return };
            // 両側に 2.5m ずつの歩道を取った残りを、車線に分ける
            let n = ((w - 5.0) / LANE).floor().max(1.0) as usize;
            r.walks |= w > 9.5;
            if !r.told {
                r.lanes = match (r.main, r.oneway) {
                    (false, _) => n.min(2),
                    (true, true) => n.clamp(1, 5),
                    (true, false) => (n / 2 * 2).clamp(2, 6),
                };
                r.half = half(r.lanes);
            }
        });
        let signals: Vec<DVec2> = ways.iter().filter(|w| w.line.len() == 1 && (w.tag("highway") == "traffic_signals" || w.tag("crossing") == "traffic_signals")).map(|w| w.line[0]).collect();
        // 同じ点に集まる道の、向きと幅の広い道か。ほぼ一直線につながるだけの点は、交差点としない。
        let mut arms: HashMap<(i64, i64), (DVec2, Vec<(DVec2, bool)>, f64)> = HashMap::new();
        for r in roads.iter().filter(|r| r.layer == 0) {
            for (i, p) in r.line.iter().enumerate() {
                let a = arms.entry(key(*p)).or_insert((*p, vec![], 0.0));
                let near = [i.checked_sub(1), (i + 1 < r.line.len()).then_some(i + 1)];
                a.1.extend(near.into_iter().flatten().map(|k| ((r.line[k] - *p).normalize_or_zero(), r.main)));
                a.2 = a.2.max(r.half);
            }
        }
        let bent = |a: &[DVec2]| a.iter().any(|d| a.iter().any(|e| d.perp_dot(*e).abs() > 0.6));
        let of = |a: &[(DVec2, bool)], all: bool| a.iter().filter(|a| all || a.1).map(|a| a.0).collect::<Vec<_>>();
        let mut joints: Vec<Joint> = arms.into_values().filter(|a| a.1.len() >= 3 && bent(&of(&a.1, true))).map(|(at, a, half)| Joint { at, r: half + 1.0, busy: bent(&of(&a, false)) || signals.iter().any(|s| s.distance(at) < half + 10.0) }).collect();
        joints.sort_by(|a, b| a.at.x.total_cmp(&b.at.x).then(a.at.y.total_cmp(&b.at.y)));
        let cross = |w: &&Way| w.tag("highway") == "footway" && w.tag("footway") == "crossing" && w.tag("tunnel").is_empty() && !matches!(w.tag("crossing"), "no" | "unmarked");
        let zebra = ways.iter().filter(cross).flat_map(|w| w.line.windows(2).map(|s| (s[0], s[1]))).collect();
        Net { roads, joints, zebra, signals }
    }

    fn ground(&self) -> impl Iterator<Item = &Road> {
        self.roads.iter().filter(|r| r.layer == 0)
    }

    /// 車線の線を引いてよい所か。交差点と横断歩道の中には引かない。main は、幅の広い道の上か。
    fn calm(&self, p: DVec2, r: f64, main: bool) -> bool {
        self.joints.iter().all(|j| main && !j.busy || j.at.distance(p) > j.r + r) && self.zebra.iter().all(|z| gap(p, z.0, z.1) > 2.4 + r)
    }

    /// 道路の面。lots は道路の敷地、solid は建物の輪郭、lo〜hi は作る範囲。
    /// plain なら、細い道の歩道を分けずに、敷地の全体を車道にする。
    pub fn paved(&self, lots: &[Rings], solid: &[Ring], lo: DVec2, hi: DVec2, plain: bool) -> Vec<Paved> {
        let near = |r: &Ring| {
            let (a, b) = bounds(r.iter().map(|p| DVec2::from(*p) / 1000.0));
            a.cmple(hi).all() && b.cmpge(lo).all()
        };
        let merge = |v: Vec<Ring>| region::union(&v.into_iter().filter(near).collect::<Vec<_>>());
        let solid = merge(solid.to_vec());
        let wide = |more: f64| self.ground().flat_map(|r| widen(&r.line, r.half + more)).collect::<Vec<_>>();
        let mut road = region::minus(&merge(wide(0.0)), &solid);
        let joint = merge(self.joints.iter().map(|j| disc(j.at, j.r)).collect());
        let own: Vec<Ring> = lots.iter().map(|r| mm(&r[0].iter().map(|p| p.truncate()).collect::<Vec<_>>())).collect();
        let main = |more: f64| self.ground().filter(|r| r.walks).flat_map(|r| widen(&r.line, r.half + more)).collect::<Vec<_>>();
        let mut walk = region::minus(&region::minus(&merge([if plain { main(WALK) } else { wide(WALK) }, own].concat()), &road), &solid);
        if plain {
            let side = merge(main(SIDE));
            let rest: Vec<Ring> = region::minus(&walk, &side).into_iter().chain(road).flat_map(|r| fan(&r)).collect();
            (road, walk) = (region::union(&rest), region::meet(&walk, &side));
        }
        // 車道だけに囲まれた所は、中央分離帯か交通島
        let on = |p: DVec2| road.iter().any(|r| r.contains(p));
        let (island, walk): (Vec<Region>, Vec<Region>) = walk.into_iter().filter(|r| r.area() > 1e6).partition(|r| {
            let o = region::points(&r.outline);
            r.area() < 1.5e9 && (0..o.len()).all(|i| {
                let (a, b) = (o[i], o[(i + 1) % o.len()]);
                on((a + b) / 2.0 - (b - a).normalize_or_zero().perp() * 200.0)
            })
        });
        let mut out = vec![];
        for (of, list) in [(Use::Carriage, region::minus(&road, &joint)), (Use::Crossing, region::meet(&road, &joint)), (Use::Walk, walk), (Use::Island, island)] {
            for r in &list {
                out.extend(pieces(r, lo, hi).into_iter().map(|r| Paved { of, lod: 2, rings: std::iter::once(&r.outline).chain(&r.holes).map(|r| region::points(r).into_iter().map(|p| (p / 1000.0).extend(0.0)).collect()).collect() }));
            }
        }
        out
    }

    /// 車線の境、中央線、停止線、横断歩道
    pub fn lines(&self, land: &Land) -> Soup {
        let mut out = Soup::default();
        for r in self.ground() {
            let center = if r.oneway { usize::MAX } else { r.lanes.div_ceil(2) };
            // 線の位置と、線を引く条件。両端は、車道の外側の線。
            let mut rows: Vec<(f64, bool, f64)> = (1..r.lanes).map(|k| ((r.lanes as f64 / 2.0 - k as f64) * LANE, k != center, 0.0)).collect();
            rows.extend([(r.half - 0.35, false, 1.0), (0.35 - r.half, false, -1.0)]);
            let steps: Vec<(DVec2, DVec2, bool)> = r.steps().into_iter().map(|(p, d)| (p, d, self.calm(p, 1.2, r.main))).collect();
            for (y, dash, out_side) in rows {
                // 続けて引く所を、まっすぐな間だけ 3m までまとめる
                let mut run: Vec<(DVec2, DVec2)> = vec![];
                let mut flush = |run: &mut Vec<(DVec2, DVec2)>| {
                    if let (Some(a), Some(b)) = (run.first(), run.last())
                        && !mark(land, &mut out, (a.0 + b.0) / 2.0, a.1, run.len() as f64 + 0.02, 0.15)
                        && run.len() > 1
                    {
                        run.iter().for_each(|(p, d)| _ = mark(land, &mut out, *p, *d, 1.02, 0.15));
                    }
                    run.clear();
                };
                for (i, (p, d, calm)) in steps.iter().enumerate() {
                    let q = *p + d.perp() * y;
                    // 外側の線は、隣に別の車道があれば引かない
                    let edge = || out_side == 0.0 || !matches!(land.roads.of(q + d.perp() * out_side * 1.0), Some(Use::Carriage | Use::Crossing));
                    // 破線は、5m引いて5m空ける
                    let on = *calm && (!dash || i % 10 < 5) && edge();
                    if run.len() == 3 || run.first().is_some_and(|f| !on || f.1.dot(*d) < 0.9999) {
                        flush(&mut run);
                    }
                    if on {
                        run.push((q, *d));
                    }
                }
                flush(&mut run);
            }
        }
        for (a, b) in &self.zebra {
            let (d, l) = ((*b - *a).normalize_or_zero(), a.distance(*b));
            for k in 0..(l / 0.9) as usize {
                mark(land, &mut out, *a + d * (k as f64 + 0.5) * 0.9, d.perp(), 4.0, 0.45);
            }
        }
        for (p, d, lanes) in self.stops() {
            for x in lanes {
                mark(land, &mut out, p + d.perp() * x, d.perp(), LANE, 0.4);
            }
        }
        out
    }

    /// 幅の広い道の、車道と歩道の境に並べるガードレール。交差点、脇道、横断歩道の前は空ける。blocked は、置けない所か。
    pub fn rails(&self, land: &Land, blocked: impl Fn(DVec2) -> bool) -> Vec<Spot> {
        // 部品1枚の長さ
        const LONG: f64 = 4.0;
        let mut out = vec![];
        for r in self.ground().filter(|r| r.main) {
            for side in [1.0, -1.0] {
                let mut run: Vec<Spot> = vec![];
                for (p, d) in steps(&r.line, LONG) {
                    let n = d.perp() * side;
                    let q = p + n * (r.half + 0.35);
                    let walk = |q: DVec2| land.roads.of(q) == Some(Use::Walk) && !blocked(q);
                    let open = self.joints.iter().all(|j| j.at.distance(p) > if j.busy { j.r + 7.0 } else { 8.0 }) && self.zebra.iter().all(|z| gap(q, z.0, z.1) > 5.0);
                    let fits = open && [-LONG / 2.0, 0.0, LONG / 2.0].iter().all(|t| walk(q + d * *t) && walk(q + d * *t + n * 1.2));
                    if let Some(z) = land.roads.z(q).filter(|_| fits) {
                        // 板のある面を、車道へ向ける
                        run.push(Spot { of: Thing::Rail, at: q.extend(z), angle: (-n.perp()).to_angle().to_degrees() });
                    } else if run.len() > 1 {
                        out.append(&mut run);
                    } else {
                        // 1枚だけになった所には置かない
                        run.clear();
                    }
                }
                out.append(&mut run);
            }
        }
        out
    }

    /// 停止線の位置：車線の中心線の上の点、進む向き、車線の位置（向きの左が正）
    fn stops(&self) -> Vec<(DVec2, DVec2, Vec<f64>)> {
        let mut out = vec![];
        for r in self.ground().filter(|r| r.main) {
            for s in r.line.windows(2) {
                let d = s[1] - s[0];
                for (a, b) in &self.zebra {
                    let e = *b - *a;
                    let t = (*a - s[0]).perp_dot(e) / d.perp_dot(e);
                    let u = (*a - s[0]).perp_dot(d) / d.perp_dot(e);
                    if !(0.0..1.0).contains(&t) || !(-0.1..1.1).contains(&u) {
                        continue;
                    }
                    for (sign, lanes) in r.ways().into_iter().filter(|w| !w.1.is_empty()) {
                        let f = d.normalize_or_zero() * sign;
                        out.push((s[0] + d * t - f * 4.2, f, lanes.into_iter().map(|x| x * sign).collect()));
                    }
                }
            }
        }
        out
    }

    /// 車。車線の中央に、向きをそろえて並べる。main なら、幅の広い道だけに置く。
    pub fn cars(&self, land: &Land, main: bool) -> Vec<Spot> {
        let (mut out, mut used) = (vec![], Spread::new());
        for (j, r) in self.ground().enumerate().filter(|r| r.1.main || !main) {
            for (i, (p, d)) in r.steps().into_iter().enumerate() {
                for (sign, lanes) in r.ways() {
                    for (k, x) in lanes.iter().enumerate() {
                        let n = i * 16 + k + j * 7919;
                        let q = p + d.perp() * *x;
                        // 横断歩道の手前には、信号を待つ車が続く
                        let wait = r.main && self.zebra.iter().any(|z| gap(q + d * sign * 14.0, z.0, z.1) < 9.0);
                        let odds = if wait { 0.30 } else if r.main { 0.06 } else { 0.025 };
                        let room = [-2.8, 0.0, 2.8].iter().all(|t| land.roads.of(q + d * *t) == Some(Use::Carriage));
                        if pick(n, 8) < odds && room && self.calm(q, 2.6, false) && used.clear(q, 2.4) && [-4.2, 4.2].iter().all(|t| used.clear(q + d * *t, 2.2)) {
                            let Some(z) = land.roads.z(q) else { continue };
                            used.add(q);
                            out.push(Spot { of: Thing::Car, at: q.extend(z), angle: heading(d * sign) });
                        }
                    }
                }
            }
        }
        out
    }

    /// 車両用の信号機と、歩行者用の信号機。足元の点と、部品の角度。
    pub fn lights(&self, land: &Land, blocked: impl Fn(DVec2) -> bool) -> (Vec<(DVec2, f64)>, Vec<(DVec2, f64)>) {
        let lit = |p: DVec2| self.signals.iter().any(|s| s.distance(p) < 24.0);
        let off = |p: DVec2| land.roads.of(p) == Some(Use::Walk) && !blocked(p);
        let (mut cars, mut walks) = (vec![], vec![]);
        let (mut a_used, mut b_used) = (Spread::new(), Spread::new());
        for (p, d, lanes) in self.stops().into_iter().filter(|s| lit(s.0)) {
            // 停止線の左の、歩道に入った所に立てる
            let edge = lanes.iter().copied().fold(f64::MIN, f64::max);
            let hit = (0..12).map(|i| p + d * 1.2 + d.perp() * (edge + LANE / 2.0 + 0.5 + i as f64 * 0.5)).find(|q| off(*q));
            if let Some(q) = hit.filter(|q| a_used.clear(*q, 8.0)) {
                a_used.add(q);
                cars.push((q + d.perp() * 0.4, heading(-d)));
            }
        }
        for (a, b) in self.zebra.iter().filter(|z| z.0.distance(z.1) > 5.0) {
            for (p, q) in [(*a, *b), (*b, *a)] {
                let d = (q - p).normalize_or_zero();
                let hit = (0..14).map(|i| p + d * (3.0 - i as f64 * 0.5) + d.perp() * 2.5).find(|q| off(*q));
                if let Some(o) = hit.filter(|o| lit(p) && b_used.clear(*o, 5.0)) {
                    b_used.add(o);
                    walks.push((o - d * 0.3, heading(d)));
                }
            }
        }
        (cars, walks)
    }
}

/// 穴のある多角形を、穴のない多角形に分ける
pub fn fan(r: &Region) -> Vec<Ring> {
    if r.holes.is_empty() {
        return vec![r.outline.clone()];
    }
    let (a, b) = bounds(region::points(&r.outline).into_iter());
    // 穴の中央を通る縦の線で切る。穴が1つ減るので、いつか終わる。
    let (c, d) = bounds(region::points(&r.holes[0]).into_iter());
    let x = (c.x + d.x) / 2.0;
    let half = |l: f64, r: f64| vec![[l, a.y - 1.0], [r, a.y - 1.0], [r, b.y + 1.0], [l, b.y + 1.0]];
    [half(a.x - 1.0, x), half(x, b.x + 1.0)].iter().flat_map(|h| region::common(&r.outline, &r.holes, h)).flat_map(|r| fan(&r)).collect()
}

/// 広い板を、PIECE ごとの升目に分ける
fn pieces(r: &Region, lo: DVec2, hi: DVec2) -> Vec<Region> {
    let (a, b) = bounds(r.outline.iter().map(|p| DVec2::from(*p) / 1000.0));
    let (a, b) = (a.max(lo), b.min(hi));
    let mut out = vec![];
    let (i, j) = ((a / PIECE).floor().as_ivec2(), (b / PIECE).ceil().as_ivec2());
    for x in i.x..j.x {
        for y in i.y..j.y {
            let o = DVec2::new(x as f64, y as f64) * PIECE;
            let (p, q) = (o.max(lo), (o + PIECE).min(hi));
            if p.cmplt(q).all() {
                out.extend(region::common(&r.outline, &r.holes, &mm(&[p, DVec2::new(q.x, p.y), q, DVec2::new(p.x, q.y)])));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::city::Frame;
    use crate::city::land::Dem;

    fn way(tags: &[(&str, &str)], line: &[(f64, f64)]) -> Way {
        Way { tags: tags.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), line: line.iter().map(|p| DVec2::new(p.0, p.1)).collect() }
    }

    /// 東西の4車線の道と、南北の一方通行の道が、原点で交わる
    fn town() -> (Net, Land) {
        let net = Net::new(&[
            way(&[("highway", "primary"), ("lanes", "4")], &[(-90.0, 0.0), (0.0, 0.0), (90.0, 0.0)]),
            way(&[("highway", "tertiary"), ("lanes", "2"), ("oneway", "yes")], &[(0.0, -90.0), (0.0, 0.0), (0.0, 90.0)]),
            way(&[("highway", "service"), ("tunnel", "yes")], &[(-50.0, -50.0), (50.0, -50.0)]),
            way(&[("highway", "footway"), ("footway", "crossing")], &[(-20.0, -9.0), (-20.0, 9.0)]),
            way(&[("highway", "traffic_signals")], &[(-12.0, 0.0)]),
        ], &[]);
        let (lo, hi) = (DVec2::splat(-80.0), DVec2::splat(80.0));
        let house = mm(&crate::build::corners(DVec2::new(40.0, 30.0), DVec2::new(30.0, 40.0)));
        let paved = net.paved(&[], &[house], lo, hi, false);
        let f = Frame { lat: 35.6742, lon: 139.7512 };
        (net, Land::new(Dem::new(f, 15, &[(29104, 12904, vec![0; 256 * 256 * 3])]).unwrap(), paved, lo, hi))
    }

    #[test]
    fn center_lines_become_streets() {
        let (net, land) = town();
        assert_eq!((net.joints.len(), net.roads.len()), (1, 2));
        let of = |x: f64, y: f64| land.roads.of(DVec2::new(x, y));
        assert_eq!((of(-40.0, 5.0), of(-40.0, 8.0), of(0.0, 0.0), of(-40.0, 12.0)), (Some(Use::Carriage), Some(Use::Walk), Some(Use::Crossing), None));
        let area: f64 = land.roads.list.iter().filter(|r| matches!(r.0, Use::Carriage | Use::Crossing)).map(|r| crate::roof::area(&r.1[0].iter().map(|p| p.truncate()).collect::<Vec<_>>())).sum();
        assert!((area - (160.0 * 12.8 + 160.0 * 6.8 - 12.8 * 6.8)).abs() < 15.0, "{area}");
    }

    #[test]
    fn lanes_follow_the_width_of_the_lot() {
        let lot = |w: f64| vec![vec![crate::build::corners(DVec2::new(-50.0, -w / 2.0), DVec2::new(50.0, w / 2.0)).into_iter().map(|p| p.extend(0.0)).collect()]];
        let road = |kind: &str, w: f64| Net::new(&[way(&[("highway", kind)], &[(-50.0, 0.0), (50.0, 0.0)])], &lot(w)).roads.remove(0);
        let read = |kind: &str, w: f64| (road(kind, w).lanes, road(kind, w).walks);
        assert_eq!((read("residential", 6.0), read("unclassified", 12.0), read("secondary", 18.4)), ((1, false), (2, true), (4, true)));
        // 地図に車線の数があれば、それを使う
        let told = Net::new(&[way(&[("highway", "secondary"), ("lanes", "3")], &[(-50.0, 0.0), (50.0, 0.0)])], &lot(30.0));
        assert_eq!(told.roads[0].lanes, 3);
    }

    #[test]
    fn rails_leave_the_corners_and_the_crossings_open() {
        let (net, land) = town();
        let list = net.rails(&land, |_| false);
        assert!(list.len() > 20, "{}", list.len());
        for r in &list {
            // 交差点の近くと、横断歩道の前には置かない
            assert!(r.at.truncate().length() > 12.0 && gap(r.at.truncate(), net.zebra[0].0, net.zebra[0].1) > 5.0);
            // 歩道の側に置き、正面（-y）を車道へ向ける
            let front = DVec2::from_angle((r.angle - 90.0).to_radians());
            assert!(land.roads.of(r.at.truncate()) == Some(Use::Walk) && land.roads.of(r.at.truncate() + front * 0.8) == Some(Use::Carriage));
        }
    }

    #[test]
    fn cars_and_stop_lines_keep_left() {
        let (net, land) = town();
        let cars = net.cars(&land, false);
        assert!(cars.len() > 10, "{}", cars.len());
        for c in &cars {
            // 左側通行なので、東西の道では、北側が東へ、南側が西へ進む。南北の道は、北への一方通行。
            let want = if c.at.x.abs() < 3.4 && c.at.y.abs() > 7.0 { 180.0 } else if c.at.y > 0.0 { 90.0 } else { 270.0 };
            assert!((c.angle.rem_euclid(360.0) - want).abs() < 1.0, "{:?}", c);
        }
        let stops = net.stops();
        assert_eq!(stops.len(), 2);
        assert!(stops.iter().all(|(p, d, lanes)| lanes.len() == 2 && (p.x + 20.0) * d.x < 0.0 && lanes.iter().all(|x| *x > 0.0)), "{stops:?}");
        assert!(net.lines(&land).seen_from_above() > 30.0);
        let (a, b) = net.lights(&land, |_| false);
        assert!((1..=2).contains(&a.len()) && b.len() == 2, "{} {}", a.len(), b.len());
    }
}
