//! 第3新東京市の、動かない建物：中層の建物、住宅、避難所、太陽光を集める建物、公園の池。長さは m。

use crate::city::common;
use crate::city::night::{Glow, Night};
use crate::city::shell::{self, GLAZED, GRID, RIBBON, Style};
use crate::city::site::{METAL, SLAB, Skin, TILE, Yard, coat, plain, skin};
use crate::city::soup::Soup;
use crate::city::street::pick;
use crate::city::tokyo3::{Lot, PAVED, rect};
use crate::build::corners;
use crate::doc::*;
use crate::geometry::BASE;
use glam::{DVec2, DVec3, dvec2, dvec3};

/// 動かない建物の立体。仕上げごとにまとめる。
pub struct Fixed {
    walls: Vec<(Skin, Soup)>,
    top: Soup,
    /// 住宅の屋根：灰色の瓦と、赤茶の瓦
    tiles: [Soup; 2],
    water: Soup,
    glass: Soup,
    mirror: Soup,
    frame: Soup,
    pub night: Night,
    /// 建物の輪郭。人や木を置かない所。
    taken: Vec<Vec<DVec2>>,
}

/// 白い外壁を中心にした、中層の建物の外観
const COMMON: [Skin; 8] = [
    skin(14, [232, 234, 232], SLAB, Style { floor: 3.3, bay: 0.0, band: 1.5, lift: 0.9, ..RIBBON }),
    skin(14, [96, 92, 90], SLAB, Style { floor: 3.4, bay: 3.4, pier: 1.8, band: 1.8, ..GRID }),
    skin(1, [240, 241, 240], METAL, Style { floor: 3.6, bay: 3.6, pier: 1.5, band: 1.6, ..GRID }),
    skin(14, [206, 212, 216], METAL, Style { floor: 3.7, band: 2.0, ..RIBBON }),
    skin(6, [150, 172, 186], METAL, Style { floor: 3.8, ..GLAZED }),
    skin(14, [226, 220, 208], SLAB, Style { floor: 3.3, bay: 0.0, band: 1.3, lift: 0.8, ..RIBBON }),
    skin(8, [150, 120, 98], TILE, Style { floor: 3.5, bay: 3.2, pier: 1.4, band: 1.6, ..GRID }),
    skin(2, [178, 176, 170], SLAB, Style { floor: 4.0, bay: 5.0, pier: 1.8, band: 2.4, ..GRID }),
];
/// 集光ビルの枠と池の縁に使う外観の番号
const FRAME: usize = 2;
/// 公園の池の半径
pub const POOL: f64 = 33.0;

impl Fixed {
    pub fn new() -> Fixed {
        Fixed { walls: COMMON.iter().map(|k| (*k, Soup::default())).collect(), top: Soup::default(), tiles: Default::default(), water: Soup::default(), glass: Soup::default(), mirror: Soup::default(), frame: Soup::default(), night: Night::default(), taken: vec![] }
    }

    pub fn block(&mut self, ring: Vec<DVec2>, tall: f64, look: usize) {
        let (skin, out) = &mut self.walls[look];
        let shell = shell::from_outline(&ring, &[], &skin.style, (PAVED, PAVED + tall), None);
        out.append(shell.wall);
        self.top.append(shell.top);
        self.taken.push(ring);
    }

    /// 中層の建物を、街区の縁に沿って並べる。中央は中庭にする。
    pub fn blocks(&mut self, l: &Lot) {
        let size = l.hi - l.lo;
        let n = (size / dvec2(27.0, 25.0)).floor();
        let step = size / n;
        for (i, j) in (0..n.x as usize).flat_map(|i| (0..n.y as usize).map(move |j| (i, j))) {
            let edge = i == 0 || j == 0 || i + 1 == n.x as usize || j + 1 == n.y as usize;
            let k = l.seed * 100 + i * 10 + j;
            if !edge || pick(k, 551) < 0.08 {
                continue;
            }
            let o = l.lo + step * dvec2(i as f64, j as f64);
            let gap = dvec2(1.6 + 2.0 * pick(k, 552), 1.6 + 2.0 * pick(k, 553));
            let tall = 9.0 + 30.0 * pick(k, 554).powi(2);
            self.block(corners(o + gap, o + step - gap), tall, (pick(k, 555) * COMMON.len() as f64) as usize);
        }
    }

    /// 切妻屋根の住宅を並べる
    pub fn homes(&mut self, l: &Lot) {
        let size = l.hi - l.lo;
        let n = (size / dvec2(13.5, 15.5)).floor();
        let step = size / n;
        for (i, j) in (0..n.x as usize).flat_map(|i| (0..n.y as usize).map(move |j| (i, j))) {
            let k = l.seed * 400 + i * 20 + j;
            // 3列ごとに、奥の住宅へ入る道を空ける
            if j % 3 == 2 || pick(k, 561) < 0.06 {
                continue;
            }
            let c = l.lo + step * dvec2(i as f64 + 0.5, j as f64 + 0.5);
            let h = dvec2(3.9 + 0.9 * pick(k, 562), 3.4 + 0.8 * pick(k, 563));
            let a = if pick(k, 564) < 0.7 { DVec2::X } else { DVec2::Y };
            let (eave, rise) = (if pick(k, 565) < 0.8 { 5.8 } else { 3.2 }, 1.6);
            let at = c.extend(PAVED);
            let red = (pick(k, 567) < 0.4) as usize;
            let own = &mut self.walls[[0, 5, 2, 5][(pick(k, 566) * 4.0) as usize]].1;
            own.block(at, a, (-h).extend(0.0), h.extend(eave), BASE);
            let p = |x: f64, y: f64, z: f64| at + (a * x + a.perp() * y).extend(z);
            for s in [-1.0, 1.0] {
                let gable = [p(s * h.x, -s * h.y, eave), p(s * h.x, s * h.y, eave), p(s * h.x, 0.0, eave + rise)];
                own.face(&[gable.to_vec()], BASE);
                let (e, y) = (h.x + 0.5, h.y + 0.5);
                let low = eave - rise * 0.5 / h.y;
                let slope = [p(-s * e, s * y, low), p(s * e, s * y, low), p(s * e, 0.0, eave + rise), p(-s * e, 0.0, eave + rise)];
                let list: Vec<DVec3> = slope.iter().rev().copied().collect();
                self.tiles[red].face(&[list], BASE);
                // 軒先の厚みと、軒の裏
                self.tiles[red].slab(p(-e, s * (h.y - 0.1) - 0.0, low - 0.12), (a * 2.0 * e).extend(0.0), (a.perp() * s * 0.6).extend(0.0), DVec3::Z * 0.12, BASE);
                // 窓
                for f in 0..(eave / 2.7) as usize {
                    for x in [-0.45, 0.4] {
                        let z = 0.9 + f as f64 * 2.8;
                        let (u, w) = ((a * -s * 1.7).extend(0.0), (a.perp() * s * 0.04).extend(0.0));
                        self.glass.slab(p(x * h.x * 1.2 + s * 0.85, s * h.y, z), u, DVec3::Z * 1.3, w, crate::geometry::WINDOW);
                    }
                }
            }
            self.taken.push(rect((-h.x, h.x), (-h.y, h.y)).into_iter().map(|q| c + a * q.x + a.perp() * q.y).collect());
        }
    }

    /// 壁の厚い、半分が地下に埋まった避難所
    pub fn shelter(&mut self, l: &Lot) {
        for s in [-1.0, 1.0] {
            let c = l.mid() + dvec2(0.0, s * 28.0);
            let (h, tall) = (dvec2(44.0, 18.0), 8.5);
            let low = rect((-h.x, h.x), (-h.y, h.y)).into_iter().map(|p| c + p).collect::<Vec<_>>();
            let up: Vec<DVec2> = rect((4.0 - h.x, h.x - 4.0), (4.0 - h.y, h.y - 4.0)).into_iter().map(|p| c + p).collect();
            let own = &mut self.walls[7].1;
            for i in 0..4 {
                let j = (i + 1) % 4;
                own.face(&[vec![low[i].extend(PAVED), low[j].extend(PAVED), up[j].extend(tall), up[i].extend(tall)]], BASE);
            }
            own.face(&[up.iter().map(|p| p.extend(tall)).collect()], BASE);
            // 出入口の、前に張り出した枠と、厚い扉
            for x in [-24.0, 0.0, 24.0] {
                let at = (c + dvec2(x, -h.y - 1.0)).extend(PAVED);
                own.block(at, DVec2::X, dvec3(-5.5, 0.0, 0.0), dvec3(5.5, 7.0, 6.2), BASE);
                self.frame.block(at, DVec2::X, dvec3(-3.8, -0.3, 0.0), dvec3(3.8, 0.0, 4.8), BASE);
                let red = self.night.of(Glow::Red);
                red.block(at, DVec2::X, dvec3(-3.8, -0.35, 5.1), dvec3(3.8, 0.0, 5.4), BASE);
            }
            self.taken.push(low);
        }
    }

    /// 太陽光を集める建物：細長い板のような建物の、南と北の面全体に鏡を張り、上に受光部の枠を載せる。夜は、面の両脇の線が光る。
    pub fn mirrors(&mut self, l: &Lot) {
        let size = l.hi - l.lo;
        for i in 0..3 {
            let k = l.seed * 10 + i;
            let c = l.lo + size * dvec2((i as f64 + 0.5) / 3.0, 0.42 + 0.2 * pick(k, 571));
            let (w, d, tall) = (12.5, 3.6, 118.0 + 46.0 * pick(k, 572));
            let at = c.extend(PAVED);
            // 白い枠：両脇の柱、上と下と途中の横の材
            let own = &mut self.walls[FRAME].1;
            for x in [-1.0, 1.0] {
                own.block(at, DVec2::X * x, dvec3(w - 1.7, -d - 0.7, 0.0), dvec3(w + 0.3, d + 0.7, tall + 7.0), BASE);
            }
            own.block(at, DVec2::X, dvec3(1.7 - w, -d, 0.0), dvec3(w - 1.7, d, 9.0), BASE);
            own.block(at, DVec2::X, dvec3(1.7 - w, 0.6 - d, tall), dvec3(w - 1.7, d - 0.6, tall + 3.2), BASE);
            own.block(at, DVec2::X, dvec3(-6.0, -1.4, tall + 3.2), dvec3(6.0, 1.4, tall + 9.5), BASE);
            const N: usize = 5;
            for n in 1..N {
                let z = 9.0 + (tall - 9.0) * n as f64 / N as f64;
                own.block(at, DVec2::X, dvec3(1.7 - w, -d - 0.2, z - 0.5), dvec3(w - 1.7, d + 0.2, z + 0.5), BASE);
            }
            for s in [-1.0, 1.0] {
                // 鏡の板。4m おきに目地をあけ、空が映るように、上の縁を少し奥へ倒す。
                let rows = ((tall - 9.0) / 4.0) as usize;
                let step = (tall - 9.0) / rows as f64;
                for n in 0..rows {
                    let (a, z) = (w - 1.8, 9.0 + step * n as f64 + 0.06);
                    let p = |x: f64, y: f64, z: f64| at + dvec3(-s * x, s * y, z);
                    self.mirror.face(&[vec![p(-a, d, z), p(a, d, z), p(a, d - 1.1, z + step - 0.12), p(-a, d - 1.1, z + step - 0.12)]], BASE);
                }
                for x in [-1.0, 1.0] {
                    let x = x * (w - 0.9);
                    self.night.of(Glow::White).block(at, DVec2::Y * s, dvec3(d + 0.7, x - 0.28, 12.0), dvec3(d + 0.76, x + 0.28, tall + 4.0), BASE);
                }
            }
            self.frame.block(at, DVec2::X, dvec3(1.9 - w, 1.2 - d, 9.0), dvec3(w - 1.9, d - 1.2, tall), BASE);
            let ring: Vec<DVec2> = rect((-w - 0.3, w + 0.3), (-d - 0.7, d + 0.7)).into_iter().map(|p| c + p).collect();
            self.night.beacons(&ring, tall + 6.0);
            self.taken.push(ring);
        }
    }

    /// 公園の中央の、縁石で囲んだ六角形の池
    pub fn pool(&mut self, l: &Lot) {
        let ring = |r: f64| (0..6).map(|i| l.mid() + DVec2::from_angle((i as f64 + 0.5) * std::f64::consts::FRAC_PI_3) * r).collect::<Vec<_>>();
        let (out, inner) = (ring(POOL), ring(POOL - 1.4));
        let own = &mut self.walls[FRAME].1;
        for i in 0..6 {
            let j = (i + 1) % 6;
            let p = |r: &[DVec2], k: usize, z: f64| r[k].extend(PAVED + z);
            own.face(&[vec![p(&out, i, 0.0), p(&out, j, 0.0), p(&out, j, 0.55), p(&out, i, 0.55)]], BASE);
            own.face(&[vec![p(&out, i, 0.55), p(&out, j, 0.55), p(&inner, j, 0.55), p(&inner, i, 0.55)]], BASE);
            own.face(&[vec![p(&inner, j, 0.0), p(&inner, i, 0.0), p(&inner, i, 0.55), p(&inner, j, 0.55)]], BASE);
        }
        self.water.face(&[inner.iter().map(|p| p.extend(PAVED + 0.35)).collect()], BASE);
        self.taken.push(out);
    }

    /// たまった立体を部材として置く。戻り値は、木や人を置かない範囲。
    pub fn build(self, s: &mut Yard) -> Vec<Vec<DVec2>> {
        for (k, m) in &self.walls {
            let id = s.ty(coat(k));
            m.tiles(160.0).iter().for_each(|t| _ = s.lump(id, t, 0.0));
        }
        use Material::{Concrete as RC, Steel};
        for (t, m) in [
            (plain("屋上", Role::Roof, RC, 14, [150, 150, 146], METAL), &self.top),
            (plain("住宅の屋根", Role::Roof, RC, 26, [84, 90, 98], METAL), &self.tiles[0]),
            (plain("住宅の屋根 赤茶", Role::Roof, RC, 27, [168, 92, 66], METAL), &self.tiles[1]),
            (plain("池の水面", Role::Site, RC, 35, [44, 104, 122], METAL), &self.water),
            (plain("住宅の窓", Role::Curtain, Steel, 6, [206, 214, 220], METAL), &self.glass),
            (plain("集光ビルの鏡", Role::Wall, Steel, 39, [186, 206, 226], METAL), &self.mirror),
            (plain("鋼の枠と扉", Role::Trim, Steel, 1, [92, 98, 104], METAL), &self.frame),
        ] {
            let id = s.ty(t);
            m.tiles(160.0).iter().for_each(|t| _ = s.lump(id, t, 0.0));
        }
        common::lights(s, &self.night);
        self.taken
    }
}
