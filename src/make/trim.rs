//! 端の納まり：破風板・鼻隠し、雨樋、軒天、幅木・廻り縁、床を支える束、天窓。
//! 屋根や部屋の形から位置を求め、ふつうの部材として作る。長さは mm。

use crate::build::{Builder, Items, Roof, type_ids};
use crate::region::inside;
use crate::doc::*;
use crate::region::{self, Ring};
use crate::roof;
use glam::{DVec2, DVec3};

/// 屋根の面1枚：上面の高さの基準点、勾配、輪郭
struct Face {
    at: DVec3,
    slope: DVec2,
    ring: Vec<DVec2>,
}

impl Face {
    fn z(&self, p: DVec2) -> f64 {
        self.at.z + self.slope.dot(p - self.at.truncate())
    }
}

fn plain(r: &[DVec2]) -> Ring {
    r.iter().map(|p| (*p).into()).collect()
}

/// いちばん低い階の高さ。雨樋の縦管と束を下ろす先にする。
fn bottom(data: &Data) -> f64 {
    data.sorted_levels().first().map_or(0.0, |l| l.1.z)
}

/// 小屋組の縁に、破風板・鼻隠し、雨樋、軒天を付ける。
/// from は小屋組の最初の部材の番号、wall は軸組の外周、over は wall から屋根の縁までの出（軒、けらば）。
pub fn roof_edges(b: &mut Builder, r: &Roof, from: usize, wall: &[DVec2], over: (f64, f64)) {
    if [r.fascia, r.gutter, r.soffit].iter().all(|t| *t == 0) {
        return;
    }
    let data = &b.doc.data;
    let size = |id: Id| data.types.get(&id).map_or((0.0, 0.0), |t| t.section.size());
    let faces: Vec<Face> = b.items[from..].iter().filter_map(|(_, i)| {
        let Some(Item::Element(Element { ty, body: Body::Slab { at, outline, slope, .. } })) = i else { return None };
        let mut ring = region::points(outline);
        if roof::area(&ring) < 0.0 {
            ring.reverse();
        }
        (*ty == r.board).then(|| Face { at: data.at(at), slope: (*slope).into(), ring })
    }).collect();
    let g = r.pitch / 10.0;
    // 屋根に垂直に測った厚さを、鉛直に測った長さへ直す倍率
    let steep = (1.0 + g * g).sqrt();
    let under = (size(r.board).1 + size(r.rafter).1) * steep;
    let (fascia, gutter, pipe) = (size(r.fascia).0, size(r.gutter).0, size(r.spout).0);
    let ground = bottom(data);
    let mut bars: Vec<(Id, DVec3, DVec3)> = vec![];
    let mut slabs: Vec<(Id, DVec3, Ring, Vec<Ring>, DVec2)> = vec![];
    // 屋根の面ごとに、縁の辺を1つずつ調べて、付ける部材を決める
    for (n, f) in faces.iter().enumerate() {
        for i in 0..f.ring.len() {
            let (p, q) = (f.ring[i], f.ring[(i + 1) % f.ring.len()]);
            let len = p.distance(q);
            let d = (q - p).normalize_or_zero();
            let out = -d.perp();
            let mid = (p + q) / 2.0 + out * 5.0;
            // 棟や谷のように、隣の面と接する辺には付けない
            if len < 100.0 || faces.iter().enumerate().any(|(k, o)| k != n && inside(mid, &plain(&o.ring))) {
                continue;
            }
            if r.fascia > 0 {
                // 角に隙間が出ないように、両端を板の厚さだけ延ばす
                let end = |p: DVec2, e: f64| (p + d * e + out * (fascia / 2.0)).extend(f.z(p + d * e) + 4.0);
                bars.push((r.fascia, end(p, -fascia), end(q, fascia)));
            }
            // 軒：水平で、屋根が外へ向かって下がる辺
            let eave = (f.z(p) - f.z(q)).abs() < 1.0 && f.slope.dot(out) < 0.0;
            if r.gutter > 0 && eave {
                let off = out * (fascia + gutter / 2.0 + 2.0);
                let z = f.z(p) - 45.0;
                bars.push((r.gutter, (p + off).extend(z), (q + off).extend(z)));
                if r.spout > 0 {
                    // 縦管は、両端の壁の角の近くまで斜めに寄せてから下ろす
                    let z0 = z - size(r.gutter).1;
                    let side = over.1 + 120.0;
                    for c in [p + d * side, q - d * side].into_iter().filter(|_| len > side * 2.0 + 200.0) {
                        let a = c + off;
                        let back = (over.0 + fascia + gutter / 2.0 - 170.0).max(0.0);
                        let w = a - out * back;
                        let (z1, z2) = (z0 - 60.0, z0 - 60.0 - back * 0.45);
                        bars.push((r.spout, a.extend(z1), a.extend(z0)));
                        if back > pipe {
                            bars.push((r.spout, a.extend(z1), w.extend(z2)));
                        }
                        if z2 > ground + 100.0 {
                            bars.push((r.spout, w.extend(ground), w.extend(z2)));
                        }
                    }
                }
            }
        }
        if r.soffit > 0 {
            // 面のうち、壁の外へ出ている部分の裏側に張る
            for part in region::subtract(&plain(&f.ring), &[], &[plain(wall)]) {
                if part.area() > 1e4 {
                    slabs.push((r.soffit, f.at - DVec3::Z * under, part.outline, part.holes, f.slope));
                }
            }
        }
    }
    for (ty, p, q) in bars {
        b.member(ty, p, q);
    }
    for (ty, at, outline, holes, slope) in slabs {
        let at = b.point(at);
        b.add(ty, Body::Slab { at, outline, holes, slope: slope.into() });
    }
}

/// 階の部屋すべてに、幅木と廻り縁を付ける。前に付けたものは取り除いて、今の壁に合わせて作り直す。
pub fn room_edges(doc: &mut Doc, level: Id) -> Items {
    let names = type_ids(&doc.data);
    let (Some(&skirt), Some(&crown)) = (names.get("幅木"), names.get("廻り縁")) else { return vec![] };
    let mut items: Items = doc.data.elements.iter()
        .filter(|(_, e)| (e.ty == skirt || e.ty == crown) && e.points()[0].level == level)
        .map(|(i, _)| (*i, None))
        .collect();
    items.sort_by_key(|i| i.0);
    let data = &doc.data;
    let base = data.levels.get(&level).map_or(0.0, |l| l.z);
    let size = |id: Id| data.types.get(&id).map_or((0.0, 0.0), |t| t.section.size());
    let ((sw, sh), (cw, _)) = (size(skirt), size(crown));
    let mut bars: Vec<(Id, DVec3, DVec3)> = vec![];
    // 部屋ごとに、壁の面までの距離と開口を調べ、面の線の交点を角として、出入口を避けて並べる
    for room in data.rooms.values().filter(|r| r.level == level) {
        let mut ring = roof::simplify(&region::points(&room.outline));
        if ring.len() < 3 {
            continue;
        }
        if roof::area(&ring) < 0.0 {
            ring.reverse();
        }
        let n = ring.len();
        // 辺ごとの、壁の芯から部屋の側の面までの距離と、開口のある範囲。壁のない辺では None。
        let edges: Vec<Option<(f64, Vec<(f64, f64, f64)>)>> = (0..n).map(|i| {
            let (a, b) = (ring[i], ring[(i + 1) % n]);
            let (d, len) = ((b - a).normalize(), a.distance(b));
            let mut face = None;
            let mut gaps = vec![];
            for e in data.elements.values() {
                let (Body::Wall { a: p, top, offset, openings, bulge, .. }, Some(path)) = (&e.body, e.path()) else { continue };
                let along = path.tangent(0.0);
                // 壁の芯が、部屋の辺から内側へどれだけずれているか
                let off = (path.a + along.perp() * *offset - a).dot(d.perp());
                if *bulge != 0.0 || along.perp_dot(d).abs() > 1e-3 || off.abs() > 30.0 || data.z(p) > base + 500.0 || data.z(top) < base + 1000.0 {
                    continue;
                }
                let at = |s: f64| (path.point(s) - a).dot(d);
                let (s0, s1) = (at(0.0).min(at(path.len())), at(0.0).max(at(path.len())));
                if s1 < 1.0 || s0 > len - 1.0 {
                    continue;
                }
                let thick = data.types.get(&e.ty).map_or(0.0, |t| t.section.size().0) * e.lean().hypot(1.0);
                let k = thick / 2.0 + off;
                face = Some(face.map_or(k, |f: f64| f.max(k)));
                for o in openings {
                    let (u, v) = (at(o.at), at(o.at + o.w));
                    gaps.push((u.min(v), u.max(v), data.z(p) + o.sill - base));
                }
            }
            face.map(|f| (f, gaps))
        }).collect();
        // 面の線どうしの交点を、部屋の内側の角とする
        let line = |i: usize| {
            let (a, b) = (ring[i], ring[(i + 1) % n]);
            let d = (b - a).normalize();
            (a + d.perp() * edges[i].as_ref().map_or(0.0, |e| e.0), d)
        };
        let corner = |i: usize| {
            let ((p, d), (q, e)) = (line((i + n - 1) % n), line(i));
            let det = d.perp_dot(e);
            if det.abs() < 1e-6 { q } else { p + d * ((q - p).perp_dot(e) / det) }
        };
        let high = if room.ceiling > 0.0 { room.ceiling } else { crate::tables::detected(data, room).1 };
        for i in 0..n {
            let Some((_, gaps)) = &edges[i] else { continue };
            let (p, q) = (corner(i), corner((i + 1) % n));
            let d = (ring[(i + 1) % n] - ring[i]).normalize();
            let (s0, s1) = ((p - ring[i]).dot(d), (q - ring[i]).dot(d));
            if s1 - s0 < 50.0 {
                continue;
            }
            let origin = p - d * s0;
            // 出入口で切る
            let mut cuts: Vec<(f64, f64)> = gaps.iter().filter(|g| g.2 < sh).map(|g| (g.0, g.1)).collect();
            cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut from = s0;
            for (a, b) in cuts.into_iter().chain([(s1, s1)]) {
                if a.min(s1) - from > 30.0 {
                    let at = |s: f64| (origin + d * s + d.perp() * (sw / 2.0)).extend(base + sh);
                    bars.push((skirt, at(from), at(a.min(s1))));
                }
                from = from.max(b);
            }
            if high > 1000.0 {
                let at = |s: f64| (origin + d * s + d.perp() * (cw / 2.0)).extend(base + high);
                bars.push((crown, at(s0), at(s1)));
            }
        }
    }
    let mut b = Builder::new(doc);
    for (ty, p, q) in bars {
        b.member(ty, p, q);
    }
    let made = b.items;
    items.extend(made);
    items
}

/// 床の下に、大引と束を並べる。束は、下にある地面か、いちばん低い階まで下ろす。
pub fn floor_posts(doc: &mut Doc, ids: &[Id]) -> Items {
    let names = type_ids(&doc.data);
    let (Some(&joist), Some(&post)) = (names.get("大引"), names.get("床束")) else { return vec![] };
    let data = &doc.data;
    let (w, h) = data.types.get(&joist).map_or((90.0, 90.0), |t| t.section.size());
    let mut bars: Vec<(Id, DVec3, DVec3)> = vec![];
    for id in ids {
        let Some(e) = data.elements.get(id) else { continue };
        let Body::Slab { at, outline, slope: [0.0, 0.0], .. } = &e.body else { continue };
        let under = data.z(at) - data.types.get(&e.ty).map_or(0.0, |t| t.section.size().0);
        let ring = region::points(outline);
        let (lo, hi) = ring.iter().fold((DVec2::MAX, DVec2::MIN), |(l, h), p| (l.min(*p), h.max(*p)));
        // 下にある地面の高さ
        let ground = |p: DVec2| {
            data.elements.values().filter_map(|o| match &o.body {
                Body::Slab { at, outline, .. } if data.types.get(&o.ty).is_some_and(|t| t.role == Role::Site) && inside(p, outline) => Some(data.z(at)),
                _ => None,
            }).filter(|z| *z < under - h).fold(bottom(data), f64::max)
        };
        // 大引は床の長い方に沿わせ、910mm 以内の間隔で並べる
        let x = hi.x - lo.x >= hi.y - lo.y;
        let (d, n, across) = if x { (DVec2::X, DVec2::Y, hi.y - lo.y) } else { (DVec2::Y, DVec2::X, hi.x - lo.x) };
        let rows = ((across - w) / 910.0).ceil().max(1.0) as i32;
        for i in 0..=rows {
            let p = lo + n * (w / 2.0 + (across - w) * i as f64 / rows as f64);
            for (s0, s1) in roof::clip_line(&ring, p, d) {
                let (s0, s1) = (s0 + 20.0, s1 - 20.0);
                if s1 - s0 < 200.0 {
                    continue;
                }
                bars.push((joist, (p + d * s0).extend(under), (p + d * s1).extend(under)));
                // 束は、大引に沿って 1200mm 以内の間隔で立てる
                let k = ((s1 - s0 - w) / 1200.0).ceil().max(1.0) as i32;
                for j in 0..=k {
                    let c = p + d * (s0 + w / 2.0 + (s1 - s0 - w) * j as f64 / k as f64);
                    let g = ground(c);
                    if under - h - g > 20.0 {
                        bars.push((post, c.extend(g), c.extend(under - h)));
                    }
                }
            }
        }
    }
    let mut b = Builder::new(doc);
    for (ty, p, q) in bars {
        b.member(ty, p, q);
    }
    b.items
}

/// 見本用：長方形の床の下に、大引と束を並べる。under は床の下面、ground は地面の高さ。
pub fn deck(b: &mut Builder, ty: &std::collections::HashMap<String, Id>, lo: DVec2, hi: DVec2, under: f64, ground: f64) {
    for i in 0..3 {
        let y = lo.y + 45.0 + (hi.y - lo.y - 90.0) * i as f64 / 2.0;
        b.member(ty["大引"], DVec3::new(lo.x + 20.0, y, under), DVec3::new(hi.x - 20.0, y, under));
        let n = ((hi.x - lo.x) / 1200.0).ceil() as i32;
        for j in 0..=n {
            let x = lo.x + 65.0 + (hi.x - lo.x - 130.0) * j as f64 / n as f64;
            b.member(ty["床束"], DVec3::new(x, y, ground), DVec3::new(x, y, under - 90.0));
        }
    }
}

/// 屋根に穴をあけ、枠とガラスを入れる。z より上にある屋根のうち、いちばん低いものを選ぶ。
pub fn skylight(doc: &mut Doc, ring: &Ring, z: f64) -> Items {
    let names = type_ids(&doc.data);
    let (Some(&glass), Some(&frame)) = (names.get("天窓"), names.get("天窓枠")) else { return vec![] };
    let mut ring = region::points(ring);
    if roof::area(&ring) < 0.0 {
        ring.reverse();
    }
    // 1. 穴の全体が入る屋根のうち、いちばん低い1枚を選ぶ
    let flat = plain(&ring);
    let center = ring.iter().sum::<DVec2>() / ring.len() as f64;
    let data = &doc.data;
    let top = |e: &Element| {
        let Body::Slab { at, slope, .. } = &e.body else { return None };
        Some(data.z(at) + DVec2::from(*slope).dot(center - at.xy()))
    };
    let roofs = data.elements.iter().filter(|(_, e)| {
        e.ty != glass && data.types.get(&e.ty).is_some_and(|t| t.role == Role::Roof) && matches!(&e.body, Body::Slab { outline, .. } if ring.iter().all(|p| inside(*p, outline)))
    });
    let Some((id, e)) = roofs.filter(|(_, e)| top(e).is_some_and(|h| h > z - 600.0)).min_by(|a, b| top(a.1).unwrap_or(0.0).total_cmp(&top(b.1).unwrap_or(0.0))) else { return vec![] };
    let (id, Body::Slab { at, slope, .. }) = (*id, &e.body) else { return vec![] };
    let (at, slope) = (data.at(at), DVec2::from(*slope));
    // 2. 屋根の板に穴をあける
    let mut items = crate::edit::cut_slabs(data, |i, _| i == id, std::slice::from_ref(&flat), || Id::MAX);
    // 穴を横切る垂木は、穴の縁で切る
    let mut rest: Vec<(Id, DVec3, DVec3)> = vec![];
    for (i, m) in &data.elements {
        let (Body::Member { a, b, .. }, true) = (&m.body, data.types.get(&m.ty).is_some_and(|t| t.role == Role::Rafter)) else { continue };
        let (p, q) = (data.at(a), data.at(b));
        let len = p.truncate().distance(q.truncate());
        let d = (q - p).truncate().normalize_or_zero();
        if (top(e).unwrap_or(0.0) - p.lerp(q, 0.5).z).abs() > 3000.0 {
            continue;
        }
        for (s0, s1) in roof::clip_line(&ring, p.truncate(), d) {
            let (s0, s1) = (s0.max(0.0), s1.min(len));
            if s1 - s0 < 10.0 {
                continue;
            }
            items.push((*i, None));
            for (u, v) in [(0.0, s0 - 30.0), (s1 + 30.0, len)] {
                if v - u > 200.0 {
                    rest.push((m.ty, p.lerp(q, u / len), p.lerp(q, v / len)));
                }
            }
        }
    }
    // 3. 切った垂木の残りを置き直し、穴の縁に枠、その上にガラスを、屋根の勾配に沿って置く
    let lift = |p: DVec2, up: f64| p.extend(at.z + slope.dot(p - at.truncate()) + up);
    let n = ring.len();
    let w = data.types.get(&frame).map_or(40.0, |t| t.section.size().0);
    let mut b = Builder::new(doc);
    for (ty, p, q) in rest {
        b.member(ty, p, q);
    }
    for i in 0..n {
        let (p, q) = (ring[i], ring[(i + 1) % n]);
        let d = (q - p).normalize_or_zero();
        let o = d.perp() * (w / 2.0);
        b.member(frame, lift(p + o, 80.0), lift(q + o, 80.0));
    }
    b.slab(glass, lift(center, 88.0), ring, slope);
    let made = b.items;
    items.extend(made);
    items
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::{RoofKind, Template, create, default_roof, new_roof, rebuild_roof};
    use crate::derive::Model;
    use crate::doc::tests::temp;
    use crate::scene::Scene;

    fn count(d: &Doc, name: &str) -> usize {
        let id = type_ids(&d.data)[name];
        d.data.elements.values().filter(|e| e.ty == id).count()
    }

    #[test]
    fn roof_edges_follow_every_outer_edge() {
        for (kind, boards, gutters, soffits) in [(RoofKind::Gable, 6, 2, 2), (RoofKind::Hip, 4, 4, 4), (RoofKind::Shed, 4, 1, 1)] {
            let mut d = Doc::open(&temp(&format!("trim-{kind:?}"))).unwrap();
            create(&mut d, Template::Empty);
            let roof = Roof { kind, ..default_roof(&type_ids(&d.data)) };
            let ring = crate::build::corners(DVec2::ZERO, DVec2::new(9000.0, 7000.0));
            let items = new_roof(&mut d, roof, ring, 3000.0).unwrap();
            d.commit("屋根", items);
            assert_eq!((count(&d, "破風板"), count(&d, "雨樋"), count(&d, "軒天")), (boards, gutters, soffits), "{kind:?}");
            // 形にならない部材がなく、雨樋は屋根の縁より外にある
            let (mut m, mut s) = (Model::default(), Scene::default());
            m.rebuild(&d.data, &mut s);
            assert!(d.data.elements.keys().all(|i| m.net.contains_key(i)));
            let gutter = type_ids(&d.data)["雨樋"];
            assert!(d.data.elements.values().filter(|e| e.ty == gutter).all(|e| {
                let p = e.path().unwrap();
                let c = p.point(p.len() / 2.0);
                c.x < -600.0 || c.y < -600.0 || c.x > 9600.0 || c.y > 7600.0
            }));
            // 付けない設定で作り直すと、なくなる
            let (id, mut a) = d.data.roofs.iter().next().map(|r| (*r.0, r.1.clone())).unwrap();
            (a.roof.fascia, a.roof.gutter, a.roof.soffit) = (0, 0, 0);
            let items = rebuild_roof(&mut d, id, a).unwrap();
            d.commit("作り直し", items);
            assert_eq!(count(&d, "破風板") + count(&d, "雨樋") + count(&d, "縦樋") + count(&d, "軒天"), 0);
        }
    }

    #[test]
    fn skirting_stops_at_doors_and_is_replaced() {
        let mut d = Doc::open(&temp("trim-room")).unwrap();
        create(&mut d, Template::Home);
        let level = d.data.rooms.values().next().unwrap().level;
        let items = room_edges(&mut d, level);
        d.commit("幅木", items);
        let n = count(&d, "幅木");
        // 部屋は5つ。出入口で切れるので、辺の数より多くなる
        assert!(n > 22 && count(&d, "廻り縁") >= 20, "{n} {}", count(&d, "廻り縁"));
        // 寝室の南の窓（床まで開く、x = 7000〜9550）には掛からない
        let id = type_ids(&d.data)["幅木"];
        assert!(d.data.elements.values().filter(|e| e.ty == id).all(|e| {
            let p = e.path().unwrap();
            !(p.a.y.max(p.b.y) < 200.0 && p.a.x.min(p.b.x) < 9500.0 && p.a.x.max(p.b.x) > 7050.0)
        }));
        let items = room_edges(&mut d, level);
        d.commit("幅木", items);
        assert_eq!(count(&d, "幅木"), n, "付け直しても増えない");
    }

    #[test]
    fn skylight_cuts_the_roof_and_rafters() {
        let mut d = Doc::open(&temp("trim-skylight")).unwrap();
        create(&mut d, Template::Empty);
        let roof = default_roof(&type_ids(&d.data));
        let items = new_roof(&mut d, roof, crate::build::corners(DVec2::ZERO, DVec2::new(9000.0, 7000.0)), 3000.0).unwrap();
        d.commit("屋根", items);
        let before = count(&d, "垂木");
        let hole: Ring = [[3000.0, 1000.0], [4500.0, 1000.0], [4500.0, 2200.0], [3000.0, 2200.0]].to_vec();
        let items = skylight(&mut d, &hole, 3000.0);
        d.commit("天窓", items);
        assert_eq!((count(&d, "天窓"), count(&d, "天窓枠")), (1, 4));
        assert!(count(&d, "垂木") > before);
        let holes: usize = d.data.elements.values().map(|e| if let Body::Slab { holes, .. } = &e.body { holes.len() } else { 0 }).sum();
        assert_eq!(holes, 1);
        assert!(skylight(&mut d, &vec![[90_000.0, 0.0], [91_000.0, 0.0], [91_000.0, 1000.0]], 3000.0).is_empty());
    }

    #[test]
    fn posts_reach_the_ground() {
        let mut d = Doc::open(&temp("trim-posts")).unwrap();
        create(&mut d, Template::Empty);
        let ty = type_ids(&d.data)["ウッドデッキ"];
        let mut b = Builder::new(&mut d);
        let id = b.slab(ty, DVec3::Z * 500.0, crate::build::corners(DVec2::ZERO, DVec2::new(3600.0, 1800.0)), DVec2::ZERO);
        let items = b.items;
        d.commit("床", items);
        let items = floor_posts(&mut d, &[id]);
        d.commit("束", items);
        assert_eq!((count(&d, "大引"), count(&d, "床束")), (3, 12));
    }
}
