//! 隙間、欠けた面、裏返った面、重なりのあるメッシュを、閉じた立体に直す。
//!
//! 1. 同じ三角形が重なっていれば、1枚にするか、向きが逆なら両方を捨てる
//! 2. 隣り合う面のない辺の頂点だけを、近い頂点や辺に寄せて隙間をふさぐ
//! 3. それでも残る平らな穴を、面でふさぐ
//! 4. 隣り合う面の向きをそろえる
//! 5. 表面が交わるか触れているところを巻き数で解く（wind.rs）
//!
//! どれも、直す必要のある場所だけを動かす。直せなければエラーを返す。

use crate::body::{Body, Poly, apart, extent};
use crate::plane::Point;
use crate::tree::{Found, Place, Tree};
use crate::triangulate::{middle, triangulate};
use crate::{Error, Result};
use std::collections::HashMap;

/// 直した箇所の数
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Fixes {
    /// 重なっていたので捨てた三角形
    pub doubled: usize,
    /// 寄せた頂点
    pub moved: usize,
    /// ふさいだ穴
    pub filled: usize,
    /// 裏返した三角形
    pub flipped: usize,
    /// 表面の交わりや重なりを解いた
    pub resolved: bool,
}

/// 直した立体と、直した内容
#[derive(Clone, Debug)]
pub struct Healed {
    pub body: Body,
    pub fixes: Fixes,
}

/// 隙間とみなす幅。狭い方から順に試す（0.05mm、0.2mm、1mm）。
const GAPS: [f64; 3] = [5.0, 20.0, 100.0];

/// 隣り合う面のない辺がこれより多ければ、直さない
const MANY: usize = 4000;

/// 頂点の番号3つ
type Tri = [u32; 3];

/// 直している途中の三角形の集まり
struct Soup {
    points: Vec<Point>,
    tris: Vec<Tri>,
    /// 渡されたときの三角形の番号
    from: Vec<u32>,
    fixes: Fixes,
}

fn edges(t: &Tri) -> [(u32, u32); 3] {
    [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|k| a[k] - b[k])
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

impl Body {
    /// 三角形の集まりを取り込む。mesh で取り込めなければ、形を直してから取り込む。
    ///
    /// 重なった部分は1つの立体にまとめる。ほかの部分に面で接することなく、完全に含まれる部分は空洞とみなす。
    pub fn heal(part: u32, points: &[Point], tris: &[[u32; 3]]) -> Result<Healed> {
        let first = match Body::mesh(part, points, tris) {
            Ok(body) => return Ok(Healed { body, fixes: Fixes::default() }),
            Err(e @ (Error::Open | Error::Tangled)) => e,
            Err(e) => return Err(e),
        };
        let mut s = Soup::new(points, tris)?;
        let mut b = s.close(part).ok_or(first)?;
        for p in &mut b.polys {
            p.origin.face = s.from[p.origin.face as usize];
        }
        b.arrange();
        if b.gather(|o| o)?.crowded || b.proper().is_err() {
            b.resolve()?;
            s.fixes.resolved = true;
        }
        b.compact();
        // 厚さのない膜だけだったときは、何も残らない
        if b.is_empty() {
            return Err(first);
        }
        b.shell()?;
        b.find_convex();
        Ok(Healed { body: b, fixes: s.fixes })
    }

    /// つながった部分ごとに向きをそろえる。ほかの部分に面で接することなく含まれる部分は、内向きにする。
    fn arrange(&mut self) {
        // ちょうど2枚の面が共有する辺でつながる面を、1つの部分とする
        let polys = std::mem::take(&mut self.polys);
        let mut by: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
        for (i, p) in polys.iter().enumerate() {
            for k in 0..p.verts.len() {
                let (a, b) = (p.verts[k], p.verts[(k + 1) % p.verts.len()]);
                by.entry((a.min(b), a.max(b))).or_default().push(i);
            }
        }
        let mut near: Vec<Vec<usize>> = vec![vec![]; polys.len()];
        for v in by.values() {
            if let [a, b] = v[..] {
                near[a].push(b);
                near[b].push(a);
            }
        }
        let mut seen = vec![false; polys.len()];
        let mut parts: Vec<Vec<Poly>> = vec![];
        for i in 0..polys.len() {
            let mut todo = vec![i];
            let mut part = vec![];
            while let Some(i) = todo.pop() {
                if !std::mem::replace(&mut seen[i], true) {
                    part.push(polys[i].clone());
                    todo.extend(&near[i]);
                }
            }
            if !part.is_empty() {
                parts.push(part);
            }
        }
        // それだけで閉じている部分は、外向きにする
        let mut closed = vec![];
        for p in &mut parts {
            self.polys = std::mem::take(p);
            closed.push(self.gather(|o| o).is_ok());
            if closed[closed.len() - 1] && self.volume() < 0.0 {
                self.polys = std::mem::take(&mut self.polys).into_iter().map(Poly::reversed).collect();
            }
            *p = std::mem::take(&mut self.polys);
        }
        let bounds: Vec<_> = parts.iter().map(|p| extent(p)).collect();
        let mut trees: Vec<Option<Tree>> = parts.iter().map(|_| None).collect();
        let mut turn = vec![false; parts.len()];
        for i in (0..parts.len()).filter(|i| closed[*i]) {
            for j in (0..parts.len()).filter(|j| *j != i && closed[*j]) {
                if (0..3).any(|k| bounds[i].0[k] < bounds[j].0[k] || bounds[i].1[k] > bounds[j].1[k]) || apart((&bounds[i].0, &bounds[i].1), (&bounds[j].0, &bounds[j].1)) {
                    continue;
                }
                let tree = trees[j].get_or_insert_with(|| Tree::new(parts[j].clone()));
                let mut within = true;
                for q in &parts[i] {
                    // 相手の表面が自分と交わっていて調べられないときは、含まれないとみなす
                    if !matches!(tree.find(self, q), Ok(Found::Whole(Place::Inside))) {
                        within = false;
                        break;
                    }
                }
                turn[i] ^= within;
            }
        }
        self.polys = parts.into_iter().zip(turn).flat_map(|(p, t)| p.into_iter().map(move |q| if t { q.reversed() } else { q })).collect();
    }
}

impl Soup {
    /// 同じ位置の頂点を1つにまとめて取り込む。頂点の番号が範囲の外ならエラーにする。
    fn new(points: &[Point], tris: &[Tri]) -> Result<Soup> {
        let mut ids: HashMap<Point, u32> = HashMap::new();
        let mut s = Soup { points: vec![], tris: vec![], from: vec![], fixes: Fixes::default() };
        let at: Vec<u32> = points.iter().map(|p| *ids.entry(*p).or_insert_with(|| {
            s.points.push(*p);
            s.points.len() as u32 - 1
        })).collect();
        for (i, t) in tris.iter().enumerate() {
            let get = |k: usize| at.get(t[k] as usize).copied().ok_or(Error::Open);
            s.tris.push([get(0)?, get(1)?, get(2)?]);
            s.from.push(i as u32);
        }
        s.tidy();
        Ok(s)
    }

    fn at(&self, v: u32) -> [f64; 3] {
        self.points[v as usize].map(|v| v as f64)
    }

    /// 面積のない三角形を除く
    fn tidy(&mut self) {
        let keep: Vec<bool> = self.tris.iter().map(|t| t[0] != t[1] && t[1] != t[2] && t[2] != t[0]).collect();
        let mut k = keep.iter();
        self.tris.retain(|_| k.next() == Some(&true));
        let mut k = keep.iter();
        self.from.retain(|_| k.next() == Some(&true));
    }

    /// 同じ3点の三角形を1枚にする。向きが逆のものは打ち消し合う。
    fn single(&mut self) {
        let sorted = |t: &Tri| {
            let mut s = *t;
            s.sort_unstable();
            // 並べ替えが偶数回か
            let even = [s, [s[1], s[2], s[0]], [s[2], s[0], s[1]]].contains(t);
            (s, if even { 1 } else { -1 })
        };
        let mut sum: HashMap<Tri, i32> = HashMap::new();
        for t in &self.tris {
            let (k, d) = sorted(t);
            *sum.entry(k).or_default() += d;
        }
        let before = self.tris.len();
        let (mut tris, mut from) = (vec![], vec![]);
        for (t, f) in self.tris.iter().zip(&self.from) {
            let (k, d) = sorted(t);
            let n = sum.entry(k).or_default();
            if n.signum() == d {
                *n = 0;
                tris.push(*t);
                from.push(*f);
            }
        }
        (self.tris, self.from) = (tris, from);
        self.fixes.doubled += before - self.tris.len();
    }

    /// 手を加える量の少ない直し方から順に試し、閉じた立体になったところで終える。
    /// 順番は、近い頂点をつなぐ、重複した面を除く、欠けた面を埋める、裏返った面を戻す。どれでも閉じなければ None。
    fn close(&mut self, part: u32) -> Option<Body> {
        if let Some(b) = self.done(part) {
            return Some(b);
        }
        for gap in GAPS {
            if self.weld(gap)
                && let Some(b) = self.done(part)
            {
                return Some(b);
            }
        }
        self.single();
        self.fill();
        if let Some(b) = self.done(part) {
            return Some(b);
        }
        self.face();
        self.done(part)
    }

    /// 閉じていれば、その立体。2枚重なった面は、別々の部分の面がそろっただけのこともあるので、
    /// そのままでは閉じないときに限って1枚にする。
    fn done(&mut self, part: u32) -> Option<Body> {
        let closed = |s: &Soup| Body::facets(part, &s.points, &s.tris).ok().filter(|b| b.gather(|o| o).is_ok());
        if let Some(b) = closed(self) {
            return Some(b);
        }
        let mut s = Soup { points: self.points.clone(), tris: self.tris.clone(), from: self.from.clone(), fixes: self.fixes };
        s.single();
        if s.tris.len() == self.tris.len() {
            return None;
        }
        let b = closed(&s)?;
        *self = s;
        Some(b)
    }

    /// 隣り合う面のない辺（共有する面が奇数枚の辺）。面の向きにはよらない。
    fn odd(&self) -> Vec<(u32, u32)> {
        let mut n: HashMap<(u32, u32), (usize, (u32, u32))> = HashMap::new();
        for t in &self.tris {
            for (a, b) in edges(t) {
                n.entry((a.min(b), a.max(b))).or_insert((0, (a, b))).0 += 1;
            }
        }
        let mut out: Vec<(u32, u32)> = n.into_values().filter(|n| n.0 % 2 == 1).map(|n| n.1).collect();
        out.sort_unstable();
        out
    }

    /// 隣り合う面のない辺の頂点を、gap 以内の別の頂点か、同じように隣り合う面のない別の辺に寄せる。変えたら真。
    fn weld(&mut self, gap: f64) -> bool {
        let mut changed = false;
        for _ in 0..8 {
            let odd = self.odd();
            if odd.is_empty() || odd.len() > MANY {
                break;
            }
            let mut ends: Vec<u32> = odd.iter().flat_map(|e| [e.0, e.1]).collect();
            ends.sort_unstable();
            ends.dedup();
            // 近い頂点を1つにする。先に出てきた点を代表とし、代表から gap 以内の点だけを寄せる。
            let mut to: HashMap<u32, u32> = HashMap::new();
            let mut heads: Vec<u32> = vec![];
            for v in &ends {
                let p = self.at(*v);
                let near = |h: &&u32| dot(sub(self.at(**h), p), sub(self.at(**h), p)) <= gap * gap;
                match heads.iter().filter(near).min_by(|a, b| {
                    let d = |h: u32| dot(sub(self.at(h), p), sub(self.at(h), p));
                    d(**a).total_cmp(&d(**b))
                }) {
                    Some(h) => drop(to.insert(*v, *h)),
                    None => heads.push(*v),
                }
            }
            if !to.is_empty() {
                self.fixes.moved += to.len();
                self.tris.iter_mut().flatten().for_each(|v| *v = *to.get(v).unwrap_or(v));
                self.tidy();
                changed = true;
                continue;
            }
            // 辺の途中に載る頂点で、辺を分ける
            let mut cuts: HashMap<(u32, u32), Vec<(f64, u32)>> = HashMap::new();
            for (a, b) in &odd {
                let (p, q) = (self.at(*a), self.at(*b));
                let d = sub(q, p);
                let len = dot(d, d);
                let mut on: Vec<(f64, u32)> = ends.iter().filter(|v| *v != a && *v != b).filter_map(|v| {
                    let e = sub(self.at(*v), p);
                    let t = dot(d, e) / len;
                    let r = sub(e, d.map(|v| v * t));
                    (t > 0.0 && t < 1.0 && dot(r, r) <= gap * gap).then_some((t, *v))
                }).collect();
                if !on.is_empty() {
                    on.sort_by(|a, b| a.0.total_cmp(&b.0));
                    cuts.insert((*a, *b), on);
                }
            }
            if cuts.is_empty() {
                break;
            }
            changed = true;
            self.fixes.moved += cuts.values().map(Vec::len).sum::<usize>();
            let (mut tris, mut from) = (vec![], vec![]);
            for (t, f) in self.tris.iter().zip(&self.from) {
                // 三角形ごとに、1度に1辺だけを分ける。残りは次の回に回す。
                let hit = (0..3).find_map(|k| {
                    let (a, b, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
                    let on: Vec<u32> = match (cuts.get(&(a, b)), cuts.get(&(b, a))) {
                        (Some(v), _) => v.iter().map(|v| v.1).collect(),
                        (_, Some(v)) => v.iter().rev().map(|v| v.1).collect(),
                        _ => return None,
                    };
                    Some((a, b, c, on))
                });
                let Some((a, b, c, on)) = hit else {
                    tris.push(*t);
                    from.push(*f);
                    continue;
                };
                let line: Vec<u32> = std::iter::once(a).chain(on).chain([b]).collect();
                for w in line.windows(2) {
                    tris.push([w[0], w[1], c]);
                    from.push(*f);
                }
            }
            (self.tris, self.from) = (tris, from);
            self.tidy();
        }
        changed
    }

    /// 隣り合う面のない辺の輪が平らなら、面でふさぐ
    fn fill(&mut self) {
        let odd = self.odd();
        if odd.is_empty() || odd.len() > MANY {
            return;
        }
        let mut next: HashMap<u32, Vec<usize>> = HashMap::new();
        for (i, e) in odd.iter().enumerate() {
            next.entry(e.0).or_default().push(i);
            next.entry(e.1).or_default().push(i);
        }
        let mut used = vec![false; odd.len()];
        let mut loops: Vec<Vec<u32>> = vec![];
        for i in 0..odd.len() {
            if used[i] {
                continue;
            }
            used[i] = true;
            let mut path = vec![odd[i].0, odd[i].1];
            while let Some(e) = path.last().and_then(|v| next[v].iter().find(|e| !used[**e])).copied() {
                used[e] = true;
                let last = path[path.len() - 1];
                let v = if odd[e].0 == last { odd[e].1 } else { odd[e].0 };
                path.push(v);
                // 前に通った頂点に戻ったら、そこまでを1つの輪として切り離す
                if let Some(k) = path[..path.len() - 1].iter().position(|p| *p == v) {
                    loops.push(path.drain(k..path.len() - 1).collect());
                }
            }
        }
        // 平面と、その上の輪。穴のある面が欠けていれば、同じ平面に輪が2つ以上できる。
        type Flat = ([f64; 3], [f64; 3], Vec<Vec<u32>>);
        let mut flats: Vec<Flat> = vec![];
        for r in loops.into_iter().filter(|r| r.len() >= 3) {
            let p: Vec<[f64; 3]> = r.iter().map(|v| self.at(*v)).collect();
            let n = (1..p.len() - 1).map(|i| cross(sub(p[i], p[0]), sub(p[i + 1], p[0]))).fold([0.0; 3], |a, b| [a[0] + b[0], a[1] + b[1], a[2] + b[2]]);
            let len = dot(n, n).sqrt();
            if len < 1.0 {
                continue;
            }
            let n = n.map(|v| v / len);
            let flat = |o: [f64; 3], n: [f64; 3]| p.iter().all(|q| dot(sub(*q, o), n).abs() <= GAPS[2]);
            if !flat(p[0], n) {
                continue;
            }
            match flats.iter_mut().find(|f| dot(f.1, n).abs() > 0.999 && flat(f.0, f.1)) {
                Some(f) => f.2.push(r),
                None => flats.push((p[0], n, vec![r])),
            }
        }
        for (o, n, loops) in flats {
            // 平面の上での座標
            let k = (0..3).min_by(|a, b| n[*a].abs().total_cmp(&n[*b].abs())).unwrap_or(0);
            let mut e = [0.0; 3];
            e[k] = 1.0;
            let u = cross(e, n);
            let len = dot(u, u).sqrt();
            let u = u.map(|v| v / len);
            let v = cross(n, u);
            let at = |i: u32| {
                let d = sub(self.at(i), o);
                [dot(d, u), dot(d, v)]
            };
            let area = |r: &[u32]| (0..r.len()).map(|i| (at(r[i]), at(r[(i + 1) % r.len()]))).map(|(a, b)| a[0] * b[1] - a[1] * b[0]).sum::<f64>() / 2.0;
            let inside = |q: [f64; 2], r: &[u32]| (0..r.len()).fold(false, |c, i| {
                let (a, b) = (at(r[i]), at(r[(i + 1) % r.len()]));
                c ^ ((a[1] > q[1]) != (b[1] > q[1]) && q[0] < (b[0] - a[0]) * (q[1] - a[1]) / (b[1] - a[1]) + a[0])
            });
            let depth: Vec<usize> = loops.iter().map(|r| loops.iter().filter(|o| *o != r && inside(at(r[0]), o)).count()).collect();
            let wound = |r: &Vec<u32>, ccw: bool| {
                let mut r = r.clone();
                if (area(&r) > 0.0) != ccw {
                    r.reverse();
                }
                r
            };
            let mut add = vec![];
            let mut filled = 0;
            for (i, r) in loops.iter().enumerate().filter(|r| depth[r.0].is_multiple_of(2)) {
                let mut rings = vec![wound(r, true)];
                rings.extend(loops.iter().enumerate().filter(|h| depth[h.0] == depth[i] + 1 && inside(at(h.1[0]), r)).map(|h| wound(h.1, false)));
                let orient = |a: u32, b: u32, c: u32| {
                    let (a, b, c) = (at(a), at(b), at(c));
                    let t = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
                    if t.abs() < 1e-6 { 0 } else { t.signum() as i32 }
                };
                if let Some(t) = triangulate(&rings, at, orient, |a, b, x| middle(at(a), at(b), at(x))) {
                    add.extend(t);
                    filled += 1;
                }
            }
            self.fixes.filled += filled;
            // ふさいだ面の由来は、隣の面と同じにする
            let near: HashMap<u32, u32> = self.tris.iter().zip(&self.from).flat_map(|(t, f)| t.map(|v| (v, *f))).collect();
            for t in add {
                self.from.push(near.get(&t[0]).copied().unwrap_or(0));
                self.tris.push(t);
            }
        }
        self.tidy();
    }

    /// 隣り合う面の向きをそろえる。つながった部分ごとに、少ない方を裏返す。
    fn face(&mut self) {
        let mut by: HashMap<(u32, u32), Vec<(usize, bool)>> = HashMap::new();
        for (i, t) in self.tris.iter().enumerate() {
            for (a, b) in edges(t) {
                by.entry((a.min(b), a.max(b))).or_default().push((i, a < b));
            }
        }
        // 隣の面と向きが合っているか
        let mut near: Vec<Vec<(usize, bool)>> = vec![vec![]; self.tris.len()];
        for v in by.values() {
            if let [(a, s), (b, t)] = v[..] {
                near[a].push((b, s != t));
                near[b].push((a, s != t));
            }
        }
        let mut turn: Vec<Option<bool>> = vec![None; self.tris.len()];
        for i in 0..self.tris.len() {
            if turn[i].is_some() {
                continue;
            }
            turn[i] = Some(false);
            let mut part = vec![i];
            let mut k = 0;
            while k < part.len() {
                let me = turn[part[k]] == Some(true);
                for (j, same) in &near[part[k]] {
                    if turn[*j].is_none() {
                        turn[*j] = Some(me == *same);
                        part.push(*j);
                    }
                }
                k += 1;
            }
            if part.iter().filter(|i| turn[**i] == Some(true)).count() * 2 > part.len() {
                part.iter().for_each(|i| turn[*i] = turn[*i].map(|t| !t));
            }
        }
        for (t, turn) in self.tris.iter_mut().zip(turn) {
            if turn == Some(true) {
                t.swap(0, 1);
                self.fixes.flipped += 1;
            }
        }
    }
}
