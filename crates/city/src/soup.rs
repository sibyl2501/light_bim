//! 面を三角形に分けて集め、建物の部材（取り込んだ立体）に直す。長さは m。

use light_bim::asset::Shape3;
use glam::{DVec2, DVec3};
use std::collections::HashMap;
use std::sync::Arc;

/// 三角形の集まり。idx は pos の番号で、3つずつで三角形になる。
#[derive(Default, Clone)]
pub struct Soup {
    pub pos: Vec<DVec3>,
    pub idx: Vec<u32>,
    /// 頂点ごとの素材（geometry.rs の番号）
    pub mat: Vec<u8>,
}

/// 多角形の法線。長さは面積の2倍。
pub fn normal(r: &[DVec3]) -> DVec3 {
    (1..r.len().max(2) - 1).map(|i| (r[i] - r[0]).cross(r[i + 1] - r[0])).sum()
}

impl Soup {
    /// mid を原点にした立体。細かい形と原点をそろえた、粗い形（Shape3::coarse）に使う。
    pub fn around(self, mid: DVec3) -> Arc<Shape3> {
        let mut s = Shape3::default();
        s.pos = self.pos.iter().map(|p| (*p - mid).as_vec3().into()).collect();
        (s.idx, s.mat) = (self.idx, self.mat);
        Arc::new(s)
    }

    /// 外周と穴でできた平らな面。外周が反時計回りに見える側が表。
    pub fn face(&mut self, rings: &[Vec<DVec3>], mat: u8) {
        let n = normal(&rings[0]).normalize_or_zero();
        if n == DVec3::ZERO {
            return;
        }
        // 面を正面から見た座標に直して、三角形に分ける
        let u = if n.z.abs() > 0.9 { DVec3::Y.cross(n) } else { DVec3::Z.cross(n) }.normalize();
        let v = n.cross(u);
        let flat: Vec<f64> = rings.iter().flatten().flat_map(|p| [p.dot(u), p.dot(v)]).collect();
        let mut holes = vec![];
        rings[..rings.len() - 1].iter().fold(0, |at, r| {
            holes.push(at + r.len());
            at + r.len()
        });
        let Ok(tris) = earcutr::earcut(&flat, &holes, 2) else { return };
        let base = self.pos.len() as u32;
        self.pos.extend(rings.iter().flatten());
        self.mat.resize(self.pos.len(), mat);
        for t in tris.chunks_exact(3) {
            let q = |i: usize| DVec2::new(flat[t[i] * 2], flat[t[i] * 2 + 1]);
            let ccw = (q(1) - q(0)).perp_dot(q(2) - q(0)) > 0.0;
            let t = if ccw { [t[0], t[1], t[2]] } else { [t[0], t[2], t[1]] };
            self.idx.extend(t.map(|i| base + i as u32));
        }
    }

    /// 壁に付ける箱。o を手前の左下とし、u、v、w の3辺で表す。壁に接する裏の面は作らない。
    pub fn slab(&mut self, o: DVec3, u: DVec3, v: DVec3, w: DVec3, mat: u8) {
        let p = |a: f64, b: f64, c: f64| o + u * a + v * b + w * c;
        let base = self.pos.len() as u32;
        // w は壁から外へ向かう
        let list = [p(0., 0., 0.), p(1., 0., 0.), p(1., 1., 0.), p(0., 1., 0.), p(0., 0., 1.), p(1., 0., 1.), p(1., 1., 1.), p(0., 1., 1.)];
        self.pos.extend(list);
        self.mat.resize(self.pos.len(), mat);
        for q in [[4, 5, 6, 7], [0, 1, 5, 4], [1, 2, 6, 5], [2, 3, 7, 6], [3, 0, 4, 7]] {
            self.idx.extend([q[0], q[1], q[2], q[0], q[2], q[3]].map(|i| base + i));
        }
    }

    /// 底のない箱。lo〜hi は、中心を c とし、a の向きに回した座標。
    pub fn block(&mut self, c: DVec3, a: DVec2, lo: DVec3, hi: DVec3, mat: u8) {
        let (x, y) = (a.extend(0.0), a.perp().extend(0.0));
        let o = c + x * lo.x + y * lo.y + DVec3::Z * lo.z;
        self.slab(o, x * (hi.x - lo.x), y * (hi.y - lo.y), DVec3::Z * (hi.z - lo.z), mat);
    }

    /// 円柱。底の面は作らない。
    pub fn column(&mut self, c: DVec3, r: f64, tall: f64, mat: u8) {
        const N: usize = 14;
        let at = |i: usize| (DVec2::from_angle(i as f64 / N as f64 * std::f64::consts::TAU) * r).extend(0.0) + c;
        let up = DVec3::Z * tall;
        for i in 0..N {
            self.face(&[vec![at(i), at(i + 1), at(i + 1) + up, at(i) + up]], mat);
        }
        self.face(&[(0..N).map(|i| at(i) + up).collect()], mat);
    }

    pub fn append(&mut self, o: Soup) {
        let base = self.pos.len() as u32;
        self.pos.extend(o.pos);
        self.mat.extend(o.mat);
        self.idx.extend(o.idx.iter().map(|i| i + base));
    }

    /// 上を向いた面を真上から見た面積（m²）
    #[cfg(test)]
    pub fn seen_from_above(&self) -> f64 {
        self.idx.chunks_exact(3).map(|t| normal(&[0, 1, 2].map(|i| self.pos[t[i] as usize])).z.max(0.0) / 2.0).sum()
    }

    /// size ごとの区画に分ける。離れた所をまとめて描画から外せるようにするため。
    pub fn tiles(&self, size: f64) -> Vec<Soup> {
        let mut out: std::collections::BTreeMap<(i64, i64), (Soup, HashMap<u32, u32>)> = Default::default();
        for t in self.idx.chunks_exact(3) {
            let c = t.iter().map(|i| self.pos[*i as usize]).sum::<DVec3>() / 3.0 / size;
            let (s, map) = out.entry((c.x.floor() as i64, c.y.floor() as i64)).or_default();
            for i in t {
                let k = *map.entry(*i).or_insert_with(|| {
                    s.pos.push(self.pos[*i as usize]);
                    s.mat.push(self.mat[*i as usize]);
                    s.pos.len() as u32 - 1
                });
                s.idx.push(k);
            }
        }
        out.into_values().map(|s| s.0).collect()
    }

    /// 取り込んだ立体の形と、その中心。angle（ラジアン）だけ回して置くと、元の向きになる。
    pub fn shape(&self, angle: f64) -> Option<(DVec3, Shape3)> {
        let back = DVec2::from_angle(-angle);
        let turned: Vec<DVec3> = self.pos.iter().map(|p| back.rotate(p.truncate()).extend(p.z)).collect();
        let (lo, hi) = turned.iter().fold((DVec3::MAX, DVec3::MIN), |(l, h), p| (l.min(*p), h.max(*p)));
        if self.idx.is_empty() {
            return None;
        }
        let mid = (lo + hi) / 2.0;
        let mut s = Shape3::default();
        // 同じ位置と素材の頂点をまとめ、面積のなくなった三角形を除く
        let mut at: HashMap<([i64; 3], u8), u32> = HashMap::new();
        let map: Vec<u32> = turned.iter().zip(&self.mat).map(|(p, m)| {
            let q = *p - mid;
            *at.entry((q.to_array().map(|v| (v * 1000.0).round() as i64), *m)).or_insert_with(|| {
                s.pos.push(q.as_vec3().into());
                s.mat.push(*m);
                s.pos.len() as u32 - 1
            })
        }).collect();
        s.idx = self.idx.chunks_exact(3).map(|t| [0, 1, 2].map(|i| map[t[i] as usize])).filter(|t| t[0] != t[1] && t[1] != t[2] && t[2] != t[0]).flatten().collect();
        let mid = DVec2::from_angle(angle).rotate(mid.truncate()).extend(mid.z);
        (!s.idx.is_empty()).then_some((mid, s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faces_keep_their_front_side() {
        let p = DVec3::new;
        let mut s = Soup::default();
        // 南を向いた壁と、その中の窓の穴
        let hole = vec![p(1.0, 0.0, 1.0), p(1.0, 0.0, 2.0), p(3.0, 0.0, 2.0), p(3.0, 0.0, 1.0)];
        s.face(&[vec![p(0.0, 0.0, 0.0), p(4.0, 0.0, 0.0), p(4.0, 0.0, 3.0), p(0.0, 0.0, 3.0)], hole], 0);
        let total: DVec3 = s.idx.chunks_exact(3).map(|t| normal(&[0, 1, 2].map(|i| s.pos[t[i] as usize]))).sum();
        assert!(total.distance(p(0.0, -20.0, 0.0)) < 1e-9, "{total}");
    }

    #[test]
    fn blocks_face_outward_and_turn_back() {
        let mut s = Soup::default();
        let a = DVec2::from_angle(0.5);
        s.block(DVec3::new(100.0, 50.0, 3.0), a, DVec3::new(-2.0, -1.0, 0.0), DVec3::new(2.0, 1.0, 4.0), 0);
        let mid = DVec3::new(100.0, 50.0, 5.0);
        for t in s.idx.chunks_exact(3) {
            let t = [0, 1, 2].map(|i| s.pos[t[i] as usize]);
            assert!(normal(&t).dot(t[0] - mid) > 0.0);
        }
        let (at, shape) = s.shape(0.5).unwrap();
        assert!(at.distance(mid) < 1e-9);
        let half = shape.half();
        assert!((half - glam::Vec3::new(2.0, 1.0, 2.0)).length() < 1e-5, "{half}");
    }
}
