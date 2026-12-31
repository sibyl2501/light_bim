//! 軒の輪郭（単純な多角形）から、すべての辺が同じ勾配で立ち上がる屋根の面を求める。
//! 輪郭を内側へ一定の速さで縮め、辺が消えるか、凹んだ角が別の辺に当たるたびに
//! 輪郭をつなぎ替える（ストレートスケルトン）。各辺が通った跡がその辺の屋根面になる。
//!
//! 後半の Cover は、屋根の下面の高さ。壁の上端を屋根に合わせるときに使う。長さは mm。

use crate::doc::{Body, Data, Element, Role};
use crate::path::Path;
use crate::region::inside;
use crate::region::Ring;
use glam::{DVec2, DVec3};
use std::collections::{BTreeMap, BTreeSet};

/// 一致とみなす距離（mm）
const EPS: f64 = 0.05;

/// 屋根面1枚。edge は軒になる辺の番号（輪郭の edge 番目の点から始まる辺）。
#[derive(Clone, Debug)]
pub struct Face {
    pub edge: usize,
    /// 反時計回りの輪郭
    pub outline: Vec<DVec2>,
}

/// 縮めていく輪郭の頂点
#[derive(Clone, Copy)]
struct Vertex {
    p: DVec2,
    /// この点から始まる辺が属する、元の輪郭の辺
    edge: usize,
}

/// 元の輪郭の辺
struct Edge {
    dir: DVec2,
    /// 内向きの法線
    normal: DVec2,
}

/// 多角形の面積。反時計回りなら正、時計回りなら負。
pub fn area(ring: &[DVec2]) -> f64 {
    (0..ring.len()).map(|i| ring[i].perp_dot(ring[(i + 1) % ring.len()])).sum::<f64>() / 2.0
}

/// 重なった点と、一直線上にある点を除く
pub fn simplify(ring: &[DVec2]) -> Vec<DVec2> {
    let mut r = ring.to_vec();
    r.dedup_by(|a, b| a.distance(*b) < 1.0);
    while r.len() > 1 && r[0].distance(r[r.len() - 1]) < 1.0 {
        r.pop();
    }
    let mut i = 0;
    while r.len() > 3 && i < r.len() {
        let n = r.len();
        let (a, b, c) = (r[(i + n - 1) % n], r[i], r[(i + 1) % n]);
        if (b - a).normalize_or_zero().perp_dot((c - b).normalize_or_zero()).abs() < 1e-6 && (b - a).dot(c - b) > 0.0 {
            r.remove(i);
        } else {
            i += 1;
        }
    }
    r
}

/// 自分自身と交わらない多角形か
pub fn is_simple(r: &[DVec2]) -> bool {
    let n = r.len();
    n >= 3 && area(r).abs() > 1.0 && (0..n).all(|i| {
        (i + 1..n).all(|j| {
            let adjacent = j == i + 1 || (i == 0 && j == n - 1);
            let (a, b, c, d) = (r[i], r[(i + 1) % n], r[j], r[(j + 1) % n]);
            let side = |p: DVec2, q: DVec2, x: DVec2| (q - p).perp_dot(x - p);
            adjacent || !(side(a, b, c) * side(a, b, d) <= 0.0 && side(c, d, a) * side(c, d, b) <= 0.0)
        })
    })
}

/// 輪郭を外側へ d だけ広げる（反時計回りの多角形）
pub fn expand(ring: &[DVec2], d: f64) -> Vec<DVec2> {
    let n = ring.len();
    (0..n)
        .map(|i| {
            let e = |k: usize| (ring[(k + 1) % n] - ring[k]).normalize_or_zero();
            let (a, b) = (e((i + n - 1) % n), e(i));
            ring[i] + velocity(a, b) * -d
        })
        .collect()
}

/// 2つの辺が内側へ速さ1で動くときの、角の速度
fn velocity(a: DVec2, b: DVec2) -> DVec2 {
    let (m, n) = (a.perp(), b.perp());
    let det = m.perp_dot(n);
    if det.abs() < 1e-9 {
        return n;
    }
    // v・m = 1, v・n = 1 を解く
    DVec2::new(n.y - m.y, m.x - n.x) / det
}

/// 屋根面を求める。輪郭は反時計回りの単純な多角形であること。
pub fn faces(outline: &[DVec2]) -> Vec<Face> {
    let n = outline.len();
    let edges: Vec<Edge> = (0..n)
        .map(|i| {
            let dir = (outline[(i + 1) % n] - outline[i]).normalize_or_zero();
            Edge { dir, normal: dir.perp() }
        })
        .collect();
    let mut pieces: Vec<Vec<[DVec2; 4]>> = (0..n).map(|_| vec![]).collect();
    let mut loops = vec![outline.iter().enumerate().map(|(edge, p)| Vertex { p: *p, edge }).collect::<Vec<_>>()];
    // 1回の処理で必ず辺が消えるか輪郭が分かれるので、回数には上限がある
    for _ in 0..n * n * 4 + 16 {
        let Some(ring) = loops.pop() else { break };
        shrink(ring, &edges, &mut pieces, &mut loops);
    }
    pieces.into_iter().enumerate().flat_map(|(edge, p)| join(&p).into_iter().map(move |outline| Face { edge, outline })).collect()
}

/// 輪郭を内側へ縮め、辺が消えるか、凹んだ角が別の辺に当たるところまで進める。
/// そこで輪郭をつなぎ替え、残った輪郭について同じことを繰り返す。pieces は、各辺が通った跡。
fn shrink(ring: Vec<Vertex>, edges: &[Edge], pieces: &mut [Vec<[DVec2; 4]>], loops: &mut Vec<Vec<Vertex>>) {
    let n = ring.len();
    let points: Vec<DVec2> = ring.iter().map(|v| v.p).collect();
    if n < 3 || area(&points) < 1.0 {
        return;
    }
    // 角の速度。両側の辺がどちらも内側へ速さ1で動くように決まる。
    let speed: Vec<DVec2> =
        (0..n).map(|i| velocity(edges[ring[(i + n - 1) % n].edge].dir, edges[ring[i].edge].dir)).collect();
    // 次に起きること：(時刻, 分割なら (凹んだ角, 当たる辺))
    let mut next: (f64, Option<(usize, usize)>) = (f64::MAX, None);
    // 1. 辺が消える時刻：今の長さを、両端の角が近づく速さで割る
    for i in 0..n {
        let j = (i + 1) % n;
        let d = edges[ring[i].edge].dir;
        let rate = (speed[i] - speed[j]).dot(d);
        if rate > 1e-12 {
            let t = (ring[j].p - ring[i].p).dot(d).max(0.0) / rate;
            if t < next.0 {
                next = (t, None);
            }
        }
    }
    // 2. 凹んだ角が別の辺に当たる時刻：辺までの距離を、近づく速さで割る
    for i in 0..n {
        let (before, after) = (edges[ring[(i + n - 1) % n].edge].dir, edges[ring[i].edge].dir);
        if before.perp_dot(after) > -1e-9 {
            continue; // 凸の角は辺に当たらない
        }
        for j in 0..n {
            let k = (j + 1) % n;
            if j == i || k == i {
                continue;
            }
            let e = &edges[ring[j].edge];
            let closing = 1.0 - speed[i].dot(e.normal);
            let gap = (ring[i].p - ring[j].p).dot(e.normal);
            if closing < 1e-9 || gap < -EPS {
                continue;
            }
            let t = gap.max(0.0) / closing;
            if t >= next.0 - 1e-9 {
                continue;
            }
            // その時刻に、当たる位置が辺の両端の間にあるときだけ採用する
            let hit = ring[i].p + speed[i] * t;
            let (p, q) = (ring[j].p + speed[j] * t, ring[k].p + speed[k] * t);
            if (hit - p).dot(e.dir) > -EPS && (q - hit).dot(e.dir) > -EPS {
                next = (t, Some((i, j)));
            }
        }
    }
    let (t, split) = next;
    if t == f64::MAX {
        return;
    }
    // 3. 次に何かが起きる時刻まで進め、各辺が通った四角形を、その辺の屋根面に加える
    let moved: Vec<Vertex> = (0..n).map(|i| Vertex { p: ring[i].p + speed[i] * t, edge: ring[i].edge }).collect();
    for i in 0..n {
        let j = (i + 1) % n;
        pieces[ring[i].edge].push([ring[i].p, ring[j].p, moved[j].p, moved[i].p]);
    }
    // 4. 凹んだ角が辺に当たったのなら、その点で輪郭を2つに分ける
    let around = |from: usize, to: usize| -> Vec<Vertex> {
        let count = (to + n - from) % n + 1;
        (0..count).map(|k| moved[(from + k) % n]).collect()
    };
    let parts = match split {
        None => vec![moved.clone()],
        Some((i, j)) => {
            let mut rest = vec![Vertex { p: moved[i].p, edge: moved[j].edge }];
            rest.extend(around((j + 1) % n, (i + n - 1) % n));
            vec![around(i, j), rest]
        }
    };
    for mut part in parts {
        // 長さが0になった辺を取り除く
        let mut i = 0;
        while part.len() > 2 && i < part.len() {
            let j = (i + 1) % part.len();
            if part[i].p.distance(part[j].p) < EPS {
                part.remove(i);
                i = 0;
            } else {
                i += 1;
            }
        }
        loops.push(part);
    }
}

/// 同じ面に属する小片をつなぎ、共有する辺を消して輪郭にする
fn join(pieces: &[[DVec2; 4]]) -> Vec<Vec<DVec2>> {
    type Key = (i64, i64);
    let mut points: BTreeMap<Key, DVec2> = BTreeMap::new();
    // 近い点を1つにまとめる
    let mut key = |p: DVec2| -> Key {
        let k = ((p.x * 10.0).round() as i64, (p.y * 10.0).round() as i64);
        for dx in -2..=2 {
            for dy in -2..=2 {
                if points.contains_key(&(k.0 + dx, k.1 + dy)) {
                    return (k.0 + dx, k.1 + dy);
                }
            }
        }
        points.insert(k, p);
        k
    };
    let mut sides: Vec<(Key, Key)> = vec![];
    for q in pieces {
        let k = q.map(&mut key);
        for i in 0..4 {
            if k[i] != k[(i + 1) % 4] {
                sides.push((k[i], k[(i + 1) % 4]));
            }
        }
    }
    // 辺の途中に別の点があれば、そこで分ける
    let mut open: BTreeSet<(Key, Key)> = BTreeSet::new();
    for (a, b) in sides {
        let (p, q) = (points[&a], points[&b]);
        let (d, len) = ((q - p).normalize_or_zero(), p.distance(q));
        let mut on: Vec<(f64, Key)> = points
            .iter()
            .filter(|(k, _)| **k != a && **k != b)
            .map(|(k, x)| ((*x - p).dot(d), (*x - p).perp_dot(d).abs(), *k))
            .filter(|(t, off, _)| *off < 0.3 && *t > 0.0 && *t < len)
            .map(|(t, _, k)| (t, k))
            .collect();
        on.sort_by(|a, b| a.0.total_cmp(&b.0));
        let chain: Vec<Key> = std::iter::once(a).chain(on.into_iter().map(|o| o.1)).chain([b]).collect();
        for w in chain.windows(2) {
            // 向きが逆の同じ辺があれば、内側の辺なので両方消える
            if !open.remove(&(w[1], w[0])) {
                open.insert((w[0], w[1]));
            }
        }
    }
    let mut out = vec![];
    while let Some(first) = open.pop_first() {
        let mut ring = vec![first.0];
        let mut at = first.1;
        while at != first.0 {
            ring.push(at);
            let Some(next) = open.range((at, (i64::MIN, i64::MIN))..=(at, (i64::MAX, i64::MAX))).next().copied() else { break };
            open.remove(&next);
            at = next.1;
        }
        let ring = simplify(&ring.iter().map(|k| points[k]).collect::<Vec<_>>());
        if ring.len() >= 3 && area(&ring) > 100.0 {
            out.push(ring);
        }
    }
    out
}

/// 直線 p + d t のうち、多角形の内側に入る区間（t の値）
pub fn clip_line(ring: &[DVec2], p: DVec2, d: DVec2) -> Vec<(f64, f64)> {
    let mut ts: Vec<f64> = vec![];
    for i in 0..ring.len() {
        let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
        let (sa, sb) = (d.perp_dot(a - p), d.perp_dot(b - p));
        if (sa > 0.0) != (sb > 0.0) {
            let q = a + (b - a) * (sa / (sa - sb));
            ts.push((q - p).dot(d) / d.length_squared());
        }
    }
    ts.sort_by(f64::total_cmp);
    ts.chunks_exact(2).map(|c| (c[0], c[1])).filter(|c| c.1 - c.0 > 1e-9).collect()
}

// ---- 屋根の下面の高さ ----

/// 屋根1枚の下面
pub enum Cover {
    Plane { at: DVec3, slope: DVec2, outline: Ring, holes: Vec<Ring> },
    Vault { a: DVec3, b: DVec3, width: f64, profile: Path },
}

impl Cover {
    /// 屋根の部材から、下面の高さを求めるための形を作る。屋根でなければ None。
    pub fn new(e: &Element, data: &Data) -> Option<Cover> {
        let t = data.types.get(&e.ty).filter(|t| t.role == Role::Roof)?;
        let thick = t.section.size().0;
        match &e.body {
            Body::Slab { at, outline, holes, slope } => {
                let slope = DVec2::from(*slope);
                let v = thick * (1.0 + slope.length_squared()).sqrt();
                Some(Cover::Plane { at: data.at(at) - DVec3::Z * v, slope, outline: outline.clone(), holes: holes.clone() })
            }
            Body::Shell { a, b, width, arch } => {
                let (a, b) = (data.at(a), data.at(b));
                let len = a.truncate().distance(b.truncate());
                (len > 1.0).then(|| Cover::Vault { a, b, width: *width, profile: Path::new(DVec2::ZERO, DVec2::new(len, 0.0), -arch) })
            }
            _ => None,
        }
    }

    /// 平面で見た輪郭
    fn outline(&self) -> Ring {
        match self {
            Cover::Plane { outline, .. } => outline.clone(),
            Cover::Vault { a, b, width, .. } => {
                let (a, b) = (a.truncate(), b.truncate());
                let n = (b - a).normalize_or_zero().perp() * (width / 2.0);
                [a - n, b - n, b + n, a + n].map(Into::into).to_vec()
            }
        }
    }

    pub fn bounds(&self) -> (DVec2, DVec2) {
        self.outline().iter().fold((DVec2::MAX, DVec2::MIN), |(l, h), p| (l.min((*p).into()), h.max((*p).into())))
    }

    pub fn over(&self, p: DVec2) -> bool {
        let holes = match self {
            Cover::Plane { holes, .. } => &holes[..],
            _ => &[],
        };
        inside(p, &self.outline()) && !holes.iter().any(|h| inside(p, h))
    }

    /// 点 p での下面の高さ。範囲の外では、面を延ばした高さ。
    pub fn z(&self, p: DVec2) -> f64 {
        match self {
            Cover::Plane { at, slope, .. } => at.z + slope.dot(p - at.truncate()),
            Cover::Vault { a, b, profile, .. } => {
                let len = profile.chord();
                let x = (p - a.truncate()).dot((b - a).truncate() / len).clamp(0.0, len);
                let rise = profile.center().map_or(0.0, |c| {
                    let r = c.length();
                    let h = (r * r - (x - c.x).powi(2)).max(0.0).sqrt();
                    // 頂点が上にあれば、円弧の上側を使う
                    if profile.point(profile.len() / 2.0).y > c.y { c.y + h } else { c.y - h }
                });
                a.z + (b.z - a.z) * x / len + rise
            }
        }
    }

    /// 点 p を通る向き d の直線の上で、高さの変わり方が折れる位置
    pub fn breaks(&self, p: DVec2, d: DVec2, out: &mut Vec<f64>) {
        let mut cross = |r: &Ring| {
            for i in 0..r.len() {
                let (a, b) = (DVec2::from(r[i]), DVec2::from(r[(i + 1) % r.len()]));
                let (sa, sb) = (d.perp_dot(a - p), d.perp_dot(b - p));
                if (sa > 0.0) != (sb > 0.0) {
                    out.push((a.lerp(b, sa / (sa - sb)) - p).dot(d));
                }
            }
        };
        cross(&self.outline());
        match self {
            Cover::Plane { holes, .. } => holes.iter().for_each(cross),
            Cover::Vault { a, b, profile, .. } => {
                let u = (b - a).truncate().normalize_or_zero();
                let k = d.dot(u);
                if k.abs() > 1e-6 {
                    let n = profile.segments();
                    let from = (p - a.truncate()).dot(u);
                    out.extend((1..n).map(|i| (profile.point(profile.len() * i as f64 / n as f64).x - from) / k));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ring(v: &[[f64; 2]]) -> Vec<DVec2> {
        v.iter().map(|p| DVec2::from(*p) * 1000.0).collect()
    }

    /// 面の合計が輪郭を隙間なく覆い、隣の面と同じ高さでつながることを確かめる
    fn check(name: &str, r: &[DVec2]) -> Vec<Face> {
        let f = faces(r);
        let sum: f64 = f.iter().map(|f| area(&f.outline)).sum();
        assert!((sum / area(r) - 1.0).abs() < 1e-4, "{name}: 面積の合計 {sum} と輪郭 {} が違う", area(r));
        let height = |f: &Face, p: DVec2| {
            let (a, b) = (r[f.edge], r[(f.edge + 1) % r.len()]);
            (b - a).normalize().perp_dot(p - a)
        };
        for (i, a) in f.iter().enumerate() {
            for p in &a.outline {
                let h = height(a, *p);
                assert!(h > -0.5, "{name}: 軒より低い点がある");
                for b in f.iter().skip(i + 1) {
                    if b.outline.iter().any(|q| q.distance(*p) < 0.5) {
                        assert!((h - height(b, *p)).abs() < 2.0, "{name}: 面 {} と {} の高さが合わない", a.edge, b.edge);
                    }
                }
            }
        }
        f
    }

    #[test]
    fn hip_roof_of_rectangle() {
        let f = check("長方形", &ring(&[[0.0, 0.0], [10.0, 0.0], [10.0, 6.0], [0.0, 6.0]]));
        assert_eq!(f.len(), 4);
        let sizes: Vec<_> = f.iter().map(|f| f.outline.len()).collect();
        assert_eq!(sizes, [4, 3, 4, 3], "長い辺は台形、短い辺は三角形");
        assert!(f[0].outline.iter().any(|p| p.distance(DVec2::new(3000.0, 3000.0)) < 0.5));
    }

    #[test]
    fn concave_and_symmetric_outlines() {
        let shapes: [(&str, Vec<DVec2>, usize); 7] = [
            ("正方形", ring(&[[0.0, 0.0], [8.0, 0.0], [8.0, 8.0], [0.0, 8.0]]), 4),
            ("L字", ring(&[[0.0, 0.0], [12.0, 0.0], [12.0, 5.0], [6.0, 5.0], [6.0, 11.0], [0.0, 11.0]]), 6),
            ("幅の等しいL字", ring(&[[0.0, 0.0], [12.0, 0.0], [12.0, 5.0], [5.0, 5.0], [5.0, 12.0], [0.0, 12.0]]), 6),
            ("T字", ring(&[[0.0, 0.0], [15.0, 0.0], [15.0, 5.0], [10.0, 5.0], [10.0, 12.0], [5.0, 12.0], [5.0, 5.0], [0.0, 5.0]]), 8),
            ("コの字", ring(&[[0.0, 0.0], [14.0, 0.0], [14.0, 10.0], [9.0, 10.0], [9.0, 5.0], [5.0, 5.0], [5.0, 10.0], [0.0, 10.0]]), 8),
            ("十字", ring(&[[4.0, 0.0], [8.0, 0.0], [8.0, 4.0], [12.0, 4.0], [12.0, 8.0], [8.0, 8.0], [8.0, 12.0], [4.0, 12.0], [4.0, 8.0], [0.0, 8.0], [0.0, 4.0], [4.0, 4.0]]), 12),
            ("斜めの辺", ring(&[[0.0, 0.0], [9.0, 1.0], [12.0, 7.0], [6.0, 6.0], [4.0, 11.0], [-1.0, 8.0]]), 6),
        ];
        for (name, r, n) in shapes {
            assert_eq!(check(name, &r).len(), n, "{name} の面の数");
        }
    }

    #[test]
    fn random_outlines_are_fully_covered() {
        let mut x = 88172645463325252u64;
        let mut rand = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x % 10_000) as f64 / 10_000.0
        };
        for k in 0..400 {
            let n = 3 + k % 10;
            let r: Vec<_> = (0..n)
                .map(|i| DVec2::from_angle((i as f64 + rand() * 0.7) / n as f64 * std::f64::consts::TAU) * (3000.0 + rand() * 9000.0))
                .collect();
            if is_simple(&r) && area(&r) > 0.0 {
                check(&format!("乱数 {k}: {r:?}"), &r);
            }
        }
    }

    #[test]
    fn expand_and_clip() {
        let r = ring(&[[0.0, 0.0], [10.0, 0.0], [10.0, 6.0], [0.0, 6.0]]);
        let e = expand(&r, 600.0);
        assert!(e[0].distance(DVec2::new(-600.0, -600.0)) < 1e-6 && e[2].distance(DVec2::new(10600.0, 6600.0)) < 1e-6);
        assert_eq!(clip_line(&r, DVec2::new(3000.0, -1000.0), DVec2::Y), [(1000.0, 7000.0)]);
        assert!(!is_simple(&ring(&[[0.0, 0.0], [5.0, 5.0], [5.0, 0.0], [0.0, 5.0]])));
    }
}
