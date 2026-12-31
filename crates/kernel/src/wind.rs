//! 表面が重なったり交わったりする立体を、1つの正しい立体に直す。
//!
//! すべての面の平面で空間を分け、区画ごとに「表面が何重に囲んでいるか」（巻き数）を求める。
//! 1重以上に囲まれた所を内側とし、内側と外側の境になる面だけを残す。
//!
//! 面をはさんだ両側の巻き数の差は、そこにある面の枚数と向きで決まる。差だけを木の節に記録しておき、
//! 立体の外にある区画を 0 として、残りの値を決める。

use crate::body::{Body, Cut, Facing, Poly};
use crate::plane::Plane;
use crate::tree::{Cell, FEW, Found, cell_of, halve, join, largest};
use crate::{Error, Result};

/// 木の節。Leaf は、面のない区画。
enum Node {
    Leaf,
    Split {
        plane: u32,
        front: usize,
        back: usize,
        /// back の値に足すと、front の値と同じ基準になる数
        shift: i32,
        /// この平面の上にある面を重ならないように分けたものと、裏側へ抜けると増える巻き数
        polys: Vec<(Poly, i32)>,
    },
}

/// 空間を分けた木
struct Winding {
    nodes: Vec<Node>,
}

impl Body {
    /// 巻き数が1以上の所を内側として、表面を作り直す。すべての辺に、向きが逆の相手があること。
    pub(crate) fn resolve(&mut self) -> Result<()> {
        let polys = std::mem::take(&mut self.polys);
        if polys.is_empty() {
            return Ok(());
        }
        let cell = cell_of(&polys);
        let mut w = Winding { nodes: vec![] };
        let root = w.build(self, polys, Some(cell))?;
        // 立体の外にある長方形で、巻き数 0 の基準を決める
        let q = self.sheet(0, cell.0[0], cell)?;
        let base = -w.reach(self, q, root)?.1;
        let mut keep = vec![];
        w.collect(self, root, base, &mut keep)?;
        self.polys = keep;
        self.convex = false;
        Ok(())
    }
}

impl Winding {
    /// 面の集まりから節を作る
    fn build(&mut self, b: &mut Body, list: Vec<Poly>, cell: Option<Cell>) -> Result<usize> {
        let me = self.nodes.len();
        self.nodes.push(Node::Leaf);
        if list.is_empty() {
            return Ok(me);
        }
        let cut = cell.filter(|_| list.len() > FEW).and_then(|c| halve(&list, &c).map(|(k, v)| (k, v, c)));
        let plane = match cut {
            Some((k, v, _)) => b.plane(Plane::level(k, v)),
            None => largest(&list).ok_or(Error::Open)?,
        };
        let (mut flat, mut fore, mut rear) = (vec![], vec![], vec![]);
        for p in list {
            if p.on.plane == plane {
                flat.push(p);
                continue;
            }
            match b.split(&p, Facing { plane, flip: false })? {
                Cut::Inside => rear.push(p),
                Cut::Outside => fore.push(p),
                Cut::Both(i, o) => {
                    rear.push(i);
                    fore.push(o);
                }
            }
        }
        let polys = layered(b, flat)?;
        let side = |front: bool| cut.map(|(k, v, mut c)| {
            if front { c.0[k] = v } else { c.1[k] = v }
            c
        });
        let front = self.build(b, fore, side(true))?;
        let back = self.build(b, rear, side(false))?;

        // 平面の上の1か所で、表側と裏側の値を比べる。面があればその面の上、なければ範囲をふさぐ長方形の上で調べる。
        let (q, jump) = match (polys.first(), cut) {
            (Some((p, n)), _) => (p.clone(), *n),
            (None, Some((k, v, c))) => (b.sheet(k, v, c)?, 0),
            _ => return Err(Error::Open),
        };
        let (q, fv) = self.reach(b, q, front)?;
        let bv = self.reach(b, q, back)?.1;
        self.nodes[me] = Node::Split { plane, front, back, shift: fv + jump - bv, polys };
        Ok(me)
    }

    /// 多角形 q のどこか一部分と、そこの値。q は、節 at の範囲の縁か中にあること。
    fn reach(&self, b: &mut Body, mut q: Poly, mut at: usize) -> Result<(Poly, i32)> {
        let mut sum = 0;
        loop {
            let Node::Split { plane, front, back, shift, .. } = &self.nodes[at] else { return Ok((q, sum)) };
            if q.on.plane == *plane {
                return Err(Error::Open);
            }
            let side = match b.split(&q, Facing { plane: *plane, flip: false })? {
                Cut::Inside => false,
                Cut::Outside => true,
                Cut::Both(i, _) => {
                    q = i;
                    false
                }
            };
            if side {
                at = *front;
            } else {
                at = *back;
                sum += shift;
            }
        }
    }

    /// 多角形 q を値の違う部分に分ける
    fn find(&self, b: &mut Body, q: &Poly, mut at: usize, mut sum: i32) -> Result<Found<i32>> {
        loop {
            let Node::Split { plane, front, back, shift, .. } = &self.nodes[at] else { return Ok(Found::Whole(sum)) };
            if q.on.plane == *plane {
                return Err(Error::Open);
            }
            match b.split(q, Facing { plane: *plane, flip: false })? {
                Cut::Inside => (at, sum) = (*back, sum + shift),
                Cut::Outside => at = *front,
                Cut::Both(i, o) => {
                    let list = vec![(self.find(b, &i, *back, sum + shift)?, i), (self.find(b, &o, *front, sum)?, o)];
                    return Ok(join(list));
                }
            }
        }
    }

    /// 内側と外側の境になる面を集める。sum は、節 at の基準の値。
    fn collect(&self, b: &mut Body, at: usize, sum: i32, keep: &mut Vec<Poly>) -> Result<()> {
        let mut todo = vec![(at, sum)];
        while let Some((at, sum)) = todo.pop() {
            let Node::Split { front, back, shift, polys, .. } = &self.nodes[at] else { continue };
            todo.push((*front, sum));
            todo.push((*back, sum + shift));
            for (p, n) in polys.iter().filter(|p| p.1 != 0) {
                let mut parts = vec![];
                for (q, f) in self.find(b, p, *front, sum)?.parts(p) {
                    // 表側の値と枚数から、裏側の値も決まる。別に求めた値と合わなければ、閉じていない。
                    for (q, g) in self.find(b, &q, *back, sum + shift)?.parts(&q) {
                        if g != f + n {
                            return Err(Error::Open);
                        }
                        parts.push((q, (f > 0) != (g > 0), g > 0));
                    }
                }
                let whole = parts.iter().all(|q| q.1 == parts[0].1 && q.2 == parts[0].2);
                let list = if whole { vec![(p.clone(), parts[0].1, parts[0].2)] } else { parts };
                // 内側が裏なら、外側は平面の表
                keep.extend(list.into_iter().filter(|q| q.1).map(|(q, _, solid)| if q.on.flip == solid { q.reversed() } else { q }));
            }
        }
        Ok(())
    }
}

/// 同じ平面にある面を、重ならないように分ける。2つ目の値は、平面の表から裏へ抜けると増える巻き数。
fn layered(b: &mut Body, list: Vec<Poly>) -> Result<Vec<(Poly, i32)>> {
    let mut out: Vec<(Poly, i32)> = vec![];
    for o in list {
        let n = if o.on.flip { -1 } else { 1 };
        let mut rest = vec![o];
        let mut next = vec![];
        for (p, m) in out {
            let mut under = vec![p.clone()];
            let mut left = vec![];
            for q in rest {
                let (free, Some(hit)) = b.carve(&q, &p)? else {
                    left.push(q);
                    continue;
                };
                left.extend(free);
                let mut later = vec![];
                for u in under {
                    match b.carve(&u, &hit)? {
                        (_, None) => later.push(u),
                        (free, _) => later.extend(free),
                    }
                }
                under = later;
                next.push((hit, m + n));
            }
            next.extend(under.into_iter().map(|p| (p, m)));
            rest = left;
        }
        next.extend(rest.into_iter().map(|q| (q, n)));
        out = next;
    }
    Ok(out)
}
