//! 立体を作る。

use crate::body::{Body, Cut, Facing, Origin};
use crate::plane::{LIMIT, Plane, Point};
use crate::triangulate::{middle, triangulate};
use crate::{Error, Result};

/// 押し出しの端の切り方
#[derive(Clone, Copy, Debug)]
pub enum Cap {
    /// 押し出しの向きに垂直に切る。値は、その向きの座標。
    At(i64),
    /// 3点を通る平面で斜めに切る
    Through([Point; 3]),
}

/// 断面の上の点
type P2 = [i64; 2];

/// a→b→c が左に曲がるなら正、右なら負、一直線なら 0
fn turn(a: P2, b: P2, c: P2) -> i128 {
    let d = |p: P2, k: usize| (p[k] - a[k]) as i128;
    d(b, 0) * d(c, 1) - d(b, 1) * d(c, 0)
}

/// 面積の2倍。反時計回りなら正。
fn area2(r: &[P2]) -> i128 {
    (0..r.len()).map(|i| (r[i], r[(i + 1) % r.len()])).map(|(a, b)| a[0] as i128 * b[1] as i128 - a[1] as i128 * b[0] as i128).sum()
}

/// 重なった点と、一直線に並ぶ点を除く
fn tidy(ring: &[P2]) -> Result<Vec<P2>> {
    let mut r = ring.to_vec();
    if (2..r.len()).all(|i| turn(r[0], r[i - 1], r[i]) == 0) {
        return Err(Error::Flat);
    }
    let mut i = 0;
    let mut same = 0;
    while same < r.len() {
        if r.len() < 3 {
            return Err(Error::Flat);
        }
        let n = r.len();
        i %= n;
        let (a, b, c) = (r[(i + n - 1) % n], r[i], r[(i + 1) % n]);
        if turn(a, b, c) == 0 {
            let back = (0..2).map(|k| (b[k] - a[k]) as i128 * (c[k] - b[k]) as i128).sum::<i128>() < 0;
            if back {
                return Err(Error::Crossing);
            }
            r.remove(i);
            i = (i + n - 1) % n;
            same = 0;
        } else {
            i += 1;
            same += 1;
        }
    }
    Ok(r)
}

/// 線分 ab と cd が、端を含めて触れるか
fn touch(a: P2, b: P2, c: P2, d: P2) -> bool {
    if (0..2).any(|k| a[k].max(b[k]) < c[k].min(d[k]) || c[k].max(d[k]) < a[k].min(b[k])) {
        return false;
    }
    let s = |a, b, c| turn(a, b, c).signum();
    s(a, b, c) * s(a, b, d) <= 0 && s(c, d, a) * s(c, d, b) <= 0
}

fn inside(p: P2, r: &[P2]) -> bool {
    (0..r.len()).fold(false, |c, i| {
        let (a, b) = (r[i], r[(i + 1) % r.len()]);
        let up = a[1] <= p[1];
        c ^ (up != (b[1] <= p[1]) && (turn(a, b, p) > 0) == up)
    })
}

/// 輪郭を整え、外周は反時計回り、穴は時計回りにする
fn check(rings: &[Vec<P2>]) -> Result<Vec<Vec<P2>>> {
    let mut rings: Vec<Vec<P2>> = rings.iter().map(|r| tidy(r)).collect::<Result<_>>()?;
    for (i, r) in rings.iter_mut().enumerate() {
        if (area2(r) > 0) != (i == 0) {
            r.reverse();
        }
    }
    let edges: Vec<(usize, usize, P2, P2)> = rings.iter().enumerate().flat_map(|(k, r)| (0..r.len()).map(move |i| (k, i, r[i], r[(i + 1) % r.len()]))).collect();
    for (x, e) in edges.iter().enumerate() {
        for f in &edges[x + 1..] {
            let n = rings[e.0].len();
            // 隣り合う辺は端を共有する。一直線に戻る場合は tidy で除いてある。
            let next = e.0 == f.0 && (f.1 == e.1 + 1 || e.1 == 0 && f.1 == n - 1);
            if !next && touch(e.2, e.3, f.2, f.3) {
                return Err(Error::Crossing);
            }
        }
    }
    let Some((outer, holes)) = rings.split_first() else { return Err(Error::Flat) };
    let nested = |i: usize| (0..holes.len()).any(|j| i != j && inside(holes[i][0], &holes[j]));
    if (0..holes.len()).any(|i| !inside(holes[i][0], outer) || nested(i)) {
        return Err(Error::Crossing);
    }
    Ok(rings)
}

pub(crate) fn within(p: &Point) -> bool {
    p.iter().all(|v| v.abs() <= LIMIT)
}

impl Body {
    /// すべての頂点が座標の範囲に収まるか
    pub(crate) fn fits(&self) -> Result<()> {
        let out = self.verts.iter().any(|v| v.pos.iter().any(|v| v.abs() > LIMIT as f64));
        if out { Err(Error::TooLarge) } else { Ok(()) }
    }

    /// 座標軸に平行な直方体。面の番号は、下、上、手前、右、奥、左の順。
    pub fn cuboid(part: u32, lo: Point, hi: Point) -> Result<Body> {
        let ring = vec![[lo[0], lo[1]], [hi[0], lo[1]], [hi[0], hi[1]], [lo[0], hi[1]]];
        if (0..3).any(|k| lo[k] >= hi[k]) {
            return Err(Error::Flat);
        }
        Body::prism(part, 2, &[ring], Cap::At(lo[2]), Cap::At(hi[2]))
    }

    /// 断面（外周と穴）を、座標軸 axis の向きに押し出す。
    ///
    /// 断面の座標は、axis が 0 なら (y, z)、1 なら (z, x)、2 なら (x, y)。
    /// 面の番号は、始まりの端が 0、終わりの端が 1、側面は 2 から輪郭の辺の順（向きを整えた後）。
    pub fn prism(part: u32, axis: usize, rings: &[Vec<[i64; 2]>], from: Cap, to: Cap) -> Result<Body> {
        let rings = check(rings)?;
        let lift = |p: P2, w: i64| {
            let mut q = [0; 3];
            (q[axis], q[(axis + 1) % 3], q[(axis + 2) % 3]) = (w, p[0], p[1]);
            q
        };
        if !rings.iter().flatten().all(|p| within(&lift(*p, 0))) {
            return Err(Error::TooLarge);
        }
        let mut b = Body::default();
        let mut cap = |c: Cap, up: bool| -> Result<Facing> {
            let p = match c {
                Cap::At(v) if v.abs() <= LIMIT => Plane::level(axis, v),
                Cap::Through(p) if p.iter().all(within) => Plane::through(p[0], p[1], p[2]).ok_or(Error::Flat)?.0,
                _ => return Err(Error::TooLarge),
            };
            match p.n[axis] {
                0 => Err(Error::Flat),
                n => Ok(Facing { plane: b.plane(p), flip: (n > 0) != up }),
            }
        };
        let (lo, hi) = (cap(from, false)?, cap(to, true)?);
        // 輪郭の辺を通り、押し出しの向きに平行な平面。向きは a→b の右側が外。
        let wall = |b: &mut Body, p: P2, q: P2| -> Result<Facing> {
            let (p, flip) = Plane::through(lift(p, 0), lift(q, 0), lift(q, 1)).ok_or(Error::Flat)?;
            Ok(Facing { plane: b.plane(p), flip })
        };
        let flat: Vec<P2> = rings.iter().flatten().copied().collect();
        let n = flat.len() as u32;
        let mut sides = vec![];
        for r in &rings {
            for i in 0..r.len() {
                sides.push(wall(&mut b, r[i], r[(i + 1) % r.len()])?);
            }
        }
        // 頂点は、始まりの端の n 個、終わりの端の n 個の順
        for c in [lo, hi] {
            let mut base = 0;
            for r in &rings {
                for i in 0..r.len() {
                    let before = sides[base + (i + r.len() - 1) % r.len()];
                    b.meet([c.plane, before.plane, sides[base + i].plane])?;
                }
                base += r.len();
            }
        }
        if (0..n).any(|i| b.side(hi, i) >= 0) {
            return Err(Error::Flat);
        }
        b.fits()?;
        // 側面：輪郭の辺ごとに四角形を1枚作る
        let mut polys = vec![];
        let mut base = 0u32;
        for r in &rings {
            let m = r.len() as u32;
            for i in 0..m {
                let (a, c, z) = (base + i, base + (i + 1) % m, base + (i + m - 1) % m);
                let e = |k: u32| sides[k as usize].plane;
                polys.push(b.poly(sides[a as usize], Origin { part, face: 2 + a }, vec![a, c, c + n, a + n], vec![lo.plane, e(c), hi.plane, e(z)]));
            }
            base += m;
        }
        b.convex = rings.len() == 1 && (0..flat.len()).all(|i| turn(flat[i], flat[(i + 1) % flat.len()], flat[(i + 2) % flat.len()]) > 0);
        // 両端の面：断面が凸ならそのまま使い、そうでなければ三角形に分ける
        let cells: Vec<Vec<u32>> = if b.convex {
            vec![(0..n).collect()]
        } else {
            let mut start = 0;
            let ids: Vec<Vec<u32>> = rings.iter().map(|r| {
                start += r.len() as u32;
                (start - r.len() as u32..start).collect()
            }).collect();
            let at = |i: u32| flat[i as usize].map(|v| v as f64);
            let tris = triangulate(&ids, at, |i, j, k| turn(flat[i as usize], flat[j as usize], flat[k as usize]).signum() as i32, |a, b, x| middle(at(a), at(b), at(x))).ok_or(Error::Crossing)?;
            let sum: i128 = tris.iter().map(|t| turn(flat[t[0] as usize], flat[t[1] as usize], flat[t[2] as usize])).sum();
            if sum != rings.iter().map(|r| area2(r)).sum() {
                return Err(Error::Crossing);
            }
            // 面積0の三角形は、面の判定に使えないので除く
            tris.into_iter().filter(|t| turn(flat[t[0] as usize], flat[t[1] as usize], flat[t[2] as usize]) > 0).map(|t| t.to_vec()).collect()
        };
        for c in cells {
            let edges: Vec<u32> = (0..c.len()).map(|i| Ok(wall(&mut b, flat[c[i] as usize], flat[c[(i + 1) % c.len()] as usize])?.plane)).collect::<Result<_>>()?;
            let top = b.poly(hi, Origin { part, face: 1 }, c.iter().map(|i| i + n).collect(), edges.clone());
            let low = b.poly(Facing { flip: !lo.flip, ..lo }, Origin { part, face: 0 }, c, edges).reversed();
            polys.extend([low, top]);
        }
        b.polys = polys;
        Ok(b)
    }

    /// 平面で囲まれた凸の立体。各平面は3点で与え、外から見て反時計回りに並べる。
    /// 面の番号は、渡した順。
    pub fn convex(part: u32, planes: &[[Point; 3]]) -> Result<Body> {
        let mut b = Body { convex: true, ..Body::default() };
        let mut faces: Vec<Facing> = vec![];
        for t in planes {
            if !t.iter().all(within) {
                return Err(Error::TooLarge);
            }
            let (p, flip) = Plane::through(t[0], t[1], t[2]).ok_or(Error::Flat)?;
            faces.push(Facing { plane: b.plane(p), flip });
        }
        // 各平面を大きな四角形から始め、ほかの平面で順に切り詰める
        let edge = LIMIT + 1;
        let frame: [[u32; 2]; 3] = std::array::from_fn(|k| [-edge, edge].map(|v| b.plane(Plane::level(k, v))));
        for (i, f) in faces.iter().enumerate() {
            if faces[..i].contains(f) {
                continue;
            }
            let n = b.planes[f.plane as usize].n;
            let k = (0..3).max_by_key(|k| n[*k].abs()).unwrap_or(0);
            let (u, v) = (frame[(k + 1) % 3], frame[(k + 2) % 3]);
            let up = (n[k] > 0) != f.flip;
            let mut p = b.quad(Facing { flip: f.flip ^ !up, ..*f }, u, v)?;
            p.origin = Origin { part, face: i as u32 };
            if !up {
                p = p.reversed();
            }
            let mut rest = Some(p);
            for g in faces.iter().filter(|g| g.plane != f.plane) {
                let Some(p) = rest else { break };
                rest = match b.split(&p, *g)? {
                    Cut::Inside => Some(p),
                    Cut::Outside => None,
                    Cut::Both(p, _) => Some(p),
                };
            }
            if faces.contains(&Facing { flip: !f.flip, ..*f }) {
                return Err(Error::Flat);
            }
            b.polys.extend(rest);
        }
        if b.polys.iter().any(|p| p.edges.iter().any(|e| frame.iter().flatten().any(|f| f == e))) {
            return Err(Error::Unbounded);
        }
        if b.polys.len() < 4 {
            return Err(Error::Flat);
        }
        b.compact();
        b.fits()?;
        Ok(b)
    }

    /// 角 o と、そこから出る3つの辺 u, v, w で決まる平行六面体。斜めに置いた梁や開口に使う。
    /// 面の番号は cuboid と同じ（u が右、v が奥、w が上のとき）。
    pub fn brick(part: u32, o: Point, u: Point, v: Point, w: Point) -> Result<Body> {
        let add = |a: Point, b: Point| -> Point { std::array::from_fn(|k| a[k] + b[k]) };
        let (x, y, z) = (add(o, u), add(o, v), add(o, w));
        if ![x, y, z, add(x, v), add(y, w), add(z, u), add(add(x, v), w)].iter().all(within) {
            return Err(Error::TooLarge);
        }
        let mut faces = [[o, y, x], [z, add(z, u), add(z, v)], [o, x, z], [x, add(x, v), add(x, w)], [y, add(y, w), add(y, u)], [o, z, y]];
        let m = |i: usize, j: usize| u[i] as i128 * v[j] as i128 - u[j] as i128 * v[i] as i128;
        if m(1, 2) * w[0] as i128 + m(2, 0) * w[1] as i128 + m(0, 1) * w[2] as i128 <= 0 {
            // 左手系なら、面をすべて裏返す
            faces.iter_mut().for_each(|f| f.swap(1, 2));
        }
        Body::convex(part, &faces)
    }
}
