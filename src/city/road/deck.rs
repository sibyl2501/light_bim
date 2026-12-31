//! 地面から離れた床：歩行者デッキ、線路と道路の高架、階段、柱だけの屋根。長さは m。多角形の演算だけは mm で行う。

use crate::city::land::{bounds, inside};
use crate::city::roads::steps;
use crate::city::soup::Soup;
use crate::geometry::BASE;
use crate::region::{self, Region};
use glam::{DVec2, DVec3};

/// 板の輪郭を m に直す。外周は反時計回り、穴は時計回り。
pub fn rings(r: &Region) -> Vec<Vec<DVec2>> {
    std::iter::once(&r.outline).chain(&r.holes).map(|r| region::points(r).into_iter().map(|p| p / 1000.0).collect()).collect()
}

pub fn within(p: DVec2, r: &[Region]) -> bool {
    r.iter().any(|r| r.contains(p * 1000.0))
}

fn at(r: &[DVec2], z: f64) -> Vec<DVec3> {
    r.iter().map(|p| p.extend(z)).collect()
}

/// 上の面が top、厚さが thick の床
pub fn slab(out: &mut Soup, list: &[Region], top: f64, thick: f64) {
    for r in list {
        let r = rings(r);
        out.face(&r.iter().map(|r| at(r, top)).collect::<Vec<_>>(), BASE);
        // 裏の面は、逆向きにたどる
        out.face(&r.iter().map(|r| at(&r.iter().rev().copied().collect::<Vec<_>>(), top - thick)).collect::<Vec<_>>(), BASE);
        for r in &r {
            for i in 0..r.len() {
                let (a, b) = (r[i], r[(i + 1) % r.len()]);
                out.face(&[vec![a.extend(top - thick), b.extend(top - thick), b.extend(top), a.extend(top)]], BASE);
            }
        }
    }
}

/// 床の縁に立てる手すりや壁。open の所には立てない。
pub fn guard(out: &mut Soup, list: &[Region], z: f64, tall: f64, thick: f64, open: impl Fn(DVec2) -> bool) {
    for r in list.iter().flat_map(rings) {
        for i in 0..r.len() {
            let (a, b) = (r[i], r[(i + 1) % r.len()]);
            let (d, l) = ((b - a).normalize_or_zero(), a.distance(b));
            // 長い辺は 3m ごとに分けて、1枚ずつ要るかどうかを決める
            let n = (l / 3.0).ceil().max(1.0) as usize;
            let need: Vec<bool> = (0..n).map(|k| !open(a + d * l * (k as f64 + 0.5) / n as f64 - d.perp() * 0.5)).collect();
            let mut k = 0;
            while k < n {
                let m = need[k..].iter().take_while(|w| **w).count();
                if m > 0 {
                    let (s, e) = (l * k as f64 / n as f64, l * (k + m) as f64 / n as f64);
                    out.block(a.extend(z), d, DVec3::new(s, 0.0, 0.0), DVec3::new(e, thick, tall), BASE);
                }
                k += m.max(1);
            }
        }
    }
}

/// 床を支える柱の位置。床の向き angle に合わせた格子の上で、縁から離れた、free な点。
pub fn posts(list: &[Region], angle: f64, every: f64, free: impl Fn(DVec2) -> bool) -> Vec<DVec2> {
    let (a, b) = (DVec2::from_angle(angle), DVec2::from_angle(angle).perp());
    let mut out: Vec<DVec2> = vec![];
    for r in list {
        let o = rings(r).remove(0);
        let (lo, hi) = bounds(o.iter().map(|p| DVec2::new(p.dot(a), p.dot(b))));
        let n = ((hi - lo) / every).ceil().max(DVec2::ONE);
        for i in 0..n.x as usize {
            for j in 0..n.y as usize {
                let q = lo + (hi - lo) * (DVec2::new(i as f64, j as f64) + 0.5) / n;
                let p = a * q.x + b * q.y;
                let safe = [DVec2::ZERO, a, b, -a, -b].iter().all(|d| r.contains((p + *d * 0.7) * 1000.0));
                if safe && free(p) && out.iter().all(|q| q.distance(p) > every * 0.6) {
                    out.push(p);
                }
            }
        }
    }
    out
}

/// line に沿って、始まりの高さ z.0 から終わりの高さ z.1 まで続く階段と、その両側の手すり
pub fn stairs(step: &mut Soup, rail: &mut Soup, line: &[DVec2], wide: f64, z: (f64, f64)) {
    let run: f64 = line.windows(2).map(|s| s[0].distance(s[1])).sum();
    let n = ((z.1 - z.0).abs() / 0.17).round().max(1.0);
    let tread = run / n;
    for (i, (p, d)) in steps(line, tread).into_iter().enumerate() {
        let k = if z.1 > z.0 { i as f64 + 1.0 } else { n - i as f64 };
        let top = z.0.min(z.1) + (z.1 - z.0).abs() * (k / n).min(1.0);
        step.block(p.extend(top), d, DVec3::new(-tread / 2.0, -wide / 2.0, -0.45), DVec3::new(tread / 2.0, wide / 2.0, 0.0), BASE);
        for y in [-wide / 2.0, wide / 2.0 - 0.06] {
            rail.block(p.extend(top), d, DVec3::new(-tread / 2.0, y, -0.3), DVec3::new(tread / 2.0, y + 0.06, 1.05), BASE);
        }
    }
}

/// 柱だけの屋根。z は地面の高さ、tall は軒の高さ。
pub fn shelter(out: &mut Soup, ring: &[DVec2], z: f64, tall: f64) {
    let r = Region { outline: crate::city::site::mm(ring), holes: vec![] };
    slab(out, std::slice::from_ref(&r), z + tall, 0.22);
    let c = ring.iter().sum::<DVec2>() / ring.len() as f64;
    let mut used: Vec<DVec2> = vec![];
    for p in ring {
        let q = *p + (c - *p).normalize_or_zero() * 0.5;
        if inside(q, ring) && used.iter().all(|u| u.distance(q) > 2.5) {
            used.push(q);
            out.column(q.extend(z), 0.09, tall - 0.22, BASE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::city::site::mm;

    fn plate(w: f64, d: f64) -> Vec<Region> {
        vec![Region { outline: mm(&crate::build::corners(DVec2::ZERO, DVec2::new(w, d))), holes: vec![] }]
    }

    #[test]
    fn decks_have_a_floor_posts_and_open_edges() {
        let list = plate(30.0, 6.0);
        let (mut s, mut g) = (Soup::default(), Soup::default());
        slab(&mut s, &list, 6.6, 1.0);
        assert!((s.seen_from_above() - 180.0).abs() < 1e-6);
        let z = s.pos.iter().map(|p| p.z);
        assert!((z.clone().fold(f64::MAX, f64::min) - 5.6).abs() < 1e-9 && (z.fold(0.0, f64::max) - 6.6).abs() < 1e-9);
        // 西の端は、隣の床につながるので手すりがない
        guard(&mut g, &list, 6.6, 1.1, 0.06, |p| p.x < 0.0);
        let west = g.pos.iter().filter(|p| p.x < 0.05 && p.y > 0.5 && p.y < 5.5).count();
        assert!(west == 0 && !g.idx.is_empty());
        let p = posts(&list, 0.0, 10.0, |p| p.x > 12.0);
        assert!(p.len() == 2 && p.iter().all(|p| within(*p, &list)), "{p:?}");
    }

    #[test]
    fn stairs_climb_to_both_ends() {
        for z in [(0.0, 6.6), (6.6, 0.0)] {
            let (mut s, mut r) = (Soup::default(), Soup::default());
            stairs(&mut s, &mut r, &[DVec2::ZERO, DVec2::new(12.0, 0.0)], 3.0, z);
            let top = |x: f64| s.pos.iter().filter(|p| (p.x - x).abs() < 0.4).map(|p| p.z).fold(f64::MIN, f64::max);
            assert!((top(0.0) - z.0).abs() < 0.4 && (top(12.0) - z.1).abs() < 0.4, "{} {}", top(0.0), top(12.0));
        }
    }
}
