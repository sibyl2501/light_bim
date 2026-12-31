//! 小さいビルの外壁、窓、店先、バルコニー、看板、屋上の設備。長さは m。
//!
//! 用途と階数は3D都市モデルの値を使い、窓の並び、店先、看板、明かりは、用途ごとの決まりと乱数で決める。
//! 隣の建物がすぐ近くにある壁には、窓を付けない。看板には、実在の店の名前や図柄を使わない。

use super::gml::Use;
use super::land::{Cells, Land, bounds, inside};
use super::landmark::slice;
use super::night::{Glow, floor_glow};
use super::shell::{self, Shell};
use super::site::{Body3, METAL, Plan, SLAB, Yard, part, plain, skin, snap};
use super::soup::{Soup, normal};
use super::street::pick;
use super::window::{Cover, Form, Inside, REVEAL, Stock, Tone, Unit};
use crate::doc::*;
use crate::geometry::{BASE, DARK, FRAME, FRAME_BRONZE, FRAME_SILVER, FRAME_WHITE, WHITE};
use crate::parts::Part;
use glam::{DVec2, DVec3, dvec2, dvec3};
use std::collections::BTreeMap;

/// 建物の使い方
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Office,
    /// 飲食店の入る雑居ビル
    Pub,
    Shop,
    Hotel,
    /// 共同住宅
    Flat,
    House,
    /// 学校、病院、役所
    Public,
    /// 倉庫、機械室など、窓の少ない建物
    Store,
}

impl Kind {
    /// 3D都市モデルの用途の番号（codelists/Building_usage）から決める。用途が不明なら、乱数で決める。
    pub fn of(p: &Plan, size: f64, seed: usize, night: bool) -> Kind {
        if p.name.contains("ホテル") {
            return Kind::Hotel;
        }
        let r = pick(seed, 601);
        match p.usage {
            // 飲食店街の小さな事務所ビルは、飲食店が入っていることが多い
            401 | 404 if night && size < 260.0 && r < 0.6 => Kind::Pub,
            401 | 404 => Kind::Office,
            402 if size < 420.0 && r < if night { 0.9 } else { 0.55 } => Kind::Pub,
            402 => Kind::Shop,
            403 => Kind::Hotel,
            411 | 413 if p.storeys < 4 => Kind::House,
            411..=415 => Kind::Flat,
            421 | 422 => Kind::Public,
            431 | 441 | 452 | 454 => Kind::Store,
            _ if r < if night { 0.55 } else { 0.25 } => Kind::Pub,
            _ => Kind::Office,
        }
    }

    /// 1階と基準階の高さ
    fn heights(self) -> (f64, f64) {
        match self {
            Kind::Office => (4.2, 3.7),
            Kind::Pub => (3.8, 3.4),
            Kind::Shop => (4.4, 4.0),
            Kind::Hotel => (4.2, 3.1),
            Kind::Flat => (3.4, 3.0),
            Kind::House => (3.0, 2.9),
            Kind::Public => (4.0, 3.8),
            Kind::Store => (4.4, 4.0),
        }
    }

    fn inside(self) -> Inside {
        match self {
            Kind::Office | Kind::Public | Kind::Store => Inside::Office,
            Kind::Pub => Inside::Dining,
            Kind::Shop => Inside::Shop,
            Kind::Hotel | Kind::Flat | Kind::House => Inside::Room,
        }
    }
}

/// 2階から上の床の高さ。階数が分かれば合わせ、階の高さが不自然になるときは、用途ごとの標準の高さで割る。
pub fn levels(kind: Kind, storeys: u32, foot: f64, high: f64) -> Vec<f64> {
    let (ground, floor) = kind.heights();
    let tall = high - foot;
    let step = |n: f64| (tall - ground) / (n - 1.0).max(1.0);
    let known = storeys as f64;
    let n = if storeys >= 2 && (2.7..4.8).contains(&step(known)) { known } else { 1.0 + ((tall - ground) / floor).round().max(0.0) };
    if n < 2.0 || step(n) < 2.4 {
        return vec![];
    }
    (0..n as usize - 1).map(|k| foot + ground + k as f64 * step(n)).collect()
}

/// 看板と、光の色ごとに集めた面
#[derive(Default)]
pub struct Boards {
    lit: BTreeMap<[u8; 3], Soup>,
    /// 看板の枠、ひさし、笠木、縦樋などの金物
    metal: Soup,
    dark: Soup,
    slab: Soup,
}

/// 看板の地の色。光る面なので、昼の見た目より暗い値にする。
const BOARD: [[u8; 3]; 10] = [
    [104, 104, 101], [102, 96, 86], [92, 98, 106], [104, 26, 24], [20, 44, 84], [106, 82, 24], [22, 60, 42], [104, 50, 22], [74, 24, 48], [42, 44, 48],
];

/// 看板の地の色を選ぶ。半分ほどは白にする。
fn board(n: usize) -> [u8; 3] {
    let r = pick(n, 626);
    BOARD[if r < 0.54 { (r / 0.18) as usize } else { 3 + ((r - 0.54) / 0.46 * 7.0) as usize }.min(BOARD.len() - 1)]
}

/// 1棟の外壁を作るのに使う値
struct Lot<'a> {
    kind: Kind,
    seed: usize,
    foot: f64,
    floors: &'a [f64],
    outline: &'a [DVec2],
    me: usize,
    /// 別に躯体と内装があるか
    framed: bool,
    frame: u8,
    /// 窓の並べ方の番号
    way: usize,
}

/// 壁の1枚。x は左の端からの距離、z は高さ。
struct Wall {
    /// x が 0 の点
    o: DVec3,
    u: DVec3,
    n: DVec3,
    wide: f64,
    z: (f64, f64),
    /// 道路に面しているか
    front: bool,
}

impl Wall {
    fn at(&self, x: f64, z: f64, out: f64) -> DVec3 {
        (self.o + self.u * x + self.n * out).truncate().extend(z)
    }
    fn dir(&self) -> DVec2 {
        self.u.truncate()
    }
    /// 壁に付ける箱。out は壁の面からの範囲。
    fn block(&self, s: &mut Soup, x: (f64, f64), z: (f64, f64), out: (f64, f64), mat: u8) {
        // 手前の面を外へ向ける
        s.slab(self.at(x.0, z.0, out.0), self.u * (x.1 - x.0), DVec3::Z * (z.1 - z.0), self.n * (out.1 - out.0), mat);
    }
}

/// 小さいビルをまとめて作る
pub struct Maker<'a> {
    land: &'a Land,
    plans: &'a [Plan],
    near: Cells,
    /// 飲食店の多い街か
    night: bool,
    pub stock: &'a mut Stock,
    pub boards: Boards,
    pub count: usize,
}

/// 面積がこの値（m²）より狭い建物を、小さいビルとして扱う
pub const SIZE: f64 = 420.0;

impl<'a> Maker<'a> {
    pub fn new(land: &'a Land, plans: &'a [Plan], night: bool, stock: &'a mut Stock) -> Maker<'a> {
        let mut near = Cells::new(20.0);
        for (i, p) in plans.iter().enumerate() {
            let (lo, hi) = bounds(p.outline.iter().copied());
            near.add(lo, hi, i);
        }
        Maker { land, plans, near, night, stock, boards: Boards::default(), count: 0 }
    }

    /// 小さいビルとして作るか。外観を1棟ずつ決めた建物は、known で除く。
    pub fn takes(&self, p: &Plan, tall: f64, known: bool) -> bool {
        !known && crate::roof::area(&p.outline).abs() < SIZE && (3.0..60.0).contains(&tall) && !matches!(p.body, Body3::Brick(_))
    }

    pub fn kind(&self, p: &Plan, seed: usize) -> Kind {
        Kind::of(p, crate::roof::area(&p.outline).abs(), seed, self.night)
    }

    /// 壁の点 p から外へ、高さ z で隣の建物に当たるまでの距離。LOOK より遠ければ無限大。
    fn gap(&self, me: usize, p: DVec2, n: DVec2, z: f64) -> f64 {
        const LOOK: [f64; 6] = [0.25, 0.6, 1.0, 1.6, 2.4, 3.4];
        LOOK.into_iter().find(|d| {
            let q = p + n * *d;
            self.near.near(q, q).into_iter().any(|j| j != me && self.plans[j].span().1 > z && inside(q, &self.plans[j].outline))
        }).unwrap_or(f64::INFINITY)
    }

    /// 1棟の外壁と屋上。me は plans での番号。inner は、別に躯体と内装を作るか。
    pub fn build(&mut self, s: &mut Yard, me: usize, foot: f64, floors: &[f64], framed: bool, top: Id) {
        let p = &self.plans[me];
        let seed = me + self.plans.len() * 7;
        let kind = self.kind(p, seed);
        let frame = [FRAME_SILVER, FRAME_BRONZE, FRAME, FRAME_WHITE][(pick(seed, 602) * if matches!(kind, Kind::House | Kind::Flat) { 4.0 } else { 3.0 }) as usize];
        let lot = Lot { kind, seed, foot, floors, outline: &p.outline, me, framed, frame, way: (pick(seed, 603) * 3.0) as usize };
        self.count += 1;
        let mut out = Shell::default();
        // 1階だけ、色の濃い石や金属にする建物がある
        let base = (kind != Kind::House && pick(seed, 604) < 0.45).then(|| {
            const STONE: [([u8; 3], u8); 4] = [([84, 82, 80], 31), ([58, 58, 60], 31), ([132, 124, 114], 31), ([96, 78, 66], 8)];
            let (tint, finish) = STONE[(pick(seed, 605) * 4.0) as usize];
            skin(finish, tint, SLAB, shell::GRID)
        });
        let mut low = Soup::default();
        let mut walls: Vec<Vec<Vec<DVec3>>> = vec![];
        let mut flat: Vec<Vec<DVec3>> = vec![];
        match &p.body {
            Body3::Faces(list) => {
                for f in list {
                    let n = normal(&f.rings[0]).normalize_or_zero();
                    if f.side == super::gml::Side::Ground || n.z < -0.9 {
                        continue;
                    }
                    if n.z > 0.05 || f.side == super::gml::Side::Roof {
                        out.top.face(&f.rings, BASE);
                        if n.z > 0.99 && f.rings.len() == 1 {
                            flat.push(f.rings[0].clone());
                        }
                    } else {
                        walls.push(f.rings.clone());
                    }
                }
            }
            Body3::Raised(holes, z) => {
                let ccw = crate::roof::area(&p.outline) > 0.0;
                let mut ring = p.outline.clone();
                if !ccw {
                    ring.reverse();
                }
                walls.extend((0..ring.len()).map(|i| (ring[i], ring[(i + 1) % ring.len()])).map(|(a, b)| vec![vec![a.extend(z.0), b.extend(z.0), b.extend(z.1), a.extend(z.1)]]));
                let mut rings = vec![ring.iter().map(|q| q.extend(z.1)).collect::<Vec<_>>()];
                rings.extend(holes.iter().map(|h| h.iter().map(|q| q.extend(z.1)).collect()));
                out.top.face(&rings, BASE);
                if holes.is_empty() {
                    flat.push(rings.remove(0));
                }
            }
            Body3::Brick(_) => return,
        }
        // バルコニーは、道路に面した広い壁に付ける
        let porch = (kind == Kind::Flat).then(|| {
            let score = |r: &Vec<Vec<DVec3>>| {
                let w = self.wall(&lot, &r[0]);
                if self.gap(me, w.at(w.wide / 2.0, 0.0, 0.0).truncate(), w.n.truncate(), foot + 8.0) < 3.0 { 0.0 } else { w.wide * if w.front { 1.6 } else { 1.0 } }
            };
            (0..walls.len()).max_by(|a, b| score(&walls[*a]).total_cmp(&score(&walls[*b])))
        }).flatten();
        for (i, rings) in walls.iter().enumerate() {
            let w = self.wall(&lot, &rings[0]);
            // 1階の色が違うときは、2階の床の高さで切り分ける
            let cut = floors.first().map(|z| z - 0.25).filter(|z| base.is_some() && rings.len() == 1 && *z > w.z.0 + 1.0 && *z < w.z.1 - 1.0);
            match cut {
                Some(z) => {
                    self.clad(s, &lot, &w, &[slice(&rings[0], f64::MIN, z)], &mut low, false);
                    self.clad(s, &lot, &w, &[slice(&rings[0], z, f64::MAX)], &mut out.wall, porch == Some(i));
                }
                None => self.clad(s, &lot, &w, rings, &mut out.wall, porch == Some(i)),
            }
            self.trim(&lot, &w, &rings[0]);
        }
        if let Some(k) = base.filter(|_| !low.idx.is_empty()) {
            out.coats.push((k, low));
        }
        self.roof(s, &lot, &flat);
        self.sleeves(&lot, &walls);
        super::common::clad(s, self.land, p, &out, None, foot, top);
    }

    /// 壁の位置と向き
    fn wall(&self, lot: &Lot, r: &[DVec3]) -> Wall {
        let n = normal(r).truncate().normalize_or_zero().extend(0.0);
        let u = DVec3::Z.cross(n);
        let (lo, hi) = bounds(r.iter().map(|p| dvec2(p.dot(u), p.z)));
        let o = (n * r[0].dot(n) + u * lo.x).truncate().extend(0.0);
        let mut w = Wall { o, u, n, wide: hi.x - lo.x, z: (lo.y, hi.y), front: false };
        let road = |q: DVec2| matches!(self.land.roads.of(q), Some(Use::Walk | Use::Carriage | Use::Crossing));
        w.front = w.wide > 2.2 && lo.y < lot.foot + 1.5
            && [0.25, 0.5, 0.75].iter().filter(|t| [0.8, 2.0, 3.6].iter().any(|d| road(w.at(w.wide * **t, 0.0, *d).truncate()))).count() >= 2
            && self.gap(lot.me, w.at(w.wide / 2.0, 0.0, 0.0).truncate(), n.truncate(), lot.foot + 3.0) > 2.0;
        w
    }

    /// 壁に開口をあけ、窓を置く
    fn clad(&mut self, s: &mut Yard, lot: &Lot, w: &Wall, rings: &[Vec<DVec3>], out: &mut Soup, porch: bool) {
        if rings[0].len() < 3 {
            return;
        }
        let shape: Vec<DVec2> = rings[0].iter().map(|p| dvec2((*p - w.o).dot(w.u), p.z)).collect();
        let (lo, hi) = bounds(shape.iter().copied());
        let mut holes: Vec<(f64, f64, f64, f64)> = vec![];
        if rings.len() == 1 && w.wide > 1.5 && w.n != DVec3::ZERO {
            let tops = lot.floors.iter().copied().chain([w.z.1]);
            let feet = std::iter::once(lot.foot.max(w.z.0)).chain(lot.floors.iter().copied());
            for (k, (z0, z1)) in feet.zip(tops).enumerate() {
                let z1 = z1.min(w.z.1);
                // 切り分けた壁では、その範囲にある階だけを作る
                if z1 - z0 < 2.3 || (z0 + z1) / 2.0 < lo.y || (z0 + z1) / 2.0 > hi.y {
                    continue;
                }
                let list = self.openings(lot, w, k, (z0, z1), porch);
                for (x, z, u) in list {
                    let b = (x + u.wide as f64 / 10.0, z + u.high as f64 / 10.0);
                    let fits = [(x - 0.12, z), (b.0 + 0.12, z), (b.0 + 0.12, b.1 + 0.08), (x - 0.12, b.1 + 0.08)].iter().all(|q| {
                        let q = dvec2(q.0, q.1.clamp(lo.y + 0.01, hi.y - 0.01));
                        inside(q, &shape)
                    });
                    if fits && z >= lo.y - 0.01 && b.1 < hi.y - 0.02 {
                        holes.push((x, b.0, z.max(lo.y + 0.004), b.1));
                        self.stock.put(s, u, w.at(x, z, 0.0), w.dir());
                    }
                }
            }
        }
        let mut list = rings.to_vec();
        for (x0, x1, z0, z1) in &holes {
            list.push(vec![w.at(*x0, *z0, 0.0), w.at(*x0, *z1, 0.0), w.at(*x1, *z1, 0.0), w.at(*x1, *z0, 0.0)]);
            // 開口の内側の面
            let q = |x: f64, z: f64, d: f64| w.at(x, z, -d);
            let d = REVEAL + 0.02;
            out.face(&[vec![q(*x0, *z0, 0.0), q(*x1, *z0, 0.0), q(*x1, *z0, d), q(*x0, *z0, d)]], BASE);
            out.face(&[vec![q(*x0, *z1, d), q(*x1, *z1, d), q(*x1, *z1, 0.0), q(*x0, *z1, 0.0)]], BASE);
            out.face(&[vec![q(*x0, *z0, 0.0), q(*x0, *z0, d), q(*x0, *z1, d), q(*x0, *z1, 0.0)]], BASE);
            out.face(&[vec![q(*x1, *z0, d), q(*x1, *z0, 0.0), q(*x1, *z1, 0.0), q(*x1, *z1, d)]], BASE);
        }
        out.face(&list, BASE);
        if lot.framed {
            // 室内から見える、裏の面
            out.face(&list.iter().map(|r| r.iter().rev().map(|p| *p - w.n * 0.13).collect()).collect::<Vec<_>>(), BASE);
        }
    }

    /// 階 k（1階は 0）の床 z.0 から上の床 z.1 までに置く窓：左下の位置と、窓の指定
    fn openings(&mut self, lot: &Lot, w: &Wall, k: usize, z: (f64, f64), porch: bool) -> Vec<(f64, f64, Unit)> {
        let gap = [0.3, 0.7].iter().map(|t| self.gap(lot.me, w.at(w.wide * t, 0.0, 0.0).truncate(), w.n.truncate(), z.0 + 1.5)).fold(f64::INFINITY, f64::min);
        let tall = z.1 - z.0;
        let n = lot.seed * 131 + k * 17 + (w.o.x.abs() * 3.0 + w.o.y.abs() * 5.0) as usize;
        if gap < 0.7 {
            return vec![];
        }
        let mut out = vec![];
        // 端から e だけ空けて、幅 wide の開口を pitch ほどの間隔で並べる
        let row = |e: f64, pitch: f64, wide: f64, sill: f64, high: f64, out: &mut Vec<(f64, f64, usize, f64, f64)>| {
            let room = w.wide - e * 2.0;
            let (wide, high) = ((wide.min(room) * 10.0 + 0.01).floor() / 10.0, (high.min(tall - sill - 0.35) * 5.0 + 0.01).floor() / 5.0);
            if wide < 0.5 || high < 0.5 {
                return;
            }
            let m = (((room - wide) / pitch + 0.02).floor() as usize) + 1;
            let step = if m > 1 { ((room - wide) / (m - 1) as f64).min(pitch * 1.25) } else { 0.0 };
            let from = (w.wide - wide - step * (m - 1) as f64) / 2.0;
            out.extend((0..m).map(|i| (from + step * i as f64, z.0 + sill, i, wide, high)));
        };
        let mut spots: Vec<(f64, f64, usize, f64, f64)> = vec![];
        // 隣が近い壁は、階段や手洗いの小さな窓だけにする
        if gap < 1.7 || (!w.front && w.wide < 3.4) {
            if pick(n, 611) < 0.55 {
                row(0.8, 4.5, 0.6, 1.2, 0.9, &mut spots);
            }
            let lit = pick(n, 612) < 0.25;
            return spots.into_iter().take(3).map(|(x, z, _, wide, high)| (x, z, self.unit(lot, (Form::Vent, Inside::Stair), if lit { Tone::White } else { Tone::None }, Cover::Open, (wide, high), 0, 0))).collect();
        }
        if k == 0 && w.front && !matches!(lot.kind, Kind::House | Kind::Store) {
            return self.shopfront(lot, w, z, n);
        }
        let form = match lot.kind {
            Kind::Office | Kind::Public => match lot.way {
                // 横に連続する窓、1つずつの窓、床に近い所からの大きな窓
                0 => { row(0.55, 1.88, 1.8, 0.85, 1.75, &mut spots); Form::Fixed }
                1 => { row(0.7, 2.7, 1.7, 0.9, 1.6, &mut spots); Form::Slide }
                _ => { row(0.5, 1.66, 1.5, 0.35, tall - 0.95, &mut spots); Form::Fixed }
            },
            // 飲食店のビルは、窓の大きいものと、小さいものがある
            Kind::Pub => match lot.way {
                0 => { row(0.6, 1.9, 1.7, 0.4, tall - 1.05, &mut spots); Form::Fixed }
                1 => { row(0.9, 3.0, 1.6, 0.9, 1.3, &mut spots); Form::Slide }
                _ => { row(0.8, 2.2, 0.9, 0.8, 1.7, &mut spots); Form::Vent }
            },
            Kind::Shop => { row(0.7, 3.2, 2.7, 0.5, tall - 1.1, &mut spots); Form::Fixed }
            Kind::Hotel => { row(0.8, 2.7, 1.3, 0.75, 1.5, &mut spots); Form::Fixed }
            Kind::Flat if porch && k > 0 => { row(0.6, 3.0, 1.9, 0.05, 2.1, &mut spots); Form::Terrace }
            Kind::Flat => { row(1.0, 3.4, 1.2, 0.9, 1.2, &mut spots); Form::Slide }
            Kind::House => { row(0.9, 3.0, 1.6, if k == 0 { 0.6 } else { 0.8 }, 1.2, &mut spots); Form::Slide }
            Kind::Store => {
                if pick(n, 613) < 0.5 {
                    row(1.2, 5.0, 1.2, 1.9, 0.8, &mut spots);
                }
                Form::Slide
            }
        };
        if porch && k > 0 && !spots.is_empty() {
            self.porch(lot, w, z.0, &spots.iter().map(|q| q.0 + q.3 / 2.0).collect::<Vec<_>>());
        }
        // 明かり。事務所は階ごとに、住宅と客室は部屋ごとに、つけるかどうかを決める。
        let busy = match lot.kind {
            Kind::Office => [0.95, 0.95, 0.6, 0.35, 0.06][(pick(lot.seed * 61 + k, 614) * 5.0) as usize],
            Kind::Pub => if pick(lot.seed * 61 + k, 614) < 0.85 { 0.95 } else { 0.0 },
            Kind::Shop => if k < 3 { 0.95 } else { 0.5 },
            Kind::Hotel => 0.45,
            Kind::Flat | Kind::House => 0.5,
            Kind::Public => if pick(lot.seed * 61 + k, 614) < 0.4 { 0.9 } else { 0.08 },
            Kind::Store => 0.12,
        };
        let floor = self.tone(lot, k);
        for (x, z, i, wide, high) in spots {
            let m = n * 23 + i;
            let on = pick(m, 615) < busy;
            let tone = match lot.kind {
                _ if !on => Tone::None,
                // 部屋ごとに、少しずつ色が違う
                Kind::Flat | Kind::House | Kind::Hotel => [Tone::Soft, Tone::White, Tone::Soft, Tone::White, Tone::Warm][(pick(m, 616) * 5.0) as usize],
                _ => floor,
            };
            let r = pick(m, 617);
            let cover = match lot.kind {
                Kind::Flat | Kind::House | Kind::Hotel => if r < 0.6 { Cover::Shut } else if r < 0.82 { Cover::Half } else { Cover::Open },
                Kind::Pub => if r < 0.22 { Cover::Shut } else if r < 0.35 { Cover::Half } else { Cover::Open },
                Kind::Shop => Cover::Open,
                _ => if r < 0.12 { Cover::Shut } else if r < 0.42 { Cover::Half } else { Cover::Open },
            };
            let deep = self.depth(lot, w, (x, x + wide), 15);
            out.push((x, z, self.unit(lot, (form, lot.kind.inside()), tone, cover, (wide, high), deep, (pick(m, 618) * 6.0) as u8)));
        }
        out
    }

    /// 階の明かりの色。基本は青みのある白で、電球色の階は続けない（night.rs の決まり）。飲食店と店は、温かみのある白を混ぜる。
    fn tone(&self, lot: &Lot, k: usize) -> Tone {
        if floor_glow(lot.seed, k) == Glow::Warm {
            return Tone::Warm;
        }
        let soft = match lot.kind { Kind::Pub => 0.6, Kind::Shop => 0.45, _ => 0.08 };
        if pick(lot.seed * 61 + k, 619) < soft { Tone::Soft } else { Tone::White }
    }

    #[allow(clippy::too_many_arguments)]
    fn unit(&self, lot: &Lot, (form, inside): (Form, Inside), tone: Tone, cover: Cover, size: (f64, f64), deep: u8, look: u8) -> Unit {
        let ten = |v: f64| (v * 10.0).round().clamp(1.0, 250.0) as u8;
        let look = look % 6;
        // 別に内装がある建物では、窓の側に室内と明かりを作らない
        let (tone, deep, cover) = if lot.framed { (Tone::None, 0, if cover == Cover::Shut { Cover::Half } else { cover }) } else { (tone, deep.max(5), cover) };
        Unit { form, inside, tone, cover, wide: ten(size.0), high: ten(size.1), deep, frame: lot.frame, look }
    }

    /// 開口 x の奥に作れる室内の奥行き（100mm 単位）。建物の角では、隣の壁の室内と重ならないように浅くする。
    fn depth(&self, lot: &Lot, w: &Wall, x: (f64, f64), want: u8) -> u8 {
        let d = want as f64 / 10.0 + 0.2;
        let clear = x.0 > d && x.1 < w.wide - d && [x.0, x.1].iter().all(|x| [d, d * 2.0].iter().all(|k| inside(w.at(*x, 0.0, -k).truncate(), lot.outline)));
        if clear { want } else { 5 }
    }

    /// 道路に面した1階：店先、玄関、シャッターと、その上の看板とひさし
    fn shopfront(&mut self, lot: &Lot, w: &Wall, z: (f64, f64), n: usize) -> Vec<(f64, f64, Unit)> {
        let tall = z.1 - z.0;
        let high = (((tall - 0.95).clamp(2.1, 2.9)) * 10.0).floor() / 10.0;
        let room = w.wide - 0.7;
        let m = (room / 3.3).round().max(1.0) as usize;
        let pitch = room / m as f64;
        let wide = ((pitch - 0.3).max(0.8) * 5.0).floor() / 5.0;
        let ground = self.land.roads.z(w.at(w.wide / 2.0, 0.0, 1.5).truncate()).unwrap_or(z.0).clamp(z.0 - 0.1, z.0 + 0.6);
        let mut out = vec![];
        for i in 0..m {
            let x = 0.35 + pitch * i as f64 + (pitch - wide) / 2.0;
            let r = pick(n * 11 + i, 621);
            let entry = m > 1 && i == (pick(n, 622) * m as f64) as usize;
            let (inside, tone) = match lot.kind {
                _ if entry => (Inside::Stair, Tone::Soft),
                Kind::Pub => (Inside::Dining, [Tone::Soft, Tone::Warm, Tone::White][(pick(n * 11 + i, 623) * 3.0) as usize]),
                Kind::Shop => (Inside::Shop, if r < 0.5 { Tone::White } else { Tone::Soft }),
                Kind::Office | Kind::Public if r < 0.5 => (Inside::Shop, Tone::White),
                Kind::Hotel => (Inside::Stair, Tone::Soft),
                _ => (Inside::Office, Tone::White),
            };
            let shut = !entry && r > if lot.kind == Kind::Pub { 0.93 } else { 0.84 };
            let form = if shut { Form::Shutter } else { Form::Front };
            let mut u = self.unit(lot, (form, inside), if shut { Tone::None } else { tone }, Cover::Open, (wide, high), self.depth(lot, w, (x, x + wide), 20), (pick(n * 11 + i, 624) * 6.0) as u8);
            if shut {
                (u.look, u.inside, u.deep) = (0, Inside::Stair, 0);
            }
            out.push((x, ground + 0.02, u));
            // 店ごとの看板。店先の上に、横長に付ける。
            let sign = (ground + high + 0.12, z.1 - 0.12);
            if sign.1 - sign.0 > 0.35 && !entry && !matches!(lot.kind, Kind::Hotel | Kind::Public | Kind::Flat) && pick(n * 11 + i, 625) < 0.85 {
                let tint = board(n * 11 + i);
                let (top, mid) = (sign.1.min(sign.0 + 0.7), (x, x + wide));
                w.block(&mut self.boards.metal, (mid.0 - 0.04, mid.1 + 0.04), (sign.0 - 0.04, top + 0.04), (0.0, 0.11), BASE);
                let lit = self.boards.lit.entry(tint).or_default();
                w.block(lit, mid, (sign.0, top), (0.11, 0.13), BASE);
                let size = (top - sign.0) * 0.56;
                let count = (3.0 + 4.0 * pick(n * 11 + i, 627)).min((wide - 0.5) / size / 1.15).max(1.0) as usize;
                let from = (mid.0 + mid.1) / 2.0 - size * 1.15 * count as f64 / 2.0;
                for c in 0..count {
                    letter(&mut self.boards.dark, w, (from + size * 1.15 * c as f64, (sign.0 + top) / 2.0 - size / 2.0), size, 0.13, n * 97 + i * 13 + c, ink(tint));
                }
            }
        }
        // ひさしと、その下の細い照明。隣の壁より外へ出ないように、壁の幅に収める。
        if pick(n, 628) < 0.55 {
            let at = ground + high + 0.05;
            w.block(&mut self.boards.metal, (0.2, w.wide - 0.2), (at, at + 0.07), (0.0, 0.85), BASE);
            let lit = self.boards.lit.entry(if self.tone(lot, 0) == Tone::White { [200, 218, 240] } else { [240, 220, 190] }).or_default();
            w.block(lit, (0.3, w.wide - 0.3), (at - 0.03, at), (0.7, 0.76), BASE);
            lit.face(&[vec![w.at(0.3, at - 0.03, 0.7), w.at(w.wide - 0.3, at - 0.03, 0.7), w.at(w.wide - 0.3, at - 0.03, 0.76), w.at(0.3, at - 0.03, 0.76)]], BASE);
        }
        out
    }

    /// 共同住宅のバルコニー：床、手すり、隣との仕切り、室外機の置き場所
    fn porch(&mut self, lot: &Lot, w: &Wall, z: f64, rooms: &[f64]) {
        const DEEP: f64 = 1.25;
        let b = &mut self.boards;
        let x = (0.25, w.wide - 0.25);
        w.block(&mut b.slab, x, (z - 0.18, z), (0.0, DEEP), BASE);
        b.slab.face(&[vec![w.at(x.0, z - 0.18, 0.0), w.at(x.1, z - 0.18, 0.0), w.at(x.1, z - 0.18, DEEP), w.at(x.0, z - 0.18, DEEP)]], BASE);
        if lot.way == 0 {
            // 細い縦格子の手すり
            for h in [0.1, 1.08] {
                w.block(&mut b.metal, x, (z + h, z + h + 0.04), (DEEP - 0.05, DEEP), BASE);
            }
            for i in 0..((x.1 - x.0) / 0.14) as usize {
                let at = x.0 + i as f64 * 0.14;
                w.block(&mut b.metal, (at, at + 0.018), (z + 0.12, z + 1.1), (DEEP - 0.035, DEEP - 0.015), BASE);
            }
        } else {
            // 腰の高さまでの壁か、くもりガラスの板
            w.block(&mut b.slab, x, (z - 0.02, z + if lot.way == 1 { 1.05 } else { 0.25 }), (DEEP - 0.1, DEEP), if lot.way == 1 { BASE } else { WHITE });
            if lot.way == 2 {
                w.block(&mut b.metal, x, (z + 0.27, z + 1.02), (DEEP - 0.06, DEEP - 0.045), crate::geometry::FROST);
            }
            w.block(&mut b.metal, x, (z + 1.05, z + 1.1), (DEEP - 0.12, DEEP + 0.02), BASE);
        }
        // 両端と、1部屋か2部屋ごとの仕切り
        for x in rooms.windows(2).skip(1).step_by(2).map(|r| (r[0] + r[1]) / 2.0).chain([x.0 + 0.02, x.1 - 0.05]) {
            w.block(&mut b.slab, (x, x + 0.03), (z, z + 1.85), (0.0, DEEP - 0.12), WHITE);
        }
    }

    /// 笠木、階の境の目地、縦樋
    fn trim(&mut self, lot: &Lot, w: &Wall, ring: &[DVec3]) {
        if w.wide < 1.0 || w.n == DVec3::ZERO || w.z.1 - w.z.0 < 3.0 {
            return;
        }
        // 上の辺が水平に通っていない壁（斜めの屋根の下など）には付けない
        let level = |z: f64| (0..ring.len()).map(|i| (ring[i], ring[(i + 1) % ring.len()])).filter(|e| (e.0.z - z).abs() < 0.05 && (e.1.z - z).abs() < 0.05).map(|e| e.0.distance(e.1)).sum::<f64>();
        if level(w.z.1) < w.wide * 0.97 || level(w.z.0) < w.wide * 0.97 {
            return;
        }
        let b = &mut self.boards;
        w.block(&mut b.metal, (-0.04, w.wide + 0.04), (w.z.1 - 0.02, w.z.1 + 0.05), (-0.2, 0.05), BASE);
        if lot.way == 1 && w.front && matches!(lot.kind, Kind::Office | Kind::Hotel | Kind::Pub) {
            for z in lot.floors.iter().filter(|z| **z > w.z.0 + 1.0 && **z < w.z.1 - 1.5) {
                w.block(&mut b.metal, (0.0, w.wide), (z - 0.09, z - 0.03), (0.0, 0.05), BASE);
            }
        }
        if !w.front && w.wide > 4.0 && pick(lot.seed + w.wide as usize, 631) < 0.5 {
            w.block(&mut b.metal, (0.3, 0.38), (w.z.0, w.z.1), (0.02, 0.1), BASE);
        }
    }

    /// 平らな屋上の立ち上がりと設備
    fn roof(&mut self, s: &mut Yard, lot: &Lot, flat: &[Vec<DVec3>]) {
        let Some(r) = flat.iter().max_by(|a, b| normal(a).length().total_cmp(&normal(b).length())) else { return };
        let ring: Vec<DVec2> = r.iter().map(|p| p.truncate()).collect();
        let (z, size) = (r[0].z, crate::roof::area(&ring).abs());
        if size < 25.0 {
            return;
        }
        let a = shell::axis(&ring);
        let (u, v) = (DVec2::from_angle(a), DVec2::from_angle(a).perp());
        let (lo, hi) = bounds(ring.iter().map(|p| dvec2(p.dot(u), p.dot(v))));
        let mut used: Vec<(DVec2, f64)> = vec![];
        // 大きさ h の物が、縁から離れて収まる所を探す
        let mut find = |h: DVec2, from: usize| -> Option<DVec2> {
            for i in 0..30 {
                let q = lo + (hi - lo) * dvec2(pick(lot.seed * 41 + from + i, 641), pick(lot.seed * 41 + from + i, 642));
                let ok = [-1.0, 0.0, 1.0].iter().all(|x| [-1.0, 0.0, 1.0].iter().all(|y| {
                    let c = q + (h / 2.0 + 0.5) * dvec2(*x, *y);
                    inside(u * c.x + v * c.y, &ring)
                }));
                if ok && used.iter().all(|t| t.0.distance(q) > t.1 + h.length() / 2.0) {
                    used.push((q, h.length() / 2.0));
                    return Some(u * q.x + v * q.y);
                }
            }
            None
        };
        // 階段室とエレベーターの塔屋
        if lot.floors.len() >= 3 && size > 60.0 {
            let h = dvec2(3.4, 2.6);
            if let Some(q) = find(h, 0) {
                self.boards.slab.block(q.extend(z), u, (-h / 2.0).extend(0.0), (h / 2.0).extend(2.7), BASE);
                self.boards.metal.block(q.extend(z), u, dvec3(-0.45, -h.y / 2.0 - 0.02, 0.0), dvec3(0.45, -h.y / 2.0, 2.0), DARK);
            }
        }
        let mut place = |s: &mut Yard, p: Part, [w, d, h]: [f64; 3], from: usize| {
            if let Some(q) = find(dvec2(w, d) / 1000.0, from) {
                let id = s.ty(Type { role: Role::Object, ..part(&format!("屋上の{}", p.info().name), p, [w, d, h], None) });
                s.b.object(id, (q.extend(z) * 1000.0).round(), snap(a.to_degrees() + if pick(lot.seed + from, 643) < 0.5 { 0.0 } else { 90.0 }, 5.0));
            }
        };
        if lot.floors.len() >= 5 {
            place(s, Part::Tank, [2000.0, 1500.0, 2200.0], 40);
        }
        if lot.floors.len() >= 3 && size > 90.0 && pick(lot.seed, 644) < 0.6 {
            place(s, Part::Cubicle, [2500.0, 1500.0, 2300.0], 80);
        }
        let units = if lot.kind == Kind::House { 0 } else { (size / 28.0).clamp(1.0, 8.0) as usize };
        for i in 0..units {
            place(s, Part::Condenser, if i % 3 == 0 { [950.0, 760.0, 1650.0] } else { [900.0, 330.0, 1300.0] }, 120 + i * 40);
        }
    }

    /// 飲食店と店のビルの、壁から突き出す縦の看板。階ごとに1枚ずつ、違う色の板を重ねる。
    fn sleeves(&mut self, lot: &Lot, walls: &[Vec<Vec<DVec3>>]) {
        let share = match lot.kind { Kind::Pub => 0.9, Kind::Shop => 0.6, Kind::Office => 0.18, _ => 0.0 };
        if lot.floors.is_empty() || pick(lot.seed, 651) >= share {
            return;
        }
        let list: Vec<Wall> = walls.iter().map(|r| self.wall(lot, &r[0])).filter(|w| w.front && w.wide > 3.5).collect();
        let Some(w) = list.iter().max_by(|a, b| a.wide.total_cmp(&b.wide)) else { return };
        // 壁の端に、壁と直角に立てる
        let left = pick(lot.seed, 652) < 0.5;
        let x = if left { 0.3 } else { w.wide - 0.3 };
        let side = Wall { o: (w.o + w.u * x + w.n * 0.3).truncate().extend(0.0), u: w.n, n: w.u, wide: 0.85, z: w.z, front: false };
        let back = Wall { o: side.o + side.u * 0.85, u: -side.u, n: -side.n, wide: 0.85, z: w.z, front: false };
        let tops = lot.floors[1..].iter().copied().chain([w.z.1 - 0.3]);
        let mut span = (f64::MAX, f64::MIN);
        for (k, (z0, z1)) in lot.floors.iter().copied().zip(tops).enumerate() {
            let (z0, z1) = (z0 + 0.12, z1.min(w.z.1 - 0.3) + 0.06);
            if z1 - z0 < 1.2 || pick(lot.seed * 7 + k, 653) > 0.93 {
                continue;
            }
            span = (span.0.min(z0), span.1.max(z1));
            let tint = board(lot.seed * 7 + k);
            let lit = self.boards.lit.entry(tint).or_default();
            // 表と裏。u が左右で逆になるので、裏は別の向きの壁とみなして作る。
            for f in [&side, &back] {
                f.block(lit, (0.04, 0.81), (z0, z1), (0.0, 0.11), BASE);
            }
            let size = 0.46;
            let count = ((z1 - z0 - 0.2) / (size * 1.12)).min(2.0 + 4.0 * pick(lot.seed * 7 + k, 655)) as usize;
            let from = (z0 + z1) / 2.0 + size * 1.12 * count as f64 / 2.0;
            for c in 0..count {
                for f in [&side, &back] {
                    letter(&mut self.boards.dark, f, (0.425 - size / 2.0, from - size * 1.12 * (c as f64 + 1.0) + 0.03), size, 0.11, lot.seed * 131 + k * 17 + c, ink(tint));
                }
            }
        }
        if span.1 > span.0 {
            // 枠と、壁につなぐ腕
            for f in [&side, &back] {
                for x in [(0.0, 0.04), (0.81, 0.85)] {
                    f.block(&mut self.boards.metal, x, span, (0.0, 0.12), BASE);
                }
            }
            for t in [0.08, 0.5, 0.92] {
                let z = span.0 + (span.1 - span.0) * t;
                side.block(&mut self.boards.metal, (-0.3, 0.0), (z - 0.04, z + 0.04), (-0.04, 0.04), BASE);
            }
        }
    }

    /// 看板、金物、バルコニーを、まとめて部材にする
    pub fn finish(self, s: &mut Yard) {
        for (c, m) in &self.boards.lit {
            let id = s.ty(plain(&format!("看板と店先の照明 {:02x}{:02x}{:02x}", c[0], c[1], c[2]), Role::Object, Material::Panel, 41, *c, METAL));
            s.spread(id, m);
        }
        for (t, m) in [
            (plain("小さいビルの金物", Role::Trim, Material::Steel, 1, [126, 128, 130], METAL), &self.boards.metal),
            (plain("看板の文字", Role::Object, Material::Panel, 1, [28, 28, 30], METAL), &self.boards.dark),
            (plain("バルコニーと塔屋", Role::Floor, Material::Concrete, 14, [196, 194, 188], METAL), &self.boards.slab),
        ] {
            let id = s.ty(t);
            s.spread(id, m);
        }
        println!("小さいビル {}  窓の累計 {}（明かり {}）  窓の立体 {}", self.count, self.stock.count, self.stock.lit, self.stock.shapes());
    }
}

/// 看板の地の色に合う、文字の素材
fn ink(tint: [u8; 3]) -> u8 {
    if tint.iter().map(|c| *c as u32).sum::<u32>() > 300 { BASE } else { WHITE }
}

/// 文字に見える、横と縦の線の組み合わせ。実在の文字は使わない。at は左下。
fn letter(out: &mut Soup, w: &Wall, at: (f64, f64), size: f64, face: f64, n: usize, mat: u8) {
    let t = size * 0.13;
    let mut bar = |x: (f64, f64), z: (f64, f64)| {
        w.block(out, (at.0 + size * x.0, at.0 + size * x.0 + size * (x.1 - x.0)), (at.1 + size * z.0, at.1 + size * z.1), (face, face + 0.012), mat);
    };
    let k = t / size;
    for (i, z) in [0.04, 0.42, 0.82].into_iter().enumerate() {
        let r = pick(n * 5 + i, 661);
        if r < 0.85 {
            bar((0.05 + 0.2 * pick(n * 5 + i, 662), 0.95 - 0.2 * pick(n * 5 + i, 663)), (z, z + k));
        }
    }
    for i in 0..1 + (pick(n, 664) * 2.0) as usize {
        let x = [0.44, 0.14, 0.74][(i + (pick(n, 665) * 3.0) as usize) % 3];
        let (a, b) = if pick(n * 3 + i, 666) < 0.6 { (0.0, 0.96) } else { (0.0, 0.5) };
        bar((x, x + k), (a, b));
    }
}

#[cfg(test)]
mod tests {
    use super::super::land::Dem;
    use super::super::shell::GRID;
    use super::*;

    fn plan(lo: (f64, f64), hi: (f64, f64), tall: f64, usage: u16) -> Plan {
        Plan { name: String::new(), storeys: 5, usage, outline: crate::build::corners(dvec2(lo.0, lo.1), dvec2(hi.0, hi.1)).to_vec(), skin: skin(8, [200; 3], METAL, GRID), body: Body3::Raised(vec![], (0.0, tall)) }
    }

    fn lot<'a>(kind: Kind, floors: &'a [f64], outline: &'a [DVec2]) -> Lot<'a> {
        Lot { kind, seed: 3, foot: 0.0, floors, outline, me: 0, framed: false, frame: FRAME_SILVER, way: 1 }
    }

    /// 南を向いた壁（幅 12m）
    fn south(p: &Plan) -> Vec<DVec3> {
        let (a, b) = (p.outline[0], p.outline[1]);
        vec![a.extend(0.0), b.extend(0.0), b.extend(18.0), a.extend(18.0)]
    }

    #[test]
    fn storeys_follow_the_data_when_they_are_plausible() {
        assert_eq!(levels(Kind::Office, 5, 0.0, 19.0).len(), 4);
        // 60m の建物に2階という値は使わない
        assert!(levels(Kind::Office, 2, 0.0, 58.0).len() > 12);
        assert!(levels(Kind::House, 1, 0.0, 3.5).is_empty());
        let z = levels(Kind::Flat, 0, 10.0, 40.0);
        assert!(z.windows(2).all(|w| (2.7..3.4).contains(&(w[1] - w[0]))) && *z.last().unwrap() < 37.5);
    }

    #[test]
    fn walls_facing_a_close_neighbour_have_no_windows() {
        let land = Land::new(Dem::flat(0.0), vec![], DVec2::splat(-50.0), DVec2::splat(50.0));
        let floors = levels(Kind::Office, 5, 0.0, 18.0);
        for (gap, some) in [(0.4, false), (12.0, true)] {
            let plans = [plan((0.0, 0.0), (12.0, 12.0), 18.0, 401), plan((0.0, -10.0 - gap), (12.0, -gap), 18.0, 401)];
            let mut stock = Stock::default();
            let mut m = Maker::new(&land, &plans, false, &mut stock);
            let l = lot(Kind::Office, &floors, &plans[0].outline);
            let w = m.wall(&l, &south(&plans[0]));
            assert!((w.wide - 12.0).abs() < 1e-9 && w.n.y < -0.99 && !w.front);
            assert_eq!(!m.openings(&l, &w, 2, (floors[1], floors[2]), false).is_empty(), some);
        }
    }

    #[test]
    fn windows_stay_inside_the_wall_and_between_the_floors() {
        let land = Land::new(Dem::flat(0.0), vec![], DVec2::splat(-50.0), DVec2::splat(50.0));
        for kind in [Kind::Office, Kind::Pub, Kind::Shop, Kind::Hotel, Kind::Flat, Kind::House, Kind::Public, Kind::Store] {
            for way in 0..3 {
                let plans = [plan((0.0, 0.0), (12.0, 12.0), 18.0, 401)];
                let floors = levels(kind, 5, 0.0, 18.0);
                let mut stock = Stock::default();
                let mut m = Maker::new(&land, &plans, true, &mut stock);
                let l = Lot { way, ..lot(kind, &floors, &plans[0].outline) };
                let w = m.wall(&l, &south(&plans[0]));
                for (k, z) in floors.windows(2).enumerate() {
                    let list = m.openings(&l, &w, k + 1, (z[0], z[1]), way == 1);
                    for (i, (x, at, u)) in list.iter().enumerate() {
                        let end = x + u.wide as f64 / 10.0;
                        assert!(*x > 0.3 && end < 11.7 && *at >= z[0] && at + u.high as f64 / 10.0 < z[1] - 0.2, "{kind:?} {u:?}");
                        assert!(list.get(i + 1).is_none_or(|n| n.0 > end + 0.03), "{kind:?} の窓が重なる");
                    }
                }
            }
        }
    }

    #[test]
    fn corner_rooms_are_shallow() {
        let land = Land::new(Dem::flat(0.0), vec![], DVec2::splat(-50.0), DVec2::splat(50.0));
        let plans = [plan((0.0, 0.0), (12.0, 12.0), 18.0, 401)];
        let mut stock = Stock::default();
        let m = Maker::new(&land, &plans, false, &mut stock);
        let l = lot(Kind::Office, &[], &plans[0].outline);
        let w = m.wall(&l, &south(&plans[0]));
        assert_eq!((m.depth(&l, &w, (0.6, 2.4), 15), m.depth(&l, &w, (5.0, 6.8), 15)), (5, 15));
    }
}
