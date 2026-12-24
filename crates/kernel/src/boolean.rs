//! 立体の足し引き。2つ目の立体（相手）は凸に限る。
//!
//! 1. 元の立体の面を、相手の面で順に切り、相手の内側と外側に分ける
//! 2. 相手の内側に入った面だけで BSP木を作り、相手の面が元の立体の内側か外側かを調べる
//! 3. 演算の種類に応じて残す。重なった面は、向きが同じか逆かで扱いを決める
//!
//! 相手が凸なので、木を作る範囲は相手の内側だけでよい。壁に窓をいくつあけても、
//! 1つあたりの手間は、その窓に掛かる面の数で決まる。

use crate::body::{Body, Facing, Poly, apart};
use crate::{Error, Result};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Op {
    /// 元の立体から相手を引く
    Subtract,
    /// 重なる部分
    Intersect,
    /// 2つを1つにする
    Union,
}

const INSIDE: usize = usize::MAX;
const OUTSIDE: usize = usize::MAX - 1;

struct Node {
    plane: u32,
    /// 平面の表側と裏側。節の番号か、INSIDE、OUTSIDE。
    front: usize,
    back: usize,
    /// この平面の上にある面
    polys: Vec<Poly>,
}

impl Body {
    /// tools をすべて引く
    pub fn subtract(&self, tools: &[Body]) -> Result<Body> {
        let mut b = self.clone();
        for t in tools {
            b.apply(t, Op::Subtract)?;
        }
        b.compact();
        Ok(b)
    }

    /// 凸の立体 tool との演算
    pub fn combine(&self, tool: &Body, op: Op) -> Result<Body> {
        let mut b = self.clone();
        b.apply(tool, op)?;
        b.compact();
        Ok(b)
    }

    /// 別の立体の面を、このデータの番号に直して取り込む
    fn import(&mut self, tool: &Body) -> Vec<Poly> {
        let plane: Vec<u32> = tool.planes.iter().map(|p| self.plane(*p)).collect();
        let base = self.verts.len() as u32;
        self.verts.extend(tool.verts.iter().cloned().map(|mut v| {
            v.planes = v.planes.map(|i| plane[i as usize]);
            v
        }));
        tool.polys.iter().cloned().map(|mut p| {
            p.on.plane = plane[p.on.plane as usize];
            p.edges.iter_mut().for_each(|e| *e = plane[*e as usize]);
            p.verts.iter_mut().for_each(|v| *v += base);
            p
        }).collect()
    }

    fn apply(&mut self, tool: &Body, op: Op) -> Result<()> {
        if !tool.convex {
            return Err(Error::NotConvex);
        }
        let (lo, hi) = tool.extent();
        let (slo, shi) = self.extent();
        let far = self.is_empty() || apart((&lo, &hi), (&slo, &shi));
        if far && op == Op::Subtract {
            return Ok(());
        }
        let tool = self.import(tool);
        let mut sides: Vec<Facing> = tool.iter().map(|p| p.on).collect();
        sides.sort_unstable();
        sides.dedup();

        // 1. 元の立体の面を、相手の内側と外側に分ける
        let old = std::mem::take(&mut self.polys);
        let mut keep = vec![];
        let mut within = vec![];
        for p in &old {
            if apart((&p.lo, &p.hi), (&lo, &hi)) {
                if op != Op::Intersect {
                    keep.push(p.clone());
                }
                continue;
            }
            let mut out = vec![];
            let mut rest = Some(p.clone());
            // 相手の面と重なるとき、向きが同じなら Some(true)
            let mut flush = None;
            for f in &sides {
                let Some(q) = rest.take() else { break };
                if q.on.plane == f.plane {
                    flush = Some(q.on.flip == f.flip);
                    rest = Some(q);
                    continue;
                }
                let (a, b) = self.split(&q, *f)?;
                rest = a;
                out.extend(b);
            }
            let whole = match (op, flush) {
                (Op::Subtract, Some(false)) | (Op::Union, Some(true)) => true,
                (Op::Subtract | Op::Union, _) => rest.is_none(),
                _ => false,
            };
            match op {
                _ if whole => keep.push(p.clone()),
                Op::Intersect if flush != Some(false) => keep.extend(rest.clone()),
                Op::Intersect => {}
                _ => keep.extend(out),
            }
            within.extend(rest);
        }

        // 2. 相手の面を、元の立体の内側と外側に分ける
        let (mut inner, mut outer) = (vec![], vec![]);
        if far {
            outer = tool;
        } else {
            // 相手の内側に面が1つもなければ、全体が内側か外側のどちらか。元の立体全体の木で調べる。
            let tree = self.tree(if within.is_empty() { old } else { within })?;
            for p in tool {
                let (i, o) = self.locate(p, &tree)?;
                inner.extend(i);
                outer.extend(o);
            }
        }

        // 3. 演算の種類に応じて残す
        match op {
            Op::Subtract => keep.extend(inner.into_iter().map(Poly::reversed)),
            Op::Intersect => keep.extend(inner),
            Op::Union => keep.extend(outer),
        }
        self.convex &= op == Op::Intersect;
        self.polys = keep;
        Ok(())
    }

    fn tree(&mut self, polys: Vec<Poly>) -> Result<Vec<Node>> {
        let mut nodes: Vec<Node> = vec![];
        // 面の一覧と、つなぐ先（親の番号と、表側か）
        let mut todo = vec![(polys, None::<(usize, bool)>)];
        while let Some((list, parent)) = todo.pop() {
            // 大きな面から使うと、切り分ける回数が減る
            let size = |p: &Poly| (0..3).map(|k| (p.hi[k] - p.lo[k]).powi(2)).sum::<f64>();
            let Some(first) = list.iter().max_by(|a, b| size(a).total_cmp(&size(b))) else { continue };
            let plane = first.on.plane;
            let me = nodes.len();
            if let Some((p, front)) = parent {
                if front { nodes[p].front = me } else { nodes[p].back = me }
            }
            let (front, back) = if first.on.flip { (INSIDE, OUTSIDE) } else { (OUTSIDE, INSIDE) };
            nodes.push(Node { plane, front, back, polys: vec![] });
            let (mut fore, mut rear) = (vec![], vec![]);
            for p in list {
                if p.on.plane == plane {
                    nodes[me].polys.push(p);
                } else {
                    let (b, f) = self.split(&p, Facing { plane, flip: false })?;
                    rear.extend(b);
                    fore.extend(f);
                }
            }
            todo.push((fore, Some((me, true))));
            todo.push((rear, Some((me, false))));
        }
        Ok(nodes)
    }

    /// 相手の面を、元の立体の内側と外側に分ける。元の立体の面と重なる部分は、どちらにも入れない。
    fn locate(&mut self, p: Poly, tree: &[Node]) -> Result<(Vec<Poly>, Vec<Poly>)> {
        let (mut inner, mut outer) = (vec![], vec![]);
        let mut lost = false;
        let mut todo = vec![(p.clone(), 0)];
        while let Some((q, at)) = todo.pop() {
            let node = match at {
                INSIDE => {
                    inner.push(q);
                    continue;
                }
                OUTSIDE => {
                    outer.push(q);
                    continue;
                }
                i => &tree[i],
            };
            if q.on.plane != node.plane {
                let (b, f) = self.split(&q, Facing { plane: node.plane, flip: false })?;
                todo.extend(b.map(|b| (b, node.back)));
                todo.extend(f.map(|f| (f, node.front)));
                continue;
            }
            let mut left = vec![q];
            for o in &node.polys {
                let mut next = vec![];
                for q in left {
                    let (out, hit) = self.carve(&q, o)?;
                    lost |= hit;
                    next.extend(out);
                }
                left = next;
            }
            // 重ならなかった部分は、相手の内側にあたる側（面の裏）で調べる
            todo.extend(left.into_iter().map(|q| {
                let side = if q.on.flip { node.front } else { node.back };
                (q, side)
            }));
        }
        // 全体がどちらか一方なら、切り分ける前の形に戻す
        if !lost && outer.is_empty() {
            inner = vec![p];
        } else if !lost && inner.is_empty() {
            outer = vec![p];
        }
        Ok((inner, outer))
    }

    /// 同じ平面にある q から、o と重なる部分を取り除く。2つ目の値は、重なりがあったか。
    fn carve(&mut self, q: &Poly, o: &Poly) -> Result<(Vec<Poly>, bool)> {
        if apart((&q.lo, &q.hi), (&o.lo, &o.hi)) {
            return Ok((vec![q.clone()], false));
        }
        let mut out = vec![];
        let mut rest = q.clone();
        for e in &o.edges {
            // o のある側を内側とする
            let mut f = Facing { plane: *e, flip: false };
            f.flip = o.verts.iter().any(|v| self.side(f, *v) > 0);
            let (a, b) = self.split(&rest, f)?;
            out.extend(b);
            let Some(a) = a else { return Ok((vec![q.clone()], false)) };
            rest = a;
        }
        Ok((out, true))
    }
}
