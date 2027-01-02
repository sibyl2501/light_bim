//! 凸の多角形の集まりを、面・輪郭・頂点にまとめ、閉じているかを確かめる。
//!
//! 辺を直線ごとに集め、頂点の位置で区切ってから、同じ面の中で向きが逆の辺を打ち消す。
//! 残った辺が面の輪郭になる。閉じた立体なら、どの区間でも、向きが逆の辺と同じ数だけある。

use crate::body::{Body, Facing, Origin, Vert};
use crate::int::I256;
use crate::plane::{Meet, Plane, Point, line_key};
use crate::triangulate::{middle, triangulate};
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
    /// 頂点の誤差のない座標。ごく近い頂点があっても、三角形に正しく分けるために使う。
    pub(crate) exact: Vec<Exact>,
}

/// 頂点の誤差のない座標
#[derive(Clone, Debug)]
pub(crate) struct Exact {
    at: Meet,
    /// ちょうど整数の座標にあるとき
    whole: Option<Point>,
    planes: [u32; 3],
}

impl Exact {
    fn new(v: &Vert) -> Exact {
        Exact { at: v.at, whole: v.at.whole(), planes: v.planes }
    }

    /// Meet::turn と同じ。桁数の多い計算は、ほかで決まらないときだけ使う。
    fn turn(a: &Exact, b: &Exact, c: &Exact, k: usize) -> i32 {
        if let (Some(a), Some(b), Some(c)) = (a.whole, b.whole, c.whole) {
            let [u, v] = [(k + 1) % 3, (k + 2) % 3].map(|k| [(b[k] - a[k]) as i128, (c[k] - a[k]) as i128]);
            return (u[0] * v[1] - u[1] * v[0]).signum() as i32;
        }
        // 3点とも同じ2枚の平面に載っていれば、一直線に並ぶ
        if a.planes.iter().filter(|p| b.planes.contains(p) && c.planes.contains(p)).count() >= 2 {
            return 0;
        }
        Meet::turn(&a.at, &b.at, &c.at, k)
    }

    fn compare(&self, o: &Exact, k: usize) -> Ordering {
        match (self.whole, o.whole) {
            (Some(a), Some(b)) => a[k].cmp(&b[k]),
            _ => self.at.compare(&o.at, k),
        }
    }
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

/// 面をまとめた結果と、元のデータとの対応
pub(crate) struct Gathered {
    pub shell: Shell,
    /// shell.verts の、元の頂点の番号
    pub source: Vec<u32>,
    /// shell.faces の、平面と向き
    pub on: Vec<Facing>,
    /// 3枚以上の面が集まる辺がある（別の部分が辺で触れている）
    pub crowded: bool,
}

/// 直線と、その上の辺
pub(crate) struct Line {
    pub dir: [i128; 3],
    /// 直線を通る平面2枚の番号。足し引きの途中でだけ使う。
    planes: [u32; 2],
    unit: [f64; 3],
    /// 面の番号と、両端の頂点
    edges: Vec<(u32, u32, u32)>,
}

/// 平面の番号が決まっていない
const NONE: u32 = u32::MAX;

/// 輪郭の辺。始点、終点、直線の番号、直線の向きに進むか。
type Half = (u32, u32, u32, bool);

/// 外周と、その中の穴
type Rings = Vec<Vec<Half>>;

/// まとめた面の、平面と向き、由来
type Source = (Facing, Origin);

/// 逆向きの辺を打ち消した結果
struct Cancelled {
    /// 面ごとの、残った辺
    half: Vec<Vec<Half>>,
    /// 頂点と直線の組のうち、前後の区間で接する面が変わらないもの。まっすぐ通り過ぎるだけなので、輪郭から省ける。
    plain: HashSet<(u32, u32)>,
    /// 3枚以上の面が集まる辺がある
    crowded: bool,
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

impl Line {
    /// 2枚の平面が交わる直線。どちらの平面を先に渡しても同じ向きになるように、0 でない最初の成分を正にそろえる。
    pub fn new(a: &Plane, b: &Plane) -> Line {
        let mut dir = a.meet_direction(b);
        if dir.iter().find(|v| **v != 0).is_some_and(|v| *v < 0) {
            dir = dir.map(|v| -v);
        }
        let d = dir.map(|v| v as f64);
        let len = dot(d, d).sqrt();
        Line { dir, planes: [NONE; 2], unit: d.map(|v| v / len), edges: vec![] }
    }

    /// 直線の上の2点の順序
    pub fn order(&self, planes: &[Plane], a: &Vert, b: &Vert) -> Ordering {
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
        Ok(self.gather(|o| o)?.shell)
    }

    /// 由来 by が同じで、同じ平面にある面をまとめる
    pub(crate) fn gather(&self, by: impl Fn(Origin) -> Origin) -> Result<Gathered> {
        let same = self.same()?;

        let (faces, lines) = self.by_line(&same, by)?;

        let Cancelled { half, mut plain, crowded } = self.cancel(&lines, faces.len())?;
        // 面ごとに辺をつなぐ。1点で触れ合うために頂点で曲がる面があれば、その頂点は省かない。
        let mut rings = Vec::with_capacity(faces.len());
        for ((on, _), half) in faces.iter().zip(half) {
            let normal = self.planes[on.plane as usize].normal().map(|v| if on.flip { -v } else { v });
            let loops = self.chain(half, &Around::new(self, *on, &lines))?;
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
        let (mut source, mut facing) = (vec![], vec![]);
        let mut number = vec![NONE; self.verts.len()];
        for ((on, origin), (normal, loops)) in faces.iter().zip(rings) {
            for r in self.nest(loops, normal, &Around::new(self, *on, &lines))? {
                let loops = r.into_iter().map(|r| r.into_iter().filter(|h| !plain.contains(&(h.0, h.2))).map(|(v, ..)| {
                    if number[v as usize] == NONE {
                        number[v as usize] = source.len() as u32;
                        source.push(v);
                        out.verts.push(self.verts[v as usize].pos.map(|v| v * UNIT));
                        out.exact.push(Exact::new(&self.verts[v as usize]));
                    }
                    number[v as usize]
                }).collect()).collect();
                out.faces.push(Face { origin: *origin, normal, loops });
                facing.push(*on);
            }
        }
        Ok(Gathered { shell: out, source, on: facing, crowded })
    }

    /// 別々に求めた同じ点を、1つの番号にそろえる。戻り値は、頂点ごとの、代表の頂点の番号。
    /// 同じ点かは `Point::key` の値で比べる。違う点が同じ値になることもわずかにあるので、平面の上にあるかを調べ、なければエラーにする。
    fn same(&self) -> Result<Vec<u32>> {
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
        Ok(same)
    }

    /// 辺を直線ごとに集める。直線は、交わる2枚の平面の番号で区別する。戻り値は、まとめた後の面と、直線の一覧。
    fn by_line(&self, same: &[u32], by: impl Fn(Origin) -> Origin) -> Result<(Vec<Source>, Vec<Line>)> {
        let mut ids: HashMap<(Facing, Origin), u32> = HashMap::new();
        let mut faces: Vec<Source> = vec![];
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
                            lines.push(Line { planes: [pair.0, pair.1], ..Line::new(a, b) });
                            lines.len() - 1
                        });
                        known.insert(pair, l);
                        l
                    }
                };
                lines[l].edges.push((f, same[p.verts[i] as usize], same[p.verts[(i + 1) % p.verts.len()] as usize]));
            }
        }
        Ok((faces, lines))
    }

    /// 直線ごとに、頂点で区切った区間で、同じ面の逆向きの辺を打ち消す。残った辺が、まとめた面の輪郭になる。
    /// count は面の数。辺の向きの合計が 0 にならない区間があれば、閉じた立体ではないのでエラーにする。
    fn cancel(&self, lines: &[Line], count: usize) -> Result<Cancelled> {
        let mut half: Vec<Vec<Half>> = vec![vec![]; count];
        let mut rank = vec![0u32; self.verts.len()];
        let mut plain: HashSet<(u32, u32)> = HashSet::new();
        let mut crowded = false;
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
                crowded |= list.len() > 2;
                let (i, l) = (span[0].0, l as u32);
                let (a, b) = (ends[i as usize], ends[i as usize + 1]);
                for (f, d) in &list {
                    half[*f as usize].push(if *d > 0 { (a, b, l, true) } else { (b, a, l, false) });
                }
                if last.0 == i && last.1 == list {
                    plain.insert((a, l));
                }
                last = (i + 1, list);
            }
        }
        Ok(Cancelled { half, plain, crowded })
    }

    /// 辺を輪郭につなぐ。1点で触れ合う部分は、別の輪郭に分ける。
    fn chain(&self, half: Vec<Half>, around: &Around) -> Result<Vec<Vec<Half>>> {
        let mut from: HashMap<u32, Vec<usize>> = HashMap::with_capacity(half.len());
        for (i, h) in half.iter().enumerate() {
            from.entry(h.0).or_default().push(i);
        }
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
                let b = half[i].1;
                ring.push(half[i]);
                // 面の内側は進む向きの左なので、来た向きから時計回りに見て最初の辺へ進む
                let list = from.get(&b).ok_or(Error::Open)?;
                let next = if let [one] = list[..] { Some(one) } else {
                    let back = around.dir(&half[i]).map(|v| -v);
                    // 時計回りに測った角度が最も小さいものは、反時計回りでは最も大きい
                    list.iter().copied().filter(|j| *j == start || !used[*j]).max_by(|x, y| around.angle(back, around.dir(&half[*x]), around.dir(&half[*y])))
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

    /// 輪郭を外周と穴に分け、穴をそれを囲む外周に付ける
    fn nest(&self, loops: Vec<Vec<Half>>, normal: [f64; 3], around: &Around) -> Result<Vec<Rings>> {
        let (mut outer, holes): (Vec<Rings>, Vec<Rings>) = loops.into_iter().map(|r| vec![r]).partition(|r| around.ccw(&r[0]));
        let (u, v) = frame(normal);
        let size: Vec<f64> = outer.iter().map(|r| area(&r[0].iter().map(|h| self.verts[h.0 as usize].pos).map(|p| [dot(p, u), dot(p, v)]).collect::<Vec<_>>())).collect();
        for r in holes.into_iter().flatten() {
            let mut home = (outer.len() == 1).then_some(0);
            if home.is_none() {
                for i in 0..outer.len() {
                    if home.is_none_or(|h: usize| size[i] < size[h]) && around.surrounds(&outer[i][0], &r[0])? {
                        home = Some(i);
                    }
                }
            }
            outer[home.ok_or(Error::Open)?].push(r);
        }
        Ok(outer)
    }
}

/// 1枚の面の上での向きと位置の判定。すべて整数で決めるので、ごく短い辺でも誤らない。
struct Around<'a> {
    body: &'a Body,
    lines: &'a [Line],
    on: u32,
    /// 法線の最も長い成分の軸と、外向きの法線でのその符号
    axis: usize,
    sign: i32,
}

/// 直線の向き
type Dir = [i128; 3];

impl Around<'_> {
    fn new<'a>(body: &'a Body, on: Facing, lines: &'a [Line]) -> Around<'a> {
        let n = body.planes[on.plane as usize].n;
        let axis = (0..3).max_by_key(|k| n[*k].abs()).unwrap_or(0);
        Around { body, lines, on: on.plane, axis, sign: if (n[axis] > 0) != on.flip { 1 } else { -1 } }
    }

    fn dir(&self, h: &Half) -> Dir {
        let d = self.lines[h.2 as usize].dir;
        if h.3 { d } else { d.map(|v| -v) }
    }

    /// 外から見て、向き a から b へ左に曲がるなら 1、右なら −1、平行なら 0
    fn turn(&self, a: Dir, b: Dir) -> i32 {
        let (u, v) = ((self.axis + 1) % 3, (self.axis + 2) % 3);
        (I256::from(a[u]) * I256::from(b[v]) + -(I256::from(a[v]) * I256::from(b[u]))).sign() * self.sign
    }

    /// 向き base から反時計回りに測った、a と b の角度（0以上、1周未満）の大小
    fn angle(&self, base: Dir, a: Dir, b: Dir) -> Ordering {
        let part = |d: Dir| match self.turn(base, d) {
            1 => 1,
            -1 => 3,
            _ => if (0..3).any(|k| base[k].signum() * d[k].signum() < 0) { 2 } else { 0 },
        };
        part(a).cmp(&part(b)).then_with(|| 0.cmp(&self.turn(a, b)))
    }

    /// 輪郭が反時計回りか。辺の向きが、全体で左に1周するか、右に1周するかで決める。
    fn ccw(&self, r: &[Half]) -> bool {
        let base = self.dir(&r[0]);
        (0..r.len()).map(|i| {
            let (a, b) = (self.dir(&r[i]), self.dir(&r[(i + 1) % r.len()]));
            // 1周の始まりの向きを、左回りに越えたら 1、右回りに越えたら −1
            match (self.turn(a, b), self.angle(base, a, b)) {
                (1, Ordering::Greater) => 1,
                (-1, Ordering::Less) => -1,
                _ => 0,
            }
        }).sum::<i32>() > 0
    }

    /// 直線を通る平面のうち、この面でない方
    fn cross(&self, h: &Half) -> u32 {
        let [a, b] = self.lines[h.2 as usize].planes;
        if a == self.on { b } else { a }
    }

    /// 輪郭 r が、別の輪郭の辺 h を囲むか。h を延ばした直線が、その先で r を横切る回数で決める。
    fn surrounds(&self, r: &[Half], h: &Half) -> Result<bool> {
        let (body, line) = (self.body, &self.lines[h.2 as usize]);
        let cut = self.cross(h);
        let above = |v: u32| body.side(Facing { plane: cut, flip: false }, v);
        let tip = &body.verts[if h.3 { h.1 } else { h.0 } as usize];
        let mut inside = false;
        for e in r {
            let (s, t) = (above(e.0), above(e.1));
            if (s > 0) == (t > 0) {
                continue;
            }
            let at = match (s, t) {
                (0, _) => body.verts[e.0 as usize].clone(),
                (_, 0) => body.verts[e.1 as usize].clone(),
                _ => body.vert([self.on, self.cross(e), cut])?,
            };
            inside ^= line.order(&body.planes, &at, tip) != Ordering::Less;
        }
        Ok(inside)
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

impl Shell {
    /// 面の面積（m²）
    pub fn area(&self, face: usize) -> f64 {
        let f = &self.faces[face];
        let (u, v) = frame(f.normal);
        f.loops.iter().map(|r| area(&r.iter().map(|i| self.verts[*i as usize]).map(|p| [dot(p, u), dot(p, v)]).collect::<Vec<_>>())).sum()
    }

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
            let clear = |a: u32, b: u32, c: u32| {
                let (a, b, c) = (at(a), at(b), at(c));
                let (d, e) = ([b[0] - a[0], b[1] - a[1]], [c[0] - a[0], c[1] - a[1]]);
                let t = d[0] * e[1] - d[1] * e[0];
                (t.abs() > 1e-11 * (d[0].abs() + d[1].abs() + e[0].abs() + e[1].abs())).then_some(t.signum() as i32)
            };
            // 頂点の丸めの誤差（約 1e-13m）では向きが決まらないときは、誤差のない座標で決める
            let axis = (0..3).max_by(|a, b| f.normal[*a].abs().total_cmp(&f.normal[*b].abs())).unwrap_or(0);
            let exact = |i: u32| self.exact.get(i as usize);
            let orient = |a: u32, b: u32, c: u32| clear(a, b, c).unwrap_or_else(|| match (exact(a), exact(b), exact(c)) {
                (Some(a), Some(b), Some(c)) => Exact::turn(a, b, c, axis) * f.normal[axis].signum() as i32,
                _ => 0,
            });
            let between = |a: u32, b: u32, x: u32| match (exact(a), exact(b), exact(x)) {
                (Some(a), Some(b), Some(x)) => (0..3).any(|k| {
                    let (s, t) = (a.compare(x, k), x.compare(b, k));
                    s == t && s != Ordering::Equal
                }),
                _ => middle(at(a), at(b), at(x)),
            };
            let tris = triangulate(&f.loops, at, orient, between).ok_or(Error::Open)?;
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
