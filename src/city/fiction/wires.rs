//! 電柱と配電線、山を越える送電線の鉄塔。長さは m。

use crate::city::classic::lathe;
use crate::city::site::{METAL, Yard, plain};
use crate::city::soup::Soup;
use crate::doc::{Material, Role};
use crate::geometry::BASE;
use glam::{DVec2, DVec3, dvec3};

/// 電柱や鉄塔をまとめて作る
#[derive(Default)]
pub struct Wires {
    pole: Soup,
    gear: Soup,
    wire: Soup,
    tower: Soup,
}

/// 太さ r の、3面だけの細い線
fn thread(out: &mut Soup, a: DVec3, b: DVec3, r: f64) {
    let u = (b - a).normalize_or_zero();
    let v = u.cross(DVec3::Z).normalize_or(DVec3::X);
    let w = v.cross(u);
    let p = |o: DVec3, k: usize| { let t = k as f64 / 3.0 * std::f64::consts::TAU; o + (v * t.cos() + w * t.sin()) * r };
    for k in 0..3 {
        out.face(&[vec![p(a, k), p(b, k), p(b, k + 1)]], BASE);
        out.face(&[vec![p(a, k), p(b, k + 1), p(a, k + 1)]], BASE);
    }
}

/// a から b へ、中央が sag だけ垂れる線
fn hang(out: &mut Soup, a: DVec3, b: DVec3, sag: f64, r: f64, n: usize) {
    let at = |i: usize| { let t = i as f64 / n as f64; a.lerp(b, t) - DVec3::Z * sag * 4.0 * t * (1.0 - t) };
    (0..n).for_each(|i| thread(out, at(i), at(i + 1), r));
}

impl Wires {
    /// 点の並びに沿って電柱を立て、間に電線を張る
    pub fn street(&mut self, line: &[DVec3]) {
        const TALL: f64 = 11.0;
        // 横木の高さと、線の位置
        const ARMS: [(f64, [f64; 3]); 2] = [(10.4, [-0.9, 0.1, 0.9]), (8.6, [-0.7, 0.3, 0.7])];
        let side = |i: usize| (line[(i + 1).min(line.len() - 1)] - line[i.saturating_sub(1)]).truncate().normalize_or(DVec2::X).perp();
        for (i, p) in line.iter().enumerate() {
            let n = side(i);
            lathe(&mut self.pole, p.truncate(), 0.0, 8, &[(0.19, p.z - 0.3), (0.12, p.z + TALL), (0.0, p.z + TALL + 0.02)]);
            for (z, _) in ARMS {
                self.gear.block(*p, n, dvec3(-1.05, -0.06, z - 0.1), dvec3(1.05, 0.06, z), BASE);
            }
            // 変圧器と、碍子
            if i % 2 == 0 {
                for s in [-0.42, 0.42] {
                    self.gear.column(*p + (n * s + n.perp() * 0.35).extend(7.0), 0.28, 0.95, BASE);
                }
            }
            for (z, xs) in ARMS {
                for x in xs {
                    self.gear.column(*p + (n * x).extend(z), 0.05, 0.2, BASE);
                }
            }
            if i > 0 {
                let q = line[i - 1];
                let m = side(i - 1);
                for (z, xs) in ARMS {
                    for x in xs {
                        hang(&mut self.wire, q + (m * x).extend(z + 0.2), *p + (n * x).extend(z + 0.2), 0.45, 0.022, 5);
                    }
                }
                hang(&mut self.wire, q + DVec3::Z * 6.4, *p + DVec3::Z * 6.4, 0.6, 0.04, 5);
            }
        }
    }

    /// 送電線の鉄塔を並べ、間に電線を張る。点は、足元の中央。
    pub fn pylons(&mut self, line: &[DVec3]) {
        const TALL: f64 = 46.0;
        const ARMS: [(f64, f64); 3] = [(27.0, 8.0), (34.0, 7.0), (41.0, 6.0)];
        let side = |i: usize| (line[(i + 1).min(line.len() - 1)] - line[i.saturating_sub(1)]).truncate().normalize_or(DVec2::X).perp();
        // 高さ z での、四角い塔体の幅の半分
        let half = |z: f64| if z < 25.0 { 4.2 - z * 0.12 } else { 1.2 - (z - 25.0) * 0.03 };
        for (i, p) in line.iter().enumerate() {
            let n = side(i);
            let at = |x: f64, y: f64, z: f64| *p + (n * x + n.perp() * y).extend(z);
            let steps = [-1.5, 6.0, 12.5, 18.5, 25.0, 30.5, 36.0, 41.5, TALL];
            let turn = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
            for w in steps.windows(2) {
                let (a, b) = (half(w[0]), half(w[1]));
                for k in 0..4 {
                    let (c, d) = (turn[k], turn[(k + 1) % 4]);
                    // 四隅の柱、横の材、筋交い
                    thread(&mut self.tower, at(c.0 * a, c.1 * a, w[0]), at(c.0 * b, c.1 * b, w[1]), 0.14);
                    thread(&mut self.tower, at(c.0 * b, c.1 * b, w[1]), at(d.0 * b, d.1 * b, w[1]), 0.08);
                    thread(&mut self.tower, at(c.0 * a, c.1 * a, w[0]), at(d.0 * b, d.1 * b, w[1]), 0.08);
                    thread(&mut self.tower, at(d.0 * a, d.1 * a, w[0]), at(c.0 * b, c.1 * b, w[1]), 0.08);
                }
            }
            for (z, x) in ARMS {
                let w = half(z);
                for s in [-1.0, 1.0] {
                    for y in [-w, w] {
                        thread(&mut self.tower, at(s * w, y, z), at(s * x, 0.0, z + 0.4), 0.1);
                        thread(&mut self.tower, at(s * w, y, z + 2.4), at(s * x, 0.0, z + 0.4), 0.1);
                    }
                    // 吊り下げた碍子と、電線
                    self.gear.column(at(s * x, 0.0, z - 1.8), 0.14, 2.2, BASE);
                    if i > 0 {
                        let (q, m) = (line[i - 1], side(i - 1));
                        hang(&mut self.wire, q + (m * s * x).extend(z - 1.8), at(s * x, 0.0, z - 1.8), q.distance(*p) * 0.035, 0.07, 10);
                    }
                }
            }
            if i > 0 {
                hang(&mut self.wire, line[i - 1] + DVec3::Z * TALL, *p + DVec3::Z * TALL, line[i - 1].distance(*p) * 0.025, 0.05, 10);
            }
        }
    }

    /// 部材として置く。離れた所をまとめて描かずに済むように、300m ごとに分ける。
    pub fn build(self, s: &mut Yard) {
        for (t, m) in [
            (plain("配電線の電柱", Role::Object, Material::Concrete, 2, [150, 148, 142], METAL), &self.pole),
            (plain("配電線の金物", Role::Object, Material::Steel, 1, [92, 96, 98], METAL), &self.gear),
            (plain("架空の電線", Role::Object, Material::Steel, 1, [34, 35, 37], METAL), &self.wire),
            (plain("送電線の鉄塔", Role::Object, Material::Steel, 1, [176, 182, 186], METAL), &self.tower),
        ] {
            let id = s.ty(t);
            m.tiles(300.0).iter().for_each(|t| _ = s.lump(id, t, 0.0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::dvec2;

    #[test]
    fn wires_hang_between_the_poles() {
        let mut w = Wires::default();
        w.street(&[dvec3(0.0, 0.0, 2.0), dvec3(30.0, 0.0, 2.0), dvec3(60.0, 5.0, 3.0)]);
        // 電線は、いちばん低い所でも、車の通れる高さがある
        assert!(w.wire.pos.iter().all(|p| p.z > 2.0 + 5.5 && p.z < 3.0 + 11.0));
        w.pylons(&[dvec3(0.0, 200.0, 0.0), dvec3(260.0, 200.0, 30.0)]);
        assert!(w.tower.pos.iter().all(|p| p.is_finite() && p.truncate().distance(dvec2(130.0, 200.0)) < 145.0));
    }
}
