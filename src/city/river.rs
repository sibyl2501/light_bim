//! 川と、川に架かる橋：水面、護岸、地面、橋の躯体と高欄、川の上の高速道路。長さは m。多角形の演算だけは mm で行う。
//!
//! 水面と橋の輪郭は OpenStreetMap による。橋の高さ、アーチの数と形、高欄の寸法は、公開資料と写真を見て決めた推定。

use super::classic::lathe;
use super::deck::{self, rings, within};
use super::land::{Dem, Land, Span, bounds, inside};
use super::night::{Glow, Night};
use super::osm::Way;
use super::roads::widen;
use super::site::mm;
use super::soup::Soup;
use crate::geometry::BASE;
use crate::region::{self, Region, Ring};
use glam::{DVec2, DVec3, dvec2};
use rayon::prelude::*;

/// 水面の高さ（T.P. m）。大阪湾の平均の潮位とする。
pub const LEVEL: f64 = 0.1;
/// 地面を分ける升目
const CELL: f64 = 8.0;

/// 川の範囲。原点から reach までを使う。
pub fn water(ways: &[Way], reach: f64) -> Vec<Region> {
    let of = |kind: &[&str]| -> Vec<Ring> { ways.iter().filter(|w| w.tag("natural") == "water" && kind.contains(&w.tag("water"))).filter_map(|w| w.ring()).map(|r| mm(&r)).collect() };
    let mut list = of(&["river", "lock"]);
    // 種類の書かれていない水面のうち、川に接しているものは、中之島を横切る水路
    let near = region::grow(&region::union(&list), 1500.0);
    list.extend(of(&[""]).into_iter().filter(|r| !region::meet(&[Region { outline: r.clone(), holes: vec![] }], &near).is_empty()));
    region::meet(&region::union(&list), &square(DVec2::splat(-reach), reach * 2.0))
}

fn square(lo: DVec2, s: f64) -> [Region; 1] {
    [Region { outline: mm(&[lo, lo + dvec2(s, 0.0), lo + s, lo + dvec2(0.0, s)]), holes: vec![] }]
}

/// lo〜hi を size ごとに分けた升目の、左下の点
fn cells(lo: DVec2, hi: DVec2, size: f64) -> Vec<DVec2> {
    let (a, b) = ((lo / size).floor().as_ivec2(), (hi / size).ceil().as_ivec2());
    (a.x..b.x).flat_map(|x| (a.y..b.y).map(move |y| dvec2(x as f64, y as f64) * size)).collect()
}

/// 地面に沿わせた面。車道にかかる所は除く。広い面は升目に切る。
pub fn drape(land: &Land, list: &[Region], up: f64) -> Soup {
    let mut out = Soup::default();
    for r in list {
        let (lo, hi) = bounds(region::points(&r.outline).into_iter().map(|p| p / 1000.0));
        for o in cells(lo.max(land.lo), hi.min(land.hi), 12.0) {
            let part = region::common(&r.outline, &r.holes, &square(o, 12.0)[0].outline);
            let road = if part.is_empty() { vec![] } else { land.roads.driven(o, o + 12.0) };
            for c in if road.is_empty() { part } else { region::minus(&part, &road) } {
                out.face(&rings(&c).iter().map(|r| r.iter().map(|p| p.extend(land.z(*p) + up)).collect()).collect::<Vec<_>>(), BASE);
            }
        }
    }
    out
}

/// 川を除いた地面と、道路の下地
pub fn ground(land: &Land, river: &[Region]) -> (Soup, Soup) {
    // 縁の点が路面の高さになるように、橋の範囲は、少し広げてある Span::ring より内側にする
    let bridges = region::grow(&region::union(&land.spans.iter().map(|s| mm(&s.ring)).collect::<Vec<_>>()), -350.0);
    let open = region::minus(river, &bridges);
    let near = |list: &[Region], cell: &Region| -> Vec<Region> { list.iter().flat_map(|r| region::common(&r.outline, &r.holes, &cell.outline)).collect() };
    let parts: Vec<(Soup, Soup)> = cells(land.lo, land.hi, CELL).par_iter().map(|o| {
        let cell = square(*o, CELL);
        let (mut stone, mut base) = (Soup::default(), Soup::default());
        let put = |out: &mut Soup, list: &[Region], up: f64| {
            for r in list {
                out.face(&rings(r).iter().map(|r| r.iter().map(|p| p.extend(land.z(*p) + up)).collect()).collect::<Vec<_>>(), BASE);
            }
        };
        let roads = land.roads.near(*o, *o + CELL);
        let mut cut: Vec<Region> = near(river, &cell[0]);
        cut.extend(roads.iter().map(|r| Region { outline: mm(&r[0]), holes: r[1..].iter().map(|h| mm(h)).collect() }));
        put(&mut stone, &if cut.is_empty() { cell.to_vec() } else { region::minus(&cell, &cut) }, 0.0);
        if !roads.is_empty() {
            let wet = near(&open, &cell[0]);
            put(&mut base, &if wet.is_empty() { cell.to_vec() } else { region::minus(&cell, &wet) }, -0.2);
        }
        (stone, base)
    }).collect();
    let mut all = (Soup::default(), Soup::default());
    for (a, b) in parts {
        all.0.append(a);
        all.1.append(b);
    }
    all
}

/// 水面。広いので、升目に切る。
pub fn surface(river: &[Region]) -> Soup {
    let mut out = Soup::default();
    for r in river {
        let (lo, hi) = bounds(region::points(&r.outline).into_iter().map(|p| p / 1000.0));
        for o in cells(lo, hi, 60.0) {
            for c in region::common(&r.outline, &r.holes, &square(o, 60.0)[0].outline) {
                out.face(&rings(&c).iter().map(|r| r.iter().map(|p| p.extend(LEVEL)).collect()).collect::<Vec<_>>(), BASE);
            }
        }
    }
    out
}

/// 護岸の石積み、上端の笠石、転落防止の柵。柵は、範囲 land.lo〜land.hi の中だけに付ける。
pub fn banks(land: &Land, river: &[Region], reach: f64) -> (Soup, Soup, Soup) {
    let (mut wall, mut cap, mut rail) = (Soup::default(), Soup::default(), Soup::default());
    for r in river.iter().flat_map(rings) {
        for i in 0..r.len() {
            let (a, b) = (r[i], r[(i + 1) % r.len()]);
            let (d, l) = ((b - a).normalize_or_zero(), a.distance(b));
            if ((a + b) / 2.0).abs().max_element() > reach - 0.5 {
                continue;
            }
            let n = (l / 4.0).ceil().max(1.0) as usize;
            for k in 0..n {
                let (p, q) = (a + d * l * k as f64 / n as f64, a + d * l * (k + 1) as f64 / n as f64);
                let mid = (p + q) / 2.0;
                // 川は左にある。陸の高さは、岸から少し入った所で読む。
                let high = |p: DVec2| land.z(p - d.perp() * 1.0).max(LEVEL + 0.4);
                let under = land.spans.iter().any(|s| inside(mid, &s.ring));
                let (zp, zq) = (high(p), high(q));
                wall.face(&[vec![q.extend(LEVEL - 1.5), p.extend(LEVEL - 1.5), p.extend(zp), q.extend(zq)]], BASE);
                if under || !(mid.cmpgt(land.lo).all() && mid.cmplt(land.hi).all()) {
                    continue;
                }
                let foot = d.perp() * -0.45;
                beam(&mut cap, (p + foot).extend(zp), (q + foot).extend(zq), 0.5, (-0.05, 0.22));
                let foot = d.perp() * -0.25;
                for z in [0.55, 0.85, 1.25] {
                    beam(&mut rail, (p + foot).extend(zp), (q + foot).extend(zq), 0.045, (z - 0.045, z));
                }
                rail.block((p + foot).extend(zp), d, DVec3::new(0.0, 0.0, 0.2), DVec3::new(0.06, 0.06, 1.25), BASE);
                rail.block((mid + foot).extend((zp + zq) / 2.0), d, DVec3::new(0.0, 0.0, 0.2), DVec3::new(0.06, 0.06, 1.25), BASE);
            }
        }
    }
    (wall, cap, rail)
}

/// a から b へ渡す箱。左へ wide の厚みを持ち、両端の点から z.0〜z.1 の高さにある。
pub fn beam(out: &mut Soup, a: DVec3, b: DVec3, wide: f64, z: (f64, f64)) {
    let side = (b - a).truncate().normalize_or_zero().perp().extend(0.0) * wide;
    out.slab(a + DVec3::Z * z.0, b - a, side, DVec3::Z * (z.1 - z.0), BASE);
}

/// 橋の作り方
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Form {
    pub name: &'static str,
    /// 径間の長さの比
    pub bays: &'static [f64],
    /// アーチなら true、桁なら false
    pub arch: bool,
    /// 路面の中央の高まり
    pub rise: f64,
    /// 石の高欄なら true、鉄の高欄なら false
    pub stone: bool,
    /// 躯体の色
    pub tint: [u8; 3],
    /// 高欄の親柱と灯具の間隔
    pub lamps: f64,
    /// アーチと路面の間に、小さなアーチの列を並べる
    pub comb: bool,
    /// 高欄を、小さいアーチの開口が並ぶ石の壁にし、両端に大きな灯籠を立てる
    pub arcade: bool,
    /// 夜の照明の色
    pub glow: Glow,
}

pub struct Bridge {
    pub form: Form,
    /// 橋の輪郭。span.ring は、縁に載る点も路面の高さになるように、これを少し広げたもの。
    pub ring: Vec<DVec2>,
    pub span: Span,
}

/// 橋の輪郭から細いひげを除き、路面の軸と高さを決める
pub fn bridges(ways: &[Way], forms: &[Form], other: Form, dem: &Dem) -> Vec<Bridge> {
    let mut out = vec![];
    for w in ways.iter().filter(|w| w.tag("man_made") == "bridge") {
        let Some(ring) = w.ring() else { continue };
        let slim = [Region { outline: mm(&ring), holes: vec![] }];
        let Some(r) = region::grow(&region::grow(&slim, -1200.0), 1200.0).into_iter().max_by(|a, b| a.area().total_cmp(&b.area())) else { continue };
        let ring = rings(&r).remove(0);
        // 橋を渡る道のうち、いちばん長いものの向きを軸とする
        let on = |w: &&Way| !w.tag("highway").is_empty() && !w.tag("bridge").is_empty() && w.line.len() > 1 && !w.tag("highway").starts_with("motorway") && inside((w.line[0] + w.line[w.line.len() - 1]) / 2.0, &ring);
        let Some(l) = ways.iter().filter(on).max_by(|a, b| a.line[0].distance(a.line[a.line.len() - 1]).total_cmp(&b.line[0].distance(b.line[b.line.len() - 1]))) else { continue };
        let d = (l.line[l.line.len() - 1] - l.line[0]).normalize_or_zero();
        let c = r.outline.iter().map(|p| DVec2::from(*p) / 1000.0).sum::<DVec2>() / r.outline.len() as f64;
        let (lo, hi) = ring.iter().map(|p| (*p - c).dot(d)).fold((f64::MAX, f64::MIN), |(l, h), t| (l.min(t), h.max(t)));
        if hi - lo < 12.0 {
            continue;
        }
        let form = *forms.iter().find(|f| w.tag("name").contains(f.name)).unwrap_or(&other);
        let (a, b) = (c + d * lo, c + d * hi);
        let z = (dem.z(a - d * 5.0).max(3.0), dem.z(b + d * 5.0).max(3.0));
        let wide = region::grow(&[r], 350.0).iter().flat_map(rings).next().unwrap_or_else(|| ring.clone());
        out.push(Bridge { form, ring, span: Span { ring: wide, a, b, z, rise: form.rise } });
    }
    out
}

/// 橋を軸に沿って切る幅
const SLICE: f64 = 1.0;
/// 橋脚の幅の半分
const PIER: f64 = 1.3;
/// 桁の厚さと、アーチの頂部の厚さ
const GIRDER: f64 = 1.7;
const CROWN: f64 = 0.9;

impl Bridge {
    /// 橋の下面の高さ。s は a からの距離。橋脚の所では、水面の下まで続く。
    fn soffit(&self, s: f64) -> f64 {
        let long = self.span.a.distance(self.span.b);
        let top = self.span.top((s / long).clamp(0.0, 1.0));
        let total: f64 = self.form.bays.iter().sum();
        // 両端は、岸の橋台に 2.5m ずつ載る
        let (ends, clear) = (2.5, long - 5.0);
        if s < ends || s > long - ends {
            return LEVEL - 1.5;
        }
        let mut at = ends;
        for b in self.form.bays {
            let w = clear * b / total;
            if s <= at + w {
                let (x0, x1) = (if at > ends { at + PIER } else { at }, if at + w < long - ends - 0.01 { at + w - PIER } else { at + w });
                if s < x0 || s > x1 {
                    return LEVEL - 1.5;
                }
                if !self.form.arch {
                    return top - GIRDER;
                }
                let u = (s - (x0 + x1) / 2.0) / ((x1 - x0) / 2.0);
                let spring = LEVEL + 0.5;
                return spring + (top - CROWN - spring) * (1.0 - u * u).max(0.0).sqrt();
            }
            at += w;
        }
        LEVEL - 1.5
    }

    /// 躯体：下面、側面、橋脚。dark は、側面の小さなアーチの奥。
    pub fn body(&self, dark: &mut Soup) -> Soup {
        let mut out = Soup::default();
        let s = &self.span;
        let long = s.a.distance(s.b);
        let d = (s.b - s.a) / long;
        let n = (long / SLICE).round() as usize;
        let step = long / n as f64;
        let ring = mm(&self.ring);
        let along = |p: DVec2| (p - s.a).dot(d);
        for i in 0..n {
            let (t0, t1) = (i as f64 * step, (i + 1) as f64 * step);
            // 端の値の代わりに、切れ目のすぐ内側の高さを使い、橋脚の角を立てる
            let (z0, z1) = (self.soffit(t0 + 0.02), self.soffit(t1 - 0.02));
            let low = |p: DVec2| z0 + (z1 - z0) * ((along(p) - t0) / step).clamp(0.0, 1.0);
            let top = |p: DVec2| s.top((along(p) / long).clamp(0.0, 1.0)) - 0.12;
            let side = d.perp() * 60.0;
            let strip = mm(&[s.a + d * t0 - side, s.a + d * t1 - side, s.a + d * t1 + side, s.a + d * t0 + side]);
            for r in region::common(&ring, &[], &strip) {
                let r = rings(&r).remove(0);
                out.face(&[r.iter().rev().map(|p| p.extend(low(*p))).collect()], BASE);
                out.face(&[r.iter().map(|p| p.extend(top(*p))).collect()], BASE);
                for k in 0..r.len() {
                    let (p, q) = (r[k], r[(k + 1) % r.len()]);
                    let cut = |t: f64| (along(p) - t).abs() < 0.01 && (along(q) - t).abs() < 0.01;
                    let quad = |z: &dyn Fn(DVec2) -> f64, h: &dyn Fn(DVec2) -> f64| vec![p.extend(z(p)), q.extend(z(q)), q.extend(h(q)), p.extend(h(p))];
                    if !(cut(t0) || cut(t1)) || i == 0 && cut(t0) || i + 1 == n && cut(t1) {
                        out.face(&[quad(&low, &top)], BASE);
                        let (e, l) = ((q - p).normalize_or_zero(), p.distance(q));
                        let (z0, z1) = (low(p).max(low(q)) + 0.4, top(p).min(top(q)) - 0.6);
                        if self.form.comb && i % 2 == 0 && z0 > LEVEL && l > step * 0.8 && z1 - z0 > 0.25 {
                            dark.block(p.extend(0.0), e, DVec3::new(0.0, -0.03, z0), DVec3::new(l, 0.0, z1), BASE);
                        }
                        continue;
                    }
                    // 隣の切れ端の下面の方が高ければ、その間が橋脚の面になる
                    let next = if cut(t0) { self.soffit(t0 - 0.02) } else { self.soffit(t1 + 0.02) };
                    if next > low(p) + 0.05 {
                        out.face(&[quad(&low, &|_| next)], BASE);
                    }
                }
            }
        }
        out
    }

    /// 高欄と、その上の灯具。石の高欄は小柱を並べ、鉄の高欄は横桟を渡す。
    pub fn parapet(&self, stone: &mut Soup, iron: &mut Soup, night: &mut Night) {
        let s = &self.span;
        let long = s.a.distance(s.b);
        let d = (s.b - s.a) / long;
        let z = |p: DVec2| s.top(s.along(p)) + 0.15;
        for i in 0..self.ring.len() {
            let (a, b) = (self.ring[i], self.ring[(i + 1) % self.ring.len()]);
            let (e, l) = ((b - a).normalize_or_zero(), a.distance(b));
            // 橋の入口は空けておく
            let t = s.along((a + b) / 2.0);
            if e.dot(d).abs() < 0.6 && !(0.06..0.94).contains(&t) || l < 0.8 {
                continue;
            }
            let at = |x: f64| { let p = a + e * x; p.extend(z(p)) };
            let n = (l / 3.0).ceil() as usize;
            for k in 0..n {
                let (x0, x1) = (l * k as f64 / n as f64, l * (k + 1) as f64 / n as f64);
                let (p, q) = (at(x0), at(x1));
                // 水面を照らす、高欄の外側の細い光
                let out = (e.perp() * -0.1).extend(-0.42);
                beam(night.of(self.form.glow), p + out, q + out, 0.07, (0.0, 0.05));
                if self.form.arcade {
                    arcade(stone, iron, p, q);
                } else if self.form.stone {
                    beam(stone, p, q, 0.42, (-0.2, 0.28));
                    beam(stone, p, q, 0.42, (0.86, 1.06));
                    let m = ((x1 - x0) / 0.42).floor().max(1.0);
                    for j in 0..m as usize {
                        let c = at(x0 + (x1 - x0) * (j as f64 + 0.5) / m);
                        stone.block(c, e, DVec3::new(-0.09, 0.11, 0.28), DVec3::new(0.09, 0.31, 0.86), BASE);
                    }
                } else {
                    beam(stone, p, q, 0.35, (-0.2, 0.2));
                    let up = (e.perp() * 0.14).extend(0.0);
                    for h in [0.42, 0.64, 0.86] {
                        beam(iron, p + up, q + up, 0.05, (h, h + 0.05));
                    }
                    beam(iron, p + up - (e.perp() * 0.02).extend(0.0), q + up, 0.1, (1.08, 1.16));
                    iron.block(p + up, e, DVec3::new(-0.05, -0.02, 0.2), DVec3::new(0.05, 0.08, 1.1), BASE);
                }
            }
            // 親柱と灯具
            let m = (l / self.form.lamps).round().max(1.0) as usize;
            if l < 6.0 {
                continue;
            }
            for k in 0..=m {
                let c = at((l * k as f64 / m as f64).clamp(0.6, l - 0.6)) + (e.perp() * 0.21).extend(0.0);
                let end = s.along(c.truncate());
                if self.form.arcade && !(0.12..0.88).contains(&end) {
                    lantern(stone, iron, night, c, e);
                    continue;
                }
                stone.block(c, e, DVec3::new(-0.3, -0.3, -0.2), DVec3::new(0.3, 0.3, 1.3), BASE);
                iron.column(c + DVec3::Z * 1.3, 0.06, 2.0, BASE);
                iron.block(c, e, DVec3::new(-0.2, -0.2, 3.3), DVec3::new(0.2, 0.2, 3.38), BASE);
                night.of(Glow::White).block(c, e, DVec3::new(-0.16, -0.16, 3.38), DVec3::new(0.16, 0.16, 3.85), BASE);
                iron.block(c, e, DVec3::new(-0.22, -0.22, 3.85), DVec3::new(0.22, 0.22, 3.95), BASE);
            }
        }
    }
}

/// p から q までの、小さいアーチの開口が並ぶ石の高欄。開口には、青銅の細い棒を立てる。
fn arcade(stone: &mut Soup, iron: &mut Soup, p: DVec3, q: DVec3) {
    const THICK: f64 = 0.42;
    let l = p.truncate().distance(q.truncate());
    let e = (q - p) / l;
    let n = e.truncate().perp().normalize_or_zero().extend(0.0) * THICK;
    beam(stone, p, q, THICK, (-0.2, 0.36));
    beam(stone, p - n * 0.1, q - n * 0.1, THICK * 1.2, (1.04, 1.24));
    let m = (l / 1.45).round().max(1.0) as usize;
    let step = l / m as f64;
    // 開口の幅の半分、アーチの始まる高さ、壁の上端
    let (r, spring, top) = (0.27, 0.72, 1.04);
    for k in 0..m {
        let c = p + e * step * (k as f64 + 0.5);
        for (a, b) in [(-step / 2.0, -r), (r, step / 2.0)] {
            beam(stone, c + e * a, c + e * b, THICK, (0.36, top));
        }
        let arc: Vec<DVec3> = (0..=8).map(|i| { let t = i as f64 / 8.0 * std::f64::consts::PI; c - e * (t.cos() * r) + DVec3::Z * (spring + t.sin() * r) }).collect();
        let mut face = arc.clone();
        face.extend([c + e * r + DVec3::Z * top, c - e * r + DVec3::Z * top]);
        // 川の側と道の側の面と、アーチの内側
        stone.face(&[face.iter().map(|p| *p + n).collect()], BASE);
        stone.face(&[face.iter().rev().copied().collect()], BASE);
        for w in arc.windows(2) {
            stone.face(&[vec![w[0], w[1], w[1] + n, w[0] + n]], BASE);
        }
        for x in [-0.09, 0.09] {
            iron.column(c + e * x + n * 0.5 + DVec3::Z * 0.36, 0.035, 0.6, BASE);
        }
    }
}

/// 橋の端の親柱：石の台と八角の柱の上に、青銅の六角の灯籠を載せる。c は足元、e は橋の向き。
fn lantern(stone: &mut Soup, iron: &mut Soup, night: &mut Night, c: DVec3, e: DVec2) {
    let (at, z, turn) = (c.truncate(), c.z, e.to_angle());
    stone.block(c, e, DVec3::new(-0.6, -0.6, -0.2), DVec3::new(0.6, 0.6, 1.3), BASE);
    lathe(stone, at, turn, 8, &[(0.48, z + 1.3), (0.44, z + 1.5), (0.33, z + 1.6), (0.31, z + 3.3), (0.42, z + 3.4), (0.42, z + 3.5), (0.0, z + 3.5)]);
    lathe(iron, at, turn, 6, &[(0.3, z + 3.5), (0.62, z + 3.72), (0.62, z + 3.8), (0.0, z + 3.8)]);
    lathe(night.of(Glow::White), at, turn, 6, &[(0.46, z + 3.8), (0.52, z + 4.55)]);
    lathe(iron, at, turn, 6, &[(0.5, z + 4.5), (0.66, z + 4.55), (0.66, z + 4.64), (0.4, z + 4.85), (0.12, z + 5.0), (0.05, z + 5.35), (0.0, z + 5.4)]);
    for i in 0..6 {
        let d = DVec2::from_angle(turn + i as f64 / 6.0 * std::f64::consts::TAU);
        iron.block((at + d * 0.52).extend(z), d, DVec3::new(-0.04, -0.04, 3.8), DVec3::new(0.04, 0.04, 4.55), BASE);
    }
}

/// 川の上の高速道路の路面の高さ（T.P. m）。大江橋の上に、車の通れる高さを残す。
pub const HIGH: f64 = 13.0;

/// 高架の部分ごとの立体
#[derive(Default)]
pub struct Elevated {
    pub top: Soup,
    /// 鋼の桁
    pub beam: Soup,
    /// 床版、橋脚、道路灯の柱
    pub body: Soup,
    /// 遮音壁と、その緑の線
    pub wall: Soup,
    pub stripe: Soup,
    pub line: Soup,
}

/// 高速道路の高架：中心線と車線の数、路面の範囲
pub struct Viaduct {
    pub list: Vec<Region>,
    lines: Vec<(Vec<DVec2>, usize)>,
}

impl Viaduct {
    pub fn new(ways: &[Way], reach: f64) -> Viaduct {
        let up = |w: &&Way| w.tag("highway").starts_with("motorway") && !w.tag("bridge").is_empty() && w.num("layer").unwrap_or(0.0) >= 2.0;
        let lines: Vec<(Vec<DVec2>, usize)> = ways.iter().filter(up).map(|w| (w.line.clone(), w.num("lanes").unwrap_or(2.0) as usize)).collect();
        let wide: Vec<Ring> = lines.iter().flat_map(|(l, n)| widen(l, *n as f64 * 1.65 + 1.1)).collect();
        // 並んで走る車線の間の、細いすき間をふさぐ
        let joined = region::grow(&region::grow(&region::union(&wide), 700.0), -700.0);
        Viaduct { list: region::meet(&joined, &square(DVec2::splat(-reach), reach * 2.0)), lines }
    }

    /// 橋脚の位置。free は、柱を立ててよい所か。
    fn posts(&self, free: impl Fn(DVec2) -> bool) -> Vec<(DVec2, DVec2, f64)> {
        let mut out: Vec<(DVec2, DVec2, f64)> = vec![];
        for (l, n) in &self.lines {
            for (p, d) in super::roads::steps(l, 6.0) {
                if free(p) && within(p, &self.list) && out.iter().all(|q| q.0.distance(p) > 34.0) {
                    out.push((p, d, *n as f64 * 1.65 + 0.8));
                }
            }
        }
        out
    }

    /// foot は柱の足元の高さ、free は柱を立ててよい所か、blue は夜に橋脚を青く照らす所か。
    pub fn build(&self, foot: impl Fn(DVec2) -> f64, free: impl Fn(DVec2) -> bool, blue: impl Fn(DVec2) -> bool, night: &mut Night) -> Elevated {
        let Elevated { mut top, mut beam, mut body, mut wall, mut stripe, mut line } = Elevated::default();
        deck::slab(&mut top, &self.list, HIGH, 0.1);
        deck::slab(&mut body, &self.list, HIGH - 0.1, 0.5);
        deck::slab(&mut beam, &region::grow(&self.list, -1300.0), HIGH - 0.6, 1.5);
        // 遮音壁と、その緑の線
        deck::guard(&mut wall, &self.list, HIGH - 0.6, 2.3, 0.25, |_| false);
        let wide = region::grow(&self.list, 25.0);
        deck::guard(&mut stripe, &wide, HIGH + 0.95, 0.16, 0.3, |_| false);
        for (p, d, half) in self.posts(free) {
            let z = foot(p);
            body.block(p.extend(0.0), d, DVec3::new(-1.1, -1.5, z), DVec3::new(1.1, 1.5, HIGH - 3.4), BASE);
            if blue(p) {
                // 柱の四方の足元から、柱と桁を照らす光
                for (x, y) in [(0.0, 1.0), (0.0, -1.0), (1.0, 0.0), (-1.0, 0.0)] {
                    let n = d.rotate(dvec2(x, y));
                    let c = p + n * if x == 0.0 { 2.3 } else { 1.9 };
                    night.of(Glow::Blue).block(c.extend(0.0), n, DVec3::new(-0.2, -1.0, z.max(LEVEL + 0.6)), DVec3::new(0.2, 1.0, z.max(LEVEL + 0.6) + 0.12), BASE);
                }
            }
            // 桁を受ける、横に張り出した梁
            for (w, z0, z1) in [(0.55, HIGH - 3.9, HIGH - 3.0), (1.0, HIGH - 3.0, HIGH - 2.1)] {
                let (o, e) = (p.extend(0.0), DVec3::new(1.2, half * w, z1));
                body.block(o, d, DVec3::new(-1.2, -half * w, z0), e, BASE);
                let r = [dvec2(-1.2, -half * w), dvec2(-1.2, half * w), dvec2(1.2, half * w), dvec2(1.2, -half * w)].map(|q| (p + d.rotate(q)).extend(z0));
                body.face(&[r.to_vec()], BASE);
            }
        }
        for (l, n) in &self.lines {
            for (i, (p, d)) in super::roads::steps(l, 6.0).into_iter().enumerate() {
                if !within(p, &self.list) {
                    continue;
                }
                for k in 1..*n {
                    let c = p + d.perp() * (*n as f64 / 2.0 - k as f64) * 3.3;
                    line.block(c.extend(HIGH), d, DVec3::new(-1.5, -0.08, 0.0), DVec3::new(1.5, 0.08, 0.012), BASE);
                }
                // 道路灯：左右交互に、腕の先の光る面
                if i % 5 == 2 {
                    let side = if i % 10 == 2 { 1.0 } else { -1.0 } * (*n as f64 * 1.65 + 0.9);
                    let c = (p + d.perp() * side).extend(HIGH);
                    if within(p + d.perp() * side * 0.8, &self.list) {
                        body.column(c, 0.09, 9.0, BASE);
                        let arm = d.perp() * -side.signum();
                        body.block(c, arm, DVec3::new(0.0, -0.05, 8.9), DVec3::new(2.4, 0.05, 9.0), BASE);
                        let (a, b) = ((c.truncate() + arm * 1.5).extend(HIGH + 8.88), (c.truncate() + arm * 2.4).extend(HIGH + 8.88));
                        night.strip(Glow::White, a, b, 0.34);
                    }
                }
            }
        }
        Elevated { top, beam, body, wall, stripe, line }
    }

    /// 走っている車の位置と向き
    pub fn cars(&self, inside: impl Fn(DVec2) -> bool) -> Vec<super::street::Spot> {
        use super::street::{Spot, Spread, Thing, heading, pick};
        let (mut out, mut used) = (vec![], Spread::new());
        for (j, (l, n)) in self.lines.iter().enumerate() {
            for (i, (p, d)) in super::roads::steps(l, 9.0).into_iter().enumerate() {
                for k in 0..*n {
                    let m = i * 8 + k + j * 5003;
                    let q = p + d.perp() * (*n as f64 / 2.0 - k as f64 - 0.5) * 3.3;
                    if pick(m, 301) < 0.16 && inside(q) && within(q, &self.list) && used.clear(q, 2.6) && used.clear(q + d * 5.0, 3.0) && used.clear(q - d * 5.0, 3.0) {
                        used.add(q);
                        out.push(Spot { of: Thing::Car, at: q.extend(HIGH), angle: heading(d) });
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::corners;

    const ARCH: Form = Form { name: "", bays: &[1.0, 1.0], arch: true, rise: 1.0, stone: true, tint: [0; 3], lamps: 10.0, comb: false, arcade: false, glow: Glow::White };

    fn bridge(form: Form) -> Bridge {
        let ring = corners(dvec2(0.0, -5.0), dvec2(65.0, 5.0));
        Bridge { form, ring: ring.clone(), span: Span { ring, a: DVec2::ZERO, b: dvec2(65.0, 0.0), z: (3.0, 4.0), rise: form.rise } }
    }

    #[test]
    fn bridges_leave_room_for_boats_and_stand_on_piers() {
        let b = bridge(ARCH);
        // 路面は、両端で岸の高さ、中央で高まりの分だけ高い
        assert!((b.span.top(0.0) - 3.0).abs() < 1e-9 && (b.span.top(1.0) - 4.0).abs() < 1e-9 && (b.span.top(0.5) - 4.5).abs() < 1e-9);
        // 径間の中央は高く、橋脚と橋台は水面の下まで続く
        assert!(b.soffit(17.5) > LEVEL + 2.0 && b.soffit(32.5) < LEVEL && b.soffit(1.0) < LEVEL);
        let s = b.body(&mut Soup::default());
        assert!(s.pos.iter().all(|p| p.z < b.span.top(b.span.along(p.truncate())) && p.y.abs() < 5.001));
        // 上の面が、橋の輪郭をちょうど覆う
        assert!((s.seen_from_above() - 650.0).abs() < 1.0, "{}", s.seen_from_above());
    }

    #[test]
    fn arcaded_parapets_have_lanterns_at_the_ends() {
        let b = bridge(Form { arcade: true, ..ARCH });
        let (mut stone, mut iron, mut night) = (Soup::default(), Soup::default(), Night::default());
        b.parapet(&mut stone, &mut iron, &mut night);
        // 灯籠は、橋の両端だけにある。中ほどの灯具は、路面から 4.2m より低い。
        let high: Vec<&DVec3> = iron.pos.iter().filter(|p| p.z - b.span.top(b.span.along(p.truncate())) > 4.7).collect();
        assert!(!high.is_empty() && high.iter().all(|p| p.x < 8.0 || p.x > 57.0));
        assert!(stone.pos.iter().chain(&iron.pos).all(|p| p.is_finite() && p.y.abs() < 6.0));
    }

    #[test]
    fn girders_are_flat_below() {
        let b = bridge(Form { arch: false, rise: 0.0, ..ARCH });
        let t = |s: f64| b.span.top(s / 65.0) - b.soffit(s);
        assert!((t(10.0) - GIRDER).abs() < 1e-9 && (t(20.0) - GIRDER).abs() < 1e-9);
    }

    #[test]
    fn banks_face_the_water_and_carry_a_rail() {
        let tag = |k: &str, v: &str| (k.to_string(), v.to_string());
        let mut line = corners(dvec2(-300.0, -20.0), dvec2(300.0, 20.0));
        line.push(line[0]);
        let w = Way { tags: [tag("natural", "water"), tag("water", "river")].into(), line };
        // 川に接した、種類の書かれていない水面は川に含め、離れた池は含めない
        let mut side = corners(dvec2(0.0, 20.0), dvec2(10.0, 60.0));
        side.push(side[0]);
        let mut pond = corners(dvec2(50.0, 100.0), dvec2(60.0, 110.0));
        pond.push(pond[0]);
        let other = |line| Way { tags: [tag("natural", "water")].into(), line };
        let river = water(&[w, other(side), other(pond)], 200.0);
        let size: f64 = river.iter().map(Region::area).sum::<f64>() / 1e6;
        assert!((size - (400.0 * 40.0 + 400.0)).abs() < 1.0, "{size}");
        assert!((surface(&river).seen_from_above() - size).abs() < 1.0);
    }
}
