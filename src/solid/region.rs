//! 平面上の多角形の足し引きと、壁に囲まれた範囲の検出。長さは mm。
//!
//! 後半の follow は、壁を変えたときに、部屋の輪郭と状態を合わせて直す処理。
//! 結果は元の変更と同じ操作として記録するので、1回の取り消しで一緒に戻る。

use crate::build::Items;
use crate::doc::{Body, Change, Data, Id, Item, Role, Room};
use crate::path::Path;
use crate::roof::{area, simplify};
use glam::DVec2;
use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::float::single::SingleFloatOverlay;
use i_overlay::mesh::float::outline::offset::OutlineOffset;
use i_overlay::mesh::float::style::{LineJoin, OutlineStyle};
use std::collections::BTreeMap;

pub type Ring = Vec<[f64; 2]>;

/// 外周と穴
#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    pub outline: Ring,
    pub holes: Vec<Ring>,
}

impl Region {
    /// 面積（mm²）
    pub fn area(&self) -> f64 {
        size(&self.outline) - self.holes.iter().map(|h| size(h)).sum::<f64>()
    }
    pub fn contains(&self, p: DVec2) -> bool {
        inside(p, &self.outline) && !self.holes.iter().any(|h| within(p, h))
    }
}

pub fn points(r: &[[f64; 2]]) -> Vec<DVec2> {
    r.iter().map(|p| DVec2::from(*p)).collect()
}

pub fn size(r: &[[f64; 2]]) -> f64 {
    area(&points(r)).abs()
}

/// 点が多角形の内側にあるか。境界の上は含まない。
fn within(p: DVec2, ring: &[[f64; 2]]) -> bool {
    let edge = (0..ring.len()).any(|i| Path::new(ring[i].into(), ring[(i + 1) % ring.len()].into(), 0.0).nearest(p).0 < 1e-3);
    !edge && inside(p, ring)
}

/// 点が多角形の内側（境界を含む）にあるか
pub fn inside(p: DVec2, ring: &[[f64; 2]]) -> bool {
    let mut odd = false;
    for i in 0..ring.len() {
        let (a, b) = (DVec2::from(ring[i]), DVec2::from(ring[(i + 1) % ring.len()]));
        let d = b - a;
        let t = ((p - a).dot(d) / d.length_squared().max(1e-9)).clamp(0.0, 1.0);
        if (a + d * t).distance(p) < 1.0 {
            return true;
        }
        // p から x の正の向きへ引いた半直線が、輪郭と奇数回交われば内側にある
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / d.y * d.x {
            odd = !odd;
        }
    }
    odd
}

fn turned(r: &[[f64; 2]], ccw: bool) -> Ring {
    let mut r = r.to_vec();
    if (area(&points(&r)) > 0.0) != ccw {
        r.reverse();
    }
    r
}

/// 計算の結果を整える。細かい切れ端は捨てる。
fn tidy(shapes: Vec<Vec<Ring>>) -> Vec<Region> {
    let ring = |r: &Ring, ccw: bool| -> Option<Ring> {
        let r: Vec<DVec2> = r.iter().map(|p| (DVec2::from(*p) * 100.0).round() / 100.0).collect();
        let r: Ring = simplify(&r).into_iter().map(Into::into).collect();
        (r.len() >= 3 && size(&r) > 100.0).then(|| turned(&r, ccw))
    };
    shapes
        .iter()
        .filter_map(|s| {
            let outline = ring(s.first()?, true)?;
            Some(Region { outline, holes: s[1..].iter().filter_map(|h| ring(h, false)).collect() })
        })
        .collect()
}

/// 重なった多角形を1つにまとめる
pub fn union(rings: &[Ring]) -> Vec<Region> {
    let all: Vec<Ring> = rings.iter().map(|r| turned(r, true)).collect();
    let none: Vec<Ring> = vec![];
    tidy(all.overlay_as::<i64>(&none, OverlayRule::Subject, FillRule::NonZero))
}

/// 板から cut を取り除く
pub fn subtract(outline: &Ring, holes: &[Ring], cut: &[Ring]) -> Vec<Region> {
    let mut subject = vec![turned(outline, true)];
    subject.extend(holes.iter().map(|h| turned(h, false)));
    let cut: Vec<Ring> = cut.iter().map(|r| turned(r, true)).collect();
    tidy(subject.overlay_as::<i64>(&cut, OverlayRule::Difference, FillRule::NonZero))
}

/// 板（外周と穴）のうち、b と重なる部分
pub fn common(outline: &Ring, holes: &[Ring], b: &Ring) -> Vec<Region> {
    let mut subject = vec![turned(outline, true)];
    subject.extend(holes.iter().map(|h| turned(h, false)));
    tidy(subject.overlay_as::<i64>(&vec![turned(b, true)], OverlayRule::Intersect, FillRule::NonZero))
}

/// 板の集まりどうしの演算。重なった板は、1つとして扱う。
fn mix(a: &[Region], b: &[Region], rule: OverlayRule) -> Vec<Region> {
    let rings = |v: &[Region]| -> Vec<Ring> { v.iter().flat_map(|r| std::iter::once(turned(&r.outline, true)).chain(r.holes.iter().map(|h| turned(h, false)))).collect() };
    tidy(rings(a).overlay_as::<i64>(&rings(b), rule, FillRule::NonZero))
}

/// a から b を除いた残り
pub fn minus(a: &[Region], b: &[Region]) -> Vec<Region> {
    mix(a, b, OverlayRule::Difference)
}

/// a と b の重なる部分
pub fn meet(a: &[Region], b: &[Region]) -> Vec<Region> {
    mix(a, b, OverlayRule::Intersect)
}

/// 縁を外側へ d だけ広げる。負なら縮める。穴の縁も、板が広がる向きに動く。
pub fn grow(a: &[Region], d: f64) -> Vec<Region> {
    let style = OutlineStyle::new(d).line_join(LineJoin::Miter(0.3));
    let shapes: Vec<Vec<Ring>> = a.iter().map(|r| std::iter::once(turned(&r.outline, true)).chain(r.holes.iter().map(|h| turned(h, false))).collect()).collect();
    tidy(shapes.outline_as::<i64>(&style))
}

/// 2つの板の重なる面積（mm²）
pub fn overlap(a: &Ring, b: &Ring) -> f64 {
    common(a, &[], b).iter().map(Region::area).sum()
}

/// 部屋の輪郭を求めるための壁。half は厚さの半分。
struct Wall {
    path: Path,
    offset: f64,
    half: f64,
}

/// 階の床から1mの高さで、部屋を仕切っている壁
fn walls(data: &Data, level: Id) -> Vec<Wall> {
    let z = data.levels.get(&level).map_or(0.0, |l| l.z);
    // すぐ上に別の階がある高さ（GL など）は、部屋のある階とみなさない
    if data.levels.values().any(|l| l.z > z + 1.0 && l.z < z + 1500.0) {
        return vec![];
    }
    let z = z + 1000.0;
    let mut ids: Vec<&Id> = data.elements.keys().collect();
    ids.sort_unstable();
    ids.into_iter()
        .filter_map(|i| {
            let e = &data.elements[i];
            let (Body::Wall { a, top, offset, .. } | Body::Curtain { a, top, offset, .. }) = &e.body else { return None };
            let t = data.types.get(&e.ty)?;
            let path = e.path().filter(|p| p.len() > 1.0)?;
            let size = t.section.size();
            let half = if t.role == Role::Curtain { size.1 } else { size.0 } / 2.0;
            (data.z(a) <= z && data.z(top) > z).then_some(Wall { path, offset: *offset, half })
        })
        .collect()
}

/// 壁に囲まれた範囲。輪郭は壁の厚さの中央で測る。
pub fn enclosed(data: &Data, level: Id) -> Vec<Region> {
    let list = walls(data, level);
    if list.len() < 2 {
        return vec![];
    }
    let end = |p: DVec2, me: usize| {
        list.iter().enumerate().any(|(i, w)| i != me && (w.path.a.distance(p) < 1.0 || w.path.b.distance(p) < 1.0))
    };
    let (mut lo, mut hi) = (DVec2::MAX, DVec2::MIN);
    // それぞれの壁が、平面で占める範囲
    let foot: Vec<Ring> = list
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let len = w.path.len();
            let n = w.path.segments();
            // 芯のずれた壁どうしの角では、端を伸ばして隙間をふさぐ
            let more = |p: DVec2| if w.offset != 0.0 && end(p, i) { w.offset.abs() + w.half } else { 1.0 };
            let (e0, e1) = (more(w.path.a), more(w.path.b));
            let side = |k: f64| -> Vec<DVec2> {
                (0..=n)
                    .map(|j| {
                        let s = len * j as f64 / n as f64;
                        let d = w.path.tangent(s);
                        let out = if j == 0 { -e0 } else if j == n { e1 } else { 0.0 };
                        w.path.point(s) + d.perp() * (w.offset + w.half * k) + d * out
                    })
                    .collect()
            };
            let ring: Vec<DVec2> = side(-1.0).into_iter().chain(side(1.0).into_iter().rev()).collect();
            for p in &ring {
                (lo, hi) = (lo.min(*p), hi.max(*p));
            }
            ring.into_iter().map(Into::into).collect()
        })
        .collect();
    let (lo, hi) = (lo - 1000.0, hi + 1000.0);
    // 全体を覆う板から、壁の範囲を引く。残りのうち、板の縁につながっていないものが、壁に囲まれた範囲になる。
    let sheet = vec![[lo.x, lo.y], [hi.x, lo.y], [hi.x, hi.y], [lo.x, hi.y]];
    subtract(&sheet, &[], &foot)
        .into_iter()
        .filter(|r| !r.outline.iter().any(|p| (p[0] - lo.x).abs() < 1.0 || (p[1] - lo.y).abs() < 1.0))
        .filter(|r| r.area() > 0.05e6)
        .filter_map(|r| {
            // 外周は壁の芯まで広げる。穴（室内に独立した壁）は、囲まれた部分があるときだけ、その芯まで縮める。
            let outline = to_core(&r.outline, &list)?;
            let holes = r.holes.iter().filter_map(|h| to_core(h, &list)).filter(|h| size(h) > 0.05e6).collect();
            Some(Region { outline, holes })
        })
        .collect()
}

/// 壁の面でできた輪郭を、壁の芯まで動かす。輪郭は、部屋が左に来る向き。
fn to_core(ring: &Ring, list: &[Wall]) -> Option<Ring> {
    let r = points(ring);
    let n = r.len();
    let edges: Vec<(DVec2, DVec2, f64)> = (0..n)
        .map(|i| {
            let (a, b) = (r[i], r[(i + 1) % n]);
            let (d, mid) = ((b - a).normalize_or_zero(), (a + b) / 2.0);
            let hit = list.iter().find(|w| {
                let (_, s) = w.path.nearest(mid);
                let t = w.path.tangent(s);
                let off = (mid - w.path.point(s)).dot(t.perp()) - w.offset;
                // 円弧の壁では、折れ線にした分だけ面から離れる
                let slack = if w.path.theta == 0.0 { 1.0 } else { 25.0 };
                (off.abs() - w.half).abs() < slack && t.perp_dot(d).abs() < 0.12 && (mid - w.path.point(s)).dot(t).abs() < 2.0
            });
            (a, d, hit.map_or(0.0, |w| w.half))
        })
        .collect();
    let mut out: Vec<DVec2> = vec![];
    for i in 0..n {
        let ((_, d0, h0), (p, d1, h1)) = (edges[(i + n - 1) % n], edges[i]);
        // 右側（壁の側）へ動かした2本の線
        let (q0, q1) = (p - d0.perp() * h0, p - d1.perp() * h1);
        let det = d0.perp_dot(d1);
        if det.abs() > 0.02 {
            out.push(q0 + d0 * ((q1 - q0).perp_dot(d1) / det));
        } else {
            out.extend([q0, q1]);
        }
    }
    let out: Ring = out.into_iter().map(Into::into).collect();
    // 袖壁の両側は、芯の上で重なって消える
    let ccw = area(&r) > 0.0;
    let mut all = tidy(vec![out].overlay_as::<i64>(&Vec::<Ring>::new(), OverlayRule::Subject, if ccw { FillRule::Positive } else { FillRule::NonZero }));
    if all.is_empty() {
        return None;
    }
    all.sort_by(|a, b| b.area().total_cmp(&a.area()));
    Some(all.swap_remove(0).outline)
}

/// 外壁の芯で囲まれた床の面積（m²）。上に床のない吹き抜けは void として別に返す。
pub fn floor_area(data: &Data, level: Id) -> (f64, f64) {
    let rooms = enclosed(data, level);
    let total: f64 = rooms.iter().map(Region::area).sum();
    let z = data.levels.get(&level).map_or(0.0, |l| l.z);
    // この階の床にあいた穴
    let mut void = 0.0;
    for e in data.elements.values() {
        let Body::Slab { at, holes, .. } = &e.body else { continue };
        let floor = data.types.get(&e.ty).is_some_and(|t| t.role == Role::Floor);
        if floor && (data.z(at) - z).abs() < 100.0 {
            void += holes.iter().map(|h| rooms.iter().map(|r| overlap(h, &r.outline)).sum::<f64>()).sum::<f64>();
        }
    }
    (total / 1e6, void / 1e6)
}

// ---- 部屋を壁に合わせる ----

/// 部屋の状態
pub const CLOSED: u8 = 0;
/// 壁に囲まれていないため、前の輪郭のまま
pub const OPEN: u8 = 1;
/// ほかの部屋とつながっている
pub const SHARED: u8 = 2;

/// 編集に伴って、一緒に変えるもの：囲む壁の変わった部屋の輪郭と、部材のなくなった小屋組
pub fn follow(data: &Data, changes: &[Change]) -> Items {
    let mut items = rooms(data, changes);
    // 部材がすべてなくなった小屋組は、作り直す情報も消す
    if changes.iter().any(|c| c.after.is_none()) {
        for (id, r) in &data.roofs {
            if r.members.iter().all(|m| !data.elements.contains_key(m)) {
                items.push((*id, None));
            }
        }
    }
    items
}

/// 壁や階が変わった部屋の、輪郭と状態を求め直す
fn rooms(data: &Data, changes: &[Change]) -> Items {
    if data.rooms.values().all(|r| r.seed.is_none()) {
        return vec![];
    }
    let wall = |i: &Option<Item>| match i {
        Some(Item::Element(e)) => matches!(e.body, Body::Wall { .. } | Body::Curtain { .. }),
        Some(Item::Level(_) | Item::Type(_)) => true,
        _ => false,
    };
    let walls = changes.iter().any(|c| wall(&c.before) || wall(&c.after));
    let mut found: BTreeMap<Id, Vec<(Region, bool)>> = BTreeMap::new();
    let mut items = vec![];
    for (id, room) in &data.rooms {
        let Some(seed) = room.seed else { continue };
        let mine = changes.iter().any(|c| c.id == *id);
        if !walls && !mine && !changes.iter().any(|c| matches!((&c.before, &c.after), (Some(Item::Room(r)), _) | (_, Some(Item::Room(r))) if r.level == room.level)) {
            continue;
        }
        let list = found.entry(room.level).or_insert_with(|| enclosed(data, room.level).into_iter().map(|r| (r, false)).collect());
        let mut next = room.clone();
        match list.iter_mut().find(|r| r.0.contains(seed.into())) {
            Some((r, taken)) => {
                next.note = if *taken { SHARED } else { CLOSED };
                *taken = true;
                (next.outline, next.holes) = (r.outline.clone(), r.holes.clone());
            }
            None => next.note = OPEN,
        }
        if next != *room {
            items.push((*id, Some(Item::Room(next))));
        }
    }
    items
}

/// まだ部屋のない、壁に囲まれた範囲すべてに部屋を作る
pub fn missing_rooms(data: &Data, level: Id) -> Vec<Room> {
    let have: Vec<&Room> = data.rooms.values().filter(|r| r.level == level).collect();
    let mut n = data.rooms.len();
    enclosed(data, level)
        .into_iter()
        .filter(|r| !have.iter().any(|h| r.contains(h.seed.map_or(h.center(), Into::into))))
        .map(|r| {
            n += 1;
            let mut room = Room { level, name: format!("部屋{n}"), outline: r.outline, holes: r.holes, ..Room::default() };
            room.seed = Some(room.center().into());
            room
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::{Builder, create, Template, type_ids};
    use crate::doc::Doc;
    use glam::DVec3;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Ring {
        vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
    }

    #[test]
    fn plates_shrink_and_their_holes_grow() {
        let ring = |a: f64, b: f64| -> Ring { vec![[a, a], [b, a], [b, b], [a, b]] };
        let r = [Region { outline: ring(0.0, 10_000.0), holes: vec![ring(4000.0, 6000.0)] }];
        let s = grow(&r, -500.0);
        assert!(s.len() == 1 && (s[0].area() - (81e6 - 9e6)).abs() < 1e3, "{}", s[0].area());
        // 幅が足りない板は、なくなる
        assert!(grow(&[Region { outline: ring(0.0, 900.0), holes: vec![] }], -500.0).is_empty());
    }

    #[test]
    fn subtraction_makes_holes_notches_and_pieces() {
        let floor = rect(0.0, 0.0, 6000.0, 4000.0);
        let r = subtract(&floor, &[], &[rect(1000.0, 1000.0, 2000.0, 3000.0)]);
        assert_eq!((r.len(), r[0].holes.len(), r[0].area()), (1, 1, 22e6));
        // 端に掛かる穴は切り欠きになる
        let r = subtract(&floor, &[], &[rect(-500.0, 1000.0, 2000.0, 3000.0)]);
        assert_eq!((r.len(), r[0].holes.len(), r[0].outline.len(), r[0].area()), (1, 0, 8, 20e6));
        // 横切る穴は床を2枚に分ける
        assert_eq!(subtract(&floor, &[], &[rect(2000.0, -10.0, 3000.0, 5000.0)]).len(), 2);
        // すでにある穴とつながる
        let r = subtract(&floor, &[rect(1000.0, 1000.0, 2000.0, 2000.0)], &[rect(1500.0, 1000.0, 3000.0, 2000.0)]);
        assert_eq!((r[0].holes.len(), r[0].area()), (1, 22e6));
    }

    fn plan(name: &str, walls: &[([f64; 2], [f64; 2], f64)]) -> (Doc, Id) {
        let mut d = Doc::open(&crate::doc::tests::temp(name)).unwrap();
        create(&mut d, Template::Empty);
        let level = d.data.sorted_levels().iter().find(|l| l.1.name == "1F").unwrap().0;
        let z = d.data.levels[&level].z;
        let ty = type_ids(&d.data);
        let mut b = Builder::new(&mut d);
        for (p, q, off) in walls {
            let id = b.wall(ty["W18"], DVec3::new(p[0], p[1], z), (*q).into(), z + 2800.0, vec![]);
            if let Some(crate::doc::Item::Element(e)) = &mut b.items.iter_mut().find(|i| i.0 == id).unwrap().1 {
                if let Body::Wall { offset, .. } = &mut e.body {
                    *offset = *off;
                }
            }
        }
        let items = b.items;
        d.commit("壁", items);
        (d, level)
    }

    #[test]
    fn rooms_are_measured_on_wall_cores() {
        // 6m×4m を x=3.5m で仕切り、袖壁と、つながっていない壁を加える
        let (d, l) = plan("region-room", &[
            ([0.0, 0.0], [6000.0, 0.0], 0.0), ([6000.0, 0.0], [6000.0, 4000.0], 0.0), ([6000.0, 4000.0], [0.0, 4000.0], 0.0),
            ([0.0, 4000.0], [0.0, 0.0], 0.0), ([3500.0, 0.0], [3500.0, 4000.0], 0.0), ([1500.0, 0.0], [1500.0, 1200.0], 0.0),
            ([4500.0, 1500.0], [5000.0, 1500.0], 0.0),
        ]);
        let mut a: Vec<f64> = enclosed(&d.data, l).iter().map(|r| (r.area() / 1e4).round() / 100.0).collect();
        a.sort_by(f64::total_cmp);
        assert_eq!(a, [10.0, 14.0]);
    }

    #[test]
    fn open_walls_make_no_room_and_offset_walls_do() {
        let (d, l) = plan("region-open", &[
            ([0.0, 0.0], [6000.0, 0.0], 0.0), ([6000.0, 0.0], [6000.0, 4000.0], 0.0), ([6000.0, 4000.0], [0.0, 4000.0], 0.0),
        ]);
        assert!(enclosed(&d.data, l).is_empty());
        // 4枚とも外へ200mmずらした壁（反時計回りなので右が外）
        let (d, l) = plan("region-offset", &[
            ([0.0, 0.0], [6000.0, 0.0], -200.0), ([6000.0, 0.0], [6000.0, 4000.0], -200.0),
            ([6000.0, 4000.0], [0.0, 4000.0], -200.0), ([0.0, 4000.0], [0.0, 0.0], -200.0),
        ]);
        let r = enclosed(&d.data, l);
        assert_eq!(r.len(), 1);
        assert!((r[0].area() / 1e6 - 6.4 * 4.4).abs() < 0.01, "{}", r[0].area() / 1e6);
    }

    #[test]
    fn sample_house_rooms_match_their_names() {
        let mut d = Doc::open(&crate::doc::tests::temp("region-home")).unwrap();
        create(&mut d, Template::Home);
        let l = d.data.sorted_levels()[1].0;
        let found = enclosed(&d.data, l);
        assert_eq!(found.len(), d.data.rooms.len());
        for r in d.data.rooms.values() {
            let f = found.iter().find(|f| f.contains(r.center())).unwrap();
            assert!((f.area() / 1e6 - r.area()).abs() < 0.01, "{}：{} {}", r.name, f.area() / 1e6, r.area());
        }
    }
}
