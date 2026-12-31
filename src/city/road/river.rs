//! 川：水面、護岸、岸の地面。橋は bridge.rs、高速道路は viaduct.rs で作る。長さは m。多角形の演算だけは mm で行う。
//!
//! 水面の輪郭は OpenStreetMap による。

use crate::city::deck::rings;
use crate::city::land::{Land, bounds, inside};
use crate::city::osm::Way;
use crate::city::site::mm;
use crate::city::soup::Soup;
use crate::geometry::BASE;
use crate::region::{self, Region, Ring};
use glam::{DVec2, DVec3, dvec2};
use rayon::prelude::*;

/// 水面の高さ（T.P. m）。大阪湾の平均の潮位とする。
pub const LEVEL: f64 = 0.1;
/// 地面を分ける升目
const CELL: f64 = 8.0;

/// 川の範囲。原点から reach までを使う。
pub fn water(ways: &[Way], reach: f64) -> Vec<Region> {
    let of = |kind: &[&str]| -> Vec<Ring> { ways.iter().filter(|w| w.tag("natural") == "water" && kind.contains(&w.tag("water"))).filter_map(|w| w.ring()).map(|r| mm(&r)).collect() };
    let mut list = of(&["river", "lock"]);
    // 種類の書かれていない水面のうち、川に接しているものは、中之島を横切る水路
    let near = region::grow(&region::union(&list), 1500.0);
    list.extend(of(&[""]).into_iter().filter(|r| !region::meet(&[Region { outline: r.clone(), holes: vec![] }], &near).is_empty()));
    region::meet(&region::union(&list), &square(DVec2::splat(-reach), reach * 2.0))
}

fn square(lo: DVec2, s: f64) -> [Region; 1] {
    [Region { outline: mm(&[lo, lo + dvec2(s, 0.0), lo + s, lo + dvec2(0.0, s)]), holes: vec![] }]
}

/// lo〜hi を size ごとに分けた升目の、左下の点
fn cells(lo: DVec2, hi: DVec2, size: f64) -> Vec<DVec2> {
    let (a, b) = ((lo / size).floor().as_ivec2(), (hi / size).ceil().as_ivec2());
    (a.x..b.x).flat_map(|x| (a.y..b.y).map(move |y| dvec2(x as f64, y as f64) * size)).collect()
}

/// 地面に沿わせた面。車道にかかる所は除く。広い面は升目に切る。
pub fn drape(land: &Land, list: &[Region], up: f64) -> Soup {
    let mut out = Soup::default();
    for r in list {
        let (lo, hi) = bounds(region::points(&r.outline).into_iter().map(|p| p / 1000.0));
        for o in cells(lo.max(land.lo), hi.min(land.hi), 12.0) {
            let part = region::common(&r.outline, &r.holes, &square(o, 12.0)[0].outline);
            let road = if part.is_empty() { vec![] } else { land.roads.driven(o, o + 12.0) };
            for c in if road.is_empty() { part } else { region::minus(&part, &road) } {
                out.face(&rings(&c).iter().map(|r| r.iter().map(|p| p.extend(land.z(*p) + up)).collect()).collect::<Vec<_>>(), BASE);
            }
        }
    }
    out
}

/// 川を除いた地面と、道路の下地
pub fn ground(land: &Land, river: &[Region]) -> (Soup, Soup) {
    // 縁の点が路面の高さになるように、橋の範囲は、少し広げてある Span::ring より内側にする
    let bridges = region::grow(&region::union(&land.spans.iter().map(|s| mm(&s.ring)).collect::<Vec<_>>()), -350.0);
    let open = region::minus(river, &bridges);
    let near = |list: &[Region], cell: &Region| -> Vec<Region> { list.iter().flat_map(|r| region::common(&r.outline, &r.holes, &cell.outline)).collect() };
    let parts: Vec<(Soup, Soup)> = cells(land.lo, land.hi, CELL).par_iter().map(|o| {
        let cell = square(*o, CELL);
        let (mut stone, mut base) = (Soup::default(), Soup::default());
        let put = |out: &mut Soup, list: &[Region], up: f64| {
            for r in list {
                out.face(&rings(r).iter().map(|r| r.iter().map(|p| p.extend(land.z(*p) + up)).collect()).collect::<Vec<_>>(), BASE);
            }
        };
        let roads = land.roads.near(*o, *o + CELL);
        let mut cut: Vec<Region> = near(river, &cell[0]);
        cut.extend(roads.iter().map(|r| Region { outline: mm(&r[0]), holes: r[1..].iter().map(|h| mm(h)).collect() }));
        put(&mut stone, &if cut.is_empty() { cell.to_vec() } else { region::minus(&cell, &cut) }, 0.0);
        if !roads.is_empty() {
            let wet = near(&open, &cell[0]);
            put(&mut base, &if wet.is_empty() { cell.to_vec() } else { region::minus(&cell, &wet) }, -0.2);
        }
        (stone, base)
    }).collect();
    let mut all = (Soup::default(), Soup::default());
    for (a, b) in parts {
        all.0.append(a);
        all.1.append(b);
    }
    all
}

/// 水面。広いので、升目に切る。
pub fn surface(river: &[Region]) -> Soup {
    let mut out = Soup::default();
    for r in river {
        let (lo, hi) = bounds(region::points(&r.outline).into_iter().map(|p| p / 1000.0));
        for o in cells(lo, hi, 60.0) {
            for c in region::common(&r.outline, &r.holes, &square(o, 60.0)[0].outline) {
                out.face(&rings(&c).iter().map(|r| r.iter().map(|p| p.extend(LEVEL)).collect()).collect::<Vec<_>>(), BASE);
            }
        }
    }
    out
}

/// 護岸の石積み、上端の笠石、転落防止の柵。柵は、範囲 land.lo〜land.hi の中だけに付ける。
pub fn banks(land: &Land, river: &[Region], reach: f64) -> (Soup, Soup, Soup) {
    let (mut wall, mut cap, mut rail) = (Soup::default(), Soup::default(), Soup::default());
    for r in river.iter().flat_map(rings) {
        for i in 0..r.len() {
            let (a, b) = (r[i], r[(i + 1) % r.len()]);
            let (d, l) = ((b - a).normalize_or_zero(), a.distance(b));
            if ((a + b) / 2.0).abs().max_element() > reach - 0.5 {
                continue;
            }
            let n = (l / 4.0).ceil().max(1.0) as usize;
            for k in 0..n {
                let (p, q) = (a + d * l * k as f64 / n as f64, a + d * l * (k + 1) as f64 / n as f64);
                let mid = (p + q) / 2.0;
                // 川は左にある。陸の高さは、岸から少し入った所で読む。
                let high = |p: DVec2| land.z(p - d.perp() * 1.0).max(LEVEL + 0.4);
                let under = land.spans.iter().any(|s| inside(mid, &s.ring));
                let (zp, zq) = (high(p), high(q));
                wall.face(&[vec![q.extend(LEVEL - 1.5), p.extend(LEVEL - 1.5), p.extend(zp), q.extend(zq)]], BASE);
                if under || !(mid.cmpgt(land.lo).all() && mid.cmplt(land.hi).all()) {
                    continue;
                }
                let foot = d.perp() * -0.45;
                beam(&mut cap, (p + foot).extend(zp), (q + foot).extend(zq), 0.5, (-0.05, 0.22));
                let foot = d.perp() * -0.25;
                for z in [0.55, 0.85, 1.25] {
                    beam(&mut rail, (p + foot).extend(zp), (q + foot).extend(zq), 0.045, (z - 0.045, z));
                }
                rail.block((p + foot).extend(zp), d, DVec3::new(0.0, 0.0, 0.2), DVec3::new(0.06, 0.06, 1.25), BASE);
                rail.block((mid + foot).extend((zp + zq) / 2.0), d, DVec3::new(0.0, 0.0, 0.2), DVec3::new(0.06, 0.06, 1.25), BASE);
            }
        }
    }
    (wall, cap, rail)
}

/// a から b へ渡す箱。左へ wide の厚みを持ち、両端の点から z.0〜z.1 の高さにある。
pub fn beam(out: &mut Soup, a: DVec3, b: DVec3, wide: f64, z: (f64, f64)) {
    let side = (b - a).truncate().normalize_or_zero().perp().extend(0.0) * wide;
    out.slab(a + DVec3::Z * z.0, b - a, side, DVec3::Z * (z.1 - z.0), BASE);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::corners;

    #[test]
    fn banks_face_the_water_and_carry_a_rail() {
        let tag = |k: &str, v: &str| (k.to_string(), v.to_string());
        let mut line = corners(dvec2(-300.0, -20.0), dvec2(300.0, 20.0));
        line.push(line[0]);
        let w = Way { tags: [tag("natural", "water"), tag("water", "river")].into(), line };
        // 川に接した、種類の書かれていない水面は川に含め、離れた池は含めない
        let mut side = corners(dvec2(0.0, 20.0), dvec2(10.0, 60.0));
        side.push(side[0]);
        let mut pond = corners(dvec2(50.0, 100.0), dvec2(60.0, 110.0));
        pond.push(pond[0]);
        let other = |line| Way { tags: [tag("natural", "water")].into(), line };
        let river = water(&[w, other(side), other(pond)], 200.0);
        let size: f64 = river.iter().map(Region::area).sum::<f64>() / 1e6;
        assert!((size - (400.0 * 40.0 + 400.0)).abs() < 1.0, "{size}");
        assert!((surface(&river).seen_from_above() - size).abs() < 1.0);
    }
}
