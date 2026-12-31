//! 立体のデータ。凸の多角形の集まりとして持ち、面にまとめるのは shell.rs で行う。

use crate::plane::{Meet, Plane};
use crate::{Error, Result, UNIT};
use std::collections::HashMap;

/// 面の由来。足し引きした後も、仕上げの色や数量を元の面から調べられる。
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct Origin {
    /// 立体を作るときに渡した番号
    pub part: u32,
    /// その立体の中での面の番号
    pub face: u32,
}

/// 平面の番号と向き。flip が真なら、外側は平面の裏。
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub(crate) struct Facing {
    pub plane: u32,
    pub flip: bool,
}

/// 頂点。平面3枚の交点として正確に決まり、pos はそれを f64 に直した近似の位置（大まかな判定に使う）。
#[derive(Clone, Debug)]
pub(crate) struct Vert {
    pub at: Meet,
    pub pos: [f64; 3],
    pub planes: [u32; 3],
}

/// 凸の多角形。外から見て反時計回り。
#[derive(Clone, Debug)]
pub(crate) struct Poly {
    pub on: Facing,
    pub origin: Origin,
    pub verts: Vec<u32>,
    /// edges[i] は、verts[i] から次の頂点までの辺を通る、もう1枚の平面
    pub edges: Vec<u32>,
    pub lo: [f64; 3],
    pub hi: [f64; 3],
}

impl Poly {
    /// 裏返す
    pub fn reversed(mut self) -> Poly {
        self.on.flip = !self.on.flip;
        self.verts.reverse();
        self.edges.reverse();
        self.edges.rotate_left(1);
        self
    }
}

/// 平面で切った結果
#[allow(clippy::large_enum_variant)]
pub(crate) enum Cut {
    /// 全体が内側（縁に触れる場合も含む）
    Inside,
    /// 全体が外側
    Outside,
    /// 内側の部分と外側の部分
    Both(Poly, Poly),
}

/// 平面だけで囲まれた立体
#[derive(Clone, Debug, Default)]
pub struct Body {
    pub(crate) planes: Vec<Plane>,
    pub(crate) index: HashMap<Plane, u32>,
    pub(crate) verts: Vec<Vert>,
    pub(crate) polys: Vec<Poly>,
    pub(crate) convex: bool,
}

/// 外接直方体を比べるときの余裕。f64 に直したときの誤差より十分に大きい。
const MARGIN: f64 = 1e-3;

pub(crate) fn apart(a: (&[f64; 3], &[f64; 3]), b: (&[f64; 3], &[f64; 3])) -> bool {
    (0..3).any(|k| a.0[k] > b.1[k] + MARGIN || b.0[k] > a.1[k] + MARGIN)
}

pub(crate) fn extent(polys: &[Poly]) -> ([f64; 3], [f64; 3]) {
    polys.iter().fold(([f64::MAX; 3], [f64::MIN; 3]), |(lo, hi), p| {
        (std::array::from_fn(|k| lo[k].min(p.lo[k])), std::array::from_fn(|k| hi[k].max(p.hi[k])))
    })
}

impl Body {
    pub(crate) fn plane(&mut self, p: Plane) -> u32 {
        *self.index.entry(p).or_insert_with(|| {
            self.planes.push(p);
            self.planes.len() as u32 - 1
        })
    }

    pub(crate) fn meet(&mut self, planes: [u32; 3]) -> Result<u32> {
        let v = self.vert(planes)?;
        self.verts.push(v);
        Ok(self.verts.len() as u32 - 1)
    }

    /// 平面3枚の交点
    pub(crate) fn vert(&self, planes: [u32; 3]) -> Result<Vert> {
        let [a, b, c] = planes.map(|i| &self.planes[i as usize]);
        let at = Meet::new(a, b, c).ok_or(Error::Flat)?;
        Ok(Vert { at, pos: at.to_f64(), planes })
    }

    /// 頂点が、面 f の外側なら 1、内側なら −1、真上なら 0
    #[inline]
    pub(crate) fn side(&self, f: Facing, v: u32) -> i32 {
        let (v, p) = (&self.verts[v as usize], &self.planes[f.plane as usize]);
        // f64 の誤差より明らかに離れていれば、整数で計算しなくても符号が決まる
        let t = [v.pos[0] * p.n[0] as f64, v.pos[1] * p.n[1] as f64, v.pos[2] * p.n[2] as f64, p.d as f64];
        let sum = t[0] + t[1] + t[2] + t[3];
        let s = if sum.abs() > 1e-14 * (t[0].abs() + t[1].abs() + t[2].abs() + t[3].abs()) {
            if sum > 0.0 { 1 } else { -1 }
        } else {
            v.at.side(p)
        };
        if f.flip { -s } else { s }
    }

    /// 頂点と辺の平面から多角形を作る。外接直方体もここで求める。
    pub(crate) fn poly(&self, on: Facing, origin: Origin, verts: Vec<u32>, edges: Vec<u32>) -> Poly {
        let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
        for v in &verts {
            let p = self.verts[*v as usize].pos;
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        Poly { on, origin, verts, edges, lo, hi }
    }

    /// 多角形を面 h で切り、内側と外側に分ける。h は多角形と同じ平面ではないこと。
    pub(crate) fn split(&mut self, p: &Poly, h: Facing) -> Result<Cut> {
        let n = p.verts.len();
        let s: Vec<i32> = p.verts.iter().map(|v| self.side(h, *v)).collect();
        if s.iter().all(|s| *s <= 0) {
            return Ok(Cut::Inside);
        }
        if s.iter().all(|s| *s >= 0) {
            return Ok(Cut::Outside);
        }
        let mut part = [(vec![], vec![]), (vec![], vec![])];
        for i in 0..n {
            let (a, b, e) = (s[i], s[(i + 1) % n], p.edges[i]);
            let cross = if a * b < 0 { Some(self.meet([p.on.plane, e, h.plane])?) } else { None };
            for (k, sign) in [-1, 1].into_iter().enumerate() {
                let (verts, edges) = &mut part[k];
                if a * sign >= 0 {
                    verts.push(p.verts[i]);
                    edges.push(if a == 0 && b * sign < 0 { h.plane } else { e });
                }
                if let Some(c) = cross {
                    verts.push(c);
                    edges.push(if a * sign > 0 { h.plane } else { e });
                }
            }
        }
        let [inside, outside] = part.map(|(v, e)| self.poly(p.on, p.origin, v, e));
        Ok(Cut::Both(inside, outside))
    }

    /// 使っていない平面と頂点を捨てる
    pub(crate) fn compact(&mut self) {
        let old = std::mem::take(self);
        self.convex = old.convex;
        let mut plane = vec![u32::MAX; old.planes.len()];
        let mut vert = vec![u32::MAX; old.verts.len()];
        for mut p in old.polys {
            let mut to = |b: &mut Body, i: u32| {
                if plane[i as usize] == u32::MAX {
                    plane[i as usize] = b.plane(old.planes[i as usize]);
                }
                plane[i as usize]
            };
            p.on.plane = to(self, p.on.plane);
            p.edges.iter_mut().for_each(|e| *e = to(self, *e));
            for v in &mut p.verts {
                if vert[*v as usize] == u32::MAX {
                    vert[*v as usize] = self.verts.len() as u32;
                    let mut x = old.verts[*v as usize].clone();
                    x.planes = x.planes.map(|i| to(self, i));
                    self.verts.push(x);
                }
                *v = vert[*v as usize];
            }
            self.polys.push(p);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.polys.is_empty()
    }

    /// へこみのない立体と分かっているか
    pub fn is_convex(&self) -> bool {
        self.convex
    }

    pub(crate) fn extent(&self) -> ([f64; 3], [f64; 3]) {
        extent(&self.polys)
    }

    /// 外接直方体（m）
    pub fn bounds(&self) -> Option<([f64; 3], [f64; 3])> {
        let (lo, hi) = self.extent();
        (!self.is_empty()).then(|| (lo.map(|v| v * UNIT), hi.map(|v| v * UNIT)))
    }

    /// 多角形を扇形に分けた三角形ごとの、外積（大きさは面積の2倍）と1つ目の頂点
    fn fans<'a>(&'a self, p: &'a Poly) -> impl Iterator<Item = ([f64; 3], [f64; 3])> + 'a {
        let at = |i: usize| self.verts[p.verts[i] as usize].pos;
        let o = at(0);
        (1..p.verts.len() - 1).map(move |i| {
            let [u, v]: [[f64; 3]; 2] = [at(i), at(i + 1)].map(|q| std::array::from_fn(|k| q[k] - o[k]));
            ([u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]], o)
        })
    }

    /// 体積（m³）
    pub fn volume(&self) -> f64 {
        let Some(c) = self.polys.first().map(|p| self.verts[p.verts[0] as usize].pos) else { return 0.0 };
        let six: f64 = self.polys.iter().flat_map(|p| self.fans(p)).map(|(n, o)| (0..3).map(|k| n[k] * (o[k] - c[k])).sum::<f64>()).sum();
        six / 6.0 * UNIT.powi(3)
    }

    /// 条件に合う面の面積（m²）
    pub fn area(&self, pick: impl Fn(Origin) -> bool) -> f64 {
        let two: f64 = self.polys.iter().filter(|p| pick(p.origin)).flat_map(|p| self.fans(p)).map(|(n, _)| n.iter().map(|v| v * v).sum::<f64>().sqrt()).sum();
        two / 2.0 * UNIT.powi(2)
    }

    /// 持っている凸の多角形の数（面にまとめる前）
    pub fn pieces(&self) -> usize {
        self.polys.len()
    }
}
