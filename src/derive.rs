//! 部材のパラメータから、仕口（部材どうしの取り合い）を考慮した立体を求める。
//!
//! - RC・鉄骨：柱が優先。梁は柱の面で止まる
//! - 木：梁が優先。管柱は梁の下端で止まり、通し柱（梁より上へ続く柱）では梁が止まる
//! - 小梁は大梁の側面で止まり、梁どうしの角は一方がもう一方を勝たせて隙間なく納める
//! - 壁どうしの角は留め、柱に当たる壁は柱の面で、梁の下の壁は梁の下端で止まる
//!
//! 結果は保存しない。部材を変更したら、近くの部材だけを求め直す。

use crate::doc::{Align, Body, Change, Data, Element, Id, Item, Material, Point, Role, Section};
use crate::geometry::{self, Kind, P2, solid};
use crate::model::Shape;
use crate::scene::{BOX, CATEGORY_SHIFT, HOVERED, Instance, SELECTED, Scene};
use crate::streamer::Source;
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
    pub params: Option<Vec<f32>>,
    /// 正味の長さ（m）と体積（m³）
    pub length: f64,
    pub volume: f64,
}

/// 部材を平面上の位置から探すための索引
#[derive(Default)]
struct Plan {
    cells: HashMap<(i32, i32), Vec<Id>>,
}

fn cell(p: DVec2) -> (i32, i32) {
    ((p.x / CELL).floor() as i32, (p.y / CELL).floor() as i32)
}

/// 部材の軸が通る区画。断面の幅だけ広めに採る。
fn cells(e: &Element, data: &Data) -> HashSet<(i32, i32)> {
    let mut out = HashSet::new();
    let (a, b) = match &e.body {
        Body::Member { a, b, .. } | Body::Wall { a, b, .. } => (a.xy(), b.xy()),
        _ => return out,
    };
    let (w, h) = data.types.get(&e.ty).map_or((0.0, 0.0), |t| t.section.size());
    let r = w.max(h) + 10.0;
    let n = (a.distance(b) / (CELL / 2.0)).ceil().max(1.0) as i32;
    for i in 0..=n {
        let p = a.lerp(b, i as f64 / n as f64);
        let (lo, hi) = (cell(p - r), cell(p + r));
        for x in lo.0..=hi.0 {
            out.extend((lo.1..=hi.1).map(|y| (x, y)));
        }
    }
    out
}

impl Plan {
    fn insert(&mut self, id: Id, e: &Element, data: &Data) {
        for c in cells(e, data) {
            self.cells.entry(c).or_default().push(id);
        }
    }
    fn near(&self, p: DVec2) -> &[Id] {
        self.cells.get(&cell(p)).map_or(&[], Vec::as_slice)
    }
}

/// 線材1本を、仕口の計算に使う値へ直したもの
struct Bar {
    id: Id,
    a: DVec3,
    b: DVec3,
    /// 断面の幅とせい（mm）
    w: f64,
    h: f64,
    roll: f64,
    post: bool,
    timber: bool,
    role: Role,
    /// 端点での断面の下端・上端の、基準線からの差
    low: f64,
    high: f64,
}

impl Bar {
    fn new(id: Id, e: &Element, data: &Data) -> Option<Bar> {
        let Body::Member { a, b, roll, align } = &e.body else { return None };
        let t = data.types.get(&e.ty)?;
        let (mut a, mut b) = (data.at(a), data.at(b));
        let post = a.truncate().distance(b.truncate()) < EPS;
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
        Some(Bar { id, a, b, w, h, roll: roll.to_radians(), post, timber: t.material == Material::Timber, role: t.role, low, high })
    }
    fn level(&self) -> bool {
        !self.post && (self.a.z - self.b.z).abs() < EPS
    }
    fn dir2(&self) -> DVec2 {
        (self.b - self.a).truncate().normalize_or_zero()
    }
    /// 点 p から柱の外周まで、方向 d に測った距離。p が柱の外なら None。
    fn exit(&self, p: DVec2, d: DVec2) -> Option<f64> {
        let r = DVec2::from_angle(-self.roll);
        let (q, d) = (r.rotate(p - self.a.truncate()), r.rotate(d));
        let half = DVec2::new(self.w, self.h) / 2.0;
        if q.x.abs() > half.x + EPS || q.y.abs() > half.y + EPS {
            return None;
        }
        let side = |q: f64, d: f64, h: f64| if d.abs() < 1e-9 { f64::MAX } else { (h - q * d.signum()) / d.abs() };
        Some(side(q.x, d.x, half.x).min(side(q.y, d.y, half.y)).max(0.0))
    }
    /// 平面で見て、点 p が軸線上（両端を含む）にあるか。端からの距離の近い方を返す。
    fn passes(&self, p: DVec2, tolerance: f64) -> Option<f64> {
        let (a, d) = (self.a.truncate(), self.dir2());
        let t = (p - a).dot(d);
        let len = (self.b - self.a).truncate().length();
        let off = (p - a - d * t).length();
        (off <= tolerance && t >= -EPS && t <= len + EPS).then(|| t.min(len - t))
    }
}

fn overlap(a: (f64, f64), b: (f64, f64)) -> bool {
    a.0 < b.1 - EPS && b.0 < a.1 - EPS
}

struct Joiner<'a> {
    data: &'a Data,
    plan: &'a Plan,
}

impl Joiner<'_> {
    fn bars(&self, p: DVec2, except: Id) -> impl Iterator<Item = Bar> {
        self.plan
            .near(p)
            .iter()
            .filter(move |i| **i != except)
            .filter_map(|i| Bar::new(*i, self.data.elements.get(i)?, self.data))
    }

    /// 線材の端を詰める長さ（負なら伸ばす）。end は端の位置、dir は部材の内側へ向かう向き。
    fn trim(&self, m: &Bar, end: DVec3, dir: DVec2) -> f64 {
        let p = end.truncate();
        let z = (end.z + m.low, end.z + m.high);
        let mut cut = 0f64;
        let mut others = vec![];
        for o in self.bars(p, m.id) {
            if o.post {
                let (bottom, top) = (o.a.z, o.b.z);
                if !overlap(z, (bottom, top)) || o.role == Role::Stud {
                    continue;
                }
                // 木の管柱は梁の下端で止まるので、梁は止めない
                if m.timber && o.timber && m.role != Role::Brace && (top <= z.1 + EPS || bottom > z.0 + EPS) {
                    continue;
                }
                if let Some(d) = o.exit(p, dir) {
                    cut = cut.max(d);
                }
            } else if m.level() && o.level() && overlap(z, (o.a.z + o.low, o.a.z + o.high)) {
                others.push(o);
            }
        }
        if cut > 0.0 || !m.level() {
            return cut;
        }
        // 相手が途中を通り抜けていれば、その側面で止める
        for o in &others {
            let sin = o.dir2().perp_dot(dir).abs();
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
                if a.distance(p) < EPS { Some((o.dir2(), o)) } else if b.distance(p) < EPS { Some((-o.dir2(), o)) } else { None }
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
        if !m.timber {
            return (lo, hi);
        }
        let p = m.a.truncate();
        for o in self.bars(p, m.id).filter(|o| o.timber && o.level() && o.role != Role::Brace) {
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

    /// 壁の端の処理：(詰める長さ, 留めの傾き)。dir は壁の内側へ向かう向き、left は壁の左向き。
    fn wall_end(&self, id: Id, p: DVec2, dir: DVec2, left: DVec2, z: (f64, f64)) -> (f64, f64) {
        for o in self.bars(p, id).filter(|o| o.post && o.role == Role::Column && overlap(z, (o.a.z, o.b.z))) {
            if let Some(d) = o.exit(p, dir) {
                return (d, 0.0);
            }
        }
        let mut corner = vec![];
        for o in self.plan.near(p).iter().filter(|o| **o != id) {
            let Some(e) = self.data.elements.get(o) else { continue };
            let (Body::Wall { a, b, top, .. }, Some(t)) = (&e.body, self.data.types.get(&e.ty)) else { continue };
            if !overlap(z, (self.data.z(a), self.data.z(top))) {
                continue;
            }
            let (a, b) = (a.xy(), b.xy());
            let d = (b - a).normalize_or_zero();
            let sin = d.perp_dot(dir).abs();
            if sin < 0.05 {
                continue;
            }
            if a.distance(p) < EPS {
                corner.push(d);
            } else if b.distance(p) < EPS {
                corner.push(-d);
            } else if (p - a).perp_dot(d).abs() < EPS && (p - a).dot(d) > 0.0 && (p - b).dot(d) < 0.0 {
                return (t.section.size().0 / 2.0 / sin, 0.0);
            }
        }
        match corner[..] {
            // 2枚だけの角は、二等分線で留めにする
            [o] => {
                let e = (dir + o).normalize_or_zero();
                let (along, across) = (e.dot(DVec2::new(left.y, -left.x)), e.dot(left));
                if across.abs() < 1e-6 { (0.0, 0.0) } else { (0.0, (along / across).clamp(-3.0, 3.0)) }
            }
            _ => (0.0, 0.0),
        }
    }

    fn solid(&self, id: Id, e: &Element) -> Option<Solid> {
        let ty = self.data.types.get(&e.ty)?;
        match &e.body {
            Body::Member { .. } => self.member(&Bar::new(id, e, self.data)?, &ty.section),
            Body::Wall { a, b, top, offset, openings } => {
                let t = ty.section.size().0;
                let (z0, mut z1) = (self.data.z(a), self.data.z(top));
                let (pa, pb) = (a.xy(), b.xy());
                let len = pa.distance(pb);
                if len < EPS || z1 - z0 < EPS {
                    return None;
                }
                let dir = (pb - pa) / len;
                let left = dir.perp();
                let mid = (pa + pb) / 2.0;
                for o in self.bars(mid, id).filter(|o| o.level() && o.role != Role::Footing) {
                    let (bottom, up) = (o.a.z + o.low, o.a.z + o.high);
                    if o.dir2().perp_dot(dir).abs() < 0.01
                        && o.passes(mid, o.w / 2.0 + EPS).is_some()
                        && up >= z1 - EPS && bottom < z1 && bottom > z0 + EPS
                    {
                        z1 = bottom;
                    }
                }
                let (c0, s0) = self.wall_end(id, pa, dir, left, (z0, z1));
                let (c1, s1) = self.wall_end(id, pb, -dir, left, (z0, z1));
                let l = len - c0 - c1;
                if l < EPS {
                    return None;
                }
                let h = z1 - z0;
                let m = |v: f64| (v / 1000.0) as f32;
                // 開口は壁の中に収まる分だけを切り抜く。重なる開口は後のものを無視する。
                let mut holes: Vec<(f64, f64, f64, f64)> = openings
                    .iter()
                    .map(|o| ((o.at - c0).max(1.0), o.sill.max(0.0), (o.at - c0 + o.w).min(l - 1.0), (o.sill + o.h).min(h - 1.0)))
                    .filter(|o| o.2 - o.0 > EPS && o.3 - o.1 > EPS)
                    .collect();
                holes.sort_by(|a, b| a.0.total_cmp(&b.0));
                holes.dedup_by(|b, a| b.0 < a.2 + 1.0 && b.1 < a.3 + 1.0 && a.1 < b.3 + 1.0);
                let area = l * h - holes.iter().map(|o| (o.2 - o.0) * (o.3 - o.1)).sum::<f64>();
                let center = (pa + dir * (c0 + l / 2.0) + left * *offset).extend((z0 + z1) / 2.0) / 1000.0;
                let mut s = Solid {
                    center,
                    rot: DQuat::from_rotation_z(dir.to_angle()),
                    half: Vec3::new(m(l), m(t), m(h)) / 2.0,
                    params: None,
                    length: l / 1000.0,
                    volume: area * t / 1e9,
                };
                if !holes.is_empty() || s0 != 0.0 || s1 != 0.0 {
                    let (x, z) = (m(l) / 2.0, m(h) / 2.0);
                    let mut outer = vec![[-x, -z]];
                    let mut inner = vec![];
                    for (x0, z0, x1, z1) in holes {
                        let (x0, z0, x1, z1) = (m(x0) - x, m(z0) - z, m(x1) - x, m(z1) - z);
                        if z0 <= -z {
                            outer.extend([[x0, -z], [x0, z1], [x1, z1], [x1, -z]]);
                        } else {
                            inner.push(vec![[x0, z0], [x1, z0], [x1, z1], [x0, z1]]);
                        }
                    }
                    outer.extend([[x, -z], [x, z], [-x, z]]);
                    inner.insert(0, outer);
                    s.set(solid(1, m(t) / 2.0, s0 as f32, s1 as f32, &inner));
                }
                Some(s)
            }
            Body::Slab { at, outline, holes, slope } => {
                let t = ty.section.size().0;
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
                let tv = t * (1.0 + slope.length_squared()).sqrt();
                let z = self.data.z(at) + slope.dot(mid - at.xy()) - tv / 2.0;
                let net = area(outline) - holes.iter().map(|h| area(h)).sum::<f64>();
                let mut s = Solid {
                    center: mid.extend(z) / 1000.0,
                    rot: DQuat::IDENTITY,
                    half: (((hi - lo) / 2.0).extend(tv / 2.0) / 1000.0).as_vec3(),
                    params: None,
                    length: 0.0,
                    volume: net * tv / 1e9,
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
                    length: run / 1000.0,
                    volume,
                };
                s.set(solid(1, (width / 2000.0) as f32, 0.0, 0.0, &[ring]));
                Some(s)
            }
        }
    }

    fn member(&self, m: &Bar, section: &Section) -> Option<Solid> {
        let (mut a, mut b) = (m.a, m.b);
        let mut shear = 0.0;
        let rot;
        if m.post {
            (a.z, b.z) = self.post_range(m);
            // 部材のx軸を上、断面の幅をx方向、せいをy方向に向ける
            rot = DQuat::from_rotation_z(m.roll) * DQuat::from_mat3(&DMat3::from_cols(DVec3::Z, DVec3::X, DVec3::Y));
        } else {
            let d2 = m.dir2();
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
            length,
            volume: section.area() / 1e6 * length,
        };
        let m = |v: f64| (v / 1000.0) as f32;
        let rect = |w: f32, h: f32| vec![[-w, -h], [w, -h], [w, h], [-w, h]];
        let circle = |r: f32| -> Vec<P2> {
            (0..32).map(|i| (i as f32 / 32.0 * std::f32::consts::TAU).sin_cos()).map(|(s, c)| [r * c, r * s]).collect()
        };
        let rings = match *section {
            Section::Rect { .. } | Section::Plate { .. } if shear == 0.0 => return Some(s),
            Section::Rect { .. } | Section::Plate { .. } => vec![rect(w, h)],
            Section::H { tw, tf, .. } => {
                let (t, f) = (m(tw) / 2.0, h - m(tf));
                vec![vec![
                    [-w, -h], [w, -h], [w, -f], [t, -f], [t, f], [w, f],
                    [w, h], [-w, h], [-w, f], [-t, f], [-t, -f], [-w, -f],
                ]]
            }
            Section::Tube { t, .. } => vec![rect(w, h), rect(w - m(t), h - m(t))],
            Section::Round { t: 0.0, .. } => vec![circle(w)],
            Section::Round { t, .. } => vec![circle(w), circle(w - m(t))],
        };
        s.set(solid(0, length as f32 / 2.0, shear as f32, shear as f32, &rings));
        Some(s)
    }
}

impl Solid {
    fn set(&mut self, params: Vec<f32>) {
        self.half = geometry::half_size(&params);
        self.params = Some(params);
    }
}

fn color(m: Material, r: Role) -> u32 {
    match (m, r) {
        (Material::Concrete, Role::Footing) => 20,
        (m, _) => [16, 17, 18, 19][m as usize],
    }
}

/// 建物全体の立体と、それを表示用の索引へ反映する処理
#[derive(Default)]
pub struct Model {
    plan: Plan,
    shapes: Arc<RwLock<Vec<Arc<Shape>>>>,
    shape_ids: HashMap<Vec<u32>, u32>,
    chunk_ids: HashMap<(i32, i32, i32), usize>,
    /// 部材が入っているまとまり
    home: HashMap<Id, usize>,
    /// 正味の長さと体積
    pub net: HashMap<Id, (f64, f64)>,
    flags: HashMap<Id, u32>,
}

impl Model {
    pub fn source(&self) -> Source {
        let shapes = self.shapes.clone();
        Box::new(move |id| {
            let s = shapes.read().unwrap()[id as usize].clone();
            Ok(Shape { kind: s.kind, params: s.params.clone() })
        })
    }

    pub fn shape_count(&self) -> usize {
        self.shape_ids.len()
    }

    pub fn shape(&self, id: u32) -> Arc<Shape> {
        self.shapes.read().unwrap()[id as usize].clone()
    }

    /// まだ置いていない部材の立体
    pub fn preview(&self, data: &Data, e: &Element) -> Option<Solid> {
        Joiner { data, plan: &self.plan }.solid(Id::MAX, e)
    }

    /// 全部材を求め直す
    pub fn rebuild(&mut self, data: &Data, scene: &mut Scene) {
        self.plan = Plan::default();
        for (id, e) in &data.elements {
            self.plan.insert(*id, e, data);
        }
        let all: Vec<Id> = data.elements.keys().chain(self.home.keys()).copied().collect();
        self.place(data, scene, all.into_iter().collect());
    }

    /// 変更した部材と、その影響を受ける部材だけを求め直す
    pub fn update(&mut self, data: &Data, scene: &mut Scene, changes: &[Change]) {
        // 階や符号の変更は、参照している部材の変更として扱う
        let shared: HashSet<Id> = changes
            .iter()
            .filter(|c| !matches!((&c.before, &c.after), (Some(Item::Element(_)), _) | (_, Some(Item::Element(_)))))
            .filter(|c| !matches!((&c.before, &c.after), (Some(Item::Grid(_)), _) | (_, Some(Item::Grid(_)))))
            .map(|c| c.id)
            .collect();
        if !shared.is_empty() {
            let hit = data.elements.values().any(|e| shared.contains(&e.ty) || e.points().iter().any(|p| shared.contains(&p.level)));
            if hit {
                return self.rebuild(data, scene);
            }
        }
        let mut touched = HashSet::new();
        let mut cells_hit = HashSet::new();
        for c in changes {
            if let Some(Item::Element(e)) = &c.before {
                for k in cells(e, data) {
                    if let Some(v) = self.plan.cells.get_mut(&k) {
                        v.retain(|i| *i != c.id);
                    }
                    cells_hit.insert(k);
                }
                touched.insert(c.id);
            }
            if let Some(Item::Element(e)) = &c.after {
                self.plan.insert(c.id, e, data);
                cells_hit.extend(cells(e, data));
                touched.insert(c.id);
            }
        }
        for k in cells_hit {
            touched.extend(self.plan.cells.get(&k).into_iter().flatten());
        }
        self.place(data, scene, touched);
    }

    fn place(&mut self, data: &Data, scene: &mut Scene, ids: HashSet<Id>) {
        let joiner = Joiner { data, plan: &self.plan };
        let mut solids: Vec<(Id, Option<(Solid, u32)>)> = ids
            .par_iter()
            .map(|id| {
                let made = data.elements.get(id).and_then(|e| {
                    let t = data.types.get(&e.ty)?;
                    let style = color(t.material, t.role) | (t.role as u32) << CATEGORY_SHIFT;
                    Some((joiner.solid(*id, e)?, style))
                });
                (*id, made)
            })
            .collect();
        solids.sort_by_key(|s| s.0);

        let mut groups: HashMap<usize, Vec<(Instance, Id)>> = HashMap::new();
        for id in &ids {
            if let Some(c) = self.home.remove(id) {
                groups.entry(c).or_default();
            }
            self.net.remove(id);
        }
        for (id, made) in solids {
            let Some((s, style)) = made else { continue };
            let boxed = s.params.is_none();
            let shape = s.params.map_or(0, |p| {
                let key: Vec<u32> = p.iter().map(|v| v.to_bits()).collect();
                let shapes = &self.shapes;
                *self.shape_ids.entry(key).or_insert_with(|| {
                    let mut list = shapes.write().unwrap();
                    list.push(Arc::new(Shape { kind: Kind::Solid, params: p }));
                    list.len() as u32 - 1
                })
            });
            let k = (s.center / DVec3::new(24.0, 24.0, 8.0)).floor().as_ivec3();
            let next = self.chunk_ids.len();
            let c = *self.chunk_ids.entry((k.x, k.y, k.z)).or_insert(next);
            let flags = self.flags.get(&id).copied().unwrap_or(0);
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
            self.net.insert(id, (s.length, s.volume));
        }
        let mut order: Vec<_> = groups.into_iter().collect();
        order.sort_by_key(|g| g.0);
        for (c, mut items) in order {
            if c < scene.chunks.len() {
                // 影響を受けなかった部材はそのまま残す
                for k in scene.chunk_range(c) {
                    if !ids.contains(&scene.ids[k]) {
                        items.push((scene.instances[k], scene.ids[k]));
                    }
                }
            }
            scene.set_chunk(c, items);
        }
    }

    /// 選択中・指している部材の印を付け替える
    pub fn highlight(&mut self, scene: &mut Scene, selected: &HashSet<Id>, hovered: Option<Id>) {
        let mut next: HashMap<Id, u32> = selected.iter().map(|i| (*i, SELECTED)).collect();
        if let Some(h) = hovered {
            *next.entry(h).or_default() |= HOVERED;
        }
        let changed: HashSet<Id> =
            self.flags.keys().chain(next.keys()).filter(|i| self.flags.get(i) != next.get(i)).copied().collect();
        if changed.is_empty() {
            return;
        }
        let homes: HashSet<usize> = changed.iter().filter_map(|i| self.home.get(i)).copied().collect();
        for c in homes {
            for k in scene.chunk_range(c) {
                if changed.contains(&scene.ids[k]) {
                    let s = &mut scene.instances[k].style;
                    *s = *s & !(SELECTED | HOVERED) | next.get(&scene.ids[k]).copied().unwrap_or(0);
                    scene.dirty.push(k as u32..k as u32 + 1);
                }
            }
        }
        self.flags = next;
    }

    /// 構造として不自然な箇所を探す
    pub fn check(&self, data: &Data) -> Vec<(Id, String)> {
        let joiner = Joiner { data, plan: &self.plan };
        let mut out: Vec<(Id, String)> = data
            .elements
            .par_iter()
            .filter_map(|(id, e)| {
                let name = &data.types.get(&e.ty)?.name;
                if !self.net.contains_key(id) {
                    return Some((*id, format!("{name}：長さや面積が0、または他の部材に隠れて形がない")));
                }
                let m = Bar::new(*id, e, data)?;
                let near = |p: DVec3, m: &Bar| joiner.touching(p, m);
                if m.role == Role::Column && !near(m.a, &m) {
                    return Some((*id, format!("{name}：柱の下に支える部材がない")));
                }
                if matches!(m.role, Role::Girder | Role::Beam | Role::Purlin) && !(near(m.a, &m) && near(m.b, &m)) {
                    return Some((*id, format!("{name}：梁の端に支える部材がない")));
                }
                let twin = joiner.bars(m.a.truncate(), *id).any(|o| {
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
        let bar = self.bars(q, m.id).any(|o| {
            if o.post {
                overlap(z, (o.a.z, o.b.z)) && o.exit(q, DVec2::X).is_some()
            } else {
                let t = ((q - o.a.truncate()).dot(o.dir2()) / (o.b - o.a).truncate().length()).clamp(0.0, 1.0);
                let oz = o.a.z + (o.b.z - o.a.z) * t;
                o.passes(q, o.w / 2.0 + EPS).is_some() && overlap(z, (oz + o.low, oz + o.high))
            }
        });
        bar || self.data.elements.iter().any(|(id, e)| {
            if *id == m.id {
                return false;
            }
            match &e.body {
                Body::Wall { a, b, top, .. } => {
                    let (a2, b2) = (a.xy(), b.xy());
                    let d = (b2 - a2).normalize_or_zero();
                    let t = (q - a2).dot(d);
                    overlap(z, (self.data.z(a), self.data.z(top) + 1.0))
                        && (q - a2).perp_dot(d).abs() < 200.0
                        && t > -EPS
                        && t < a2.distance(b2) + EPS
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
    use crate::doc::{Level, Opening, Type};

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
            self.data.types.insert(self.next, Type { name: "T".into(), role, material, section });
            self.next
        }
        fn bar(&mut self, ty: Id, a: [f64; 3], b: [f64; 3]) -> Id {
            self.next += 1;
            let p = |v: [f64; 3]| Point { x: v[0], y: v[1], level: 1, dz: v[2] };
            let align = self.data.types[&ty].role.align();
            self.data.elements.insert(self.next, Element { ty, body: Body::Member { a: p(a), b: p(b), roll: 0.0, align } });
            self.next
        }
        fn wall(&mut self, ty: Id, a: [f64; 2], b: [f64; 2], openings: Vec<Opening>) -> Id {
            self.next += 1;
            let p = |v: [f64; 2], level| Point { x: v[0], y: v[1], level, dz: 0.0 };
            let body = Body::Wall { a: p(a, 1), b: p(b, 1), top: p(a, 2), offset: 0.0, openings };
            self.data.elements.insert(self.next, Element { ty, body });
            self.next
        }
        fn solid(&self, id: Id) -> Solid {
            let mut plan = Plan::default();
            for (id, e) in &self.data.elements {
                plan.insert(*id, e, &self.data);
            }
            Joiner { data: &self.data, plan: &plan }.solid(id, &self.data.elements[&id]).unwrap()
        }
        /// 立体が占める範囲（mm、丸め済み）
        fn range(&self, id: Id) -> ([i32; 3], [i32; 3]) {
            let s = self.solid(id);
            let m = match &s.params {
                Some(p) => geometry::build(Kind::Solid, p).pos,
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
        assert!((f.solid(g1).volume - 5.2 * 0.4 * 0.7).abs() < 1e-6);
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
        let a = f.wall(w, [0.0, 0.0], [5000.0, 0.0], vec![Opening { at: 1000.0, sill: 0.0, w: 900.0, h: 2100.0 }]);
        let b = f.wall(w, [0.0, 0.0], [0.0, 4000.0], vec![]);
        assert_eq!(f.range(a), ([-100, -100, 0], [5000, 100, 3000]));
        assert_eq!(f.range(b), ([-100, -100, 0], [100, 4000, 3000]));
        // 留めなので、2枚の体積の合計は角の正方形をちょうど1回だけ数えた値になる
        let mesh = |id| geometry::build(Kind::Solid, &f.solid(id).params.unwrap()).volume();
        let door = 0.9 * 2.1 * 0.2;
        assert!((mesh(a) + mesh(b) + door - (5.0 + 4.0) * 0.2 * 3.0).abs() < 1e-3);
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
}
