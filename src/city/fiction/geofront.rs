//! 第3新東京市の地下の空洞：天井、壁、底、天井から下がる案内レール、底にある本部。長さは m。

use crate::city::deck::{self, rings};
use crate::city::lift::Shaft;
use crate::city::night::{Glow, Night};
use crate::city::shell::{self, RIBBON, Style};
use crate::city::site::{METAL, SLAB, Yard, coat, mm, part, plain, skin};
use crate::city::soup::Soup;
use crate::city::street::{Spread, pick};
use crate::build::corners;
use crate::doc::*;
use crate::geometry::BASE;
use crate::parts::Part;
use crate::region::{self, Region, Ring};
use glam::{DVec2, DVec3, dvec2, dvec3};
use std::f64::consts::TAU;

/// 天井と底の高さ。天井は、街の北の低い土地よりも下にする。
pub const CEILING: f64 = -70.0;
pub const FLOOR: f64 = -520.0;
/// 天井の平らな範囲の半径と、底の半径。間は、断面が四半分の楕円の壁でつなぐ。
pub const FLAT: f64 = 700.0;
const WIDE: f64 = 1150.0;
/// 円の分割の数
const ROUND: usize = 96;
/// 池の中心と半径
const POND: (DVec2, f64) = (dvec2(-430.0, -330.0), 300.0);
/// 本部の、いちばん下の段の半径
const BASE_R: f64 = 170.0;

fn circle(c: DVec2, r: f64, n: usize) -> Vec<DVec2> {
    (0..n).map(|i| c + DVec2::from_angle(i as f64 / n as f64 * TAU) * r).collect()
}

/// 天井に開く縦穴と、レールの下端の高さ
pub type Hole = (Shaft, f64);

/// 底の池の岸。円を、番号ごとに少しずつゆがめる。
fn shore() -> Vec<DVec2> {
    (0..48).map(|i| {
        let a = i as f64 / 48.0 * TAU;
        POND.0 + DVec2::from_angle(a) * POND.1 * (0.82 + 0.13 * (a * 2.0 + 0.6).sin() + 0.06 * (a * 5.0).cos()) * dvec2(1.25, 0.85)
    }).collect()
}

/// 下を向いた面
fn down(out: &mut Soup, r: &Region, z: f64) {
    let list: Vec<Vec<DVec3>> = rings(r).iter().map(|r| r.iter().rev().map(|p| p.extend(z)).collect()).collect();
    out.face(&list, BASE);
}

/// 天井の平らな部分と、梁
fn ceiling(holes: &[Hole]) -> (Soup, Soup) {
    let (mut face, mut beam) = (Soup::default(), Soup::default());
    let open: Vec<Region> = holes.iter().map(|h| Region { outline: mm(&h.0.ring(0.6)), holes: vec![] }).collect();
    let keep: Vec<Region> = holes.iter().map(|h| Region { outline: mm(&h.0.ring(3.0)), holes: vec![] }).collect();
    let disc = [Region { outline: mm(&circle(DVec2::ZERO, FLAT, ROUND)), holes: vec![] }];
    let n = (FLAT / 100.0).ceil() as i32;
    for (x, y) in (-n..n).flat_map(|x| (-n..n).map(move |y| (x, y))) {
        let o = dvec2(x as f64, y as f64) * 100.0;
        let cell = region::meet(&[Region { outline: mm(&corners(o, o + 100.0)), holes: vec![] }], &disc);
        region::minus(&cell, &open).iter().for_each(|r| down(&mut face, r, CEILING));
        // 50m おきの格子の梁。縦穴の周りは空ける。
        let bars: Vec<Ring> = [25.0, 75.0].iter().flat_map(|t| [corners(o + dvec2(0.0, t - 0.9), o + dvec2(100.0, t + 0.9)), corners(o + dvec2(t - 0.9, 0.0), o + dvec2(t + 0.9, 100.0))]).map(|r| mm(&r)).collect();
        deck::slab(&mut beam, &region::minus(&region::meet(&region::union(&bars), &cell), &keep), CEILING, 3.0);
    }
    (face, beam)
}

/// 天井の縁から底までの、丸い壁。内側から見える。
fn wall() -> Soup {
    const N: usize = 14;
    let mut out = Soup::default();
    let ring = |k: usize| {
        let a = k as f64 / N as f64 * TAU / 4.0;
        let (r, z) = (FLAT + (WIDE - FLAT) * a.sin(), FLOOR + (CEILING - FLOOR) * a.cos());
        circle(DVec2::ZERO, r, ROUND).into_iter().map(|p| p.extend(z)).collect::<Vec<_>>()
    };
    let list: Vec<Vec<DVec3>> = (0..=N).map(ring).collect();
    for l in list.windows(2) {
        for i in 0..ROUND {
            let j = (i + 1) % ROUND;
            out.face(&[vec![l[0][i], l[0][j], l[1][j], l[1][i]]], BASE);
        }
    }
    out
}

/// 同心の段を重ねた本部と、その中央の塔
fn base(s: &mut Yard) {
    let look = skin(31, [206, 208, 206], SLAB, Style { floor: 4.0, ground: 6.0, band: 1.7, lift: 0.5, ..RIBBON });
    let (mut wall, mut top) = (Soup::default(), Soup::default());
    for k in 0..6 {
        let z = FLOOR + k as f64 * 13.0;
        let shell = shell::from_outline(&circle(DVec2::ZERO, BASE_R - k as f64 * 24.0, 48), &[], &look.style, (z, z + 13.0 + if k == 5 { 34.0 } else { 0.0 }), None);
        wall.append(shell.wall);
        top.append(shell.top);
    }
    // 四方へ延びる、低い棟
    for i in 0..4 {
        let a = DVec2::from_angle(TAU / 8.0 + i as f64 * TAU / 4.0);
        let at = |x: f64, y: f64| a * x + a.perp() * y;
        let shell = shell::from_outline(&[at(BASE_R - 12.0, -14.0), at(BASE_R + 120.0, -14.0), at(BASE_R + 120.0, 14.0), at(BASE_R - 12.0, 14.0)], &[], &look.style, (FLOOR, FLOOR + 18.0), None);
        wall.append(shell.wall);
        top.append(shell.top);
    }
    let id = s.ty(coat(&look));
    s.lump(id, &wall, 0.0);
    let id = s.ty(plain("本部 屋上", Role::Roof, Material::Concrete, 11, [86, 116, 62], METAL));
    s.lump(id, &top, 0.0);
}

/// 空洞の全体。holes は、天井に開ける縦穴。
pub fn build(s: &mut Yard, holes: &[Hole]) {
    use Material::{Concrete as RC, Steel};
    let (face, beam) = ceiling(holes);
    let mut rail = Soup::default();
    let mut tube = Soup::default();
    for (h, low) in holes {
        h.walls(&mut tube, CEILING - 3.0);
        h.rails(&mut rail, CEILING - 3.0, *low, 36.0);
    }
    for (t, m) in [
        (plain("ジオフロント 天井", Role::Ceiling, RC, 2, [150, 150, 146], METAL), &face),
        (plain("ジオフロント 天井の梁", Role::Beam, Steel, 1, [104, 108, 112], METAL), &beam),
        (plain("縦穴の壁", Role::Wall, RC, 2, [134, 134, 130], METAL), &tube),
        (plain("昇降の案内レール", Role::Column, Steel, 1, [92, 98, 106], METAL), &rail),
    ] {
        let id = s.ty(t);
        s.spread(id, m);
    }
    let id = s.ty(plain("ジオフロント 壁", Role::Footing, RC, 14, [122, 112, 98], METAL));
    for t in wall().tiles(400.0) {
        s.lump(id, &t, 0.0);
    }
    // 底は1枚の床版にする。いちばん広い敷地の面になり、範囲の外の地面の高さが、ここにそろう。
    let mut floor = plain("ジオフロント 底の地面", Role::Site, RC, 11, [74, 104, 52], METAL);
    floor.section = Section::Plate { t: 1000.0 };
    let id = s.ty(floor);
    s.b.slab(id, DVec3::new(0.0, 0.0, FLOOR * 1000.0), circle(DVec2::ZERO, (WIDE + 10.0) * 1000.0, ROUND), DVec2::ZERO);
    let pond = shore();
    let mut water = Soup::default();
    water.face(&[pond.iter().map(|p| p.extend(FLOOR + 0.3)).collect()], BASE);
    let id = s.ty(plain("ジオフロント 池", Role::Site, RC, 35, [46, 84, 96], METAL));
    s.lump(id, &water, 0.0);
    base(s);
    light(s, holes);
    // 底の林
    let wood = [("空洞の林 高さ11m", Part::Tree, 8000.0, 11_000.0), ("空洞の林 高さ15m", Part::Conifer, 6000.0, 15_000.0)].map(|(n, p, w, h)| s.ty(part(n, p, [w, w, h], None)));
    let mut used = Spread::new();
    for i in 0..5200 {
        let p = DVec2::from_angle(pick(i, 601) * TAU) * WIDE * 0.93 * pick(i, 602).sqrt();
        // 林は、まとまって生える所と、開けた草地に分かれる
        let thick = crate::city::terrain::noise(p, 170.0, 603) > 0.46;
        let clear = p.length() > BASE_R + 150.0 && !crate::city::land::inside(p, &pond);
        if thick && clear && used.clear(p, 7.5) {
            used.add(p);
            s.b.object(wood[(pick(i, 604) < 0.5) as usize], (p.extend(FLOOR) * 1000.0).round(), crate::city::site::snap(pick(i, 605) * 360.0, 45.0));
        }
    }
}

/// 天井の照明の板と、地上で集めた光を底まで導く、4本の採光管
fn light(s: &mut Yard, holes: &[Hole]) {
    let mut night = Night::default();
    let keep: Vec<Ring> = holes.iter().map(|h| mm(&h.0.ring(4.0))).collect();
    let n = (FLAT / 50.0) as i32;
    for (x, y) in (-n..n).flat_map(|x| (-n..n).map(move |y| (x, y))) {
        let c = dvec2(x as f64 + 0.5, y as f64 + 0.5) * 50.0 + 25.0;
        let r = corners(c - dvec2(16.0, 5.0), c + dvec2(16.0, 5.0));
        if c.length() < FLAT - 30.0 && keep.iter().all(|k| region::overlap(k, &mm(&r)) == 0.0) {
            let z = CEILING - 0.6;
            night.of(Glow::White).face(&[r.iter().rev().map(|p| p.extend(z)).collect()], BASE);
        }
    }
    let mut ring = Soup::default();
    for i in 0..4 {
        let c = pipe(i);
        night.of(Glow::White).column(c.extend(FLOOR + 6.0), 4.0, CEILING - FLOOR - 9.0, BASE);
        // 管の足元の台と、途中の補強の輪
        ring.column(c.extend(FLOOR), 13.0, 6.0, BASE);
        for k in 0..9 {
            ring.column(c.extend(FLOOR + 48.0 * (k + 1) as f64), 4.8, 1.6, BASE);
        }
        ring.block(c.extend(CEILING), DVec2::X, dvec3(-9.0, -9.0, -4.0), dvec3(9.0, 9.0, 0.0), BASE);
    }
    crate::city::common::lights(s, &night);
    let id = s.ty(plain("採光管の台と輪", Role::Column, Material::Steel, 1, [176, 180, 182], METAL));
    s.spread(id, &ring);
}

/// 採光管の位置
fn pipe(i: usize) -> DVec2 {
    DVec2::from_angle(TAU / 8.0 + i as f64 * TAU / 4.0) * 560.0
}

#[cfg(test)]
mod tests {
    use crate::city::soup::normal;
    use super::*;

    #[test]
    fn the_cavern_faces_inward_and_opens_at_the_shafts() {
        let shaft = Shaft { at: dvec2(30.0, -60.0), along: DVec2::X, half: dvec2(20.0, 15.0), top: 0.0 };
        let (face, _) = ceiling(&[(shaft, -200.0)]);
        let area: f64 = face.idx.chunks_exact(3).map(|t| -normal(&[0, 1, 2].map(|i| face.pos[t[i] as usize])).z / 2.0).sum();
        let disc = crate::roof::area(&circle(DVec2::ZERO, FLAT, ROUND));
        assert!((area - (disc - 41.2 * 31.2)).abs() < 1.0, "{area}");
        let w = wall();
        let mid = dvec3(0.0, 0.0, FLOOR);
        for t in w.idx.chunks_exact(3) {
            let t = [0, 1, 2].map(|i| w.pos[t[i] as usize]);
            assert!(normal(&t).dot(mid - t[0]) > 0.0);
        }
        // 採光管は、天井の平らな範囲にある
        assert!((0..4).all(|i| pipe(i).length() < FLAT - 20.0));
    }
}
