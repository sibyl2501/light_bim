//! わずかにずれた面を1枚の平面にそろえる。許容誤差を使うのは、カーネルの中でここだけ。
//!
//! 面の平面を入れ替えると、頂点は「接する面の平面の交点」として決まり直す。4枚以上の面が集まる頂点では、
//! 入れ替えた後の平面が1点で交わるとは限らない。そのときは、その頂点に接する面を元の平面に戻す。

use crate::body::{Body, Cut, Facing, Origin, Poly, apart};
use crate::plane::{LIMIT, Plane};
use crate::shell::{Gathered, Line};
use crate::{Error, Result, UNIT};
use std::cmp::Ordering;
use std::collections::HashMap;

/// この距離（0.05mm）以内なら、同じ平面とみなす。座標の単位で表す。
pub const TOLERANCE: f64 = 5.0;

/// 面をそろえたときに、頂点が動いてよい距離（0.5mm）
const REACH: f64 = 50.0;

/// 平面を取り直すときに調べる点の数の上限。これより多ければ、平面はもう十分に定まっている。
const MANY: usize = 200;

/// 面をそろえた結果
#[derive(Clone, Debug)]
pub struct Aligned {
    pub body: Body,
    /// 近い平面があったが、そろえると頂点が決まらなくなるので元のまま残した面
    pub left: Vec<Origin>,
}

/// 面の輪郭の1辺
struct Side {
    face: usize,
    /// 辺をはさんで隣り合う面
    twin: usize,
    ends: [usize; 2],
}

impl Body {
    /// 隣り合う面のうち、0.05mm以内で同じ平面に載るものを1枚にまとめる。
    /// まとめた面の由来は、最も大きい面のものになる。
    ///
    /// 斜めに置いた直方体を整数の座標に丸めると、1つの四角い面が、わずかに向きの違う2つの三角形になる。
    /// 取り込んだ直後に使うと、これを元の1枚に戻せる。
    pub fn flatten(&self) -> Result<Aligned> {
        self.settle(None)
    }

    /// 相手 to の面と0.05mm以内でそろう面を、to の面の平面に載せる。
    /// そろえたために薄い部分の厚さがなくなるときは、エラーを返す。
    ///
    /// 隣り合う面が同じ平面に載れば1枚にまとめる。由来は、大きい方のものになる。
    pub fn align(&self, to: &Body) -> Result<Aligned> {
        self.settle(Some(to))
    }

    /// 面を載せる平面を決めてから、頂点と辺を作り直す。to があれば相手の面に、なければ自分の面どうしでそろえる。
    fn settle(&self, to: Option<&Body>) -> Result<Aligned> {
        let g = self.gather(|o| o)?;
        let mut b = Body { planes: self.planes.clone(), index: self.index.clone(), ..Body::default() };
        let sides = sides(&g).ok_or(Error::Tangled)?;
        let mut goal = match to {
            Some(to) => b.nearest(&g, to),
            None => b.merged(&g, &sides),
        };
        let mut left = vec![];
        if goal.iter().zip(&g.on).all(|(a, b)| a == b) && to.is_some() {
            return Ok(Aligned { body: self.clone(), left });
        }

        // 頂点ごとの、接する面
        let mut around: Vec<Vec<usize>> = vec![vec![]; g.source.len()];
        for s in &sides {
            around[s.ends[0]].push(s.face);
        }
        // 頂点を決め直す。決まらない頂点があれば、接する面を元の平面に戻してやり直す。
        // 元の平面なら必ず決まるので、いずれ終わる。
        let corners = loop {
            b.verts.clear();
            let mut corners: Vec<Option<u32>> = vec![None; around.len()];
            let mut bad = vec![];
            for (v, faces) in around.iter().enumerate() {
                let old = &self.verts[g.source[v] as usize];
                let mut on: Vec<u32> = faces.iter().map(|f| goal[*f].plane).collect();
                on.sort_unstable();
                on.dedup();
                if on.len() < 3 {
                    // 1枚の面の途中か、まっすぐな辺の途中になった
                    continue;
                }
                if faces.iter().all(|f| goal[*f] == g.on[*f]) {
                    b.verts.push(old.clone());
                    corners[v] = Some(b.verts.len() as u32 - 1);
                    continue;
                }
                match b.corner(&on, old.pos) {
                    Some(c) => corners[v] = Some(c),
                    None => bad.extend(faces.iter().copied().filter(|f| goal[*f] != g.on[*f])),
                }
            }
            if bad.is_empty() {
                break corners;
            }
            for f in bad {
                if goal[f] != g.on[f] {
                    goal[f] = g.on[f];
                    left.push(g.shell.faces[f].origin);
                }
            }
        };
        left.sort_unstable();
        left.dedup();

        b.fill(&g, &sides, &goal, &corners)?;
        b.compact();
        b.fits()?;
        // 薄い部分の厚さがなくなって裏返ったり、表面が交わったりしていないか
        if b.gather(|o| o).map_or(true, |g| g.crowded) || b.proper().is_err() {
            return Err(Error::Flat);
        }
        b.find_convex();
        Ok(Aligned { body: b, left })
    }

    /// 相手の面のうち、面ごとに最も近い平面
    fn nearest(&mut self, g: &Gathered, to: &Body) -> Vec<Facing> {
        let near = |r: f64| move |lo: [f64; 3], hi: [f64; 3]| (lo.map(|v| v - r), hi.map(|v| v + r));
        g.shell.faces.iter().zip(&g.on).enumerate().map(|(i, (f, on))| {
            let at = corners_of(g, i);
            let lo = std::array::from_fn(|k| at.iter().map(|p| p[k]).fold(f64::MAX, f64::min));
            let hi = std::array::from_fn(|k| at.iter().map(|p| p[k]).fold(f64::MIN, f64::max));
            let (lo, hi) = near(TOLERANCE)(lo, hi);
            let best = to.polys.iter().filter(|p| !apart((&p.lo, &p.hi), (&lo, &hi))).map(|p| {
                let p = &to.planes[p.on.plane as usize];
                (gap(p, &at), p)
            }).filter(|b| b.0 <= TOLERANCE).min_by(|a, b| a.0.total_cmp(&b.0));
            match best {
                Some((d, p)) if d > 0.0 => {
                    let n = p.normal();
                    let front = (0..3).map(|k| n[k] * f.normal[k]).sum::<f64>() > 0.0;
                    Facing { plane: self.plane(*p), flip: !front }
                }
                _ => *on,
            }
        }).collect()
    }

    /// 隣り合う面を大きな面から順に、同じ平面に載る範囲でまとめる
    fn merged(&mut self, g: &Gathered, sides: &[Side]) -> Vec<Facing> {
        let faces = &g.shell.faces;
        let mut next: Vec<Vec<usize>> = vec![vec![]; faces.len()];
        for s in sides {
            next[s.face].push(s.twin);
        }
        let mut order: Vec<(f64, usize)> = (0..faces.len()).map(|f| (g.shell.area(f), f)).collect();
        order.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut goal: Vec<Option<Facing>> = vec![None; faces.len()];
        for (_, seed) in order {
            if goal[seed].is_some() {
                continue;
            }
            let mut on = g.on[seed];
            goal[seed] = Some(on);
            let along = |n: [f64; 3]| (0..3).map(|k| n[k] * faces[seed].normal[k]).sum::<f64>();
            let mut group = vec![seed];
            let mut points = corners_of(g, seed);
            // 隣の面へ順に広げる。group の done 番目より前は、隣を調べ終えた面。
            let mut done = 0;
            while done < group.len() {
                for t in &next[group[done]] {
                    if goal[*t].is_some() || along(faces[*t].normal) < 0.9 {
                        continue;
                    }
                    let add = corners_of(g, *t);
                    let far = gap(&self.planes[on.plane as usize], &add);
                    points.extend(add);
                    if far > TOLERANCE {
                        // 細長い面から求めた平面は、離れた所で大きくずれる。加えた後の点から平面を取り直してみる。
                        let new = if far <= REACH * 2.0 && points.len() <= MANY { widest(&points) } else { None };
                        let Some(p) = new.filter(|p| gap(p, &points) <= TOLERANCE) else {
                            points.truncate(points.len() - faces[*t].loops[0].len());
                            continue;
                        };
                        on = Facing { plane: self.plane(p), flip: along(p.normal()) < 0.0 };
                    }
                    goal[*t] = Some(on);
                    group.push(*t);
                }
                done += 1;
            }
            group.iter().for_each(|f| goal[*f] = Some(on));
        }
        goal.into_iter().zip(&g.on).map(|(a, b)| a.unwrap_or(*b)).collect()
    }

    /// 平面 on がすべて通る1点。1点に決まらないか、元の位置 old から離れすぎれば None。
    fn corner(&mut self, on: &[u32], old: [f64; 3]) -> Option<u32> {
        // 平行に近い組を避けるため、1枚目と最も開いた面、その2枚と最も開いた面の順に選ぶ
        let n: Vec<[f64; 3]> = on.iter().map(|p| self.planes[*p as usize].normal()).collect();
        let cross = |a: [f64; 3], b: [f64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let widest = |size: &dyn Fn(usize) -> f64| (1..on.len()).max_by(|a, b| size(*a).total_cmp(&size(*b)));
        let j = widest(&|i| dot(cross(n[0], n[i]), cross(n[0], n[i])))?;
        let k = widest(&|i| dot(cross(n[0], n[j]), n[i]).abs())?;
        let v = self.meet([on[0], on[j], on[k]]).ok()?;
        let p = self.verts[v as usize].pos;
        let near = (0..3).all(|k| (p[k] - old[k]).abs() <= REACH);
        (near && on.iter().all(|p| self.side(Facing { plane: *p, flip: false }, v) == 0)).then_some(v)
    }

    /// 決め直した平面と頂点から、面を作り直す
    fn fill(&mut self, g: &Gathered, sides: &[Side], goal: &[Facing], corners: &[Option<u32>]) -> Result<()> {
        // 同じ平面に載った隣どうしを1つの面にする。番号は、最も大きい面のもの。
        let area: Vec<f64> = (0..goal.len()).map(|f| g.shell.area(f)).collect();
        let mut group: Vec<usize> = (0..goal.len()).collect();
        let mut next: Vec<Vec<usize>> = vec![vec![]; goal.len()];
        for s in sides {
            if goal[s.face] == goal[s.twin] {
                next[s.face].push(s.twin);
            } else if goal[s.face].plane == goal[s.twin].plane {
                // 折り返して重なった
                return Err(Error::Flat);
            }
        }
        let mut order: Vec<usize> = (0..goal.len()).collect();
        order.sort_by(|a, b| area[*b].total_cmp(&area[*a]));
        let mut seen = vec![false; goal.len()];
        for seed in order {
            let mut todo = vec![seed];
            while let Some(f) = todo.pop() {
                if !std::mem::replace(&mut seen[f], true) {
                    group[f] = seed;
                    todo.extend(&next[f]);
                }
            }
        }
        let mut rims: Vec<Vec<&Side>> = vec![vec![]; goal.len()];
        for s in sides {
            if group[s.face] != group[s.twin] {
                rims[group[s.face]].push(s);
            }
        }
        for (f, rim) in rims.iter().enumerate().filter(|r| !r.1.is_empty()) {
            // なくなった頂点をはさむ辺を1本につなぐ
            let from: HashMap<usize, &Side> = rim.iter().filter(|s| corners[s.ends[0]].is_none()).map(|s| (s.ends[0], *s)).collect();
            let mut edges = vec![];
            let mut used = 0;
            for s in rim {
                let Some(a) = corners[s.ends[0]] else { continue };
                let (mut last, start) = (*s, s.ends[0]);
                used += 1;
                let b = loop {
                    if let Some(b) = corners[last.ends[1]] {
                        break b;
                    }
                    last = from.get(&last.ends[1]).ok_or(Error::Flat)?;
                    used += 1;
                    if used > rim.len() || goal[last.twin].plane != goal[s.twin].plane {
                        return Err(Error::Flat);
                    }
                };
                // 辺の向きが変わったら、厚さがなくなって裏返っている
                let (p, q) = (self.verts[a as usize].pos, self.verts[b as usize].pos);
                let (o, e) = (g.shell.verts[start], g.shell.verts[last.ends[1]]);
                let ahead = (0..3).map(|k| (q[k] - p[k]) * (e[k] - o[k])).sum::<f64>() > 0.0;
                let same = self.verts[b as usize].planes.iter().all(|h| self.side(Facing { plane: *h, flip: false }, a) == 0);
                if !ahead || same {
                    return Err(Error::Flat);
                }
                edges.push(Edge { ends: [a, b], plane: goal[s.twin].plane });
            }
            if used != rim.len() {
                return Err(Error::Flat);
            }
            self.pave(goal[f], g.shell.faces[f].origin, edges)?;
        }
        Ok(())
    }

    /// 平面 on の、座標の範囲をすべて覆う四角形
    fn expanse(&mut self, on: Facing) -> Result<Poly> {
        let n = self.planes[on.plane as usize].n;
        let k = (0..3).max_by_key(|k| n[*k].abs()).unwrap_or(0);
        let [u, v] = [(k + 1) % 3, (k + 2) % 3].map(|k| [-LIMIT - 1, LIMIT + 1].map(|c| self.plane(Plane::level(k, c))));
        let up = (n[k] > 0) != on.flip;
        let q = self.quad(Facing { flip: on.flip ^ !up, ..on }, u, v)?;
        Ok(if up { q } else { q.reversed() })
    }

    /// 輪郭の辺で囲まれた部分を、凸の多角形に分けて加える。切り分けには、辺を通る平面だけを使う。
    fn pave(&mut self, on: Facing, origin: Origin, edges: Vec<Edge>) -> Result<()> {
        let mut q = self.expanse(on)?;
        q.origin = origin;
        // (残っている範囲, その中の辺)。最も長い辺の平面で範囲を2つに切り、辺も両側へ振り分けることを繰り返す。
        let mut todo = vec![(q, edges)];
        while let Some((q, list)) = todo.pop() {
            let length = |e: &Edge| {
                let [a, b] = e.ends.map(|v| self.verts[v as usize].pos);
                (0..3).map(|k| (b[k] - a[k]).powi(2)).sum::<f64>()
            };
            let first = list.iter().max_by(|a, b| length(a).total_cmp(&length(b))).ok_or(Error::Open)?;
            let side = self.inward(on, first);
            let (mut inner, mut outer) = (vec![], vec![]);
            for e in list {
                if e.plane == side.plane {
                    continue;
                }
                let [a, b] = e.ends;
                match (self.side(side, a), self.side(side, b)) {
                    (0, 0) => {}
                    (s, t) if s <= 0 && t <= 0 => inner.push(e),
                    (s, t) if s >= 0 && t >= 0 => outer.push(e),
                    (s, _) => {
                        let c = self.meet([on.plane, e.plane, side.plane])?;
                        let (head, tail) = (Edge { ends: [a, c], ..e }, Edge { ends: [c, b], ..e });
                        let (i, o) = if s < 0 { (head, tail) } else { (tail, head) };
                        inner.push(i);
                        outer.push(o);
                    }
                }
            }
            let (i, o) = match self.split(&q, side)? {
                Cut::Inside => (Some(q), None),
                Cut::Outside => (None, Some(q)),
                Cut::Both(i, o) => (Some(i), Some(o)),
            };
            // 残った辺がなければ、切った辺の内側は面の中、外側は面の外
            match i {
                Some(i) if inner.is_empty() => self.polys.push(i),
                Some(i) => todo.push((i, inner)),
                None => {}
            }
            if let Some(o) = o.filter(|_| !outer.is_empty()) {
                todo.push((o, outer));
            }
        }
        Ok(())
    }

    /// 辺を通る平面を、面 on の内部が裏側になる向きにしたもの
    fn inward(&self, on: Facing, e: &Edge) -> Facing {
        let (n, m) = (&self.planes[on.plane as usize], &self.planes[e.plane as usize]);
        let line = Line::new(n, m);
        let [a, b] = e.ends.map(|v| &self.verts[v as usize]);
        // 法線 n の側から見て、向き n×m に進むとき、左は必ず m の裏側になる
        let ahead = (line.order(&self.planes, a, b) == Ordering::Less) == (line.dir == n.meet_direction(m));
        Facing { plane: e.plane, flip: ahead == on.flip }
    }
}

/// 頂点2つと、辺を通るもう1枚の平面
struct Edge {
    ends: [u32; 2],
    plane: u32,
}

/// 面の外周の頂点（座標の単位）
fn corners_of(g: &Gathered, face: usize) -> Vec<[f64; 3]> {
    g.shell.faces[face].loops[0].iter().map(|v| g.shell.verts[*v as usize].map(|v| v / UNIT)).collect()
}

/// 点の集まりから、互いに離れた3点を選んで通した平面
fn widest(at: &[[f64; 3]]) -> Option<Plane> {
    let sub = |a: [f64; 3], b: [f64; 3]| -> [f64; 3] { std::array::from_fn(|k| a[k] - b[k]) };
    let size = |a: [f64; 3]| a.iter().map(|v| v * v).sum::<f64>();
    let most = |f: &dyn Fn([f64; 3]) -> f64| at.iter().copied().max_by(|a, b| f(*a).total_cmp(&f(*b)));
    let a = most(&|p| size(sub(p, at[0])))?;
    let b = most(&|p| size(sub(p, a)))?;
    let c = most(&|p| {
        let (u, v) = (sub(b, a), sub(p, a));
        size([u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]])
    })?;
    let [a, b, c] = [a, b, c].map(|p| p.map(|v| v.round() as i64));
    Some(Plane::through(a, b, c)?.0)
}

/// 点の集まりが平面から最も離れている距離
fn gap(p: &Plane, at: &[[f64; 3]]) -> f64 {
    let n = p.n.map(|v| v as f64);
    let len = n.iter().map(|v| v * v).sum::<f64>().sqrt();
    at.iter().map(|q| ((0..3).map(|k| n[k] * q[k]).sum::<f64>() + p.d as f64).abs() / len).fold(0.0, f64::max)
}

/// 輪郭の辺と、隣り合う面。辺ごとに、向きが逆の辺がちょうど1本でなければ None。
fn sides(g: &Gathered) -> Option<Vec<Side>> {
    if g.crowded {
        return None;
    }
    let mut out = vec![];
    let mut owner: HashMap<[usize; 2], usize> = HashMap::new();
    for (f, face) in g.shell.faces.iter().enumerate() {
        for r in &face.loops {
            for i in 0..r.len() {
                let ends = [r[i] as usize, r[(i + 1) % r.len()] as usize];
                if owner.insert(ends, f).is_some() {
                    return None;
                }
                out.push(Side { face: f, twin: 0, ends });
            }
        }
    }
    for s in &mut out {
        s.twin = *owner.get(&[s.ends[1], s.ends[0]])?;
    }
    Some(out)
}
