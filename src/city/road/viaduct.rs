//! 高速道路の高架。地図の線のつながりから、路面の高さ、出入口の坂、上下の交差を決め、路面、桁、橋脚、遮音壁を作る。長さは m。
//!
//! 線の位置、車線の数、上下の順は OpenStreetMap による。路面の高さは、周りの写真と、下を通る道路や橋の高さから決めた推定。

use crate::city::night::{Glow, Night};
use crate::city::osm::Way;
use crate::city::river::LEVEL;
use crate::city::roads::{key, steps, widen};
use crate::city::site::{METAL, Yard, plain};
use crate::city::soup::Soup;
use crate::city::street::{Spot, Spread, Thing, heading, pick};
use crate::doc::{Material, Role};
use crate::geometry::BASE;
use crate::region::{self, Region};
use glam::{DVec2, DVec3, dvec2, dvec3};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

/// 本線の路面の高さ（T.P. m）。大江橋の上に、車の通れる高さを残す。
const HIGH: f64 = 13.0;
/// 出入口の坂の長さ。勾配は約5.5%になる。
const RUN: f64 = 190.0;
/// 交差する所の、上と下の路面の差と、持ち上げた所から戻る勾配
const CLEAR: f64 = 6.2;
const EASE: f64 = 0.055;
/// 線を分ける間隔と、車線の幅
const STEP: f64 = 5.0;
const LANE: f64 = 3.3;
/// 床の厚さ、桁の下端までの深さ、これより低い所では橋脚の代わりに壁で支える高さ
const SLAB: f64 = 0.6;
const DEEP: f64 = 2.1;
const LOW: f64 = 4.8;

/// 高架の部分ごとの立体
#[derive(Default)]
pub struct Elevated {
    pub top: Soup,
    /// 鋼の桁
    pub beam: Soup,
    /// 床版、橋脚、道路灯の柱
    pub body: Soup,
    /// 遮音壁と、その緑の線
    pub wall: Soup,
    pub stripe: Soup,
    pub line: Soup,
}

impl Elevated {
    pub fn put(&self, s: &mut Yard) {
        use Material::{Concrete as RC, Panel as PN, Steel as ST};
        for (t, m) in [
            (plain("高速道路の路面", Role::Floor, RC, 33, [82, 83, 86], METAL), &self.top),
            (plain("高速道路の鋼の桁", Role::Beam, ST, 1, [206, 200, 166], METAL), &self.beam),
            (plain("高速道路の橋脚", Role::Beam, RC, 2, [188, 184, 170], METAL), &self.body),
            (plain("高速道路の遮音壁", Role::Railing, PN, 1, [214, 217, 212], METAL), &self.wall),
            (plain("高速道路の遮音壁の線", Role::Railing, PN, 1, [96, 152, 118], METAL), &self.stripe),
            (plain("道路 白線", Role::Site, PN, 1, [222, 222, 218], METAL), &self.line),
        ] {
            let id = s.ty(t);
            s.spread(id, m);
        }
    }
}

/// 1本の道：高さの入った中心線、車線の数、幅の半分
struct Lane {
    at: Vec<DVec3>,
    lanes: usize,
    half: f64,
}

impl Lane {
    fn new(at: Vec<DVec3>, lanes: usize) -> Lane {
        Lane { at, lanes, half: lanes as f64 * LANE / 2.0 + 1.1 }
    }

    /// i 番目の点の、左へ y、上へ z の位置。折れ目で縁がずれないように、前後の向きの平均を使う。
    fn edge(&self, i: usize, y: f64, z: f64) -> DVec3 {
        let d = (self.at[(i + 1).min(self.at.len() - 1)] - self.at[i.saturating_sub(1)]).truncate().normalize_or_zero();
        self.at[i] + (d.perp() * y).extend(z)
    }

    fn flat(&self) -> Vec<DVec2> {
        self.at.iter().map(|p| p.truncate()).collect()
    }

    /// 点の近くの路面の高さ
    fn z(&self, p: DVec2) -> f64 {
        let near = self.at.windows(2).map(|w| {
            let (a, b) = (w[0].truncate(), w[1].truncate());
            let t = ((p - a).dot(b - a) / a.distance_squared(b).max(1e-9)).clamp(0.0, 1.0);
            (a.lerp(b, t).distance_squared(p), w[0].z + (w[1].z - w[0].z) * t)
        });
        near.min_by(|a, b| a.0.total_cmp(&b.0)).map_or(HIGH, |n| n.1)
    }
}

/// 高架の道の集まり
pub struct Viaduct {
    /// 路面の範囲
    pub list: Vec<Region>,
    lanes: Vec<Lane>,
    /// 升目ごとの、道の番号と区間の番号
    cells: HashMap<(i32, i32), Vec<(usize, usize)>>,
    /// 足元がこれより低い所は水面とみなし、地面まで下ろす壁を作らない
    sea: f64,
}

/// 地図の線を分けた点と、そのつながり
#[derive(Default)]
struct Web {
    at: Vec<DVec2>,
    next: Vec<Vec<(usize, f64)>>,
    find: HashMap<(i64, i64), usize>,
}

impl Web {
    fn add(&mut self, p: DVec2) -> usize {
        self.at.push(p);
        self.next.push(vec![]);
        self.at.len() - 1
    }

    /// 地図にある点。同じ位置の点は、線の間でつながっているものとして、1つにまとめる。
    fn node(&mut self, p: DVec2) -> usize {
        if let Some(i) = self.find.get(&key(p)) {
            return *i;
        }
        let i = self.add(p);
        self.find.insert(key(p), i);
        i
    }

    /// from の点からの、道のりに沿った距離。pass が偽の点から先へは進まない。
    fn far(&self, from: &[usize], limit: f64, pass: impl Fn(usize) -> bool) -> Vec<f64> {
        let mut far = vec![f64::INFINITY; self.at.len()];
        // 1mm 単位の整数にして、近い順に取り出す
        let mut heap: BinaryHeap<Reverse<(u64, usize)>> = from.iter().map(|i| Reverse((0, *i))).collect();
        from.iter().for_each(|i| far[*i] = 0.0);
        while let Some(Reverse((_, i))) = heap.pop() {
            if far[i] > 0.0 && !pass(i) {
                continue;
            }
            for (j, l) in &self.next[i] {
                let d = far[i] + l;
                if d < far[*j] - 1e-6 && d < limit {
                    far[*j] = d;
                    heap.push(Reverse(((d * 1000.0) as u64, *j)));
                }
            }
        }
        far
    }
}

/// 線分 a〜b と c〜d の交わる点
fn cross(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> Option<DVec2> {
    let (u, v) = (b - a, d - c);
    let k = u.perp_dot(v);
    if k.abs() < 1e-9 {
        return None;
    }
    let (s, t) = ((c - a).perp_dot(v) / k, (c - a).perp_dot(u) / k);
    ((0.0..=1.0).contains(&s) && (0.0..=1.0).contains(&t)).then(|| a + u * s)
}

impl Viaduct {
    /// 原点から reach までの範囲を作る。ground は地面の高さ。
    pub fn new(ways: &[Way], reach: f64, ground: impl Fn(DVec2) -> f64) -> Viaduct {
        let street = |w: &&Way| !w.tag("highway").is_empty() && w.line.len() > 1 && w.tag("tunnel") != "yes";
        let raised = |w: &Way| w.tag("highway").starts_with("motorway") && !w.tag("bridge").is_empty();
        let high: Vec<&Way> = ways.iter().filter(street).filter(|w| raised(w)).collect();
        let low: std::collections::HashSet<_> = ways.iter().filter(street).filter(|w| !raised(w)).flat_map(|w| &w.line).map(|p| key(*p)).collect();
        let mut web = Web::default();
        let main = |w: &Way| w.tag("highway") == "motorway";
        let mut on_main = vec![];
        let runs: Vec<Vec<usize>> = high.iter().map(|w| {
            let mut run = vec![web.node(w.line[0])];
            for s in w.line.windows(2) {
                let n = (s[0].distance(s[1]) / STEP).ceil().max(1.0) as usize;
                // 途中に加えた点は、ほかの線の点と同じ位置になっても、つながない
                run.extend((1..n).map(|k| web.add(s[0].lerp(s[1], k as f64 / n as f64))));
                run.push(web.node(s[1]));
            }
            run.dedup();
            for p in run.windows(2) {
                let l = web.at[p[0]].distance(web.at[p[1]]);
                web.next[p[0]].push((p[1], l));
                web.next[p[1]].push((p[0], l));
            }
            on_main.resize(web.at.len(), false);
            if main(w) {
                run.iter().for_each(|i| on_main[*i] = true);
            }
            run
        }).collect();
        let base: Vec<f64> = web.at.iter().map(|p| ground(*p)).collect();
        let landed: Vec<usize> = (0..web.at.len()).filter(|i| !on_main[*i] && low.contains(&key(web.at[*i]))).collect();
        let trunk: Vec<usize> = (0..web.at.len()).filter(|i| on_main[*i]).collect();
        // 出入口は、地上に着く点から、本線に着く点か RUN の距離までで上りきる
        let (up, down) = (web.far(&landed, f64::MAX, |i| !on_main[i]), web.far(&trunk, f64::MAX, |i| !on_main[i]));
        let mut z: Vec<f64> = (0..web.at.len()).map(|i| {
            let t = if on_main[i] || up[i].is_infinite() { 1.0 } else { (up[i] / (up[i] + down[i]).min(RUN)).min(1.0) };
            base[i] + (HIGH - base[i]) * t
        }).collect();
        // 交差する所では、上の道を持ち上げ、前後に緩い坂を付ける
        let layer = |w: &Way| w.num("layer").unwrap_or(1.0);
        let mut hits = vec![];
        for (i, a) in high.iter().enumerate() {
            for (j, b) in high.iter().enumerate().filter(|(_, b)| layer(b) < layer(a)) {
                for s in a.line.windows(2) {
                    hits.extend(b.line.windows(2).filter(|t| !t.iter().any(|p| s.contains(p))).filter_map(|t| cross(s[0], s[1], t[0], t[1])).map(|p| (layer(a), i, j, p)));
                }
            }
        }
        hits.sort_by(|a, b| a.0.total_cmp(&b.0));
        let near = |run: &[usize], p: DVec2| run.iter().copied().min_by(|a, b| web.at[*a].distance_squared(p).total_cmp(&web.at[*b].distance_squared(p))).unwrap_or(0);
        for (_, i, j, p) in &hits {
            let (over, under) = (near(&runs[*i], *p), near(&runs[*j], *p));
            let need = z[under] + CLEAR;
            if z[over] < need - 0.05 {
                for (v, d) in web.far(&[over], CLEAR / EASE + 20.0, |_| true).into_iter().enumerate().filter(|v| v.1.is_finite()) {
                    // 下をくぐる道は、つながっていても持ち上げない。地上に着く所は、急な坂にしない。
                    if !runs[*j].contains(&v) {
                        z[v] = z[v].max((need - d * EASE).min(base[v] + up[v] * EASE * 1.5));
                    }
                }
            }
        }
        // 坂の折れ目を丸める
        let still: std::collections::HashSet<usize> = landed.into_iter().collect();
        for _ in 0..24 {
            z = (0..z.len()).map(|i| if still.contains(&i) || web.next[i].is_empty() { z[i] } else { z[i] * 0.5 + web.next[i].iter().map(|n| z[n.0]).sum::<f64>() / web.next[i].len() as f64 * 0.5 }).collect();
        }
        let mut lanes = vec![];
        for (w, run) in high.iter().zip(&runs) {
            let n = w.num("lanes").unwrap_or(2.0) as usize;
            for part in run.split(|i| web.at[*i].abs().max_element() > reach).filter(|r| r.len() > 1) {
                lanes.push(Lane::new(part.iter().map(|i| web.at[*i].extend(z[*i])).collect(), n));
            }
        }
        Viaduct::of(lanes)
    }

    /// 高さの決まっている中心線と、車線の数から作る
    pub fn along(lines: impl Iterator<Item = (Vec<DVec3>, usize)>) -> Viaduct {
        Viaduct { sea: f64::NEG_INFINITY, ..Viaduct::of(lines.map(|(l, n)| Lane::new(l, n)).collect()) }
    }

    /// 道の集まりから、路面の範囲と、近くの道を引くための升目の表を作る
    fn of(lanes: Vec<Lane>) -> Viaduct {
        let list = region::union(&lanes.iter().flat_map(|l| widen(&l.flat(), l.half)).collect::<Vec<_>>());
        let mut cells: HashMap<(i32, i32), Vec<(usize, usize)>> = HashMap::new();
        for (i, l) in lanes.iter().enumerate() {
            for (k, s) in l.at.windows(2).enumerate() {
                let (a, b) = (s[0].min(s[1]).truncate() - l.half, s[0].max(s[1]).truncate() + l.half);
                let (a, b) = ((a / CELL).floor().as_ivec2(), (b / CELL).floor().as_ivec2());
                for x in a.x..=b.x {
                    for y in a.y..=b.y {
                        cells.entry((x, y)).or_default().push((i, k));
                    }
                }
            }
        }
        Viaduct { list, lanes, cells, sea: LEVEL }
    }

    /// 点の上にある、of 以外の道の路面の高さ
    fn over(&self, p: DVec2, of: usize) -> impl Iterator<Item = f64> {
        let c = (p / CELL).floor().as_ivec2();
        self.cells.get(&(c.x, c.y)).into_iter().flatten().filter(move |s| s.0 != of).filter_map(move |(i, k)| {
            let l = &self.lanes[*i];
            let (a, b) = (l.at[*k].truncate(), l.at[k + 1].truncate());
            let t = (p - a).dot(b - a) / a.distance_squared(b).max(1e-9);
            ((0.0..=1.0).contains(&t) && a.lerp(b, t).distance(p) < l.half).then(|| l.at[*k].z + (l.at[k + 1].z - l.at[*k].z) * t)
        })
    }

    /// 橋脚の位置、道の向き、梁の長さの半分、路面の高さ。free は、柱を立ててよい所か。
    fn posts(&self, foot: &impl Fn(DVec2) -> f64, free: impl Fn(DVec2) -> bool) -> Vec<(DVec2, DVec2, f64, f64)> {
        let mut out: Vec<(DVec2, DVec2, f64, f64)> = vec![];
        for (i, l) in self.lanes.iter().enumerate() {
            for (p, d) in steps(&l.flat(), 6.0) {
                let z = l.z(p);
                let clear = || !self.over(p, i).any(|o| o < z - 3.0);
                if z - foot(p) > LOW && out.iter().all(|q| q.0.distance(p) > 34.0) && free(p) && clear() {
                    out.push((p, d, l.half - 0.3, z));
                }
            }
        }
        out
    }

    /// foot は柱の足元の高さ、free は柱を立ててよい所か、blue は夜に橋脚を青く照らす所か。
    pub fn build(&self, foot: impl Fn(DVec2) -> f64, free: impl Fn(DVec2) -> bool, blue: impl Fn(DVec2) -> bool, night: &mut Night) -> Elevated {
        let mut out = Elevated::default();
        for i in 0..self.lanes.len() {
            self.deck(i, &foot, &mut out);
            self.marks(i, &mut out, night);
        }
        for (p, d, half, top) in self.posts(&foot, free) {
            let z = foot(p);
            out.body.block(p.extend(0.0), d, dvec3(-1.1, -1.5, z), dvec3(1.1, 1.5, top - 3.4), BASE);
            if blue(p) {
                // 柱の四方の足元から、柱と桁を照らす光
                for (x, y) in [(0.0, 1.0), (0.0, -1.0), (1.0, 0.0), (-1.0, 0.0)] {
                    let n = d.rotate(dvec2(x, y));
                    let c = p + n * if x == 0.0 { 2.3 } else { 1.9 };
                    night.of(Glow::Blue).block(c.extend(0.0), n, dvec3(-0.2, -1.0, z.max(LEVEL + 0.6)), dvec3(0.2, 1.0, z.max(LEVEL + 0.6) + 0.12), BASE);
                }
            }
            // 桁を受ける、横に張り出した梁
            for (w, z0, z1) in [(0.55, top - 3.9, top - 3.0), (1.0, top - 3.0, top - DEEP)] {
                out.body.block(p.extend(0.0), d, dvec3(-1.2, -half * w, z0), dvec3(1.2, half * w, z1), BASE);
                let r = [dvec2(-1.2, -half * w), dvec2(-1.2, half * w), dvec2(1.2, half * w), dvec2(1.2, -half * w)].map(|q| (p + d.rotate(q)).extend(z0));
                out.body.face(&[r.to_vec()], BASE);
            }
        }
        out
    }

    /// 路面、床、桁、遮音壁
    fn deck(&self, i: usize, foot: &impl Fn(DVec2) -> f64, out: &mut Elevated) {
        let l = &self.lanes[i];
        let h = l.half;
        for k in 0..l.at.len() - 1 {
            // a、b は断面の中の点（左への距離と高さ）。進む向きに見て、a から b を右へ回す向きが表。
            let quad = |out: &mut Soup, a: (f64, f64), b: (f64, f64)| out.face(&[vec![l.edge(k, a.0, a.1), l.edge(k + 1, a.0, a.1), l.edge(k + 1, b.0, b.1), l.edge(k, b.0, b.1)]], BASE);
            quad(&mut out.top, (-h, 0.0), (h, 0.0));
            let mid = l.at[k].midpoint(l.at[k + 1]);
            let tall = mid.z - foot(mid.truncate());
            let solid = tall < LOW && foot(mid.truncate()) > self.sea;
            if !solid {
                quad(&mut out.body, (h, -SLAB), (-h, -SLAB));
                // 広い道では、箱の形の桁を2本並べる
                let boxes = if h > 4.5 { vec![(1.3 - h, -0.8), (0.8, h - 1.3)] } else { vec![(1.3 - h, h - 1.3)] };
                for (r, s) in boxes {
                    quad(&mut out.beam, (r, -DEEP), (r, -SLAB));
                    quad(&mut out.beam, (s, -SLAB), (s, -DEEP));
                    quad(&mut out.beam, (s, -DEEP), (r, -DEEP));
                }
            }
            for side in [-1.0, 1.0] {
                let face = |out: &mut Soup, a: (f64, f64), b: (f64, f64)| {
                    let (a, b) = ((a.0 * side, a.1), (b.0 * side, b.1));
                    if side < 0.0 { quad(out, a, b) } else { quad(out, b, a) }
                };
                if solid {
                    face(&mut out.body, (h, -tall - 0.4), (h, -SLAB));
                }
                // 同じ高さの隣の道とつながる所には、壁を立てない
                let rim = l.edge(k, h * side, 0.0).midpoint(l.edge(k + 1, h * side, 0.0));
                let (o, n) = (h, h - 0.25);
                face(&mut out.body, (o, -SLAB), (o, 0.0));
                if self.over(rim.truncate(), i).any(|z| (z - rim.z).abs() < 2.5) {
                    continue;
                }
                // 坂を下りた所では、壁を低くする
                let up = if solid { 0.9 } else { 1.7 };
                face(&mut out.wall, (o, 0.0), (o, up));
                face(&mut out.wall, (o, up), (n, up));
                face(&mut out.wall, (n, up), (n, 0.0));
                if !solid {
                    face(&mut out.stripe, (o + 0.025, 0.95), (o + 0.025, 1.11));
                    face(&mut out.stripe, (n - 0.025, 1.11), (n - 0.025, 0.95));
                }
            }
        }
    }

    /// 車線の境の線と、道路灯
    fn marks(&self, i: usize, out: &mut Elevated, night: &mut Night) {
        let l = &self.lanes[i];
        for (i, (p, d)) in steps(&l.flat(), 6.0).into_iter().enumerate() {
            let (n, slope) = (l.lanes as f64, (l.z(p + d * 1.5) - l.z(p - d * 1.5)) / 3.0);
            for k in 1..l.lanes {
                let c = p + d.perp() * (n / 2.0 - k as f64) * LANE;
                let at = |x: f64, y: f64| (c + d * x + d.perp() * y).extend(l.z(p) + slope * x + 0.02);
                out.line.face(&[vec![at(-1.5, -0.08), at(1.5, -0.08), at(1.5, 0.08), at(-1.5, 0.08)]], BASE);
            }
            // 道路灯：左右交互に、腕の先の光る面
            if i % 5 == 2 {
                let side = if i % 10 == 2 { 1.0 } else { -1.0 } * (n * LANE / 2.0 + 0.9);
                let c = (p + d.perp() * side).extend(l.z(p));
                if self.over(c.truncate(), usize::MAX).filter(|z| (z - c.z).abs() < 4.0).count() > 1 {
                    continue;
                }
                out.body.column(c, 0.09, 9.0, BASE);
                let arm = d.perp() * -side.signum();
                out.body.block(c, arm, dvec3(0.0, -0.05, 8.9), dvec3(2.4, 0.05, 9.0), BASE);
                night.strip(Glow::White, c + (arm * 1.5).extend(8.88), c + (arm * 2.4).extend(8.88), 0.34);
            }
        }
    }

    /// 走っている車の位置と向き
    pub fn cars(&self, inside: impl Fn(DVec2) -> bool) -> Vec<Spot> {
        let (mut out, mut used) = (vec![], Spread::new());
        for (j, l) in self.lanes.iter().enumerate() {
            for (i, (p, d)) in steps(&l.flat(), 9.0).into_iter().enumerate() {
                for k in 0..l.lanes {
                    let m = i * 8 + k + j * 5003;
                    let q = p + d.perp() * (l.lanes as f64 / 2.0 - k as f64 - 0.5) * LANE;
                    if pick(m, 301) < 0.16 && inside(q) && used.clear(q, 2.6) && used.clear(q + d * 5.0, 3.0) && used.clear(q - d * 5.0, 3.0) {
                        used.add(q);
                        out.push(Spot { of: Thing::Car, at: q.extend(l.z(p)), angle: heading(d) });
                    }
                }
            }
        }
        out
    }
}

/// 区間を探す升目の大きさ
const CELL: f64 = 24.0;

#[cfg(test)]
mod tests {
    use crate::city::deck::within;
    use super::*;

    fn way(tags: &[(&str, &str)], line: &[(f64, f64)]) -> Way {
        Way { tags: tags.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), line: line.iter().map(|p| dvec2(p.0, p.1)).collect() }
    }

    fn town() -> Viaduct {
        let up = |of: &'static str, layer: &'static str| [("highway", of), ("bridge", "yes"), ("layer", layer), ("lanes", "2")];
        Viaduct::new(&[
            way(&up("motorway", "2"), &[(-600.0, 0.0), (0.0, 0.0), (600.0, 0.0)]),
            // 本線から分かれて、地上の道に下りる出口
            way(&up("motorway_link", "1"), &[(0.0, 0.0), (100.0, -30.0), (400.0, -40.0)]),
            way(&[("highway", "secondary")], &[(400.0, -40.0), (500.0, -40.0)]),
            // 本線をまたぐ道
            way(&up("motorway", "3"), &[(-300.0, -400.0), (-300.0, 400.0)]),
        ], 1000.0, |_| 3.0)
    }

    #[test]
    fn ramps_come_down_and_crossings_pass_over() {
        let v = town();
        let (main, ramp, over) = (&v.lanes[0], &v.lanes[1], &v.lanes[2]);
        assert!(main.at.iter().all(|p| (p.z - HIGH).abs() < 0.3));
        assert!((ramp.at[0].z - HIGH).abs() < 0.3 && (ramp.at[ramp.at.len() - 1].z - 3.0).abs() < 1e-9);
        assert!(over.z(dvec2(-300.0, 0.0)) > HIGH + 5.0 && (over.z(dvec2(-300.0, 390.0)) - HIGH).abs() < 0.2);
        // 坂は、どこでも 9% より緩い
        for l in &v.lanes {
            assert!(l.at.windows(2).all(|s| (s[1].z - s[0].z).abs() / s[0].truncate().distance(s[1].truncate()).max(0.1) < 0.09));
        }
    }

    #[test]
    fn posts_stand_clear_of_the_road_below() {
        let v = town();
        let posts = v.posts(&|_| 3.0, |_| true);
        assert!(posts.len() > 20);
        for (p, _, _, z) in &posts {
            assert!(z - 3.0 > LOW && !v.lanes.iter().any(|l| l.z(*p) < z - 3.0 && within(*p, &region::union(&widen(&l.flat(), l.half)))));
        }
        let built = v.build(|_| 3.0, |_| true, |_| false, &mut Night::default());
        assert!([&built.top, &built.beam, &built.body, &built.wall].iter().all(|s| !s.pos.is_empty() && s.pos.iter().all(|p| p.is_finite())));
    }
}
