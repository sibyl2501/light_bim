//! 線で表す部材（壁、梁、手すりなど）の編集：延長と切断、平行複写、分割、向きの反転。

use crate::build::Items;
use crate::doc::{Body, Data, Element, Id, Item, Opening, Point};
use crate::ids::IdSet;
use crate::path::Path;
use crate::region::{Ring, subtract};
use glam::DVec2;

/// 線の上の位置 s。0〜長さの外なら、線を延ばした先を指す。
fn at(p: &Path, s: f64) -> DVec2 {
    p.point(s)
}

/// 点 q が、線を延ばした先も含めてどの位置にあるか
fn locate(p: &Path, q: DVec2, near: f64) -> f64 {
    match p.center() {
        None => (q - p.a).dot((p.b - p.a).normalize_or_zero()),
        Some(c) => {
            let r = p.a.distance(c);
            let turn = (p.a - c).angle_to(q - c) * p.theta.signum();
            // 1周ごとに同じ位置へ戻るので、near に最も近いものを選ぶ
            let around = std::f64::consts::TAU * r;
            let s = turn * r;
            s + ((near - s) / around).round() * around
        }
    }
}

/// line（延ばした先も含む）と p が交わる、p の上の位置
fn crossings(p: &Path, line: &Path, near: f64) -> Vec<f64> {
    // 中心 c、半径 r の円と、点 o を通る向き d の直線との交点
    let on_circle = |c: DVec2, r: f64, o: DVec2, d: DVec2| -> Vec<DVec2> {
        let t = (c - o).dot(d);
        let h2 = r * r - (o + d * t).distance_squared(c);
        if h2 < 0.0 { vec![] } else { vec![o + d * (t - h2.sqrt()), o + d * (t + h2.sqrt())] }
    };
    let dir = |p: &Path| (p.b - p.a).normalize_or_zero();
    let hits: Vec<DVec2> = match (p.center(), line.center()) {
        // 直線と直線
        (None, None) => {
            let (d, e) = (dir(p), dir(line));
            let det = d.perp_dot(e);
            if det.abs() < 1e-6 { vec![] } else { vec![p.a + d * ((line.a - p.a).perp_dot(e) / det)] }
        }
        (Some(c), None) => on_circle(c, p.a.distance(c), line.a, dir(line)),
        (None, Some(c)) => on_circle(c, line.a.distance(c), p.a, dir(p)),
        // 円と円。中心 c から k への線に沿った距離 x と、その線からの離れ h で、2つの交点を求める。
        (Some(c), Some(k)) => {
            let (r, q, d) = (p.a.distance(c), line.a.distance(k), c.distance(k));
            if d < 1e-6 || d > r + q || d < (r - q).abs() {
                vec![]
            } else {
                let x = (d * d + r * r - q * q) / (2.0 * d);
                let h = (r * r - x * x).max(0.0).sqrt();
                let e = (k - c) / d;
                vec![c + e * x + e.perp() * h, c + e * x - e.perp() * h]
            }
        }
    };
    hits.into_iter().map(|q| locate(p, q, near)).collect()
}

/// 平面上の線の s0〜s1 の部分だけの部材にする。範囲は元の線の外でもよい。
fn part(data: &Data, e: &Element, s0: f64, s1: f64) -> Result<Element, String> {
    let path = e.path().ok_or("線で描いた部材ではありません")?;
    let len = path.len();
    if s1 - s0 < 10.0 || len < 1.0 {
        return Err("部材の長さがなくなります".into());
    }
    let round = |p: DVec2| (p * 1000.0).round() / 1000.0;
    let (p, q) = (round(at(&path, s0)), round(at(&path, s1)));
    let bend = if path.theta == 0.0 { 0.0 } else { (path.theta * (s1 - s0) / len / 4.0).tan() };
    if path.theta.abs() * (s1 - s0) / len > 6.0 {
        return Err("円弧が1周してしまいます".into());
    }
    // 高さは、線に沿って一定の割合で変わる
    let height = |a: &Point, b: &Point, s: f64| data.z(a) + (data.z(b) - data.z(a)) * s / len;
    let mut out = e.clone();
    match &mut out.body {
        Body::Member { arch, .. } if *arch != 0.0 => return Err("上へ反らせた梁は、切ったり延ばしたりできません".into()),
        Body::Member { a, b, bulge, .. } | Body::Railing { a, b, bulge, .. } | Body::Line { a, b, bulge, .. } => {
            let (z0, z1) = (height(a, b, s0), height(a, b, s1));
            let (h0, h1) = (data.z(a), data.z(b));
            a.set_xy(p);
            b.set_xy(q);
            a.dz += z0 - h0;
            b.dz += z1 - h1;
            *bulge = bend;
        }
        Body::Wall { a, b, top, bulge, openings, .. } => {
            a.set_xy(p);
            b.set_xy(q);
            top.set_xy(p);
            *bulge = bend;
            // 残る範囲に中心がある開口だけを引き継ぐ
            openings.retain(|o| o.at + o.w / 2.0 > s0 && o.at + o.w / 2.0 < s1);
            for o in openings {
                o.at = (o.at - s0).max(0.0);
                o.w = o.w.min(s1 - s0 - o.at);
            }
        }
        Body::Curtain { a, b, top, bulge, .. } => {
            a.set_xy(p);
            b.set_xy(q);
            top.set_xy(p);
            *bulge = bend;
        }
        _ => return Err("壁、梁、手すり、カーテンウォールで使えます".into()),
    }
    Ok(out)
}

/// 部材を、境界の線まで延ばすか切る。click のある側を残す。
pub fn trim(data: &Data, id: Id, click: DVec2, border: &Path) -> Result<Element, String> {
    let e = data.elements.get(&id).ok_or("部材がありません")?;
    let path = e.path().filter(|p| p.chord() > 1.0).ok_or("壁や梁など、線で描いた部材を選んでください")?;
    let len = path.len();
    let s = path.nearest(click).1;
    let hit = crossings(&path, border, s).into_iter().min_by(|a, b| (a - s).abs().total_cmp(&(b - s).abs()));
    let hit = hit.ok_or("2本の線が平行か、交わらない位置にあります")?;
    // 遠くで交わるのは、ほぼ平行な線を選んだとき
    if hit < -200_000.0 || hit > len + 200_000.0 {
        return Err("2本の線がほとんど平行です".into());
    }
    if hit > s { part(data, e, 0.0, hit) } else { part(data, e, hit, len) }
}

/// 2本を、互いの線が交わる角までそろえる。クリックした側を残す。
pub fn corner(data: &Data, a: (Id, DVec2), b: (Id, DVec2)) -> Result<Items, String> {
    let line = |id: Id| data.elements.get(&id).and_then(Element::path).ok_or("壁や梁など、線で描いた部材を選んでください".to_owned());
    let (p, q) = (line(a.0)?, line(b.0)?);
    let (x, y) = (trim(data, a.0, a.1, &q)?, trim(data, b.0, b.1, &p)?);
    Ok(vec![(a.0, Some(Item::Element(x))), (b.0, Some(Item::Element(y)))])
}

/// 進行方向の左へ d だけ離した、平行な部材。開口は写さない。
pub fn parallel(e: &Element, d: f64) -> Result<Element, String> {
    let path = e.path().filter(|p| p.chord() > 1.0).ok_or("壁や梁など、線で描いた部材を選んでください")?;
    // 円弧の内側へ、半径より大きくずらすことはできない
    if path.center().is_some_and(|c| (path.a - c).dot(path.tangent(0.0).perp()) * d < 0.0 && path.a.distance(c) - d.abs() < 100.0) {
        return Err("円弧の半径より大きくずらせません".into());
    }
    let round = |p: DVec2| (p * 1000.0).round() / 1000.0;
    let ends = [0.0, path.len()].map(|s| round(path.point(s) + path.tangent(s).perp() * d));
    let mut out = e.clone();
    let mut points = out.points_mut();
    points[0].set_xy(ends[0]);
    points[1].set_xy(ends[1]);
    if let Some(top) = points.get_mut(2) {
        top.set_xy(ends[0]);
    }
    if let Body::Wall { openings, .. } = &mut out.body {
        openings.clear();
    }
    Ok(out)
}

/// 点に最も近い位置で2つに分ける
pub fn split(data: &Data, id: Id, p: DVec2, step: f64) -> Result<(Element, Element), String> {
    let e = data.elements.get(&id).ok_or("部材がありません")?;
    let path = e.path().filter(|p| p.chord() > 1.0).ok_or("壁や梁など、線で描いた部材を選んでください")?;
    let s = (path.nearest(p).1 / step.max(1.0)).round() * step.max(1.0);
    if let Body::Wall { openings, .. } = &e.body {
        if openings.iter().any(|o| o.at < s - 1.0 && o.at + o.w > s + 1.0) {
            return Err("開口の途中では分けられません".into());
        }
    }
    Ok((part(data, e, 0.0, s)?, part(data, e, s, path.len())?))
}

/// 始点と終点を入れ替える。形は変えず、壁の内と外（層の順序）だけが反対になる。
pub fn reverse(e: &Element) -> Element {
    let len = e.path().map_or(0.0, |p| p.len());
    let mut out = e.clone();
    match &mut out.body {
        Body::Wall { a, b, top, offset, openings, bulge, lean, .. } => {
            (a.x, a.y, b.x, b.y) = (b.x, b.y, a.x, a.y);
            top.set_xy(a.xy());
            (*offset, *bulge, *lean) = (-*offset, -*bulge, -*lean);
            for o in openings {
                *o = Opening { at: len - o.at - o.w, flip: o.flip ^ 3, ..*o };
            }
        }
        Body::Curtain { a, b, top, offset, bulge, .. } => {
            (a.x, a.y, b.x, b.y) = (b.x, b.y, a.x, a.y);
            top.set_xy(a.xy());
            (*offset, *bulge) = (-*offset, -*bulge);
        }
        _ => {}
    }
    out
}

/// 平面での変換（移動・回転・鏡映）をした部材。裏返す変換では、壁の内と外、建具の開く側も対応する側に保つ。
pub fn moved(e: &Element, f: impl Fn(DVec2) -> DVec2) -> Element {
    let mut out = e.clone();
    let o = f(DVec2::ZERO);
    let turned = (f(DVec2::X) - o).perp_dot(f(DVec2::Y) - o) < 0.0;
    out.map_xy(f);
    // 向きを正しく求めるため、座標は変換した後で丸める
    let round = |p: DVec2| (p * 1e4).round() / 1e4;
    for p in out.points_mut() {
        p.set_xy(round(p.xy()));
    }
    if let Body::Slab { outline, holes, .. } = &mut out.body {
        outline.iter_mut().chain(holes.iter_mut().flatten()).for_each(|p| *p = round((*p).into()).into());
    }
    if !turned {
        return out;
    }
    if let Body::Wall { openings, .. } = &mut out.body {
        openings.iter_mut().for_each(|o| o.flip ^= 2);
    }
    reverse(&out)
}

/// 高さ z にある床のうち、rings と重なるものに穴をあける。床が分かれたら、増えた分に new で番号を付ける。
pub fn cut_slabs(data: &Data, only: impl Fn(Id, &Element) -> bool, rings: &[Ring], mut new: impl FnMut() -> Id) -> Items {
    let mut ids: Vec<&Id> = data.elements.keys().collect();
    ids.sort_unstable();
    let mut items: Items = vec![];
    for id in ids {
        let e = &data.elements[id];
        let Body::Slab { at, outline, holes, slope } = &e.body else { continue };
        if !only(*id, e) || !rings.iter().any(|r| crate::region::overlap(r, outline) > 100.0) {
            continue;
        }
        let left = subtract(outline, holes, rings);
        if left.is_empty() {
            items.push((*id, None));
        }
        for (n, r) in left.into_iter().enumerate() {
            let body = Body::Slab { at: *at, outline: r.outline, holes: r.holes, slope: *slope };
            items.push((if n == 0 { *id } else { new() }, Some(Item::Element(Element { ty: e.ty, body }))));
        }
    }
    items
}

/// 小屋組の部材をすべて動かすとき、作り直すための情報も同じように動かす
pub fn carry(data: &Data, moved: &IdSet, f: impl Fn(DVec2) -> DVec2, dz: f64) -> Items {
    data.roofs
        .iter()
        .filter(|(_, r)| r.members.iter().all(|m| moved.contains(m) || !data.elements.contains_key(m)))
        .map(|(id, r)| {
            let mut r = r.clone();
            for p in &mut r.ring {
                *p = f((*p).into()).into();
            }
            r.at.dz += dz;
            (*id, Some(Item::Roof(r)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::{Align, Fill, Level};

    fn data(bodies: Vec<Body>) -> Data {
        let mut d = Data::default();
        d.levels.insert(1, Level { name: "1F".into(), z: 0.0 });
        for (i, body) in bodies.into_iter().enumerate() {
            d.elements.insert(10 + i as Id, Element { ty: 0, body });
        }
        d
    }
    fn p(x: f64, y: f64, dz: f64) -> Point {
        Point { x, y, level: 1, dz }
    }
    fn wall(a: [f64; 2], b: [f64; 2], bulge: f64, holes: &[(f64, f64)]) -> Body {
        let openings = holes.iter().map(|(at, w)| Opening { at: *at, sill: 0.0, w: *w, h: 2000.0, fill: Fill::Door, flip: 0 }).collect();
        Body::Wall { a: p(a[0], a[1], 0.0), b: p(b[0], b[1], 0.0), top: p(a[0], a[1], 3000.0), offset: 0.0, openings, bulge, attach: false, lean: 0.0 }
    }
    fn ends(e: &Element) -> [[f64; 2]; 2] {
        let q = e.path().unwrap();
        [q.a, q.b].map(|p| [p.x.round(), p.y.round()])
    }

    #[test]
    fn trim_keeps_the_clicked_side_and_openings_stay_in_place() {
        let d = data(vec![wall([0.0, 0.0], [6000.0, 0.0], 0.0, &[(500.0, 800.0), (4000.0, 900.0)]), wall([2000.0, -1000.0], [2000.0, 3000.0], 0.0, &[])]);
        let border = d.elements[&11].path().unwrap();
        // 右側を残す：始点が動くので、開口の位置も始点からの距離に直る
        let e = trim(&d, 10, DVec2::new(5000.0, 10.0), &border).unwrap();
        assert_eq!(ends(&e), [[2000.0, 0.0], [6000.0, 0.0]]);
        let Body::Wall { openings, .. } = &e.body else { panic!() };
        assert_eq!(openings.iter().map(|o| o.at).collect::<Vec<_>>(), [2000.0]);
        assert_eq!(ends(&trim(&d, 10, DVec2::new(100.0, 0.0), &border).unwrap()), [[0.0, 0.0], [2000.0, 0.0]]);
        // 境界の壁は、交点まで達していなくてもよい
        let far = Path::new(DVec2::new(9000.0, 5000.0), DVec2::new(9000.0, 6000.0), 0.0);
        assert_eq!(ends(&trim(&d, 10, DVec2::new(100.0, 0.0), &far).unwrap())[1], [9000.0, 0.0]);
        assert!(trim(&d, 10, DVec2::ZERO, &Path::new(DVec2::Y, DVec2::ONE, 0.0)).is_err());
    }

    #[test]
    fn corner_joins_two_lines_and_arcs_follow_their_circle() {
        let half = Path::new(DVec2::new(1000.0, 0.0), DVec2::new(-1000.0, 0.0), 1.0);
        let d = data(vec![wall([0.0, 0.0], [3000.0, 0.0], 0.0, &[]), wall([5000.0, 1000.0], [5000.0, 4000.0], 0.0, &[]), wall([1000.0, 0.0], [-1000.0, 0.0], 1.0, &[])]);
        let items = corner(&d, (10, DVec2::new(1000.0, 0.0)), (11, DVec2::new(5000.0, 3000.0))).unwrap();
        let e: Vec<_> = items.iter().map(|i| if let Some(Item::Element(e)) = &i.1 { ends(e) } else { panic!() }).collect();
        assert_eq!(e, [[[0.0, 0.0], [5000.0, 0.0]], [[5000.0, 0.0], [5000.0, 4000.0]]]);
        // 半円を x = 0 の線で切ると、頂点までの四半円になる
        let e = trim(&d, 12, DVec2::new(900.0, 400.0), &Path::new(DVec2::ZERO, DVec2::Y, 0.0)).unwrap();
        assert_eq!(ends(&e), [[1000.0, 0.0], [0.0, 1000.0]]);
        assert!((e.path().unwrap().len() - half.len() / 2.0).abs() < 0.5);
    }

    #[test]
    fn split_parts_cover_the_original_and_sloped_beams_keep_their_line() {
        let beam = Body::Member { a: p(0.0, 0.0, 0.0), b: p(4000.0, 0.0, 1000.0), roll: 0.0, align: Align::Top, bulge: 0.0, arch: 0.0 };
        let d = data(vec![beam, wall([0.0, 0.0], [5000.0, 0.0], 0.0, &[(1000.0, 900.0), (3000.0, 900.0)])]);
        let (a, b) = split(&d, 10, DVec2::new(1002.0, 50.0), 10.0).unwrap();
        let z = |e: &Element| e.points().iter().map(|p| p.dz).collect::<Vec<_>>();
        assert_eq!((z(&a), z(&b)), (vec![0.0, 250.0], vec![250.0, 1000.0]));
        assert!(split(&d, 11, DVec2::new(1500.0, 0.0), 10.0).is_err(), "開口の途中");
        let (a, b) = split(&d, 11, DVec2::new(2500.0, 0.0), 10.0).unwrap();
        let at = |e: &Element| if let Body::Wall { openings, .. } = &e.body { openings[0].at } else { panic!() };
        assert_eq!((at(&a), at(&b)), (1000.0, 500.0));
    }

    #[test]
    fn parallel_and_reverse() {
        let d = data(vec![wall([0.0, 0.0], [5000.0, 0.0], 0.0, &[(1000.0, 900.0)]), wall([1000.0, 0.0], [-1000.0, 0.0], 1.0, &[])]);
        assert_eq!(ends(&parallel(&d.elements[&10], 1500.0).unwrap()), [[0.0, 1500.0], [5000.0, 1500.0]]);
        // 反時計回りの円弧では、左が内側になる
        let e = parallel(&d.elements[&11], -500.0).unwrap();
        assert_eq!(ends(&e), [[1500.0, 0.0], [-1500.0, 0.0]]);
        assert!(parallel(&d.elements[&11], 950.0).is_err());
        let r = reverse(&d.elements[&10]);
        let Body::Wall { openings, .. } = &r.body else { panic!() };
        assert_eq!((ends(&r), openings[0].at, openings[0].flip), ([[5000.0, 0.0], [0.0, 0.0]], 3100.0, 3));
        assert_eq!(reverse(&r), d.elements[&10]);
    }
}
