//! 梅田の HEP FIVE の屋上にある観覧車。長さは m。

use crate::city::gml;
use crate::city::night::{Glow, Night};
use crate::city::site::{METAL, Yard, plain};
use crate::city::soup::Soup;
use crate::city::station::bar;
use crate::doc::*;
use crate::geometry::{BASE, WINDOW};
use glam::{DVec2, DVec3};
use std::f64::consts::TAU;

/// 建物の屋上の高さ
const ROOF: f64 = 45.3;

/// HEP FIVE の観覧車。中心、輪の向き、半径は、PLATEAU の屋根の点から求めた。
pub struct Wheel {
    /// 軸の位置
    pub c: DVec3,
    pub d: DVec2,
    r: f64,
}

/// 位置は、街の原点からの m
pub const WHEEL: Wheel = Wheel { c: DVec3::new(330.6, 109.7, 60.0), d: DVec2::new(0.99774, 0.06717), r: 33.0 };

impl Wheel {
    /// 赤い骨組みとゴンドラ、白い支柱
    fn build(&self, foot: f64) -> (Soup, Soup) {
        let (mut red, mut white) = (Soup::default(), Soup::default());
        let n = self.d.perp();
        const N: usize = 52;
        let at = |i: usize, r: f64, s: f64| {
            let a = i as f64 / N as f64 * TAU;
            self.c + (self.d * a.cos() * r + n * s).extend(a.sin() * r)
        };
        for s in [-1.5, 1.5] {
            for i in 0..N {
                bar(&mut red, at(i, self.r, s), at(i + 1, self.r, s), 0.35, 0.35);
                bar(&mut red, at(i, self.r - 3.0, s), at(i + 1, self.r - 3.0, s), 0.25, 0.25);
                let (a, b) = if i % 2 == 0 { (self.r, self.r - 3.0) } else { (self.r - 3.0, self.r) };
                bar(&mut red, at(i, a, s), at(i + 1, b, s), 0.14, 0.14);
                if i % 4 == 0 {
                    bar(&mut red, self.c + (n * s).extend(0.0), at(i, self.r - 3.0, s), 0.22, 0.22);
                }
            }
        }
        for i in 0..N {
            bar(&mut red, at(i, self.r, -1.5), at(i, self.r, 1.5), 0.2, 0.2);
            let q = at(i, self.r + 0.6, 0.0) - DVec3::Z * 1.9;
            red.block(q, self.d, DVec3::new(-0.75, -0.95, 0.0), DVec3::new(0.75, 0.95, 1.9), BASE);
            red.block(q + DVec3::Z * 0.75, self.d, DVec3::new(-0.78, -0.98, 0.0), DVec3::new(0.78, 0.98, 0.85), WINDOW);
        }
        // 軸と、両側の三角の支柱
        bar(&mut white, self.c - (n * 3.6).extend(0.0), self.c + (n * 3.6).extend(0.0), 1.6, 1.6);
        for s in [-3.4, 3.4] {
            for x in [-9.0, 9.0] {
                bar(&mut white, (self.c.truncate() + self.d * x + n * s * 1.25).extend(foot), self.c + (n * s).extend(0.0), 1.0, 1.0);
            }
        }
        (red, white)
    }
    /// 建物の屋根のうち、観覧車の形に当たる面か
    pub fn covers(&self, f: &gml::Face) -> bool {
        let r = &f.rings[0];
        let top = r.iter().map(|p| p.z).fold(f64::MIN, f64::max);
        // 輪を含む鉛直面の近くで、かつ輪の幅に収まるもの。幅を限らないと、面の延長線上にある離れた建物の壁まで除いてしまう。
        top > 56.0 && r.iter().map(|p| p.truncate() - self.c.truncate()).all(|q| q.dot(self.d.perp()).abs() < 7.0 && q.dot(self.d).abs() < self.r + 7.0)
    }
}

/// 元のデータの屋根から観覧車の形を除いた所を、屋上の床でふさぐ
pub fn patch(top: &mut Soup) {
    top.block(WHEEL.c.with_z(0.0), WHEEL.d, DVec3::new(-36.0, -4.6, 44.6), DVec3::new(36.0, 4.6, ROOF), BASE);
}

/// 観覧車と、その照明
pub fn build(s: &mut Yard, night: &mut Night) {
    let (red, white) = WHEEL.build(ROOF);
    let angle = WHEEL.d.to_angle();
    let id = s.ty(plain("観覧車", Role::Object, Material::Steel, 1, [196, 34, 40], METAL));
    s.lump(id, &red, angle);
    // 骨組みに並ぶ電球と、内側の輪の赤い光
    let n = WHEEL.d.perp();
    for i in 0..104 {
        let a = DVec2::from_angle(i as f64 / 104.0 * TAU);
        for side in [-1.75, 1.75] {
            let at = |r: f64| WHEEL.c + (WHEEL.d * a.x * r + n * side).extend(a.y * r);
            night.of(Glow::White).block(at(WHEEL.r) - DVec3::Z * 0.12, WHEEL.d, DVec3::new(-0.12, -0.12, 0.0), DVec3::new(0.12, 0.12, 0.24), BASE);
            if i % 8 == 0 {
                for k in 1..12 {
                    night.of(Glow::Red).block(at(k as f64 * 2.5) - DVec3::Z * 0.15, WHEEL.d, DVec3::new(-0.15, -0.1, 0.0), DVec3::new(0.15, 0.1, 0.3), BASE);
                }
            }
        }
    }
    let id = s.ty(plain("観覧車の支柱", Role::Object, Material::Steel, 1, [222, 222, 220], METAL));
    s.lump(id, &white, angle);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wheel_stands_on_the_roof() {
        let (red, white) = WHEEL.build(ROOF);
        let top = red.pos.iter().map(|p| p.z).fold(f64::MIN, f64::max);
        assert!((93.0..97.0).contains(&top) && white.pos.iter().all(|p| p.z > 44.0), "{top}");
        let bottom = red.pos.iter().map(|p| p.z).fold(f64::MAX, f64::min);
        assert!(bottom > 23.0, "{bottom}");
    }

    #[test]
    fn walls_of_distant_buildings_are_kept() {
        let wall = |x: f64| gml::Face { side: gml::Side::Wall, rings: vec![[(0.0, 50.0), (5.0, 50.0), (5.0, 60.0), (0.0, 60.0)].map(|q| (WHEEL.c.truncate() + WHEEL.d * (x + q.0)).extend(q.1)).to_vec()] };
        assert!(WHEEL.covers(&wall(-30.0)) && WHEEL.covers(&wall(25.0)));
        assert!(!WHEEL.covers(&wall(-360.0)));
    }
}
