//! 三角形メッシュの取り込みと、表面が自分自身と交わらないことの検査。

use crate::body::{Body, Facing, Origin, Poly, apart};
use crate::make::within;
use crate::plane::{Plane, Point};
use crate::shell::Line;
use crate::tree::{Found, Place, Tree};
use crate::{Error, Result};
use std::cmp::Ordering;
use std::collections::HashMap;

impl Body {
    /// 三角形の集まりを取り込む。面の番号は、tris の順。
    ///
    /// 面積のない三角形は捨てる。離れた部分や空洞が複数あってもよく、部分ごとの裏表は、入れ子の深さから決め直す。
    /// 閉じていなければ Open、表面が交わるか触れていれば Tangled を返す。
    pub fn mesh(part: u32, points: &[Point], tris: &[[u32; 3]]) -> Result<Body> {
        let mut b = Body::facets(part, points, tris)?;
        // 1本の辺に面が3枚以上集まると、内と外が決まらないことがある
        if b.gather(|o| o)?.crowded {
            return Err(Error::Tangled);
        }
        b.orient()?;
        b.proper()?;
        b.find_convex();
        Ok(b)
    }

    /// 三角形を面に直すだけで、閉じているかなどは調べない
    pub(crate) fn facets(part: u32, points: &[Point], tris: &[[u32; 3]]) -> Result<Body> {
        if !points.iter().all(within) {
            return Err(Error::TooLarge);
        }
        let mut b = Body::default();
        let mut ids: HashMap<Point, u32> = HashMap::new();
        let mut at = vec![];
        for p in points {
            let next = b.verts.len() as u32;
            let v = *ids.entry(*p).or_insert(next);
            if v == next {
                let level = [0, 1, 2].map(|k| b.plane(Plane::level(k, p[k])));
                b.meet(level)?;
            }
            at.push(v);
        }
        for (i, t) in tris.iter().enumerate() {
            let get = |k: usize| points.get(t[k] as usize).copied().ok_or(Error::Open);
            let p = [get(0)?, get(1)?, get(2)?];
            let Some((plane, flip)) = Plane::through(p[0], p[1], p[2]) else { continue };
            // 辺を通る平面は、面の法線に最も近い座標軸に平行にとる
            let k = (0..3).max_by_key(|k| plane.n[*k].abs()).unwrap_or(0);
            let edges = (0..3).map(|i| {
                let mut c = p[i];
                c[k] += 1;
                Plane::through(p[i], p[(i + 1) % 3], c).map(|e| b.plane(e.0)).ok_or(Error::Flat)
            }).collect::<Result<_>>()?;
            let on = Facing { plane: b.plane(plane), flip };
            let q = b.poly(on, Origin { part, face: i as u32 }, t.map(|v| at[v as usize]).into(), edges);
            b.polys.push(q);
        }
        if b.is_empty() {
            return Err(Error::Flat);
        }
        Ok(b)
    }

    /// つながった部分ごとに、外側から偶数番目なら外向き、奇数番目（空洞）なら内向きにそろえる
    fn orient(&mut self) -> Result<()> {
        // 頂点を共有する面を1つの部分とする
        let mut root: Vec<u32> = (0..self.verts.len() as u32).collect();
        // v の属する部分の代表の頂点（union-find）
        fn top(root: &mut [u32], mut v: u32) -> u32 {
            while root[v as usize] != v {
                root[v as usize] = root[root[v as usize] as usize];
                v = root[v as usize];
            }
            v
        }
        for p in &self.polys {
            for v in &p.verts[1..] {
                let (a, b) = (top(&mut root, p.verts[0]), top(&mut root, *v));
                root[a as usize] = b;
            }
        }
        let mut parts: HashMap<u32, Vec<Poly>> = HashMap::new();
        for p in std::mem::take(&mut self.polys) {
            parts.entry(top(&mut root, p.verts[0])).or_default().push(p);
        }
        let mut parts: Vec<Vec<Poly>> = parts.into_values().collect();
        parts.sort_by_key(|p| p[0].origin);
        for p in &mut parts {
            self.polys = std::mem::take(p);
            // 体積が負なら、面がすべて内側を向いている
            if self.volume() < 0.0 {
                self.polys = std::mem::take(&mut self.polys).into_iter().map(Poly::reversed).collect();
            }
            *p = std::mem::take(&mut self.polys);
        }
        if parts.len() > 1 {
            let mut trees: Vec<Tree> = parts.iter().map(|p| Tree::new(p.clone())).collect();
            let bounds: Vec<_> = parts.iter().map(|p| crate::body::extent(p)).collect();
            for i in 0..parts.len() {
                let q = parts[i][0].clone();
                // この部分を囲んでいる、ほかの部分の数
                let mut depth = 0;
                for j in (0..parts.len()).filter(|j| *j != i) {
                    if !apart((&q.lo, &q.hi), (&bounds[j].0, &bounds[j].1)) {
                        match trees[j].find(self, &q)? {
                            Found::Whole(Place::Inside) => depth += 1,
                            Found::Whole(Place::Outside) => {}
                            _ => return Err(Error::Tangled),
                        }
                    }
                }
                if depth % 2 == 1 {
                    parts[i] = std::mem::take(&mut parts[i]).into_iter().map(Poly::reversed).collect();
                }
            }
        }
        self.polys = parts.into_iter().flatten().collect();
        Ok(())
    }

    /// 表面が自分自身と交わらず、辺と頂点以外で触れないことを確かめる
    pub(crate) fn proper(&mut self) -> Result<()> {
        // x の小さい順に見て、x の範囲が重なるものだけを比べる
        let polys = std::mem::take(&mut self.polys);
        let mut order: Vec<usize> = (0..polys.len()).collect();
        order.sort_by(|a, b| polys[*a].lo[0].total_cmp(&polys[*b].lo[0]));
        let mut active: Vec<usize> = vec![];
        let mut ok = true;
        'all: for i in order {
            let p = &polys[i];
            active.retain(|j| polys[*j].hi[0] >= p.lo[0] - 1.0);
            for j in &active {
                let q = &polys[*j];
                if !apart((&p.lo, &p.hi), (&q.lo, &q.hi)) && self.collide(p, q)? {
                    ok = false;
                    break 'all;
                }
            }
            active.push(i);
        }
        self.polys = polys;
        if ok { Ok(()) } else { Err(Error::Tangled) }
    }

    /// どちらかの多角形の内部（縁を除く）にもう一方が触れるか
    fn collide(&mut self, p: &Poly, q: &Poly) -> Result<bool> {
        if p.on.plane == q.on.plane {
            // 凸の多角形は、どちらかの辺で分けられるときに限り、重ならない
            let parted = |a: &Poly, c: &Poly| a.edges.iter().any(|e| {
                let mut f = Facing { plane: *e, flip: false };
                f.flip = a.verts.iter().any(|v| self.side(f, *v) > 0);
                c.verts.iter().all(|v| self.side(f, *v) >= 0)
            });
            return Ok(!parted(p, q) && !parted(q, p));
        }
        let signs = |a: &Poly, on: Facing| -> Vec<i32> { a.verts.iter().map(|v| self.side(on, *v)).collect() };
        let (s, t) = (signs(p, q.on), signs(q, p.on));
        let away = |s: &[i32]| s.iter().all(|s| *s > 0) || s.iter().all(|s| *s < 0);
        let across = |s: &[i32]| s.contains(&1) && s.contains(&-1);
        if away(&s) || away(&t) || !across(&s) && !across(&t) {
            return Ok(false);
        }
        // 2枚の平面の交線の上で、それぞれが占める区間を比べる
        let line = Line::new(&self.planes[p.on.plane as usize], &self.planes[q.on.plane as usize]);
        let (a, b) = (self.span(p, &s, q.on.plane, &line)?, self.span(q, &t, p.on.plane, &line)?);
        let less = |x: u32, y: u32| line.order(&self.planes, &self.verts[x as usize], &self.verts[y as usize]) == Ordering::Less;
        // 交線を横切る方の区間（両端を除く）に、もう一方が触れるか
        Ok(less(a.0, b.1) && less(b.0, a.1))
    }

    /// 多角形が、平面 cut との交線の上で占める区間の両端の頂点
    fn span(&mut self, p: &Poly, s: &[i32], cut: u32, line: &Line) -> Result<(u32, u32)> {
        let mut on = vec![];
        for i in 0..s.len() {
            if s[i] == 0 {
                on.push(p.verts[i]);
            }
            if s[i] * s[(i + 1) % s.len()] < 0 {
                on.push(self.meet([p.on.plane, p.edges[i], cut])?);
            }
        }
        let order = |a: &&u32, b: &&u32| line.order(&self.planes, &self.verts[**a as usize], &self.verts[**b as usize]);
        match (on.iter().min_by(order), on.iter().max_by(order)) {
            (Some(a), Some(b)) => Ok((*a, *b)),
            _ => Err(Error::Open),
        }
    }

    /// 面の少ない立体について、へこみがないかを調べる
    pub(crate) fn find_convex(&mut self) {
        let mut used: Vec<u32> = self.polys.iter().flat_map(|p| p.verts.iter().copied()).collect();
        used.sort_unstable();
        used.dedup();
        self.convex = self.polys.len() * used.len() <= 10_000 && self.polys.iter().all(|p| used.iter().all(|v| self.side(p.on, *v) <= 0));
    }
}
