//! 大通りの上を往復するモノレール。橋脚と2本の軌道桁、駅、4両編成の車両を作り、車両に動きを付ける。長さは m、時刻は秒。

use crate::city::night::{Glow, Night};
use crate::city::site::{METAL, Yard, plain};
use crate::city::soup::Soup;
use crate::doc::*;
use crate::geometry::{BASE, WINDOW};
use glam::{DVec2, DVec3, dvec3};

/// 南北に延びる路線
pub struct Mono {
    /// 路線の中心の x と、両端の y。駅は y = 0 にある。
    pub x: f64,
    pub reach: f64,
    /// 軌道桁の上の面の高さ
    pub high: f64,
}

/// 中心から軌道桁の中心まで、桁の幅と高さ
const APART: f64 = 2.5;
const BEAM: (f64, f64) = (0.8, 1.5);
/// 1両の長さ、両数、車体の幅の半分
const CAR: f64 = 14.6;
const CARS: usize = 4;
const HALF: f64 = 1.45;
/// 駅の長さの半分
const STOP: f64 = 36.0;

/// 運行：駅へ向かう時刻、片道の時間、駅を出る時刻
#[derive(Clone, Copy, Debug)]
struct Run {
    leave: f64,
    run: f64,
    back: f64,
}

/// 南半分と北半分を、それぞれ1編成が往復する
const RUNS: [(f64, Run); 2] = [(-1.0, Run { leave: 5.0, run: 27.0, back: 41.0 }), (1.0, Run { leave: 12.0, run: 27.0, back: 49.0 })];

impl Mono {
    fn at(&self, x: f64, y: f64, z: f64) -> DVec3 {
        dvec3(self.x + x, y, self.high + z)
    }

    /// clear は、橋脚を立ててよい所（交差点の外）か。end は再生の終わりの時刻。
    pub fn build(&self, s: &mut Yard, night: &mut Night, clear: impl Fn(DVec2) -> bool, end: f64) {
        use Material::{Concrete as RC, Panel as PN, Steel as ST};
        let (mut rc, mut white, mut roof, mut glass) = <(Soup, Soup, Soup, Soup)>::default();
        let deck = self.high - 1.0;
        for side in [-1.0, 1.0] {
            let c = side * APART;
            rc.block(self.at(c, 0.0, 0.0), DVec2::X, dvec3(-BEAM.0 / 2.0, -self.reach, -BEAM.1), dvec3(BEAM.0 / 2.0, self.reach, 0.0), BASE);
            let under = [(-0.5, -1.0), (-0.5, 1.0), (0.5, 1.0), (0.5, -1.0)].map(|(x, y)| self.at(c + x * BEAM.0, y * self.reach, -BEAM.1));
            rc.face(&[under.to_vec()], BASE);
        }
        // 橋脚は、30m おきを目安に、交差点を避けて立てる
        let mut y = 6.0 - self.reach;
        while y < self.reach {
            if clear(DVec2::new(self.x, y)) {
                let c = self.at(0.0, y, 0.0);
                rc.block(c, DVec2::X, dvec3(-0.7, -0.8, -self.high), dvec3(0.7, 0.8, -BEAM.1 - 1.0), BASE);
                rc.block(c, DVec2::X, dvec3(-APART - 0.8, -0.8, -BEAM.1 - 1.0), dvec3(APART + 0.8, 0.8, -BEAM.1), BASE);
                let r = [(-1.0, -0.8), (-1.0, 0.8), (1.0, 0.8), (1.0, -0.8)].map(|(x, y)| c + dvec3(x * (APART + 0.8), y, -BEAM.1 - 1.0));
                rc.face(&[r.to_vec()], BASE);
                y += 30.0;
            } else {
                y += 3.0;
            }
        }
        // 駅：両側のホーム、床の裏、ガラスの壁、丸みのある屋根
        for side in [-1.0, 1.0] {
            let (a, b) = (side * (APART + HALF + 0.1), side * (APART + HALF + 5.0));
            let (x0, x1) = (a.min(b), a.max(b));
            white.block(dvec3(self.x, 0.0, deck), DVec2::X, dvec3(x0, -STOP, 0.0), dvec3(x1, STOP, 1.1), BASE);
            white.face(&[[(x0, -STOP), (x0, STOP), (x1, STOP), (x1, -STOP)].map(|(x, y)| dvec3(self.x + x, y, deck)).to_vec()], BASE);
            let wall = b - side * 0.15;
            glass.block(dvec3(self.x + wall, 0.0, deck + 1.1), DVec2::X, dvec3(-0.05, -STOP, 0.9), dvec3(0.05, STOP, 3.0), WINDOW);
            for i in 0..=8 {
                let y = -STOP + STOP * 2.0 * i as f64 / 8.0;
                let y = y.clamp(0.3 - STOP, STOP - 0.3);
                white.block(dvec3(self.x + wall, y, deck + 1.1), DVec2::X, dvec3(-0.14, -0.14, 0.0), dvec3(0.14, 0.14, 4.0), BASE);
                // 歩道から立ち上げる柱
                if i % 2 == 0 {
                    rc.block(dvec3(self.x + side * 14.6, y, 0.0), DVec2::X, dvec3(-0.5, -0.5, 0.0), dvec3(0.5, 0.5, deck - 0.9), BASE);
                    let (p, q) = (side * 14.6, side * (APART + HALF));
                    rc.block(dvec3(self.x, y, deck), DVec2::X, dvec3(p.min(q) - 0.5, -0.5, -0.9), dvec3(p.max(q) + 0.5, 0.5, 0.0), BASE);
                }
            }
            for y in [-STOP * 0.66, -STOP * 0.22, STOP * 0.22, STOP * 0.66] {
                night.strip(Glow::White, dvec3(self.x + side * 6.0, y - 5.0, deck + 4.9), dvec3(self.x + side * 6.0, y + 5.0, deck + 4.9), 0.3);
            }
        }
        const N: usize = 10;
        let arc = |i: usize, up: f64| { let t = i as f64 / N as f64 * 2.0 - 1.0; (self.x + t * 9.6, deck + 5.0 + (1.0 - t * t) * 2.6 + up) };
        for i in 0..N {
            let (a, b) = (arc(i, 0.0), arc(i + 1, 0.0));
            for (up, flip) in [(0.18, false), (0.0, true)] {
                let mut q = vec![dvec3(a.0, -STOP - 1.0, a.1 + up), dvec3(b.0, -STOP - 1.0, b.1 + up), dvec3(b.0, STOP + 1.0, b.1 + up), dvec3(a.0, STOP + 1.0, a.1 + up)];
                if flip {
                    q.reverse();
                }
                roof.face(&[q], BASE);
            }
        }
        for (t, m) in [
            (plain("モノレールの桁と橋脚", Role::Beam, RC, 2, [206, 208, 206], METAL), &rc),
            (plain("モノレールの駅", Role::Floor, ST, 1, [226, 230, 232], METAL), &white),
            (plain("モノレールの駅の屋根", Role::Roof, ST, 1, [206, 214, 220], METAL), &roof),
            (plain("モノレールの駅のガラス", Role::Curtain, ST, 6, [206, 220, 228], METAL), &glass),
        ] {
            let id = s.ty(t);
            s.spread(id, m);
        }
        for (k, (side, run)) in RUNS.into_iter().enumerate() {
            let half = CAR * CARS as f64 / 2.0;
            let from = side * (self.reach - half - 2.0);
            let (body, red, window, dark, lamp) = self.train(-side * APART, from);
            let mut members = vec![];
            for (t, m) in [
                (plain("モノレールの車体", Role::Object, ST, 1, [240, 242, 242], METAL), &body),
                (plain("モノレールの帯", Role::Object, ST, 1, [196, 40, 34], METAL), &red),
                (plain("モノレールの窓", Role::Curtain, ST, 6, [70, 84, 96], METAL), &window),
                (plain("モノレールの床下", Role::Object, ST, 1, [62, 66, 70], METAL), &dark),
                (plain(&format!("照明 {}", Glow::White.tint().0), Role::Object, PN, 41, Glow::White.tint().1, METAL), &lamp),
            ] {
                let id = s.ty(t);
                members.extend(s.lump(id, m, 0.0));
            }
            let go = [0.0, -from * 1000.0, 0.0].map(f64::round);
            let poses = [(0.0, [0.0; 3]), (run.leave, [0.0; 3]), (run.leave + run.run, go), (run.back, go), (run.back + run.run, [0.0; 3]), (end, [0.0; 3])];
            s.motion(&format!("モノレール {}", k + 1), members, poses.into_iter().map(|(at, shift)| Pose { at, shift }).collect());
        }
    }

    /// 桁 x の上の、中央が y にある編成。車体、帯、窓、床下、前と後ろの灯具。
    fn train(&self, x: f64, y: f64) -> (Soup, Soup, Soup, Soup, Soup) {
        let mut out = <(Soup, Soup, Soup, Soup, Soup)>::default();
        let long = CAR * CARS as f64;
        for i in 0..CARS {
            let c = self.at(x, y - long / 2.0 + CAR * (i as f64 + 0.5), 0.0);
            let l = CAR / 2.0 - 0.3;
            // 断面：下のすぼまった胴と、角の丸い屋根
            let line = [(-1.15, -1.3), (1.15, -1.3), (HALF, -0.5), (HALF, 2.5), (1.15, 3.05), (-1.15, 3.05), (-HALF, 2.5), (-HALF, -0.5)];
            // 先頭の車両は、端を細くする
            let nose = |s: f64| if i == 0 && s < 0.0 || i + 1 == CARS && s > 0.0 { 1.6 } else { 0.0 };
            let at = |(px, pz): (f64, f64), s: f64| {
                let cut = if pz > 0.8 { nose(s) } else { nose(s) * 0.25 };
                c + dvec3(px, s * (l - cut), pz + 0.35)
            };
            for k in 0..line.len() {
                let (p, q) = (line[k], line[(k + 1) % line.len()]);
                out.0.face(&[vec![at(p, 1.0), at(q, 1.0), at(q, -1.0)]], BASE);
                out.0.face(&[vec![at(p, 1.0), at(q, -1.0), at(p, -1.0)]], BASE);
            }
            for s in [-1.0, 1.0] {
                let mut ring: Vec<DVec3> = line.iter().map(|p| at(*p, s)).collect();
                if s > 0.0 {
                    ring.reverse();
                }
                // 折れのある端の面は、中央の線で2枚に分ける
                let mid = |a: DVec3, b: DVec3| a.midpoint(b);
                let hub = mid(ring[0], ring[4]);
                for k in 0..ring.len() {
                    out.0.face(&[vec![hub, ring[k], ring[(k + 1) % ring.len()]]], BASE);
                }
            }
            for side in [-1.0, 1.0] {
                let o = c + dvec3(side * HALF, 0.0, 0.35);
                out.1.block(o, DVec2::X, dvec3(-0.03, 2.0 - l, 0.1), dvec3(0.03, l - 2.0, 0.55), BASE);
                out.2.block(o, DVec2::X, dvec3(-0.035, 2.2 - l, 1.05), dvec3(0.035, l - 2.2, 2.05), WINDOW);
            }
            out.3.block(c, DVec2::X, dvec3(-0.95, 1.0 - l, -0.95), dvec3(-0.45, l - 1.0, 0.2), BASE);
            out.3.block(c, DVec2::X, dvec3(0.45, 1.0 - l, -0.95), dvec3(0.95, l - 1.0, 0.2), BASE);
        }
        for s in [-1.0, 1.0] {
            let c = self.at(x, y + s * (long / 2.0 - 0.62), 0.9);
            for side in [-0.8, 0.8] {
                out.4.block(c, DVec2::X, dvec3(side - 0.2, -0.12, 0.0), dvec3(side + 0.2, 0.12, 0.18), BASE);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trains_return_before_the_end_and_stay_on_the_line() {
        let m = Mono { x: -150.0, reach: 740.0, high: 11.5 };
        for (side, r) in RUNS {
            assert!(r.leave + r.run < r.back && r.back + r.run < 84.0);
            let t = m.train(-side * APART, side * (m.reach - CAR * 2.0 - 2.0));
            for s in [&t.0, &t.1, &t.2, &t.3, &t.4] {
                // 車体は、桁の上から離れず、対向の車両にも当たらない
                assert!(s.pos.iter().all(|p| p.y.abs() <= m.reach && (p.x + 150.0 + side * APART).abs() < APART && p.z > m.high - 1.2), "{side}");
            }
        }
    }
}
