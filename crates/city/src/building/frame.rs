//! 建物の躯体：柱、大梁、床、コア（階段、エレベーターの昇降路）、吹き抜け。長さは mm。
//!
//! 外形と階数、吹き抜けのある階は資料による。柱の間隔、断面、コアと吹き抜けの位置は、建物の大きさから決めた推定で、
//! 実際の構造とは違う。

use crate::plan::Use;
use crate::site::{Yard, snap};
use light_bim::doc::*;
use light_bim::region::{self, Region, Ring};
use glam::{DVec2, DVec3, dvec2};

/// 高さ z.0 から z.1 まで続く、建物の一部分
pub struct Prism {
    pub ring: Ring,
    pub z: (f64, f64),
    /// 道路の上に架かる部分。下に柱を立てない。
    pub over: bool,
}

/// 吹き抜け。中心、大きさ（建物の向きに合わせる）、下端の階と、抜ける最後の階（1階は 0）。
#[derive(Clone, Copy)]
pub struct Void {
    pub at: DVec2,
    pub size: DVec2,
    pub floors: (usize, usize),
    /// 上がガラスの屋根になっている（中は plaza.rs で作る）
    pub sky: bool,
    /// 建物を通り抜ける広い開口。柱は、開口の下と上に分けて立てる。
    pub gate: bool,
}

/// 建物1棟の入力
pub struct Body {
    pub prisms: Vec<Prism>,
    /// 建物の向き（ラジアン）
    pub angle: f64,
    /// 1階の床の高さと、2階から上の床の高さ
    pub floors: Vec<f64>,
    pub voids: Vec<Void>,
    /// 照明のつく部屋を選ぶための番号
    pub seed: usize,
    /// 階ごとの用途。floors と同じ数。
    pub uses: Vec<Use>,
    /// 階の一部だけ用途が違う範囲
    pub zones: Vec<Zone>,
}

/// 階 floors.0 から floors.1 まで（1階は 0）の、at から距離 r までの範囲の用途
#[derive(Clone, Copy)]
pub struct Zone {
    pub floors: (usize, usize),
    pub at: DVec2,
    pub r: f64,
    pub of: Use,
}

impl Body {
    /// 階の用途。階の一部では、別の用途になる。
    pub fn use_at(&self, k: usize, p: DVec2) -> Use {
        self.zones.iter().find(|z| (z.floors.0..=z.floors.1).contains(&k) && z.at.distance(p) < z.r).map_or(self.uses[k], |z| z.of)
    }
    /// 階 k の床のうち、すぐ上が屋根で、人の立てる高さがない範囲。実際には下の階の屋上に当たるので、内装は作らない。
    pub fn low(&self, k: usize) -> Vec<Region> {
        let need = (self.floors[k] + 2600.0 + ROOF).min(self.prisms.iter().map(|p| p.z.1).fold(f64::MIN, f64::max));
        let ring = |tall: bool| self.prisms.iter().filter(|p| (p.z.1 >= need) == tall).map(|p| p.ring.clone()).collect::<Vec<_>>();
        region::minus(&region::union(&ring(false)), &region::union(&ring(true)))
    }
    /// 点 p の上の屋根の下に、天井を張れる高さ。屋根のスラブの下に、梁と設備のための 0.4m をあける。
    pub fn under(&self, p: DVec2) -> f64 {
        self.prisms.iter().filter(|q| region::inside(p, &q.ring)).map(|q| q.z.1).fold(f64::MIN, f64::max) - ROOF - SLAB - 400.0
    }
    /// 高さ z に天井を張ると、屋根に近すぎるか突き抜ける範囲
    pub fn pierced(&self, z: f64) -> Vec<Region> {
        let ring = |ok: bool| self.prisms.iter().filter(|p| (p.z.1 - ROOF - SLAB - 400.0 >= z) == ok).map(|p| p.ring.clone()).collect::<Vec<_>>();
        region::minus(&region::union(&ring(false)), &region::union(&ring(true)))
    }
    /// 階 k の高さ。いちばん上の階では、屋根まで。
    pub fn storey(&self, k: usize) -> f64 {
        let top = self.floors.get(k + 1).copied();
        top.unwrap_or_else(|| self.prisms.iter().map(|p| p.z.1).fold(f64::MIN, f64::max) - crate::shell::PARAPET.1 * 1000.0) - self.floors[k]
    }
}

/// 組み立てた躯体のうち、内装を決めるのに使うもの
pub struct Bones {
    /// 建物の向き
    pub a: DVec2,
    /// 階ごとの、外壁の内側の範囲
    pub inner: Vec<Vec<Region>>,
    /// 階ごとの、外壁までの範囲
    pub outer: Vec<Vec<Region>>,
    /// コアと、続く階の数、壁の上端の高さ
    pub cores: Vec<(Core, usize, f64)>,
    /// 柱の位置と、続く階の数
    pub posts: Vec<(DVec2, usize)>,
    /// 吹き抜けの範囲と、下端の階、抜ける最後の階
    pub voids: Vec<(Ring, (usize, usize))>,
    /// 柱の格子の、原点と間隔（建物の向きに合わせた座標）
    pub grid: Option<(DVec2, DVec2)>,
    /// エスカレーターの中心、上る向き、長さ、最後の階
    pub escalator: Option<(DVec2, DVec2, f64, usize)>,
}

/// 鉄骨の色。耐火被覆を吹き付けた後の灰色。
const COAT: [u8; 3] = [158, 156, 150];
/// 床の厚さ、外壁の内側から床の縁までの距離、床と屋根の間の最小の高さ
pub const SLAB: f64 = 180.0;
pub const EDGE: f64 = 330.0;
const HEAD: f64 = 2200.0;
/// 外形の上端から、屋根のスラブの上面まで（パラペットの高さと仕上げ）
const ROOF: f64 = crate::shell::PARAPET.1 * 1000.0 + 60.0;
/// 2階から上で、階として数える、床から外形の上端までの高さ。これより低いと、間仕切り壁が屋根を突き抜ける。
const ROOM: f64 = ROOF + SLAB + 2300.0;
/// 壁の厚さと、昇降路の1台分の幅、奥行き、エレベーターホールの幅の半分
pub const WALL: f64 = 250.0;
pub const SHAFT: f64 = 2600.0;
pub const DEEP: f64 = 2800.0;
pub const HALL: f64 = 1900.0;
/// 階段室の長さ、階の床と同じ高さの踊り場の奥行き、階段の1区間の長さ
pub const WELL: f64 = 6600.0;
pub const LAND: f64 = 1450.0;
const RUN: f64 = 3500.0;

/// 中心、長い方の向き、コアの大きさの種類
pub struct Core {
    pub at: DVec2,
    pub dir: DVec2,
    /// エレベーターの列の数。0 なら階段と昇降路が1つずつの、片側だけの小さなコア。
    pub lifts: usize,
}

impl Core {
    pub fn size(lifts: usize) -> DVec2 {
        if lifts == 0 { dvec2(WELL + SHAFT, DEEP) } else { dvec2(WELL + lifts as f64 * SHAFT, (HALL + DEEP) * 2.0) }
    }
    pub fn p(&self, x: f64, y: f64) -> DVec2 {
        self.at + self.dir * x + self.dir.perp() * y
    }
    pub fn rect(&self, lo: DVec2, hi: DVec2) -> Ring {
        [(lo.x, lo.y), (hi.x, lo.y), (hi.x, hi.y), (lo.x, hi.y)].map(|p| self.p(p.0, p.1).into()).to_vec()
    }
    /// 階段室と昇降路の列：ホールの側の y と、ホールから離れる向き、階段の始まる x と進む向き
    pub fn sides(&self) -> Vec<(f64, f64, f64, f64)> {
        let half = Core::size(self.lifts).x / 2.0;
        if self.lifts == 0 { vec![(-DEEP / 2.0, 1.0, -half, 1.0)] } else { vec![(HALL, 1.0, -half, 1.0), (-HALL, -1.0, half, -1.0)] }
    }
    pub fn count(&self) -> usize {
        self.lifts.max(1)
    }
    /// 階段と昇降路のために床にあける穴
    fn holes(&self) -> Vec<Ring> {
        let t = WALL / 2.0;
        self.sides().iter().flat_map(|&(y, s, x, d)| {
            let span = |a: f64, b: f64| {
                let (p, q) = (dvec2(x + d * a, y + s * t), dvec2(x + d * b, y + s * (DEEP - t)));
                self.rect(p.min(q), p.max(q))
            };
            [span(LAND + t, WELL - t), span(WELL + t, WELL + self.count() as f64 * SHAFT - t)]
        }).collect()
    }
}

/// 作った部材の数
#[derive(Default)]
pub struct Count {
    pub pads: usize,
    pub columns: usize,
    pub beams: usize,
    pub slabs: usize,
    pub walls: usize,
    pub stairs: usize,
}

impl std::ops::AddAssign for Count {
    fn add_assign(&mut self, n: Count) {
        self.pads += n.pads;
        self.columns += n.columns;
        self.beams += n.beams;
        self.slabs += n.slabs;
        self.walls += n.walls;
        self.stairs += n.stairs;
    }
}

impl std::fmt::Display for Count {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "躯体  基礎 {}  柱 {}  大梁 {}  床 {}  コアの壁 {}  階段 {}", self.pads, self.columns, self.beams, self.slabs, self.walls, self.stairs)
    }
}

/// 階ごとの床の範囲。積み重なった部分の境目が、床の高さと少しずれていても、床に穴ができないようにする。
pub fn plates(b: &Body) -> Vec<Vec<Region>> {
    // 屋根の面どうしの細いすき間は、1つの床の中の継ぎ目なので、ふさぐ
    let whole = |z: f64| region::grow(&region::grow(&region::union(&b.prisms.iter().filter(|p| p.z.0 <= z + HEAD && p.z.1 - z > if z > b.floors[0] { ROOM } else { HEAD }).map(|p| p.ring.clone()).collect::<Vec<_>>()), SEAM), -SEAM);
    let list: Vec<Vec<Region>> = b.floors.iter().map(|z| whole(*z)).collect();
    // 低層部の屋上にある塔屋などは、上に階がなく、その階の主な部分よりずっと小さい。階の床には数えない。
    list.iter().enumerate().map(|(k, r)| {
        let most = r.iter().map(Region::area).fold(0.0, f64::max);
        let above = list.get(k + 1).map_or(&[][..], |r| r);
        r.iter().filter(|r| k == 0 || r.area() > most * 0.35 || region::meet(std::slice::from_ref(*r), above).iter().map(Region::area).sum::<f64>() > r.area() * 0.5).cloned().collect()
    }).collect()
}

/// 継ぎ目とみなす、すき間の幅の半分
const SEAM: f64 = 300.0;

pub fn within(p: DVec2, r: &[Region]) -> bool {
    r.iter().any(|r| r.contains(p))
}

pub fn area(r: &[Region]) -> f64 {
    r.iter().map(Region::area).sum::<f64>() / 1e6
}

/// 建物の向きに合わせた座標での、板の範囲
pub fn extent(r: &[Region], a: DVec2) -> (DVec2, DVec2) {
    crate::land::bounds(r.iter().flat_map(|r| &r.outline).map(|p| DVec2::from(*p)).map(|p| dvec2(p.dot(a), p.dot(a.perp()))))
}

/// 大きさ size の長方形が r に収まる所を探し、中央に近い順（edge なら端に近い順）に最初の1つを返す。far は、ほかから離す距離。
fn place(r: &[Region], a: DVec2, size: DVec2, edge: bool, far: &[(DVec2, f64)], avoid: &[Ring]) -> Option<(DVec2, DVec2)> {
    let (lo, hi) = extent(r, a);
    let mid = (lo + hi) / 2.0;
    let step = ((hi - lo).max_element() / 48.0).max(700.0);
    let mut best: Option<(f64, DVec2, DVec2)> = None;
    for (dir, s) in [(a, size), (a.perp(), dvec2(size.y, size.x))] {
        let room = hi - lo - s;
        if room.min_element() < 0.0 {
            continue;
        }
        let n = (room / step).ceil();
        for i in 0..=n.x as usize {
            for j in 0..=n.y as usize {
                let c = lo + s / 2.0 + room * dvec2(i as f64 / n.x.max(1.0), j as f64 / n.y.max(1.0));
                let p = |x: f64, y: f64| a * (c.x + s.x * x / 2.0) + a.perp() * (c.y + s.y * y / 2.0);
                let score = c.distance(mid) * if edge { -1.0 } else { 1.0 };
                let o = p(0.0, 0.0);
                if best.is_some_and(|b| b.0 <= score) || far.iter().any(|f| f.0.distance(o) < f.1) {
                    continue;
                }
                let ring: Ring = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|q| p(q.0 * 1.1, q.1 * 1.1).into()).to_vec();
                if [-1.0, -0.5, 0.0, 0.5, 1.0].iter().all(|x| [-1.0, 0.0, 1.0].iter().all(|y| within(p(*x, *y), r))) && avoid.iter().all(|v| region::overlap(&ring, v) < 1.0) {
                    best = Some((score, o, dir));
                }
            }
        }
    }
    best.map(|b| (b.1, b.2))
}

/// コアの位置を決める。高層部を優先し、広い低層部には階段のコアを足す。
fn cores(b: &Body, inner: &[Vec<Region>], voids: &[Ring]) -> Vec<Core> {
    let a = DVec2::from_angle(b.angle);
    let mut out: Vec<Core> = vec![];
    // 上の階から順に見て、まだエレベーターのない塔には、広さに合うコアを置く。塔が2つあれば、それぞれに置く。
    let mut seen: Vec<f64> = vec![];
    for (k, list) in inner.iter().enumerate().rev() {
        for r in list {
            let size = r.area() / 1e6;
            let tries: &[usize] = if size > 1800.0 { &[9, 7, 5, 3] } else if size > 1000.0 { &[6, 4, 3] } else if size > 620.0 { &[3, 2] } else { &[] };
            // 低層部だけの広がりには、2つ目のコアを置かない
            if tries.is_empty() || !out.is_empty() && k < 7 || seen.iter().any(|s| (s - size).abs() < 5.0) || out.iter().any(|c| r.contains(c.at)) {
                continue;
            }
            seen.push(size);
            let mut avoid = voids.to_vec();
            avoid.extend(out.iter().map(|c| c.rect(Core::size(c.lifts) / -2.0 - 2000.0, Core::size(c.lifts) / 2.0 + 2000.0)));
            let one = std::slice::from_ref(r);
            out.extend(tries.iter().find_map(|n| place(one, a, Core::size(*n) + 1600.0, false, &[], &avoid).map(|(at, dir)| Core { at, dir, lifts: *n })));
        }
    }
    // 小さな建物には、端に小さなコアを置く
    if out.is_empty() {
        out.extend(inner.iter().rev().filter(|r| area(r) >= 90.0).find_map(|r| place(r, a, Core::size(0) + 400.0, true, &[], voids)).map(|(at, dir)| Core { at, dir, lifts: 0 }));
    }
    if let Some(low) = inner.first() {
        while out.len() < 6 && area(low) > 1500.0 {
            let far: Vec<_> = out.iter().map(|c| (c.at, 36_000.0)).collect();
            let Some((at, dir)) = place(low, a, Core::size(0) + 1200.0, false, &far, voids) else { break };
            out.push(Core { at, dir, lifts: 0 });
        }
    }
    out
}

/// 点 p に柱を立てたとき、下から何階目まで床が続くか。
/// 上の階が張り出している所では、3階分までなら、床のない所を通して地面まで下ろす。
fn rises(p: DVec2, inner: &[Vec<Region>], b: &Body) -> usize {
    let first = inner.iter().take(4).position(|r| within(p, r)).unwrap_or(0);
    if first > 0 && b.prisms.iter().any(|q| q.over && region::inside(p, &q.ring)) {
        return 0;
    }
    let count = inner[first..].iter().take_while(|r| within(p, r)).count();
    if count > 0 { first + count } else { 0 }
}

/// 柱の位置と、続く階の数、外周の柱を順につなぐ番号の組
fn columns(b: &Body, inner: &[Vec<Region>], pitch: f64, blocked: &[Ring]) -> (Vec<(DVec2, usize)>, Vec<(usize, usize)>, Option<(DVec2, DVec2)>) {
    let a = DVec2::from_angle(b.angle);
    let mut out: Vec<(DVec2, usize)> = vec![];
    let mut links: Vec<(usize, usize)> = vec![];
    let mut grid: Option<(DVec2, DVec2)> = None;
    let mut last = f64::MAX;
    for (k, r) in inner.iter().enumerate().rev() {
        // 上の階と範囲が同じなら、新しい柱は要らない
        let size = area(r);
        if size < 40.0 || (size - last).abs() < 25.0 {
            continue;
        }
        last = size;
        let safe = region::grow(r, -450.0);
        let (lo, hi) = extent(&safe, a);
        let (o, step) = *grid.get_or_insert_with(|| (lo, (hi - lo) / ((hi - lo) / pitch).round().max(DVec2::ONE)));
        let (i0, i1) = (((lo - o) / step - 0.01).ceil(), ((hi - o) / step + 0.01).floor());
        let add = |p: DVec2, gap: f64, out: &mut Vec<(DVec2, usize)>| -> Option<usize> {
            if let Some(i) = out.iter().position(|q| q.0.distance(p) < gap) {
                return Some(i);
            }
            let n = rises(p, inner, b);
            // 足元まで続かない柱（道路をまたぐ部分など）は立てない
            if n <= k || blocked.iter().any(|v| region::inside(p, v)) {
                return None;
            }
            out.push((p, n));
            Some(out.len() - 1)
        };
        for i in i0.x as i64..=i1.x as i64 {
            for j in i0.y as i64..=i1.y as i64 {
                let q = o + step * dvec2(i as f64, j as f64);
                let p = a * q.x + a.perp() * q.y;
                if safe.iter().any(|r| region::inside(p, &r.outline) && !r.holes.iter().any(|h| region::inside(p, h))) {
                    add(p, pitch * 0.45, &mut out);
                }
            }
        }
        // 向きの違う外周や曲がった外周には、縁に沿って柱を足す
        for r in &safe {
            let ring = region::points(&r.outline);
            let total: f64 = (0..ring.len()).map(|i| ring[i].distance(ring[(i + 1) % ring.len()])).sum();
            if total < pitch * 2.0 {
                continue;
            }
            let mut line = ring.clone();
            line.push(ring[0]);
            let first = out.len();
            let ids: Vec<Option<usize>> = crate::roads::steps(&line, total / (total / (pitch * 0.9)).round()).into_iter().map(|(p, _)| add(p, pitch * 0.5, &mut out)).collect();
            for i in 0..ids.len() {
                if let (Some(p), Some(q)) = (ids[i], ids[(i + 1) % ids.len()]) {
                    // 格子の柱どうしは、格子の梁でつなぐ
                    if p != q && (p >= first || q >= first) {
                        links.push((p.min(q), p.max(q)));
                    }
                }
            }
        }
    }
    links.sort_unstable();
    links.dedup();
    (out, links, grid)
}

/// 買い物客の使うエスカレーター。売場の続く階の、コアと吹き抜けを避けた中央に近い所へ、上りと下りを並べて置く。
fn escalator(b: &Body, inner: &[Vec<Region>], avoid: &[Ring]) -> Option<(DVec2, DVec2, f64, usize)> {
    let count = b.uses.iter().take_while(|u| matches!(u, Use::Shop | Use::Depart | Use::Store | Use::Food | Use::Station | Use::Arcade | Use::Lobby)).count();
    let last = (1..count).rev().find(|k| area(&inner[*k]) > 1300.0)?;
    let long = ((0..last).map(|k| b.storey(k)).fold(0.0, f64::max) * 1.8 + 2800.0).round();
    let r = region::meet(&inner[1], &inner[last]);
    let (at, dir) = place(&r, DVec2::from_angle(b.angle), dvec2(long + 2400.0, MOVING + 2400.0), false, &[], avoid)?;
    Some((at, dir, long, last))
}

/// エスカレーター2台分の幅
pub const MOVING: f64 = 3700.0;

/// 柱とコアの壁を継ぐ階の間隔と、継手の床からの高さ。鉄骨の柱は、運べる長さ（約3階分）ごとに、床の少し上で継ぐ。
const JOINT: usize = 3;
const SPLICE: f64 = 1000.0;

/// z.0 から z.1 までの部材を、継手の高さで分ける。端の近くでは継がない。
fn joints(floors: &[f64], z: (f64, f64)) -> Vec<(f64, f64)> {
    let mut out = vec![];
    let mut from = z.0;
    for at in floors.iter().skip(JOINT).step_by(JOINT).map(|f| f + SPLICE).filter(|at| *at > z.0 + 3000.0 && *at < z.1 - 3000.0) {
        out.push((from, at));
        from = at;
    }
    out.push((from, z.1));
    out
}

/// 高さの割合 t（足元が 0、最上階が 1）に合う断面。下の階ほど大きい。
fn stage<T: Copy>(list: &[T], t: f64) -> T {
    list[((t * list.len() as f64) as usize).min(list.len() - 1)]
}

/// 躯体の符号と、柱の並べ方。建物の高さと広さから、よく使われる断面を選ぶ。
struct Kinds {
    /// 柱と大梁の符号。下の階から順に、大きい断面から並べる。
    cols: Vec<Id>,
    beams: Vec<Id>,
    pad: Id,
    floor: Id,
    wall: Id,
    stair: Id,
    /// 柱の間隔と、いちばん大きい柱の幅（mm）
    pitch: f64,
    width: f64,
}

impl Kinds {
    /// tall は建物の高さ（mm）、whole は1階の面積（m²）。高さ 100m と 45m を境に、柱と大梁の断面を変える。
    fn new(s: &mut Yard, tall: f64, whole: f64) -> Kinds {
        // 符号
        let steel = |name: &str, role, section, grade: &str| Type { name: name.into(), role, material: Material::Steel, section, grade: grade.into(), finish: 14, tint: Some(COAT), ..Default::default() };
        let rc = |name: &str, role, section, grade: &str| Type { name: name.into(), role, material: Material::Concrete, section, grade: grade.into(), ..Default::default() };
        let tube = |b: f64, t: f64| Section::Tube { b, h: b, t };
        let h = |h: f64, b: f64, tw: f64, tf: f64| Section::H { h, b, tw, tf };
        // 柱と大梁の断面は、下の階から順に並べる。pitch は柱の間隔、width は柱の幅（いちばん大きいもの）。
        let steels = |list: &[(f64, f64)], grade: &str| list.iter().map(|(b, t)| Type { filled: true, ..steel(&format!("躯体 柱 CFT □-{b}×{t}"), Role::Column, tube(*b, *t), grade) }).collect::<Vec<_>>();
        let girders = |list: &[(f64, f64, f64, f64)]| list.iter().map(|(a, b, w, f)| steel(&format!("躯体 大梁 H-{a}×{b}"), Role::Girder, h(*a, *b, *w, *f), if *a > 600.0 { "SN490B" } else { "SN400B" })).collect::<Vec<_>>();
        let (cols, beams, pitch, width) = if tall > 100_000.0 {
            (steels(&[(1000.0, 40.0), (1000.0, 32.0), (900.0, 28.0), (800.0, 25.0)], "SBC385"), girders(&[(900.0, 350.0, 16.0, 28.0), (900.0, 300.0, 16.0, 25.0), (800.0, 300.0, 14.0, 26.0)]), 9600.0, 1000.0)
        } else if tall > 45_000.0 {
            (steels(&[(800.0, 28.0), (800.0, 22.0), (700.0, 22.0)], "BCP325"), girders(&[(800.0, 300.0, 14.0, 26.0), (700.0, 300.0, 13.0, 24.0)]), 9000.0, 800.0)
        } else if whole > 500.0 {
            (vec![Type { core: Some(h(500.0, 300.0, 16.0, 25.0)), ..rc("躯体 柱 SRC 850×850", Role::Column, Section::Rect { b: 850.0, h: 850.0 }, "Fc30") }], girders(&[(700.0, 300.0, 13.0, 24.0)]), 8400.0, 850.0)
        } else {
            ([(450.0, 19.0), (450.0, 16.0)].map(|(b, t)| steel(&format!("躯体 柱 □-{b}×{t}"), Role::Column, tube(b, t), "BCR295")).to_vec(), girders(&[(500.0, 200.0, 10.0, 16.0)]), 6800.0, 450.0)
        };
        let cols: Vec<Id> = cols.into_iter().map(|t| s.ty(t)).collect();
        let beams: Vec<Id> = beams.into_iter().map(|t| s.ty(t)).collect();
        let pad = s.ty(rc(&format!("躯体 基礎 フーチング {}角", width * 2.4), Role::Footing, Section::Rect { b: width * 2.4, h: width * 2.4 }, "Fc30"));
        let floor = s.ty(rc("躯体 床 合成スラブ 厚180", Role::Floor, Section::Plate { t: SLAB }, "Fc24"));
        let wall = s.ty(rc("躯体 コアの壁 RC 厚250", Role::Wall, Section::Plate { t: WALL }, "Fc36"));
        let stair = s.ty(steel("躯体 階段 鉄骨", Role::Stair, Section::Plate { t: 150.0 }, "SS400"));
        Kinds { cols, beams, pad, floor, wall, stair, pitch, width }
    }
}

/// 屋根のスラブの上面の高さ（mm）。防水や仕上げの厚さ ROOF だけ、外形の上端より低い。
fn slab_top(p: &Prism) -> f64 {
    p.z.1 - ROOF
}

/// 水平なスラブを加える。4m² 以下の切れ端は除く。
fn plate(s: &mut Yard, floor: Id, list: &[Region], z: f64, n: &mut Count) {
    for r in list.iter().filter(|r| r.area() > 4e6) {
        let at = s.b.point(DVec3::new(0.0, 0.0, z));
        s.b.add(floor, light_bim::doc::Body::Slab { at, outline: r.outline.clone(), holes: r.holes.clone(), slope: [0.0; 2] });
        n.slabs += 1;
    }
}

/// 位置 p で k 階まで続く柱やコアの、上端の高さ（mm）。上の階がない所では、屋根の下まで伸ばす。
fn top_at(b: &Body, p: DVec2, k: usize) -> f64 {
    let up = b.prisms.iter().filter(|q| region::inside(p, &q.ring)).map(slab_top).fold(f64::MIN, f64::max);
    if up > b.floors[k - 1] + HEAD && b.floors.get(k).is_none_or(|f| up < *f + HEAD) { up - SLAB } else {
        let z = b.floors[k.min(b.floors.len() - 1)] - SLAB;
        // 上の階の床がない所では、屋根より上へ出さない
        if up > b.floors[k - 1] { z.min(up) } else { z }
    }
}

/// 躯体の部材を加え、部材の数と、内装を決めるのに使う位置を返す
pub fn build(s: &mut Yard, b: &Body) -> (Count, Option<Bones>) {
    let mut n = Count::default();
    let outer = plates(b);
    let whole = area(outer.first().map_or(&[][..], |r| r));
    if outer.is_empty() || whole < 40.0 {
        return (n, None);
    }
    let inner: Vec<Vec<Region>> = outer.iter().map(|r| region::grow(r, -EDGE)).collect();
    let a = DVec2::from_angle(b.angle);
    let box_ = |v: &Void, d: f64| -> Ring {
        let h = v.size / 2.0 + d;
        [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|q| (v.at + a * h.x * q.0 + a.perp() * h.y * q.1).into()).to_vec()
    };
    let mut holes = b.voids.clone();
    let cores = cores(b, &inner, &holes.iter().map(|v| box_(v, 0.0)).collect::<Vec<_>>());
    let mut avoid: Vec<Ring> = holes.iter().map(|v| box_(v, 1000.0)).collect();
    avoid.extend(cores.iter().map(|c| c.rect(Core::size(c.lifts) / -2.0 - 1500.0, Core::size(c.lifts) / 2.0 + 1500.0)));
    let moving = escalator(b, &inner, &avoid);
    if let Some((at, dir, long, last)) = moving {
        let size = if dir.dot(a).abs() > 0.7 { dvec2(long, MOVING) } else { dvec2(MOVING, long) };
        holes.push(Void { at, size, floors: (0, last), sky: false, gate: false });
    }
    let voids: Vec<Ring> = holes.iter().map(|v| box_(v, 0.0)).collect();
    let base = b.floors[0];
    let tall = b.prisms.iter().map(|p| p.z.1).fold(f64::MIN, f64::max) - base;

    let of = Kinds::new(s, tall, whole);

    // 床と屋根のスラブ
    let shut: Vec<Ring> = cores.iter().map(|c| c.rect(Core::size(c.lifts) / -2.0 - 700.0, Core::size(c.lifts) / 2.0 + 700.0)).collect();
    let height: Vec<usize> = cores.iter().map(|c| {
        let d = Core::size(c.lifts) / 2.0;
        [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].iter().map(|q| rises(c.p(d.x * q.0, d.y * q.1), &inner, b)).min().unwrap_or(0)
    }).collect();
    for (k, z) in b.floors.iter().enumerate() {
        let mut cut: Vec<Ring> = vec![];
        if k > 0 {
            cut.extend(cores.iter().zip(&height).filter(|(_, h)| k < **h).flat_map(|(c, _)| c.holes()));
            cut.extend(holes.iter().zip(&voids).filter(|(v, _)| k > v.floors.0 && k <= v.floors.1).map(|(_, r)| r.clone()));
        }
        plate(s, of.floor, &region::minus(&inner[k], &region::union(&cut)), *z, &mut n);
    }
    roofs(s, b, of.floor, &inner, &holes, &voids, &mut n);

    // 柱
    let mut blocked = shut.clone();
    blocked.extend(holes.iter().filter(|v| !v.gate).map(|v| box_(v, -300.0)));
    let (posts, links, grid) = columns(b, &inner, of.pitch, &blocked);
    let turn = snap(b.angle.to_degrees(), 0.01);
    stand(s, b, &of, &posts, &holes, &voids, (tall, turn), &mut n);

    // 大梁：格子の隣の柱どうしと、外周の柱どうし。コアに当たる所は、コアの壁で止める。
    span_beams(s, b, &of, (&posts, links), &inner, (&holes, &voids, &cores), tall, &mut n);

    // コア
    for (c, k) in cores.iter().zip(&height).filter(|c| *c.1 > 1) {
        core(s, c, &b.floors[..*k], top_at(b, c.at, *k), (of.wall, of.floor, of.stair), &mut n);
    }
    let list = cores.into_iter().zip(height).filter(|c| c.1 > 1).map(|(c, k)| { let top = top_at(b, c.at, k); (c, k, top) }).collect();
    let voids = voids.into_iter().zip(&holes).map(|(r, v)| (r, v.floors)).collect();
    (n, Some(Bones { a, inner, outer, cores: list, posts, voids, grid, escalator: moving }))
}

/// 屋根のスラブ。元のデータでは三角形などに分かれているので、ほぼ同じ高さの面を1枚にまとめる。
/// holes は上下の階を貫く開口、voids はその輪郭（mm）。屋根まで抜ける開口（`sky`）の所は張らない。
fn roofs(s: &mut Yard, b: &Body, floor: Id, inner: &[Vec<Region>], holes: &[Void], voids: &[Ring], n: &mut Count) {
    let base = b.floors[0];
    // 屋根：元のデータでは三角形などに分かれているので、ほぼ同じ高さの面を1枚にまとめる
    let mut roofs: std::collections::BTreeMap<i64, Vec<&Prism>> = Default::default();
    for p in &b.prisms {
        roofs.entry((p.z.1 / 600.0).round() as i64).or_default().push(p);
    }
    for (key, list) in &roofs {
        let z = list.iter().map(|p| slab_top(p)).fold(f64::MAX, f64::min);
        let mut above: Vec<Ring> = b.prisms.iter().filter(|q| (q.z.1 / 600.0).round() as i64 > *key && q.z.0 <= z + 1900.0).map(|q| q.ring.clone()).collect();
        // すぐ近くの高さに階の床がある所では、屋根のスラブを省く
        above.extend(b.floors.iter().zip(inner).filter(|(f, _)| (**f - z).abs() < 1500.0).flat_map(|(_, r)| r.iter().map(|r| r.outline.clone())));
        above.extend(holes.iter().zip(voids).filter(|(v, _)| v.sky).map(|(_, r)| r.clone()));
        let whole = region::grow(&region::union(&list.iter().map(|p| p.ring.clone()).collect::<Vec<_>>()), SEAM);
        let open = region::minus(&region::grow(&whole, -SEAM - EDGE), &region::union(&above));
        if z > base + HEAD {
            plate(s, floor, &open.into_iter().filter(|r| r.area() > 12e6).collect::<Vec<_>>(), z, n);
        }
    }
}

/// 基礎と柱。柱は、数階ごとに継ぎ、上の階ほど細い断面（`Kinds::cols`）に変える。turn は建物の向き（度）。
#[allow(clippy::too_many_arguments)]
fn stand(s: &mut Yard, b: &Body, of: &Kinds, posts: &[(DVec2, usize)], holes: &[Void], voids: &[Ring], (tall, turn): (f64, f64), n: &mut Count) {
    let (base, width) = (b.floors[0], of.width);
    for (p, k) in posts {
        let mut runs = vec![(base - 600.0, top_at(b, *p, *k))];
        for (v, _) in holes.iter().zip(voids).filter(|(v, r)| v.gate && region::inside(*p, r)) {
            // 開口の中には立てず、その下の床までと、上の床の梁の下からにする
            let (low, high) = (b.floors[v.floors.0] - SLAB, b.floors.get(v.floors.1 + 1).map_or(f64::MAX, |z| z - SLAB - 900.0));
            runs = runs.iter().flat_map(|(a, z)| [(*a, z.min(low)), (a.max(high), *z)]).filter(|(a, z)| z - a > 500.0).collect();
        }
        let post = |s: &mut Yard, ty: Id, z0: f64, z1: f64| {
            let (lo, hi) = (s.b.point(p.extend(z0)), s.b.point(p.extend(z1)));
            s.b.add(ty, light_bim::doc::Body::Member { a: lo, b: hi, roll: turn, align: Align::Center, bulge: 0.0, arch: 0.0 });
        };
        // 基礎は、柱の下端から下へ、柱の幅の1.5倍の厚さにする
        post(s, of.pad, base - 600.0 - width * 1.5, base - 600.0);
        n.pads += 1;
        for (z0, z1) in runs.into_iter().flat_map(|r| joints(&b.floors, r)) {
            post(s, stage(&of.cols, ((z0 + z1) / 2.0 - base) / tall), z0, z1);
            n.columns += 1;
        }
    }
}

/// 大梁。格子の隣の柱どうしと、外周の柱どうし（links）を、階ごとに結ぶ。
/// 柱の面、コアの壁、開口の縁で止めるので、梁が部屋の中へ突き出したり、吹き抜けを横切ったりしない。
#[allow(clippy::too_many_arguments)]
fn span_beams(s: &mut Yard, b: &Body, of: &Kinds, (posts, links): (&[(DVec2, usize)], Vec<(usize, usize)>), inner: &[Vec<Region>], (holes, voids, cores): (&[Void], &[Ring], &[Core]), tall: f64, n: &mut Count) {
    let (a, base, width, pitch) = (DVec2::from_angle(b.angle), b.floors[0], of.width, of.pitch);
    let mut pairs = links;
    for (i, p) in posts.iter().enumerate() {
        for d in [a, a.perp()] {
            let next = posts.iter().enumerate().filter_map(|(j, q)| {
                let v = q.0 - p.0;
                (j != i && v.dot(d) > 1500.0 && v.dot(d) < pitch * 2.6 && v.perp_dot(d).abs() < 400.0).then(|| (v.dot(d), j))
            }).min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, j)) = next {
                pairs.push((i.min(j), i.max(j)));
            }
        }
    }
    pairs.sort_unstable();
    pairs.dedup();
    let solid: Vec<Region> = region::union(&cores.iter().map(|c| c.rect(Core::size(c.lifts) / -2.0, Core::size(c.lifts) / 2.0)).collect::<Vec<_>>());
    for (i, j) in pairs {
        let (p, q) = (posts[i], posts[j]);
        let d = (q.0 - p.0).normalize_or_zero();
        let whole = p.0.distance(q.0);
        // 柱の面から面まで
        let mut runs = vec![(width / 2.0, whole - width / 2.0)];
        // 大梁の線の上を 250mm おきに調べ、コアに当たる区間を見つける
        const STEP: f64 = 250.0;
        let hit: Vec<f64> = (0..(whole / STEP) as usize).map(|k| k as f64 * STEP).filter(|t| within(p.0 + d * *t, &solid)).collect();
        if let (Some(a), Some(b)) = (hit.first(), hit.last()) {
            runs = vec![(width / 2.0, *a), (*b, whole - width / 2.0)];
        }
        for (t0, t1) in runs.into_iter().filter(|r| r.1 - r.0 > 1200.0) {
            let (from, to) = (p.0 + d * t0, p.0 + d * t1);
            for k in 1..p.1.min(q.1) {
                // 通り抜ける開口に入る分は、開口の縁で止める
                let (mut from, mut to) = (from, to);
                for (_, r) in holes.iter().zip(voids).filter(|(v, _)| v.gate && k > v.floors.0 && k <= v.floors.1) {
                    let out: Vec<f64> = (0..=60).map(|m| m as f64 / 60.0).filter(|t| !region::inside(from.lerp(to, *t), r)).collect();
                    (from, to) = match (out.first(), out.last()) {
                        (Some(a), Some(b)) => (from.lerp(to, *a), from.lerp(to, *b)),
                        _ => (from, from),
                    };
                }
                if from.distance(to) < 1200.0 {
                    continue;
                }
                let clear = (0..=6).all(|m| within(from.lerp(to, 0.03 + 0.94 * m as f64 / 6.0), &inner[k]))
                    && !holes.iter().zip(voids).any(|(v, r)| k > v.floors.0 && k <= v.floors.1 && region::inside((from + to) / 2.0, r));
                if clear {
                    let z = b.floors[k] - SLAB;
                    let (lo, hi) = (s.b.point(from.extend(z)), s.b.point(to.extend(z)));
                    s.b.add(stage(&of.beams, (b.floors[k] - base) / tall), light_bim::doc::Body::Member { a: lo, b: hi, roll: 0.0, align: Align::Top, bulge: 0.0, arch: 0.0 });
                    n.beams += 1;
                }
            }
        }
    }
}

/// コアの壁と階段。top は壁の上端の高さ。
fn core(s: &mut Yard, c: &Core, floors: &[f64], top: f64, (wall, floor, stair): (Id, Id, Id), n: &mut Count) {
    let base = floors[0];
    let foot = base - 600.0;
    let mut put = |s: &mut Yard, p: DVec2, q: DVec2, doors: &[(f64, f64)]| {
        let len = p.distance(q);
        // 壁も、打ち継ぐ高さで分ける。出入口をまたがないように、床の高さで切る。
        let mut cuts = vec![foot];
        cuts.extend(floors.iter().skip(JOINT).step_by(JOINT).copied().filter(|z| *z < top - 2500.0));
        cuts.push(top);
        for c in cuts.windows(2) {
            let here = floors.iter().filter(|z| **z >= c[0] - 1.0 && **z < c[1] - 1.0 && **z + 2100.0 < top);
            let openings = here.flat_map(|z| doors.iter().map(move |d| Opening { at: d.0 - d.1 / 2.0, sill: z - c[0], w: d.1, h: 2100.0, fill: Fill::Open, flip: 0 })).filter(|o| o.at > 50.0 && o.at + o.w < len - 50.0).collect();
            s.b.wall(wall, p.extend(c[0]), q, c[1], openings);
            n.walls += 1;
        }
    };
    let len = WELL + c.count() as f64 * SHAFT;
    for (y, side, x, d) in c.sides() {
        let p = |a: f64, b: f64| c.p(x + d * a, y + side * b);
        let mut doors = vec![(LAND * 0.55 + 100.0, 900.0)];
        doors.extend((0..c.count()).map(|i| (WELL + (i as f64 + 0.5) * SHAFT, 1100.0)));
        // ホールに面する壁、奥の壁、両端と、階段室と昇降路の境の壁
        put(s, p(0.0, 0.0), p(len, 0.0), &doors);
        put(s, p(0.0, DEEP), p(len, DEEP), &[]);
        for a in [0.0, WELL, len] {
            put(s, p(a, 0.0), p(a, DEEP), &[]);
        }
        // 昇降路は2台ごとに区切る
        for i in (2..c.count()).step_by(2) {
            put(s, p(WELL + i as f64 * SHAFT, 0.0), p(WELL + i as f64 * SHAFT, DEEP), &[]);
        }
        // 折り返し階段。階が高いときは、2往復にする。
        let wide = (DEEP - WALL) / 2.0 - 60.0;
        let lane = |i: usize| if i % 2 == 0 { WALL / 2.0 + wide / 2.0 } else { DEEP - WALL / 2.0 - wide / 2.0 };
        let t = WALL / 2.0;
        for f in floors.windows(2) {
            let turns = ((f[1] - f[0]) / 4700.0).ceil().max(1.0) as usize;
            let rise = (f[1] - f[0]) / (turns * 2) as f64;
            for i in 0..turns * 2 {
                let (z0, z1) = (f[0] + rise * i as f64, f[0] + rise * (i + 1) as f64);
                let (near, far) = (LAND + t, LAND + t + RUN);
                let (from, to) = if i % 2 == 0 { (near, far) } else { (far, near) };
                let (a, b) = (s.b.point(p(from, lane(i)).extend(z0)), s.b.point(p(to, lane(i)).extend(z1)));
                s.b.add(stair, light_bim::doc::Body::Stair { a, b, width: wide, steps: 0 });
                n.stairs += 1;
                // 途中の踊り場
                if i + 1 < turns * 2 {
                    let (x0, x1) = if i % 2 == 0 { (far, WELL - t) } else { (t, near) };
                    let outline = [(x0, t), (x1, t), (x1, DEEP - t), (x0, DEEP - t)].map(|q| p(q.0, q.1).into()).to_vec();
                    let at = s.b.point(DVec3::new(0.0, 0.0, z1));
                    s.b.add(floor, light_bim::doc::Body::Slab { at, outline, holes: vec![], slope: [0.0; 2] });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Frame;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Ring {
        vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
    }

    /// 低層部 60×40m（20m）の上に、高層部 40×30m（60m）が載る建物
    fn sample() -> Body {
        let prisms = vec![Prism { ring: rect(0.0, 0.0, 60_000.0, 40_000.0), z: (0.0, 20_000.0), over: false }, Prism { ring: rect(10_000.0, 5000.0, 50_000.0, 35_000.0), z: (0.0, 60_000.0), over: false }];
        let mut floors = vec![100.0];
        floors.extend((0..13).map(|k| 5000.0 + 4200.0 * k as f64));
        Body { prisms, angle: 0.0, floors, voids: vec![Void { at: dvec2(6000.0, 20_000.0), size: dvec2(9000.0, 12_000.0), floors: (0, 2), sky: false, gate: false }], seed: 1, uses: vec![Use::Office; 14], zones: vec![] }
    }

    #[test]
    fn a_storey_needs_room_under_the_roof() {
        let ring = |x: f64| light_bim::build::corners(dvec2(0.0, 0.0), dvec2(x, 30_000.0)).iter().map(|p| [p.x, p.y]).collect::<Ring>();
        // 2階の床から、低い方の屋根の上面まで 1.1m しかない
        let mut b = Body { prisms: vec![Prism { ring: ring(40_000.0), z: (0.0, 6200.0), over: false }, Prism { ring: ring(20_000.0), z: (0.0, 12_000.0), over: false }], angle: 0.0, floors: vec![0.0, 4000.0], voids: vec![], seed: 1, uses: vec![], zones: vec![] };
        assert_eq!(plates(&b).iter().map(|r| area(r).round()).collect::<Vec<_>>(), [1200.0, 600.0]);
        b.prisms[0].z.1 = 8000.0;
        assert_eq!(plates(&b).iter().map(|r| area(r).round()).collect::<Vec<_>>(), [1200.0, 1200.0]);
    }

    #[test]
    fn columns_reach_the_ground_except_over_roads() {
        // 1階が小さく、2階から上が張り出している
        let prism = |x: f64, z: f64, over: bool| Prism { ring: rect(x, 0.0, x + 20_000.0, 20_000.0), z: (z, 30_000.0), over };
        let mut b = Body { prisms: vec![prism(0.0, 0.0, false), prism(20_000.0, 4000.0, false)], angle: 0.0, floors: vec![0.0, 5000.0, 9000.0, 13_000.0], voids: vec![], seed: 0, uses: vec![Use::Office; 5], zones: vec![] };
        let count = |b: &Body| rises(dvec2(30_000.0, 10_000.0), &plates(b), b);
        assert_eq!((count(&b), rises(dvec2(10_000.0, 10_000.0), &plates(&b), &b)), (4, 4));
        b.prisms[1].over = true;
        assert_eq!(count(&b), 0);
    }

    #[test]
    fn ceilings_stay_below_the_roof_of_the_lower_part() {
        let ring = |x: f64| light_bim::build::corners(dvec2(x, 0.0), dvec2(x + 20_000.0, 20_000.0)).iter().map(|p| [p.x, p.y]).collect::<Ring>();
        let prism = |x: f64, z: f64| Prism { ring: ring(x), z: (0.0, z + ROOF), over: false };
        let b = Body { prisms: vec![prism(0.0, 9000.0), prism(20_000.0, 30_000.0)], angle: 0.0, floors: vec![0.0], voids: vec![], seed: 1, uses: vec![], zones: vec![] };
        assert_eq!((b.under(dvec2(5000.0, 5000.0)), b.under(dvec2(25_000.0, 5000.0))), (9000.0 - SLAB - 400.0, 30_000.0 - SLAB - 400.0));
        assert!((area(&b.pierced(8800.0)) - 400.0).abs() < 1.0 && b.pierced(8000.0).is_empty());
    }

    #[test]
    fn columns_are_spliced_above_the_floor_and_shrink_upwards() {
        let floors: Vec<f64> = (0..11).map(|k| k as f64 * 4000.0).collect();
        let z = joints(&floors, (-600.0, 43_000.0));
        assert_eq!(z, [(-600.0, 13_000.0), (13_000.0, 25_000.0), (25_000.0, 37_000.0), (37_000.0, 43_000.0)]);
        // 低い建物と、上の端の近くでは継がない
        assert_eq!(joints(&floors[..3], (-600.0, 11_000.0)).len(), 1);
        assert_eq!(joints(&floors, (-600.0, 15_500.0)).len(), 1);
        assert_eq!([0.0, 0.3, 0.6, 1.0].map(|t| stage(&[1000, 900, 800], t)), [1000, 1000, 900, 800]);
    }

    #[test]
    fn stacked_parts_keep_every_floor() {
        // 11m で分かれた2つの部分の境目が、3階の床（10.5m）より少し上にある
        let prism = |z: (f64, f64)| Prism { ring: rect(0.0, 0.0, 30_000.0, 20_000.0), z, over: false };
        let b = Body { prisms: vec![prism((0.0, 11_000.0)), prism((11_000.0, 44_000.0))], angle: 0.0, floors: vec![0.0, 6000.0, 10_500.0, 15_000.0, 19_500.0], voids: vec![], seed: 0, uses: vec![Use::Office; 5], zones: vec![] };
        assert!(plates(&b).iter().all(|p| (area(p) - 600.0).abs() < 1.0));
    }

    #[test]
    fn low_roofs_leave_no_room_above_them() {
        // 高さ 13m の低い部分は、3階（9m）の床から屋根までが低すぎる
        let b = Body {
            prisms: vec![Prism { ring: rect(0.0, 0.0, 20_000.0, 20_000.0), z: (0.0, 30_000.0), over: false }, Prism { ring: rect(20_000.0, 0.0, 40_000.0, 20_000.0), z: (0.0, 11_500.0), over: false }],
            angle: 0.0, floors: vec![0.0, 4500.0, 9000.0, 13_500.0], voids: vec![], seed: 0, uses: vec![Use::Office; 4], zones: vec![],
        };
        assert_eq!([0, 1, 2].map(|k| area(&b.low(k)).round()), [0.0, 0.0, 400.0]);
        let mut doc = Doc::open(&crate::temp("frame-low")).unwrap();
        light_bim::build::create(&mut doc, light_bim::build::Template::Blank);
        let level = doc.new_id();
        doc.commit("階", vec![(level, Some(Item::Level(Level { name: "0".into(), z: 0.0 })))]);
        let mut s = Yard::new(&mut doc, "試験", Frame { lat: 34.7, lon: 135.5 });
        build(&mut s, &b);
        let items = std::mem::take(&mut s.b.items);
        doc.commit("躯体", items);
        // 低い部分の柱は、屋根のスラブより上へ出ない
        let tops: Vec<f64> = doc.data.elements.values().filter_map(|e| match &e.body {
            light_bim::doc::Body::Member { a, b, .. } if a.xy().distance(b.xy()) < 1.0 && a.x > 21_000.0 => Some(doc.data.z(b)),
            _ => None,
        }).collect();
        assert!(!tops.is_empty() && tops.iter().all(|z| *z < 11_500.0), "{tops:?}");
    }

    #[test]
    fn floors_follow_the_setback_and_the_void() {
        let b = sample();
        let p = plates(&b);
        assert!((area(&p[0]) - 2400.0).abs() < 1.0 && (area(&p[12]) - 1200.0).abs() < 1.0);
        let dir = std::env::temp_dir().join(format!("light-bim-frame-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut doc = Doc::open(&dir.join("a.lbim")).unwrap();
        light_bim::build::create(&mut doc, light_bim::build::Template::Blank);
        let level = doc.new_id();
        doc.commit("階", vec![(level, Some(Item::Level(Level { name: "0".into(), z: -2000.0 })))]);
        let mut s = Yard::new(&mut doc, "試験", Frame { lat: 34.7, lon: 135.5 });
        let (n, bones) = build(&mut s, &b);
        let items = std::mem::take(&mut s.b.items);
        doc.commit("躯体", items);
        assert!(n.columns >= 20 && n.beams > 200 && n.walls >= 10 && n.stairs >= 24, "{} {} {} {}", n.columns, n.beams, n.walls, n.stairs);
        let bones = bones.unwrap();
        assert!(bones.cores.iter().all(|c| c.1 > 1 && c.2 > b.floors[c.1 - 1]) && bones.grid.is_some() && bones.escalator.is_none());
        // 吹き抜けの中央には、3階まで床がなく、4階にはある
        let over = |x: f64, y: f64, z: f64| doc.data.elements.values().any(|e| match &e.body {
            light_bim::doc::Body::Slab { at, outline, holes, .. } => (doc.data.z(at) - z).abs() < 1.0 && region::inside(dvec2(x, y), outline) && !holes.iter().any(|h| region::inside(dvec2(x, y), h)),
            _ => false,
        });
        assert_eq!([0, 1, 2, 3].map(|k| over(6000.0, 20_000.0, b.floors[k])), [true, false, false, true]);
        // どの柱も1階から立ち、範囲の中にある
        for e in doc.data.elements.values() {
            if let light_bim::doc::Body::Member { a, b: top, .. } = &e.body {
                assert!(region::inside(a.xy(), &rect(0.0, 0.0, 60_000.0, 40_000.0)));
                assert!(doc.data.z(top) < 60_000.0);
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
