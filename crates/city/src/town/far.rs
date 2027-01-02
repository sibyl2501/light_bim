//! 細かく作る範囲の外の街。川を除いた地面、道路と車線、建物の外形を作る。長さは m。
//! 道路は、幅の広い道だけに歩道とガードレールを付け、細い道は敷地の全体を車道にする。

use crate::aerial::{self, Roofs};
use crate::bridge::Bridge;
use crate::common;
use crate::deck::{rings, within};
use crate::gear::{self, Job};
use crate::gml::{self, Rings, Use};
use crate::land::{Dem, Land, inside};
use crate::landmark::Parts;
use crate::night::Night;
use crate::osm::Way;
use crate::roads::{Net, fan, widen};
use crate::shell::{self, Look, RIBBON, Style};
use crate::small::Kind;
use crate::site::{METAL, Skin, Yard, center, coat, fit, mm, plain};
use crate::soup::{Soup, normal};
use crate::street::pick;
use light_bim::doc::*;
use light_bim::geometry::BASE;
use light_bim::region::{self, Region, Ring};
use glam::{DVec2, dvec2};
use rayon::prelude::*;
use std::collections::BTreeMap;

/// 遠景の外壁の色（sRGB）。建物の番号から作る乱数で、1つを選ぶ。
const TINTS: [[u8; 3]; 5] = [[186, 182, 174], [168, 156, 140], [204, 202, 196], [150, 154, 158], [140, 130, 120]];

pub struct Far<'a> {
    pub dem: &'a Dem,
    /// 建物ごとの屋上の色
    pub roofs: &'a Roofs,
    pub water: &'a [Region],
    /// ほかで作った、川に架かる橋。道路だけを、橋の路面の高さで通す。
    pub bridges: &'a [Bridge],
    /// 細かく作った範囲（最小の角と最大の角）。ここには何も置かない。
    pub areas: &'a [(DVec2, DVec2)],
    /// 遠景の中心と半径
    pub at: DVec2,
    pub reach: f64,
    /// 窓を付ける建物の高さ。これより低い建物は、外形だけにする。
    pub tall: f64,
    /// 外観を決めてある建物：建物の中の1点、部分ごとの外観を探すときの名前、外観
    pub skyline: &'a [((f64, f64), &'static str, Skin)],
}

impl Far<'_> {
    /// 細かく作った範囲の中か
    fn inner(&self, p: DVec2) -> bool {
        self.areas.iter().any(|a| p.cmpgt(a.0).all() && p.cmplt(a.1).all())
    }

    /// 道路の網と、その面。lots は道路の敷地、ways は地図の線。
    fn roads(&self, all: &[gml::Building], lots: &[Rings], ways: &[Way]) -> (Net, Land) {
        let mut ways: Vec<Way> = ways.iter().filter(|w| !w.tag("highway").is_empty()).cloned().collect();
        // 川を渡る橋は、地上の道と同じ高さに架ける
        for w in ways.iter_mut().filter(|w| !w.tag("bridge").is_empty() && !w.tag("highway").starts_with("motorway")) {
            if w.line.windows(2).any(|s| within(s[0].midpoint(s[1]), self.water)) {
                w.tags.insert("layer".into(), "0".into());
            }
        }
        // 橋の上は、輪郭の全体を道路にする
        let lots: Vec<Rings> = lots.iter().cloned().chain(self.bridges.iter().map(|b| vec![b.ring.iter().map(|p| p.extend(0.0)).collect()])).collect();
        let net = Net::new(&ways, &lots);
        let mut solid: Vec<Ring> = self.areas.iter().map(|a| region_of(a.0, a.1).outline).collect();
        solid.extend(all.iter().map(|b| b.footprint()).filter(|r| !self.inner(center(r)) && center(r).distance(self.at) < self.reach + 60.0).map(|r| mm(&r)));
        // 橋の横の水面の上には、道路を作らない
        solid.extend(region::meet(&self.beside(20.0), self.water).into_iter().flat_map(|r| fan(&r)));
        const TILE: f64 = 384.0;
        let n = (self.reach / TILE).ceil() as i32;
        let tiles: Vec<DVec2> = (-n..n).flat_map(|x| (-n..n).map(move |y| dvec2(x as f64, y as f64) * TILE)).map(|o| ((self.at + o) / 48.0).round() * 48.0).collect();
        let mut paved: Vec<gml::Paved> = tiles.par_iter().flat_map_iter(|o| net.paved(&lots, &solid, *o, *o + TILE, true)).collect();
        let middle = |p: &gml::Paved| center(&p.rings[0].iter().map(|q| q.truncate()).collect::<Vec<_>>());
        paved.retain(|p| middle(p).distance(self.at) < self.reach);
        for p in paved.iter_mut().filter(|p| self.bridges.iter().any(|b| b.form.foot && inside(middle(p), &b.ring))) {
            p.of = Use::Walk;
        }
        let spans = self.bridges.iter().map(|b| b.span.clone()).collect();
        let land = Land::bridged(self.dem.clone(), paved, spans, self.at - self.reach - TILE, self.at + self.reach + TILE);
        (net, land)
    }

    /// 川、細かく作る範囲、道路を除いた地面
    fn ground(&self, land: &Land) -> Soup {
        const S: f64 = 30.0;
        let mut fixed = self.water.to_vec();
        fixed.extend(self.areas.iter().map(|a| region_of(a.0, a.1)));
        let n = (self.reach / S).ceil() as i32;
        let mid = (self.at / S).round().as_ivec2();
        let cells: Vec<DVec2> = (mid.x - n..mid.x + n).flat_map(|x| (mid.y - n..mid.y + n).map(move |y| dvec2(x as f64, y as f64) * S)).filter(|o| (*o + S / 2.0).distance(self.at) <= self.reach + 30.0).collect();
        let parts: Vec<Soup> = cells.par_iter().map(|o| {
            let mut out = Soup::default();
            let mut cut = fixed.clone();
            // 橋の下には、岸や島の地面が続く
            let under = |r: &&Vec<Vec<DVec2>>| !self.bridges.iter().any(|b| inside(center(&r[0]), &b.ring));
            cut.extend(land.roads.near(*o, *o + S).iter().filter(under).map(|r| Region { outline: mm(&r[0]), holes: r[1..].iter().map(|h| mm(h)).collect() }));
            for r in region::minus(&[region_of(*o, *o + S)], &cut) {
                out.face(&rings(&r).iter().map(|r| r.iter().map(|p| p.extend(self.dem.z(*p) - 0.05)).collect()).collect::<Vec<_>>(), BASE);
            }
            out
        }).collect();
        let mut out = Soup::default();
        parts.into_iter().for_each(|p| out.append(p));
        out
    }

    /// ほかで作った橋と、その周り。道路の敷地のデータの方が橋より広いことがあるので、少し広げる。
    fn beside(&self, less: f64) -> Vec<Region> {
        let of = |r: &Vec<DVec2>| vec![Region { outline: mm(r), holes: vec![] }];
        self.bridges.iter().flat_map(|b| {
            let wide = region::grow(&of(&b.ring), 4000.0);
            if less > 0.0 { region::minus(&wide, &region::grow(&of(&b.ring), less)) } else { wide }
        }).collect()
    }

    /// 川を渡る橋のうち、ほかで作っていないものの、桁の側面と高欄
    fn bridges(&self, net: &Net, lots: &[Rings]) -> Soup {
        let mut out = Soup::default();
        let mut list: Vec<Ring> = lots.iter().map(|r| mm(&r[0].iter().map(|p| p.truncate()).collect::<Vec<_>>())).collect();
        list.extend(net.roads.iter().filter(|r| r.layer == 0).flat_map(|r| widen(&r.line, r.half)));
        let areas: Vec<Region> = self.areas.iter().map(|a| region_of(a.0, a.1)).chain(self.beside(0.0)).collect();
        for r in region::minus(&region::meet(&region::union(&list), self.water), &areas).iter().filter(|r| r.area() > 40e6).flat_map(rings) {
            for i in 0..r.len() {
                let (a, b) = (r[i], r[(i + 1) % r.len()]);
                let n = (b - a).normalize_or_zero().perp();
                let mid = a.midpoint(b);
                // 岸や、細かく作った範囲と接する辺は除く
                if mid.distance(self.at) > self.reach || !within(mid - n * 0.5, self.water) || self.inner(mid - n * 0.5) {
                    continue;
                }
                let z = |p: DVec2, up: f64| p.extend(self.dem.z(p) + up);
                let (c, d) = (a + n * 0.3, b + n * 0.3);
                for f in [[z(a, -1.5), z(b, -1.5), z(b, 1.1), z(a, 1.1)], [z(a, 1.1), z(b, 1.1), z(d, 1.1), z(c, 1.1)], [z(d, 0.0), z(c, 0.0), z(c, 1.1), z(d, 1.1)]] {
                    out.face(&[f.to_vec()], BASE);
                }
            }
        }
        out
    }

    /// 街を作る。高い建物だけに窓を付け、ほかは外形だけにする。
    pub fn build(&self, s: &mut Yard, all: &[gml::Building], lots: &[Rings], ways: &[Way]) {
        let inner = |p: DVec2| self.inner(p);
        use Material::Concrete as RC;
        // 外壁は色ごとに、屋上は空中写真から読んだ色ごとにまとめる
        let mut sets: Vec<Soup> = TINTS.iter().map(|_| Soup::default()).collect();
        let mut roofs: BTreeMap<Option<[u8; 3]>, Soup> = BTreeMap::new();
        let top = |t: Option<[u8; 3]>| t.map_or_else(|| plain("遠景 屋上", Role::Roof, RC, 14, [148, 148, 144], METAL), aerial::finish);
        // 屋上の物。遠くから見えるように、箱だけにする。
        let gears = self.gears(all);
        let (mut light, mut dark) = (Soup::default(), Soup::default());
        gears.iter().for_each(|l| gear::rough(l, &mut light, &mut dark));
        for (i, b) in all.iter().enumerate() {
            let c = center(&b.footprint());
            if inner(c) || c.distance(self.at) > self.reach {
                continue;
            }
            let (low, high) = b.faces.iter().flat_map(|f| &f.rings[0]).fold((f64::MAX, f64::MIN), |(l, h), q| (l.min(q.z), h.max(q.z)));
            if let Some((_, name, k)) = self.skyline.iter().find(|t| inside(dvec2(t.0.0, t.0.1), &b.footprint())) {
                let look = Look { style: fit(k.style, b.storeys, high - low), parts: Parts::of(name, low), cut: None, plain: false, clear: true };
                let shell = shell::dressed(&b.faces, &look, low, None);
                for (k, m) in std::iter::once((k, &shell.wall)).chain(shell.coats.iter().map(|c| (&c.0, &c.1))) {
                    let id = s.ty(coat(k));
                    s.lump(id, m, 0.0);
                }
                let id = s.ty(top(self.roofs.of(b)));
                s.lump(id, &shell.top, 0.0);
                continue;
            }
            let wall = &mut sets[(pick(i, 81) * TINTS.len() as f64) as usize];
            let roof = roofs.entry(self.roofs.of(b)).or_default();
            if high - low > self.tall {
                let shell = shell::from_faces(&b.faces, &fit(Style { floor: 4.0, band: 2.9, ..RIBBON }, b.storeys, high - low), low, None);
                wall.append(shell.wall);
                roof.append(shell.top);
            } else {
                for f in &b.faces {
                    let n = normal(&f.rings[0]).normalize_or_zero();
                    if n.z > -0.9 && f.side != gml::Side::Ground {
                        if n.z > 0.05 { &mut *roof } else { &mut *wall }.face(&f.rings, BASE);
                    }
                }
            }
        }
        for (c, wall) in TINTS.iter().zip(&sets) {
            let id = s.ty(plain(&format!("遠景 外壁 {:02x}{:02x}{:02x}", c[0], c[1], c[2]), Role::Wall, RC, 14, *c, METAL));
            for t in wall.tiles(220.0) {
                s.lump(id, &t, 0.0);
            }
        }
        for (c, roof) in &roofs {
            let id = s.ty(top(*c));
            for t in roof.tiles(220.0) {
                s.lump(id, &t, 0.0);
            }
        }
        // 外壁と道路と同じ色を使って、色の種類を増やさない
        for (t, m) in [(plain("遠景 屋上の設備", Role::Object, RC, 14, TINTS[2], METAL), &light), (plain("遠景 太陽光パネル", Role::Object, RC, 33, [72, 73, 76], METAL), &dark)] {
            let id = s.ty(t);
            for t in m.tiles(220.0) {
                s.lump(id, &t, 0.0);
            }
        }
        println!("遠景の屋上  物を置いた建物 {}", gears.iter().filter(|l| !l.is_empty()).count());
        self.streets(s, all, lots, ways);
    }

    /// 建物ごとの、屋上の物。細かく作った範囲の中と、reach より遠い建物には置かない。
    fn gears(&self, all: &[gml::Building]) -> Vec<Vec<gear::Place>> {
        let inner = |p: DVec2| self.inner(p);
        all.par_iter().enumerate().map(|(i, b)| {
            let foot = b.footprint();
            if inner(center(&foot)) || center(&foot).distance(self.at) > self.reach {
                return vec![];
            }
            let (low, high) = b.faces.iter().flat_map(|f| &f.rings[0]).fold((f64::MAX, f64::MIN), |(l, h), q| (l.min(q.z), h.max(q.z)));
            let storeys = if b.storeys > 0 { b.storeys } else { ((high - low) / 3.9).round().max(1.0) as u32 };
            let kind = Kind::by((&b.name, b.usage, b.storeys), light_bim::roof::area(&foot).abs(), i, false);
            let job = Job { kind, storeys: storeys as usize, tall: high - low, seed: i, angle: shell::axis(&foot) };
            gear::arrange(&gear::faces(&b.faces), &job, 10.0, &|_| true)
        }).collect()
    }

    /// 地面、道路、橋、白線と、車、ガードレール。車の灯りは、夜に点の列として見える。
    fn streets(&self, s: &mut Yard, all: &[gml::Building], lots: &[Rings], ways: &[Way]) {
        use Material::Concrete as RC;
        let (net, land) = self.roads(all, lots, ways);
        let of = |of: &[Use]| {
            let mut m = Soup::default();
            land.paving().into_iter().filter(|p| of.contains(&p.0)).for_each(|p| m.append(p.1));
            m
        };
        for (t, m) in [
            // 屋上の灰色と混ざらないように、少し暗くする
            (plain("遠景 地面", Role::Site, RC, 14, [130, 128, 122], METAL), self.ground(&land)),
            (plain("遠景 道路", Role::Site, RC, 33, [72, 73, 76], METAL), of(&[Use::Carriage, Use::Crossing])),
            // 歩道には保護コンクリート、橋には外壁と同じ色を使って、色の種類を増やさない
            (plain("遠景 歩道", Role::Site, RC, 14, [150, 150, 146], METAL), of(&[Use::Walk, Use::Island])),
            (plain("遠景 橋", Role::Beam, RC, 14, TINTS[0], METAL), self.bridges(&net, lots)),
            (plain("道路 白線", Role::Site, Material::Panel, 1, [222, 222, 218], METAL), net.lines(&land)),
        ] {
            let id = s.ty(t);
            for t in m.tiles(220.0) {
                s.lump(id, &t, 0.0);
            }
        }
        let cars = net.cars(&land, true);
        let mut night = Night::default();
        night.cars(&cars);
        common::lights(s, &night);
        s.things(&cars);
        s.things(&net.rails(&land, |p| self.inner(p)));
    }
}

fn region_of(lo: DVec2, hi: DVec2) -> Region {
    Region { outline: mm(&[lo, dvec2(hi.x, lo.y), hi, dvec2(lo.x, hi.y)]), holes: vec![] }
}
