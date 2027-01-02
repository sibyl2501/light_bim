//! 部材のパラメータから、仕口（部材どうしの取り合い）を考慮した立体を求める。
//!
//! - RC・鉄骨：柱が優先。梁は柱の面で止まる
//! - 木：梁が優先。管柱は梁の下端で止まり、通し柱（梁より上へ続く柱）では梁が止まる
//! - 小梁は大梁の側面で止まり、梁どうしの角は一方を優先して隙間なく納める
//! - 壁どうしの角は留め、柱に当たる壁は柱の面で、梁の下の壁は梁の下端で止まる
//!
//! 結果は保存しない。部材を変更したら、近くの部材だけを求め直す。
//!
//! 1つの部材の立体（Solid）は、相手を探す → 両端や上端を詰める → 断面や輪郭を押し出す、の順に求める。
//! - Plan：平面を2m角の区画に分け、区画から部材を引く索引。相手を探すのに使う
//! - Bar：線材1本を、端点の座標、断面の寸法、基準線からの上下のずれに直したもの
//! - Joiner::solid：入口。部材の種類ごとに member（線材）、wall、slab などを呼ぶ
//! - Joiner::trim、post_range：梁の端と柱の上下を詰める長さ
//! - Joiner::wall_end、wall_line：壁の両端と上端
//! - WallLine::under：上端を屋根の下面に合わせた壁

use crate::asset::{Content, split_key};
use crate::doc::{Align, Body, Data, Element, Fill, Id, Material, Opening, Role, Section, Type, risers};
use crate::geometry::{self, Hole, Kind, P2, PanelBody, Station, solid};
use crate::ids::{Build, CellMap, IdMap};
use crate::path::Path;
use crate::region::inside;
use crate::render::bvh::{self, Node};
use crate::roof::Cover;
use glam::{DMat3, DQuat, DVec2, DVec3, Vec3};
use rayon::prelude::*;
use std::collections::HashSet;

/// 位置が一致するとみなす誤差（mm）
pub const EPS: f64 = 1.0;
/// 平面の索引の、1区画の1辺（mm）。取り合いを調べる相手（`Joiner`）と、吸着先の候補（`Model::near`）を、近くの区画だけから探すために使う。結果は変わらず、探す速さだけが変わる。
pub const CELL: f64 = 2000.0;

/// 仕口を考慮した立体。寸法は m。
/// 画面（derive.rs）、図面（drawing.rs）、IFC（ifc.rs）が、どれもこの立体を元にするので、取り合いの結果がそろう。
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
/// 数量表と、IFC の数量の項目に使う。描く形には影響しない。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Net {
    pub length: f64,
    pub volume: f64,
    pub area: f64,
}

/// 部材を平面上の位置から探すための索引
#[derive(Clone, Default)]
pub struct Plan {
    pub cells: CellMap<Vec<Id>>,
    /// 吸着先になる点のうち、cells では見つからないもの（床の角、階段の端、円弧の中心など）
    pub spots: CellMap<Vec<Id>>,
    /// 屋根の面と、その平面での範囲
    pub roofs: IdMap<(DVec2, DVec2)>,
}

pub fn cell(p: DVec2) -> (i32, i32) {
    ((p.x / CELL).floor() as i32, (p.y / CELL).floor() as i32)
}

pub fn section_size(e: &Element, data: &Data) -> (f64, f64) {
    data.types.get(&e.ty).map_or((0.0, 0.0), |t| t.section.size())
}

/// 部材の軸が通る区画。断面の幅だけ広めに採る。
pub fn cells(e: &Element, (w, h): (f64, f64)) -> HashSet<(i32, i32), Build> {
    let path = match (&e.body, e.path()) {
        (Body::Member { .. } | Body::Wall { .. } | Body::Curtain { .. }, Some(p)) => p,
        _ => return HashSet::default(),
    };
    along(&path, w.max(h) + 10.0)
}

/// 線 path の、幅 r の範囲が掛かる区画
fn along(path: &Path, r: f64) -> HashSet<(i32, i32), Build> {
    let mut out = HashSet::default();
    let len = path.len();
    // 線の上に約1mおきに点を取り、その周り r の範囲に掛かる区画を集める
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
pub fn span(e: &Element, h: f64, data: &Data) -> (f64, f64) {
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
pub fn spots(e: &Element) -> HashSet<(i32, i32), Build> {
    let mut out: HashSet<(i32, i32), Build> = HashSet::default();
    match &e.body {
        Body::Slab { outline, slope: [0.0, 0.0], .. } => out.extend(outline.iter().map(|p| cell((*p).into()))),
        Body::Stair { a, b, .. } | Body::Shell { a, b, .. } => out.extend([a.xy(), b.xy(), (a.xy() + b.xy()) / 2.0].map(cell)),
        Body::Member { .. } | Body::Wall { .. } | Body::Curtain { .. } => out.extend(e.path().and_then(|p| p.center()).map(cell)),
        // 平面の線はほかの部材と取り合わないので、cells には入れず、ここに全長を入れる
        Body::Line { .. } => {
            if let Some(p) = e.path() {
                out = along(&p, 10.0);
                out.extend(p.center().map(cell));
            }
        }
        _ => {}
    }
    out
}

/// 部材 id のある区画が old から new に変わったので、区画ごとの一覧を直す
pub fn replace(cells: &mut CellMap<Vec<Id>>, id: Id, old: &HashSet<(i32, i32), Build>, new: &HashSet<(i32, i32), Build>) {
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
    /// 部材を、区画、吸着先、屋根の一覧に加える
    pub fn insert(&mut self, id: Id, e: &Element, data: &Data) {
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

/// 壁の芯からこの距離（mm）までにある柱や梁の端は、その壁に接しているとみなす
const BESIDE: f64 = 200.0;

/// 壁と水平な床を、位置から探すための階層。支えのない部材が多い建物でも、点検に時間がかからないようにする。
pub struct Boards {
    nodes: Vec<Node>,
    /// 階層の葉の順に並べた部材
    ids: Vec<Id>,
}

impl Boards {
    /// 壁と水平な床を集めて、階層を作る
    pub fn new(data: &Data) -> Boards {
        let list: Vec<(Id, (Vec3, Vec3))> = data
            .elements
            .par_iter()
            .filter_map(|(id, e)| {
                let h = section_size(e, data).0;
                let (points, more, z) = match &e.body {
                    Body::Wall { a, top, .. } => (e.path()?.points(), BESIDE, (data.z(a), data.z(top))),
                    Body::Slab { at, outline, slope: [0.0, 0.0], .. } => (outline.iter().map(|p| DVec2::from(*p)).collect(), EPS, (data.z(at) - h, data.z(at))),
                    _ => return None,
                };
                let (lo, hi) = points.iter().fold((DVec2::MAX, DVec2::MIN), |(l, h), p| (l.min(*p), h.max(*p)));
                // 円弧を折れ線にした誤差と、f32 に丸める誤差の分だけ広げる
                let more = more + 50.0;
                Some((*id, ((lo - more).extend(z.0.min(z.1) - 10.0).as_vec3(), (hi + more).extend(z.0.max(z.1) + 10.0).as_vec3())))
            })
            .collect();
        let (nodes, order) = bvh::build(&list.iter().map(|l| l.1).collect::<Vec<_>>(), 2);
        Boards { nodes, ids: order.into_iter().map(|i| list[i as usize].0).collect() }
    }

    /// 絞り込まず、全部材を調べるもの。結果を比べる試験で使う。
    #[cfg(test)]
    pub fn all(data: &Data) -> Boards {
        let ids: Vec<Id> = data.elements.keys().copied().collect();
        Boards { nodes: vec![Node { min: [f32::MIN; 3], first: 0, max: [f32::MAX; 3], count: ids.len() as u32 }], ids }
    }

    /// 平面の点 q の、高さ z の範囲に掛かる壁か床のうち、f を満たすものがあるか
    fn any(&self, q: DVec2, z: (f64, f64), f: impl Fn(Id) -> bool) -> bool {
        let (q, lo, hi) = (q.as_vec2(), z.0 as f32, z.1 as f32);
        let mut stack = vec![0usize];
        while let Some(i) = stack.pop() {
            let n = &self.nodes[i];
            if q.x < n.min[0] || q.x > n.max[0] || q.y < n.min[1] || q.y > n.max[1] || hi < n.min[2] || lo > n.max[2] {
                continue;
            }
            let first = n.first as usize;
            if n.count == 0 {
                stack.extend([first, first + 1]);
            } else if self.ids[first..first + n.count as usize].iter().any(|id| f(*id)) {
                return true;
            }
        }
        false
    }
}

/// 線材1本を、仕口の計算に使う値へ直したもの
#[derive(Clone, Copy)]
pub struct Bar {
    pub id: Id,
    pub a: DVec3,
    pub b: DVec3,
    /// 断面の幅とせい（mm）
    w: f64,
    h: f64,
    roll: f64,
    path: Path,
    arch: f64,
    post: bool,
    timber: bool,
    pub role: Role,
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
        // 傾いた柱（水平なずれが高さより小さいもの）も、柱として梁や壁を止める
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
        // 断面の辺が x 軸と y 軸に平行になる向きに回してから測る
        let r = DVec2::from_angle(-self.roll);
        let (q, d) = (r.rotate(p - self.axis(z)), r.rotate(d));
        let half = DVec2::new(self.w, self.h) / 2.0;
        if q.x.abs() > half.x + EPS || q.y.abs() > half.y + EPS {
            return None;
        }
        // 1つの軸について、位置 q から d の向きにある面までの距離。2つの軸のうち、先に当たる方を答えにする。
        let side = |q: f64, d: f64, h: f64| if d.abs() < 1e-9 { f64::MAX } else { (h - q * d.signum()) / d.abs() };
        Some(side(q.x, d.x, half.x).min(side(q.y, d.y, half.y)).max(0.0))
    }
    /// 平面で見て、点 p が軸線上（両端を含む）にあるか。端からの距離の近い方を返す。
    fn passes(&self, p: DVec2, tolerance: f64) -> Option<f64> {
        let (off, t) = self.path.nearest(p);
        (off <= tolerance).then(|| t.min(self.path.len() - t))
    }
}

pub fn overlap(a: (f64, f64), b: (f64, f64)) -> bool {
    a.0 < b.1 - EPS && b.0 < a.1 - EPS
}

/// 部材どうしの取り合いを計算する。
/// 多くの部材を続けて求めるときは prepared、1つか数個だけなら new で作る。
// Rust の文法：'a はライフタイム（参照が有効な範囲）の名前。Joiner は data と plan を複製せずに借りていて、
// 「Joiner を使っている間は、借りた元が残っている」ことをコンパイラーが確かめる。借りている間に元を書き換えるコードも、コンパイルエラーになる。
pub struct Joiner<'a> {
    data: &'a Data,
    plan: &'a Plan,
    /// 先に求めておいた線材。多くの部材を求め直すとき、隣の部材から何度も使われるので、計算を1回で済ませる。
    pub ready: Option<Ready>,
}

/// 先に求めた線材と、番号から引く表
pub struct Ready {
    bars: Vec<Bar>,
    /// 番号から bars の位置を引く表。なければ u32::MAX。
    at: Vec<u32>,
    /// Plan の区画ごとの部材を、高さの範囲と一緒に1列に並べたものと、区画から引く範囲。
    /// 高層の建物では、同じ区画に全階の部材が入る。高さが合わない部材を、中身を読まずに飛ばすために使う。
    /// 区画の中では低い順に並べ、高さで二分探索する。
    pub rows: Vec<Row>,
    pub cells: CellMap<Rows>,
}

/// 1つの区画の、rows の中の範囲と、いちばん高い部材の高さ
pub struct Rows {
    first: u32,
    end: u32,
    pub tall: f32,
}

/// 区画に入っている部材1つ。高さの単位は mm。
#[derive(Clone, Copy)]
pub struct Row {
    pub lo: f32,
    pub hi: f32,
    id: Id,
}

impl Ready {
    fn get(&self, id: Id) -> Option<Bar> {
        self.bars.get(*self.at.get(id as usize)? as usize).copied()
    }
}

impl<'a> Joiner<'a> {
    pub fn new(data: &'a Data, plan: &'a Plan) -> Self {
        Joiner { data, plan, ready: None }
    }

    /// すべての線材を先に求めておく
    pub fn prepared(data: &'a Data, plan: &'a Plan) -> Self {
        // 必要な分だけを1度に確保し、少しずつ求めて詰める。伸ばしながら確保すると、使い終わった領域が残りやすい。
        // 続けて作った部材は近くにあることが多いので、番号の順に並べて、隣の部材を読むときのキャッシュミスを減らす。
        let mut list: Vec<(&Id, &Element)> = data.elements.iter().filter(|(_, e)| matches!(e.body, Body::Member { .. })).collect();
        list.par_sort_unstable_by_key(|e| e.0);
        let mut bars: Vec<Bar> = Vec::with_capacity(list.len());
        for part in list.chunks(1 << 13) {
            bars.extend(part.par_iter().filter_map(|(i, e)| Bar::new(**i, e, data)).collect::<Vec<_>>());
        }
        // 番号から bars の位置を引く表。番号は小さい整数なので、ハッシュ表より配列の方が速い。
        let mut at = vec![u32::MAX; bars.iter().map(|b| b.id as usize + 1).max().unwrap_or(0)];
        for (k, b) in bars.iter().enumerate() {
            at[b.id as usize] = k as u32;
        }
        let top = data.elements.keys().max().map_or(0, |i| *i as usize + 1);
        // 全部材の高さの範囲を、番号の順に並べる
        let mut spans = vec![(f32::MIN, f32::MAX); top];
        let list: Vec<(&Id, &Element)> = data.elements.iter().collect();
        for part in list.chunks(1 << 14) {
            // f32 に丸めても範囲が狭くならないように、EPS だけ広げる
            let found: Vec<(f32, f32)> = part.par_iter().map(|(_, e)| span(e, section_size(e, data).1, data)).map(|(lo, hi)| ((lo - EPS) as f32, (hi + EPS) as f32)).collect();
            for ((id, _), s) in part.iter().zip(found) {
                spans[**id as usize] = s;
            }
        }
        // Plan の区画ごとに、部材を低い順に並べ直し、1列にまとめる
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

    pub fn bar(&self, id: Id) -> Option<Bar> {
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
                // いちばん高い部材の高さを足しても lo に達しない低い部材と、hi より上から始まる部材を除く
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
    pub fn bars(&self, p: DVec2, except: Id, z: (f64, f64)) -> impl Iterator<Item = Bar> {
        self.near(p, except, z).filter_map(|i| self.bar(i)).filter(|b| !b.loose)
    }

    /// 線材の端を詰める長さ（負なら伸ばす）。end は端の位置、dir は部材の内側へ向かう向き。
    ///
    /// 次の順に調べ、当てはまったところで決める。
    /// 1. 端が柱の中にあれば、柱の面まで詰める
    /// 2. 水平な梁の端が、ほかの梁の途中に当たれば、その側面まで詰める（T字）
    /// 3. 端どうしが集まる角では、優先する梁を相手の外側の面まで伸ばし、ほかの梁をその側面まで詰める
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
            // 角度を付けて当たるときは、側面までの距離が「幅の半分 ÷ sin」に伸びる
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
        // 向き d の梁の反対側に、一直線に続く梁があるか。あれば、合わせて1本の通った梁として扱う。
        let straight = |d: DVec2, id: Id| {
            dir.dot(d) < -0.999 && id != m.id || ends.iter().any(|(e, o)| o.id != id && e.dot(d) < -0.999)
        };
        let crossing: Vec<_> = ends.iter().filter(|(d, _)| d.perp_dot(dir).abs() > 0.05).collect();
        let mine = straight(dir, m.id);
        let paired: Vec<_> = crossing.iter().filter(|(d, o)| straight(*d, o.id)).collect();
        // 相手の芯から側面までの距離を、この梁の向きに測ったもの
        let reach = |(d, o): &(DVec2, &Bar)| o.w / 2.0 / d.perp_dot(dir).abs();
        // せいの大きい方、同じなら先に置いた方を優先する
        let wins = |o: &Bar| (m.h, std::cmp::Reverse(m.id)) > (o.h, std::cmp::Reverse(o.id));
        if mine {
            // 一直線に続く相手がいる。交わる組がなければ、そのまま突き付ける
            paired.iter().filter(|c| !wins(c.1)).map(|c| reach(c)).fold(0.0, f64::max)
        } else if !paired.is_empty() {
            // 相手だけが一直線に続いている。T字と同じように、その側面で止める。
            paired.iter().map(|c| reach(c)).fold(0.0, f64::max)
        } else if crossing.iter().all(|c| wins(c.1)) {
            // 角でせいがいちばん大きい。相手の外側の面まで伸ばして、角を埋める。交わる相手がいなければ 0 になる。
            -crossing.iter().map(|c| reach(c)).fold(0.0, f64::max)
        } else {
            // 優先する梁がほかにあるので、その側面で止める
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
            // 柱の上端に載る梁：柱を梁の下端で止める
            if top >= m.b.z - EPS && bottom < m.b.z - EPS && bottom > m.a.z + EPS {
                hi = hi.min(bottom);
            }
            // 柱の下端にある土台や梁：柱をその上端から始める
            if bottom <= m.a.z + EPS && top > m.a.z + EPS && top < m.b.z - EPS {
                lo = lo.max(top);
            }
        }
        (lo, hi.max(lo + EPS))
    }

    /// 壁の端の処理。dir は壁の内側へ向かう向き、left は壁の左向き。
    /// k は高さあたりの左へのずれ、thick は水平に測った厚さ。
    ///
    /// 柱の中で終わるなら柱の面、ほかの壁の途中に当たるならその側面で止める。
    /// 端どうしが1対1で出会う角は留めにし、3枚以上が集まる端は、芯の位置で切ったままにする。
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
            // この壁の線を左へ own、相手の線を左へ other だけ平行に動かしたとき、交点がこの壁に沿って進む長さ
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
                // e は2枚の壁の向きの二等分線。左へ1進むあいだに、壁の進む向きへ along / across だけずれる線になる。
                let e = (dir + o).normalize_or_zero();
                let (along, across) = (e.dot(ahead), e.dot(left));
                end(0.0, if across.abs() < 1e-6 { 0.0 } else { (along / across).clamp(-3.0, 3.0) })
            }
            // 傾きが違うと水平に測った厚さも違うので、内側の面どうし、外側の面どうしが交わる向きに切る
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
    pub fn slice(&self, id: Id, e: &Element, slice: Option<(f64, f64)>) -> Option<Solid> {
        let ty = self.data.types.get(&e.ty)?;
        match &e.body {
            Body::Member { .. } => {
                let ready = self.ready.as_ref().and_then(|r| r.get(id));
                self.member(&ready.or_else(|| Bar::new(id, e, self.data))?, &ty.section)
            },
            Body::Wall { .. } => self.wall(id, e, ty, slice),
            Body::Curtain { .. } => self.curtain(id, e, ty),
            Body::Railing { .. } => self.railing(e, ty),
            Body::Object { .. } => self.object(e, ty),
            Body::Mesh { .. } => self.mesh(e),
            Body::Spiral { .. } => self.spiral(e),
            Body::Shell { .. } => self.shell(e, ty),
            Body::Slab { .. } => self.slab(e, ty, slice),
            Body::Stair { .. } => self.stair(e, ty),
            Body::Line { .. } => None,
        }
    }

    /// 壁：端と上端を相手に合わせ、開口を抜く。slice は slice の説明と同じ。
    fn wall(&self, id: Id, e: &Element, ty: &Type, slice: Option<(f64, f64)>) -> Option<Solid> {
        let Body::Wall { a, top, offset, openings, attach, .. } = &e.body else { return None };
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

    /// カーテンウォール
    fn curtain(&self, id: Id, e: &Element, ty: &Type) -> Option<Solid> {
        let Body::Curtain { a, top, offset, u, v, .. } = &e.body else { return None };
        let (face, depth) = ty.section.size();
        let w = self.wall_line(id, e.path()?, (self.data.z(a), self.data.z(top)), true, 0.0, depth)?;
        let (l, h) = ((w.l1 - w.l0) / 1000.0, (w.z1 - w.z0) / 1000.0);
        let m = |v: f64| (v / 1000.0) as f32;
        let body = PanelBody::Curtain { u: m(u.max(100.0)), v: m(v.max(100.0)), face: m(face), depth: m(depth), frame: ty.finish.min(4), glass: ty.inner.min(3) };
        Some(w.solid(*offset, depth, &body, Net { length: l, volume: 0.0, area: l * h }))
    }

    /// 手すり。始点と終点の高さが違えば、勾配に沿わせる。
    fn railing(&self, e: &Element, ty: &Type) -> Option<Solid> {
        let Body::Railing { a, b, style, .. } = &e.body else { return None };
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

    /// 部品
    fn object(&self, e: &Element, ty: &Type) -> Option<Solid> {
        let Body::Object { at, angle, flip } = &e.body else { return None };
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

    /// 取り込んだ立体
    fn mesh(&self, e: &Element) -> Option<Solid> {
        let Body::Mesh { at, angle, flip, shape, cuts } = &e.body else { return None };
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

    /// らせん階段
    fn spiral(&self, e: &Element) -> Option<Solid> {
        let Body::Spiral { at, top, radius, start, turn, steps } = &e.body else { return None };
        let (z0, z1) = (self.data.z(at), self.data.z(top));
        let (h, r) = ((z1 - z0) / 1000.0, radius / 1000.0);
        if h < 0.1 || r < 0.3 {
            return None;
        }
        let n = risers(z1 - z0, *steps) as f64;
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

    /// ヴォールトの曲面
    fn shell(&self, e: &Element, ty: &Type) -> Option<Solid> {
        let Body::Shell { a, b, width, arch } = &e.body else { return None };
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

    /// 床、屋根、天井：輪郭と穴を、勾配を付けて厚さの分だけ押し出す
    fn slab(&self, e: &Element, ty: &Type, slice: Option<(f64, f64)>) -> Option<Solid> {
        let Body::Slab { at, outline, holes, slope } = &e.body else { return None };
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

    /// 直線の階段
    fn stair(&self, e: &Element, ty: &Type) -> Option<Solid> {
        let Body::Stair { a, b, width, steps } = &e.body else { return None };
        let (pa, pb) = (self.data.at(a), self.data.at(b));
        let (run, rise) = ((pb - pa).truncate().length(), pb.z - pa.z);
        if run < EPS || rise < EPS {
            return None;
        }
        let n = risers(rise, *steps) as f64;
        let (tread, riser) = (run / n, rise / n);
        // 段裏の厚さは勾配に直角に測る。ここでは鉛直に測った長さが要るので、cos で割る。
        let waist = ty.section.size().0 / (tread / (tread * tread + riser * riser).sqrt());
        // 横から見た輪郭。下の端から段を上り、上の端で段裏の厚さだけ下がって、斜めに戻る。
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
            // 平面で円弧になっている部材と、反りのある部材は、軸に沿って断面を動かして作る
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
            // k は、平面で1進む間の動き。trim の長さは平面で測るので、勾配があっても水平な長さで詰められる。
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
        // 端を直角に切る矩形断面は、直方体のままで表せる。形状を作らずに済み、表示も速い。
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
    // 平面と鉛直面の円弧のうち、細かく分ける方に合わせる
    let n = path.segments().max(profile.segments());
    let frame = DVec2::from_angle(-(path.b - path.a).to_angle());
    let grade = (z.1 - z.0) / len;
    // 円弧上の位置 t での、断面の中心と、断面の横と上の向き。芯の両端を結ぶ線を x 軸とする座標で求める。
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
    ///
    /// 1. 上端の線が折れる可能性のある位置（at）を集める
    /// 2. 位置の間ごとに、壁の右の面と左の面での屋根の高さを調べ、上端の線（tops）を作る
    /// 3. 開口を、上端の線より下に収める
    /// 4. 面積と体積を求め、板の立体にする
    fn under(&self, covers: &[Cover], offset: f64, t: f64, openings: &[Opening], layer: bool) -> Option<Solid> {
        let stops = self.stops(offset, t);
        // 位置 s での留めの傾き。区切りの間は直線で補う。
        let shear = |s: f64| {
            let k = stops.partition_point(|v| v.0 <= s).clamp(1, stops.len() - 1);
            let (a, b) = (stops[k - 1], stops[k]);
            a.1 + (b.1 - a.1) * ((s - a.0) / (b.0 - a.0)).clamp(0.0, 1.0)
        };
        // 位置 s での、壁の面の平面上の点。side は -1 が右の面、0 が中央、1 が左の面。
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
        // 上端の線の点：[位置, 右の面の高さ, 左の面の高さ]。高さは壁の下端から測る。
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
        // 区間 s0〜s1 での、上端のいちばん低い高さ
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

impl Joiner<'_> {
    /// 部材 m の端 p が、他の部材に接しているか
    pub fn touching(&self, p: DVec3, m: &Bar, boards: &Boards) -> bool {
        let q = p.truncate();
        // 上下に 60mm までの隙間は、接しているとみなす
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
        bar || boards.any(q, z, |id| id != m.id && self.data.elements.get(&id).is_some_and(|e| match &e.body {
            Body::Wall { a, top, .. } => {
                overlap(z, (self.data.z(a), self.data.z(top) + 1.0)) && e.path().is_some_and(|p| p.nearest(q).0 < BESIDE)
            }
            Body::Slab { at, outline, slope: [0.0, 0.0], .. } => {
                let top = self.data.z(at);
                let t = self.data.types.get(&e.ty).map_or(0.0, |t| t.section.size().0);
                overlap(z, (top - t, top + 1.0)) && inside(q, outline)
            }
            _ => false,
        }))
    }
}
