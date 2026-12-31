//! どの建物の屋上にも置く物。面積を基準に種類と数を決め、階数と用途は補助に使う。長さは m。
//!
//! 屋根の面が1つでもあれば、必ず1つは置く。大きい物が収まらない狭い屋根には、室外機や通気管のような小さい物を置く。
//! 傾いた屋根には、アンテナ、太陽光パネル、天窓を置く。実際の建物の調査によらない推定。

use crate::city::gml::{self, Rings, Side};
use crate::city::land::{bounds, inside};
use crate::city::rooftop::{self, Rect, tube};
use crate::city::shell;
use crate::city::site::{Body3, METAL, Plan, Yard, part, plain, snap};
use crate::city::small::Kind;
use crate::city::soup::{Soup, normal};
use crate::city::street::pick;
use crate::doc::*;
use crate::geometry::{BASE, DARK, FRAME_SILVER, GALV, STONE, WHITE};
use crate::parts::Part;
use crate::region::{self, Region};
use glam::{DVec2, DVec3, dvec2, dvec3};
use std::f64::consts::TAU;

/// 冷暖房の室外機の種類。小さい順。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cooler {
    /// 家庭用と、小さい店や事務所用
    Mini,
    /// 店舗用の5馬力ほどのもの
    Shop,
    /// ビル用の、背の高いもの
    Tall,
    /// 広い屋上に置く、大型の冷却設備（rooftop.rs の Unit::Chiller）
    Chiller,
}

impl Cooler {
    /// 1台の幅、奥行き、高さ
    fn size(self) -> DVec3 {
        match self {
            Cooler::Mini => dvec3(0.8, 0.3, 0.65),
            Cooler::Shop => dvec3(1.0, 0.37, 1.05),
            Cooler::Tall => dvec3(0.95, 0.76, 1.65),
            Cooler::Chiller => rooftop::Unit::Chiller.size(),
        }
    }
}

/// 屋上に置く物。true は、広い屋上で使う大きいもの。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Thing {
    /// 階段室とエレベーターの塔屋
    Hut(bool),
    /// 受水槽や高置水槽。数は大きさの段階で、0 が約1m³、1 が約2m³、2 がそれより大きいもの。
    Tank(u8),
    /// 受変電設備
    Cubicle(bool),
    /// 横に並べた室外機
    Row(Cooler, usize),
    /// 厨房や便所の排気ファン
    Blower,
    /// 配管を屋内へ通す小さい箱（ハト小屋）
    Hood,
    /// 屋上へ出る点検口
    Hatch,
    /// 横に並べた太陽光パネル
    Solar(usize),
    /// 物干し
    Line,
    /// 屋根の換気筒
    Cowl,
    /// 天窓
    Light,
    /// テレビのアンテナ
    Aerial,
    /// 排水の通気管
    Vent,
}

/// 太陽光パネル1枚の幅と奥行き
const PANEL: DVec2 = DVec2::new(1.05, 1.65);

impl Thing {
    /// 幅、奥行き、高さ
    pub fn size(self) -> DVec3 {
        match self {
            Thing::Hut(big) => if big { dvec3(5.6, 3.2, 3.0) } else { dvec3(3.4, 2.6, 2.7) },
            Thing::Tank(k) => [dvec3(1.2, 1.1, 1.6), dvec3(2.0, 1.5, 2.0), dvec3(3.0, 2.0, 2.7)][k.min(2) as usize],
            Thing::Cubicle(big) => if big { dvec3(5.0, 2.2, 2.4) } else { dvec3(2.5, 1.5, 2.3) },
            Thing::Row(c, n) => { let s = c.size(); dvec3((s.x + 0.2) * n as f64 - 0.2, s.y, s.z) }
            Thing::Blower => rooftop::Unit::Blower.size(),
            Thing::Hood => dvec3(0.9, 0.7, 0.9),
            Thing::Hatch => dvec3(0.9, 0.9, 0.4),
            Thing::Solar(n) => dvec3(PANEL.x * n as f64, PANEL.y, 0.6),
            Thing::Line => dvec3(2.6, 1.0, 1.9),
            Thing::Cowl => dvec3(0.7, 0.7, 0.9),
            Thing::Light => dvec3(0.8, 1.2, 0.1),
            Thing::Aerial => dvec3(0.4, 0.4, 3.0),
            Thing::Vent => dvec3(0.24, 0.24, 0.7),
        }
    }
}

/// 物の数を決めるのに使う、建物の情報
#[derive(Clone, Copy)]
pub struct Job {
    pub kind: Kind,
    pub storeys: usize,
    /// 建物の高さ
    pub tall: f64,
    pub seed: usize,
    /// 物をそろえる向き（ラジアン）
    pub angle: f64,
}

/// 置いた物。c は面の上の中心、u と v は面に沿った横と奥の向き。
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub of: Thing,
    pub c: DVec3,
    pub u: DVec3,
    pub v: DVec3,
}

/// 屋根の面1つ。面に沿った座標で、物を置く場所を探す。
struct Face {
    /// 面に沿った横と奥の向き、面から外への向き
    u: DVec3,
    v: DVec3,
    n: DVec3,
    /// 原点から面までの距離
    d: f64,
    rings: Vec<Vec<DVec2>>,
    area: f64,
    /// もう物を置いた範囲。新しく置く物が重ならないかを調べるために使う。
    used: Vec<Rect>,
}

impl Face {
    fn new(rings: &Rings, angle: f64) -> Option<Face> {
        let area = |r: &Vec<DVec3>| normal(r).length() / 2.0;
        let n = normal(&rings[0]).normalize_or_zero();
        // 平らな面では建物の向きに、傾いた面では軒に沿わせる
        let u = if n.z > FLAT { DVec2::from_angle(angle).extend(0.0) } else { DVec3::Z.cross(n).normalize_or_zero() };
        let v = n.cross(u);
        let flat = |r: &Vec<DVec3>| r.iter().map(|p| dvec2(p.dot(u), p.dot(v))).collect::<Vec<_>>();
        let size = area(&rings[0]) - rings[1..].iter().map(area).sum::<f64>();
        // Rust の文法：条件.then(|| 値) は、条件が真なら Some(値)、偽なら None になる。then_some(値) は、値を先に計算する点だけが違う。
        (n.z > 0.05 && size > 0.05).then(|| Face { u, v, n, d: rings[0][0].dot(n), rings: rings.iter().map(flat).collect(), area: size, used: vec![] })
    }

    fn flat(&self) -> bool {
        self.n.z > FLAT
    }

    fn world(&self, q: DVec2) -> DVec3 {
        self.u * q.x + self.v * q.y + self.n * self.d
    }

    fn holds(&self, q: DVec2) -> bool {
        inside(q, &self.rings[0]) && !self.rings[1..].iter().any(|r| inside(q, r))
    }

    // Rust の文法：impl Iterator は「辺を順に出すもの」という型。Vec に集めずに1つずつ出すので、調べる途中でやめれば、残りは計算されない。
    fn edges(&self) -> impl Iterator<Item = (DVec2, DVec2)> + '_ {
        self.rings.iter().flat_map(|r| (0..r.len()).map(|i| (r[i], r[(i + 1) % r.len()])))
    }

    /// 長方形 r が、縁から edge 以上離れて面に収まり、ほかの物と gap 以上離れているか
    fn fits(&self, r: &Rect, edge: f64, gap: f64, free: &dyn Fn(DVec3) -> bool) -> bool {
        self.holds(r.c)
            && !self.used.iter().any(|o| r.meets(o, gap))
            && !self.edges().any(|(a, b)| crosses(a - r.c, b - r.c, r.h + edge))
            && [(0.0, 0.0), (-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].iter().all(|k| free(self.world(r.c + r.h * DVec2::from(*k))))
    }

    /// near にいちばん近い空きに置く。cells は、探す点の数（1辺）。
    fn put(&mut self, of: Thing, near: DVec2, cells: f64, free: &dyn Fn(DVec3) -> bool) -> Option<Place> {
        let size = of.size().truncate();
        // 狭い屋根では、縁に寄せて置く
        let edge = if self.area > 60.0 { 0.45 } else if self.area > 15.0 { 0.25 } else { 0.08 };
        let gap = if matches!(of, Thing::Solar(_)) { 0.02 } else { edge + 0.1 };
        let (lo, hi) = bounds(self.rings[0].iter().copied());
        // 面を囲む長方形を、step ごとの点で調べる。from は、点の並びを長方形の中央に寄せたときの、最初の点。
        let step = ((hi - lo).max_element() / cells).clamp(0.2, 2.0 * 26.0 / cells);
        let count = ((hi - lo) / step).floor();
        let from = lo + ((hi - lo) - count * step) / 2.0;
        let mut best: Option<(f64, Rect, bool)> = None;
        // 傾いた面と太陽光パネルでは、向きを変えない
        let turns: &[bool] = if self.flat() && !matches!(of, Thing::Solar(_)) { &[false, true] } else { &[false] };
        for turn in turns {
            let h = if *turn { dvec2(size.y, size.x) } else { size } / 2.0;
            for i in 0..=count.x as usize {
                for j in 0..=count.y as usize {
                    let r = Rect { c: from + dvec2(i as f64, j as f64) * step, h };
                    let far = r.c.distance(near) + if *turn { 0.01 } else { 0.0 };
                    if best.as_ref().is_none_or(|b| far < b.0) && self.fits(&r, edge, gap, free) {
                        best = Some((far, r, *turn));
                    }
                }
            }
        }
        let (_, r, turn) = best?;
        self.used.push(r);
        let (u, v) = if turn { (self.v, -self.u) } else { (self.u, self.v) };
        Some(Place { of, c: self.world(r.c), u, v })
    }

    /// ほかに何も置けない面で、縁からいちばん遠い点に、通気管を立てる
    fn last(&self, free: &dyn Fn(DVec3) -> bool) -> Option<Place> {
        let (lo, hi) = bounds(self.rings[0].iter().copied());
        let deep = |q: DVec2| self.edges().map(|(a, b)| {
            let t = ((q - a).dot(b - a) / (b - a).length_squared().max(1e-9)).clamp(0.0, 1.0);
            q.distance(a.lerp(b, t))
        }).fold(f64::MAX, f64::min);
        let q = (0..=40).flat_map(|i| (0..=40).map(move |j| lo + (hi - lo) * dvec2(i as f64, j as f64) / 40.0))
            .filter(|q| self.holds(*q) && free(self.world(*q))).max_by(|a, b| deep(*a).total_cmp(&deep(*b)))?;
        (deep(q) > 0.05).then(|| Place { of: Thing::Vent, c: self.world(q), u: self.u, v: self.v })
    }
}

/// これより法線が上を向いた面を、平らとみなす
const FLAT: f64 = 0.99;

/// 線分 a〜b が、原点を中心とする、半分の大きさ h の長方形に触れるか
fn crosses(a: DVec2, b: DVec2, h: DVec2) -> bool {
    let d = b - a;
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for k in 0..2 {
        if d[k].abs() < 1e-9 {
            if a[k].abs() > h[k] {
                return false;
            }
            continue;
        }
        let (p, q) = ((-h[k] - a[k]) / d[k], (h[k] - a[k]) / d[k]);
        (t0, t1) = (t0.max(p.min(q)), t1.min(p.max(q)));
    }
    t0 <= t1
}

/// 設備が屋上を占める割合の上限
const FULL: f64 = 0.16;

/// 延べ面積 floor の建物の水槽。容量は1日の使用水量の1割ほどとし、1000m² あたり約1.2m³と見込む。
fn tank(floor: f64) -> Thing {
    Thing::Tank(if floor > 3000.0 { 2 } else { (floor > 1500.0) as u8 })
}

/// 面積 a の平らな屋上に置く物。大きい順に並べる。hut は、元のデータに塔屋があるか。
fn wants(a: f64, job: &Job, hut: bool) -> Vec<Thing> {
    use Kind::*;
    let r = |k: usize| pick(job.seed, k);
    // r(k) は、建物ごとに決まった 0〜1 の乱数。k の番号を変えて、物の種類ごとに別の値を使う。
    // n(per, most) は、面積 per ごとに1つとしたときの数。1 以上 most 以下にする。
    let (home, kind) = (matches!(job.kind, House | Flat), job.kind);
    let n = |per: f64, most: usize| ((a / per).round() as usize).clamp(1, most);
    let mut out = vec![];
    // 人の乗れない低い屋根には、軽い物だけを置く
    if job.tall < 3.5 {
        return if a > 20.0 { [vec![Thing::Cowl; n(90.0, 6)], vec![Thing::Vent]].concat() } else { vec![Thing::Vent] };
    }
    let stairs = !hut && job.storeys >= 3 && kind != House && a >= 45.0;
    if stairs {
        out.push(Thing::Hut(a > 300.0));
    }
    // 狭い建物では、水道の圧力やポンプで直に送ることも多いので、半分だけに置く
    if a >= 60.0 && job.storeys >= 5 && (a > 150.0 || r(807) < 0.5) {
        out.push(tank(a * job.storeys as f64));
    }
    // 延べ面積の小さい建物は低圧で受電するので、受変電設備を置かない
    if a >= 120.0 && a * job.storeys as f64 >= 800.0 && !home && r(801) < if a > 300.0 { 1.0 } else { 0.6 } {
        out.push(Thing::Cubicle(a > 500.0));
    }
    // 室外機：用途ごとに、1台で受け持つ屋上の面積を変える
    let per = match kind { Pub => 16.0, Shop => 20.0, Office | Hotel | Public => 26.0, Store => 60.0, Flat => 70.0, House => 0.0 };
    if a > 420.0 {
        let all = n(per * 4.0, 24);
        out.extend((0..all.div_ceil(6)).map(|i| Thing::Row(Cooler::Chiller, (all - i * 6).min(6))));
    } else if per > 0.0 && a >= 5.0 {
        let all = n(per, 14);
        // 広い屋上ほど大きい機種を混ぜる。40m² より狭ければ、小さい機種だけにする。
        let (large, small) = if a >= 150.0 { (Cooler::Tall, Cooler::Shop) } else { (Cooler::Shop, Cooler::Mini) };
        let some = if a >= 40.0 && !home { all.div_ceil(3) } else { 0 };
        for (c, all) in [(large, some), (small, all - some)] {
            out.extend((0..all.div_ceil(4)).map(|i| Thing::Row(c, (all - i * 4).min(4))));
        }
    }
    let sun = match kind { House => a >= 15.0 && r(802) < 0.4, Public | Store => a >= 80.0 && r(802) < 0.4, _ => a >= 120.0 && r(802) < 0.15 };
    if sun {
        let wide = (a.sqrt() * 0.5 / PANEL.x).clamp(2.0, 10.0) as usize;
        out.extend(vec![Thing::Solar(wide); (a * 0.2 / (wide as f64 * PANEL.x * PANEL.y)).round().clamp(1.0, 5.0) as usize]);
    }
    if kind == Pub && a >= 15.0 {
        out.extend(vec![Thing::Blower; n(80.0, 4)]);
    } else if !home && a >= 40.0 {
        out.extend(vec![Thing::Blower; n(180.0, 5)]);
    }
    if a >= 50.0 {
        out.push(Thing::Hood);
    }
    if home && a >= 15.0 && r(803) < 0.4 {
        out.push(Thing::Line);
    }
    if !stairs && !hut && a >= 12.0 {
        out.push(Thing::Hatch);
    }
    if a >= 3.0 && (home || r(804) < 0.4) {
        out.push(Thing::Aerial);
    }
    out.extend(vec![Thing::Vent; n(45.0, 6)]);
    // 階段の塔屋とパネルのほかは、合わせて屋上の FULL までにする。収まらない物は飛ばし、後ろにある小さい物を入れる。
    let mut left = (a * FULL).max(0.3);
    out.retain(|t| {
        let s = t.size();
        let fits = matches!(t, Thing::Hut(_) | Thing::Solar(_) | Thing::Vent) || s.x * s.y <= left;
        if fits && !matches!(t, Thing::Hut(_) | Thing::Solar(_) | Thing::Vent) {
            left -= s.x * s.y;
        }
        fits
    });
    out
}

/// 傾いた屋根に置く物。main は、建物でいちばん広い面か。
fn slopes(f: &Face, job: &Job, main: bool) -> Vec<Thing> {
    let home = matches!(job.kind, Kind::House | Kind::Flat);
    let r = |k: usize| pick(job.seed, k);
    let mut out = vec![];
    // 南を向いた面に、太陽光パネルを2〜3段並べる
    let south = -f.n.y > f.n.truncate().length() * 0.6;
    if south && f.area > 12.0 && f.n.z > 0.6 && r(805) < 0.35 {
        let wide = (f.area.sqrt() * 0.7 / PANEL.x).clamp(2.0, 9.0) as usize;
        out.extend(vec![Thing::Solar(wide); if f.area > 30.0 { 3 } else { 2 }]);
    } else if f.area > 10.0 && f.n.z > 0.6 && r(806) < 0.25 {
        out.push(Thing::Light);
    }
    if main {
        if home { out.extend([Thing::Aerial, Thing::Vent]) } else { out.extend(vec![Thing::Cowl; (f.area / 90.0).round().clamp(1.0, 5.0) as usize]) }
    }
    out
}

/// 建物1棟の屋根に、置く物と位置を決める。free は、物を置いてよい点か。cells は、1辺を探す点の数。
/// 屋根の面があれば、1つ以上を返す。
pub fn arrange(roofs: &[Rings], job: &Job, cells: f64, free: &dyn Fn(DVec3) -> bool) -> Vec<Place> {
    let mut faces: Vec<Face> = roofs.iter().filter_map(|r| Face::new(r, job.angle)).collect();
    faces.sort_by(|a, b| b.area.total_cmp(&a.area));
    let flat: Vec<(f64, f64)> = faces.iter().filter(|f| f.flat()).map(|f| (f.d, f.area)).collect();
    let mut lists: Vec<Vec<Thing>> = faces.iter().enumerate().map(|(i, f)| {
        if f.flat() {
            if i > 0 && f.area < 3.0 {
                return vec![];
            }
            // 広い屋根より高い、狭い面は、塔屋の上とみなす
            let above = |low: &(f64, f64), high: (f64, f64)| (1.8..7.0).contains(&(high.0 - low.0)) && high.1 < low.1 * 0.4 && high.1 > 4.0;
            let me = (f.d, f.area);
            if flat.iter().any(|o| above(o, me)) {
                [(job.storeys >= 5 && f.area > 9.0 && pick(job.seed, 807) < 0.5).then(|| tank(flat.iter().map(|o| o.1).fold(0.0, f64::max) * job.storeys as f64)), Some(Thing::Aerial), Some(Thing::Vent)].into_iter().flatten().collect()
            } else {
                wants(f.area, job, flat.iter().any(|o| above(&me, *o)))
            }
        } else {
            slopes(f, job, i == 0)
        }
    }).collect();
    // 1棟に1つあれば足りる物は、1つの面だけに残す。水槽はいちばん高い面、ほかはいちばん広い面に置く。
    // Rust の文法：fn(&Thing) -> bool は、関数を指す型。外の変数を使わないクロージャは、この型に直して配列に並べられる。
    let is: [fn(&Thing) -> bool; 3] = [|t| matches!(t, Thing::Tank(_)), |t| matches!(t, Thing::Hut(_)), |t| matches!(t, Thing::Cubicle(_))];
    for (k, is) in is.iter().enumerate() {
        let having = (0..lists.len()).filter(|i| lists[*i].iter().any(is));
        let one = if k == 0 { having.max_by(|a, b| faces[*a].d.total_cmp(&faces[*b].d)) } else { having.min() };
        lists.iter_mut().enumerate().filter(|(i, _)| Some(*i) != one).for_each(|(_, l)| l.retain(|t| !is(t)));
    }
    let mut out = vec![];
    for (i, (f, list)) in faces.iter_mut().zip(lists).enumerate() {
        let (lo, hi) = bounds(f.rings[0].iter().copied());
        let at = |x: f64, y: f64| lo + (hi - lo) * dvec2(x, y);
        // 塔屋は縁の中ほどに、室外機は1つの角に集め、ほかは散らす
        let (side, corner) = ((pick(job.seed, 811) * 4.0) as usize, (pick(job.seed, 812) * 4.0) as usize);
        let hub = [at(0.5, 0.0), at(1.0, 0.5), at(0.5, 1.0), at(0.0, 0.5)][side];
        let yard = [at(0.0, 0.0), at(1.0, 0.0), at(1.0, 1.0), at(0.0, 1.0)][corner];
        let before = out.len();
        for (k, of) in list.into_iter().enumerate() {
            let near = match of {
                Thing::Hut(_) | Thing::Tank(_) | Thing::Hood => hub,
                Thing::Row(..) | Thing::Blower => yard,
                Thing::Cubicle(_) => lo + hi - yard,
                Thing::Solar(_) => (lo + hi) / 2.0,
                Thing::Aerial if !f.flat() => at(0.5, 0.85),
                _ => at(pick(job.seed * 31 + k, 813), pick(job.seed * 31 + k, 814)),
            };
            // 収まらない列は、短くして試す
            let mut of = Some(of);
            while let Some(o) = of {
                if let Some(p) = f.put(o, near, cells, free) {
                    out.push(p);
                    break;
                }
                of = match o {
                    Thing::Row(c, n) if n > 1 => Some(Thing::Row(c, n / 2)),
                    Thing::Row(Cooler::Chiller, 1) => Some(Thing::Row(Cooler::Tall, 1)),
                    Thing::Row(Cooler::Tall, 1) => Some(Thing::Row(Cooler::Shop, 1)),
                    Thing::Row(Cooler::Shop, 1) => Some(Thing::Row(Cooler::Mini, 1)),
                    Thing::Solar(n) if n > 2 => Some(Thing::Solar(n / 2)),
                    Thing::Hut(true) => Some(Thing::Hut(false)),
                    Thing::Tank(k) if k > 0 => Some(Thing::Tank(k - 1)),
                    Thing::Cubicle(true) => Some(Thing::Cubicle(false)),
                    _ => None,
                };
            }
        }
        if i == 0 && out.len() == before {
            out.extend(f.last(free));
        }
    }
    if out.is_empty() {
        out.extend(faces.iter().find_map(|f| f.last(free)));
    }
    out
}

/// 建物の屋根の面。同じ高さの平らな面は、1つにまとめる。top は、輪郭を立ち上げた建物の屋上の高さ。
pub fn roofs(p: &Plan, top: f64) -> Vec<Rings> {
    match &p.body {
        Body3::Faces(list) => faces(list),
        Body3::Raised(holes, z) => {
            // パラペットのある屋上では、その内側だけを使う
            let ring = |r: &[DVec2]| Region { outline: crate::city::site::mm(r), holes: vec![] };
            let whole = region::minus(&region::union(&[crate::city::site::mm(&p.outline)]), &holes.iter().map(|h| ring(h)).collect::<Vec<_>>());
            let open = if top < z.1 - 0.1 { region::grow(&whole, -shell::PARAPET.0 * 1000.0) } else { whole };
            open.iter().map(|r| lift(r, top)).collect()
        }
        Body3::Brick(_) => vec![],
    }
}

/// 3D都市モデルの面のうち、屋根になっているもの。急な斜面は除く。
pub fn faces(list: &[gml::Face]) -> Vec<Rings> {
    let (mut out, mut flat): (Vec<Rings>, Vec<(f64, Rings)>) = (vec![], vec![]);
    for f in list.iter().filter(|f| f.side != Side::Ground) {
        let n = normal(&f.rings[0]).normalize_or_zero();
        if n.z > 0.9999 { flat.push((f.rings[0][0].z, f.rings.clone())) } else if n.z > 0.3 { out.push(f.rings.clone()) }
    }
    out.extend(merge(flat));
    out
}

/// 平らな範囲を、高さ z の面にする
pub fn lift(r: &Region, z: f64) -> Rings {
    crate::city::deck::rings(r).into_iter().map(|r| r.into_iter().map(|p| p.extend(z)).collect()).collect()
}

/// 高さの差が 5cm までの面を、1つにまとめる
fn merge(mut list: Vec<(f64, Rings)>) -> Vec<Rings> {
    list.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = vec![];
    for g in list.chunk_by(|a, b| b.0 - a.0 < 0.05) {
        if let [one] = g {
            out.push(one.1.clone());
            continue;
        }
        let flat = |r: &Vec<DVec3>| crate::city::site::mm(&r.iter().map(|q| q.truncate()).collect::<Vec<_>>());
        let holes: Vec<Region> = g.iter().flat_map(|f| &f.1[1..]).map(|r| Region { outline: flat(r), holes: vec![] }).collect();
        let whole = region::union(&g.iter().map(|f| flat(&f.1[0])).collect::<Vec<_>>());
        out.extend(region::minus(&whole, &holes).iter().map(|r| lift(r, g[0].0)));
    }
    out
}

/// 遠くの建物の屋上の物を、箱で表す。塔屋などの白い物と、太陽光パネルの暗い面に分ける。
pub fn rough(list: &[Place], light: &mut Soup, dark: &mut Soup) {
    let thin = |p: &&Place| matches!(p.of, Thing::Vent | Thing::Aerial | Thing::Hatch | Thing::Hood | Thing::Line | Thing::Light);
    // ほかに何もない建物では、細い物も1つだけ残す
    let alone = list.iter().filter(|_| list.iter().all(|p| thin(&p))).take(1);
    for p in list.iter().filter(|p| !thin(p)).chain(alone) {
        let s = p.of.size();
        let o = p.c - p.u * s.x / 2.0 - p.v * s.y / 2.0;
        let up = p.u.cross(p.v);
        match p.of {
            Thing::Solar(_) => dark.slab(o, p.u * s.x, p.v * s.y, up * 0.15, BASE),
            // 遠くからは見えない細い物は、換気筒くらいの太さにする
            Thing::Aerial | Thing::Vent | Thing::Cowl => light.block(p.c, DVec2::X, dvec3(-0.25, -0.25, -0.2), dvec3(0.25, 0.25, s.z), BASE),
            _ => light.slab(o, p.u * s.x, p.v * s.y, DVec3::Z * s.z, BASE),
        }
    }
}

/// 屋上の物を部材にする。細い物は、まとめて1つの部材にする。
#[derive(Default)]
pub struct Gear {
    units: rooftop::Maker,
    house: Soup,
    metal: Soup,
    panel: Soup,
    /// 物を置いた建物の数と、置いた物の数
    pub count: usize,
    pub things: usize,
    /// 屋根の面があるのに、何も置けなかった建物の数
    pub bare: usize,
}

impl Gear {
    /// 建物1棟のすべての屋根に物を置き、置けなければ数えておく
    pub fn whole(&mut self, s: &mut Yard, roofs: &[Rings], job: &Job, free: &dyn Fn(DVec3) -> bool) {
        self.count += 1;
        let n = self.lay(s, roofs, job, free);
        self.bare += (n == 0) as usize;
    }

    /// 屋根の面に物を置き、置いた数を返す。free は、物を置いてよい点か。
    pub fn lay(&mut self, s: &mut Yard, roofs: &[Rings], job: &Job, free: &dyn Fn(DVec3) -> bool) -> usize {
        let list = arrange(roofs, job, 26.0, free);
        self.things += list.len();
        for p in &list {
            self.build(s, p);
        }
        // 室外機の列から、屋内へ配管を通す所まで、床の上に配管のカバーを延ばす
        let Some(to) = list.iter().find(|p| p.of == Thing::Hood).or(list.iter().find(|p| matches!(p.of, Thing::Hut(_)))) else { return list.len() };
        for p in list.iter().filter(|p| matches!(p.of, Thing::Row(..)) && (p.c.z - to.c.z).abs() < 0.05) {
            let (a, d) = (to.u.truncate(), (p.c - to.c).truncate());
            let (x, y) = (d.dot(a), d.dot(a.perp()));
            let blocks = |from: DVec2, till: DVec2| list.iter().any(|o| !std::ptr::eq(o, p) && !std::ptr::eq(o, to) && {
                let (c, s) = ((o.c - to.c).truncate(), o.of.size());
                let c = dvec2(c.dot(a), c.dot(a.perp()));
                let h = if o.u.truncate().dot(a).abs() > 0.5 { dvec2(s.x, s.y) } else { dvec2(s.y, s.x) } / 2.0;
                crosses(from - c, till - c, h + 0.15)
            });
            // 直角に1回だけ曲げる。ほかの物に当たるときは、曲がる角を変えて試す。
            let inner = |q: DVec2| roofs.iter().any(|r| (r[0][0].z - to.c.z).abs() < 0.05 && inside(to.c.truncate() + a.rotate(q), &r[0].iter().map(|q| q.truncate()).collect::<Vec<_>>()));
            if let Some(mid) = [dvec2(x, 0.0), dvec2(0.0, y)].into_iter().find(|m| inner(*m) && !blocks(DVec2::ZERO, *m) && !blocks(*m, dvec2(x, y))) {
                let o = to.c;
                for (f, t) in [(DVec2::ZERO, mid), (mid, dvec2(x, y))] {
                    let (lo, hi) = (f.min(t) - 0.13, f.max(t) + 0.13);
                    self.metal.block(o, a, lo.extend(0.08), hi.extend(0.2), WHITE);
                }
            }
        }
        list.len()
    }

    fn build(&mut self, s: &mut Yard, p: &Place) {
        let (size, a) = (p.of.size(), p.u.truncate().normalize_or(DVec2::X));
        let h = size / 2.0;
        let mut object = |name: Part, [w, d, tall]: [f64; 3], at: DVec3| {
            let id = s.ty(Type { role: Role::Object, ..part(&format!("屋上の{}", name.info().name), name, [w, d, tall], None) });
            s.b.object(id, (at * 1000.0).round(), snap(a.to_angle().to_degrees(), 5.0));
        };
        let mm = |s: DVec3| (s * 1000.0).to_array();
        let m = &mut self.metal;
        match p.of {
            Thing::Hut(_) => {
                self.house.block(p.c, a, dvec3(-h.x, -h.y, 0.0), dvec3(h.x, h.y, size.z), BASE);
                // 薄い庇のように出た屋根、扉、換気口
                m.block(p.c, a, dvec3(-h.x - 0.08, -h.y - 0.08, size.z), dvec3(h.x + 0.08, h.y + 0.08, size.z + 0.08), BASE);
                m.block(p.c, a, dvec3(-0.45, -h.y - 0.03, 0.1), dvec3(0.45, -h.y, 2.1), DARK);
                m.block(p.c, a, dvec3(-0.7, -h.y - 0.7, 2.25), dvec3(0.7, -h.y, 2.32), BASE);
                m.block(p.c, a, dvec3(h.x - 1.1, -h.y - 0.05, 1.5), dvec3(h.x - 0.5, -h.y, 2.0), GALV);
            }
            Thing::Tank(_) => object(Part::Tank, mm(size), p.c),
            Thing::Cubicle(_) => object(Part::Cubicle, mm(size), p.c),
            Thing::Row(c, n) => {
                let one = c.size();
                for i in 0..n {
                    let at = p.c + p.u * ((one.x + 0.2) * (i as f64 - (n - 1) as f64 / 2.0));
                    match c {
                        Cooler::Chiller => self.units.put(s, rooftop::Unit::Chiller, at, a.to_angle()),
                        _ => {
                            let id = s.ty(Type { role: Role::Object, ..part(&format!("屋上の{}", Part::Condenser.info().name), Part::Condenser, mm(one), None) });
                            s.b.object(id, ((at + DVec3::Z * 0.1) * 1000.0).round(), snap(a.to_angle().to_degrees(), 5.0));
                        }
                    }
                }
                // 列の下に渡した2本の台
                for y in [-1.0, 1.0] {
                    let y = y * (h.y - 0.08);
                    m.block(p.c, a, dvec3(-h.x - 0.05, y - 0.05, 0.0), dvec3(h.x + 0.05, y + 0.05, 0.1), STONE);
                }
            }
            Thing::Blower => self.units.put(s, rooftop::Unit::Blower, p.c, a.to_angle()),
            Thing::Hood => {
                self.house.block(p.c, a, dvec3(-h.x, -h.y, 0.0), dvec3(h.x, h.y, size.z - 0.1), BASE);
                m.block(p.c, a, dvec3(-h.x - 0.1, -h.y - 0.1, size.z - 0.1), dvec3(h.x + 0.1, h.y + 0.1, size.z), BASE);
                m.block(p.c, a, dvec3(-0.3, -h.y - 0.02, 0.3), dvec3(0.3, -h.y, 0.65), DARK);
            }
            Thing::Hatch => {
                self.house.block(p.c, a, dvec3(-h.x, -h.y, 0.0), dvec3(h.x, h.y, 0.32), BASE);
                m.block(p.c, a, dvec3(-h.x - 0.04, -h.y - 0.04, 0.32), dvec3(h.x + 0.04, h.y + 0.04, 0.4), FRAME_SILVER);
            }
            Thing::Solar(n) => {
                let up = p.u.cross(p.v);
                // 平らな屋上では、南に近い向きへ10度傾けて架台に載せる
                let flat = up.z > FLAT;
                let (u, v) = if flat && p.v.y < 0.0 { (-p.u, -p.v) } else { (p.u, p.v) };
                let (sin, cos) = if flat { 10f64.to_radians().sin_cos() } else { (0.0, 1.0) };
                let (v2, n2) = (v * cos + up * sin, up * cos - v * sin);
                let o = p.c - u * h.x - v2 * h.y + up * if flat { 0.4 } else { 0.09 };
                for i in 0..n {
                    self.panel.slab(o + u * (PANEL.x * i as f64 + 0.015), u * (PANEL.x - 0.03), v2 * (PANEL.y - 0.03), n2 * 0.04, BASE);
                }
                for y in [0.25, 0.75] {
                    let q = o + v2 * PANEL.y * y - n2 * 0.05;
                    m.slab(q, u * size.x, v2 * 0.05, n2 * 0.045, GALV);
                    for x in (0..=n).step_by(2).filter(|_| flat) {
                        let q = q + u * (PANEL.x * x as f64).min(size.x - 0.05);
                        m.slab(q.with_z(p.c.z), u * 0.05, v * 0.05, DVec3::Z * (q.z - p.c.z), GALV);
                    }
                }
            }
            Thing::Line => {
                for x in [-h.x, h.x] {
                    m.block(p.c, a, dvec3(x - 0.2, -h.y, 0.0), dvec3(x + 0.2, h.y, 0.08), STONE);
                    m.block(p.c, a, dvec3(x - 0.02, -0.02, 0.08), dvec3(x + 0.02, 0.02, size.z), FRAME_SILVER);
                    m.block(p.c, a, dvec3(x - 0.02, -0.4, 1.7), dvec3(x + 0.02, 0.4, 1.74), FRAME_SILVER);
                }
                for y in [-0.35, 0.35] {
                    m.block(p.c, a, dvec3(-h.x - 0.15, y - 0.015, 1.74), dvec3(h.x + 0.15, y + 0.015, 1.77), FRAME_SILVER);
                }
            }
            Thing::Cowl => {
                m.column(p.c - DVec3::Z * 0.3, 0.2, 0.95, GALV);
                m.column(p.c + DVec3::Z * 0.6, 0.35, 0.3, GALV);
            }
            Thing::Light => {
                let (up, o) = (p.u.cross(p.v), p.c - p.u * h.x - p.v * h.y);
                m.slab(o, p.u * size.x, p.v * size.y, up * 0.1, FRAME_SILVER);
                m.slab(o + p.u * 0.06 + p.v * 0.06 + up * 0.1, p.u * (size.x - 0.12), p.v * (size.y - 0.12), up * 0.01, DARK);
            }
            Thing::Aerial => {
                tube(m, p.c - DVec3::Z * 0.2, p.c + DVec3::Z * size.z, 0.02, GALV);
                // 横の棒に、短い素子を並べた受信アンテナ
                let d = DVec2::from_angle(a.to_angle() + pick((p.c.x * 10.0).abs() as usize, 821) * TAU);
                let o = p.c + DVec3::Z * (size.z - 0.25);
                m.block(o, d, dvec3(-0.55, -0.012, -0.012), dvec3(0.75, 0.012, 0.012), FRAME_SILVER);
                for k in 0..8 {
                    let (x, w) = (-0.5 + k as f64 * 0.17, if k == 0 { 0.26 } else { 0.18 });
                    m.block(o, d, dvec3(x - 0.006, -w, 0.0), dvec3(x + 0.006, w, 0.014), FRAME_SILVER);
                }
                for k in 0..3 {
                    let d = DVec2::from_angle(k as f64 / 3.0 * TAU) * 0.16;
                    m.block(p.c, d.normalize(), dvec3(0.0, -0.015, 0.0), dvec3(0.2, 0.015, 0.03), GALV);
                }
            }
            Thing::Vent => {
                tube(m, p.c - DVec3::Z * 0.15, p.c + DVec3::Z * 0.55, 0.045, GALV);
                m.block(p.c, a, dvec3(-0.11, -0.05, 0.52), dvec3(0.11, 0.05, 0.62), GALV);
            }
        }
    }

    /// まとめた立体を、部材にする
    pub fn finish(&mut self, s: &mut Yard) {
        for (t, m) in [
            (plain("屋上の塔屋と点検口", Role::Floor, Material::Concrete, 14, [196, 194, 188], METAL), &self.house),
            (plain("屋上の金物", Role::Object, Material::Steel, 40, [150, 154, 156], METAL), &self.metal),
            (plain("太陽光パネル", Role::Object, Material::Panel, 6, [30, 38, 58], METAL), &self.panel),
        ] {
            let id = s.ty(t);
            s.spread(id, m);
        }
        println!("屋上の物  建物 {}  物 {}  置けない建物 {}", self.count, self.things, self.bare);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [Kind; 8] = [Kind::Office, Kind::Pub, Kind::Shop, Kind::Hotel, Kind::Flat, Kind::House, Kind::Public, Kind::Store];

    fn job(kind: Kind, storeys: usize, seed: usize) -> Job {
        Job { kind, storeys, tall: storeys as f64 * 3.5, seed, angle: 0.3 }
    }

    /// 向きを 0.3 ラジアン回した、w×d の平らな屋上
    fn flat(w: f64, d: f64) -> Rings {
        let a = DVec2::from_angle(0.3);
        vec![[(0.0, 0.0), (w, 0.0), (w, d), (0.0, d)].map(|q| a.rotate(q.into()).extend(20.0)).to_vec()]
    }

    #[test]
    fn every_roof_gets_something_that_fits() {
        for (w, d) in [(0.4, 0.4), (1.0, 1.2), (2.0, 3.0), (3.0, 7.0), (6.0, 9.0), (12.0, 14.0), (20.0, 32.0), (60.0, 40.0), (1.2, 25.0)] {
            for kind in KINDS {
                for storeys in [1, 2, 5, 12] {
                    let list = arrange(&[flat(w, d)], &job(kind, storeys, storeys * 7 + w as usize), 26.0, &|_| true);
                    assert!(!list.is_empty(), "{w}×{d} の {kind:?} {storeys}階に何もない");
                    let rects: Vec<Rect> = list.iter().map(|p| {
                        let c = DVec2::from_angle(-0.3).rotate(p.c.truncate());
                        let s = p.of.size();
                        let turned = p.u.truncate().dot(DVec2::from_angle(0.3)).abs() < 0.5;
                        Rect { c, h: if turned { dvec2(s.y, s.x) } else { dvec2(s.x, s.y) } / 2.0 }
                    }).collect();
                    for (i, r) in rects.iter().enumerate().filter(|_| list.len() > 1) {
                        assert!((r.c - r.h).min_element() > -1e-6 && (r.c + r.h).cmple(dvec2(w + 1e-6, d + 1e-6)).all(), "{:?} が {w}×{d} の屋上からはみ出す", list[i].of);
                        assert!(rects[..i].iter().all(|o| !r.meets(o, 0.0)), "{:?} が重なる", list[i].of);
                    }
                }
            }
        }
    }

    #[test]
    fn wider_roofs_get_more_and_larger_things() {
        let count = |a: f64, kind| {
            let units = |t: &Thing| match t { Thing::Row(c, n) => *n * if *c == Cooler::Chiller { 4 } else { 1 }, _ => 0 };
            wants(a, &job(kind, 6, 5), false).iter().map(units).sum::<usize>()
        };
        for kind in [Kind::Office, Kind::Pub, Kind::Store] {
            let list = [10.0, 40.0, 120.0, 300.0, 900.0, 2400.0].map(|a| count(a, kind));
            assert!(list.is_sorted() && list[0] < list[5], "{kind:?} {list:?}");
        }
        // 塔屋は、階段のある広い屋上だけに置く
        let hut = |a: f64, storeys| wants(a, &job(Kind::Office, storeys, 5), false).iter().any(|t| matches!(t, Thing::Hut(_)));
        assert!(hut(100.0, 5) && !hut(100.0, 1) && !hut(20.0, 5));
        // 人の乗れない低い屋根には、軽い物だけを置く
        assert!(wants(400.0, &Job { tall: 3.0, ..job(Kind::Shop, 1, 5) }, false).iter().all(|t| matches!(t, Thing::Cowl | Thing::Vent)));
    }

    #[test]
    fn small_roofs_get_small_things() {
        for a in [6.0, 15.0, 25.0, 39.0, 60.0, 90.0, 149.0] {
            for kind in KINDS {
                for seed in 0..20 {
                    let list = wants(a, &job(kind, 6, seed), false);
                    let sum: f64 = list.iter().filter(|t| !matches!(t, Thing::Hut(_) | Thing::Solar(_) | Thing::Vent)).map(|t| t.size().x * t.size().y).sum();
                    assert!(sum <= (a * FULL).max(0.3) + 1e-9, "{a}m² の {kind:?} に {sum:.1}m²");
                    for t in &list {
                        let ok = match t { Thing::Row(c, _) => *c == Cooler::Mini || a >= 40.0 && *c == Cooler::Shop, Thing::Tank(k) => *k == 0, _ => true };
                        assert!(ok, "{a}m² の {kind:?} に {t:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn sloped_roofs_carry_things_on_their_surface() {
        // 南北へ下がる切妻屋根
        let south: Rings = vec![vec![dvec3(0.0, 0.0, 6.0), dvec3(9.0, 0.0, 6.0), dvec3(9.0, 4.0, 8.0), dvec3(0.0, 4.0, 8.0)]];
        let north: Rings = vec![vec![dvec3(0.0, 4.0, 8.0), dvec3(9.0, 4.0, 8.0), dvec3(9.0, 8.0, 6.0), dvec3(0.0, 8.0, 6.0)]];
        let mut panels = 0;
        for seed in 0..40 {
            let list = arrange(&[south.clone(), north.clone()], &job(Kind::House, 2, seed), 26.0, &|_| true);
            assert!(!list.is_empty());
            for p in &list {
                assert!((p.c.z - (8.0 - (p.c.y - 4.0).abs() * 0.5)).abs() < 1e-6, "{:?} が屋根の面にない", p.of);
                if let Thing::Solar(_) = p.of {
                    panels += 1;
                    assert!(p.c.y < 4.0 && p.v.z > 0.0, "太陽光パネルは南の面に、軒に沿って並べる");
                }
            }
        }
        assert!(panels > 10);
    }

    #[test]
    fn things_keep_out_of_the_taken_places() {
        let free = |q: DVec3| q.x > 6.0;
        let list = arrange(&[flat(20.0, 12.0)], &job(Kind::Office, 6, 3), 26.0, &free);
        assert!(list.len() > 3 && list.iter().all(|p| p.c.x > 6.0));
        // どこにも置けなければ、何も返さない
        assert!(arrange(&[flat(20.0, 12.0)], &job(Kind::Office, 6, 3), 26.0, &|_| false).is_empty());
    }

    #[test]
    fn a_stepped_building_has_one_tank_on_its_top() {
        let step = |x: f64, z: f64| -> Rings { vec![vec![dvec3(x, 0.0, z), dvec3(x + 10.0, 0.0, z), dvec3(x + 10.0, 12.0, z), dvec3(x, 12.0, z)]] };
        let mut tanks = 0;
        for seed in 0..40 {
            let list = arrange(&[step(0.0, 18.0), step(10.0, 22.0), step(20.0, 26.0)], &job(Kind::Office, 7, seed), 26.0, &|_| true);
            let of = |is: fn(&Thing) -> bool| list.iter().filter(|p| is(&p.of)).collect::<Vec<_>>();
            assert!(of(|t| matches!(t, Thing::Hut(_))).len() <= 1 && of(|t| matches!(t, Thing::Cubicle(_))).len() <= 1);
            let tank = of(|t| matches!(t, Thing::Tank(_)));
            assert!(tank.len() <= 1 && tank.iter().all(|p| p.c.z == 26.0));
            tanks += tank.len();
        }
        assert!((5..40).contains(&tanks), "{tanks}");
    }

    #[test]
    fn faces_at_the_same_height_become_one() {
        let at = |x: f64, z: f64| -> Rings { vec![vec![dvec3(x, 0.0, z), dvec3(x + 5.0, 0.0, z), dvec3(x + 5.0, 8.0, z), dvec3(x, 8.0, z)]] };
        let list = merge(vec![(10.0, at(0.0, 10.0)), (13.0, at(10.0, 13.0)), (10.02, at(5.0, 10.02))]);
        let area = |r: &Rings| normal(&r[0]).length() / 2.0;
        assert_eq!(list.iter().map(|r| area(r).round()).collect::<Vec<_>>(), [80.0, 40.0]);
    }
}
