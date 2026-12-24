//! 部材のパラメータから、仕口（部材どうしの取り合い）を考慮した立体を求める。
//!
//! - RC・鉄骨：柱が優先。梁は柱の面で止まる
//! - 木：梁が優先。管柱は梁の下端で止まり、通し柱（梁より上へ続く柱）では梁が止まる
//! - 小梁は大梁の側面で止まり、梁どうしの角は一方がもう一方を勝たせて隙間なく納める
//! - 壁どうしの角は留め、柱に当たる壁は柱の面で、梁の下の壁は梁の下端で止まる
//!
//! 結果は保存しない。部材を変更したら、近くの部材だけを求め直す。

use crate::asset::{Content, split_key};
use crate::doc::{Align, Body, Change, Data, Element, Fill, Id, Item, Material, Opening, Point, Role, Section, Type};
use crate::geometry::{self, Hole, Kind, P2, PanelBody, Station, solid};
use crate::model::Shape;
use crate::ids::{Build, CellMap, IdMap, IdSet, Selection};
use crate::layers::Layer;
use crate::palette::Skins;
use crate::path::Path;
use crate::roof::Cover;
use crate::scene::{BOX, CATEGORY_SHIFT, HOVERED, Instance, SELECTED, Scene, group_key};
use crate::pool::Source;
use glam::{DMat3, DQuat, DVec2, DVec3, Vec3};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, RwLock};

/// 位置が一致するとみなす誤差（mm）
const EPS: f64 = 1.0;
const CELL: f64 = 2000.0;

/// 仕口を考慮した立体。寸法は m。
#[derive(Clone, Debug)]
pub struct Solid {
    pub center: DVec3,
    pub rot: DQuat,
    pub half: Vec3,
    /// 直方体なら None
    pub params: Option<(Kind, Vec<f32>)>,
    pub net: Net,
}

/// 仕口で切り詰めた後の数量。長さは m、体積は m³、面積は m²（面材だけ）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Net {
    pub length: f64,
    pub volume: f64,
    pub area: f64,
}

/// 部材を平面上の位置から探すための索引
#[derive(Default)]
struct Plan {
    cells: CellMap<Vec<Id>>,
    /// 吸着先になる点のうち、cells では見つからないもの（床の角、階段の端、円弧の中心など）
    spots: CellMap<Vec<Id>>,
    /// 屋根の面と、その平面での範囲
    roofs: IdMap<(DVec2, DVec2)>,
}

fn cell(p: DVec2) -> (i32, i32) {
    ((p.x / CELL).floor() as i32, (p.y / CELL).floor() as i32)
}

fn section_size(e: &Element, data: &Data) -> (f64, f64) {
    data.types.get(&e.ty).map_or((0.0, 0.0), |t| t.section.size())
}

/// 部材の軸が通る区画。断面の幅だけ広めに採る。
fn cells(e: &Element, (w, h): (f64, f64)) -> HashSet<(i32, i32), Build> {
    let mut out = HashSet::default();
    let path = match (&e.body, e.path()) {
        (Body::Member { .. } | Body::Wall { .. } | Body::Curtain { .. }, Some(p)) => p,
        _ => return out,
    };
    let r = w.max(h) + 10.0;
    let len = path.len();
    let n = (len / (CELL / 2.0)).ceil().max(1.0) as i32;
    for i in 0..=n {
        let p = path.point(len * i as f64 / n as f64);
        let (lo, hi) = (cell(p - r), cell(p + r));
        for x in lo.0..=hi.0 {
            out.extend((lo.1..=hi.1).map(|y| (x, y)));
        }
    }
    out
}

/// 部材が占める高さの範囲（mm）。取り合う相手を絞るためのもので、実際より広いことはあっても、狭いことはない。
/// h は断面のせい。
fn span(e: &Element, h: f64, data: &Data) -> (f64, f64) {
    let (a, b, slack) = match &e.body {
        Body::Member { a, b, .. } => {
            let d = data.at(b) - data.at(a);
            let flat = d.truncate().length();
            // 勾配のある部材では、断面を鉛直に測った高さになる（Bar::new と同じ）
            (a, b, if flat < EPS { 0.0 } else { h / (flat / d.length()).max(0.1) })
        }
        Body::Wall { a, top, .. } | Body::Curtain { a, top, .. } => (a, top, 0.0),
        _ => return (f64::MIN, f64::MAX),
    };
    let (a, b) = (data.z(a), data.z(b));
    (a.min(b) - slack - EPS, a.max(b) + slack + EPS)
}

/// 吸着先になる点のある区画
fn spots(e: &Element) -> HashSet<(i32, i32), Build> {
    let mut out: HashSet<(i32, i32), Build> = HashSet::default();
    match &e.body {
        Body::Slab { outline, slope: [0.0, 0.0], .. } => out.extend(outline.iter().map(|p| cell((*p).into()))),
        Body::Stair { a, b, .. } | Body::Shell { a, b, .. } => out.extend([a.xy(), b.xy(), (a.xy() + b.xy()) / 2.0].map(cell)),
        Body::Member { .. } | Body::Wall { .. } | Body::Curtain { .. } => out.extend(e.path().and_then(|p| p.center()).map(cell)),
        _ => {}
    }
    out
}

fn replace(cells: &mut CellMap<Vec<Id>>, id: Id, old: &HashSet<(i32, i32), Build>, new: &HashSet<(i32, i32), Build>) {
    if old == new {
        return;
    }
    for k in old {
        if let Some(v) = cells.get_mut(k) {
            v.retain(|i| *i != id);
        }
    }
    for k in new {
        cells.entry(*k).or_default().push(id);
    }
}

impl Plan {
    fn insert(&mut self, id: Id, e: &Element, data: &Data) {
        for c in cells(e, section_size(e, data)) {
            self.cells.entry(c).or_default().push(id);
        }
        for c in spots(e) {
            self.spots.entry(c).or_default().push(id);
        }
        if let Some(c) = Cover::new(e, data) {
            self.roofs.insert(id, c.bounds());
        }
    }
    /// 線 path の幅 r の範囲に掛かる屋根
    fn covers(&self, path: &Path, r: f64, data: &Data) -> Vec<Cover> {
        let (mut lo, mut hi) = (DVec2::MAX, DVec2::MIN);
        for p in path.points() {
            (lo, hi) = (lo.min(p - r), hi.max(p + r));
        }
        let mut ids: Vec<&Id> = self.roofs.iter().filter(|(_, b)| b.0.cmple(hi).all() && b.1.cmpge(lo).all()).map(|r| r.0).collect();
        ids.sort_unstable();
        ids.into_iter().filter_map(|i| Cover::new(data.elements.get(i)?, data)).collect()
    }
    fn near(&self, p: DVec2) -> &[Id] {
        self.cells.get(&cell(p)).map_or(&[], Vec::as_slice)
    }
}

/// 線材1本を、仕口の計算に使う値へ直したもの
#[derive(Clone, Copy)]
struct Bar {
    id: Id,
    a: DVec3,
    b: DVec3,
    /// 断面の幅とせい（mm）
    w: f64,
    h: f64,
    roll: f64,
    path: Path,
    arch: f64,
    post: bool,
    timber: bool,
    role: Role,
    /// 造作や配管。ほかの部材と取り合わず、描いた長さのままにする。
    loose: bool,
    /// 端点での断面の下端・上端の、基準線からの差
    low: f64,
    high: f64,
}

impl Bar {
    /// 部材のデータから、計算に使う値を求める。線材でなければ None。
    fn new(id: Id, e: &Element, data: &Data) -> Option<Bar> {
        let Body::Member { a, b, roll, align, arch, .. } = &e.body else { return None };
        let t = data.types.get(&e.ty)?;
        let (mut a, mut b) = (data.at(a), data.at(b));
        // 傾いた柱も、柱として梁や壁を止める
        let lean = a.truncate().distance(b.truncate());
        let post = lean < EPS || t.role == Role::Column && lean < (b.z - a.z).abs();
        if post && a.z > b.z {
            std::mem::swap(&mut a, &mut b);
        }
        let (w, h) = t.section.size();
        // 勾配のある部材では、断面を鉛直に測った高さになる
        let cos = (b - a).truncate().length() / (b - a).length().max(1e-9);
        let v = h / cos.max(0.1);
        let (low, high) = match align {
            Align::Top => (-v, 0.0),
            Align::Center => (-v / 2.0, v / 2.0),
            Align::Bottom => (0.0, v),
        };
        let path = Path { a: a.truncate(), b: b.truncate(), theta: e.path()?.theta };
        Some(Bar { id, a, b, w, h, roll: roll.to_radians(), path, arch: *arch, post, timber: t.material == Material::Timber, role: t.role, loose: matches!(t.role, Role::Trim | Role::Pipe), low, high })
    }
    fn level(&self) -> bool {
        !self.post && (self.a.z - self.b.z).abs() < EPS && self.arch == 0.0
    }
    /// 平面での、点 p に近い位置の向き
    fn dir_at(&self, p: DVec2) -> DVec2 {
        self.path.tangent(self.path.nearest(p).1)
    }
    /// 高さ z での柱の芯の位置
    fn axis(&self, z: f64) -> DVec2 {
        let t = (z - self.a.z) / (self.b.z - self.a.z).max(EPS);
        self.a.truncate().lerp(self.b.truncate(), t.clamp(0.0, 1.0))
    }
    /// 高さ z で、点 p から柱の外周まで方向 d に測った距離。p が柱の外なら None。
    fn exit(&self, p: DVec2, d: DVec2, z: f64) -> Option<f64> {
        let r = DVec2::from_angle(-self.roll);
        let (q, d) = (r.rotate(p - self.axis(z)), r.rotate(d));
        let half = DVec2::new(self.w, self.h) / 2.0;
        if q.x.abs() > half.x + EPS || q.y.abs() > half.y + EPS {
            return None;
        }
        let side = |q: f64, d: f64, h: f64| if d.abs() < 1e-9 { f64::MAX } else { (h - q * d.signum()) / d.abs() };
        Some(side(q.x, d.x, half.x).min(side(q.y, d.y, half.y)).max(0.0))
    }
    /// 平面で見て、点 p が軸線上（両端を含む）にあるか。端からの距離の近い方を返す。
    fn passes(&self, p: DVec2, tolerance: f64) -> Option<f64> {
        let (off, t) = self.path.nearest(p);
        (off <= tolerance).then(|| t.min(self.path.len() - t))
    }
}

fn overlap(a: (f64, f64), b: (f64, f64)) -> bool {
    a.0 < b.1 - EPS && b.0 < a.1 - EPS
}

/// 部材どうしの取り合いを計算する。
/// 多くの部材を続けて求めるときは prepared、1つか数個だけなら new で作る。
pub struct Joiner<'a> {
    data: &'a Data,
    plan: &'a Plan,
    /// 先に求めておいた線材。多くの部材を求め直すとき、隣の部材から何度も使われるので、計算を1回で済ませる。
    ready: Option<Ready>,
}

/// 先に求めた線材と、番号から引く表
struct Ready {
    bars: Vec<Bar>,
    /// 番号から bars の位置を引く表。なければ u32::MAX。
    at: Vec<u32>,
    /// Plan の区画ごとの部材を、高さの範囲と一緒に1列に並べたものと、区画から引く範囲。
    /// 高層の建物では、同じ区画に全階の部材が入る。高さが合わない部材を、中身を読まずに飛ばすために使う。
    /// 区画の中では低い順に並べ、高さで二分探索する。
    rows: Vec<Row>,
    cells: CellMap<Rows>,
}

/// 1つの区画の、rows の中の範囲と、いちばん高い部材の高さ
struct Rows {
    first: u32,
    end: u32,
    tall: f32,
}

/// 区画に入っている部材1つ。高さの単位は mm。
#[derive(Clone, Copy)]
struct Row {
    lo: f32,
    hi: f32,
    id: Id,
}

impl Ready {
    fn get(&self, id: Id) -> Option<Bar> {
        self.bars.get(*self.at.get(id as usize)? as usize).copied()
    }
}

impl<'a> Joiner<'a> {
    fn new(data: &'a Data, plan: &'a Plan) -> Self {
        Joiner { data, plan, ready: None }
    }

    /// すべての線材を先に求めておく
    fn prepared(data: &'a Data, plan: &'a Plan) -> Self {
        // 必要な分だけを1度に確保し、少しずつ求めて詰める。伸ばしながら確保すると、使い終わった領域が残りやすい。
        // 続けて作った部材は近くにあることが多いので、番号の順に並べて、隣の部材を読むときのキャッシュミスを減らす。
        let mut list: Vec<(&Id, &Element)> = data.elements.iter().filter(|(_, e)| matches!(e.body, Body::Member { .. })).collect();
        list.par_sort_unstable_by_key(|e| e.0);
        let mut bars: Vec<Bar> = Vec::with_capacity(list.len());
        for part in list.chunks(1 << 13) {
            bars.extend(part.par_iter().filter_map(|(i, e)| Bar::new(**i, e, data)).collect::<Vec<_>>());
        }
        let mut at = vec![u32::MAX; bars.iter().map(|b| b.id as usize + 1).max().unwrap_or(0)];
        for (k, b) in bars.iter().enumerate() {
            at[b.id as usize] = k as u32;
        }
        let top = data.elements.keys().max().map_or(0, |i| *i as usize + 1);
        let mut spans = vec![(f32::MIN, f32::MAX); top];
        let list: Vec<(&Id, &Element)> = data.elements.iter().collect();
        for part in list.chunks(1 << 14) {
            // f32 に丸めても範囲が狭くならないよう、EPS だけ広げる
            let found: Vec<(f32, f32)> = part.par_iter().map(|(_, e)| span(e, section_size(e, data).1, data)).map(|(lo, hi)| ((lo - EPS) as f32, (hi + EPS) as f32)).collect();
            for ((id, _), s) in part.iter().zip(found) {
                spans[**id as usize] = s;
            }
        }
        let mut rows: Vec<Row> = Vec::with_capacity(plan.cells.values().map(Vec::len).sum());
        let cells = plan
            .cells
            .iter()
            .map(|(k, ids)| {
                let first = rows.len();
                rows.extend(ids.iter().map(|id| spans.get(*id as usize).map_or(Row { lo: f32::MIN, hi: f32::MAX, id: *id }, |s| Row { lo: s.0, hi: s.1, id: *id })));
                let part = &mut rows[first..];
                part.sort_by(|a, b| a.lo.total_cmp(&b.lo));
                let tall = part.iter().map(|r| r.hi - r.lo).fold(0.0, f32::max);
                (*k, Rows { first: first as u32, end: rows.len() as u32, tall })
            })
            .collect();
        Joiner { data, plan, ready: Some(Ready { bars, at, rows, cells }) }
    }

    fn bar(&self, id: Id) -> Option<Bar> {
        match &self.ready {
            Some(r) => r.get(id),
            None => Bar::new(id, self.data.elements.get(&id)?, self.data),
        }
    }

    /// 点 p の近くを通り、高さの範囲 z に掛かる部材。少し外れたものも含む。
    fn near(&self, p: DVec2, except: Id, z: (f64, f64)) -> impl Iterator<Item = Id> {
        let (lo, hi) = (z.0 as f32, z.1 as f32);
        let (rows, ids) = match &self.ready {
            Some(r) => (r.cells.get(&cell(p)).map_or(&[][..], |c| {
                let rows = &r.rows[c.first as usize..c.end as usize];
                // いちばん高い部材でも届かない低さのものと、hi より上から始まるものを除く
                &rows[rows.partition_point(|r| r.lo < lo - c.tall)..rows.partition_point(|r| r.lo <= hi)]
            }), &[][..]),
            None => (&[][..], self.plan.near(p)),
        };
        let ready = rows.iter().filter(move |r| r.hi >= lo).map(|r| r.id);
        let other = ids.iter().copied().filter(move |i| {
            self.data.elements.get(i).is_some_and(|e| {
                let s = span(e, section_size(e, self.data).1, self.data);
                s.0 <= z.1 && s.1 >= z.0
            })
        });
        ready.chain(other).filter(move |i| *i != except)
    }

    /// near のうち、ほかの部材と取り合う線材
    fn bars(&self, p: DVec2, except: Id, z: (f64, f64)) -> impl Iterator<Item = Bar> {
        self.near(p, except, z).filter_map(|i| self.bar(i)).filter(|b| !b.loose)
    }

    /// 線材の端を詰める長さ（負なら伸ばす）。end は端の位置、dir は部材の内側へ向かう向き。
    fn trim(&self, m: &Bar, end: DVec3, dir: DVec2) -> f64 {
        if m.loose {
            return 0.0;
        }
        let p = end.truncate();
        let z = (end.z + m.low, end.z + m.high);
        let mut cut = 0f64;
        let mut others = vec![];
        for o in self.bars(p, m.id, z) {
            if o.post {
                let (bottom, top) = (o.a.z, o.b.z);
                if !overlap(z, (bottom, top)) || o.role == Role::Stud {
                    continue;
                }
                // 木の管柱は梁の下端で止まるので、梁は止めない
                if m.timber && o.timber && m.role != Role::Brace && (top <= z.1 + EPS || bottom > z.0 + EPS) {
                    continue;
                }
                if let Some(d) = o.exit(p, dir, end.z) {
                    cut = cut.max(d);
                }
            } else if m.level() && o.level() && overlap(z, (o.a.z + o.low, o.a.z + o.high)) && o.path.nearest(p).0 <= EPS {
                others.push(o);
            }
        }
        if cut > 0.0 || !m.level() {
            return cut;
        }
        // 相手が途中を通り抜けていれば、その側面で止める
        for o in &others {
            let sin = o.dir_at(p).perp_dot(dir).abs();
            if sin > 0.05 && o.passes(p, EPS).is_some_and(|t| t > o.w / 2.0 + EPS) {
                cut = cut.max(o.w / 2.0 / sin);
            }
        }
        if cut > 0.0 {
            return cut;
        }
        // 同じ点で終わる梁どうし。outward は p から離れる向き。
        let ends: Vec<(DVec2, &Bar)> = others
            .iter()
            .filter_map(|o| {
                let (a, b) = (o.a.truncate(), o.b.truncate());
                let (d0, d1) = (o.path.tangent(0.0), o.path.tangent(o.path.len()));
                if a.distance(p) < EPS { Some((d0, o)) } else if b.distance(p) < EPS { Some((-d1, o)) } else { None }
            })
            .collect();
        let straight = |d: DVec2, id: Id| {
            dir.dot(d) < -0.999 && id != m.id || ends.iter().any(|(e, o)| o.id != id && e.dot(d) < -0.999)
        };
        let crossing: Vec<_> = ends.iter().filter(|(d, _)| d.perp_dot(dir).abs() > 0.05).collect();
        let mine = straight(dir, m.id);
        let paired: Vec<_> = crossing.iter().filter(|(d, o)| straight(*d, o.id)).collect();
        let reach = |(d, o): &(DVec2, &Bar)| o.w / 2.0 / d.perp_dot(dir).abs();
        // せいの大きい方、同じなら先に置いた方が勝つ
        let wins = |o: &Bar| (m.h, std::cmp::Reverse(m.id)) > (o.h, std::cmp::Reverse(o.id));
        if mine {
            // 一直線に続く相手がいる。交わる組がなければ、そのまま突き付ける
            paired.iter().filter(|c| !wins(c.1)).map(|c| reach(c)).fold(0.0, f64::max)
        } else if !paired.is_empty() {
            paired.iter().map(|c| reach(c)).fold(0.0, f64::max)
        } else if crossing.iter().all(|c| wins(c.1)) {
            -crossing.iter().map(|c| reach(c)).fold(0.0, f64::max)
        } else {
            crossing.iter().map(|c| reach(c)).fold(0.0, f64::max)
        }
    }

    /// 木の柱の上下を、梁や土台に当たる位置で止める
    fn post_range(&self, m: &Bar) -> (f64, f64) {
        let (mut lo, mut hi) = (m.a.z, m.b.z);
        if !m.timber || m.loose {
            return (lo, hi);
        }
        let p = m.a.truncate();
        for o in self.bars(p, m.id, (lo, hi)).filter(|o| o.timber && o.level() && o.role != Role::Brace) {
            if o.passes(p, EPS + if m.role == Role::Stud { 0.0 } else { m.w.min(m.h) / 4.0 }).is_none() {
                continue;
            }
            let (bottom, top) = (o.a.z + o.low, o.a.z + o.high);
            if top >= m.b.z - EPS && bottom < m.b.z - EPS && bottom > m.a.z + EPS {
                hi = hi.min(bottom);
            }
            if bottom <= m.a.z + EPS && top > m.a.z + EPS && top < m.b.z - EPS {
                lo = lo.max(top);
            }
        }
        (lo, hi.max(lo + EPS))
    }

    /// 壁の端の処理。dir は壁の内側へ向かう向き、left は壁の左向き。
    /// k は高さあたりの左へのずれ、thick は水平に測った厚さ。
    fn wall_end(&self, id: Id, p: DVec2, dir: DVec2, left: DVec2, z: (f64, f64), k: f64, thick: f64) -> WallEnd {
        let end = |cut: f64, shear: f64| WallEnd { cut, shear, slant: 0.0 };
        let ahead = DVec2::new(left.y, -left.x);
        for o in self.bars(p, id, z).filter(|o| o.post && o.role == Role::Column && overlap(z, (o.a.z, o.b.z))) {
            if let Some(d) = o.exit(p, dir, z.0) {
                return end(d, 0.0);
            }
        }
        // 傾いた壁が関わる端。高さごとに、2枚の芯（相手の側面で止まるなら、その面）の線の交点へ寄せる。
        // d は相手の進む向き、m は相手の高さあたりのずれ、base は相手の下端、
        // slide は、この壁の左へ1進むとき、相手の線も左へいくつ進むか。
        let lean = |cut: f64, d: DVec2, m: f64, base: f64, slide: f64| {
            let det = ahead.perp_dot(d);
            let meet = |own: f64, other: f64| (d.perp() * other - left * own).perp_dot(d) / det;
            let shift = meet(0.0, m * (z.0 - base));
            WallEnd { cut: cut + shift * ahead.dot(dir), shear: meet(1.0, slide).clamp(-3.0, 3.0), slant: meet(k, m).clamp(-5.0, 5.0) }
        };
        let mut corner = vec![];
        for o in self.near(p, id, z) {
            let Some(e) = self.data.elements.get(&o) else { continue };
            let (Body::Wall { a, b, top, .. } | Body::Curtain { a, b, top, .. }, Some(t)) = (&e.body, self.data.types.get(&e.ty)) else { continue };
            let Some(path) = e.path() else { continue };
            if !overlap(z, (self.data.z(a), self.data.z(top))) {
                continue;
            }
            let (a, b) = (a.xy(), b.xy());
            let (off, at) = path.nearest(p);
            let d = path.tangent(at);
            let sin = d.perp_dot(dir).abs();
            if sin < 0.05 {
                continue;
            }
            // カーテンウォールの厚さは、方立の見込み（断面のせい）
            let size = t.section.size();
            let m = e.lean();
            let wide = (if t.role == Role::Curtain { size.1 } else { size.0 }) * m.hypot(1.0);
            let base = e.points().first().map_or(z.0, |p| self.data.z(p));
            if a.distance(p) < EPS {
                corner.push((d, d, m, base, wide));
            } else if b.distance(p) < EPS {
                corner.push((-d, d, m, base, wide));
            } else if off < EPS {
                let cut = wide / 2.0 / sin;
                return if k == 0.0 && m == 0.0 { end(cut, 0.0) } else { lean(cut, d, m, base, 0.0) };
            }
        }
        match corner[..] {
            // 2枚だけの角は、二等分線で留めにする
            [(o, _, 0.0, ..)] if k == 0.0 => {
                let e = (dir + o).normalize_or_zero();
                let (along, across) = (e.dot(ahead), e.dot(left));
                end(0.0, if across.abs() < 1e-6 { 0.0 } else { (along / across).clamp(-3.0, 3.0) })
            }
            // 傾きが違うと水平に測った厚さも違うので、内側の面どうし、外側の面どうしが出会う向きに切る
            [(o, d, m, base, wide)] => {
                let same = (left.dot(o) * d.perp().dot(dir)).signum();
                lean(0.0, d, m, base, same * wide / thick.max(1.0))
            }
            _ => end(0.0, 0.0),
        }
    }

    /// 壁の両端と上端を、柱・梁・ほかの壁に合わせる
    /// k は高さあたりの左へのずれ、thick は水平に測った厚さ。
    fn wall_line(&self, id: Id, path: Path, (z0, mut z1): (f64, f64), under_beams: bool, k: f64, thick: f64) -> Option<WallLine> {
        let len = path.len();
        if len < EPS || z1 - z0 < EPS {
            return None;
        }
        // 梁の下で止めるかは、壁の上端の位置で決める
        let mid = path.point(len / 2.0) + path.tangent(len / 2.0).perp() * k * (z1 - z0);
        for o in self.bars(mid, id, (z0, z1)).filter(|o| under_beams && o.level() && o.role != Role::Footing) {
            let (bottom, up) = (o.a.z + o.low, o.a.z + o.high);
            if o.dir_at(mid).perp_dot(path.tangent(len / 2.0)).abs() < 0.01
                && o.passes(mid, o.w / 2.0 + EPS).is_some()
                && up >= z1 - EPS && bottom < z1 && bottom > z0 + EPS
            {
                z1 = bottom;
            }
        }
        let (d0, d1) = (path.tangent(0.0), path.tangent(len));
        let p = self.wall_end(id, path.a, d0, d0.perp(), (z0, z1), k, thick);
        let q = self.wall_end(id, path.b, -d1, d1.perp(), (z0, z1), k, thick);
        // 円弧の壁は、上へ行っても長さを変えられない
        let slant = if path.theta == 0.0 { [p.slant, q.slant] } else { [0.0; 2] };
        let (l0, l1) = (p.cut, len - q.cut);
        let short = l1 - l0 + (slant[1] - slant[0]) * (z1 - z0);
        (l1 - l0 > EPS && short > EPS).then_some(WallLine { path, l0, l1, z0, z1, shear: [p.shear, q.shear], slant })
    }

    pub fn solid(&self, id: Id, e: &Element) -> Option<Solid> {
        self.slice(id, e, None)
    }

    /// slice があれば、厚さのうち (手前までの厚さ, 層の厚さ) の部分だけの立体。
    /// 壁では右の面から、床と屋根では上の面から数える。
    fn slice(&self, id: Id, e: &Element, slice: Option<(f64, f64)>) -> Option<Solid> {
        let ty = self.data.types.get(&e.ty)?;
        match &e.body {
            Body::Member { .. } => {
                let ready = self.ready.as_ref().and_then(|r| r.get(id));
                self.member(&ready.or_else(|| Bar::new(id, e, self.data))?, &ty.section)
            },
            Body::Wall { a, top, offset, openings, attach, .. } => {
                // 傾いた壁の厚さと芯ずれは壁に直角に測り、水平な長さに直して使う
                let (k, thin) = (e.lean(), ty.section.size().0);
                let wide = k.hypot(1.0);
                let full = thin * wide;
                let (offset, t) = slice.map_or((offset * wide, full), |(from, t)| ((offset - thin / 2.0 + from + t / 2.0) * wide, t * wide));
                let offset = &offset;
                let path = e.path()?;
                let covers = if *attach { self.plan.covers(&path, full + offset.abs(), self.data) } else { vec![] };
                let z = (self.data.z(a), self.data.z(top));
                let w = self.wall_line(id, path, z, covers.is_empty(), k, full)?;
                if !covers.is_empty() {
                    return WallLine { slant: [0.0; 2], ..w }.under(&covers, *offset, t, openings, slice.is_some());
                }
                let (l, h) = (w.l1 - w.l0, w.z1 - w.z0);
                // 開口は壁の中に収まる分だけを切り抜く。重なる開口は後のものを無視する。
                let mut holes: Vec<(f64, f64, f64, f64, Fill, u8)> = openings
                    .iter()
                    .map(|o| (o.at.max(w.l0 + 1.0), o.sill.max(0.0), (o.at + o.w).min(w.l1 - 1.0), (o.sill + o.h).min(h - 1.0), if slice.is_some() { Fill::Open } else { o.fill }, o.flip))
                    .filter(|o| o.2 - o.0 > EPS && o.3 - o.1 > EPS)
                    .collect();
                holes.sort_by(|a, b| a.0.total_cmp(&b.0));
                holes.dedup_by(|b, a| b.0 < a.2 + 1.0 && b.1 < a.3 + 1.0 && a.1 < b.3 + 1.0);
                // 長さは高さの中央で測る。面積は壁の面に沿って測る。
                let mean = l + (w.slant[1] - w.slant[0]) * h / 2.0;
                let face = (mean * h - holes.iter().map(|o| (o.2 - o.0) * (o.3 - o.1)).sum::<f64>()) / 1e6;
                let net = Net { length: mean / 1000.0, volume: face * t / 1000.0, area: face * wide };
                let upright = k == 0.0 && w.slant == [0.0; 2];
                if upright && holes.is_empty() && w.path.theta == 0.0 && w.shear == [0.0; 2] {
                    let dir = w.path.tangent(0.0);
                    let mid = w.path.point((w.l0 + w.l1) / 2.0) + dir.perp() * *offset;
                    return Some(Solid {
                        center: mid.extend((w.z0 + w.z1) / 2.0) / 1000.0,
                        rot: DQuat::from_rotation_z(dir.to_angle()),
                        half: (DVec3::new(l, t, h) / 2000.0).as_vec3(),
                        params: None,
                        net,
                    });
                }
                let m = |v: f64| (v / 1000.0) as f32;
                let holes = holes.iter().map(|o| Hole { s0: m(o.0), z0: m(o.1), s1: m(o.2), z1: m(o.3), fill: o.4 as u8, flip: o.5 }).collect();
                let body = if upright { PanelBody::Wall(holes) } else { PanelBody::Lean(holes, [k, w.slant[0], w.slant[1]].map(|v| v as f32)) };
                Some(w.solid(*offset, t, &body, net))
            }
            Body::Curtain { a, top, offset, u, v, .. } => {
                let (face, depth) = ty.section.size();
                let w = self.wall_line(id, e.path()?, (self.data.z(a), self.data.z(top)), true, 0.0, depth)?;
                let (l, h) = ((w.l1 - w.l0) / 1000.0, (w.z1 - w.z0) / 1000.0);
                let m = |v: f64| (v / 1000.0) as f32;
                let body = PanelBody::Curtain { u: m(u.max(100.0)), v: m(v.max(100.0)), face: m(face), depth: m(depth), frame: ty.finish.min(4), glass: ty.inner.min(3) };
                Some(w.solid(*offset, depth, &body, Net { length: l, volume: 0.0, area: l * h }))
            }
            Body::Railing { a, b, style, .. } => {
                let (thick, height) = ty.section.size();
                let (pa, pb, path) = (self.data.at(a), self.data.at(b), e.path()?);
                let len = path.len();
                if len < 50.0 {
                    return None;
                }
                let line = WallLine { path, l0: 0.0, l1: len, z0: pa.z, z1: pa.z + height, shear: [0.0; 2], slant: [0.0; 2] };
                let grade = ((pb.z - pa.z) / len) as f32;
                let net = Net { length: len * (1.0 + (grade as f64).powi(2)).sqrt() / 1000.0, ..Net::default() };
                Some(line.solid(0.0, thick, &PanelBody::Rail { style: *style, grade }, net))
            }
            Body::Object { at, angle, flip } => {
                let (Section::Block { w, d, h }, Some(part)) = (ty.section, ty.part) else { return None };
                let half = (DVec3::new(w, d, h) / 2000.0).as_vec3();
                Some(Solid {
                    center: (self.data.at(at) + DVec3::Z * h / 2.0) / 1000.0,
                    rot: DQuat::from_rotation_z(angle.to_radians()),
                    half,
                    params: Some((Kind::Part, vec![half.x * 2.0, half.y * 2.0, half.z * 2.0, part as u8 as f32, *flip as u8 as f32])),
                    net: Net::default(),
                })
            }
            Body::Mesh { at, angle, flip, shape, cuts } => {
                let Content::Shape(m) = &self.data.assets.get(shape)?.content else { return None };
                let half = crate::carve::reach(m.half(), cuts);
                let mut p = (half * 2.0).to_array().to_vec();
                p.extend(split_key(m.key()));
                p.push(*flip as u8 as f32);
                p.extend(crate::carve::recipe(cuts));
                Some(Solid {
                    center: self.data.at(at) / 1000.0,
                    rot: DQuat::from_rotation_z(angle.to_radians()),
                    half,
                    params: Some((Kind::Mesh, p)),
                    net: Net::default(),
                })
            }
            Body::Spiral { at, top, radius, start, turn } => {
                let (z0, z1) = (self.data.z(at), self.data.z(top));
                let (h, r) = ((z1 - z0) / 1000.0, radius / 1000.0);
                if h < 0.1 || r < 0.3 {
                    return None;
                }
                let n = (h / 0.2).ceil();
                // 手すりは最上段より上に出るので、範囲を上下に広げておく
                let size = [r * 2.0, r * 2.0, h + 1.9];
                let p = [r, 0.08, h, n, start.to_radians(), turn.to_radians()];
                Some(Solid {
                    center: at.xy().extend((z0 + z1) / 2.0) / 1000.0,
                    rot: DQuat::IDENTITY,
                    half: (DVec3::from(size) / 2.0).as_vec3(),
                    params: Some((Kind::Spiral, size.iter().chain(&p).map(|v| *v as f32).collect())),
                    net: Net { length: r * turn.to_radians().abs(), ..Net::default() },
                })
            }
            Body::Shell { a, b, width, arch } => {
                let (a, b, t) = (self.data.at(a), self.data.at(b), ty.section.size().0);
                let path = Path::new(a.truncate(), b.truncate(), 0.0);
                if path.chord() < EPS || *width < EPS {
                    return None;
                }
                let (w, h) = ((width / 2000.0) as f32, (t / 2000.0) as f32);
                let ring = vec![[-w, -h], [w, -h], [w, h], [-w, h]];
                let s = sweep(&path, (a.z, b.z), *arch, (0.0, path.len()), t / 2.0, 0.0, &[ring])?;
                let area = s.net.length * width / 1000.0;
                Some(Solid { net: Net { volume: area * t / 1000.0, area, ..s.net }, ..s })
            }
            Body::Slab { at, outline, holes, slope } => {
                let (from, t) = slice.unwrap_or((0.0, ty.section.size().0));
                let area = |r: &[[f64; 2]]| {
                    (0..r.len()).map(|i| DVec2::from(r[i]).perp_dot(r[(i + 1) % r.len()].into())).sum::<f64>().abs() / 2.0
                };
                if outline.len() < 3 || area(outline) < EPS {
                    return None;
                }
                let (lo, hi) = outline.iter().fold((DVec2::MAX, DVec2::MIN), |(l, h), p| (l.min((*p).into()), h.max((*p).into())));
                let mid = (lo + hi) / 2.0;
                let slope = DVec2::from(*slope);
                // 厚さは面に直角に測る
                let steep = (1.0 + slope.length_squared()).sqrt();
                let tv = t * steep;
                let z = self.data.z(at) + slope.dot(mid - at.xy()) - from * steep - tv / 2.0;
                let net = area(outline) - holes.iter().map(|h| area(h)).sum::<f64>();
                let mut s = Solid {
                    center: mid.extend(z) / 1000.0,
                    rot: DQuat::IDENTITY,
                    half: (((hi - lo) / 2.0).extend(tv / 2.0) / 1000.0).as_vec3(),
                    params: None,
                    // 面積は勾配に沿って測る
                    net: Net { length: 0.0, volume: net * tv / 1e9, area: net * tv / t / 1e6 },
                };
                let full = (hi - lo).x * (hi - lo).y;
                if holes.is_empty() && slope == DVec2::ZERO && (net - full).abs() < EPS {
                    return Some(s);
                }
                let ring = |r: &Vec<[f64; 2]>| -> Vec<P2> {
                    r.iter().map(|p| ((DVec2::from(*p) - mid) / 1000.0).as_vec2().into()).collect()
                };
                let rings: Vec<_> = std::iter::once(outline).chain(holes).map(ring).collect();
                s.set(solid(2, (tv / 2000.0) as f32, slope.x as f32, slope.y as f32, &rings));
                Some(s)
            }
            Body::Stair { a, b, width } => {
                let (pa, pb) = (self.data.at(a), self.data.at(b));
                let (run, rise) = ((pb - pa).truncate().length(), pb.z - pa.z);
                if run < EPS || rise < EPS {
                    return None;
                }
                // 蹴上げは200mm以下にする
                let n = (rise / 200.0).ceil().max(1.0);
                let (tread, riser) = (run / n, rise / n);
                let waist = ty.section.size().0 / (tread / (tread * tread + riser * riser).sqrt());
                let mut ring = vec![[0.0, 0.0]];
                for i in 0..n as i32 {
                    let i = i as f64;
                    ring.extend([[i * tread, (i + 1.0) * riser], [(i + 1.0) * tread, (i + 1.0) * riser]]);
                }
                ring.extend([[run, (rise - waist).max(1.0)], [(waist * tread / riser).min(run - 1.0), 0.0]]);
                let ring: Vec<P2> = ring.iter().map(|p| [((p[0] - run / 2.0) / 1000.0) as f32, ((p[1] - rise / 2.0) / 1000.0) as f32]).collect();
                let volume = geometry::area2(&ring).abs() as f64 / 2.0 * width / 1000.0;
                let mut s = Solid {
                    center: (pa + pb) / 2000.0,
                    rot: DQuat::from_rotation_z((pb - pa).truncate().to_angle()),
                    half: Vec3::ZERO,
                    params: None,
                    net: Net { length: run / 1000.0, volume, area: 0.0 },
                };
                s.set(solid(1, (width / 2000.0) as f32, 0.0, 0.0, &[ring]));
                Some(s)
            }
        }
    }

    /// 線材の立体：両端を相手に合わせて詰め、断面を軸に沿って押し出す
    fn member(&self, m: &Bar, section: &Section) -> Option<Solid> {
        let (mut a, mut b) = (m.a, m.b);
        let mut shear = 0.0;
        let rot;
        if m.post && a.truncate().distance(b.truncate()) >= EPS {
            // 傾いた柱は、上下の端を水平に切る
            let turn = DQuat::from_rotation_z(m.roll);
            let (side, up) = ((turn * DVec3::X).as_vec3(), (turn * DVec3::Y).as_vec3());
            let list = [DVec3::ZERO, b - a].map(|p| Station { at: (p / 1000.0).as_vec3(), side, up });
            let (params, shift) = geometry::sweep(&list, &section_rings(section, m.w, m.h));
            return Some(Solid {
                center: a / 1000.0 + shift.as_dvec3(),
                rot: DQuat::IDENTITY,
                half: geometry::half_size(&params),
                params: Some((Kind::Sweep, params)),
                net: Net { length: a.distance(b) / 1000.0, volume: section.area() / 1e6 * (b.z - a.z) / 1000.0, area: 0.0 },
            });
        }
        if m.post {
            (a.z, b.z) = self.post_range(m);
            // 部材のx軸を上、断面の幅をx方向、せいをy方向に向ける
            rot = DQuat::from_rotation_z(m.roll) * DQuat::from_mat3(&DMat3::from_cols(DVec3::Z, DVec3::X, DVec3::Y));
        } else {
            let (t0, t1) = (m.path.tangent(0.0), m.path.tangent(m.path.len()));
            if m.path.theta != 0.0 || m.arch != 0.0 {
                let len = m.path.len();
                let range = (self.trim(m, m.a, t0), len - self.trim(m, m.b, -t1));
                let offset = (m.low + m.high).signum() * if m.low + m.high == 0.0 { 0.0 } else { m.h / 2.0 };
                let rings = section_rings(section, m.w, m.h);
                let s = sweep(&m.path, (a.z, b.z), m.arch, range, offset, m.roll, &rings)?;
                return Some(Solid { net: Net { volume: section.area() / 1e6 * s.net.length, ..s.net }, ..s });
            }
            let d2 = t0;
            let d = (b - a).normalize();
            let k = d / d.truncate().length();
            a += k * self.trim(m, m.a, d2);
            b -= k * self.trim(m, m.b, -d2);
            if (b - a).dot(d) < EPS {
                return None;
            }
            let side = DVec3::Z.cross(d).normalize();
            let up = d.cross(side);
            let up = DQuat::from_axis_angle(d, m.roll) * up;
            let side = up.cross(d);
            let offset = (m.low + m.high) / 2.0;
            // 基準線から断面の中心までは鉛直に測る
            a.z += offset;
            b.z += offset;
            rot = DQuat::from_mat3(&DMat3::from_cols(d, side, up));
            // 勾配のある部材の両端は鉛直に切る
            shear = if m.roll == 0.0 { d.z / d.truncate().length() } else { 0.0 };
            if shear.abs() < 1e-6 {
                shear = 0.0;
            }
        }
        let length = a.distance(b) / 1000.0;
        if length < 1e-3 {
            return None;
        }
        let (w, h) = ((m.w / 2000.0) as f32, (m.h / 2000.0) as f32);
        let mut s = Solid {
            center: (a + b) / 2000.0,
            rot: rot.normalize(),
            half: Vec3::new(length as f32 / 2.0, w, h),
            params: None,
            net: Net { length, volume: section.area() / 1e6 * length, area: 0.0 },
        };
        if shear == 0.0 && matches!(section, Section::Rect { .. } | Section::Plate { .. }) {
            return Some(s);
        }
        let rings = section_rings(section, m.w, m.h);
        s.set(solid(0, length as f32 / 2.0, shear as f32, shear as f32, &rings));
        Some(s)
    }
}

impl Solid {
    fn set(&mut self, params: Vec<f32>) {
        self.half = geometry::half_size(&params);
        self.params = Some((Kind::Solid, params));
    }
}

/// 断面の輪郭（m）。1つ目が外周、2つ目が中空の内側。
pub fn section_rings(section: &Section, w: f64, h: f64) -> Vec<Vec<P2>> {
    let (w, h) = ((w / 2000.0) as f32, (h / 2000.0) as f32);
    let m = |v: f64| (v / 1000.0) as f32;
    let rect = |w: f32, h: f32| vec![[-w, -h], [w, -h], [w, h], [-w, h]];
    let circle = |r: f32| -> Vec<P2> {
        (0..32).map(|i| (i as f32 / 32.0 * std::f32::consts::TAU).sin_cos()).map(|(s, c)| [r * c, r * s]).collect()
    };
    match *section {
        Section::Rect { .. } | Section::Plate { .. } | Section::Block { .. } => vec![rect(w, h)],
        Section::H { tw, tf, .. } => {
            let (t, f) = (m(tw) / 2.0, h - m(tf));
            vec![vec![
                [-w, -h], [w, -h], [w, -f], [t, -f], [t, f], [w, f],
                [w, h], [-w, h], [-w, f], [-t, f], [-t, -f], [-w, -f],
            ]]
        }
        Section::Angle { t, .. } => vec![vec![[-w, -h], [w, -h], [w, -h + m(t)], [-w + m(t), -h + m(t)], [-w + m(t), h], [-w, h]]],
        Section::Channel { tw, tf, .. } => {
            let (t, f) = (-w + m(tw), h - m(tf));
            vec![vec![[-w, -h], [w, -h], [w, -f], [t, -f], [t, f], [w, f], [w, h], [-w, h]]]
        }
        Section::Lip { c, t, .. } => {
            let (c, t) = (m(c), m(t));
            vec![vec![
                [-w, -h], [w, -h], [w, -h + c], [w - t, -h + c], [w - t, -h + t], [-w + t, -h + t],
                [-w + t, h - t], [w - t, h - t], [w - t, h - c], [w, h - c], [w, h], [-w, h],
            ]]
        }
        Section::Tee { tw, tf, .. } => {
            let (t, f) = (m(tw) / 2.0, h - m(tf));
            vec![vec![[-t, -h], [t, -h], [t, f], [w, f], [w, h], [-w, h], [-w, f], [-t, f]]]
        }
        Section::Gutter { t, .. } => {
            // 円の中心は、上端の線の上にある
            let arc = |r: f32| (0..=16).map(move |i| (i as f32 / 16.0 * std::f32::consts::PI).sin_cos()).map(move |(s, c)| [-r * c, h - r * s]);
            let inner: Vec<P2> = arc(w - m(t)).collect();
            vec![arc(w).chain(inner.into_iter().rev()).collect()]
        }
        Section::Tube { t, .. } => vec![rect(w, h), rect(w - m(t), h - m(t))],
        Section::Round { t: 0.0, .. } => vec![circle(w)],
        Section::Round { t, .. } => vec![circle(w), circle(w - m(t))],
    }
}

/// 芯の線 path と、両端の高さ z、鉛直面での反り arch に沿って断面を動かす。
/// range は使う範囲（始点からの長さ）、offset は芯から断面の中心までの距離。
fn sweep(path: &Path, z: (f64, f64), arch: f64, range: (f64, f64), offset: f64, roll: f64, rings: &[Vec<P2>]) -> Option<Solid> {
    let len = path.len();
    let (s0, s1) = range;
    if s1 - s0 < EPS {
        return None;
    }
    // 鉛直面での円弧も Path で表す。x が芯の長さ、y が高さで、上に反るとき bulge は負になる。
    let profile = Path::new(DVec2::ZERO, DVec2::new(len, 0.0), -arch);
    let total = profile.len();
    // 芯の長さ s に対応する、円弧上の位置を求める
    let locate = |s: f64| match profile.center() {
        None => s,
        Some(c) => {
            let r = profile.a.distance(c);
            let half = profile.theta.abs() / 2.0;
            (((s - len / 2.0) / r).clamp(-1.0, 1.0).asin() + half) * r
        }
    };
    let (t0, t1) = (locate(s0), locate(s1));
    let n = path.segments().max(profile.segments());
    let frame = DVec2::from_angle(-(path.b - path.a).to_angle());
    let grade = (z.1 - z.0) / len;
    let at = |t: f64| {
        let q = profile.point(t.clamp(0.0, total));
        let s = q.x.clamp(0.0, len);
        let p = frame.rotate(path.point(s) - path.a);
        let slope = profile.tangent(t);
        let d2 = frame.rotate(path.tangent(s));
        let d = (d2 * slope.x).extend(slope.y + grade * slope.x).normalize();
        let side = d2.perp().extend(0.0);
        let up = d.cross(side);
        let turn = DQuat::from_axis_angle(d, roll);
        let (side, up) = (turn * side, turn * up);
        // 反りの向きにかかわらず、上端・下端の基準は断面の上下に合わせる
        (p.extend(q.y + grade * s) + d.cross(d2.perp().extend(0.0)) * offset, side, up)
    };
    let stations: Vec<(DVec3, DVec3, DVec3)> = (0..=n).map(|i| at(t0 + (t1 - t0) * i as f64 / n as f64)).collect();
    let length = stations.windows(2).map(|w| w[0].0.distance(w[1].0)).sum::<f64>() / 1000.0;
    let list: Vec<Station> = stations
        .iter()
        .map(|(p, side, up)| Station { at: (*p / 1000.0).as_vec3(), side: side.as_vec3(), up: up.as_vec3() })
        .collect();
    let (params, shift) = geometry::sweep(&list, rings);
    let rot = DQuat::from_rotation_z((path.b - path.a).to_angle());
    Some(Solid {
        center: path.a.extend(z.0) / 1000.0 + rot * shift.as_dvec3(),
        rot,
        half: geometry::half_size(&params),
        params: Some((Kind::Sweep, params)),
        net: Net { length, volume: 0.0, area: 0.0 },
    })
}

/// 壁の端の処理
struct WallEnd {
    /// 下端で詰める長さ
    cut: f64,
    /// 留めの傾き：左へ進むときの、進む向きへのずれ
    shear: f64,
    /// 上へ進むときの、進む向きへのずれ
    slant: f64,
}

/// 取り合いを考慮した壁の範囲
struct WallLine {
    path: Path,
    /// 始点から測った、使う範囲
    l0: f64,
    l1: f64,
    z0: f64,
    z1: f64,
    /// 両端の留めの傾き
    shear: [f64; 2],
    /// 両端の、高さあたりの進む向きへのずれ
    slant: [f64; 2],
}

impl WallLine {
    /// 区切りの位置と、そこでの留めの傾き
    fn stops(&self, offset: f64, thick: f64) -> Vec<(f64, f64)> {
        let n = self.path.segments();
        // 留めの傾きは端の近くだけにし、その内側の開口が斜めに切れないようにする
        let mut stops: Vec<(f64, f64)> = (0..=n).map(|i| (self.l0 + (self.l1 - self.l0) * i as f64 / n as f64, 0.0)).collect();
        let last = stops.len() - 1;
        (stops[0].1, stops[last].1) = (self.shear[0], self.shear[1]);
        for (end, sign, slant) in [(stops[0], 1.0, self.slant[0]), (stops[last], -1.0, self.slant[1])] {
            let shorter = (sign * slant).max(0.0) * (self.z1 - self.z0);
            let near = end.0 + sign * (end.1.abs() * (thick / 2.0 + offset.abs()) + shorter + 5.0);
            if (end.1 != 0.0 || slant != 0.0) && near > self.l0 && near < self.l1 {
                stops.push((near, 0.0));
            }
        }
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        stops
    }

    /// 上端を屋根の下面に合わせた壁。layer なら建具を付けない。
    fn under(&self, covers: &[Cover], offset: f64, t: f64, openings: &[Opening], layer: bool) -> Option<Solid> {
        let stops = self.stops(offset, t);
        let shear = |s: f64| {
            let k = stops.partition_point(|v| v.0 <= s).clamp(1, stops.len() - 1);
            let (a, b) = (stops[k - 1], stops[k]);
            a.1 + (b.1 - a.1) * ((s - a.0) / (b.0 - a.0)).clamp(0.0, 1.0)
        };
        let face = |s: f64, side: f64| {
            let d = self.path.tangent(s);
            self.path.point(s) + (d.perp() + d * shear(s)) * (offset + side * t / 2.0)
        };
        let mut at: Vec<f64> = stops.iter().map(|s| s.0).collect();
        if self.path.theta == 0.0 {
            let d = self.path.tangent(0.0);
            for side in [-1.0, 0.0, 1.0] {
                let p = self.path.a + d.perp() * (offset + side * t / 2.0);
                covers.iter().for_each(|c| c.breaks(p, d, &mut at));
            }
        } else {
            let n = ((self.l1 - self.l0) / 150.0).ceil().clamp(2.0, 400.0) as usize;
            at.extend((0..n).map(|i| self.l0 + (self.l1 - self.l0) * i as f64 / n as f64));
        }
        at.retain(|s| *s >= self.l0 && *s <= self.l1);
        at.sort_by(f64::total_cmp);
        at.dedup_by(|a, b| *a - *b < 1.0);
        // 端の位置は、間引きで動かないようにする
        *at.first_mut()? = self.l0;
        *at.last_mut()? = self.l1;
        let mut tops: Vec<[f64; 3]> = vec![];
        for w in at.windows(2) {
            let mid = (w[0] + w[1]) / 2.0;
            let of = |side: f64| {
                let p = face(mid, side);
                let c = covers.iter().filter(|c| c.over(p) && c.z(p) > self.z0 + 50.0).min_by(|a, b| a.z(p).total_cmp(&b.z(p)));
                [w[0], w[1]].map(|s| c.map_or(self.z1, |c| c.z(face(s, side))).max(self.z0 + 1.0) - self.z0)
            };
            let (r, l) = (of(-1.0), of(1.0));
            // 屋根の段差では、わずかに離した2点で鉛直に近い面を作る
            let step = tops.last().is_some_and(|p| (p[1] - r[0]).abs() > 0.5 || (p[2] - l[0]).abs() > 0.5);
            if step || tops.is_empty() {
                tops.push([w[0] + if step { 0.5 } else { 0.0 }, r[0], l[0]]);
            }
            tops.push([w[1], r[1], l[1]]);
        }
        let low = |s0: f64, s1: f64| {
            let height = |s: f64| {
                let k = tops.partition_point(|v| v[0] <= s).clamp(1, tops.len() - 1);
                let (a, b) = (tops[k - 1], tops[k]);
                let u = ((s - a[0]) / (b[0] - a[0])).clamp(0.0, 1.0);
                (a[1] + (b[1] - a[1]) * u).min(a[2] + (b[2] - a[2]) * u)
            };
            tops.iter().filter(|v| v[0] > s0 && v[0] < s1).map(|v| v[1].min(v[2])).fold(height(s0).min(height(s1)), f64::min)
        };
        let mut holes: Vec<(f64, f64, f64, f64, Fill, u8)> = openings
            .iter()
            .map(|o| {
                let (s0, s1) = (o.at.max(self.l0 + 1.0), (o.at + o.w).min(self.l1 - 1.0));
                (s0, o.sill.max(0.0), s1, (o.sill + o.h).min(low(s0, s1) - 1.0), if layer { Fill::Open } else { o.fill }, o.flip)
            })
            .filter(|o| o.2 - o.0 > EPS && o.3 - o.1 > EPS)
            .collect();
        holes.sort_by(|a, b| a.0.total_cmp(&b.0));
        holes.dedup_by(|b, a| b.0 < a.2 + 1.0 && b.1 < a.3 + 1.0 && a.1 < b.3 + 1.0);
        let side: f64 = tops.windows(2).map(|w| (w[1][0] - w[0][0]) * (w[0][1] + w[0][2] + w[1][1] + w[1][2]) / 4.0).sum();
        let area = (side - holes.iter().map(|o| (o.2 - o.0) * (o.3 - o.1)).sum::<f64>()) / 1e6;
        let m = |v: f64| (v / 1000.0) as f32;
        let list = holes.iter().map(|o| Hole { s0: m(o.0), z0: m(o.1), s1: m(o.2), z1: m(o.3), fill: o.4 as u8, flip: o.5 }).collect();
        let high = tops.iter().map(|v| v[1].max(v[2])).fold(0.0, f64::max);
        let body = PanelBody::Sloped(list, tops.iter().map(|v| v.map(m)).collect());
        let net = Net { length: (self.l1 - self.l0) / 1000.0, volume: area * t / 1000.0, area };
        Some(WallLine { z1: self.z0 + high, ..*self }.solid(offset, t, &body, net))
    }

    /// 壁に沿った板の立体。offset は芯からのずれ、thick は厚さ。
    fn solid(&self, offset: f64, thick: f64, body: &PanelBody, net: Net) -> Solid {
        let frame = DVec2::from_angle(-(self.path.b - self.path.a).to_angle());
        let line: Vec<_> = self
            .stops(offset, thick)
            .into_iter()
            .map(|(s, shear)| {
                let d = self.path.tangent(s);
                let normal = d.perp() + d * shear;
                let p = frame.rotate(self.path.point(s) - self.path.a + normal * offset) / 1000.0;
                (p.as_vec2().to_array(), frame.rotate(normal).as_vec2().to_array(), (s / 1000.0) as f32)
            })
            .collect();
        let (params, shift) = geometry::panel(&line, ((self.z1 - self.z0) / 1000.0) as f32, (thick / 1000.0) as f32, body);
        let rot = DQuat::from_rotation_z((self.path.b - self.path.a).to_angle());
        Solid {
            center: self.path.a.extend(self.z0) / 1000.0 + rot * shift.as_dvec3(),
            rot,
            half: geometry::half_size(&params),
            params: Some((Kind::Panel, params)),
            net,
        }
    }
}

/// 敷地の面の分類番号。Role の番号の次。
pub const GROUND: u32 = Role::ALL.len() as u32;

/// 素材の表の位置と、表示を切り替えるための分類
fn style(skins: &Skins, data: &Data, e: &Element) -> Option<u32> {
    let t = data.types.get(&e.ty)?;
    // 敷地の面は、植栽とは別に表示を切り替える
    let ground = t.role == Role::Site && matches!(e.body, Body::Slab { .. });
    let category = if ground { GROUND } else { t.role as u32 };
    Some(skins.of(e.ty) | category << CATEGORY_SHIFT)
}

/// 建物全体の立体と、それを表示用の索引へ反映する処理
#[derive(Default)]
pub struct Model {
    plan: Plan,
    shapes: Arc<RwLock<Vec<Arc<Shape>>>>,
    /// 種類ごとに、パラメータ（f32 のビット列）から形状の番号を引く表
    shape_ids: HashMap<Kind, HashMap<Vec<u32>, u32, Build>>,
    chunk_ids: HashMap<(i32, i32, i32), usize, Build>,
    /// 部材が入っているまとまり
    home: IdMap<usize>,
    pub net: IdMap<Net>,
    /// 選択中の部材の印と、それを求めたときの選択の番号、指している部材
    flags: IdMap<u32>,
    shown: u64,
    hovered: Option<Id>,
    pub skins: Skins,
}

impl Model {
    pub fn source(&self) -> Source {
        let shapes = self.shapes.clone();
        Box::new(move |id| {
            let s = shapes.read().unwrap()[id as usize].clone();
            Ok(Shape { kind: s.kind, params: s.params.clone() })
        })
    }

    /// 点 p から r（mm）以内に、端点・中点・角・円弧の中心・軸線のどれかがある部材。
    /// 少し遠いものも含む。範囲が広すぎて、全部を調べた方が早いときは None。
    pub fn near(&self, p: DVec2, r: f64) -> Option<Vec<Id>> {
        // 索引は線を約1mごとに区切って作るので、その分だけ広く探す
        let r = r + CELL / 2.0;
        if r > 60_000.0 {
            return None;
        }
        let (lo, hi) = (cell(p - r), cell(p + r));
        let mut out: Vec<Id> = vec![];
        for x in lo.0..=hi.0 {
            for y in lo.1..=hi.1 {
                out.extend([&self.plan.cells, &self.plan.spots].iter().filter_map(|m| m.get(&(x, y))).flatten());
            }
        }
        out.sort_unstable();
        out.dedup();
        Some(out)
    }

    pub fn shape_count(&self) -> usize {
        self.shapes.read().unwrap().len()
    }

    pub fn shape(&self, id: u32) -> Arc<Shape> {
        self.shapes.read().unwrap()[id as usize].clone()
    }

    /// 置いてある部材1つの立体。続けて多く求めるときは joiner を使う。
    #[cfg(test)]
    pub fn solid(&self, data: &Data, id: Id) -> Option<Solid> {
        Joiner::new(data, &self.plan).solid(id, data.elements.get(&id)?)
    }

    /// 多くの部材の立体を続けて求めるための準備。1つずつ solid を呼ぶより速い。
    pub fn joiner<'a>(&'a self, data: &'a Data) -> Joiner<'a> {
        Joiner::prepared(data, &self.plan)
    }

    /// 複数の部材の立体。形のない部材は省く。
    pub fn solids(&self, data: &Data, ids: &[Id]) -> Vec<(Id, Solid)> {
        let joiner = self.joiner(data);
        ids.par_iter().filter_map(|i| Some((*i, joiner.solid(*i, data.elements.get(i)?)?))).collect()
    }

    /// 層ごとの立体。層のない部材や、分けられない形では空。
    pub fn layers(&self, data: &Data, id: Id) -> Vec<(Layer, Solid)> {
        let Some((e, t)) = data.elements.get(&id).and_then(|e| Some((e, data.types.get(&e.ty)?))) else { return vec![] };
        if t.layers.len() < 2 || !matches!(e.body, Body::Wall { .. } | Body::Slab { .. }) {
            return vec![];
        }
        let joiner = Joiner::new(data, &self.plan);
        let mut from = 0.0;
        t.layers
            .iter()
            .filter_map(|l| {
                let s = joiner.slice(id, e, Some((from, l.t)));
                from += l.t;
                Some((*l, s?))
            })
            .collect()
    }

    /// まだ置いていない部材の立体
    pub fn preview(&self, data: &Data, e: &Element) -> Option<Solid> {
        Joiner::new(data, &self.plan).solid(Id::MAX, e)
    }

    /// 全部材を求め直す
    pub fn rebuild(&mut self, data: &Data, scene: &mut Scene) {
        self.plan = Plan::default();
        for (id, e) in &data.elements {
            self.plan.insert(*id, e, data);
        }
        self.dress(data, scene);
        let all: IdSet = data.elements.keys().chain(self.home.keys()).copied().collect();
        self.place(data, scene, &all);
    }

    /// 符号の仕上げから、素材の表を作り直す。戻り値は前の表。
    fn dress(&mut self, data: &Data, scene: &mut Scene) -> Skins {
        let old = std::mem::replace(&mut self.skins, Skins::new(&data.types));
        if scene.looks != self.skins.rows {
            scene.looks.clone_from(&self.skins.rows);
            scene.looks_version += 1;
            scene.version += 1;
        }
        old
    }

    /// 変更した部材と、その影響を受ける部材だけを求め直す
    pub fn update(&mut self, data: &Data, scene: &mut Scene, changes: &[Change]) {
        // 形の変わる符号（変更前の内容）、色だけが変わる符号、高さの変わる階、差し替わった素材
        let (mut types, mut levels, mut assets) = (HashMap::new(), HashSet::new(), HashSet::new());
        for c in changes {
            match (&c.before, &c.after) {
                (Some(Item::Type(a)), Some(Item::Type(b))) => {
                    // カーテンウォールは、枠の色とガラスの種類も形に含まれる
                    let glazing = a.role == Role::Curtain && (a.finish, a.inner) != (b.finish, b.inner);
                    if glazing || (a.role, a.material, a.section, a.part) != (b.role, b.material, b.section, b.part) {
                        types.insert(c.id, Some(a));
                    }
                }
                (Some(Item::Type(a)), _) => drop(types.insert(c.id, Some(a))),
                (_, Some(Item::Type(_))) => drop(types.insert(c.id, None)),
                (Some(Item::Level(a)), Some(Item::Level(b))) if a.z == b.z => {}
                (Some(Item::Level(_)), _) | (_, Some(Item::Level(_))) => drop(levels.insert(c.id)),
                (Some(Item::Asset(_)), _) | (_, Some(Item::Asset(_))) => drop(assets.insert(c.id)),
                _ => {}
            }
        }
        // 仕上げの変わった符号は、表の位置が変わったときだけ部材に書き込む
        let paints: HashSet<Id> = if changes.iter().any(|c| matches!((&c.before, &c.after), (Some(Item::Type(_)), _) | (_, Some(Item::Type(_))))) {
            let old = self.dress(data, scene);
            self.skins.moved(&old).collect()
        } else {
            HashSet::new()
        };
        // 変更前の断面は、索引から外す位置を決めるのに使う
        let size = |ty: Id| match types.get(&ty) {
            Some(before) => before.map(|t: &Type| t.section.size()),
            None => data.types.get(&ty).map(|t| t.section.size()),
        }.unwrap_or_default();
        let direct: IdSet = changes.iter().filter(|c| matches!((&c.before, &c.after), (Some(Item::Element(_)), _) | (_, Some(Item::Element(_))))).map(|c| c.id).collect();
        let mut moves: Vec<(Id, Option<&Element>, Option<&Element>)> = changes
            .iter()
            .filter(|c| direct.contains(&c.id))
            .map(|c| (c.id, c.before.as_ref().and_then(Item::element), c.after.as_ref().and_then(Item::element)))
            .collect();
        if !types.is_empty() || !levels.is_empty() || !assets.is_empty() {
            let hit: Vec<(&Id, &Element)> = data
                .elements
                .par_iter()
                .filter(|(id, e)| {
                    let shape = matches!(&e.body, Body::Mesh { shape, .. } if assets.contains(shape));
                    (shape || types.contains_key(&e.ty) || e.points().iter().any(|p| levels.contains(&p.level))) && !direct.contains(*id)
                })
                .collect();
            moves.extend(hit.into_iter().map(|(id, e)| (*id, Some(e), Some(e))));
        }

        let mut touched: IdSet = IdSet::with_capacity_and_hasher(moves.len() * 2, Build::default());
        // 影響を調べる区画と、その中で変わった部材の高さの範囲
        let mut hit: CellMap<(f64, f64)> = CellMap::default();
        // 屋根が変わったら、上端を屋根に合わせている壁も求め直す
        let mut roofs = vec![];
        // 大半の部材が変わるなら、隣を探さずに全部材を求め直す
        let most = moves.len() * 3 > data.elements.len();
        if most {
            touched.extend(data.elements.keys());
        }
        for (id, before, after) in &moves {
            touched.insert(*id);
            // 高さだけが変わった部材は、平面の索引はそのままでよい
            let still = !direct.contains(id) && after.is_some_and(|e| !types.contains_key(&e.ty));
            if still && most && self.plan.roofs.is_empty() {
                continue;
            }
            let (old, new) = (before.map(|e| cells(e, size(e.ty))).unwrap_or_default(), after.map(|e| cells(e, section_size(e, data))).unwrap_or_default());
            replace(&mut self.plan.cells, *id, &old, &new);
            replace(&mut self.plan.spots, *id, &before.map(spots).unwrap_or_default(), &after.map(spots).unwrap_or_default());
            // 階の高さが変わったときは、前の高さが分からないので、全部の高さを対象にする
            let tall = |e: &Element, h: f64| if levels.is_empty() { span(e, h, data) } else { (f64::MIN, f64::MAX) };
            let (was, now) = (before.map(|e| tall(e, size(e.ty).1)), after.map(|e| tall(e, section_size(e, data).1)));
            for (cells, z) in [(old, was), (new, now)] {
                for (c, z) in cells.into_iter().filter_map(|c| Some((c, z?))) {
                    let h = hit.entry(c).or_insert(z);
                    *h = (h.0.min(z.0), h.1.max(z.1));
                }
            }
            roofs.extend(self.plan.roofs.remove(id));
            if let Some(c) = after.and_then(|e| Cover::new(e, data)) {
                roofs.push(c.bounds());
                self.plan.roofs.insert(*id, c.bounds());
            }
        }
        if !roofs.is_empty() {
            touched.extend(data.elements.iter().filter_map(|(id, e)| {
                let Body::Wall { a, b, attach: true, .. } = &e.body else { return None };
                let r = 1000.0 + a.xy().distance(b.xy()) / 2.0;
                let mid = (a.xy() + b.xy()) / 2.0;
                roofs.iter().any(|(lo, hi)| (mid - r).cmple(*hi).all() && (mid + r).cmpge(*lo).all()).then_some(*id)
            }));
        }
        for (c, z) in hit.into_iter().filter(|_| !most) {
            touched.extend(self.plan.cells.get(&c).into_iter().flatten().filter(|i| {
                data.elements.get(i).is_none_or(|e| {
                    let s = span(e, section_size(e, data).1, data);
                    s.0 <= z.1 && s.1 >= z.0
                })
            }));
        }
        // 視点、寸法、部屋などの変更では立体が変わらないので、図やレンダリングを作り直させない
        if !touched.is_empty() {
            self.place(data, scene, &touched);
        }
        if !paints.is_empty() {
            self.repaint(data, scene, &paints, &touched);
        }
    }

    /// 形はそのままで、色だけを変える
    fn repaint(&self, data: &Data, scene: &mut Scene, types: &HashSet<Id>, done: &IdSet) {
        let ids: IdSet = data.elements.iter().filter(|(i, e)| types.contains(&e.ty) && !done.contains(*i)).map(|e| *e.0).collect();
        let homes: HashSet<usize> = ids.iter().filter_map(|i| self.home.get(i)).copied().collect();
        for c in homes {
            let range = scene.chunk_range(c);
            for k in range.clone() {
                let Some(e) = Some(scene.ids[k]).filter(|i| ids.contains(i)).and_then(|i| data.elements.get(&i)) else { continue };
                let s = &mut scene.instances[k].style;
                *s = *s & !0xFF | style(&self.skins, data, e).unwrap_or(0) & 0xFF;
            }
            scene.dirty.push(range.start as u32..range.end as u32);
            scene.version += 1;
        }
    }

    /// ids の部材の立体を求め直し、表示用の索引（Scene）に反映する。
    /// 求める → 形状に番号を付ける → 24×24×8m のまとまりに分ける → 変わったまとまりだけ差し替える、の順に進む。
    fn place(&mut self, data: &Data, scene: &mut Scene, ids: &IdSet) {
        // 一部だけなら、必要な線材をその都度求める方が速い
        let joiner = if ids.len() * 4 > data.elements.len() { Joiner::prepared(data, &self.plan) } else { Joiner::new(data, &self.plan) };
        let mut list: Vec<Id> = ids.iter().copied().collect();
        list.par_sort_unstable();
        let mut groups: HashMap<usize, Vec<(Instance, Id)>> = HashMap::new();
        for id in ids {
            if let Some(c) = self.home.remove(id) {
                groups.entry(c).or_default();
            }
            self.net.remove(id);
        }
        // 立体は少しずつ求め、一時的に使うメモリを抑える
        for part in list.chunks(1 << 14) {
            let made: Vec<(Id, Solid, u32)> = part
                .par_iter()
                .filter_map(|id| {
                    let e = data.elements.get(id)?;
                    Some((*id, joiner.solid(*id, e)?, style(&self.skins, data, e)?))
                })
                .collect();
            for (id, s, style) in made {
                let boxed = s.params.is_none();
                // 同じ寸法の形状は1つだけ持つ。大半は登録済みなので、鍵を複製せずに探す。
                let shape = s.params.map_or(0, |(kind, params)| {
                    let (known, key): (_, &[u32]) = (self.shape_ids.entry(kind).or_default(), bytemuck::cast_slice(&params));
                    if let Some(n) = known.get(key) {
                        return *n;
                    }
                    let mut list = self.shapes.write().unwrap();
                    let n = list.len() as u32;
                    known.insert(key.to_vec(), n);
                    list.push(Arc::new(Shape { kind, params }));
                    n
                });
                let k = (s.center / DVec3::new(24.0, 24.0, 8.0)).floor().as_ivec3();
                let next = self.chunk_ids.len();
                let c = *self.chunk_ids.entry((k.x, k.y, k.z)).or_insert(next);
                let flags = self.flag(id);
                let i = Instance {
                    // 床と梁の上面が同じ高さだと、面が重なってちらつくので、表示だけ床を2mm上げる
                    center: (s.center + DVec3::Z * if style >> CATEGORY_SHIFT == Role::Floor as u32 { 0.002 } else { 0.0 }).as_vec3().into(),
                    shape,
                    half: s.half.into(),
                    style: style | flags | if boxed { BOX } else { 0 },
                    rot: s.rot.as_quat().to_array(),
                };
                groups.entry(c).or_default().push((i, id));
                self.home.insert(id, c);
                self.net.insert(id, s.net);
            }
        }
        let mut order: Vec<_> = groups.into_iter().collect();
        order.sort_by_key(|g| g.0);
        // 影響を受けなかった部材はそのまま残す
        let vacated: Vec<Vec<(Vec3, Vec3)>> = if ids.len() > 4096 {
            vec![]
        } else {
            // 形か位置の変わった部材が、前にあった範囲
            let next: IdMap<&Instance> = order.iter().flat_map(|g| &g.1).map(|(i, id)| (*id, i)).collect();
            order
                .iter()
                .filter(|(c, _)| *c < scene.chunks.len())
                .map(|(c, _)| {
                    let old = scene.chunk_range(*c).filter(|k| ids.contains(&scene.ids[*k])).map(|k| (&scene.instances[k], scene.ids[k]));
                    let moved = old.filter(|(i, id)| next.get(id).is_none_or(|n| (n.center, n.shape, n.half, n.rot) != (i.center, i.shape, i.half, i.rot)));
                    moved.map(|(i, _)| (Vec3::from(i.center) - i.world_half(), Vec3::from(i.center) + i.world_half())).collect()
                })
                .collect()
        };
        let ready: Vec<_> = order
            .into_par_iter()
            .map(|(c, mut items)| {
                if c < scene.chunks.len() {
                    items.extend(scene.chunk_range(c).filter(|k| !ids.contains(&scene.ids[*k])).map(|k| (scene.instances[k], scene.ids[k])));
                }
                items.sort_by_key(|i| group_key(&i.0));
                (c, items)
            })
            .collect();
        for (c, items) in ready {
            scene.set_chunk(c, items);
        }
        if ids.len() > 4096 {
            // 一度に大きく変わったときは、隠れた部材の判定を初めからやり直す
            scene.vacated.clear();
            scene.version += 1;
            scene.forgotten = scene.version;
        } else {
            scene.vacate(vacated.concat());
        }
    }

    fn flag(&self, id: Id) -> u32 {
        let hovered = if self.hovered == Some(id) { HOVERED } else { 0 };
        self.flags.get(&id).copied().unwrap_or(0) | hovered
    }

    /// 選択中・指している部材の印を付け替える。選択が前と同じなら、指している部材だけを調べる。
    pub fn highlight(&mut self, scene: &mut Scene, selected: &Selection, hovered: Option<Id>) {
        let mut changed = IdSet::default();
        if self.shown != selected.stamp() {
            self.shown = selected.stamp();
            changed.extend(self.flags.keys().filter(|i| !selected.contains(i)));
            changed.extend(selected.iter().filter(|i| !self.flags.contains_key(i)));
            for id in &changed {
                if self.flags.remove(id).is_none() {
                    self.flags.insert(*id, SELECTED);
                }
            }
        }
        if self.hovered != hovered {
            changed.extend(self.hovered.into_iter().chain(hovered));
            self.hovered = hovered;
        }
        if changed.is_empty() {
            return;
        }
        let homes: HashSet<usize> = changed.iter().filter_map(|i| self.home.get(i)).copied().collect();
        for c in homes {
            // 転送の回数を減らすため、まとまりごとに1つの範囲にする
            let (mut lo, mut hi) = (usize::MAX, 0);
            for k in scene.chunk_range(c) {
                if changed.contains(&scene.ids[k]) {
                    let flag = self.flag(scene.ids[k]);
                    let s = &mut scene.instances[k].style;
                    *s = *s & !(SELECTED | HOVERED) | flag;
                    (lo, hi) = (lo.min(k), k + 1);
                }
            }
            if lo < hi {
                scene.dirty.push(lo as u32..hi as u32);
            }
        }
    }

    /// 構造として不自然な箇所を探す
    pub fn check(&self, data: &Data) -> Vec<(Id, String)> {
        let joiner = Joiner::prepared(data, &self.plan);
        let mut out: Vec<(Id, String)> = data
            .elements
            .par_iter()
            .filter_map(|(id, e)| {
                let name = &data.types.get(&e.ty)?.name;
                if !self.net.contains_key(id) {
                    return Some((*id, format!("{name}：長さや面積が0、または他の部材に隠れて形がない")));
                }
                if let Body::Mesh { shape, cuts, .. } = &e.body {
                    let Content::Shape(m) = &data.assets.get(shape)?.content else { return None };
                    let e = (!cuts.is_empty()).then(|| crate::carve::pierced(m, cuts).err()).flatten()?;
                    return Some((*id, format!("{name}：開口をあけられず、切る前の形を表示している（{e}）")));
                }
                let m = joiner.bar(*id)?;
                let near = |p: DVec3, m: &Bar| joiner.touching(p, m);
                if m.role == Role::Column && !near(m.a, &m) {
                    return Some((*id, format!("{name}：柱の下に支える部材がない")));
                }
                if matches!(m.role, Role::Girder | Role::Beam | Role::Purlin) && !(near(m.a, &m) && near(m.b, &m)) {
                    return Some((*id, format!("{name}：梁の端に支える部材がない")));
                }
                let twin = joiner.bars(m.a.truncate(), *id, (m.a.z, m.a.z)).any(|o| {
                    o.id < *id && o.role == m.role
                        && (o.a.distance(m.a) < EPS && o.b.distance(m.b) < EPS || o.a.distance(m.b) < EPS && o.b.distance(m.a) < EPS)
                });
                twin.then(|| (*id, format!("{name}：同じ位置に部材が重なっている")))
            })
            .collect();
        out.sort();
        out
    }
}

impl Joiner<'_> {
    /// 部材 m の端 p が、他の部材に接しているか
    fn touching(&self, p: DVec3, m: &Bar) -> bool {
        let q = p.truncate();
        let z = if m.post { (p.z - 60.0, p.z + 60.0) } else { (p.z + m.low - 60.0, p.z + m.high + 60.0) };
        let bar = self.bars(q, m.id, z).any(|o| {
            if o.post {
                overlap(z, (o.a.z, o.b.z)) && o.exit(q, DVec2::X, p.z).is_some()
            } else {
                let t = o.path.nearest(q).1 / o.path.len().max(EPS);
                let oz = o.a.z + (o.b.z - o.a.z) * t;
                o.passes(q, o.w / 2.0 + EPS).is_some() && overlap(z, (oz + o.low, oz + o.high))
            }
        });
        bar || self.data.elements.iter().any(|(id, e)| {
            if *id == m.id {
                return false;
            }
            match &e.body {
                Body::Wall { a, top, .. } => {
                    overlap(z, (self.data.z(a), self.data.z(top) + 1.0)) && e.path().is_some_and(|p| p.nearest(q).0 < 200.0)
                }
                Body::Slab { at, outline, slope: [0.0, 0.0], .. } => {
                    let top = self.data.z(at);
                    let t = self.data.types.get(&e.ty).map_or(0.0, |t| t.section.size().0);
                    overlap(z, (top - t, top + 1.0)) && inside(q, outline)
                }
                _ => false,
            }
        })
    }
}

/// 点が多角形の内側（境界を含む）にあるか
pub fn inside(p: DVec2, ring: &[[f64; 2]]) -> bool {
    let mut odd = false;
    for i in 0..ring.len() {
        let (a, b) = (DVec2::from(ring[i]), DVec2::from(ring[(i + 1) % ring.len()]));
        let d = b - a;
        let t = ((p - a).dot(d) / d.length_squared().max(1e-9)).clamp(0.0, 1.0);
        if (a + d * t).distance(p) < EPS {
            return true;
        }
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / d.y * d.x {
            odd = !odd;
        }
    }
    odd
}

/// 高さを決める点を、同じ高さのまま別の階の基準に付け替える
pub fn shift_level(data: &Data, p: &mut Point, n: i32) -> bool {
    match data.level_above(p.level, n) {
        Some(l) => {
            p.level = l;
            true
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::{Template, create};
    use crate::doc::{Doc, Level, Opening};

    struct Fixture {
        data: Data,
        next: Id,
    }

    impl Fixture {
        /// 階1（高さ0）と階2（高さ3000）
        fn new() -> Self {
            let mut data = Data::default();
            data.levels.insert(1, Level { name: "1F".into(), z: 0.0 });
            data.levels.insert(2, Level { name: "2F".into(), z: 3000.0 });
            Fixture { data, next: 100 }
        }
        fn ty(&mut self, role: Role, material: Material, section: Section) -> Id {
            self.next += 1;
            self.data.types.insert(self.next, Type { name: "T".into(), role, material, section, ..Default::default() });
            self.next
        }
        fn bar(&mut self, ty: Id, a: [f64; 3], b: [f64; 3]) -> Id {
            self.next += 1;
            let p = |v: [f64; 3]| Point { x: v[0], y: v[1], level: 1, dz: v[2] };
            let align = self.data.types[&ty].role.align();
            self.data.elements.insert(self.next, Element { ty, body: Body::Member { a: p(a), b: p(b), roll: 0.0, align, bulge: 0.0, arch: 0.0 } });
            self.next
        }
        fn wall(&mut self, ty: Id, a: [f64; 2], b: [f64; 2], openings: Vec<Opening>) -> Id {
            self.next += 1;
            let p = |v: [f64; 2], level| Point { x: v[0], y: v[1], level, dz: 0.0 };
            let body = Body::Wall { a: p(a, 1), b: p(b, 1), top: p(a, 2), offset: 0.0, openings, bulge: 0.0, attach: false, lean: 0.0 };
            self.data.elements.insert(self.next, Element { ty, body });
            self.next
        }
        fn solid(&self, id: Id) -> Solid {
            let mut plan = Plan::default();
            for (id, e) in &self.data.elements {
                plan.insert(*id, e, &self.data);
            }
            Joiner::new(&self.data, &plan).solid(id, &self.data.elements[&id]).unwrap()
        }
        /// 立体が占める範囲（mm、丸め済み）
        fn range(&self, id: Id) -> ([i32; 3], [i32; 3]) {
            let s = self.solid(id);
            let m = match &s.params {
                Some((k, p)) => geometry::build(*k, p).pos,
                None => {
                    let h = s.half;
                    (0..8).map(|i| [(i & 1) as f32 * 2.0 - 1.0, (i >> 1 & 1) as f32 * 2.0 - 1.0, (i >> 2) as f32 * 2.0 - 1.0])
                        .map(|c| (Vec3::from(c) * h).into())
                        .collect()
                }
            };
            let pts = m.iter().map(|p| (s.rot * Vec3::from(*p).as_dvec3() + s.center) * 1000.0);
            let (lo, hi) = pts.fold((DVec3::MAX, DVec3::MIN), |(l, h), p| (l.min(p), h.max(p)));
            (lo.round().as_ivec3().into(), hi.round().as_ivec3().into())
        }
    }

    const RC: Material = Material::Concrete;
    const WOOD: Material = Material::Timber;

    #[test]
    fn rc_beam_stops_at_column_faces() {
        let mut f = Fixture::new();
        let c = f.ty(Role::Column, RC, Section::Rect { b: 800.0, h: 600.0 });
        let g = f.ty(Role::Girder, RC, Section::Rect { b: 400.0, h: 700.0 });
        let c1 = f.bar(c, [0.0, 0.0, 0.0], [0.0, 0.0, 3000.0]);
        f.bar(c, [6000.0, 0.0, 0.0], [6000.0, 0.0, 3000.0]);
        let g1 = f.bar(g, [0.0, 0.0, 3000.0], [6000.0, 0.0, 3000.0]);
        assert_eq!(f.range(g1), ([400, -200, 2300], [5600, 200, 3000]));
        assert_eq!(f.range(c1), ([-400, -300, 0], [400, 300, 3000]));
        assert!((f.solid(g1).net.volume - 5.2 * 0.4 * 0.7).abs() < 1e-6);
    }

    #[test]
    fn timber_beam_runs_over_short_posts_and_stops_at_through_posts() {
        let mut f = Fixture::new();
        let c = f.ty(Role::Column, WOOD, Section::Rect { b: 120.0, h: 120.0 });
        let g = f.ty(Role::Girder, WOOD, Section::Rect { b: 120.0, h: 240.0 });
        let sill = f.ty(Role::Sill, WOOD, Section::Rect { b: 120.0, h: 120.0 });
        let short = f.bar(c, [3640.0, 0.0, 0.0], [3640.0, 0.0, 3000.0]);
        f.bar(c, [0.0, 0.0, 0.0], [0.0, 0.0, 6000.0]);
        let upper = f.bar(c, [3640.0, 0.0, 3000.0], [3640.0, 0.0, 6000.0]);
        let g1 = f.bar(g, [0.0, 0.0, 3000.0], [7280.0, 0.0, 3000.0]);
        f.bar(sill, [0.0, 0.0, 0.0], [7280.0, 0.0, 0.0]);
        assert_eq!(f.range(g1).0[0], 60, "通し柱の面で止まる");
        assert_eq!(f.range(short), ([3580, -60, 0], [3700, 60, 2760]), "管柱は梁の下端まで");
        assert_eq!(f.range(upper).0[2], 3000, "上階の管柱は梁の上端から");
    }

    #[test]
    fn beams_meet_without_gap_or_overlap_at_corner_and_tee() {
        let mut f = Fixture::new();
        let g = f.ty(Role::Sill, WOOD, Section::Rect { b: 120.0, h: 120.0 });
        let x = f.bar(g, [0.0, 0.0, 0.0], [5000.0, 0.0, 0.0]);
        let y = f.bar(g, [0.0, 0.0, 0.0], [0.0, 4000.0, 0.0]);
        let tee = f.bar(g, [2000.0, 0.0, 0.0], [2000.0, 4000.0, 0.0]);
        assert_eq!(f.range(x).0[0], -60, "先に置いた方が角まで伸びる");
        assert_eq!(f.range(y).0[1], 60, "もう一方は側面で止まる");
        assert_eq!(f.range(tee).0[1], 60);
        // 十字の交点では、一方の組だけが通る
        let mut f = Fixture::new();
        let g = f.ty(Role::Girder, WOOD, Section::Rect { b: 120.0, h: 120.0 });
        let e = f.bar(g, [0.0, 0.0, 0.0], [5000.0, 0.0, 0.0]);
        let w = f.bar(g, [-5000.0, 0.0, 0.0], [0.0, 0.0, 0.0]);
        let n = f.bar(g, [0.0, 0.0, 0.0], [0.0, 4000.0, 0.0]);
        let s = f.bar(g, [0.0, -4000.0, 0.0], [0.0, 0.0, 0.0]);
        assert_eq!((f.range(e).0[0], f.range(w).1[0]), (0, 0));
        assert_eq!((f.range(n).0[1], f.range(s).1[1]), (60, -60));
    }

    #[test]
    fn walls_are_mitred_and_stop_at_columns_and_beams() {
        let mut f = Fixture::new();
        let w = f.ty(Role::Wall, RC, Section::Plate { t: 200.0 });
        let a = f.wall(w, [0.0, 0.0], [5000.0, 0.0], vec![Opening { at: 1000.0, sill: 0.0, w: 900.0, h: 2100.0, fill: Fill::Open, flip: 0 }]);
        let b = f.wall(w, [0.0, 0.0], [0.0, 4000.0], vec![]);
        assert_eq!(f.range(a), ([-100, -100, 0], [5000, 100, 3000]));
        assert_eq!(f.range(b), ([-100, -100, 0], [100, 4000, 3000]));
        // 留めなので、2枚の体積の合計は角の正方形をちょうど1回だけ数えた値になる
        let mesh = |id| {
            let (k, p) = f.solid(id).params.unwrap();
            geometry::build(k, &p).volume()
        };
        let door = 0.9 * 2.1 * 0.2;
        assert!((mesh(a) + mesh(b) + door - (5.0 + 4.0) * 0.2 * 3.0).abs() < 1e-3);
        // 開口の側面は、角が留めの壁でも壁に直角
        let (k, p) = f.solid(a).params.unwrap();
        let m = geometry::build(k, &p);
        let shift = f.solid(a).center.x as f32;
        for x in [1.0, 1.9] {
            let jamb = m.pos.iter().filter(|q| (q[0] + shift - x).abs() < 0.02).map(|q| q[0] + shift).collect::<Vec<_>>();
            assert!(jamb.len() >= 4 && jamb.iter().all(|v| (v - x).abs() < 1e-4), "開口の側面が斜め: {jamb:?}");
        }
        let c = f.ty(Role::Column, RC, Section::Rect { b: 600.0, h: 600.0 });
        f.bar(c, [5000.0, 0.0, 0.0], [5000.0, 0.0, 3000.0]);
        let g = f.ty(Role::Girder, RC, Section::Rect { b: 400.0, h: 700.0 });
        f.bar(g, [0.0, 0.0, 3000.0], [5000.0, 0.0, 3000.0]);
        assert_eq!(f.range(a).1, [4700, 100, 2300]);
    }

    #[test]
    fn sloped_members_and_roofs_share_the_same_plane() {
        let mut f = Fixture::new();
        // 4寸勾配の垂木（下端基準）と、その上に載る野地板
        let r = f.ty(Role::Rafter, WOOD, Section::Rect { b: 45.0, h: 60.0 });
        let rafter = f.bar(r, [0.0, 0.0, 0.0], [0.0, 3000.0, 1200.0]);
        let (lo, hi) = f.range(rafter);
        let v = 60.0 * (1.0f64 + 0.16).sqrt();
        assert_eq!((lo[1], hi[1], lo[2]), (0, 3000, 0), "両端は鉛直に切る");
        assert!((hi[2] as f64 - 1200.0 - v).abs() < 2.0);
        let p = f.ty(Role::Roof, Material::Panel, Section::Plate { t: 12.0 });
        f.data.elements.insert(1, Element { ty: p, body: Body::Slab {
            at: Point { x: 0.0, y: 0.0, level: 1, dz: 0.0 },
            outline: vec![[-500.0, 0.0], [500.0, 0.0], [500.0, 3000.0], [-500.0, 3000.0]],
            holes: vec![], slope: [0.0, 0.4],
        }});
        assert_eq!(f.range(1).1[2], 1200);
    }

    #[test]
    fn curved_members_follow_the_arc_and_stop_at_columns() {
        let mut f = Fixture::new();
        let c = f.ty(Role::Column, RC, Section::Rect { b: 600.0, h: 600.0 });
        let g = f.ty(Role::Girder, RC, Section::Rect { b: 400.0, h: 700.0 });
        f.bar(c, [0.0, 0.0, 0.0], [0.0, 0.0, 3000.0]);
        f.bar(c, [10_000.0, 0.0, 0.0], [10_000.0, 0.0, 3000.0]);
        let beam = f.bar(g, [0.0, 0.0, 3000.0], [10_000.0, 0.0, 3000.0]);
        let Body::Member { bulge, .. } = &mut f.data.elements.get_mut(&beam).unwrap().body else { unreachable!() };
        *bulge = 1.0; // 半円
        let (lo, hi) = f.range(beam);
        assert_eq!((lo[1], lo[2], hi[2]), (-5200, 2300, 3000), "外側の縁は半径5.2m、上端は階の高さ");
        assert!((hi[1] + 300).abs() < 40, "柱の面で止まる: {}", hi[1]);
        assert!((f.solid(beam).net.length - (std::f64::consts::PI * 5.0 - 0.6)).abs() < 0.02);

        // 途中に当たる小梁は、曲線の梁の側面で止まる
        let small = f.bar(g, [5000.0, 0.0, 3000.0], [5000.0, -5000.0, 3000.0]);
        assert_eq!(f.range(small).0[1], -4800);

        // 円弧の壁も、下にある梁の下端まで
        let w = f.ty(Role::Wall, RC, Section::Plate { t: 200.0 });
        let wall = f.wall(w, [0.0, 0.0], [10_000.0, 0.0], vec![]);
        let Body::Wall { bulge, .. } = &mut f.data.elements.get_mut(&wall).unwrap().body else { unreachable!() };
        *bulge = 1.0;
        let (lo, hi) = f.range(wall);
        assert_eq!((lo[1], lo[2], hi[2]), (-5100, 0, 2300));
    }

    #[test]
    fn arches_rise_by_the_given_ratio() {
        let mut f = Fixture::new();
        let g = f.ty(Role::Brace, WOOD, Section::Rect { b: 120.0, h: 200.0 });
        let id = f.bar(g, [0.0, 0.0, 0.0], [8000.0, 0.0, 0.0]);
        let Body::Member { arch, .. } = &mut f.data.elements.get_mut(&id).unwrap().body else { unreachable!() };
        *arch = 0.5; // 矢高 = 0.5 × スパンの半分 = 2000
        let (lo, hi) = f.range(id);
        assert_eq!((hi[2], lo[1], hi[1]), (2100, -60, 60));
        // 板（ヴォールト）も同じ曲線になり、下面が基準になる
        let t = f.ty(Role::Roof, RC, Section::Plate { t: 150.0 });
        let p = |x| Point { x, y: 0.0, level: 1, dz: 0.0 };
        f.data.elements.insert(1, Element { ty: t, body: Body::Shell { a: p(0.0), b: p(8000.0), width: 6000.0, arch: 0.5 } });
        let (lo, hi) = f.range(1);
        assert_eq!((hi[2], lo[1], hi[1]), (2150, -3000, 3000));
    }

    #[test]
    fn incremental_update_equals_full_rebuild() {
        let mut f = Fixture::new();
        let c = f.ty(Role::Column, WOOD, Section::Rect { b: 120.0, h: 120.0 });
        let g = f.ty(Role::Girder, WOOD, Section::Rect { b: 120.0, h: 240.0 });
        let mut ids = vec![];
        for i in 0..8 {
            for j in 0..8 {
                let (x, y) = (i as f64 * 1820.0, j as f64 * 1820.0);
                ids.push(f.bar(c, [x, y, 0.0], [x, y, 3000.0]));
                ids.push(f.bar(g, [x, y, 3000.0], [x + 1820.0, y, 3000.0]));
            }
        }
        let (mut model, mut scene) = (Model::default(), Scene::default());
        model.rebuild(&f.data, &mut scene);
        for step in 0..60usize {
            let id = ids[step * 31 % ids.len()];
            let before = f.data.elements.get(&id).cloned();
            let after = if step % 3 == 0 { None } else {
                before.clone().map(|mut e| { e.map_xy(|p| p + DVec2::new(910.0, 0.0)); e })
            };
            match &after {
                Some(e) => drop(f.data.elements.insert(id, e.clone())),
                None => drop(f.data.elements.remove(&id)),
            }
            let change = Change { id, before: before.map(Item::Element), after: after.map(Item::Element) };
            model.update(&f.data, &mut scene, &[change]);
        }
        scene.check();
        let (mut full, mut expect) = (Model::default(), Scene::default());
        full.rebuild(&f.data, &mut expect);
        let list = |s: &Scene| {
            let mut v: Vec<_> = (0..s.chunks.len()).flat_map(|c| s.chunk_range(c)).map(|k| {
                let i = &s.instances[k];
                (s.ids[k], i.center.map(f32::to_bits), i.half.map(f32::to_bits))
            }).collect();
            v.sort();
            v
        };
        assert_eq!(list(&scene), list(&expect));
        assert_eq!(list(&scene).len(), f.data.elements.len());
    }

    /// 6m×4m の切妻屋根（棟は y = 2000、勾配 0.5、桁の高さ 3000）
    fn gable(f: &mut Fixture) -> [Id; 2] {
        let board = f.ty(Role::Roof, Material::Panel, Section::Plate { t: 12.0 });
        let v = 12.0 * 1.25f64.sqrt();
        [(-500.0, 2000.0, 0.5), (4500.0, 2000.0, -0.5)].map(|(eave, ridge, g)| {
            f.next += 1;
            // 下面が、桁の芯でちょうど 3000 になる高さ
            let at = Point { x: 0.0, y: if g > 0.0 { 0.0 } else { 4000.0 }, level: 2, dz: v };
            let outline = vec![[-500.0, eave], [6500.0, eave], [6500.0, ridge], [-500.0, ridge]];
            f.data.elements.insert(f.next, Element { ty: board, body: Body::Slab { at, outline, holes: vec![], slope: [0.0, g] } });
            f.next
        })
    }

    fn attach_all(f: &mut Fixture) {
        for e in f.data.elements.values_mut() {
            if let Body::Wall { attach, .. } = &mut e.body {
                *attach = true;
            }
        }
    }

    #[test]
    fn walls_follow_the_underside_of_the_roof() {
        let mut f = Fixture::new();
        let w = f.ty(Role::Wall, RC, Section::Plate { t: 200.0 });
        gable(&mut f);
        let door = Opening { at: 1000.0, sill: 0.0, w: 900.0, h: 2000.0, fill: Fill::Open, flip: 0 };
        let end = f.wall(w, [0.0, 0.0], [0.0, 4000.0], vec![door]);
        let side = f.wall(w, [0.0, 0.0], [6000.0, 0.0], vec![]);
        let mid = f.wall(w, [3000.0, 0.0], [3000.0, 4000.0], vec![]);
        // 屋根の外まで続く壁は、屋根のない部分だけ階の高さのまま
        let long = f.wall(w, [4000.0, 1000.0], [8000.0, 1000.0], vec![]);
        let flat = f.solid(long).net.area;
        attach_all(&mut f);
        // 妻壁：高さ3m＋棟までの三角形（底辺4m、高さ1m）－ドア
        let s = f.solid(end);
        assert!((s.net.area - (12.0 + 2.0 - 1.8)).abs() < 1e-6, "{}", s.net.area);
        let (kind, p) = s.params.as_ref().unwrap();
        let m = geometry::build(*kind, p);
        assert!((m.volume() as f64 / s.net.volume - 1.0).abs() < 2e-3, "{} {}", m.volume(), s.net.volume);
        let (_, hi) = m.bounds();
        assert!((hi.z * 2.0 - 4.0).abs() < 1e-3, "頂点は棟の下面");
        // 閉じた立体になっていること
        let mut edges = HashMap::<(u32, u32), i32>::new();
        for t in m.idx.chunks_exact(3) {
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                *edges.entry((a.min(b), a.max(b))).or_default() += if a < b { 1 } else { -1 };
            }
        }
        assert!(edges.values().all(|v| *v == 0));
        // 桁側の壁は、外の面が内の面より 200mm×0.5 だけ低い
        let (_, hi) = f.range(side);
        assert_eq!(hi[2], 3050);
        assert!((f.solid(mid).net.area - 13.8 * 14.0 / 14.0).abs() < 0.5);
        let grown = f.solid(long).net.area - flat;
        assert!((grown - 2.5 * 0.5).abs() < 0.01, "{grown}");
    }

    #[test]
    fn walls_are_updated_when_the_roof_changes() {
        let mut f = Fixture::new();
        let w = f.ty(Role::Wall, RC, Section::Plate { t: 200.0 });
        let roof = gable(&mut f);
        let end = f.wall(w, [0.0, 0.0], [0.0, 4000.0], vec![]);
        attach_all(&mut f);
        let (mut model, mut scene) = (Model::default(), Scene::default());
        model.rebuild(&f.data, &mut scene);
        let area = |m: &Model| (m.net[&end].area * 1000.0).round() / 1000.0;
        assert_eq!(area(&model), 14.0);
        let mut edit = |after: Option<Element>, model: &mut Model| {
            let before = f.data.elements.remove(&roof[1]);
            if let Some(e) = &after {
                f.data.elements.insert(roof[1], e.clone());
            }
            let c = Change { id: roof[1], before: before.clone().map(Item::Element), after: after.map(Item::Element) };
            model.update(&f.data, &mut scene, &[c]);
            before
        };
        // 片方の屋根を消すと、その側は階の高さに戻り、元に戻すと再び合う
        let old = edit(None, &mut model);
        assert_eq!(area(&model), 13.0);
        edit(old.clone(), &mut model);
        assert_eq!(area(&model), 14.0);
        let mut up = old.unwrap();
        up.points_mut()[0].dz += 200.0;
        edit(Some(up), &mut model);
        assert_eq!(area(&model), 14.4);
    }

    #[test]
    fn layers_fill_the_whole_thickness() {
        let mut f = Fixture::new();
        let w = f.ty(Role::Wall, Material::Panel, Section::Plate { t: 160.5 });
        f.data.types.get_mut(&w).unwrap().layers = crate::layers::set(0);
        let window = Opening { at: 1000.0, sill: 900.0, w: 1600.0, h: 1200.0, fill: Fill::Window, flip: 0 };
        let a = f.wall(w, [0.0, 0.0], [5000.0, 0.0], vec![window]);
        f.wall(w, [5000.0, 0.0], [5000.0, 4000.0], vec![]);
        let (mut model, mut scene) = (Model::default(), Scene::default());
        model.rebuild(&f.data, &mut scene);
        let list = model.layers(&f.data, a);
        assert_eq!(list.len(), 5);
        let volume = |s: &Solid| s.params.as_ref().map_or(8.0 * s.half.element_product() as f64, |(k, p)| geometry::build(*k, p).volume() as f64);
        let sum: f64 = list.iter().map(|l| volume(&l.1)).sum();
        assert!((sum / model.net[&a].volume - 1.0).abs() < 0.01, "{sum} {}", model.net[&a].volume);
        // 1層目は進行方向の右（y が負の側）
        assert!((list[0].1.center.y + (160.5 / 2.0 - 8.0) / 1000.0).abs() < 1e-6);
    }

    #[test]
    fn type_and_level_changes_equal_full_rebuild() {
        use crate::build::{Template, create};
        use crate::doc::Doc;
        let list = |s: &Scene, m: &Model| {
            let mut v: Vec<_> = (0..s.chunks.len()).flat_map(|c| s.chunk_range(c)).map(|k| {
                let i = &s.instances[k];
                (s.ids[k], i.center.map(f32::to_bits), i.half.map(f32::to_bits), i.rot.map(f32::to_bits), i.style, (!i.is_box()).then(|| m.shape(i.shape).params.clone()).map(|p| p.iter().map(|v| v.to_bits()).collect::<Vec<_>>()))
            }).collect();
            v.sort();
            v
        };
        for (n, t) in [Template::House, Template::Home, Template::Concrete, Template::Twisted].into_iter().enumerate() {
            let mut d = Doc::open(&crate::doc::tests::temp(&format!("derive-types-{n}"))).unwrap();
            create(&mut d, t);
            let (mut model, mut scene) = (Model::default(), Scene::default());
            model.rebuild(&d.data, &mut scene);
            let types: Vec<Id> = { let used: HashSet<Id> = d.data.elements.values().map(|e| e.ty).collect(); d.data.types.keys().filter(|i| used.contains(i)).copied().collect() };
            let levels: Vec<Id> = d.data.sorted_levels().iter().map(|l| l.0).collect();
            for step in 0..types.len() * 3 + levels.len() * 2 {
                let mut items = vec![];
                if step < types.len() * 3 {
                    // 仕上げ、断面の順に変える
                    let id = types[step / 3];
                    let mut t = d.data.types[&id].clone();
                    if step % 3 == 0 {
                        t.finish = (t.finish + 3) % 12;
                    } else {
                        let k = if step % 3 == 1 { 1.5 } else { 0.7 };
                        match &mut t.section {
                            Section::Rect { b, h } => (*b, *h) = (*b * k, *h * k),
                            Section::Plate { t } => *t *= k,
                            Section::Round { d, .. } | Section::Gutter { d, .. } => *d *= k,
                            Section::H { h, b, .. } | Section::Tube { b, h, .. } | Section::Angle { h, b, .. } | Section::Channel { h, b, .. } | Section::Lip { h, b, .. } | Section::Tee { h, b, .. } => (*b, *h) = (*b * k, *h * k),
                            Section::Block { w, .. } => *w *= k,
                        }
                    }
                    items.push((id, Some(Item::Type(t))));
                } else {
                    // ある階から上を上げる。2回に1回は、同時に部材も1つ動かす。
                    let from = (step - types.len() * 3) % levels.len();
                    for l in &levels[from..] {
                        let mut v = d.data.levels[l].clone();
                        v.z += 150.0;
                        items.push((*l, Some(Item::Level(v))));
                    }
                    if step % 2 == 0 {
                        let id = *d.data.elements.keys().min().unwrap();
                        let mut e = d.data.elements[&id].clone();
                        e.map_xy(|p| p + 300.0);
                        items.push((id, Some(Item::Element(e))));
                    }
                }
                let changes = d.commit("変更", items);
                model.update(&d.data, &mut scene, &changes);
                scene.check();
                let (mut full, mut expect) = (Model::default(), Scene::default());
                full.rebuild(&d.data, &mut expect);
                assert!(list(&scene, &model) == list(&expect, &full), "{t:?} の {step} 回目の変更で違いが出た");
            }
            // まとめて元に戻しても一致する
            while let Ok(c) = d.travel(false) {
                if c.is_empty() || d.data.elements.is_empty() { break; }
                model.update(&d.data, &mut scene, &c);
            }
        }
    }

    /// 隣の部材を高さで絞っても、絞らずに全階を調べたときと同じ立体になる
    #[test]
    fn narrowing_by_height_does_not_change_solids() {
        for (n, template) in [Template::Villa, Template::Office, Template::Spiral, Template::Library].into_iter().enumerate() {
            let path = std::env::temp_dir().join(format!("light-bim-narrow-{n}-{}.lbim", std::process::id()));
            let _ = std::fs::remove_file(&path);
            let mut d = Doc::open(&path).unwrap();
            create(&mut d, template);
            let mut m = Model::default();
            m.rebuild(&d.data, &mut Scene::default());
            let (narrow, single) = (m.joiner(&d.data), Joiner::new(&d.data, &m.plan));
            let mut all = m.joiner(&d.data);
            let r = all.ready.as_mut().unwrap();
            r.rows.iter_mut().for_each(|r| (r.lo, r.hi) = (f32::MIN, f32::MAX));
            r.cells.values_mut().for_each(|c| c.tall = f32::INFINITY);
            for (id, e) in &d.data.elements {
                let show = |j: &Joiner| format!("{:?}", j.solid(*id, e));
                let want = show(&all);
                assert_eq!(show(&narrow), want, "{template:?} {id}");
                assert_eq!(show(&single), want, "{template:?} {id}");
            }
            drop(d);
            let _ = std::fs::remove_file(&path);
        }
    }

    #[test]
    fn near_finds_every_snap_point_and_axis() {
        use crate::build::{Template, create};
        use crate::doc::Doc;
        let mut x = 88172645463325252u64;
        let mut rand = || { x ^= x << 13; x ^= x >> 7; x ^= x << 17; (x % 10_000) as f64 / 10_000.0 };
        for (n, t) in [Template::Home, Template::Twisted].into_iter().enumerate() {
            let mut d = Doc::open(&crate::doc::tests::temp(&format!("derive-near-{n}"))).unwrap();
            create(&mut d, t);
            let (mut model, mut scene) = (Model::default(), Scene::default());
            model.rebuild(&d.data, &mut scene);
            let ids: Vec<Id> = { let mut v: Vec<Id> = d.data.elements.keys().copied().collect(); v.sort(); v };
            for step in 0..300 {
                if step % 3 == 0 {
                    // 編集しながらでも、索引がずれないこと
                    let id = ids[(rand() * ids.len() as f64) as usize];
                    let after = d.data.elements.get(&id).cloned().filter(|_| rand() > 0.2).map(|mut e| { let v = DVec2::new(rand(), rand()) * 4000.0; e.map_xy(|p| p + v); Item::Element(e) });
                    let c = d.commit("動かす", vec![(id, after)]);
                    model.update(&d.data, &mut scene, &c);
                }
                let (p, r) = (DVec2::new(rand() * 60_000.0 - 10_000.0, rand() * 60_000.0 - 10_000.0), 50.0 + rand() * 900.0);
                let found: HashSet<Id> = model.near(p, r).unwrap().into_iter().collect();
                for (id, e) in &d.data.elements {
                    let mut points = vec![];
                    let mut line = f64::MAX;
                    match &e.body {
                        Body::Slab { outline, slope: [0.0, 0.0], .. } => points.extend(outline.iter().map(|p| DVec2::from(*p))),
                        Body::Member { a, b, .. } | Body::Wall { a, b, .. } | Body::Curtain { a, b, .. } => {
                            let path = e.path().unwrap();
                            points.extend([a.xy(), b.xy()]);
                            points.push(if path.theta == 0.0 { (a.xy() + b.xy()) / 2.0 } else { path.point(path.len() / 2.0) });
                            points.extend(path.center());
                            line = path.nearest(p).0;
                        }
                        Body::Stair { a, b, .. } | Body::Shell { a, b, .. } => points.extend([a.xy(), b.xy(), (a.xy() + b.xy()) / 2.0]),
                        _ => {}
                    }
                    if line <= r || points.iter().any(|q| q.distance(p) <= r) {
                        assert!(found.contains(id), "{t:?}：{id} が見つからない {e:?}");
                    }
                }
            }
        }
    }

    impl Fixture {
        /// 傾いた壁。1階の床から2階の床まで。
        fn leaning(&mut self, ty: Id, a: [f64; 2], b: [f64; 2], lean: f64, openings: Vec<Opening>) -> Id {
            let id = self.wall(ty, a, b, openings);
            let Body::Wall { lean: l, .. } = &mut self.data.elements.get_mut(&id).unwrap().body else { unreachable!() };
            *l = lean;
            id
        }
        /// 壁を、幾何カーネルの立体にする
        fn kernel(&self, id: Id) -> bim_kernel::Body {
            let s = self.solid(id);
            let b = crate::carve::solid(&s, DVec3::ZERO).unwrap_or_else(|e| panic!("{id}: {e}"));
            assert!((b.volume() / s.net.volume - 1.0).abs() < 1e-4, "数量と形の体積が違う: {} {}", s.net.volume, b.volume());
            b
        }
    }

    #[test]
    fn leaning_walls_have_expected_size() {
        let mut f = Fixture::new();
        let w = f.ty(Role::Wall, Material::Concrete, Section::Plate { t: 200.0 });
        let window = Opening { at: 2000.0, sill: 900.0, w: 1600.0, h: 1200.0, fill: Fill::Open, flip: 0 };
        let id = f.leaning(w, [1000.0, 2000.0], [7000.0, 2000.0], 20.0, vec![window]);
        let (tan, cos) = (20f64.to_radians().tan(), 20f64.to_radians().cos());
        let net = f.solid(id).net;
        // 厚さは壁に直角に測る。面積は壁の面に沿って測る。
        assert!((net.area - (6.0 * 3.0 - 1.6 * 1.2) / cos).abs() < 1e-9);
        assert!((net.volume - net.area * 0.2).abs() < 1e-9);
        let (lo, hi) = f.kernel(id).bounds().unwrap();
        let wide = 0.1 / cos;
        for (got, want) in lo.into_iter().chain(hi).zip([1.0, 2.0 - wide, 0.0, 7.0, 2.0 + wide + 3.0 * tan, 3.0]) {
            assert!((got - want).abs() < 2e-5, "{lo:?} {hi:?}");
        }
        // 層の体積の合計は、全体と同じ
        let e = f.data.elements[&id].clone();
        let mut plan = Plan::default();
        f.data.elements.iter().for_each(|(i, e)| plan.insert(*i, e, &f.data));
        let j = Joiner::new(&f.data, &plan);
        let parts: f64 = [(0.0, 50.0), (50.0, 120.0), (170.0, 30.0)].iter().map(|s| j.slice(id, &e, Some(*s)).unwrap().net.volume).sum();
        assert!((parts - net.volume).abs() < 1e-9);
    }

    /// 傾きも厚さも違う壁の角と、突き当たりで、隙間も重なりもないこと
    #[test]
    fn leaning_corners_fit_exactly() {
        use bim_kernel::Op;
        let (a, b, c) = ([0.0, 0.0], [6000.0, 0.0], [6000.0, 5000.0]);
        let slanting = [8500.0, 4000.0];
        for (name, p, q, first, second, thick) in [
            ("内へ", b, c, 15.0, 15.0, [200.0, 200.0]),
            ("外へ", b, c, -15.0, -15.0, [200.0, 200.0]),
            ("片方だけ", b, c, 0.0, 25.0, [200.0, 200.0]),
            ("片方だけ（逆）", b, c, -25.0, 0.0, [200.0, 200.0]),
            ("傾きと厚さが違う", b, c, 10.0, -20.0, [250.0, 150.0]),
            ("直角でない角", b, slanting, 12.0, 20.0, [200.0, 200.0]),
            ("向きが逆の壁", c, b, 15.0, -15.0, [200.0, 200.0]),
        ] {
            let mut f = Fixture::new();
            let [t, u] = thick.map(|t| f.ty(Role::Wall, Material::Concrete, Section::Plate { t }));
            let (i, j) = (f.leaning(t, a, b, first, vec![]), f.leaning(u, p, q, second, vec![]));
            let (x, y) = (f.kernel(i), f.kernel(j));
            let both = x.combine(&y, Op::Intersect).unwrap();
            assert!(both.volume() < 1e-5, "{name}: 重なり {}", both.volume());
            // 角の面が一致する：2つの壁の頂点のうち、相手にもあるものがちょうど4つ
            let points = |b: &bim_kernel::Body| b.shell().unwrap().verts;
            let near = |p: &[f64; 3], v: &[[f64; 3]]| v.iter().any(|q| DVec3::from(*p).distance(DVec3::from(*q)) < 3e-5);
            let (v, w) = (points(&x), points(&y));
            assert_eq!(v.iter().filter(|p| near(p, &w)).count(), 4, "{name}: {v:?} {w:?}");
        }
    }

    /// 四方が内へ倒れた壁。外側と内側の、四角錐台の体積の差になる。
    #[test]
    fn four_leaning_walls_make_a_frustum() {
        let mut f = Fixture::new();
        let w = f.ty(Role::Wall, Material::Concrete, Section::Plate { t: 200.0 });
        let ring = [[0.0, 0.0], [8000.0, 0.0], [8000.0, 6000.0], [0.0, 6000.0]];
        let ids: Vec<Id> = (0..4).map(|i| f.leaning(w, ring[i], ring[(i + 1) % 4], 18.0, vec![])).collect();
        let k = 18f64.to_radians().tan();
        let half = 0.1 / 18f64.to_radians().cos();
        // 高さ z での外周の面積を、0 から 3 まで積分する
        let solid = |out: f64| {
            let side = |l: f64, z: f64| l + 2.0 * out - 2.0 * k * z;
            [(0.0, 1.0), (1.5, 4.0), (3.0, 1.0)].iter().map(|(z, w)| side(8.0, *z) * side(6.0, *z) * w).sum::<f64>() * 3.0 / 6.0
        };
        let want = solid(half) - solid(-half);
        let sum: f64 = ids.iter().map(|i| f.solid(*i).net.volume).sum();
        assert!((sum - want).abs() < 1e-6, "{sum} {want}");
        let mut all = f.kernel(ids[0]);
        for i in &ids[1..] {
            all = all.combine(&f.kernel(*i).align(&all).unwrap().body, bim_kernel::Op::Union).unwrap();
        }
        assert!((all.volume() - want).abs() < 1e-3, "{} {want}", all.volume());
        // 途中に突き当たる壁は、傾いた面で止まる
        let t = f.wall(w, [4000.0, 0.0], [4000.0, 6000.0], vec![]);
        for i in [ids[0], ids[2]] {
            let both = f.kernel(t).combine(&f.kernel(i), bim_kernel::Op::Intersect).unwrap();
            assert!(both.volume() < 1e-5, "突き当たりの重なり {}", both.volume());
        }
        let inner = 6.0 * 3.0 - 2.0 * (half * 3.0 + k * 4.5);
        assert!((f.solid(t).net.volume - inner * 0.2).abs() < 1e-6, "{} {inner}", f.solid(t).net.volume);
    }

    /// 傾きを変えたとき、隣の壁も合わせて直り、全体を求め直した結果と同じになる
    #[test]
    fn leaning_updates_neighbours_and_survives_transforms() {
        let mut f = Fixture::new();
        let w = f.ty(Role::Wall, Material::Concrete, Section::Plate { t: 200.0 });
        let door = Opening { at: 3000.0, sill: 0.0, w: 900.0, h: 2000.0, fill: Fill::Open, flip: 0 };
        let i = f.leaning(w, [0.0, 0.0], [6000.0, 0.0], 0.0, vec![door]);
        let j = f.wall(w, [6000.0, 0.0], [6000.0, 5000.0], vec![]);
        let (mut m, mut scene) = (Model::default(), Scene::default());
        m.rebuild(&f.data, &mut scene);
        let before = f.data.elements[&i].clone();
        let mut after = before.clone();
        let Body::Wall { lean, .. } = &mut after.body else { unreachable!() };
        *lean = 14.0;
        f.data.elements.insert(i, after.clone());
        m.update(&f.data, &mut scene, &[Change { id: i, before: Some(Item::Element(before)), after: Some(Item::Element(after.clone())) }]);
        let mut full = Model::default();
        full.rebuild(&f.data, &mut Scene::default());
        assert_eq!((m.net[&i], m.net[&j]), (full.net[&i], full.net[&j]));
        assert_ne!(m.net[&j].volume, 5.0 * 3.0 * 0.2, "鉛直な隣の壁も、角に合わせて変わる");
        // 始点と終点の入れ替え、鏡映では、倒れる向きが建物の中で保たれる
        let shape = |f: &Fixture| f.kernel(i).bounds().unwrap();
        let old = shape(&f);
        f.data.elements.insert(i, crate::edit::reverse(&after));
        let new = shape(&f);
        assert!((0..3).all(|k| (old.0[k] - new.0[k]).abs() < 2e-5 && (old.1[k] - new.1[k]).abs() < 2e-5), "{old:?} {new:?}");
        f.data.elements.remove(&j);
        f.data.elements.insert(i, after.clone());
        let old = shape(&f);
        f.data.elements.insert(i, crate::edit::moved(&after, |p| DVec2::new(p.x, -p.y)));
        let new = shape(&f);
        assert!((old.0[1] + new.1[1]).abs() < 2e-5 && (old.1[1] + new.0[1]).abs() < 2e-5, "{old:?} {new:?}");
        // 円弧の壁と、屋根に合わせる壁では、傾きを使わない
        let Body::Wall { bulge, .. } = &mut after.body else { unreachable!() };
        *bulge = 0.3;
        assert_eq!(after.lean(), 0.0);
    }

}
