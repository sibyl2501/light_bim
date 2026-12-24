//! 凸の多角形の集まりを、面・輪郭・頂点にまとめ、閉じているかを確かめる。
//!
//! 辺を直線ごとに集め、頂点の位置で区切ってから、同じ面の中で向きが逆の辺を打ち消す。
//! 残った辺が面の輪郭になる。閉じた立体なら、どの区間でも、向きが逆の辺と同じ数だけある。

use crate::body::{Body, Facing, Origin, Vert};
use crate::plane::{Plane, line_key};
use crate::triangulate::triangulate;
use crate::{Error, Result, UNIT};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

/// 1枚の平らな面
#[derive(Clone, Debug)]
pub struct Face {
    pub origin: Origin,
    /// 外向きの法線（長さ1）
    pub normal: [f64; 3],
    /// 外周と穴。頂点の番号で、外周は外から見て反時計回り、穴は時計回り。
    pub loops: Vec<Vec<u32>>,
}

/// 閉じていることを確かめた立体の表面
#[derive(Clone, Debug, Default)]
pub struct Shell {
    /// 頂点（m）
    pub verts: Vec<[f64; 3]>,
    pub faces: Vec<Face>,
}

/// 三角形の集まり。頂点は隣の面と共有していて、隙間がない。
#[derive(Clone, Debug, Default)]
pub struct Mesh {
    /// 頂点（m）
    pub pos: Vec<[f64; 3]>,
    pub tris: Vec<[u32; 3]>,
    /// 三角形ごとの、Shell::faces の番号
    pub face: Vec<u32>,
}

/// 直線と、その上の辺
struct Line {
    dir: [i128; 3],
    unit: [f64; 3],
    /// 面の番号と、両端の頂点
    edges: Vec<(u32, u32, u32)>,
}

const NONE: u32 = u32::MAX;

/// 輪郭の辺。始点、終点、直線の番号。
type Half = (u32, u32, u32);

/// 面の上での輪郭の座標
type Ring = Vec<[f64; 2]>;

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

impl Line {
    fn new(a: &Plane, b: &Plane) -> Line {
        let mut dir = a.meet_direction(b);
        if dir.iter().find(|v| **v != 0).is_some_and(|v| *v < 0) {
            dir = dir.map(|v| -v);
        }
        let d = dir.map(|v| v as f64);
        let len = dot(d, d).sqrt();
        Line { dir, unit: d.map(|v| v / len), edges: vec![] }
    }

    /// 直線の上の2点の順序
    fn order(&self, planes: &[Plane], a: &Vert, b: &Vert) -> Ordering {
        let gap = dot(self.unit, std::array::from_fn(|k| a.pos[k] - b.pos[k]));
        // 離れていれば f64 で決まる。近ければ、b を決めている平面のどちら側に a があるかを調べる。
        if gap.abs() > 1e-3 {
            return gap.total_cmp(&0.0);
        }
        let cut = b.planes.iter().map(|p| &planes[*p as usize]).map(|p| (p, p.slope(self.dir))).find(|p| p.1 != 0);
        cut.map_or(Ordering::Equal, |(p, s)| (a.at.side(p) * s).cmp(&0))
    }
}

impl Body {
    /// 面をまとめる。閉じた立体でなければエラーを返す。
    pub fn shell(&self) -> Result<Shell> {
        Ok(self.gather(|o| o)?.0)
    }

    /// 由来 by が同じで、同じ平面にある面をまとめる。2つ目の値は、頂点の、元の番号。
    pub(crate) fn gather(&self, by: impl Fn(Origin) -> Origin) -> Result<(Shell, Vec<u32>)> {
        // 別々に求めた同じ点を、1つの番号にそろえる
        let mut seen: HashMap<[u64; 3], u32> = HashMap::new();
        let mut same: Vec<u32> = Vec::with_capacity(self.verts.len());
        for (i, v) in self.verts.iter().enumerate() {
            let k = *seen.entry(v.at.key()).or_insert(i as u32);
            let first = &self.verts[k as usize];
            if k != i as u32 && v.planes.iter().any(|p| first.at.side(&self.planes[*p as usize]) != 0) {
                return Err(Error::Open);
            }
            same.push(k);
        }

        // 辺を直線ごとに集める
        let mut ids: HashMap<(Facing, Origin), u32> = HashMap::new();
        let mut faces: Vec<(Facing, Origin)> = vec![];
        let mut on: HashMap<[u64; 6], usize> = HashMap::new();
        let mut known: HashMap<(u32, u32), usize> = HashMap::new();
        let mut lines: Vec<Line> = vec![];
        for p in &self.polys {
            let key = (p.on, by(p.origin));
            let f = *ids.entry(key).or_insert_with(|| {
                faces.push(key);
                faces.len() as u32 - 1
            });
            for (i, e) in p.edges.iter().enumerate() {
                let pair = (p.on.plane.min(*e), p.on.plane.max(*e));
                let l = match known.get(&pair) {
                    Some(l) => *l,
                    None => {
                        let (a, b) = (&self.planes[pair.0 as usize], &self.planes[pair.1 as usize]);
                        let l = *on.entry(line_key(a, b).ok_or(Error::Open)?).or_insert_with(|| {
                            lines.push(Line::new(a, b));
                            lines.len() - 1
                        });
                        known.insert(pair, l);
                        l
                    }
                };
                lines[l].edges.push((f, same[p.verts[i] as usize], same[p.verts[(i + 1) % p.verts.len()] as usize]));
            }
        }

        // 直線ごとに、頂点で区切った区間で、同じ面の逆向きの辺を打ち消す
        let mut half: Vec<Vec<Half>> = vec![vec![]; faces.len()];
        let mut rank = vec![0u32; self.verts.len()];
        // 頂点と直線の組のうち、前後の区間で、接する面が変わらないもの。輪郭から省ける。
        let mut plain: HashSet<(u32, u32)> = HashSet::new();
        for (l, line) in lines.iter().enumerate() {
            let mut ends: Vec<u32> = line.edges.iter().flat_map(|e| [e.1, e.2]).collect();
            ends.sort_unstable();
            ends.dedup();
            ends.sort_by(|a, b| line.order(&self.planes, &self.verts[*a as usize], &self.verts[*b as usize]));
            ends.iter().enumerate().for_each(|(i, v)| rank[*v as usize] = i as u32);
            let mut parts: Vec<(u32, u32, i32)> = vec![];
            for (f, a, b) in &line.edges {
                let (a, b) = (rank[*a as usize], rank[*b as usize]);
                parts.extend((a.min(b)..a.max(b)).map(|i| (i, *f, if a < b { 1 } else { -1 })));
            }
            parts.sort_unstable();
            // 1つ前の区間の終点の順位と、そこに接する面と向き
            let mut last: (u32, Vec<(u32, i32)>) = (NONE, vec![]);
            for span in parts.chunk_by(|a, b| a.0 == b.0) {
                let mut list = vec![];
                for s in span.chunk_by(|a, b| a.1 == b.1) {
                    match s.iter().map(|s| s.2).sum::<i32>() {
                        0 => {}
                        d @ (1 | -1) => list.push((s[0].1, d)),
                        _ => return Err(Error::Open),
                    }
                }
                if list.iter().map(|s| s.1).sum::<i32>() != 0 {
                    return Err(Error::Open);
                }
                let (i, l) = (span[0].0, l as u32);
                let (a, b) = (ends[i as usize], ends[i as usize + 1]);
                for (f, d) in &list {
                    half[*f as usize].push(if *d > 0 { (a, b, l) } else { (b, a, l) });
                }
                if last.0 == i && last.1 == list {
                    plain.insert((a, l));
                }
                last = (i + 1, list);
            }
        }
        // 面ごとに辺をつなぐ。1点で触れ合うために頂点で曲がる面があれば、その頂点は省かない。
        let mut rings = Vec::with_capacity(faces.len());
        for ((on, _), half) in faces.iter().zip(half) {
            let normal = self.planes[on.plane as usize].normal().map(|v| if on.flip { -v } else { v });
            let loops = self.chain(half, normal)?;
            for r in &loops {
                for (i, h) in r.iter().enumerate() {
                    let before = r[(i + r.len() - 1) % r.len()].2;
                    if before != h.2 {
                        plain.remove(&(h.0, before));
                        plain.remove(&(h.0, h.2));
                    }
                }
            }
            rings.push((normal, loops));
        }

        // まっすぐ通り過ぎるだけの頂点を除き、外周と穴に分ける
        let mut out = Shell::default();
        let mut source = vec![];
        let mut number = vec![NONE; self.verts.len()];
        for ((_, origin), (normal, loops)) in faces.iter().zip(rings) {
            let loops = loops.into_iter().map(|r| {
                r.into_iter().filter(|h| !plain.contains(&(h.0, h.2))).map(|h| h.0).collect()
            }).collect();
            for r in self.nest(loops, normal)? {
                let loops = r.into_iter().map(|r| r.into_iter().map(|v| {
                    if number[v as usize] == NONE {
                        number[v as usize] = source.len() as u32;
                        source.push(v);
                        out.verts.push(self.verts[v as usize].pos.map(|v| v * UNIT));
                    }
                    number[v as usize]
                }).collect()).collect();
                out.faces.push(Face { origin: *origin, normal, loops });
            }
        }
        Ok((out, source))
    }

    /// 辺を輪郭につなぐ。1点で触れ合う部分は、別の輪郭に分ける。
    fn chain(&self, half: Vec<Half>, normal: [f64; 3]) -> Result<Vec<Vec<Half>>> {
        let mut from: HashMap<u32, Vec<usize>> = HashMap::with_capacity(half.len());
        for (i, h) in half.iter().enumerate() {
            from.entry(h.0).or_default().push(i);
        }
        let (u, v) = frame(normal);
        let angle = |a: u32, b: u32| {
            let d: [f64; 3] = std::array::from_fn(|k| self.verts[b as usize].pos[k] - self.verts[a as usize].pos[k]);
            dot(d, v).atan2(dot(d, u))
        };
        let mut used = vec![false; half.len()];
        let mut out = vec![];
        for start in 0..half.len() {
            if used[start] {
                continue;
            }
            let mut ring = vec![];
            let mut i = start;
            loop {
                used[i] = true;
                let (a, b, _) = half[i];
                ring.push(half[i]);
                // 面の内側は進む向きの左なので、来た向きから時計回りに見て最初の辺へ進む
                let list = from.get(&b).ok_or(Error::Open)?;
                let next = if let [one] = list[..] { Some(one) } else {
                    let back = angle(b, a);
                    let turn = |j: usize| (back - angle(b, half[j].1)).rem_euclid(std::f64::consts::TAU);
                    list.iter().copied().filter(|j| *j == start || !used[*j]).min_by(|x, y| turn(*x).total_cmp(&turn(*y)))
                };
                match next {
                    Some(j) if j == start => break,
                    Some(j) if !used[j] => i = j,
                    _ => return Err(Error::Open),
                }
            }
            out.push(ring);
        }
        Ok(out)
    }

    /// 輪郭を外周と穴に分け、穴を、それを囲む外周に付ける
    fn nest(&self, loops: Vec<Vec<u32>>, normal: [f64; 3]) -> Result<Vec<Vec<Vec<u32>>>> {
        let (u, v) = frame(normal);
        let flat = |r: &[u32]| -> Ring { r.iter().map(|i| self.verts[*i as usize].pos).map(|p| [dot(p, u), dot(p, v)]).collect() };
        // 面積、面の上での座標、輪郭
        let mut outer: Vec<(f64, Ring, Vec<Vec<u32>>)> = vec![];
        let mut holes = vec![];
        for r in loops {
            let p = flat(&r);
            match area(&p) {
                a if a > 0.0 => outer.push((a, p, vec![r])),
                _ => holes.push((p, r)),
            }
        }
        for (p, r) in holes {
            let home = if outer.len() == 1 { outer.first_mut() } else {
                outer.iter_mut().filter(|o| surrounds(&o.1, &p)).min_by(|a, b| a.0.total_cmp(&b.0))
            };
            home.ok_or(Error::Open)?.2.push(r);
        }
        Ok(outer.into_iter().map(|o| o.2).collect())
    }
}

/// 法線 n の面の上の、直交する2つの向き
fn frame(n: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    let cross = |a: [f64; 3], b: [f64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let k = (0..3).min_by(|a, b| n[*a].abs().total_cmp(&n[*b].abs())).unwrap_or(0);
    let mut e = [0.0; 3];
    e[k] = 1.0;
    let u = cross(e, n);
    let len = dot(u, u).sqrt();
    let u = u.map(|v| v / len);
    (u, cross(n, u))
}

fn area(p: &[[f64; 2]]) -> f64 {
    let o = p.first().copied().unwrap_or_default();
    (0..p.len()).map(|i| (p[i], p[(i + 1) % p.len()])).map(|(a, b)| (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])).sum::<f64>() / 2.0
}

/// 輪郭 r が p を囲むか。触れ合う点は判断に使わず、縁から最も離れた点で決める。
fn surrounds(r: &[[f64; 2]], p: &[[f64; 2]]) -> bool {
    let edge = |i: usize| (r[i], r[(i + 1) % r.len()]);
    let gap = |q: [f64; 2]| (0..r.len()).map(|i| {
        let (a, b) = edge(i);
        let (d, e) = ([b[0] - a[0], b[1] - a[1]], [q[0] - a[0], q[1] - a[1]]);
        let t = ((d[0] * e[0] + d[1] * e[1]) / (d[0] * d[0] + d[1] * d[1])).clamp(0.0, 1.0);
        (e[0] - d[0] * t).hypot(e[1] - d[1] * t)
    }).fold(f64::MAX, f64::min);
    let mid = |i: usize| -> [f64; 2] { std::array::from_fn(|k| (p[i][k] + p[(i + 1) % p.len()][k]) / 2.0) };
    let Some(q) = (0..p.len()).flat_map(|i| [p[i], mid(i)]).max_by(|a, b| gap(*a).total_cmp(&gap(*b))) else { return false };
    (0..r.len()).fold(false, |c, i| {
        let (a, b) = edge(i);
        c ^ ((a[1] > q[1]) != (b[1] > q[1]) && q[0] < (b[0] - a[0]) * (q[1] - a[1]) / (b[1] - a[1]) + a[0])
    })
}

impl Shell {
    /// 表示用の三角形に分ける
    pub fn mesh(&self) -> Result<Mesh> {
        let mut m = Mesh { pos: self.verts.clone(), ..Mesh::default() };
        // 面の上での座標。面ごとに書き換えて使う。
        let mut flat = vec![[0.0; 2]; self.verts.len()];
        for (i, f) in self.faces.iter().enumerate() {
            let (u, v) = frame(f.normal);
            for k in f.loops.iter().flatten() {
                let p = self.verts[*k as usize];
                flat[*k as usize] = [dot(p, u), dot(p, v)];
            }
            let at = |i: u32| flat[i as usize];
            let orient = |a: u32, b: u32, c: u32| {
                let (a, b, c) = (at(a), at(b), at(c));
                let (d, e) = ([b[0] - a[0], b[1] - a[1]], [c[0] - a[0], c[1] - a[1]]);
                let t = d[0] * e[1] - d[1] * e[0];
                // 頂点の丸めの誤差（約 1e-13m）より内側のずれは、一直線とみなす
                if t.abs() <= 1e-11 * (d[0].abs() + d[1].abs() + e[0].abs() + e[1].abs()) { 0 } else { t.signum() as i32 }
            };
            let tris = triangulate(&f.loops, at, orient).ok_or(Error::Open)?;
            let sum: f64 = tris.iter().map(|t| area(&t.map(at)).abs()).sum();
            let want: f64 = f.loops.iter().map(|r| area(&r.iter().map(|i| at(*i)).collect::<Vec<_>>())).sum();
            if (sum - want).abs() > want * 1e-9 + 1e-10 {
                return Err(Error::Open);
            }
            m.face.resize(m.face.len() + tris.len(), i as u32);
            m.tris.extend(tris);
        }
        Ok(m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 無作為な立体の試験で、三角形に分けられなかった面
    #[test]
    fn faces_with_two_holes() {
        type Loops = Vec<Vec<[f64; 3]>>;
        let cases: [([f64; 3], Loops); 3] = [
            ([2.0, 4.0, 1.0], vec![
                vec![[0.0, 3.0, 4.0], [4.0, 1.0, 4.0], [4.0, 2.0, 0.0], [0.0, 4.0, 0.0]],
                vec![[0.75, 2.75, 3.5], [3.0 / 11.0, 34.0 / 11.0, 34.0 / 11.0], [1.6, 2.4, 3.2]],
                vec![[13.0 / 6.0, 7.0 / 3.0, 7.0 / 3.0], [24.0 / 13.0, 32.0 / 13.0, 32.0 / 13.0], [16.0 / 7.0, 18.0 / 7.0, 8.0 / 7.0]],
            ]),
            ([0.0, 4.0, -1.0], vec![
                vec![[0.0, 3.0, 0.0], [0.0, 4.0, 4.0], [2.0, 4.0, 4.0], [2.0, 3.5, 2.0], [4.0, 3.5, 2.0], [4.0, 3.0, 0.0]],
                vec![[1.5, 3.5, 2.0], [4.0 / 7.0, 25.0 / 7.0, 16.0 / 7.0], [2.5, 3.25, 1.0]],
                vec![[2.0, 22.0 / 7.0, 4.0 / 7.0], [10.0 / 7.0, 22.0 / 7.0, 4.0 / 7.0], [20.0 / 9.0, 28.0 / 9.0, 4.0 / 9.0]],
            ]),
            ([4.0, 1.0, 1.0], vec![
                vec![[3.0, 0.0, 0.0], [2.0, 4.0, 0.0], [1.0, 4.0, 4.0], [2.0, 0.0, 4.0]],
                vec![[2.0, 2.0, 2.0], [1.75, 3.0, 2.0], [2.0, 3.0, 1.0]],
                vec![[1.6, 3.7, 1.9], [13.0 / 7.0, 25.0 / 7.0, 1.0], [13.0 / 7.0, 22.0 / 7.0, 10.0 / 7.0]],
            ]),
        ];
        for (n, loops) in cases {
            let len = dot(n, n).sqrt();
            let mut s = Shell::default();
            let loops = loops.into_iter().map(|r| r.into_iter().map(|p| {
                s.verts.push(p);
                s.verts.len() as u32 - 1
            }).collect()).collect();
            s.faces.push(Face { origin: Origin { part: 0, face: 0 }, normal: n.map(|v| v / len), loops });
            // 頂点の数 ＋ 2 × 穴の数 − 2
            assert_eq!(s.mesh().unwrap().tris.len(), s.verts.len() + 2);
        }
    }
}
