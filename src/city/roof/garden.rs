//! 屋上に広場のある建物の、広場の部分。どの建物でも同じ部分は rooftop.rs で作る。長さは m。
//!
//! 階、床の仕上げ、植えてあるものは公開資料による（出典は docs/verification/41.md）。
//! 資料に面積があるのは阪神のビルだけで、ほかの面積と、建物の中での位置、物の配置は推定。

use crate::city::classic::lathe;
use crate::city::deck::{self, rings};
use crate::city::frame;
use crate::city::night::{Glow, Night};
use crate::city::rooftop::{Roof, sheet};
use crate::city::site::{METAL, Yard, center, plain};
use crate::city::soup::Soup;
use crate::city::street::{Spot, Thing, pick};
use crate::doc::*;
use crate::geometry::BASE;
use crate::region::{self, Region};
use glam::{DVec2, DVec3, dvec2, dvec3};
use std::f64::consts::TAU;

/// 広場の種類
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// 土の色の舗装に、丸い植え込み
    Court,
    /// 木のデッキと芝生。parasol なら、水の湧く作品と、黄色いパラソルの席を置く。
    Deck { parasol: bool },
    /// 砂利と飛石、石灯籠のある和風の庭
    Calm,
    /// 畑、水田、ぶどう棚、発電の設備
    Farm,
    /// 白い壁で囲んだ、木のデッキの中庭
    Patio,
}

impl Kind {
    /// 縁の植栽の帯の幅
    fn belt(self) -> f64 {
        match self {
            Kind::Court => 3.2,
            Kind::Deck { .. } => 2.4,
            Kind::Calm => 2.6,
            Kind::Farm | Kind::Patio => 1.4,
        }
    }

    /// 床の名前、仕上げの番号、色
    fn floor(self) -> (&'static str, u8, [u8; 3]) {
        match self {
            // 風の広場の床は、空中写真で土の色に見える
            Kind::Court | Kind::Deck { parasol: true } => ("土色の舗装", 13, [186, 160, 122]),
            Kind::Calm => ("砂利", 32, [176, 172, 160]),
            Kind::Farm => ("畑の通路", 13, [170, 156, 130]),
            Kind::Deck { .. } | Kind::Patio => ("木のデッキ", 4, [150, 118, 84]),
        }
    }
}

/// 建物の名前、広場の床の足元からの高さの範囲、広場の面積（m²）、種類
pub struct Garden {
    name: &'static str,
    z: (f64, f64),
    area: f64,
    of: Kind,
    /// この点に近い側から取る。なければ、まとまった広さの取れる側にする。
    near: Option<(f64, f64)>,
}

const GARDENS: [Garden; 8] = [
    // 12階の屋上広場
    Garden { name: "ツインタワーズ・サウス", z: (55.0, 66.0), area: 1000.0, of: Kind::Court, near: None },
    // 14階の天空の農園、11階の風の広場、10階の和らぎの庭。
    // 11階と14階の間は約140段の階段で、屋根の高さの差（20.7m）と合うことから、どの屋根かを決めた。
    Garden { name: "ノースゲートビルディング", z: (76.0, 78.0), area: 900.0, of: Kind::Farm, near: Some((-140.0, 0.0)) },
    Garden { name: "ノースゲートビルディング", z: (55.0, 57.0), area: 1300.0, of: Kind::Deck { parasol: true }, near: Some((-110.0, 12.0)) },
    Garden { name: "ノースゲートビルディング", z: (48.5, 50.5), area: 550.0, of: Kind::Calm, near: None },
    // 15〜17階の太陽の広場のうち、広い2面
    Garden { name: "サウスゲートビルディング", z: (64.5, 66.0), area: 800.0, of: Kind::Patio, near: None },
    Garden { name: "サウスゲートビルディング", z: (59.0, 61.0), area: 480.0, of: Kind::Patio, near: None },
    // グランフロント大阪の9階のテラスガーデン。南館の方が小さい。
    // 空中写真では、南館は低層部の南東の側、北館は西の側にある。
    Garden { name: "南館", z: (44.5, 46.5), area: 900.0, of: Kind::Deck { parasol: false }, near: Some((-135.0, 95.0)) },
    Garden { name: "北館", z: (43.5, 45.5), area: 1700.0, of: Kind::Deck { parasol: false }, near: Some((-240.0, 310.0)) },
];

/// 建物 name の、足元から高さ z の屋根にある広場
pub fn find(name: &str, z: f64) -> Option<&'static Garden> {
    GARDENS.iter().find(|g| g.name == name && (g.z.0..g.z.1).contains(&z))
}

/// 広場に置く物
#[derive(Default)]
struct Put {
    list: Vec<Spot>,
    /// 人を立たせない範囲。中心と半径。
    taken: Vec<(DVec2, f64)>,
    a: DVec2,
    z: f64,
    curb: Soup,
    soil: Soup,
    wood: Soup,
    water: Soup,
    crop: Soup,
    white: Soup,
    parasol: Soup,
    panel: Soup,
}

impl Put {
    /// 縁の帯の内側に、種類に合わせた物を並べる
    fn fill(&mut self, of: Kind, free: &[Region], angle: f64) {
        let cells = |inset: f64, every: f64| deck::posts(&region::grow(free, -inset * 1000.0), angle, every, |_| true);
        match of {
            Kind::Court => cells(3.3, 9.5).into_iter().take(4).enumerate().for_each(|(i, q)| self.planter(i, q)),
            Kind::Deck { parasol } => {
                let list = cells(3.3, 7.2);
                let mid = list.iter().sum::<DVec2>() / list.len().max(1) as f64;
                let heart = (0..list.len()).min_by(|i, j| list[*i].distance(mid).total_cmp(&list[*j].distance(mid)));
                for (i, q) in list.iter().enumerate() {
                    match i % 4 {
                        _ if parasol && heart == Some(i) => self.fountain(*q),
                        0 | 2 => self.lawn(*q, dvec2(2.9, 2.9)),
                        1 => self.planter(i, *q),
                        _ => [-1.0, 1.0].into_iter().for_each(|x| self.table(*q + self.a * x * 1.7, parasol)),
                    }
                }
            }
            Kind::Calm => {
                for (i, q) in cells(2.4, 6.4).into_iter().enumerate() {
                    match i % 3 {
                        0 => {
                            // 苔の築山と低い木
                            lathe(&mut self.soil, q, 0.0, 28, &[(2.1, self.z + 0.05), (1.7, self.z + 0.3), (0.9, self.z + 0.48), (0.0, self.z + 0.54)]);
                            self.list.push(Spot { of: Thing::Yard, at: q.extend(self.z + 0.45), angle: pick(i, 730) * 360.0 });
                            self.taken.push((q, 2.1));
                        }
                        1 => self.lantern(q),
                        _ => {
                            // 水の湧く丸い石
                            lathe(&mut self.curb, q, 0.0, 28, &[(0.8, self.z), (0.95, self.z + 0.3), (0.8, self.z + 0.55), (0.62, self.z + 0.55)]);
                            self.water.column(q.extend(self.z + 0.3), 0.64, 0.22, BASE);
                            self.taken.push((q, 1.0));
                        }
                    }
                    // 飛石
                    for k in 0..5 {
                        let at = q + self.a.rotate(dvec2(2.6 + 0.12 * (k % 2) as f64, (k as f64 - 2.0) * 0.95));
                        self.curb.column(at.extend(self.z), 0.33, 0.12, BASE);
                    }
                }
            }
            Kind::Farm => {
                for (i, q) in cells(3.4, 7.0).into_iter().enumerate() {
                    self.taken.push((q, 3.4));
                    match i % 7 {
                        1 => self.paddy(q),
                        3 => self.trellis(q),
                        5 => self.power(q),
                        _ => self.field(i, q),
                    }
                }
            }
            Kind::Patio => {
                for (i, q) in cells(2.6, 6.6).into_iter().enumerate() {
                    if i % 3 == 0 {
                        // 白い壁を背にした、長い植え込み
                        self.white.block(q.extend(self.z), self.a, dvec3(-2.4, 0.9, 0.0), dvec3(2.4, 1.1, 2.3), BASE);
                        self.white.block(q.extend(self.z), self.a, dvec3(-2.4, -0.4, 0.0), dvec3(2.4, 0.9, 0.45), BASE);
                        self.soil.block(q.extend(self.z), self.a, dvec3(-2.3, -0.3, 0.45), dvec3(2.3, 0.85, 0.48), BASE);
                        for k in -1..=1 {
                            self.list.push(Spot { of: Thing::Hedge, at: (q + self.a.rotate(dvec2(k as f64 * 1.6, 0.3))).extend(self.z + 0.45), angle: angle.to_degrees() });
                        }
                        self.taken.push((q, 2.4));
                    } else if i % 3 == 1 {
                        self.table(q, false);
                    } else {
                        self.planter(i, q);
                    }
                }
            }
        }
    }

    /// 木のベンチで囲んだ、丸い植え込み
    fn planter(&mut self, i: usize, q: DVec2) {
        const N: usize = 36;
        let (r, z) = (2.1 + 0.5 * pick(i, 712), self.z);
        self.taken.push((q, r));
        self.curb.column(q.extend(z), r, 0.42, BASE);
        self.soil.column(q.extend(z + 0.42), r - 0.15, 0.04, BASE);
        let ring = |r: f64| (0..N).map(move |k| q + DVec2::from_angle(k as f64 / N as f64 * TAU) * r);
        let (inner, outer): (Vec<DVec2>, Vec<DVec2>) = (ring(r - 0.1).collect(), ring(r + 0.45).collect());
        self.wood.face(&[outer.iter().map(|p| p.extend(z + 0.46)).collect(), inner.iter().rev().map(|p| p.extend(z + 0.46)).collect()], BASE);
        for k in 0..N {
            let (p, w) = (outer[k], outer[(k + 1) % N]);
            self.wood.face(&[vec![p.extend(z + 0.38), w.extend(z + 0.38), w.extend(z + 0.46), p.extend(z + 0.46)]], BASE);
        }
        self.list.push(Spot { of: Thing::Yard, at: q.extend(z + 0.45), angle: pick(i, 713) * 360.0 });
        for k in 0..5 {
            self.list.push(Spot { of: Thing::Hedge, at: (q + DVec2::from_angle(k as f64 / 5.0 * TAU) * (r - 0.85)).extend(z + 0.45), angle: k as f64 * 72.0 + 90.0 });
        }
    }

    /// 低い縁で囲んだ、四角い芝生
    fn lawn(&mut self, q: DVec2, h: DVec2) {
        self.curb.block(q.extend(self.z), self.a, (-h).extend(0.0), h.extend(0.14), BASE);
        let h = h - 0.12;
        self.soil.block(q.extend(self.z), self.a, (-h).extend(0.14), h.extend(0.2), BASE);
    }

    /// 木の卓と4つの椅子
    fn table(&mut self, q: DVec2, shade: bool) {
        self.wood.column(q.extend(self.z + 0.06), 0.05, if shade { 2.4 } else { 0.62 }, BASE);
        self.wood.column(q.extend(self.z + 0.68), 0.5, 0.04, BASE);
        for k in 0..4 {
            let d = DVec2::from_angle(k as f64 / 4.0 * TAU + 0.78);
            self.wood.block((q + d * 0.95).extend(self.z + 0.06), d, dvec3(-0.2, -0.2, 0.36), dvec3(0.2, 0.2, 0.42), BASE);
            self.wood.block((q + d * 0.95).extend(self.z + 0.06), d, dvec3(0.17, -0.2, 0.0), dvec3(0.2, 0.2, 0.8), BASE);
        }
        if shade {
            lathe(&mut self.parasol, q, 0.0, 8, &[(0.0, self.z + 2.54), (1.45, self.z + 2.1), (0.0, self.z + 2.6)]);
        }
        self.taken.push((q, 1.4));
    }

    /// 水の湧く四角い池と、風で動く白い羽根の作品
    fn fountain(&mut self, q: DVec2) {
        self.curb.block(q.extend(self.z), self.a, dvec3(-3.0, -3.0, 0.0), dvec3(3.0, 3.0, 0.3), BASE);
        self.water.block(q.extend(self.z), self.a, dvec3(-2.8, -2.8, 0.3), dvec3(2.8, 2.8, 0.32), BASE);
        for (k, (r, tall)) in [(1.3, 5.2), (1.3, 4.2), (1.3, 6.1)].into_iter().enumerate() {
            let at = q + DVec2::from_angle(k as f64 / 3.0 * TAU) * r;
            self.white.column(at.extend(self.z + 0.3), 0.05, tall, BASE);
            let d = DVec2::from_angle(k as f64 * 1.1 + 0.4);
            for (x, up) in [(1.0, 0.16), (-1.0, -0.1)] {
                let (o, u) = ((at + d * 0.1 * x).extend(self.z + 0.3 + tall), (d * x * 1.7).extend(up * 1.7));
                self.white.slab(o - d.perp().extend(0.0) * 0.25, u, d.perp().extend(0.0) * 0.5, DVec3::Z * 0.03 * x, BASE);
            }
        }
        self.taken.push((q, 4.2));
    }

    /// 石灯籠
    fn lantern(&mut self, q: DVec2) {
        let z = self.z;
        lathe(&mut self.curb, q, 0.4, 6, &[(0.42, z), (0.42, z + 0.2), (0.16, z + 0.28), (0.14, z + 1.0), (0.36, z + 1.12), (0.36, z + 1.22), (0.22, z + 1.24), (0.22, z + 1.52), (0.52, z + 1.56), (0.1, z + 1.84), (0.0, z + 1.98)]);
        self.taken.push((q, 0.7));
    }

    /// 作物の畝を並べた畑
    fn field(&mut self, i: usize, q: DVec2) {
        self.wood.block(q.extend(self.z), self.a, dvec3(-2.7, -2.1, 0.0), dvec3(2.7, 2.1, 0.36), BASE);
        self.soil.block(q.extend(self.z), self.a, dvec3(-2.6, -2.0, 0.36), dvec3(2.6, 2.0, 0.39), BASE);
        for r in 0..5 {
            let y = (r as f64 - 2.0) * 0.8;
            for k in 0..9 {
                let (x, n) = ((k as f64 - 4.0) * 0.57, i * 97 + r * 11 + k);
                // 畑ごとに、作物の高さを変える
                let (w, tall) = (0.17 + 0.09 * pick(n, 731), (0.2 + 0.5 * pick(i, 732)) * (0.75 + 0.5 * pick(n, 733)));
                self.crop.block((q + self.a.rotate(dvec2(x, y))).extend(self.z + 0.39), DVec2::from_angle(pick(n, 734) * TAU), dvec3(-w, -w, 0.0), dvec3(w, w, tall), BASE);
            }
        }
    }

    /// 稲を植えた水田
    fn paddy(&mut self, q: DVec2) {
        self.wood.block(q.extend(self.z), self.a, dvec3(-2.8, -2.2, 0.0), dvec3(2.8, 2.2, 0.34), BASE);
        self.water.block(q.extend(self.z), self.a, dvec3(-2.65, -2.05, 0.34), dvec3(2.65, 2.05, 0.36), BASE);
        for x in -7..=7 {
            for y in -5..=5 {
                let at = q + self.a.rotate(dvec2(x as f64 * 0.34, y as f64 * 0.37));
                self.crop.block(at.extend(self.z + 0.36), self.a, dvec3(-0.05, -0.05, 0.0), dvec3(0.05, 0.05, 0.5), BASE);
            }
        }
    }

    /// ぶどう棚：木の柱と梁に、葉をまばらに載せる
    fn trellis(&mut self, q: DVec2) {
        let o = q.extend(self.z);
        for x in [-2.5, 0.0, 2.5] {
            for y in [-1.8, 1.8] {
                self.wood.block(o, self.a, dvec3(x - 0.05, y - 0.05, 0.0), dvec3(x + 0.05, y + 0.05, 2.2), BASE);
            }
            self.wood.block(o, self.a, dvec3(x - 0.05, -2.1, 2.2), dvec3(x + 0.05, 2.1, 2.3), BASE);
        }
        for k in 0..9 {
            let y = (k as f64 - 4.0) * 0.48;
            self.wood.block(o, self.a, dvec3(-2.8, y - 0.02, 2.3), dvec3(2.8, y + 0.02, 2.35), BASE);
        }
        for i in 0..70 {
            let (x, y) = ((pick(i, 735) - 0.5) * 5.2, (pick(i, 736) - 0.5) * 3.8);
            let w = 0.18 + 0.14 * pick(i, 737);
            self.crop.block((q + self.a.rotate(dvec2(x, y))).extend(self.z + 2.3), DVec2::from_angle(pick(i, 738) * TAU), dvec3(-w, -w, 0.0), dvec3(w, w, 0.1 + 0.14 * pick(i, 739)), BASE);
        }
    }

    /// 太陽光パネル2列と、小さい風力発電機
    fn power(&mut self, q: DVec2) {
        // パネルは南へ向けて、15度傾ける
        let (u, n) = (DVec3::X, dvec3(0.0, -15f64.to_radians().sin(), 15f64.to_radians().cos()));
        for y in [-1.2, 0.9] {
            let o = (q + dvec2(-2.4, y)).extend(self.z + 0.45);
            self.panel.slab(o, u * 4.8, n.cross(u) * 1.65, n * 0.05, BASE);
            for x in [0.2, 2.4, 4.6] {
                self.white.block(o.with_z(self.z), DVec2::X, dvec3(x - 0.03, 0.05, 0.0), dvec3(x + 0.03, 0.11, 0.45), BASE);
                self.white.block(o.with_z(self.z), DVec2::X, dvec3(x - 0.03, 1.45, 0.0), dvec3(x + 0.03, 1.51, 0.83), BASE);
            }
        }
        let c = (q + dvec2(2.9, 2.4)).extend(self.z);
        self.white.column(c, 0.09, 6.0, BASE);
        for k in 0..3 {
            // 縦に長い羽根が、軸のまわりを回る型
            let d = DVec2::from_angle(k as f64 / 3.0 * TAU);
            self.white.block(c, d, dvec3(0.75, -0.12, 4.0), dvec3(0.79, 0.12, 6.4), BASE);
            self.white.block(c, d, dvec3(0.0, -0.03, 5.1), dvec3(0.77, 0.03, 5.16), BASE);
        }
    }
}

/// 屋根の一部を広場にし、残りの範囲を返す。縁に沿って植栽の帯を回し、中を種類ごとに変える。
/// 高い部分の壁に近い所から、面積が合うまで取る。
pub fn build(s: &mut Yard, night: &mut Night, roof: &Roof, angle: f64, g: &Garden) -> Option<Vec<Region>> {
    let (z, want) = (roof.z, g.area);
    let inner = region::grow(&roof.open, -500.0);
    let whole = inner.into_iter().max_by(|a, b| a.area().total_cmp(&b.area()))?;
    // 高い部分の壁から外へ、広さが合うまで取る
    let a = DVec2::from_angle(angle);
    let axis = [a, -a, a.perp(), -a.perp()].into_iter().map(|d: DVec2| {
        let top = |r: &Region| region::points(&r.outline).iter().map(|q| q.dot(d)).fold(f64::MIN, f64::max);
        // 位置を決めた広場は屋根の端から、ほかは高い部分の壁から取る
        let edge = region::points(&whole.outline).iter().map(|q| q.dot(d)).fold(f64::MAX, f64::min);
        (d, if g.near.is_some() { edge } else { roof.above.iter().map(top).fold(f64::MIN, f64::max) }, top(&whole))
    });
    let part_ = |d: DVec2, lo: f64, t: f64| {
        let far = 400_000.0;
        let m = region::points(&whole.outline)[0];
        let m = m - d * (m.dot(d) - lo) - d.perp() * 200_000.0;
        let ring = [m, m + d * t, m + d * t + d.perp() * far, m + d.perp() * far].map(|q| [q.x, q.y]).to_vec();
        region::meet(std::slice::from_ref(&whole), &[Region { outline: ring, holes: vec![] }])
    };
    // まとまりがよく、広い空きの取れる側を選ぶ
    let best = axis.filter(|(_, lo, hi)| hi - lo > 6000.0).filter_map(|(d, lo, hi)| {
        let (mut x, mut y) = (0.0, hi - lo);
        for _ in 0..30 {
            let m = (x + y) / 2.0;
            if frame::area(&part_(d, lo, m)) < want { x = m } else { y = m }
        }
        let r = part_(d, lo, y).into_iter().max_by(|a, b| a.area().total_cmp(&b.area()))?;
        let score = match g.near {
            Some(p) => -center(&region::points(&r.outline)).distance(DVec2::from(p) * 1000.0),
            None => region::grow(std::slice::from_ref(&r), -5000.0).iter().map(Region::area).sum(),
        };
        Some((score, r))
    }).max_by(|a, b| a.0.total_cmp(&b.0));
    // 四方を高い部分に囲まれた屋根や、ほぼ全体が広場になる屋根では、全体を使う
    let yard = [if frame::area(std::slice::from_ref(&whole)) < want * 1.15 { whole.clone() } else { best.map_or_else(|| whole.clone(), |b| b.1) }];
    let free = region::grow(&yard, -g.of.belt() * 1000.0);
    let beds = region::minus(&region::grow(&yard, -200.0), &free);
    let (mut pave, mut soil, mut curb, mut wood) = (Soup::default(), Soup::default(), Soup::default(), Soup::default());
    sheet(&mut pave, &yard, z + 0.06);
    sheet(&mut soil, &beds, z + 0.42);
    // 植栽の帯の縁。広場の側には、座れる高さの木を載せる。
    deck::guard(&mut curb, &free, z, 0.45, -0.18, |_| false);
    deck::guard(&mut wood, &free, z + 0.45, 0.06, 0.42, |q| pick((q.x * 0.4) as i64 as usize ^ (q.y * 0.4) as i64 as usize, 711) < 0.45);
    night.edge(Glow::Warm, &free, z + 0.34, |_| false);
    let mut put = Put { list: vec![], taken: vec![], a, z, curb, soil, wood, ..Default::default() };
    put.fill(g.of, &free, angle);
    // 帯の中の木と低木
    for (i, q) in deck::posts(&beds, angle, 3.4, |_| true).into_iter().enumerate() {
        put.list.push(Spot { of: if pick(i, 714) < 0.62 { Thing::Yard } else { Thing::Hedge }, at: q.extend(z + 0.4), angle: pick(i, 715) * 360.0 });
    }
    for r in region::grow(&free, 1100.0).iter().flat_map(rings) {
        for i in 0..r.len() {
            let (p, w) = (r[i], r[(i + 1) % r.len()]);
            for k in 0..(p.distance(w) / 2.2) as usize {
                put.list.push(Spot { of: Thing::Hedge, at: (p + (w - p).normalize() * (1.1 + k as f64 * 2.2)).extend(z + 0.4), angle: (w - p).to_angle().to_degrees() });
            }
        }
    }
    // 人
    for (i, q) in deck::posts(&region::grow(&free, -900.0), angle, 3.6, |q| put.taken.iter().all(|r| r.0.distance(q) > r.1 + 1.0)).into_iter().enumerate() {
        if pick(i, 716) < 0.3 {
            put.list.push(Spot { of: Thing::Person, at: (q + dvec2(pick(i, 717), pick(i, 718)) - 0.5).extend(z + 0.06), angle: pick(i, 719) * 360.0 });
        }
    }
    use Material::{Concrete as RC, Glass as GL, Panel as PN, Timber as WD};
    let (name, finish, tint) = g.of.floor();
    for (t, m) in [
        (plain(&format!("屋上広場 {name}"), Role::Floor, if finish == 4 { WD } else { RC }, finish, tint, METAL), &pave),
        (plain("屋上広場 植栽の土", Role::Site, RC, 11, [92, 108, 66], METAL), &put.soil),
        (plain("屋上広場 植え込みの縁", Role::Site, RC, 14, [150, 150, 146], METAL), &put.curb),
        (plain("屋上広場 木のベンチ", Role::Object, WD, 4, [150, 104, 66], METAL), &put.wood),
        (plain("屋上広場 水", Role::Site, PN, 35, [30, 46, 42], METAL), &put.water),
        (plain("屋上広場 作物", Role::Site, PN, 11, [104, 134, 62], METAL), &put.crop),
        (plain("屋上広場 白い壁と作品", Role::Object, RC, 1, [228, 228, 224], METAL), &put.white),
        (plain("屋上広場 黄色のパラソル", Role::Object, PN, 1, [226, 186, 48], METAL), &put.parasol),
        (plain("屋上広場 太陽光パネル", Role::Object, GL, 1, [48, 50, 54], METAL), &put.panel),
    ] {
        let id = s.ty(t);
        s.lump(id, m, angle);
    }
    s.things(&put.list);
    Some(region::minus(&roof.open, &region::grow(&yard, 300.0)).into_iter().filter(|r| r.area() > 8e6).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gardens_belong_to_one_building() {
        assert_eq!(find("北館", 44.7).map(|g| g.of), Some(Kind::Deck { parasol: false }));
        // 名前の似た別の建物や、ほかの高さの屋根には作らない
        assert!(find("グラングリーン大阪 北館", 44.7).is_none() && find("北館", 171.2).is_none());
    }

    #[test]
    fn things_stay_inside_the_garden() {
        let yard = [Region { outline: crate::build::corners(DVec2::ZERO, dvec2(44_000.0, 32_000.0)).iter().map(|p| [p.x, p.y]).collect(), holes: vec![] }];
        for of in [Kind::Court, Kind::Deck { parasol: true }, Kind::Deck { parasol: false }, Kind::Calm, Kind::Farm, Kind::Patio] {
            let mut p = Put { a: DVec2::X, z: 50.0, ..Default::default() };
            p.fill(of, &region::grow(&yard, -of.belt() * 1000.0), 0.0);
            let all = [&p.curb, &p.soil, &p.wood, &p.water, &p.crop, &p.white, &p.parasol, &p.panel];
            let n: usize = all.iter().map(|m| m.pos.len()).sum();
            assert!(n > 200, "{of:?} が空");
            for q in all.iter().flat_map(|m| &m.pos) {
                assert!(q.x > 0.2 && q.x < 43.8 && q.y > 0.2 && q.y < 31.8 && q.z > 49.99 && q.z < 57.5, "{of:?} が広場の外に出ている：{q}");
            }
        }
    }
}
