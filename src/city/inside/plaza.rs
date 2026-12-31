//! 写真に合わせて作る、ガラス屋根の吹き抜け（グランフロント大阪 北館のナレッジプラザ）。
//!
//! 屋根の範囲と高さは3D都市モデルにある。仕上げ、折れ曲がるエスカレーター、角の張り出しは、利用者の写真を見て決めた。
//! 寸法と、エスカレーターが結ぶ階は推定。

use crate::city::frame::{Body, Bones, within};
use crate::city::site::{Yard, part, plain, snap};
use crate::city::soup::{Soup, normal};
use crate::city::street::{Spot, Thing, pick};
use crate::doc::*;
use crate::geometry::{BASE, GLASS};
use crate::parts::Part;
use glam::{DVec2, DVec3, dvec2, dvec3};

/// エスカレーターの中心から、吹き抜けの縁まで
const OFF: f64 = 3.2;
/// エスカレーター2台を収める幅の半分
const HALF: f64 = 2.0;
/// 角の踊り場の1辺
const LAND: f64 = OFF + HALF;
/// 角の張り出しの1辺
const BALCONY: f64 = 6.4;
/// 折れ曲がるエスカレーターの、いちばん下の階（1階は 0）
const FIRST: usize = 1;

/// 8つの頂点の箱。前の4点と後ろの4点を、同じ順に並べる。
fn hex(out: &mut Soup, p: [DVec3; 8], mat: u8) {
    let mid = p.iter().sum::<DVec3>() / 8.0;
    for f in [[0, 1, 2, 3], [4, 5, 6, 7], [0, 1, 5, 4], [1, 2, 6, 5], [2, 3, 7, 6], [3, 0, 4, 7]] {
        let mut r: Vec<DVec3> = f.iter().map(|i| p[*i]).collect();
        if normal(&r).dot(r.iter().sum::<DVec3>() / 4.0 - mid) < 0.0 {
            r.reverse();
        }
        out.face(&[r], mat);
    }
}

/// 建物の向きに合わせた座標。u は桁方向、v はそれに直角の方向、原点は吹き抜けの中心（m）。
struct Plaza<'a> {
    b: &'a Body,
    f: &'a Bones,
    c: DVec2,
    half: DVec2,
}

/// 吹き抜けの縁：向きの番号（0 南、1 東、2 北、3 西）
const SIDES: [usize; 4] = [0, 1, 2, 3];

impl Plaza<'_> {
    fn at(&self, u: f64, v: f64, z: f64) -> DVec3 {
        (self.c + self.f.a * u + self.f.a.perp() * v).extend(z)
    }
    /// 階の床の仕上がりの高さ
    fn z(&self, k: usize) -> f64 {
        self.b.floors[k] / 1000.0 + 0.012
    }
    fn block(&self, out: &mut Soup, u: (f64, f64), v: (f64, f64), z: (f64, f64), mat: u8) {
        let q = |z: f64| [self.at(u.0, v.0, z), self.at(u.1, v.0, z), self.at(u.1, v.1, z), self.at(u.0, v.1, z)];
        let (a, b) = (q(z.0), q(z.1));
        hex(out, [a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3]], mat);
    }
    fn bar(&self, out: &mut Soup, a: DVec2, b: DVec2, z: f64, w: f64, h: f64) {
        let (lo, hi) = (a.min(b), a.max(b));
        let e = if (b - a).x.abs() > (b - a).y.abs() { dvec2(0.0, w / 2.0) } else { dvec2(w / 2.0, 0.0) };
        self.block(out, (lo.x - e.x, hi.x + e.x), (lo.y - e.y, hi.y + e.y), (z - h / 2.0, z + h / 2.0), BASE);
    }
    /// 縁 side の上の点。t は中央からの距離、inner は吹き抜けの内側への距離。
    fn edge(&self, side: usize, t: f64, inner: f64) -> DVec2 {
        match side {
            0 => dvec2(t, -self.half.y + inner),
            1 => dvec2(self.half.x - inner, t),
            2 => dvec2(t, self.half.y - inner),
            _ => dvec2(-self.half.x + inner, t),
        }
    }
    fn reach(&self, side: usize) -> f64 {
        if side % 2 == 0 { self.half.x } else { self.half.y }
    }
    /// 縁のうち、階 k の床が外側に続いている範囲
    fn runs(&self, side: usize, k: usize) -> Vec<(f64, f64)> {
        let (l, n) = (self.reach(side), 24);
        let t = |i: usize| -l + 2.0 * l * i as f64 / n as f64;
        let mut out: Vec<(f64, f64)> = vec![];
        for i in 0..n {
            let q = self.edge(side, (t(i) + t(i + 1)) / 2.0, -0.3);
            if within(self.at(q.x, q.y, 0.0).truncate() * 1000.0, &self.f.inner[k]) {
                match out.last_mut() {
                    Some(r) if (r.1 - t(i)).abs() < 1e-6 => r.1 = t(i + 1),
                    _ => out.push((t(i), t(i + 1))),
                }
            }
        }
        out
    }
    fn rise(&self, k: usize) -> f64 {
        self.z(k + 1) - self.z(k)
    }
    /// 階 k から上るエスカレーターの長さ。傾きは約30度。
    fn long(&self, k: usize) -> f64 {
        self.rise(k) * 1.8 + 2.8
    }
    /// 手すりをあける所：縁、階、範囲
    fn gates(&self) -> Vec<(usize, usize, (f64, f64))> {
        let (x, y) = (self.half.x, self.half.y);
        let (low, high) = (-x + LAND + self.long(FIRST), -x + LAND + self.long(FIRST + 2));
        vec![
            (2, FIRST, (low, low + 2.5)),
            (2, FIRST + 1, (-x, -x + LAND)), (3, FIRST + 1, (y - LAND, y)),
            (3, FIRST + 2, (-y, -y + LAND)), (0, FIRST + 2, (-x, -x + LAND)),
            (0, FIRST + 3, (high, high + 2.5)),
            (0, FIRST + 3, (-x, -x + BALCONY)), (3, FIRST + 3, (-y, -y + BALCONY)),
        ]
    }
}

/// 立体を仕上げごとに集めたもの
#[derive(Default)]
struct Look {
    steel: Soup,
    glass: Soup,
    silver: Soup,
    wood: Soup,
    dark: Soup,
    pale: Soup,
    column: Soup,
    deck: Soup,
}

/// 床から区間 gates を除いた残り
fn left(run: (f64, f64), gates: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut out = vec![run];
    for g in gates {
        out = out.into_iter().flat_map(|r| [(r.0, r.1.min(g.0)), (r.0.max(g.1), r.1)]).filter(|r| r.1 - r.0 > 0.3).collect();
    }
    out
}

/// ガラス屋根の吹き抜けがあれば、その中を作る。広場にいる人の位置を返す。
pub fn build(s: &mut Yard, b: &Body, f: &Bones) -> Vec<Spot> {
    let Some(v) = b.voids.iter().find(|v| v.sky) else { return vec![] };
    let p = Plaza { b, f, c: v.at / 1000.0, half: v.size / 2000.0 };
    let top = b.prisms.iter().filter(|q| crate::region::inside(v.at, &q.ring)).map(|q| q.z.1).fold(f64::MIN, f64::max) / 1000.0;
    let mut o = Look::default();
    p.roof(s, &mut o, top);
    p.edges(s, &mut o, v.floors.1, top);
    p.columns(&mut o, top);
    p.climb(s, &mut o);
    p.ground(s, &mut o);
    let angle = b.angle;
    for (soup, name, material, finish, tint, joint) in [
        (&o.steel, "ナレッジプラザ 屋根の鉄骨", Material::Steel, 1, [224, 228, 230], [0.0; 2]),
        (&o.glass, "ナレッジプラザ ガラス", Material::Panel, 1, [226, 238, 236], [0.0; 2]),
        (&o.silver, "ナレッジプラザ エスカレーターの側板", Material::Steel, 6, [190, 194, 196], [0.0; 2]),
        (&o.wood, "ナレッジプラザ エスカレーターの裏面", Material::Panel, 4, [96, 52, 36], [0.0; 2]),
        (&o.dark, "ナレッジプラザ 床の縁の石張り 濃灰", Material::Panel, 31, [70, 70, 72], [1200.0, 400.0]),
        (&o.pale, "ナレッジプラザ 床の縁 明るい石", Material::Panel, 31, [204, 202, 196], [1200.0, 600.0]),
        (&o.column, "ナレッジプラザ 柱の金属板", Material::Steel, 39, [84, 80, 76], [0.0; 2]),
        (&o.deck, "ナレッジプラザ 渡り廊下の床", Material::Panel, 31, [120, 118, 114], [600.0; 2]),
    ] {
        let id = s.ty(plain(name, Role::Object, material, finish, tint, joint));
        s.lump(id, soup, angle);
    }
    (0..16).map(|i| {
        let q = DVec2::from_angle(pick(i, 231) * std::f64::consts::TAU) * (2.0 + 7.5 * pick(i, 232).sqrt());
        Spot { of: Thing::Person, at: p.at(q.x, q.y, p.z(0) + 0.02), angle: (pick(i, 233) * 360.0).round() }
    }).collect()
}

impl Plaza<'_> {
    /// ガラスの屋根、それを支える鉄骨、下に吊ったスポットライト
    fn roof(&self, s: &mut Yard, o: &mut Look, top: f64) {
        let (x, y) = (self.half.x, self.half.y);
        self.block(&mut o.glass, (-x, x), (-y, y), (top + 0.02, top + 0.06), GLASS);
        // -l から l までを、step に近い間隔で等分した位置。両端は、端の部材が外へ出ないように 0.1m 内側へ寄せる。
        let lines = |l: f64, step: f64| {
            let n = (2.0 * l / step).round() as usize;
            (0..=n).map(move |i| (-l + 2.0 * l * i as f64 / n as f64).clamp(-l + 0.1, l - 0.1))
        };
        let mut across = |v: f64, z: f64, w: f64, h: f64| self.bar(&mut o.steel, dvec2(-x, v), dvec2(x, v), z, w, h);
        lines(y, 5.5).for_each(|v| across(v, top - 0.72, 0.3, 0.7));
        lines(y, 1.1).for_each(|v| across(v, top - 0.32, 0.09, 0.09));
        let mut along = |u: f64, z: f64, w: f64, h: f64| self.bar(&mut o.steel, dvec2(u, -y), dvec2(u, y), z, w, h);
        lines(x, 1.6).for_each(|u| along(u, top - 0.14, 0.12, 0.2));
        lines(x, 0.8).for_each(|u| along(u, top - 0.46, 0.07, 0.07));
        let spot = s.ty(Type { role: Role::Object, ..part("照明 ガラス屋根のスポットライト", Part::Spots, Part::Spots.info().size, None) });
        let turn = snap(self.f.a.to_angle().to_degrees() + 90.0, 0.01);
        for i in 0..6 {
            let u = -x + 2.0 * x * (i as f64 + 0.5) / 6.0;
            along(u, top - 1.3, 0.1, 0.1);
            for j in 0..8 {
                let v = -y + 2.0 * y * (j as f64 + 0.5) / 8.0;
                s.b.object(spot, (self.at(u, v, top - 1.35 - Part::Spots.info().size[2] / 1000.0) * 1000.0).round(), turn);
            }
        }
    }

    /// 床の縁の石張りと、ガラスの手すり
    fn edges(&self, s: &mut Yard, o: &mut Look, last: usize, top: f64) {
        let rail = s.ty(Type { role: Role::Railing, material: Material::Steel, section: Section::Rect { b: 50.0, h: 1200.0 }, finish: 6, name: "内装 ガラスの手すり 高さ1200".into(), ..Default::default() });
        let mut fence = |a: DVec2, b: DVec2, z: f64| {
            let p = |q: DVec2| (self.at(q.x, q.y, z) * 1000.0).round();
            let (a, b) = (s.b.point(p(a)), s.b.point(p(b)));
            s.b.add(rail, crate::doc::Body::Railing { a, b, bulge: 0.0, style: 1 });
        };
        let gates = self.gates();
        for k in 1..=last {
            for side in SIDES {
                for (t0, t1) in self.runs(side, k) {
                    let z = self.z(k);
                    let panel = |out: &mut Soup, deep: f64, z: (f64, f64)| {
                        let (p, q) = (self.edge(side, t0, 0.0), self.edge(side, t1, deep));
                        let (lo, hi) = (p.min(q), p.max(q));
                        self.block(out, (lo.x, hi.x), (lo.y, hi.y), z, BASE);
                    };
                    // 東側と最上階の床の縁は明るい石、ほかは濃い灰色の石
                    panel(if side == 1 || k == last { &mut o.pale } else { &mut o.dark }, 0.14, (z - 1.5, z - 0.24));
                    panel(&mut o.pale, 0.2, (z - 0.24, z - 0.004));
                    let open: Vec<_> = gates.iter().filter(|g| (g.0, g.1) == (side, k)).map(|g| g.2).collect();
                    for (a, b) in left((t0, t1), &open) {
                        fence(self.edge(side, a, 0.08), self.edge(side, b, 0.08), z);
                    }
                }
            }
        }
        // 屋根を受ける縁
        for side in SIDES {
            let (p, q) = (self.edge(side, -self.reach(side), 0.0), self.edge(side, self.reach(side), 0.25));
            let (lo, hi) = (p.min(q), p.max(q));
            self.block(&mut o.pale, (lo.x, hi.x), (lo.y, hi.y), (top - 1.1, top + 0.02), BASE);
        }
        // 南西の角の張り出し
        let (x, y, k) = (self.half.x, self.half.y, FIRST + 3);
        let (z, u, v) = (self.z(k), (-x, -x + BALCONY), (-y, -y + BALCONY));
        self.block(&mut o.deck, u, v, (z - 0.24, z), BASE);
        self.block(&mut o.dark, u, v, (z - 0.9, z - 0.24), BASE);
        fence(dvec2(u.1 - 0.08, v.0), dvec2(u.1 - 0.08, v.1 - 0.08), z);
        fence(dvec2(u.0, v.1 - 0.08), dvec2(u.1 - 0.08, v.1 - 0.08), z);
    }

    /// 吹き抜けの縁に立つ柱を、黒っぽい金属板の円柱で包む
    fn columns(&self, o: &mut Look, top: f64) {
        for (q, n) in &self.f.posts {
            let d = *q / 1000.0 - self.c;
            let p = dvec2(d.dot(self.f.a), d.dot(self.f.a.perp()));
            if (p.abs() - self.half).max_element() > 0.9 {
                continue;
            }
            let high = self.b.floors.get(*n).map_or(top, |z| z / 1000.0).min(top) - 1.1;
            // 板の継ぎ目が見えるように、少し細い所をはさむ
            let mut z = self.z(0);
            while z < high - 0.05 {
                let next = (z + 1.7).min(high);
                for (r, a, b) in [(0.76, z, next - 0.03), (0.745, next - 0.03, next)] {
                    const N: usize = 24;
                    let ring: Vec<DVec2> = (0..N).map(|i| p + DVec2::from_angle(i as f64 / N as f64 * std::f64::consts::TAU) * r).collect();
                    for i in 0..N {
                        let (e, f) = (ring[i], ring[(i + 1) % N]);
                        o.column.face(&[vec![self.at(e.x, e.y, a), self.at(f.x, f.y, a), self.at(f.x, f.y, b), self.at(e.x, e.y, b)]], BASE);
                    }
                }
                z = next;
            }
        }
    }

    /// 床。free は、手すりを付ける辺：0 南、1 東、2 北、3 西の順に、付ける範囲。
    fn deck(&self, o: &mut Look, u: (f64, f64), v: (f64, f64), z: f64, free: &[(usize, (f64, f64))]) {
        self.block(&mut o.silver, u, v, (z - 1.15, z - 0.03), BASE);
        self.block(&mut o.deck, u, v, (z - 0.03, z), BASE);
        self.block(&mut o.wood, (u.0 + 0.12, u.1 - 0.12), (v.0 + 0.12, v.1 - 0.12), (z - 1.18, z - 1.15), BASE);
        for (side, t) in free {
            let (a, b) = match side {
                0 => ((t.0, t.1), (v.0, v.0 + 0.1)),
                1 => ((u.1 - 0.1, u.1), (t.0, t.1)),
                2 => ((t.0, t.1), (v.1 - 0.1, v.1)),
                _ => ((u.0, u.0 + 0.1), (t.0, t.1)),
            };
            self.block(&mut o.silver, a, b, (z - 0.03, z + 0.35), BASE);
            let thin = |r: (f64, f64)| if r.1 - r.0 < 0.11 { (r.0 + 0.04, r.1 - 0.04) } else { r };
            self.block(&mut o.glass, thin(a), thin(b), (z + 0.35, z + 1.3), GLASS);
        }
    }

    /// 1区間のエスカレーター。low から dir の向きへ、階 k から k+1 へ上る。
    fn flight(&self, s: &mut Yard, o: &mut Look, low: DVec2, dir: DVec2, k: usize) {
        let (long, rise, z) = (self.long(k), self.rise(k), self.z(k));
        let ty = s.ty(Type { role: Role::Object, ..part(&format!("エスカレーター 階高{:.0}", rise * 1000.0), Part::Escalator, [1650.0, long * 1000.0, rise * 1000.0 + 1000.0], None) });
        let mid = low + dir * long / 2.0;
        let d = self.f.a.rotate(dir);
        for e in [-1.0, 1.0] {
            let q = mid + dir.perp() * e * 0.92;
            s.b.object(ty, (self.at(q.x, q.y, z) * 1000.0).round(), snap(d.to_angle().to_degrees() - 90.0, 0.01));
        }
        // 乗り降りする両端の、水平な部分の長さ。line は、横から見た折れ線（下端からの距離, 高さ）。
        let flat = 1.4f64.min(long / 8.0);
        let line = [(0.0, 0.0), (flat, 0.0), (long - flat, rise), (long, rise)];
        for w in line.windows(2) {
            let solid = |out: &mut Soup, e: (f64, f64), h: (f64, f64), mat: u8| {
                let q = |(t, up): (f64, f64)| {
                    let g = |e: f64, h: f64| { let p = low + dir * t + dir.perp() * e; self.at(p.x, p.y, z + up + h) };
                    [g(e.0, h.0), g(e.1, h.0), g(e.1, h.1), g(e.0, h.1)]
                };
                let (a, b) = (q(w[0]), q(w[1]));
                hex(out, [a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3]], mat);
            };
            for e in [-1.0, 1.0] {
                let side = |a: f64, b: f64| if e > 0.0 { (a, b) } else { (-b, -a) };
                solid(&mut o.silver, side(HALF - 0.1, HALF), (-1.15, 0.35), BASE);
                solid(&mut o.glass, side(HALF - 0.06, HALF - 0.04), (0.35, 1.3), GLASS);
            }
            solid(&mut o.wood, (-HALF + 0.1, HALF - 0.1), (-1.18, -1.12), BASE);
        }
    }

    /// 北の壁、西の壁、南の壁に沿って、角の踊り場で折れながら3つの階を上るエスカレーター
    fn climb(&self, s: &mut Yard, o: &mut Look) {
        let (x, y) = (self.half.x, self.half.y);
        let (west, inner) = (-x + OFF, -x + LAND);
        let l = [self.long(FIRST), self.long(FIRST + 1), self.long(FIRST + 2)];
        // 北：東から西へ
        self.flight(s, o, dvec2(inner + l[0], y - OFF), -DVec2::X, FIRST);
        let u = (inner + l[0], inner + l[0] + 2.5);
        self.deck(o, u, (y - LAND, y), self.z(FIRST), &[(0, u), (1, (y - LAND, y))]);
        // 西：北から南へ。上りきった所に、平らな廊下がある。
        let walk = 4.0;
        let (high, low) = (-y + LAND + walk, -y + LAND + walk + l[1]);
        self.flight(s, o, dvec2(west, low), -DVec2::Y, FIRST + 1);
        let v = (low, y - LAND);
        self.deck(o, (west - HALF, west + HALF), v, self.z(FIRST + 1), &[(1, v), (3, v)]);
        self.deck(o, (-x, inner), (y - LAND, y), self.z(FIRST + 1), &[]);
        let v = (-y + LAND, high);
        self.deck(o, (west - HALF, west + HALF), v, self.z(FIRST + 2), &[(1, v), (3, v)]);
        self.deck(o, (-x, inner), (-y, -y + LAND), self.z(FIRST + 2), &[]);
        // 南：西から東へ
        self.flight(s, o, dvec2(inner, -y + OFF), DVec2::X, FIRST + 2);
        let u = (inner + l[2], inner + l[2] + 2.5);
        self.deck(o, u, (-y, -y + LAND), self.z(FIRST + 3), &[(2, u), (1, (-y, -y + LAND))]);
    }

    /// 1階の床の円い模様と、赤いベンチ
    fn ground(&self, s: &mut Yard, _: &mut Look) {
        let z = self.z(0) + 0.012;
        let ring = |r: f64| -> Vec<DVec3> { (0..64).map(|i| { let q = DVec2::from_angle(i as f64 / 64.0 * std::f64::consts::TAU) * r; self.at(q.x, q.y, z) }).collect() };
        let (x, y) = (self.half.x, self.half.y);
        let all = vec![self.at(-x, -y, z), self.at(x, -y, z), self.at(x, y, z), self.at(-x, y, z)];
        let (mut beige, mut grey, mut red) = (Soup::default(), Soup::default(), Soup::default());
        grey.face(&[all, ring(10.8)], BASE);
        beige.face(&[ring(10.8), ring(7.0)], BASE);
        grey.face(&[ring(7.0), ring(6.3)], BASE);
        beige.face(&[ring(6.3)], BASE);
        for (i, (u, v)) in [(1.5, -9.0), (-3.0, -4.6), (5.6, -4.0), (-1.2, 1.4), (5.0, 3.4), (-5.4, 5.2), (1.6, 8.2)].into_iter().enumerate() {
            let turn = self.f.a.rotate(DVec2::from_angle((pick(i, 234) * 6.0).round() * 0.26));
            for e in [dvec3(0.78, 0.26, 0.42), dvec3(0.26, 0.78, 0.43)] {
                red.block(self.at(u, v, z), turn, dvec3(-e.x, -e.y, 0.0), e, BASE);
            }
        }
        let angle = self.b.angle;
        for (soup, name, finish, tint, joint) in [
            (&beige, "ナレッジプラザ 床 ベージュの人造石", 30, [222, 208, 182], [0.0; 2]),
            (&grey, "ナレッジプラザ 床 灰色の人造石", 30, [112, 106, 100], [0.0; 2]),
            (&red, "ナレッジプラザ 赤いベンチ", 1, [172, 24, 28], [0.0; 2]),
        ] {
            let id = s.ty(plain(name, Role::Object, Material::Panel, finish, tint, joint));
            s.lump(id, soup, angle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gates_split_the_rail() {
        assert_eq!(left((-10.0, 10.0), &[(-10.0, -5.0), (2.0, 4.0)]), [(-5.0, 2.0), (4.0, 10.0)]);
        assert_eq!(left((0.0, 1.0), &[(-1.0, 2.0)]), []);
    }

    #[test]
    fn boxes_face_outward() {
        let mut s = Soup::default();
        let q = |z: f64| [dvec3(0.0, 0.0, z), dvec3(2.0, 0.0, z), dvec3(2.0, 3.0, z), dvec3(0.0, 3.0, z)];
        for flip in [false, true] {
            let (mut a, mut b) = (q(0.0), q(1.0));
            if flip {
                std::mem::swap(&mut a, &mut b);
            }
            hex(&mut s, [a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3]], BASE);
        }
        let volume: f64 = s.idx.chunks_exact(3).map(|t| { let [a, b, c] = [0, 1, 2].map(|i| s.pos[t[i] as usize]); a.dot(b.cross(c)) / 6.0 }).sum();
        assert!((volume - 12.0).abs() < 1e-9, "{volume}");
    }
}
