//! 立体の内側と外側を調べるための、空間を二分していく木（BSP木）。
//!
//! 面の数が多いうちは座標軸に垂直な平面で空間を半分ずつに分け、少なくなったら面そのものの平面で分ける。
//! 節は、調べる多角形がその範囲に入ったときに初めて分ける。大きな立体でも、関係のある部分だけを計算すればよい。

use crate::body::{Body, Cut, Facing, Origin, Poly, apart};
use crate::plane::Plane;
use crate::{Error, Point, Result};

/// 立体から見た多角形の位置
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Place {
    Inside,
    Outside,
    /// 立体の面と重なる。外側の向きが同じなら真。
    Flush(bool),
}

/// 直方体の範囲（座標の整数）
pub(crate) type Cell = (Point, Point);

/// 木の節
enum Node {
    Leaf(Place),
    /// まだ分けていない面の集まり。範囲は、面の平面で分けた後は持たない。
    Pending(Vec<Poly>, Option<Cell>),
    /// 面のない範囲。内側か外側かは、境の平面 plane をはさんだ隣の節から決める。
    Empty { beside: usize, axis: usize, at: i64, cell: Cell },
    Split {
        plane: u32,
        /// 平面の表側と裏側の節
        front: usize,
        back: usize,
        /// この平面の上にある面
        polys: Vec<Poly>,
    },
}

/// 1つの多角形を調べた結果
pub(crate) enum Found<P> {
    Whole(P),
    Parts(Vec<(Poly, P)>),
}

impl<P> Found<P> {
    /// 調べた多角形 q の、部分ごとの答え
    pub fn parts(self, q: &Poly) -> Vec<(Poly, P)> {
        match self {
            Found::Whole(p) => vec![(q.clone(), p)],
            Found::Parts(v) => v,
        }
    }
}

/// 立体1つ分の木。根は nodes[0]。
pub(crate) struct Tree {
    nodes: Vec<Node>,
}

/// 面がこれより多ければ、座標軸に垂直な平面で分ける
pub(crate) const FEW: usize = 12;

impl Tree {
    /// polys は、閉じた立体の表面。面が FEW 以下なら、それを凸の範囲で切り取ったものでもよく、
    /// その場合に調べられるのは範囲の中だけ。
    pub fn new(polys: Vec<Poly>) -> Tree {
        if polys.is_empty() {
            return Tree { nodes: vec![Node::Leaf(Place::Outside)] };
        }
        let cell = cell_of(&polys);
        Tree { nodes: vec![Node::Pending(polys, Some(cell))] }
    }

    /// 多角形 q が立体のどこにあるか。q の頂点と平面は b のもの。
    pub fn find(&mut self, b: &mut Body, q: &Poly) -> Result<Found<Place>> {
        self.descend(b, q, 0)
    }

    /// 節 at から下へ、平面のどちら側にあるかをたどる。平面をまたぐ多角形は2つに切り、それぞれを調べる。
    fn descend(&mut self, b: &mut Body, q: &Poly, mut at: usize) -> Result<Found<Place>> {
        loop {
            self.open(b, at)?;
            let (plane, front, back) = match &self.nodes[at] {
                Node::Leaf(p) => return Ok(Found::Whole(*p)),
                Node::Split { plane, front, back, .. } => (*plane, *front, *back),
                _ => return Err(Error::Open),
            };
            if q.on.plane == plane {
                return self.along(b, q, at);
            }
            match b.split(q, Facing { plane, flip: false })? {
                Cut::Inside => at = back,
                Cut::Outside => at = front,
                Cut::Both(i, o) => {
                    let list = [(self.descend(b, &i, back)?, i), (self.descend(b, &o, front)?, o)];
                    return Ok(join(list.into()));
                }
            }
        }
    }

    /// 節の平面の上にある多角形を、重なる部分とそれ以外に分ける
    fn along(&mut self, b: &mut Body, q: &Poly, at: usize) -> Result<Found<Place>> {
        let Node::Split { polys, front, back, .. } = &mut self.nodes[at] else { return Err(Error::Open) };
        // 重ならない部分は、立体の表面が通らないので、平面のどちら側で調べても答えは同じ
        let side = if q.on.flip { *front } else { *back };
        let on = std::mem::take(polys);
        let mut found = vec![];
        let mut rest = vec![q.clone()];
        for o in &on {
            let mut next = vec![];
            for q in rest {
                match b.carve(&q, o)? {
                    (_, None) => next.push(q),
                    (out, Some(hit)) => {
                        next.extend(out);
                        found.push((Found::Whole(Place::Flush(hit.on.flip == o.on.flip)), hit));
                    }
                }
            }
            rest = next;
        }
        if let Node::Split { polys, .. } = &mut self.nodes[at] {
            *polys = on;
        }
        for q in rest {
            found.push((self.descend(b, &q, side)?, q));
        }
        Ok(join(found))
    }

    /// 節を、葉か、分けた状態にする
    fn open(&mut self, b: &mut Body, at: usize) -> Result<()> {
        match &mut self.nodes[at] {
            Node::Leaf(_) | Node::Split { .. } => Ok(()),
            Node::Pending(polys, cell) => {
                let (polys, cell) = (std::mem::take(polys), *cell);
                self.expand(b, at, polys, cell)
            }
            Node::Empty { beside, axis, at: v, cell } => {
                let (beside, q) = (*beside, b.sheet(*axis, *v, *cell)?);
                let place = self.label(b, q, beside)?;
                self.nodes[at] = Node::Leaf(place);
                Ok(())
            }
        }
    }

    /// 節 at の範囲の縁にある多角形 q の、どこか一部分の答え
    fn label(&mut self, b: &mut Body, mut q: Poly, mut at: usize) -> Result<Place> {
        loop {
            self.open(b, at)?;
            let (plane, front, back) = match &self.nodes[at] {
                Node::Leaf(p) => return Ok(*p),
                Node::Split { plane, front, back, .. } if *plane != q.on.plane => (*plane, *front, *back),
                _ => return Err(Error::Open),
            };
            at = match b.split(&q, Facing { plane, flip: false })? {
                Cut::Inside => back,
                Cut::Outside => front,
                Cut::Both(i, _) => {
                    q = i;
                    back
                }
            };
        }
    }

    /// 節 at に入っている面 list を、1枚の平面の表側と裏側に分ける。
    /// 面が多い間は座標軸に垂直な平面で範囲を半分にし、少なくなったら、いちばん大きい面の平面を使う。
    fn expand(&mut self, b: &mut Body, at: usize, list: Vec<Poly>, cell: Option<Cell>) -> Result<()> {
        let cut = cell.filter(|_| list.len() > FEW).and_then(|c| halve(&list, &c).map(|(k, v)| (k, v, c)));
        let plane = match cut {
            Some((k, v, _)) => b.plane(Plane::level(k, v)),
            None => largest(&list).ok_or(Error::Open)?,
        };
        let (mut polys, mut fore, mut rear) = (vec![], vec![], vec![]);
        for p in list {
            if p.on.plane == plane {
                polys.push(p);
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
        // 平面の上の面から、表側と裏側が立体の内か外かが分かる
        let known = polys.first().map(|p: &Poly| if p.on.flip { [Place::Inside, Place::Outside] } else { [Place::Outside, Place::Inside] });
        let base = self.nodes.len();
        for (i, polys) in [fore, rear].into_iter().enumerate() {
            let cell = cut.map(|(k, v, mut c)| {
                if i == 0 { c.0[k] = v } else { c.1[k] = v }
                c
            });
            self.nodes.push(match (known, cut) {
                _ if !polys.is_empty() => Node::Pending(polys, cell),
                (Some(p), _) => Node::Leaf(p[i]),
                (None, Some((axis, at, cell))) => Node::Empty { beside: base + 1 - i, axis, at, cell },
                _ => return Err(Error::Open),
            });
        }
        self.nodes[at] = Node::Split { plane, front: base, back: base + 1, polys };
        Ok(())
    }
}

/// 部分ごとの答えがすべて同じなら、分ける前の1枚として返す
pub(crate) fn join<P: Copy + PartialEq>(list: Vec<(Found<P>, Poly)>) -> Found<P> {
    // Rust の文法：if let … && 条件 は、パターンに合い、さらに条件も満たすときだけ中へ進む。パターンで取り出した p は、後ろの条件でも使える。
    if let Some((Found::Whole(p), _)) = list.first()
        && list.iter().all(|f| matches!(&f.0, Found::Whole(q) if q == p))
    {
        return Found::Whole(*p);
    }
    Found::Parts(list.into_iter().flat_map(|(f, q)| match f {
        Found::Whole(p) => vec![(q, p)],
        Found::Parts(v) => v,
    }).collect())
}

/// 面の集まりを囲む、少し大きい直方体
pub(crate) fn cell_of(polys: &[Poly]) -> Cell {
    let (lo, hi) = crate::body::extent(polys);
    (lo.map(|v| v.floor() as i64 - 1), hi.map(|v| v.ceil() as i64 + 1))
}

/// 最も大きな面の平面。大きな面から使うと、切り分ける回数が減る。
pub(crate) fn largest(list: &[Poly]) -> Option<u32> {
    let size = |p: &Poly| (0..3).map(|k| (p.hi[k] - p.lo[k]).powi(2)).sum::<f64>();
    list.iter().max_by(|a, b| size(a).total_cmp(&size(b))).map(|p| p.on.plane)
}

/// 面をなるべく半分ずつに分ける、座標軸とその値。どの向きでもあまり減らなければ None。
pub(crate) fn halve(list: &[Poly], cell: &Cell) -> Option<(usize, i64)> {
    let mut mid: Vec<f64> = Vec::with_capacity(list.len());
    let best = (0..3).filter(|k| cell.1[*k] - cell.0[*k] >= 2).map(|k| {
        mid.clear();
        mid.extend(list.iter().map(|p| (p.lo[k] + p.hi[k]) / 2.0));
        let half = mid.len() / 2;
        let v = (mid.select_nth_unstable_by(half, f64::total_cmp).1.round() as i64).clamp(cell.0[k] + 1, cell.1[k] - 1);
        let below = list.iter().filter(|p| p.lo[k] < v as f64).count();
        let above = list.iter().filter(|p| p.hi[k] > v as f64).count();
        (below.max(above) * 2 + below + above, below.max(above), k, v)
    }).min()?;
    (best.1 * 4 <= list.len() * 3).then_some((best.2, best.3))
}

impl Body {
    /// 座標軸 axis に垂直で、範囲 cell をふさぐ長方形
    pub(crate) fn sheet(&mut self, axis: usize, at: i64, cell: Cell) -> Result<Poly> {
        let on = Facing { plane: self.plane(Plane::level(axis, at)), flip: false };
        let [u, v] = [(axis + 1) % 3, (axis + 2) % 3].map(|k| [cell.0[k], cell.1[k]].map(|c| self.plane(Plane::level(k, c))));
        self.quad(on, u, v)
    }

    /// 平面 on の上で、2組の平面 u, v に囲まれた四角形。
    /// 頂点の並びは、on の法線の、u と v に平行でない成分が正なら反時計回り。
    pub(crate) fn quad(&mut self, on: Facing, u: [u32; 2], v: [u32; 2]) -> Result<Poly> {
        let verts = [[u[0], v[0]], [u[1], v[0]], [u[1], v[1]], [u[0], v[1]]].map(|[x, y]| self.meet([on.plane, x, y]));
        let verts = verts.into_iter().collect::<Result<Vec<_>>>()?;
        Ok(self.poly(on, Origin { part: 0, face: 0 }, verts, vec![v[0], u[1], v[1], u[0]]))
    }

    /// 同じ平面にある q を、o と重ならない部分と、重なる部分に分ける
    pub(crate) fn carve(&mut self, q: &Poly, o: &Poly) -> Result<(Vec<Poly>, Option<Poly>)> {
        if apart((&q.lo, &q.hi), (&o.lo, &o.hi)) {
            return Ok((vec![], None));
        }
        let mut out = vec![];
        let mut rest = q.clone();
        for e in &o.edges {
            // o のある側を内側とする
            let mut f = Facing { plane: *e, flip: false };
            f.flip = o.verts.iter().any(|v| self.side(f, *v) > 0);
            match self.split(&rest, f)? {
                Cut::Inside => {}
                Cut::Outside => return Ok((vec![], None)),
                Cut::Both(i, o) => {
                    rest = i;
                    out.push(o);
                }
            }
        }
        Ok((out, Some(rest)))
    }
}
