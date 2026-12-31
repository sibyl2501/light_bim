//! 夜の照明。光る面（仕上げの「発光面」）と、照明器具の部品を並べる。長さは m。
//!
//! 光る面は、日が沈むと、その色で光る。看板や線状の照明のように、数が多いか、色のあるものに使う。
//! 足元を明るく照らすものには、照明器具の部品を使う。配置と明るさは、実際の照明の調査によらない推定。

use super::deck;
use super::land::inside;
use super::soup::Soup;
use super::street::{Spot, Thing, pick};
use light_bim::geometry::BASE;
use light_bim::region::Region;
use glam::{DVec2, DVec3};

/// 光る色
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Glow {
    /// 事務室、店、道路、橋、建物の外側を照らす、青みのある白い光。夜景の基本の色にする。
    White,
    /// 電球色。飲食店や客室と、たまにある黄色い階や店先
    Warm,
    Red,
    /// 車の前照灯
    Beam,
    /// 川沿いの橋脚と護岸を照らす青い光
    Blue,
}

impl Glow {
    pub fn tint(self) -> (&'static str, [u8; 3]) {
        match self {
            Glow::White => ("白", [212, 231, 255]),
            Glow::Warm => ("電球色", [255, 206, 142]),
            Glow::Red => ("赤", [255, 38, 30]),
            Glow::Beam => ("前照灯", [242, 247, 255]),
            Glow::Blue => ("青", [16, 34, 176]),
        }
    }
}

/// 事務室や店の、階ごとの光の色。seed は建物、k は階の番号。
/// 電球色の階が続かないように、RUN 階ごとに、多くても1つだけにする。
pub fn floor_glow(seed: usize, k: usize) -> Glow {
    const RUN: usize = 6;
    let n = seed * 61 + k / RUN;
    let warm = pick(n, 407) < 0.8 && k % RUN == (pick(n, 408) * RUN as f64) as usize;
    if warm { Glow::Warm } else { Glow::White }
}

/// 色ごとに集めた、光る面
#[derive(Default)]
pub struct Night {
    pub lit: std::collections::BTreeMap<Glow, Soup>,
    /// 線状の照明を収める、灰色の枠
    pub frame: Soup,
}

impl Night {
    pub fn of(&mut self, g: Glow) -> &mut Soup {
        self.lit.entry(g).or_default()
    }

    /// 床の縁に沿って、手すりの足元に入れた細い光
    pub fn edge(&mut self, g: Glow, list: &[Region], z: f64, open: impl Fn(DVec2) -> bool) {
        deck::guard(self.of(g), list, z, 0.04, 0.03, open);
    }

    /// 輪郭 ring の、壁の外側に沿った帯。need が真の辺にだけ付ける。
    pub fn band(&mut self, g: Glow, ring: &[DVec2], z: (f64, f64), out: f64, need: impl Fn(DVec2, DVec2) -> bool) {
        let ccw = light_bim::roof::area(ring) > 0.0;
        for i in 0..ring.len() {
            let (mut a, mut b) = (ring[i], ring[(i + 1) % ring.len()]);
            if !ccw {
                (a, b) = (b, a);
            }
            let d = (b - a).normalize_or_zero();
            if a.distance(b) > 2.0 && need((a + b) / 2.0, -d.perp()) {
                self.of(g).block(a.extend(0.0), d, DVec3::new(0.3, -out, z.0), DVec3::new(a.distance(b) - 0.3, -out + 0.12, z.1), BASE);
            }
        }
    }

    /// 高い建物の屋上の角に付ける、赤い航空障害灯
    pub fn beacons(&mut self, ring: &[DVec2], z: f64) {
        let (lo, hi) = super::land::bounds(ring.iter().copied());
        let c = (lo + hi) / 2.0;
        let mut used: Vec<DVec2> = vec![];
        for p in ring {
            let q = *p + (c - *p).normalize_or_zero() * 1.2;
            if inside(q, ring) && used.iter().all(|u| u.distance(q) > 18.0) {
                used.push(q);
                self.of(Glow::Red).block(q.extend(z + 1.6), DVec2::X, DVec3::new(-0.16, -0.16, 0.0), DVec3::new(0.16, 0.16, 0.34), BASE);
            }
        }
    }

    /// 車の前照灯と尾灯。部品の車は、正面が -y を向き、長さは約 4.5m。
    pub fn cars(&mut self, list: &[Spot]) {
        for t in list.iter().filter(|t| t.of == Thing::Car) {
            let d = DVec2::from_angle(t.angle.to_radians());
            for (g, y0, y1) in [(Glow::Beam, -2.36, -2.30), (Glow::Red, 2.30, 2.36)] {
                for x in [-0.62, 0.62] {
                    self.of(g).block(t.at, d, DVec3::new(x - 0.16, y0, 0.60), DVec3::new(x + 0.16, y1, 0.74), BASE);
                }
            }
        }
    }

    /// 線 a〜b に沿った、下を向いた細長い照明
    pub fn strip(&mut self, g: Glow, a: DVec3, b: DVec3, wide: f64) {
        let n = (b - a).truncate().normalize_or_zero().perp().extend(0.0) * wide / 2.0;
        self.of(g).face(&[vec![a + n, b + n, b - n, a - n]], BASE);
    }

    /// ホームなど、細長い範囲の天井に、向き u の線状の照明を並べる
    pub fn rows(&mut self, g: Glow, list: &[Region], u: DVec2, z: f64, gap: DVec2, wide: f64) {
        for p in deck::posts(list, u.to_angle(), gap.min_element(), |_| true) {
            let (a, b) = (p - u * gap.x * 0.4, p + u * gap.x * 0.4);
            if deck::within(a, list) && deck::within(b, list) {
                self.strip(g, a.extend(z), b.extend(z), wide);
                self.frame.block(a.extend(z + 0.01), u, DVec3::new(-0.05, -wide / 2.0 - 0.04, 0.0), DVec3::new(a.distance(b) + 0.05, wide / 2.0 + 0.04, 0.14), BASE);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_few_floors_are_warm() {
        let warm = |seed: usize| (0..24).filter(|k| floor_glow(seed, *k) == Glow::Warm).count();
        let all: Vec<usize> = (0..200).map(warm).collect();
        assert!(all.iter().all(|n| *n <= 4));
        let share = all.iter().sum::<usize>() as f64 / 4800.0;
        assert!((0.10..0.17).contains(&share), "{share}");
    }

    #[test]
    fn lamps_sit_on_the_outside_and_face_down() {
        let ring = light_bim::build::corners(DVec2::ZERO, DVec2::new(40.0, 20.0));
        let mut n = Night::default();
        n.band(Glow::Warm, &ring, (3.0, 3.3), 0.3, |p, out| p.y < 0.1 && out.y < 0.0);
        assert!(n.of(Glow::Warm).pos.iter().all(|p| p.y < 0.0 && p.y > -0.31), "壁の外側にない");
        n.beacons(&ring, 100.0);
        assert!(n.of(Glow::Red).pos.iter().all(|p| inside(p.truncate(), &ring)));
        n.strip(Glow::White, DVec3::new(0.0, 0.0, 3.0), DVec3::new(5.0, 0.0, 3.0), 0.3);
        assert_eq!(n.of(Glow::White).seen_from_above(), 0.0);
    }

    #[test]
    fn head_lamps_lead_the_car() {
        // 東へ走る車：正面は -y なので、90度回すと +x を向く
        let car = Spot { of: Thing::Car, at: DVec3::ZERO, angle: crate::street::heading(DVec2::X) };
        let mut n = Night::default();
        n.cars(&[car]);
        assert!(n.of(Glow::Beam).pos.iter().all(|p| p.x > 2.0) && n.of(Glow::Red).pos.iter().all(|p| p.x < -2.0));
    }
}
