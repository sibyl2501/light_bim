//! うめきた公園の、起伏のある大屋根。形は、公開されている断面図による。長さは m。

use crate::city::deck::{self, rings};
use crate::city::land::bounds;
use crate::city::site::mm;
use crate::city::soup::Soup;
use crate::geometry::{BASE, GLASS};
use crate::region::{self, Region};
use glam::{DVec2, DVec3, dvec2};

/// うめきた公園の大屋根の軸：地面に付く南西の端と、北東の端
const RIDGE: [DVec2; 2] = [dvec2(-343.0, 2.0), dvec2(-291.0, 111.0)];
/// 軸に沿った断面：南西の端からの距離と、稜線の高さ。広場の大きなアーチ、案内所の棟、カフェの棟の順に山がある。
const SWELL: [(f64, f64); 9] = [(0.0, 0.6), (21.0, 13.5), (47.0, 5.0), (62.0, 7.0), (75.0, 4.6), (83.0, 4.6), (99.0, 7.5), (114.0, 4.2), (121.0, 3.4)];

/// 大屋根の、軸に沿った位置と、地面からの高さ。縁に近いほど低い。
pub fn swell(p: DVec2, edge: f64) -> (f64, f64) {
    let along = (p - RIDGE[0]).dot((RIDGE[1] - RIDGE[0]).normalize());
    let t = along.clamp(SWELL[0].0, SWELL[SWELL.len() - 1].0);
    let i = SWELL.windows(2).position(|w| t <= w[1].0).unwrap_or(SWELL.len() - 2);
    let (a, b) = (SWELL[i], SWELL[i + 1]);
    // 山と谷の間を余弦の曲線でつなぎ、縁から 12m 以内では、縁に近いほど下げる。縁の上で最も低く、稜線の 64% になる。
    let ridge = a.1 + (b.1 - a.1) * (1.0 - ((t - a.0) / (b.0 - a.0) * std::f64::consts::PI).cos()) / 2.0;
    (along, ridge * (1.0 - 0.36 * (1.0 - edge / 12.0).max(0.0).powi(2)))
}

/// 起伏のある大屋根。1.5m の升目に切って、断面図の高さに合わせる。アーチの下には柱を立てず、ほかの棟はガラスで囲む。
pub fn canopy(ring: &[DVec2], z: f64, roof: &mut Soup, post: &mut Soup) {
    let edge = |p: DVec2| (0..ring.len()).map(|i| {
        let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
        let d = b - a;
        p.distance(a + d * ((p - a).dot(d) / d.length_squared().max(1e-9)).clamp(0.0, 1.0))
    }).fold(f64::MAX, f64::min);
    let height = |p: DVec2| z + swell(p, edge(p)).1;
    let (lo, hi) = bounds(ring.iter().copied());
    // 屋根を切る升目の1辺（m）
    const S: f64 = 1.5;
    let (a, b) = ((lo / S).floor().as_ivec2(), (hi / S).ceil().as_ivec2());
    let shape = mm(ring);
    for x in a.x..b.x {
        for y in a.y..b.y {
            let o = dvec2(x as f64, y as f64) * S;
            for r in region::common(&shape, &[], &mm(&[o, o + dvec2(S, 0.0), o + S, o + dvec2(0.0, S)])) {
                for part in rings(&r).iter().take(1) {
                    let up: Vec<DVec3> = part.iter().map(|p| p.extend(height(*p))).collect();
                    let down: Vec<DVec3> = up.iter().rev().map(|p| *p - DVec3::Z * 0.3).collect();
                    // 曲面なので、三角形に分けてから加える
                    for i in 1..up.len() - 1 {
                        roof.face(&[vec![up[0], up[i], up[i + 1]]], BASE);
                        roof.face(&[vec![down[0], down[i], down[i + 1]]], BASE);
                    }
                }
            }
        }
    }
    // 屋根の縁
    for i in 0..ring.len() {
        let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
        let (p, q) = (a.extend(height(a)), b.extend(height(b)));
        let side = vec![p - DVec3::Z * 0.3, q - DVec3::Z * 0.3, q, p];
        roof.face(std::slice::from_ref(&side), BASE);
        roof.face(&[side.into_iter().rev().collect()], BASE);
    }
    let whole = [Region { outline: shape, holes: vec![] }];
    for p in deck::posts(&whole, 0.4, 6.5, |p| edge(p) > 1.0 && swell(p, 0.0).0 > 48.0) {
        post.column(p.extend(z), 0.07, height(p) - z - 0.2, BASE);
    }
    // 案内所とカフェの棟を囲むガラス
    for r in region::grow(&whole, -3500.0) {
        let r = rings(&r).remove(0);
        for i in 0..r.len() {
            let (a, d) = (r[i], r[(i + 1) % r.len()] - r[i]);
            let n = (d.length() / 1.8).ceil().max(1.0);
            for k in 0..n as usize {
                let (p, q) = (a + d * (k as f64 / n), a + d * ((k + 1) as f64 / n));
                let along = swell((p + q) / 2.0, 0.0).0;
                if (49.0..73.5).contains(&along) || (85.0..112.0).contains(&along) {
                    let pane = vec![p.extend(z), q.extend(z), q.extend(height(q) - 0.25), p.extend(height(p) - 0.25)];
                    roof.face(std::slice::from_ref(&pane), GLASS);
                    roof.face(&[pane.into_iter().rev().collect()], GLASS);
                    post.block(p.extend(z), d.normalize_or_zero(), DVec3::new(-0.04, -0.06, 0.0), DVec3::new(0.04, 0.06, height(p) - z - 0.25), BASE);
                }
            }
        }
    }
}

/// 屋根の最も高い所の、地面での位置
pub fn arch() -> DVec2 {
    RIDGE[0] + (RIDGE[1] - RIDGE[0]).normalize() * SWELL[1].0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_park_roof_follows_the_section() {
        let u = (RIDGE[1] - RIDGE[0]).normalize();
        let ring = [(0.0, -12.0), (118.0, -12.0), (118.0, 12.0), (0.0, 12.0)].map(|p| RIDGE[0] + u * p.0 + u.perp() * p.1);
        let (mut roof, mut post) = (Soup::default(), Soup::default());
        canopy(&ring, 1.0, &mut roof, &mut post);
        assert!((roof.seen_from_above() - 118.0 * 24.0).abs() < 1.0, "{}", roof.seen_from_above());
        // 最も高いのは広場のアーチで、その下には柱がない
        let top = roof.pos.iter().copied().max_by(|a, b| a.z.total_cmp(&b.z)).unwrap();
        assert!((13.5..14.6).contains(&top.z) && ((top.truncate() - RIDGE[0]).dot(u) - 21.0).abs() < 2.0, "{top}");
        assert!(!post.idx.is_empty() && post.pos.iter().all(|p| (p.truncate() - RIDGE[0]).dot(u) > 47.0));
    }
}
