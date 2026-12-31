//! 緩やかな平地に広がる、六角形の街区の低層の街。道、白い中低層の建物、土手に囲まれた池、草地、並木を作る。長さは m。
//!
//! 地面は、標高データをならした滑らかな面（Plain）に合わせる。街区の形は、六角形の格子の頂点を少しずらして決める。

use crate::city::night::{Glow, Night};
use crate::city::shell::{self, RIBBON, Style};
use crate::city::site::{METAL, SLAB, Skin, Yard, coat, part, plain, skin, snap};
use crate::city::soup::Soup;
use crate::city::street::{Spot, Spread, Thing, heading, pick};
use crate::doc::*;
use crate::geometry::BASE;
use crate::parts::Part;
use glam::{DVec2, DVec3, dvec2};
use std::collections::HashMap;

/// ならした地面。間隔 CELL の格子の値を、2回微分まで連続な曲線（3次のBスプライン）でつなぐ。
pub struct Plain {
    lo: DVec2,
    size: (usize, usize),
    z: Vec<f64>,
}

/// 格子の間隔（m）
const CELL: f64 = 110.0;

impl Plain {
    /// lo〜hi の範囲を、高さ of からならす
    pub fn new(lo: DVec2, hi: DVec2, of: impl Fn(DVec2) -> f64) -> Plain {
        let lo = lo - CELL * 2.0;
        let size = (((hi + CELL * 3.0 - lo) / CELL).ceil()).as_uvec2();
        let size = (size.x as usize, size.y as usize);
        // 格子の点の周り 90m の平均
        let mean = |p: DVec2| (0..25).map(|i| of(p + (dvec2((i % 5) as f64, (i / 5) as f64) - 2.0) * 45.0)).sum::<f64>() / 25.0;
        Plain { lo, size, z: (0..size.0 * size.1).map(|i| mean(lo + dvec2((i % size.0) as f64, (i / size.0) as f64) * CELL)).collect() }
    }

    /// 点 p の高さ。周りの16個の格子の値に、3次のBスプラインの重みを掛けて足す。
    pub fn z(&self, p: DVec2) -> f64 {
        let q = ((p - self.lo) / CELL).clamp(DVec2::ONE, dvec2(self.size.0 as f64 - 2.01, self.size.1 as f64 - 2.01));
        let (o, t) = (q.floor(), q - q.floor());
        let w = |t: f64| [(1.0 - t).powi(3) / 6.0, (3.0 * t.powi(3) - 6.0 * t * t + 4.0) / 6.0, (-3.0 * t.powi(3) + 3.0 * t * t + 3.0 * t + 1.0) / 6.0, t.powi(3) / 6.0];
        let (u, v) = (w(t.x), w(t.y));
        let (x, y) = (o.x as usize - 1, o.y as usize - 1);
        (0..16).map(|i| u[i % 4] * v[i / 4] * self.z[(y + i / 4) * self.size.0 + x + i % 4]).sum()
    }
}

/// 街区の使い方
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Use {
    Homes,
    /// 中層の集合住宅や事務所の多い街区
    Dense,
    Pond,
    Green,
}

/// 六角形の街区。ring は道の中心線で、反時計回り。
pub struct Block {
    pub ring: Vec<DVec2>,
    pub of: Use,
    /// 隣にも街区がある辺
    shared: [bool; 6],
    seed: usize,
}

/// 六角形の1辺の長さと、頂点をずらす幅
const SIDE: f64 = 96.0;
const SHIFT: f64 = 30.0;
/// 道の中心線から、車道の縁と、歩道の縁まで
const ROAD: f64 = 4.6;
const WALK: f64 = 7.2;

/// 六角形の番号から中心へ。平らな辺を南北に向ける。
fn center(q: i32, r: i32) -> DVec2 {
    dvec2(1.5 * q as f64, 3f64.sqrt() * (r as f64 + q as f64 / 2.0)) * SIDE
}

/// 点を含む、ずらす前の六角形の番号
fn index(p: DVec2) -> (i32, i32) {
    let (q, r) = (p.x / 1.5 / SIDE, p.y / 3f64.sqrt() / SIDE - p.x / 3.0 / SIDE);
    let (mut a, mut b, c) = (q.round(), r.round(), (-q - r).round());
    let (da, db, dc) = ((a - q).abs(), (b - r).abs(), (c + q + r).abs());
    if da > db && da > dc { a = -b - c } else if db > dc { b = -a - c }
    (a as i32, b as i32)
}

/// 輪郭を内側へ d だけ寄せる。負なら広げる。点の数は変わらない。
fn inset(ring: &[DVec2], d: f64) -> Vec<DVec2> {
    let n = ring.len();
    (0..n).map(|i| {
        let (a, b, c) = (ring[(i + n - 1) % n], ring[i], ring[(i + 1) % n]);
        let (u, v) = ((b - a).normalize_or_zero().perp(), (c - b).normalize_or_zero().perp());
        b + (u + v) / (1.0 + u.dot(v)).max(0.3) * d
    }).collect()
}

/// 平地の街全体
pub struct Suburb {
    pub plain: Plain,
    pub blocks: Vec<Block>,
    tiles: HashMap<(i32, i32), usize>,
    /// 街区のある範囲
    range: (DVec2, DVec2),
    /// 上を通る道の中心線。建物を置かない。
    pub lines: Vec<Vec<DVec3>>,
}

/// 六角形の街区と、六角形の番号からの引き方
pub struct Blocks {
    list: Vec<Block>,
    tiles: HashMap<(i32, i32), usize>,
}

/// 白い外壁を中心にした、中低層の建物の外観
const LOOKS: [Skin; 6] = [
    skin(14, [232, 234, 232], SLAB, Style { floor: 3.2, ground: 3.4, band: 1.7, lift: 0.9, ..RIBBON }),
    skin(14, [222, 226, 228], SLAB, Style { floor: 3.4, ground: 3.6, band: 2.1, lift: 1.0, ..RIBBON }),
    skin(1, [240, 241, 240], METAL, Style { floor: 3.2, ground: 3.4, band: 1.4, lift: 0.9, ..RIBBON }),
    skin(14, [206, 208, 206], SLAB, Style { floor: 3.6, ground: 4.0, band: 2.0, lift: 1.0, ..RIBBON }),
    skin(14, [226, 218, 204], SLAB, Style { floor: 3.0, ground: 3.2, band: 1.6, lift: 0.9, ..RIBBON }),
    skin(14, [188, 196, 202], SLAB, Style { floor: 3.4, ground: 3.6, band: 1.9, lift: 1.0, ..RIBBON }),
];

/// lo〜hi の範囲に入るか。more だけ広げて調べる。
fn within(p: DVec2, (lo, hi): (DVec2, DVec2), more: f64) -> bool {
    p.cmpgt(lo - more).all() && p.cmplt(hi + more).all()
}

impl Suburb {
    /// lo〜hi の中の六角形のうち、fit が真になる所を街区にする。ponds の点を含む街区は、池にする。
    pub fn blocks(lo: DVec2, hi: DVec2, ponds: &[DVec2], fit: impl Fn(DVec2) -> bool) -> Blocks {
        let (a, b) = ((lo.x / SIDE / 1.5).floor() as i32 - 1, (hi.x / SIDE / 1.5).ceil() as i32 + 1);
        let n = (hi.max(-lo).max_element() / SIDE) as i32 + 2;
        let mut list: Vec<(i32, i32)> = (a..=b).flat_map(|q| (-n * 2..=n * 2).map(move |r| (q, r))).filter(|(q, r)| {
            let c = center(*q, *r);
            c.cmpgt(lo).all() && c.cmplt(hi).all() && fit(c) && (0..6).all(|k| fit(c + DVec2::from_angle(k as f64 * std::f64::consts::FRAC_PI_3) * SIDE))
        }).collect();
        list.sort_unstable();
        let tiles: HashMap<(i32, i32), usize> = list.iter().enumerate().map(|(i, k)| (*k, i)).collect();
        let blocks = list.iter().enumerate().map(|(i, (q, r))| {
            let c = center(*q, *r);
            let ring = (0..6).map(|k| {
                let p = c + DVec2::from_angle(k as f64 * std::f64::consts::FRAC_PI_3) * SIDE;
                // 同じ頂点は、どの街区から見ても同じ向きにずらす
                let n = ((p.x / 4.0).round() + 5000.0) as usize * 7919 + ((p.y / 4.0).round() + 5000.0) as usize;
                p + (dvec2(pick(n, 721), pick(n, 722)) - 0.5) * SHIFT
            }).collect();
            // 辺 k は、頂点 k と k+1 の間。隣の街区は、辺の中央の向きにある。
            let shared = [(1, 0), (0, 1), (-1, 1), (-1, 0), (0, -1), (1, -1)].map(|(a, b)| tiles.contains_key(&(q + a, r + b)));
            let t = pick(i, 723);
            let of = if ponds.iter().any(|p| index(*p) == (*q, *r)) || t < 0.03 { Use::Pond } else if t < 0.21 { Use::Green } else if t < 0.62 { Use::Homes } else { Use::Dense };
            Block { ring, of, shared, seed: i }
        }).collect();
        Blocks { list: blocks, tiles }
    }

    pub fn new(plain: Plain, Blocks { list, tiles }: Blocks) -> Suburb {
        let range = list.iter().flat_map(|b| &b.ring).fold((DVec2::MAX, DVec2::MIN), |(l, h), p| (l.min(*p), h.max(*p)));
        Suburb { plain, blocks: list, tiles, range, lines: vec![] }
    }

    /// いちばん近い街区までの、おおよその距離。街区の中では 0、150m より離れた所では無限大になることがある。
    pub fn gap(&self, p: DVec2) -> f64 {
        if !within(p, self.range, 170.0) {
            return f64::INFINITY;
        }
        let (q, r) = index(p);
        let near = (-2..=2).flat_map(|a| (-2..=2).map(move |b| (q + a, r + b))).filter(|k| self.tiles.contains_key(k));
        near.map(|(q, r)| (center(q, r).distance(p) - SIDE).max(0.0)).fold(f64::INFINITY, f64::min)
    }

    /// 街区の道の中心線から、車道の幅と more より離れているか
    pub fn off_road(&self, p: DVec2, more: f64) -> bool {
        let (q, r) = index(p);
        let near = (-1..=1).flat_map(|a| (-1..=1).map(move |b| (q + a, r + b))).filter_map(|k| self.tiles.get(&k));
        !near.map(|i| &self.blocks[*i].ring).any(|ring| (0..6).any(|k| {
            let (a, b) = (ring[k], ring[(k + 1) % 6]);
            a.lerp(b, ((p - a).dot(b - a) / a.distance_squared(b)).clamp(0.0, 1.0)).distance(p) < ROAD + more
        }))
    }

    /// 住宅の街区の道に沿って、電柱を立てる点の並び
    pub fn poles(&self) -> Vec<Vec<DVec3>> {
        let mut out = vec![];
        for b in self.blocks.iter().filter(|b| b.of == Use::Homes) {
            let ring = inset(&b.ring, ROAD + 0.6);
            for k in (0..6).filter(|k| *k < 3 || !b.shared[*k]) {
                let (p, q) = (ring[k], ring[(k + 1) % 6]);
                out.push([0.1, 0.5, 0.9].map(|t| p.lerp(q, t)).into_iter().filter(|p| self.under(*p) > 15.0).map(|p| self.at(p, 0.17)).collect());
            }
        }
        out.retain(|l: &Vec<DVec3>| l.len() > 1);
        out
    }

    fn at(&self, p: DVec2, up: f64) -> DVec3 {
        p.extend(self.plain.z(p) + up)
    }

    /// 上を通る道からの距離
    fn under(&self, p: DVec2) -> f64 {
        self.lines.iter().flatten().map(|q| q.truncate().distance_squared(p)).fold(f64::MAX, f64::min).sqrt()
    }

    /// 2本の輪郭 a と b の間の帯。地面に沿うように、辺を分ける。edges は作る辺。
    fn band(&self, out: &mut Soup, a: &[DVec2], b: &[DVec2], up: f64, edges: impl Fn(usize) -> bool) {
        for k in (0..a.len()).filter(|k| edges(*k)) {
            let j = (k + 1) % a.len();
            let n = (a[k].distance(a[j]) / 14.0).ceil().max(1.0) as usize;
            let p = |r: &[DVec2], i: usize| self.at(r[k].lerp(r[j], i as f64 / n as f64), up);
            for i in 0..n {
                out.face(&[vec![p(a, i), p(a, i + 1), p(b, i + 1)]], BASE);
                out.face(&[vec![p(a, i), p(b, i + 1), p(b, i)]], BASE);
            }
        }
    }

    /// 輪郭の中の全体。中心へ向かって、輪に分ける。
    fn fill(&self, out: &mut Soup, ring: &[DVec2], up: f64) {
        let c = ring.iter().sum::<DVec2>() / ring.len() as f64;
        let scale = |t: f64| ring.iter().map(|p| c.lerp(*p, t)).collect::<Vec<_>>();
        for w in [1.0, 0.75, 0.5, 0.25, 0.0].windows(2) {
            self.band(out, &scale(w[0]), &scale(w[1]), up, |_| true);
        }
    }

    /// 街区ごとに、道、歩道、敷地を張り、建物、木、車、街灯を置く
    pub fn build(&self, s: &mut Yard, night: &mut Night) {
        use Material::{Concrete as RC, Panel as PN};
        let (mut road, mut walk, mut lawn, mut water, mut line, mut skirt, mut top, mut lamp) = <(Soup, Soup, Soup, Soup, Soup, Soup, Soup, Soup)>::default();
        let mut walls: Vec<Soup> = LOOKS.iter().map(|_| Soup::default()).collect();
        let mut trees: Vec<(DVec2, f64)> = vec![];
        let mut cars = vec![];
        let mut used = Spread::new();
        for b in &self.blocks {
            let (edge, curb, inner) = (&b.ring, inset(&b.ring, ROAD), inset(&b.ring, WALK));
            let alone = |k: usize| !b.shared[k];
            self.band(&mut road, edge, &curb, 0.05, |_| true);
            self.band(&mut walk, &curb, &inner, 0.17, |_| true);
            // 街の外に面した辺では、道の反対側の半分と、地面までの縁も作る
            let out = inset(&b.ring, -ROAD - 1.0);
            self.band(&mut road, &out, edge, 0.05, alone);
            for k in (0..6).filter(|k| alone(*k)) {
                let j = (k + 1) % 6;
                let n = 8;
                for i in 0..n {
                    let (p, q) = (out[k].lerp(out[j], i as f64 / n as f64), out[k].lerp(out[j], (i + 1) as f64 / n as f64));
                    skirt.face(&[vec![self.at(p, -4.0), self.at(q, -4.0), self.at(q, 0.05), self.at(p, 0.05)]], BASE);
                }
            }
            // 中央線と車。共有する辺は、番号の小さい方だけで作る。
            for k in 0..3 {
                let (p, q) = (edge[k], edge[(k + 1) % 6]);
                let (d, l) = ((q - p).normalize_or_zero(), p.distance(q));
                let mut x = 9.0;
                while x < l - 9.0 {
                    let (a, c) = (p + d * x, p + d * (x + 3.0));
                    let w = d.perp() * 0.07;
                    line.face(&[vec![self.at(a - w, 0.07), self.at(c - w, 0.07), self.at(c + w, 0.07), self.at(a + w, 0.07)]], BASE);
                    x += 8.0;
                }
                // 街灯：道の両側に交互に立てる
                for i in 0..(l / 27.0) as usize {
                    let side = if i % 2 == 0 { 1.0 } else { -1.0 };
                    let c = self.at(p + d * (14.0 + 27.0 * i as f64) + d.perp() * side * (ROAD + 0.5), 0.17);
                    lamp.column(c, 0.07, 6.6, BASE);
                    let arm = d.perp() * -side;
                    lamp.block(c, arm, DVec3::new(0.0, -0.04, 6.5), DVec3::new(1.9, 0.04, 6.6), BASE);
                    night.of(Glow::White).block(c, arm, DVec3::new(1.0, -0.17, 6.4), DVec3::new(1.9, 0.17, 6.5), BASE);
                }
                let n = b.seed * 3 + k;
                for side in [-1.0, 1.0] {
                    if pick(n, if side > 0.0 { 731 } else { 732 }) < 0.55 {
                        let c = p + d * l * (0.2 + 0.6 * pick(n, if side > 0.0 { 733 } else { 734 })) - d.perp() * side * 2.2;
                        cars.push(Spot { of: Thing::Car, at: self.at(c, 0.05), angle: heading(d * side) });
                    }
                }
            }
            match b.of {
                Use::Homes | Use::Dense => {
                    self.fill(&mut walk, &inner, 0.17);
                    self.houses(b, &inner, &mut walls, &mut top, &mut trees);
                }
                Use::Green => {
                    self.fill(&mut lawn, &inner, 0.17);
                    for i in 0..46 {
                        let p = self.inside(b, i, 5.0);
                        if self.under(p) > 14.0 && used.clear(p, 6.0) {
                            used.add(p);
                            trees.push((p, pick(b.seed * 64 + i, 741)));
                        }
                    }
                }
                Use::Pond => self.pond(b, &inner, &mut lawn, &mut walk, &mut water, &mut trees),
            }
        }
        let mut put = |t: Type, m: &Soup| {
            let id = s.ty(t);
            m.tiles(260.0).iter().for_each(|t| _ = s.lump(id, t, 0.0));
        };
        put(plain("平地の道", Role::Site, RC, 33, [104, 107, 110], METAL), &road);
        put(plain("平地の舗装", Role::Site, RC, 14, [186, 188, 184], METAL), &walk);
        put(plain("公園の芝生", Role::Site, RC, 11, [92, 118, 58], METAL), &lawn);
        put(plain("池の水面", Role::Site, RC, 35, [44, 104, 122], METAL), &water);
        put(plain("平地の道の縁", Role::Site, RC, 2, [150, 150, 144], METAL), &skirt);
        put(plain("道路 白線", Role::Site, PN, 1, [222, 222, 218], METAL), &line);
        put(plain("屋上", Role::Roof, RC, 14, [150, 150, 146], METAL), &top);
        put(plain("平地の街灯", Role::Object, Material::Steel, 1, [176, 180, 182], METAL), &lamp);
        for (k, m) in LOOKS.iter().zip(&walls) {
            put(coat(k), m);
        }
        let wood = [("山の木 高さ10m", Part::Tree, 7500.0, 10_000.0), ("公園の木 高さ8m", Part::Tree, 6500.0, 8000.0), ("庭の木 高さ5m", Part::Tree, 4000.0, 5000.0)].map(|(n, p, w, h)| s.ty(part(n, p, [w, w, h], None)));
        for (i, (p, k)) in trees.iter().enumerate() {
            s.b.object(wood[(k * 3.0) as usize], (self.at(*p, 0.1) * 1000.0).round(), snap(pick(i, 742) * 360.0, 45.0));
        }
        s.things(&cars);
        night.cars(&cars);
    }

    /// 街区の中の、番号 i ごとに決まる点。縁から less 以上離れる。
    fn inside(&self, b: &Block, i: usize, less: f64) -> DVec2 {
        let ring = inset(&b.ring, WALK + less);
        let c = ring.iter().sum::<DVec2>() / 6.0;
        let n = b.seed * 64 + i;
        let k = (pick(n, 751) * 6.0) as usize;
        let (u, v) = (pick(n, 752), pick(n, 753).sqrt());
        c.lerp(ring[k].lerp(ring[(k + 1) % 6], u), v)
    }

    /// 1つの辺に沿った格子に、白い箱の建物を並べる
    fn houses(&self, b: &Block, inner: &[DVec2], walls: &mut [Soup], top: &mut Soup, trees: &mut Vec<(DVec2, f64)>) {
        let turn = b.seed % 6;
        let d = (inner[(turn + 1) % 6] - inner[turn]).normalize_or_zero();
        let c = inner.iter().sum::<DVec2>() / 6.0;
        let step = if b.of == Use::Dense { dvec2(23.0, 21.0) } else { dvec2(17.0, 16.0) };
        let fits = |p: DVec2, less: f64| (0..6).all(|k| { let (a, e) = (inner[k], inner[(k + 1) % 6]); (e - a).normalize_or_zero().perp_dot(p - a) > less });
        for (i, j) in (-6..=6).flat_map(|i| (-6..=6).map(move |j| (i, j))) {
            let n = b.seed * 400 + (i + 7) as usize * 20 + (j + 7) as usize;
            // 3列ごとに、奥の建物へ入る道を空ける
            let mid = c + d * (i as f64 * step.x) + d.perp() * (j as f64 * step.y + (j as f64 / 2.0).floor() * 5.0);
            let h = dvec2(step.x * (0.27 + 0.15 * pick(n, 761)), step.y * (0.26 + 0.15 * pick(n, 762)));
            let ring: Vec<DVec2> = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y)| mid + d * h.x * x + d.perp() * h.y * y).to_vec();
            if !ring.iter().all(|p| fits(*p, 1.2)) || self.under(mid) < 20.0 {
                continue;
            }
            if pick(n, 763) < 0.12 {
                trees.push((mid, 0.4 + 0.59 * pick(n, 764)));
                continue;
            }
            let t = pick(n, 765);
            let tall = if b.of == Use::Dense { 9.0 + 28.0 * t * t + if pick(n, 766) < 0.08 { 18.0 } else { 0.0 } } else { 6.0 + 9.0 * t * t };
            let low = ring.iter().map(|p| self.plain.z(*p)).fold(f64::MAX, f64::min);
            let k = (pick(n, 767).powf(1.3) * LOOKS.len() as f64) as usize;
            let shell = shell::from_outline(&ring, &[], &LOOKS[k].style, (low, low + tall), None);
            walls[k].append(shell.wall);
            top.append(shell.top);
            // 屋上の階段室と水槽
            if tall > 9.0 {
                let r = (mid + d * h.x * 0.3).extend(low + tall);
                walls[k].block(r, d, DVec3::new(-2.0, -1.8, 0.0), DVec3::new(2.0, 1.8, 2.7), BASE);
            }
        }
    }

    /// 土手に囲まれた池。水面を水平にするため、土手は、地面のいちばん高い所に合わせて盛り上げる。
    fn pond(&self, b: &Block, inner: &[DVec2], lawn: &mut Soup, walk: &mut Soup, water: &mut Soup, trees: &mut Vec<(DVec2, f64)>) {
        let rings = [8.0, 18.0, 21.5, 27.0].map(|d| inset(&b.ring, d));
        let level = rings[3].iter().map(|p| self.plain.z(*p)).fold(f64::MIN, f64::max) + 0.3;
        self.band(lawn, inner, &rings[0], 0.17, |_| true);
        let flat = |out: &mut Soup, a: &[DVec2], za: &dyn Fn(DVec2) -> f64, b: &[DVec2], zb: f64| {
            for k in 0..6 {
                let j = (k + 1) % 6;
                const N: usize = 7;
                let p = |r: &[DVec2], i: usize| r[k].lerp(r[j], i as f64 / N as f64);
                for i in 0..N {
                    let (a0, a1, b0, b1) = (p(a, i), p(a, i + 1), p(b, i), p(b, i + 1));
                    let q = [a0.extend(za(a0)), a1.extend(za(a1)), b1.extend(zb), b0.extend(zb)];
                    out.face(&[vec![q[0], q[1], q[2]]], BASE);
                    out.face(&[vec![q[0], q[2], q[3]]], BASE);
                }
            }
        };
        flat(lawn, &rings[0], &|p| self.plain.z(p) + 0.17, &rings[1], level + 1.0);
        flat(walk, &rings[1], &|_| level + 1.0, &rings[2], level + 1.0);
        flat(lawn, &rings[2], &|_| level + 1.0, &rings[3], level - 0.6);
        water.face(&[rings[3].iter().map(|p| p.extend(level)).collect()], BASE);
        for k in 0..6 {
            for i in 0..5 {
                let p = rings[0][k].lerp(rings[0][(k + 1) % 6], (i as f64 + 0.5) / 5.0);
                if self.under(p) > 14.0 {
                    trees.push((p, 0.35 + 0.3 * pick(b.seed * 40 + k * 5 + i, 771)));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_share_their_corners_and_know_their_neighbours() {
        let plain = Plain::new(DVec2::splat(-600.0), DVec2::splat(600.0), |p| p.x * 0.02);
        let s = Suburb::new(plain, Suburb::blocks(DVec2::splat(-500.0), DVec2::splat(500.0), &[DVec2::ZERO], |p| p.x < 300.0));
        assert!(s.blocks.iter().any(|b| b.of == Use::Pond));
        assert!(s.blocks.len() > 15);
        for b in &s.blocks {
            assert!(crate::roof::area(&b.ring) > 0.0 && crate::roof::is_simple(&inset(&b.ring, WALK + 20.0)));
            for k in 0..6 {
                let (p, q) = (b.ring[k], b.ring[(k + 1) % 6]);
                let twin = s.blocks.iter().any(|o| (0..6).any(|j| o.ring[j].distance(q) < 1e-9 && o.ring[(j + 1) % 6].distance(p) < 1e-9));
                assert_eq!(twin, b.shared[k]);
            }
            let c = b.ring.iter().sum::<DVec2>() / 6.0;
            assert!(s.gap(c) == 0.0 && s.off_road(c, 20.0) && !s.off_road(b.ring[0], 0.0));
        }
        // 隣の街区のない側へ離れると、距離が増える
        assert!(s.gap(dvec2(400.0, 0.0)) > 40.0 && s.gap(dvec2(900.0, 0.0)) == f64::INFINITY);
    }

    #[test]
    fn the_plain_follows_a_slope_and_smooths_a_bump() {
        let slope = Plain::new(DVec2::ZERO, DVec2::splat(500.0), |p| 5.0 + p.x * 0.03 - p.y * 0.01);
        let p = dvec2(233.0, 171.0);
        assert!((slope.z(p) - (5.0 + 233.0 * 0.03 - 1.71)).abs() < 1e-9);
        let bump = Plain::new(DVec2::ZERO, DVec2::splat(500.0), |p| if p.distance(DVec2::splat(250.0)) < 30.0 { 10.0 } else { 0.0 });
        assert!(bump.z(DVec2::splat(250.0)) < 2.0);
    }
}
