//! 立体の足し引き。
//!
//! 1. 元の立体の面を、相手の内側、外側、重なりに分ける
//! 2. 相手の面を、元の立体の内側と外側に分ける
//! 3. 演算の種類に応じて残す。重なった面は、向きが同じか逆かで扱いを決める
//!
//! どちらも BSP木（tree.rs）で調べる。相手が面の少ない凸の立体なら、1 は相手の面で順に切るだけで済み、
//! 2 の木を作る範囲も相手の内側だけでよい。壁に窓をいくつあけても、1つあたりの手間は、
//! その窓に掛かる面の数で決まる。

use crate::Result;
use crate::body::{Body, Cut, Facing, Poly, apart};
use crate::tree::{FEW, Found, Place, Tree};

/// 足し引きの種類
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Op {
    /// 元の立体から相手を引く
    Subtract,
    /// 重なる部分
    Intersect,
    /// 2つを1つにする
    Union,
}

impl Op {
    /// 元の立体の面のうち、相手から見てこの位置にあるものを残すか。
    /// Flush は相手の面と重なっている部分で、true なら同じ向き、false なら逆向き。
    /// 引くときの Flush(false) は、相手が外側から接しているだけの面なので、削らずに残す。
    fn keeps(self, p: Place) -> bool {
        match self {
            Op::Subtract => matches!(p, Place::Outside | Place::Flush(false)),
            Op::Intersect => matches!(p, Place::Inside | Place::Flush(true)),
            Op::Union => matches!(p, Place::Outside | Place::Flush(true)),
        }
    }
}

/// 相手の面がこれより多ければ、凸でも木で調べる
const SIMPLE: usize = 64;

impl Body {
    /// tools をすべて引く
    pub fn subtract(&self, tools: &[Body]) -> Result<Body> {
        let mut b = self.clone();
        for t in tools {
            b.apply(t, Op::Subtract, true)?;
        }
        b.compact();
        Ok(b)
    }

    /// 立体 tool との演算。面が重なる部分では、元の立体の面の由来を残す。
    pub fn combine(&self, tool: &Body, op: Op) -> Result<Body> {
        self.combine_by(tool, op, true)
    }

    /// clip が偽なら、相手が凸でも一般の方法で計算する（テストで照らし合わせるため）
    pub(crate) fn combine_by(&self, tool: &Body, op: Op, clip: bool) -> Result<Body> {
        let mut b = self.clone();
        b.apply(tool, op, clip)?;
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

    /// tool との足し引きを、自分の面に反映する。両方の面を相手の内側・外側・表面の上に分け、op に応じて残す面を選ぶ。
    /// clip が true で tool が単純な凸の立体なら、木を作らずに平面で順に切る速い方法を使う。
    fn apply(&mut self, tool: &Body, op: Op, clip: bool) -> Result<()> {
        let (lo, hi) = tool.extent();
        let (slo, shi) = self.extent();
        let far = self.is_empty() || tool.is_empty() || apart((&lo, &hi), (&slo, &shi));
        if far && op == Op::Subtract {
            return Ok(());
        }
        let clip = clip && tool.convex && tool.polys.len() <= SIMPLE;
        let convex = op == Op::Intersect && self.convex && tool.convex;
        let tool = self.import(tool);
        let old = std::mem::take(&mut self.polys);
        let mut keep = vec![];

        // 1. 元の立体の面。範囲が離れている面は、調べなくても外側にあると分かる。
        let (near, away): (Vec<Poly>, Vec<Poly>) = old.into_iter().partition(|p| !far && !apart((&p.lo, &p.hi), (&lo, &hi)));
        let mut within = vec![];
        if clip {
            within = self.clip(&near, &tool, op, &mut keep)?;
        } else if !near.is_empty() {
            let mut tree = Tree::new(tool.clone());
            for p in &near {
                match tree.find(self, p)? {
                    Found::Whole(w) => keep.extend(op.keeps(w).then(|| p.clone())),
                    Found::Parts(v) => keep.extend(v.into_iter().filter(|q| op.keeps(q.1)).map(|q| q.0)),
                }
            }
        }

        // 2. 相手の面。重なる部分は、元の立体の面の方を残してあるので捨てる。
        let want = if op == Op::Union { Place::Outside } else { Place::Inside };
        let mut add = vec![];
        if far {
            add = if op == Op::Union { tool } else { vec![] };
        } else {
            // 相手の内側に面が少しだけあれば、それだけで調べられる。1つもないか多いときは、立体全体の木を使う。
            let few = (1..=FEW).contains(&within.len());
            let mut tree = Tree::new(if few { within } else { near.iter().chain(&away).cloned().collect() });
            for p in tool {
                if apart((&p.lo, &p.hi), (&slo, &shi)) {
                    add.extend((want == Place::Outside).then_some(p));
                    continue;
                }
                match tree.find(self, &p)? {
                    Found::Whole(w) => add.extend((w == want).then_some(p)),
                    Found::Parts(v) => add.extend(v.into_iter().filter(|q| q.1 == want).map(|q| q.0)),
                }
            }
        }

        // 3. 残した面を合わせる
        if op != Op::Intersect {
            keep.extend(away);
        }
        // 引くときは、相手の面が穴の内側の面になる。外を向く側が逆になるので、裏返して加える。
        keep.extend(add.into_iter().map(|p| if op == Op::Subtract { p.reversed() } else { p }));
        self.convex = convex;
        self.polys = keep;
        Ok(())
    }

    /// 凸の相手の面で順に切り、残す部分を keep に入れる。相手の内側に入った部分を返す。
    ///
    /// 凸の立体の内側とは、すべての面の内側にある範囲のこと。そこで、面 p を相手の面の平面で1枚ずつ切り、
    /// 外側に出た部分を out に移しながら、残り rest を次の平面で切る。最後まで残った rest が、相手の内側に入る。
    fn clip(&mut self, near: &[Poly], tool: &[Poly], op: Op, keep: &mut Vec<Poly>) -> Result<Vec<Poly>> {
        let mut sides: Vec<Facing> = tool.iter().map(|p| p.on).collect();
        sides.sort_unstable();
        sides.dedup();
        let mut within = vec![];
        'next: for p in near {
            let mut out = vec![];
            let mut rest = p.clone();
            let mut place = Place::Inside;
            for f in &sides {
                if rest.on.plane == f.plane {
                    place = Place::Flush(rest.on.flip == f.flip);
                    continue;
                }
                match self.split(&rest, *f)? {
                    Cut::Inside => {}
                    Cut::Outside => {
                        // 1枚でも、その外側に rest がすべて出たら、p は相手の内側に入っていない。
                        // それまでに切った部分は使わず、元の面のまま残す。
                        keep.extend(op.keeps(Place::Outside).then(|| p.clone()));
                        continue 'next;
                    }
                    Cut::Both(i, o) => {
                        rest = i;
                        out.push(o);
                    }
                }
            }
            // 内側と外側の両方を残すなら、切った面ではなく、元の面を残して、面の数を増やさない
            match (op.keeps(Place::Outside), op.keeps(place)) {
                (true, true) => keep.push(p.clone()),
                (true, false) => keep.extend(out),
                (false, true) => keep.push(rest.clone()),
                _ => {}
            }
            within.push(rest);
        }
        Ok(within)
    }
}
