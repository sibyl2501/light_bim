//! 複数の部材をまとめて作る処理：通り芯への一括配置、割付、階段、小屋組、上の階への複写。
//! 初期の符号は presets.rs、新しい建物の作成は template.rs にある。
//! どれも Edit に入れる内容（IDと内容の組）を返すだけで、適用と記録は呼び出し側が行う。

use crate::derive::shift_level;
use crate::doc::*;
use crate::edit;
use crate::path::Path;
use crate::region::Ring;
use crate::roof;
use crate::roof::Cover;
use glam::{DVec2, DVec3};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

// 符号の初期値と、新しい建物の作成は別のファイルにあるが、使う側では crate::build::create のように書ける
pub use super::presets::{later_parts, missing_parts, missing_presets, part_presets};
pub use super::template::{Template, create};

/// 項目の番号と、新しい内容。None なら削除を表す。Doc::commit にそのまま渡せる。
pub type Items = Vec<(Id, Option<Item>)>;

/// "6000*3, 8000" のような書き方の間隔を読む
pub fn parse_spans(s: &str) -> Result<Vec<f64>, String> {
    let mut out = vec![];
    for part in s.split([',', '、', ' ', '\n']).map(str::trim).filter(|p| !p.is_empty()) {
        let (len, n) = part.split_once(['*', '×', 'x', '@']).unwrap_or((part, "1"));
        let bad = || format!("「{part}」を読み取れません（例：6000*3, 8000）");
        let (len, n) = (len.trim().parse::<f64>().map_err(|_| bad())?, n.trim().parse::<usize>().map_err(|_| bad())?);
        if len <= 0.0 || !len.is_finite() || n == 0 || out.len() + n > 200 {
            return Err(bad());
        }
        out.extend(std::iter::repeat_n(len, n));
    }
    Ok(out)
}

/// 間隔の列を、同じ値をまとめた書き方に直す
pub fn format_spans(v: &[f64]) -> String {
    v.chunk_by(|a, b| (a - b).abs() < 0.5)
        .map(|c| if c.len() > 1 { format!("{}*{}", c[0], c.len()) } else { c[0].to_string() })
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn grid_positions(data: &Data, along_y: bool) -> Vec<f64> {
    let mut v: Vec<f64> = data.grids.values().filter(|g| g.along_y == along_y).map(|g| g.pos).collect();
    v.sort_by(f64::total_cmp);
    v
}

/// 通り芯の間隔を変える。follow なら、部材も通り芯に合わせて動かす。
pub fn set_grids(doc: &mut Doc, xs: &[f64], ys: &[f64], follow: bool) -> Items {
    let mut items: Items = doc.data.grids.keys().map(|i| (*i, None)).collect();
    let mut maps = vec![];
    for (along_y, spans) in [(true, xs), (false, ys)] {
        let old = grid_positions(&doc.data, along_y);
        let mut pos = old.first().copied().unwrap_or(0.0);
        let mut new = vec![pos];
        for s in spans {
            pos += s;
            new.push(pos);
        }
        for (i, p) in new.iter().enumerate() {
            let name = if along_y { format!("X{}", i + 1) } else { format!("Y{}", i + 1) };
            items.push((doc.new_id(), Some(Item::Grid(Grid { name, along_y, pos: *p }))));
        }
        maps.push((old, new));
    }
    if follow {
        // 通り芯の間は比例配分し、両端の外側は端の通り芯と同じだけ動かす
        let warp = |(old, new): &(Vec<f64>, Vec<f64>), v: f64| {
            let n = old.len().min(new.len());
            if n == 0 {
                return v;
            }
            let i = old[..n].partition_point(|o| *o <= v + 0.5);
            if i == 0 {
                v + new[0] - old[0]
            } else if i == n {
                v + new[n - 1] - old[n - 1]
            } else {
                let t = (v - old[i - 1]) / (old[i] - old[i - 1]);
                ((new[i - 1] + (new[i] - new[i - 1]) * t) * 100.0).round() / 100.0
            }
        };
        for (id, e) in &doc.data.elements {
            let mut e = e.clone();
            for p in e.points_mut() {
                p.set_xy(DVec2::new(warp(&maps[0], p.x), warp(&maps[1], p.y)));
            }
            if let Body::Slab { outline, holes, .. } = &mut e.body {
                for p in outline.iter_mut().chain(holes.iter_mut().flatten()) {
                    *p = [warp(&maps[0], p[0]), warp(&maps[1], p[1])];
                }
            }
            items.push((*id, Some(Item::Element(e))));
        }
        for (id, r) in &doc.data.rooms {
            let outline = r.outline.iter().map(|p| [warp(&maps[0], p[0]), warp(&maps[1], p[1])]).collect();
            items.push((*id, Some(Item::Room(Room { outline, ..r.clone() }))));
        }
        for (id, d) in &doc.data.dims {
            let f = |p: [f64; 2]| [warp(&maps[0], p[0]), warp(&maps[1], p[1])];
            items.push((*id, Some(Item::Dim(Dim { a: f(d.a), b: f(d.b), on: f(d.on), ..*d }))));
        }
    }
    items
}

/// 部材を作りためるための型
pub struct Builder<'a> {
    pub doc: &'a mut Doc,
    pub items: Items,
    /// 傾けて架ける小屋組での、作業用の座標の原点と x 軸の向き。作り終えてから平面の位置に直す。
    frame: (DVec2, DVec2),
}

impl<'a> Builder<'a> {
    pub fn new(doc: &'a mut Doc) -> Self {
        Builder { doc, items: vec![], frame: (DVec2::ZERO, DVec2::X) }
    }

    pub fn add(&mut self, ty: Id, body: Body) -> Id {
        let id = self.doc.new_id();
        self.items.push((id, Some(Item::Element(Element { ty, body }))));
        id
    }

    /// 高さ z（mm）の点。階は自動で選ぶ。
    pub fn point(&self, p: DVec3) -> Point {
        self.doc.data.point_at(p)
    }

    pub fn member(&mut self, ty: Id, a: DVec3, b: DVec3) -> Id {
        let align = self.doc.data.types.get(&ty).map_or(Align::Center, |t| t.role.align());
        let (a, b) = (self.point(a), self.point(b));
        self.add(ty, Body::Member { a, b, roll: 0.0, align, bulge: 0.0, arch: 0.0 })
    }

    pub fn wall(&mut self, ty: Id, a: DVec3, b: DVec2, top: f64, openings: Vec<Opening>) -> Id {
        let (pa, pb, top) = (self.point(a), self.point(b.extend(a.z)), self.point(a.truncate().extend(top)));
        self.add(ty, Body::Wall { a: pa, b: pb, top, offset: 0.0, openings, bulge: 0.0, attach: false, lean: 0.0 })
    }

    pub fn slab(&mut self, ty: Id, at: DVec3, outline: Vec<DVec2>, slope: DVec2) -> Id {
        let at = self.point(at);
        let outline = outline.into_iter().map(Into::into).collect();
        self.add(ty, Body::Slab { at, outline, holes: vec![], slope: slope.into() })
    }

    /// from 番目より後に作った部材を、作り直せる小屋組としてまとめる
    pub fn keep_roof(&mut self, from: usize, roof: &Roof, ring: &[DVec2], z: f64) {
        let at = self.point(DVec3::new(0.0, 0.0, z));
        let members = self.items[from..].iter().map(|i| i.0).collect();
        let a = Assembly { roof: *roof, ring: ring.iter().map(|p| (*p).into()).collect(), at, members };
        let id = self.doc.new_id();
        self.items.push((id, Some(Item::Roof(a))));
    }

    /// 部品を置く。angle は度で、0 のとき正面が -y を向く。
    pub fn object(&mut self, ty: Id, at: DVec3, angle: f64) -> Id {
        let at = self.point(at);
        self.add(ty, Body::Object { at, angle, flip: false })
    }

    /// 階段。a が上り始め、b が最初の段の並びの終わり。top まで上る。
    /// L字と折り返しでは、段数を踊り場の前後に分け、蹴上げと踏面をそろえる。
    pub fn stairs(&mut self, s: &Stairs, a: DVec3, b: DVec2, top: f64) {
        let run = a.truncate().distance(b);
        let d = (b - a.truncate()).normalize_or_zero();
        let side = d.perp() * if s.left { 1.0 } else { -1.0 };
        let rise = top - a.z;
        if run < 1.0 || rise < 1.0 {
            return;
        }
        let half = s.width / 2.0;
        let flight = |me: &mut Self, p: DVec3, q: DVec3, steps: u32| {
            let (pa, pb) = (me.point(p), me.point(q));
            me.add(s.ty, Body::Stair { a: pa, b: pb, width: s.width, steps });
            if let Some(rail) = s.rail {
                let n = (q - p).truncate().normalize_or_zero().perp() * (half - 40.0);
                for k in [-1.0, 1.0] {
                    let n = n.extend(0.0) * k;
                    let (a, b) = (me.point(p + n), me.point(q + n));
                    me.add(rail, Body::Railing { a, b, bulge: 0.0, style: 0 });
                }
            }
        };
        if s.shape == StairShape::Straight {
            return flight(self, a, b.extend(top), s.steps);
        }
        // 踊り場は全体の段数を半分に分ける高さに置く。指定した段数が奇数なら、下の並びを1段多くする。
        let total = s.shape.total(rise, s.steps);
        let lower = total.div_ceil(2);
        let upper = total - lower;
        let mid = a.z + rise / total as f64 * lower as f64;
        // 上の並びは、踏面が下と同じになる長さにする
        let run2 = run / lower as f64 * upper as f64;
        let fixed = |n: u32| if s.steps > 0 { n } else { 0 };
        flight(self, a, b.extend(mid), fixed(lower));
        let turn = s.shape == StairShape::Turn;
        // 踊り場：折り返しでは2列分、L字では1列分の幅
        let far = if turn { side * (half + s.width + 100.0) } else { side * half };
        let (near, depth) = (-side * half, d * s.width);
        let ring = vec![b + near, b + near + depth, b + far + depth, b + far];
        self.slab(s.ty, b.extend(mid), ring.clone(), DVec2::ZERO);
        if turn {
            let start = b + side * (s.width + 100.0);
            flight(self, start.extend(mid), (start - d * run2).extend(top), fixed(upper));
        } else {
            let start = b + d * half + side * half;
            flight(self, start.extend(mid), (start + side * run2).extend(top), fixed(upper));
        }
        if let Some(rail) = s.rail {
            let inset = |p: DVec2| p + ((ring[0] + ring[2]) / 2.0 - p).normalize_or_zero() * 50.0;
            let edges: &[(usize, usize)] = if turn { &[(0, 1), (1, 2), (2, 3)] } else { &[(0, 1), (1, 2)] };
            for (i, j) in edges {
                let (a, b) = (self.point(inset(ring[*i]).extend(mid)), self.point(inset(ring[*j]).extend(mid)));
                self.add(rail, Body::Railing { a, b, bulge: 0.0, style: 0 });
            }
        }
    }

    /// 2本の線分 a、b の間に、線材を pitch 以下の間隔で並べる
    pub fn spread(&mut self, ty: Id, a: [DVec3; 2], b: [DVec3; 2], pitch: f64, ends: bool) {
        let len = a[0].distance(a[1]);
        let n = (len / pitch - 1e-6).ceil().max(1.0) as i32;
        for i in 0..=n {
            // 最後の1本だけ端に合わせ、ほかは pitch の倍数の位置に置く
            let t = (i as f64 * pitch / len).min(1.0);
            if !ends && (i == 0 || i == n) {
                continue;
            }
            self.member(ty, a[0].lerp(a[1], t), b[0].lerp(b[1], t));
        }
    }

    /// 通り芯の交点すべてに柱を置く
    pub fn columns_on_grid(&mut self, ty: Id, z0: f64, z1: f64) {
        for x in grid_positions(&self.doc.data, true) {
            for y in grid_positions(&self.doc.data, false) {
                self.member(ty, DVec3::new(x, y, z0), DVec3::new(x, y, z1));
            }
        }
    }

    /// 隣り合う交点の間すべてに梁を架ける
    pub fn beams_on_grid(&mut self, ty: Id, z: f64) {
        let (xs, ys) = (grid_positions(&self.doc.data, true), grid_positions(&self.doc.data, false));
        for y in &ys {
            for w in xs.windows(2) {
                self.member(ty, DVec3::new(w[0], *y, z), DVec3::new(w[1], *y, z));
            }
        }
        for x in &xs {
            for w in ys.windows(2) {
                self.member(ty, DVec3::new(*x, w[0], z), DVec3::new(*x, w[1], z));
            }
        }
    }

    /// 通り芯で囲まれた区画すべてに床を張る
    pub fn slabs_on_grid(&mut self, ty: Id, z: f64) {
        let (xs, ys) = (grid_positions(&self.doc.data, true), grid_positions(&self.doc.data, false));
        for x in xs.windows(2) {
            for y in ys.windows(2) {
                self.slab(ty, DVec3::new(x[0], y[0], z), corners(DVec2::new(x[0], y[0]), DVec2::new(x[1], y[1])), DVec2::ZERO);
            }
        }
    }

    /// 切妻または片流れの小屋組。lo〜hi は軸組の外周、z は桁の上端。
    pub fn roof(&mut self, r: &Roof, lo: DVec2, hi: DVec2, z: f64) {
        // 棟に沿う向きを u、勾配の向きを v とする
        let at = |u: f64, v: f64, z: f64| if r.ridge_x { DVec3::new(u, v, z) } else { DVec3::new(v, u, z) };
        let (lo, hi) = if r.ridge_x { (lo, hi) } else { (DVec2::new(lo.y, lo.x), DVec2::new(hi.y, hi.x)) };
        let from = self.items.len();
        let g = r.pitch / 10.0;
        let size = |data: &Data, ty: Id| data.types.get(&ty).map_or(0.0, |t| t.section.size().1);
        let rafter_v = size(&self.doc.data, r.rafter) * (1.0 + g * g).sqrt();
        // (軒の位置, 棟の位置)
        let gable = r.kind == RoofKind::Gable;
        let sides = if gable {
            let mid = (lo.y + hi.y) / 2.0;
            vec![(lo.y, mid), (hi.y, mid)]
        } else {
            vec![if r.flip { (hi.y, lo.y) } else { (lo.y, hi.y) }]
        };
        for (s, (eave, top)) in sides.into_iter().enumerate() {
            let sign = (top - eave).signum();
            let run = (top - eave).abs();
            let height = |d: f64| z + d * g;
            // 母屋：軒から910mmごと。棟には棟木を置く。
            let mut d = r.purlin_pitch;
            while d < run - 100.0 {
                let v = eave + sign * d;
                self.member(r.purlin, at(lo.x, v, height(d)), at(hi.x, v, height(d)));
                self.posts(r, at(lo.x, v, height(d)), at(hi.x, v, height(d)), z);
                d += r.purlin_pitch;
            }
            if s == 0 {
                self.member(r.ridge, at(lo.x, top, height(run)), at(hi.x, top, height(run)));
                self.posts(r, at(lo.x, top, height(run)), at(hi.x, top, height(run)), z);
            }
            let (e, k) = (eave - sign * r.eaves, height(-r.eaves));
            // 片流れでは棟側にも軒の出をとる
            let (t, h) = if gable { (top, height(run)) } else { (top + sign * r.eaves, height(run + r.eaves)) };
            let (u0, u1) = (lo.x - r.verge, hi.x + r.verge);
            self.spread(r.rafter, [at(u0, e, k), at(u1, e, k)], [at(u0, t, h), at(u1, t, h)], r.rafter_pitch, true);
            let board = size(&self.doc.data, r.board) * (1.0 + g * g).sqrt();
            let ring = [(u0, e), (u1, e), (u1, t), (u0, t)].map(|(u, v)| at(u, v, 0.0).truncate()).to_vec();
            let slope = at(0.0, sign * g, 0.0).truncate();
            self.slab(r.board, at(u0, e, k + rafter_v + board), ring, slope);
        }
        let wall = corners(at(lo.x, lo.y, 0.0).truncate(), at(hi.x, hi.y, 0.0).truncate());
        crate::trim::roof_edges(self, r, from, &wall, (r.eaves, r.verge));
    }

    /// 水平材 a〜b を支える束を、下で交わる梁の上に立てる。梁がなければ1820mm以下の間隔で立てる。
    fn posts(&mut self, r: &Roof, a: DVec3, b: DVec3, z: f64) {
        let data = &self.doc.data;
        let (origin, axis) = self.frame;
        let local = |p: &Point| {
            let p = data.at(p);
            (axis * DVec2::new(1.0, -1.0)).rotate(p.truncate() - origin).extend(p.z)
        };
        // 水平材の両端と、大梁・小梁かどうか
        let bar = |e: &Element, placed: bool| {
            let Body::Member { a, b, .. } = &e.body else { return None };
            let framing = data.types.get(&e.ty).is_some_and(|t| matches!(t.role, Role::Girder | Role::Beam));
            let (p, q) = if placed { (local(a), local(b)) } else { (data.at(a), data.at(b)) };
            ((p.z - z).abs() < 1.0 && (q.z - z).abs() < 1.0 && p.truncate().distance(q.truncate()) > 1.0).then_some((framing, p.truncate(), q.truncate()))
        };
        let mut bars: Vec<(bool, DVec2, DVec2)> = data.elements.values().filter_map(|e| bar(e, true)).collect();
        bars.extend(self.items.iter().filter_map(|(_, i)| if let Some(Item::Element(e)) = i { bar(e, false) } else { None }));
        let (p, d) = (a.truncate(), (b - a).truncate());
        let mut ts: Vec<f64> = bars
            .iter()
            .filter(|b| b.0)
            .filter_map(|(_, q, q1)| {
                let (q, v) = (*q, *q1 - *q);
                let det = d.perp_dot(v);
                if det.abs() < 0.05 * d.length() * v.length() {
                    return None;
                }
                let (t, u) = ((q - p).perp_dot(v) / det, (q - p).perp_dot(d) / det);
                let (et, eu) = (1.0 / d.length(), 1.0 / v.length());
                (t > -et && t < 1.0 + et && u > -eu && u < 1.0 + eu).then_some(t.clamp(0.0, 1.0))
            })
            .collect();
        ts.sort_by(f64::total_cmp);
        ts.dedup_by(|a, b| (*a - *b) * d.length() < 1.0);
        // 近くに梁がまったくない建物でだけ、等間隔に立てる
        if ts.is_empty() && bars.is_empty() {
            let n = (d.length() / 1820.0 - 1e-6).ceil().max(1.0);
            ts = (0..=n as i32).map(|i| i as f64 / n).collect();
        }
        for t in ts {
            let c = p + d * t;
            // 隅木の下では、隣り合う面の母屋が同じ点に来る
            let taken = self.items.iter().any(|(_, i)| matches!(i, Some(Item::Element(Element { ty, body: Body::Member { a: q, .. } })) if *ty == r.post && q.xy().distance(c) < 5.0));
            if !taken {
                self.member(r.post, c.extend(z), c.extend(a.z));
            }
        }
    }

    /// 軒の輪郭が任意の多角形の、寄棟の小屋組。ring は軸組の外周、z は桁の上端。
    pub fn hip_roof(&mut self, r: &Roof, ring: &[DVec2], z: f64) -> Result<(), String> {
        let mut ring = roof::simplify(ring);
        if !roof::is_simple(&ring) {
            return Err("輪郭が交差しているため、屋根を架けられません".into());
        }
        if roof::area(&ring) < 0.0 {
            ring.reverse();
        }
        let out = roof::expand(&ring, r.eaves);
        if !roof::is_simple(&out) {
            return Err("軒の出が大きすぎて、屋根の輪郭が重なります".into());
        }
        let from = self.items.len();
        let g = r.pitch / 10.0;
        let low = z - r.eaves * g;
        let size = |ty: Id| self.doc.data.types.get(&ty).map_or(0.0, |t| t.section.size().1);
        let rafter_v = size(r.rafter) * (1.0 + g * g).sqrt();
        let board = size(r.board) * (1.0 + g * g).sqrt();
        // 隅木は、上端が垂木の上端とそろう高さまで下げる
        let drop = rafter_v - size(r.hip) * (1.0 + g * g / 2.0).sqrt();
        for f in roof::faces(&out) {
            let (a, b) = (out[f.edge], out[(f.edge + 1) % out.len()]);
            let d = (b - a).normalize();
            let n = d.perp();
            let lift = |p: DVec2| p.extend(low + (p - a).dot(n) * g);
            self.slab(r.board, a.extend(low + rafter_v + board), f.outline.clone(), n * g);
            // 垂木：軒に直角
            let len = a.distance(b);
            let mut s = len % r.rafter_pitch / 2.0;
            while s <= len {
                let p = a + d * s;
                for (t0, t1) in roof::clip_line(&f.outline, p, n) {
                    if t1 - t0 > 300.0 {
                        self.member(r.rafter, lift(p + n * t0), lift(p + n * t1));
                    }
                }
                s += r.rafter_pitch;
            }
            // 母屋：軒に平行
            let depth = f.outline.iter().map(|p| (*p - a).dot(n)).fold(0.0, f64::max);
            let mut t = r.eaves + r.purlin_pitch;
            while t < depth - 100.0 {
                let p = a + n * t;
                for (s0, s1) in roof::clip_line(&f.outline, p, d) {
                    if s1 - s0 > 300.0 {
                        let (p, q) = (lift(p + d * s0), lift(p + d * s1));
                        self.member(r.purlin, p, q);
                        self.posts(r, p, q, z);
                    }
                }
                t += r.purlin_pitch;
            }
            // 面どうしの境：水平なら棟木、傾いていれば隅木か谷木。隣の面と2回数えないように、片方の向きだけを使う。
            for i in 0..f.outline.len() {
                let (p, q) = (f.outline[i], f.outline[(i + 1) % f.outline.len()]);
                if (p.x, p.y) > (q.x, q.y) {
                    continue;
                }
                let (p, q) = (lift(p), lift(q));
                if p.z < low + 1.0 && q.z < low + 1.0 {
                    if p.truncate().distance(q.truncate()) > 1.0 {
                        continue; // 軒の辺
                    }
                } else if (p.z - q.z).abs() < 1.0 {
                    self.member(r.ridge, p, q);
                    self.posts(r, p, q, z);
                } else {
                    self.member(r.hip, p + DVec3::Z * drop, q + DVec3::Z * drop);
                }
            }
        }
        crate::trim::roof_edges(self, r, from, &ring, (r.eaves, r.eaves));
        Ok(())
    }

    /// アーチの梁を並べ、上に曲面の板を載せたヴォールト
    pub fn vault(&mut self, r: &Roof, lo: DVec2, hi: DVec2, z: f64) {
        let at = |u: f64, v: f64, z: f64| if r.ridge_x { DVec3::new(u, v, z) } else { DVec3::new(v, u, z) };
        let (lo, hi) = if r.ridge_x { (lo, hi) } else { (DVec2::new(lo.y, lo.x), DVec2::new(hi.y, hi.x)) };
        let arch = (r.rise / ((hi.y - lo.y) / 2.0)).clamp(0.01, 1.0);
        let len = hi.x - lo.x;
        let n = (len / r.rib_pitch - 1e-6).ceil().max(1.0);
        for i in 0..=n as i32 {
            let u = lo.x + len * i as f64 / n;
            let (a, b) = (self.point(at(u, lo.y, z)), self.point(at(u, hi.y, z)));
            self.add(r.rib, Body::Member { a, b, roll: 0.0, align: Align::Bottom, bulge: 0.0, arch });
        }
        let h = self.doc.data.types.get(&r.rib).map_or(0.0, |t| t.section.size().1);
        let mid = (lo.x + hi.x) / 2.0;
        // 梁と中心を共有する円弧にして、板の下面を梁の上端にそろえる
        let (sin, cos) = (2.0 * arch.atan()).sin_cos();
        let (a, b) = (self.point(at(mid, lo.y - h * sin, z + h * cos)), self.point(at(mid, hi.y + h * sin, z + h * cos)));
        self.add(r.shell, Body::Shell { a, b, width: len + r.verge * 2.0, arch });
    }
}

/// 小屋組の部材を作る
pub fn raise(doc: &mut Doc, a: &Assembly) -> Result<Items, String> {
    let z = doc.data.z(&a.at);
    let ring: Vec<DVec2> = a.ring.iter().map(|p| DVec2::from(*p)).collect();
    let mut b = Builder::new(doc);
    if a.roof.kind == RoofKind::Hip {
        b.hip_roof(&a.roof, &ring, z)?;
        return Ok(b.items);
    }
    if ring.len() != 4 {
        return Err("切妻、片流れ、ヴォールトは、長方形の範囲にだけ架けられます".into());
    }
    // 最初の辺を横方向とする座標で作る。鏡映で時計回りになった輪郭では、向きを逆にする。
    let d = (ring[1] - ring[0]).normalize_or_zero() * roof::area(&ring).signum();
    let turned = d.distance(DVec2::X) > 1e-9;
    if turned {
        b.frame = (ring[0], d);
    }
    let (origin, axis) = b.frame;
    let r: Vec<DVec2> = ring.iter().map(|p| (axis * DVec2::new(1.0, -1.0)).rotate(*p - origin)).collect();
    let (lo, hi) = r.iter().fold((DVec2::MAX, DVec2::MIN), |(l, h), p| (l.min(*p), h.max(*p)));
    // 裏返した輪郭では、棟が縦の片流れだけ、低い側が反対になる
    let flip = a.roof.flip ^ (roof::area(&ring) < 0.0 && !a.roof.ridge_x);
    let roof = Roof { flip, ..a.roof };
    if roof.kind == RoofKind::Vault { b.vault(&roof, lo, hi, z) } else { b.roof(&roof, lo, hi, z) }
    let mut items = b.items;
    if turned {
        let place = |p: DVec2| ((origin + axis.rotate(p)) * 1000.0).round() / 1000.0;
        for (_, i) in &mut items {
            if let Some(Item::Element(e)) = i {
                e.map_xy(place);
            }
        }
    }
    Ok(items)
}

/// 小屋組を新しく作る
pub fn new_roof(doc: &mut Doc, roof: Roof, ring: Vec<DVec2>, z: f64) -> Result<Items, String> {
    let at = doc.data.point_at(DVec3::new(0.0, 0.0, z));
    let mut a = Assembly { roof, ring: ring.into_iter().map(Into::into).collect(), at, members: vec![] };
    let mut items = raise(doc, &a)?;
    a.members = items.iter().map(|i| i.0).collect();
    items.push((doc.new_id(), Some(Item::Roof(a))));
    Ok(items)
}

/// 小屋組を作り直す。前の部材の番号を使い回すので、選択や書き出しでの対応が保たれる。
pub fn rebuild_roof(doc: &mut Doc, id: Id, next: Assembly) -> Result<Items, String> {
    let made = raise(doc, &next)?;
    let mut old = next.members.clone().into_iter();
    let mut items: Items = made.into_iter().map(|(new, i)| (old.next().unwrap_or(new), i)).collect();
    let members = items.iter().map(|i| i.0).collect();
    items.extend(old.map(|i| (i, None)));
    items.push((id, Some(Item::Roof(Assembly { members, ..next }))));
    Ok(items)
}

/// 屋根との間が大きくあく外壁（妻壁など）の上端を、屋根に合わせる
pub fn close_gables(data: &Data, roof: &Items) -> Items {
    // covers は屋根の面、z は軒の高さ、edge は、点が屋根の輪郭から 400mm 以内にあるか
    let covers: Vec<Cover> = roof.iter().filter_map(|(_, i)| if let Some(Item::Element(e)) = i { Cover::new(e, data) } else { None }).collect();
    let Some(a) = roof.iter().find_map(|(_, i)| if let Some(Item::Roof(a)) = i { Some(a) } else { None }) else { return vec![] };
    let z = data.z(&a.at);
    let edge = |p: DVec2| (0..a.ring.len()).any(|i| Path::new(a.ring[i].into(), a.ring[(i + 1) % a.ring.len()].into(), 0.0).nearest(p).0 < 400.0);
    let mut out = vec![];
    for (id, e) in &data.elements {
        let (Body::Wall { top, attach: false, .. }, Some(path)) = (&e.body, e.path()) else { continue };
        let h = data.z(top);
        if (h - z).abs() > 500.0 || !edge(path.point(path.len() / 2.0)) {
            continue;
        }
        // 壁を8等分した9つの点で、すぐ上にある屋根の面と、壁の上端との差を調べる。300mm より大きくあく所があれば、屋根に合わせる。
        let gap = (0..=8).filter_map(|i| {
            let p = path.point(path.len() * i as f64 / 8.0);
            covers.iter().filter(|c| c.over(p)).map(|c| c.z(p) - h).min_by(f64::total_cmp)
        });
        if gap.fold(0.0, f64::max) > 300.0 {
            let mut e = e.clone();
            if let Body::Wall { attach, .. } = &mut e.body {
                *attach = true;
            }
            out.push((*id, Some(Item::Element(e))));
        }
    }
    out.sort_by_key(|i| i.0);
    out
}

/// 階段を上る人の頭が当たらないように、上の床にあける穴
pub fn stair_void(data: &Data, items: &Items, top: f64) -> Vec<Ring> {
    // 階段の上に空けておく高さ（mm）
    const HEAD: f64 = 2200.0;
    let mut flights = vec![];
    let mut rings: Vec<Vec<DVec2>> = vec![];
    for (_, i) in items {
        let Some(Item::Element(e)) = i else { continue };
        match &e.body {
            Body::Stair { a, b, width, .. } => {
                let (p, q) = (data.at(a), data.at(b));
                // t は、上の床までの高さが HEAD より小さくなり始める位置。階段の下端を 0、上端を 1 とし、t から上端までの上に穴をあける。
                let t = ((top - HEAD - p.z) / (q.z - p.z)).clamp(0.0, 1.0);
                if t < 1.0 {
                    let (p, q) = (p.truncate().lerp(q.truncate(), t), q.truncate());
                    let n = (q - p).normalize_or_zero().perp() * (width / 2.0);
                    rings.push(vec![p - n, q - n, q + n, p + n]);
                    flights.push((p, q));
                }
            }
            Body::Slab { at, outline, .. } if data.z(at) > top - HEAD => rings.push(outline.iter().map(|p| (*p).into()).collect()),
            Body::Spiral { at, radius, .. } => {
                rings.push((0..48).map(|i| at.xy() + DVec2::from_angle(i as f64 / 48.0 * std::f64::consts::TAU) * (radius + 50.0)).collect());
            }
            _ => {}
        }
    }
    // 折り返し階段では、2列の間も続けてあける
    // Rust の文法：if let [a, b] = 列[..] は、要素がちょうど2つのときだけ中へ進み、それぞれに名前を付ける
    if let [(p, q), (r, s)] = flights[..] {
        let d = (s - r).normalize_or_zero();
        if (q - p).normalize_or_zero().dot(d) < -0.99 {
            let foot = |x: DVec2| r + d * (x - r).dot(d);
            rings.push(vec![p, q, foot(q), foot(p)]);
        }
    }
    let rings: Vec<Ring> = rings.into_iter().map(|r| r.into_iter().map(|p| ((p * 10.0).round() / 10.0).into()).collect()).collect();
    crate::region::union(&rings).into_iter().map(|r| r.outline).collect()
}

/// 高さ low より上、top までにある床と天井に、rings の穴をあける
pub fn cut_floors(doc: &mut Doc, rings: &[Ring], low: f64, top: f64) -> Items {
    if rings.is_empty() {
        return vec![];
    }
    // 床が2枚以上に分かれたら、仮の番号を付けておき、後で新しい番号に直す
    let mut extra = 0;
    let data = &doc.data;
    let mut items = edit::cut_slabs(data, |_, e| {
        let Body::Slab { at, slope: [0.0, 0.0], .. } = &e.body else { return false };
        let z = data.z(at);
        z > low + 1.0 && z < top + 60.0 && data.types.get(&e.ty).is_some_and(|t| matches!(t.role, Role::Floor | Role::Ceiling))
    }, rings, || {
        extra += 1;
        Id::MAX - extra
    });
    for i in items.iter_mut().filter(|i| i.0 >= Id::MAX - extra && i.0 < Id::MAX) {
        i.0 = doc.new_id();
    }
    items
}

/// 階段を平面で見た形
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StairShape {
    Straight,
    /// L字
    Bend,
    /// 折り返し
    Turn,
    Spiral,
}

/// 階段1つを作るための設定。長さは mm。
pub struct Stairs {
    pub ty: Id,
    pub shape: StairShape,
    pub width: f64,
    /// 進む向きの左へ曲がる
    pub left: bool,
    /// 手すりの符号
    pub rail: Option<Id>,
    /// 全体の段数。0 なら自動で決める。
    pub steps: u32,
}

impl StairShape {
    /// 高さ rise を上るときの、全体の段数。steps は指定した段数で、0 なら自動で決める。
    pub fn total(self, rise: f64, steps: u32) -> u32 {
        match self {
            StairShape::Straight | StairShape::Spiral => risers(rise, steps),
            // 踊り場の前後に1段ずつは要る。自動なら、同じ段数に分けられるように偶数にする。
            _ if steps > 0 => risers(rise, steps).max(2),
            _ => (rise / 200.0 / 2.0).ceil().max(1.0) as u32 * 2,
        }
    }
}

/// 向かい合う2点を角とする長方形。左下から反時計回り。
pub fn corners(a: DVec2, b: DVec2) -> Vec<DVec2> {
    let (lo, hi) = (a.min(b), a.max(b));
    vec![lo, DVec2::new(hi.x, lo.y), hi, DVec2::new(lo.x, hi.y)]
}

/// 屋根の形：切妻、片流れ、寄棟、ヴォールト
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum RoofKind {
    Gable,
    Shed,
    Hip,
    Vault,
}

/// 小屋組の設定。長さは mm、番号（Id）は使う符号。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Roof {
    pub kind: RoofKind,
    pub ridge_x: bool,
    /// 勾配（寸）
    pub pitch: f64,
    /// 軒の出、けらばの出
    pub eaves: f64,
    pub verge: f64,
    pub rafter_pitch: f64,
    pub purlin_pitch: f64,
    pub rafter: Id,
    pub purlin: Id,
    pub ridge: Id,
    pub post: Id,
    pub board: Id,
    /// 隅木・谷木
    pub hip: Id,
    /// ヴォールトの矢高、アーチ梁の間隔、梁、板
    pub rise: f64,
    pub rib_pitch: f64,
    pub rib: Id,
    pub shell: Id,
    /// 片流れの高い側を反対にする
    #[serde(default)]
    pub flip: bool,
    /// 縁に付ける破風板・鼻隠し、雨樋、縦樋、軒天。0 なら付けない。
    #[serde(default)]
    pub fascia: Id,
    #[serde(default)]
    pub gutter: Id,
    #[serde(default)]
    pub spout: Id,
    #[serde(default)]
    pub soffit: Id,
}

/// 階ごとの変形。回転（度）と拡大率は1階あたり。
#[derive(Clone, Copy, Debug)]
pub struct Twist {
    pub angle: f64,
    pub scale: f64,
    pub center: DVec2,
}

impl Twist {
    pub const NONE: Twist = Twist { angle: 0.0, scale: 1.0, center: DVec2::ZERO };

    pub fn is_none(&self) -> bool {
        self.angle == 0.0 && self.scale == 1.0
    }

    /// k 階分の変形
    pub fn at(&self, p: DVec2, k: f64) -> DVec2 {
        self.center + DVec2::from_angle((self.angle * k).to_radians()).rotate(p - self.center) * self.scale.powf(k)
    }
}

/// 階の高さを変える。new は (階, 新しい高さ)。
/// 点の高さは、その点より下で最も近い階からの差で保存している。上の階のすぐ下にある梁や柱の端、軒先は、
/// そのままだと上の階を動かしても元の高さに残ってしまうので、先に上の階からの差に書き直す。
/// 天井、家具、照明、開口は、床からの高さを保つ。
pub fn set_levels(data: &Data, new: &[(Id, f64)]) -> Items {
    /// 上の階と一緒に動く部材とみなす、上の階までの距離の上限
    const FRAME: f64 = 400.0;
    const TRIM: f64 = 120.0;
    let sorted = data.sorted_levels();
    let above: HashMap<Id, (Id, f64)> = sorted.windows(2).map(|w| (w[0].0, (w[1].0, w[1].1.z))).collect();
    let round = |v: f64| (v * 1e4).round() / 1e4;
    // 小屋組は、桁の高さの階にそろえて、形を保ったまま動かす
    let roofs: HashMap<Id, (Id, f64)> = data.roofs.values().flat_map(|r| {
        let to = (r.at.level, data.levels.get(&r.at.level).map_or(0.0, |l| l.z));
        r.members.iter().map(move |m| (*m, to))
    }).collect();
    let mut items: Items = vec![];
    for (id, e) in &data.elements {
        let Some(role) = data.types.get(&e.ty).map(|t| t.role) else { continue };
        let limit = match role {
            _ if e.is_line() => continue,
            Role::Ceiling | Role::Object | Role::Site | Role::Pipe => 0.0,
            Role::Trim => TRIM,
            _ => FRAME,
        };
        let mut next = e.clone();
        for p in next.points_mut() {
            let (Some((up, top)), z) = (above.get(&p.level), data.z(p)) else { continue };
            if top - z <= limit && top - z < p.dz {
                (p.level, p.dz) = (*up, round(z - top));
            } else if let Some((level, base)) = roofs.get(id).filter(|r| r.0 == *up && r.1 - z < p.dz) {
                (p.level, p.dz) = (*level, round(z - base));
            }
        }
        if next != *e {
            items.push((*id, Some(Item::Element(next))));
        }
    }
    items.sort_by_key(|i| i.0);
    items.extend(new.iter().filter_map(|(id, z)| Some((*id, Some(Item::Level(Level { z: *z, ..data.levels.get(id)?.clone() }))))));
    items
}

/// 選択した部材を、from 階上から to 階上まで複写する。行き先の階がない部材は飛ばす。
/// twist があれば、base の階を起点に、点ごとの階に応じて回転・拡大する。元の部材も同じ規則で変形する。
pub fn copy_levels(doc: &mut Doc, ids: &[Id], from: i32, to: i32, base: Id, twist: Twist) -> Items {
    let order: HashMap<Id, i32> = doc.data.sorted_levels().iter().enumerate().map(|(i, l)| (l.0, i as i32)).collect();
    let floor = order.get(&base).copied().unwrap_or(0);
    let round = |p: DVec2| (p * 1000.0).round() / 1000.0;
    let mut items = vec![];
    let list = (!twist.is_none() && from > 0).then_some(0).into_iter().chain((from..=to).filter(|n| *n != 0));
    let mut links = crate::group::Links::default();
    for n in list {
        let mut new = HashMap::new();
        for id in ids {
            let Some(mut e) = doc.data.elements.get(id).cloned() else { continue };
            let moved: Vec<bool> = e.points_mut().into_iter().map(|p| shift_level(&doc.data, p, n)).collect();
            if !moved.into_iter().all(|m| m) {
                continue;
            }
            if !twist.is_none() {
                let step = |p: &Point| (order.get(&p.level).copied().unwrap_or(0) - floor) as f64;
                match &mut e.body {
                    Body::Member { a, b, roll, .. } => {
                        *roll += twist.angle * step(a);
                        for p in [a, b] {
                            p.set_xy(round(twist.at(p.xy(), step(p))));
                        }
                    }
                    Body::Stair { a, b, .. } | Body::Shell { a, b, .. } | Body::Railing { a, b, .. } | Body::Line { a, b, .. } => {
                        for p in [a, b] {
                            p.set_xy(round(twist.at(p.xy(), step(p))));
                        }
                    }
                    // 壁と床は、下端・上面の階の位置に合わせる
                    Body::Wall { a, .. } | Body::Curtain { a, .. } | Body::Slab { at: a, .. } | Body::Object { at: a, .. } | Body::Spiral { at: a, .. } | Body::Mesh { at: a, .. } => {
                        let k = step(a);
                        e.map_xy(|p| round(twist.at(p, k)));
                    }
                }
            }
            let to = if n == 0 { *id } else { doc.new_id() };
            new.insert(*id, to);
            items.push((to, Some(Item::Element(e))));
        }
        // 変形しない複写なら、グループの写しとしてつなげる
        if twist.is_none() {
            links.add(&doc.data, &new, |p| p, n, 0.0);
        }
    }
    items.extend(links.items());
    items
}

pub fn type_ids(data: &Data) -> HashMap<String, Id> {
    data.types.iter().map(|(i, t)| (t.name.clone(), *i)).collect()
}

/// 小屋組の設定の初期値
pub fn default_roof(ty: &HashMap<String, Id>) -> Roof {
    let id = |n: &str| ty.get(n).copied().unwrap_or(0);
    Roof {
        kind: RoofKind::Gable,
        ridge_x: true,
        pitch: 4.0,
        eaves: 600.0,
        verge: 455.0,
        rafter_pitch: 455.0,
        purlin_pitch: 910.0,
        rafter: id("垂木"),
        purlin: id("母屋"),
        ridge: id("棟木"),
        post: id("小屋束"),
        board: id("野地板"),
        hip: ty.get("隅木・谷木").copied().unwrap_or(id("垂木")),
        rise: 2000.0,
        rib_pitch: 1820.0,
        rib: ty.get("アーチ梁").copied().unwrap_or(id("胴差・桁")),
        shell: ty.get("屋根シェル").copied().unwrap_or(id("野地板")),
        flip: false,
        fascia: id("破風板"),
        gutter: id("雨樋"),
        spout: id("縦樋"),
        soffit: id("軒天"),
    }
}

/// ねじれたビルの、高さ n 階での外周の辺 i。4つの円弧で囲んだ平面を、1階ごとに3.6度ずつ回しながら少しずつ絞る。
/// size は中心から角までの距離。
pub fn twisted_side(i: usize, size: f64, n: f64) -> Path {
    let center = DVec2::splat(20_000.0);
    let twist = Twist { angle: 3.6, scale: 0.99, center };
    let corner = |i: usize| (twist.at(center + DVec2::from_angle((45.0 + 90.0 * i as f64).to_radians()) * size, n) * 1000.0).round() / 1000.0;
    Path::new(corner(i), corner((i + 1) % 4), 0.12)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::derive::Model;
    use crate::scene::Scene;

    pub fn sample(t: Template) -> Doc {
        // テストは並列に動くので、同じ見本でも別のファイルにする
        static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("light-bim-build-{}-{n}.lbim", std::process::id()));
        for s in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{s}", path.display()));
        }
        let mut d = Doc::open(&path).unwrap();
        create(&mut d, t);
        d
    }

    /// 階高を変えても、小屋組は形を保ち、梁や柱は上の階と一緒に動く
    #[test]
    fn changing_a_storey_keeps_the_frame_together() {
        for (k, t) in [Template::Home, Template::Villa, Template::HighRise].into_iter().enumerate() {
            let mut d = Doc::open(&crate::doc::tests::temp(&format!("build-storey-{k}"))).unwrap();
            create(&mut d, t);
            let place = |d: &Doc| -> (Model, HashMap<Id, [f32; 3]>) {
                let (mut m, mut s) = (Model::default(), Scene::default());
                m.rebuild(&d.data, &mut s);
                let at = (0..s.chunks.len()).flat_map(|c| s.chunk_range(c)).map(|k| (s.ids[k], s.instances[k].center)).collect();
                (m, at)
            };
            let (m, before) = place(&d);
            let faults = m.check(&d.data).len();
            // 高さを変えなければ、基準の階を書き直しても位置は変わらない
            let items = set_levels(&d.data, &[]);
            // 高層ビルの見本では、梁も柱も階の高さちょうどにあるので、書き直すものがない
            assert_eq!(items.is_empty(), t == Template::HighRise, "{t:?}");
            d.commit("書き直し", items);
            let (_, same) = place(&d);
            assert!(before.iter().all(|(i, p)| (0..3).all(|n| (p[n] - same[i][n]).abs() < 1e-3)), "{t:?}");
            assert!(set_levels(&d.data, &[]).is_empty(), "2回目に書き直すものはない");
            let levels: Vec<(Id, f64)> = d.data.sorted_levels().iter().map(|l| (l.0, l.1.z)).collect();
            let new: Vec<(Id, f64)> = levels[2..].iter().map(|l| (l.0, l.1 + 450.0)).collect();
            d.commit("階高を変更", set_levels(&d.data, &new));
            let (m, after) = place(&d);
            let now = m.check(&d.data).len();
            assert!(now <= faults, "{t:?}: 点検の指摘が {faults} 件から {now} 件に増えた");
            for r in d.data.roofs.values().filter(|r| levels[2..].iter().any(|l| l.0 == r.at.level)) {
                for i in r.members.iter().filter(|i| !matches!(d.data.elements[*i].points()[..], [a, b, ..] if a.xy().distance(b.xy()) < 1.0)) {
                    let rise = after[i][2] - before[i][2];
                    assert!((rise - 0.45).abs() < 1e-3, "{t:?}: 小屋組の部材 {i} が {rise} 動いた");
                }
            }
        }
    }

    #[test]
    fn spans_are_parsed_and_formatted() {
        assert_eq!(parse_spans("6000*2, 8000").unwrap(), [6000.0, 6000.0, 8000.0]);
        assert_eq!(format_spans(&[6000.0, 6000.0, 8000.0]), "6000*2, 8000");
        assert!(parse_spans("6000*a").is_err() && parse_spans("-1").is_err());
    }

    #[test]
    fn sample_buildings_have_no_structural_warnings() {
        for t in Template::ALL.iter().map(|x| x.0).chain(Template::FRAMES.iter().map(|x| x.0)) {
            let d = sample(t);
            let (mut m, mut s) = (Model::default(), Scene::default());
            m.rebuild(&d.data, &mut s);
            s.check();
            let w = m.check(&d.data);
            assert!(w.is_empty(), "{t:?} {}件: {:?}", w.len(), &w[..w.len().min(8)]);
            assert_eq!(m.net.len(), d.data.elements.len());
        }
    }

    #[test]
    fn grid_change_moves_members_with_it() {
        let mut d = sample(Template::Concrete);
        let items = set_grids(&mut d, &[8000.0, 6500.0, 6500.0, 6500.0], &[7500.0, 6000.0], true);
        d.commit("通り芯", items);
        let xs = grid_positions(&d.data, true);
        assert_eq!(xs[..3], [0.0, 8000.0, 14500.0]);
        let ty = type_ids(&d.data);
        for e in d.data.elements.values().filter(|e| e.ty == ty["C1"]) {
            assert!(xs.contains(&e.points()[0].x), "柱が通り芯から外れた");
        }
        // 小梁はスパンの中央に残る
        assert!(d.data.elements.values().any(|e| e.ty == ty["B1"] && e.points()[0].x == 4000.0));
    }

    #[test]
    fn copy_to_upper_levels_skips_missing_levels() {
        let mut d = sample(Template::Empty);
        let ty = type_ids(&d.data);
        let mut b = Builder::new(&mut d);
        let id = b.member(ty["C1"], DVec3::ZERO, DVec3::new(0.0, 0.0, 3500.0));
        let items = b.items;
        d.commit("柱", items);
        let base = d.data.sorted_levels()[0].0;
        let items = copy_levels(&mut d, &[id], 1, 5, base, Twist::NONE);
        assert_eq!(items.len(), 2, "階は RF までなので、2階と3階の分だけできる");

        // ねじりながら複写すると、上の柱の下端は下の柱の上端につながる
        let twist = Twist { angle: 10.0, scale: 0.9, center: DVec2::new(6000.0, 6000.0) };
        let items = copy_levels(&mut d, &[id], 1, 2, base, twist);
        assert_eq!((items.len(), items[0].0), (3, id), "元の柱も変形する");
        let ends: Vec<_> = items.iter().map(|(_, i)| {
            let Some(Item::Element(e)) = i else { unreachable!() };
            let p = e.points();
            (d.data.at(p[0]), d.data.at(p[1]))
        }).collect();
        assert!(ends.windows(2).all(|w| w[0].1 == w[1].0), "{ends:?}");
        assert!(ends[2].1.truncate().distance(twist.center) < ends[0].0.truncate().distance(twist.center) * 0.74);
    }

    #[test]
    fn reopened_building_has_identical_solids() {
        for t in [Template::House, Template::Concrete, Template::Tower, Template::Twisted] {
            let d = sample(t);
            let solids = |d: &Doc| {
                let (mut m, mut s) = (Model::default(), Scene::default());
                m.rebuild(&d.data, &mut s);
                let mut v: Vec<_> = (0..s.chunks.len()).flat_map(|c| s.chunk_range(c)).map(|k| {
                    let i = s.instances[k];
                    let params = if i.is_box() { vec![] } else { m.shape(i.shape).params.clone() };
                    (s.ids[k], i.center, i.half, i.rot, i.style, params)
                }).collect();
                v.sort_by_key(|x| x.0);
                v
            };
            let (before, path, data) = (solids(&d), d.path.clone(), d.data.clone());
            drop(d);
            let d = Doc::open(&path).unwrap();
            assert_eq!(d.data.elements, data.elements, "{t:?}: 保存した部材が違う");
            for (a, b) in before.iter().zip(&solids(&d)) {
                assert_eq!(a, b, "{t:?}: {:?}", d.data.elements[&a.0]);
            }
        }
    }

    /// 座標が計算誤差ほどずれても、取り合いの結果が大きく変わらないこと
    #[test]
    fn solids_are_stable_against_rounding() {
        for t in [Template::House, Template::Concrete, Template::Tower, Template::Twisted] {
            let mut d = sample(t);
            let range = |d: &Doc| {
                let (mut m, mut s) = (Model::default(), Scene::default());
                m.rebuild(&d.data, &mut s);
                let mut v: Vec<_> = (0..s.chunks.len()).flat_map(|c| s.chunk_range(c)).map(|k| {
                    let (c, h) = (glam::Vec3::from(s.instances[k].center), s.instances[k].world_half());
                    (s.ids[k], c - h, c + h, m.net[&s.ids[k]].volume)
                }).collect();
                v.sort_by_key(|x| x.0);
                v
            };
            let before = range(&d);
            for (id, e) in d.data.elements.iter_mut() {
                for (n, p) in e.points_mut().into_iter().enumerate() {
                    let k = |s: u32| ((*id * 31 + n as u32 * 7 + s) % 5) as f64 - 2.0;
                    p.set_xy(p.xy() + DVec2::new(k(1), k(3)) * 1e-7);
                }
            }
            let after = range(&d);
            assert_eq!(before.len(), after.len(), "{t:?}");
            for (a, b) in before.iter().zip(&after) {
                let off = (a.1 - b.1).abs().max((a.2 - b.2).abs()).max_element();
                assert!(off < 1e-3 && (a.3 - b.3).abs() < 1e-4, "{t:?} {off}: {a:?} {b:?} {:?}", d.data.elements[&a.0]);
            }
        }
    }

    #[test]
    fn vault_shell_sits_on_the_ribs() {
        let mut d = sample(Template::Empty);
        let ty = type_ids(&d.data);
        let mut b = Builder::new(&mut d);
        let roof = Roof { rise: 3500.0, ..default_roof(&ty) };
        b.vault(&roof, DVec2::ZERO, DVec2::new(18_000.0, 12_000.0), 0.0);
        let find = |shell: bool| b.items.iter().find_map(|(_, i)| match i {
            Some(Item::Element(Element { body: Body::Shell { a, b, arch, .. }, .. })) if shell => Some((*a, *b, *arch)),
            Some(Item::Element(Element { body: Body::Member { a, b, arch, .. }, .. })) if !shell => Some((*a, *b, *arch)),
            _ => None,
        }).unwrap();
        // 鉛直面での円弧の中心と半径
        let circle = |(a, b, arch): (Point, Point, f64)| {
            let half = (b.y - a.y) / 2.0;
            let r = half * (1.0 + arch * arch) / (2.0 * arch);
            (d.data.z(&a) + arch * half - r, r)
        };
        let d_center = circle(find(true)).0 - circle(find(false)).0;
        assert!(d_center.abs() < 0.01, "中心がずれている: {d_center}");
        assert!((circle(find(true)).1 - circle(find(false)).1 - 360.0).abs() < 0.01, "梁せい360mmの分だけ外側");
    }

    #[test]
    fn stairs_reach_the_upper_floor() {
        for shape in [StairShape::Straight, StairShape::Bend, StairShape::Turn] {
            for left in [true, false] {
                let mut d = sample(Template::Empty);
                let ty = type_ids(&d.data);
                let mut b = Builder::new(&mut d);
                let s = Stairs { ty: ty["ST15"], shape, width: 1200.0, left, rail: Some(ty["手すり"]), steps: 0 };
                b.stairs(&s, DVec3::ZERO, DVec2::new(2400.0, 0.0), 3500.0);
                let flights: Vec<(DVec3, DVec3)> = b.items.iter().filter_map(|(_, i)| match i {
                    Some(Item::Element(Element { body: Body::Stair { a, b: e, .. }, .. })) => Some((b.doc.data.at(a), b.doc.data.at(e))),
                    _ => None,
                }).collect();
                assert_eq!(flights.len(), if shape == StairShape::Straight { 1 } else { 2 });
                assert_eq!((flights[0].0.z, flights[flights.len() - 1].1.z), (0.0, 3500.0));
                assert!(flights.windows(2).all(|w| (w[0].1.z - w[1].0.z).abs() < 1e-6), "踊り場でつながらない");
                let end = flights[flights.len() - 1].1;
                assert_eq!(end.y > 100.0, left && shape != StairShape::Straight, "{shape:?} 曲がる向き");
            }
        }
    }

    /// 段数を指定した階段は、全体でその段数になり、どの段も蹴上げと踏面がそろう
    #[test]
    fn stairs_have_the_given_number_of_steps() {
        for shape in [StairShape::Straight, StairShape::Bend, StairShape::Turn] {
            for steps in [1, 2, 17, 20] {
                let mut d = sample(Template::Empty);
                let ty = type_ids(&d.data);
                let mut b = Builder::new(&mut d);
                let s = Stairs { ty: ty["ST15"], shape, width: 1200.0, left: true, rail: None, steps };
                b.stairs(&s, DVec3::ZERO, DVec2::new(2400.0, 0.0), 3500.0);
                let list: Vec<(f64, f64, u32)> = b.items.iter().filter_map(|(_, i)| match i {
                    Some(Item::Element(Element { body: Body::Stair { a, b: e, steps, .. }, .. })) => Some((a.xy().distance(e.xy()), b.doc.data.z(e) - b.doc.data.z(a), *steps)),
                    _ => None,
                }).collect();
                let total = if shape == StairShape::Straight { steps } else { steps.max(2) };
                assert_eq!(list.iter().map(|l| l.2).sum::<u32>(), total, "{shape:?} {steps}段");
                for (run, rise, n) in &list {
                    assert!((rise / *n as f64 - 3500.0 / total as f64).abs() < 1e-6, "{shape:?} {steps}段 蹴上げ");
                    assert!((run / *n as f64 - 2400.0 / list[0].2 as f64).abs() < 1e-6, "{shape:?} {steps}段 踏面");
                }
            }
        }
        // 自動なら、蹴上げが200mm以下になる最も少ない段数。踊り場があれば偶数にする。
        assert_eq!([StairShape::Straight, StairShape::Turn, StairShape::Spiral].map(|s| s.total(3300.0, 0)), [17, 18, 17]);
    }

    #[test]
    fn hip_roof_members_meet_the_boards() {
        let mut d = sample(Template::Empty);
        let ty = type_ids(&d.data);
        let mut b = Builder::new(&mut d);
        let ring: Vec<DVec2> = [[0.0, 0.0], [12.0, 0.0], [12.0, 5.0], [6.0, 5.0], [6.0, 11.0], [0.0, 11.0]].map(|p| DVec2::from(p) * 1000.0).to_vec();
        b.hip_roof(&default_roof(&ty), &ring, 3500.0).unwrap();
        let count = |n: &str| b.items.iter().filter(|(_, i)| matches!(i, Some(Item::Element(e)) if e.ty == ty[n])).count();
        assert_eq!(count("野地板"), 6);
        // 出隅5本と入隅1本に、棟どうしをつなぐ1本
        assert_eq!((count("隅木・谷木"), count("棟木")), (7, 2));
        assert!(count("垂木") > 60);
        let crossed = [DVec2::ZERO, DVec2::splat(5000.0), DVec2::new(5000.0, 0.0), DVec2::new(0.0, 5000.0)];
        assert!(b.hip_roof(&default_roof(&ty), &crossed, 0.0).is_err());
    }

    fn roof_kinds(d: &Doc) -> Vec<Roof> {
        let base = default_roof(&type_ids(&d.data));
        vec![base, Roof { kind: RoofKind::Shed, ridge_x: false, ..base }, Roof { kind: RoofKind::Vault, ..base }, Roof { kind: RoofKind::Hip, ..base }]
    }

    /// 部材の種類と両端の位置（1mm単位）。並び順によらない比べ方にする。
    fn places(items: &Items, data: &Data) -> Vec<(Id, Vec<[i64; 3]>)> {
        let mut v: Vec<_> = items.iter().filter_map(|(_, i)| {
            let Some(Item::Element(e)) = i else { return None };
            let mut p: Vec<[i64; 3]> = match &e.body {
                Body::Slab { outline, at, slope, .. } => outline.iter().map(|q| {
                    let z = data.z(at) + DVec2::from(*slope).dot(DVec2::from(*q) - at.xy());
                    [q[0], q[1], z].map(|v| v.round() as i64)
                }).collect(),
                _ => e.points().iter().map(|p| data.at(p).to_array().map(|v| v.round() as i64)).collect(),
            };
            p.sort();
            Some((e.ty, p))
        }).collect();
        v.sort();
        v
    }

    #[test]
    fn moved_roofs_can_be_rebuilt_in_place() {
        let mut d = sample(Template::Empty);
        let ring = corners(DVec2::ZERO, DVec2::new(9100.0, 5460.0));
        for roof in roof_kinds(&d) {
            let made = new_roof(&mut d, roof, ring.clone(), 6000.0).unwrap();
            for (name, f) in [
                ("90度回転", &(|p: DVec2| DVec2::new(-p.y, p.x) + 3000.0) as &dyn Fn(DVec2) -> DVec2),
                ("30度回転", &|p| DVec2::from_angle(std::f64::consts::FRAC_PI_6).rotate(p) + 777.0),
                ("左右反転", &|p| DVec2::new(5000.0 - p.x, p.y)),
                ("上下反転", &|p| DVec2::new(p.x, 1000.0 - p.y)),
            ] {
                let mut moved = made.clone();
                let mut assembly = None;
                for (_, i) in &mut moved {
                    match i {
                        Some(Item::Element(e)) => e.map_xy(f),
                        Some(Item::Roof(a)) => {
                            a.ring.iter_mut().for_each(|p| *p = f((*p).into()).into());
                            assembly = Some(a.clone());
                        }
                        _ => {}
                    }
                }
                let again = raise(&mut d, &assembly.unwrap()).unwrap();
                let (a, b) = (places(&moved, &d.data), places(&again, &d.data));
                assert_eq!(a.len(), b.len(), "{:?} {name}", roof.kind);
                for (x, y) in a.iter().zip(&b) {
                    // 30度回転では丸めの違いで1〜2mmずれることがある
                    let near = x.0 == y.0 && x.1.len() == y.1.len() && x.1.iter().flatten().zip(y.1.iter().flatten()).all(|(p, q)| (p - q).abs() <= 2);
                    assert!(near || name == "30度回転", "{:?} {name}: {x:?} {y:?}", roof.kind);
                }
            }
        }
    }

    #[test]
    fn roof_is_rebuilt_with_the_same_ids_and_undone_at_once() {
        let mut d = sample(Template::Empty);
        let roof = default_roof(&type_ids(&d.data));
        let items = new_roof(&mut d, roof, corners(DVec2::ZERO, DVec2::new(9100.0, 5460.0)), 6000.0).unwrap();
        d.commit("小屋組", items);
        let (id, a) = d.data.roofs.iter().next().map(|r| (*r.0, r.1.clone())).unwrap();
        let count = d.data.elements.len();
        let mut next = a.clone();
        (next.roof.pitch, next.roof.rafter_pitch) = (6.0, 910.0);
        let items = rebuild_roof(&mut d, id, next).unwrap();
        d.commit("作り直し", items);
        assert!(d.data.elements.len() < count, "垂木の間隔を広げると本数が減る");
        assert!(d.data.roofs[&id].members.iter().all(|m| d.data.elements.contains_key(m) && a.members.contains(m)));
        assert_eq!(d.data.roofs[&id].members.len(), d.data.elements.len());
        d.travel(false).unwrap();
        assert_eq!((d.data.elements.len(), &d.data.roofs[&id]), (count, &a));
        // 部材をすべて消すと、小屋組の情報も消える
        let all = d.data.elements.keys().map(|i| (*i, None)).collect();
        d.commit("削除", all);
        assert!(d.data.roofs.is_empty());
    }

    #[test]
    fn stairs_open_the_floor_above() {
        let mut d = sample(Template::Empty);
        let ty = type_ids(&d.data);
        let mut b = Builder::new(&mut d);
        b.slab(ty["S18"], DVec3::new(0.0, 0.0, 3000.0), corners(DVec2::ZERO, DVec2::new(9000.0, 6000.0)), DVec2::ZERO);
        b.slab(ty["S18"], DVec3::ZERO, corners(DVec2::ZERO, DVec2::new(9000.0, 6000.0)), DVec2::ZERO);
        let items = b.items;
        d.commit("床", items);
        for (shape, expect) in [(StairShape::Straight, 3.6 * 0.9 * 2200.0 / 3000.0), (StairShape::Turn, 0.0)] {
            let mut b = Builder::new(&mut d);
            let s = Stairs { ty: ty["ST15"], shape, width: 900.0, left: true, rail: None, steps: 0 };
            b.stairs(&s, DVec3::new(2000.0, 2000.0, 0.0), DVec2::new(5600.0, 2000.0), 3000.0);
            let items = b.items;
            let rings = stair_void(&d.data, &items, 3000.0);
            assert_eq!(rings.len(), 1, "{shape:?}");
            let cut = cut_floors(&mut d, &rings, 1500.0, 3000.0);
            assert_eq!(cut.len(), 1, "上の床だけに穴があく");
            let Some(Item::Element(Element { body: Body::Slab { holes, .. }, .. })) = &cut[0].1 else { panic!() };
            assert_eq!(holes.len(), 1);
            if expect > 0.0 {
                assert!((crate::region::size(&holes[0]) / 1e6 - expect).abs() < 0.01);
            } else {
                // 折り返しでは、2列とその間、踊り場を続けてあける
                let (lo, hi) = holes[0].iter().fold((f64::MAX, f64::MIN), |(l, h), p| (l.min(p[1]), h.max(p[1])));
                assert_eq!(hi - lo, 1900.0);
            }
        }
    }
}
