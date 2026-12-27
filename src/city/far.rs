//! 細かく作る範囲の外の街。川を除いた地面、道路の輪郭、建物の外形だけを作る。長さは m。

use super::deck::{rings, within};
use super::gml::{self, Rings};
use super::land::{Dem, inside};
use super::landmark::Parts;
use super::shell::{self, Look, RIBBON, Style};
use super::site::{METAL, Skin, Yard, center, coat, fit, mm, plain};
use super::soup::{Soup, normal};
use super::street::pick;
use crate::doc::*;
use crate::geometry::BASE;
use crate::region::{self, Region};
use glam::{DVec2, DVec3, dvec2};

pub struct Far<'a> {
    pub dem: &'a Dem,
    pub water: &'a [Region],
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
    /// 高い建物だけに窓を付け、ほかは外形だけにする
    pub fn build(&self, s: &mut Yard, all: &[gml::Building], lots: &[Rings]) {
        self.build_on(s, all, lots, &self.ground());
    }

    /// 川と、細かく作る範囲を除いた地面
    fn ground(&self) -> Soup {
        let mut ground = Soup::default();
        const S: f64 = 30.0;
        let box_of = |lo: DVec2, hi: DVec2| Region { outline: mm(&[lo, dvec2(hi.x, lo.y), hi, dvec2(lo.x, hi.y)]), holes: vec![] };
        let mut cut = self.water.to_vec();
        cut.extend(self.areas.iter().map(|a| box_of(a.0, a.1)));
        let n = (self.reach / S).ceil() as i32;
        let mid = (self.at / S).round().as_ivec2();
        for x in mid.x - n..mid.x + n {
            for y in mid.y - n..mid.y + n {
                let o = dvec2(x as f64, y as f64) * S;
                if (o + S / 2.0).distance(self.at) > self.reach + 30.0 {
                    continue;
                }
                for r in region::minus(&[box_of(o, o + S)], &cut) {
                    ground.face(&rings(&r).iter().map(|r| r.iter().map(|p| p.extend(self.dem.z(*p) - 0.25)).collect()).collect::<Vec<_>>(), BASE);
                }
            }
        }
        ground
    }

    /// 地面の形を渡して、街を作る
    pub fn build_on(&self, s: &mut Yard, all: &[gml::Building], lots: &[Rings], ground: &Soup) {
        let inner = |p: DVec2| self.areas.iter().any(|a| p.cmpgt(a.0).all() && p.cmplt(a.1).all());
        use Material::Concrete as RC;
        let z = |p: DVec2| self.dem.z(p);
        const TINTS: [[u8; 3]; 5] = [[186, 182, 174], [168, 156, 140], [204, 202, 196], [150, 154, 158], [140, 130, 120]];
        let mut sets: Vec<(Soup, Soup)> = TINTS.iter().map(|_| Default::default()).collect();
        for (i, b) in all.iter().enumerate() {
            let c = center(&b.footprint());
            if inner(c) || c.distance(self.at) > self.reach {
                continue;
            }
            let (low, high) = b.faces.iter().flat_map(|f| &f.rings[0]).fold((f64::MAX, f64::MIN), |(l, h), q| (l.min(q.z), h.max(q.z)));
            if let Some((_, name, k)) = self.skyline.iter().find(|t| inside(dvec2(t.0.0, t.0.1), &b.footprint())) {
                let look = Look { style: fit(k.style, b.storeys, high - low), parts: Parts::of(name, low), cut: None };
                let shell = shell::dressed(&b.faces, &look, low, None);
                for (k, m) in std::iter::once((k, &shell.wall)).chain(shell.coats.iter().map(|c| (&c.0, &c.1))) {
                    let id = s.ty(coat(k));
                    s.lump(id, m, 0.0);
                }
                let id = s.ty(plain("遠景 屋上", Role::Roof, RC, 14, [148, 148, 144], METAL));
                s.lump(id, &shell.top, 0.0);
                continue;
            }
            let own = &mut sets[(pick(i, 81) * TINTS.len() as f64) as usize];
            if high - low > self.tall {
                let shell = shell::from_faces(&b.faces, &fit(Style { floor: 4.0, band: 2.9, ..RIBBON }, b.storeys, high - low), low, None);
                own.0.append(shell.wall);
                own.1.append(shell.top);
            } else {
                for f in &b.faces {
                    let n = normal(&f.rings[0]).normalize_or_zero();
                    if n.z > -0.9 && f.side != gml::Side::Ground {
                        if n.z > 0.05 { &mut own.1 } else { &mut own.0 }.face(&f.rings, BASE);
                    }
                }
            }
        }
        let top = s.ty(plain("遠景 屋上", Role::Roof, RC, 14, [148, 148, 144], METAL));
        for (c, (wall, roof)) in TINTS.iter().zip(&sets) {
            let id = s.ty(plain(&format!("遠景 外壁 {:02x}{:02x}{:02x}", c[0], c[1], c[2]), Role::Wall, RC, 14, *c, METAL));
            for t in wall.tiles(220.0) {
                s.lump(id, &t, 0.0);
            }
            for t in roof.tiles(220.0) {
                s.lump(top, &t, 0.0);
            }
        }
        let mut road = Soup::default();
        for r in lots {
            let c = center(&r[0].iter().map(|p| p.truncate()).collect::<Vec<_>>());
            if !inner(c) && c.distance(self.at) < self.reach {
                // 川の上の道路は、橋として少し持ち上げる
                let up = if within(c, self.water) { 1.2 } else { -0.05 };
                let mut ring: Vec<Vec<DVec3>> = r.iter().map(|r| r.iter().map(|p| p.truncate().extend(z(p.truncate()) + up)).collect()).collect();
                // 上を向く順にそろえる
                if normal(&ring[0]).z < 0.0 {
                    ring.iter_mut().for_each(|r| r.reverse());
                }
                road.face(&ring, BASE);
            }
        }
        for (t, m) in [(plain("遠景 地面", Role::Site, RC, 14, [146, 143, 136], METAL), ground), (plain("遠景 道路", Role::Site, RC, 33, [84, 85, 88], METAL), &road)] {
            let id = s.ty(t);
            for t in m.tiles(440.0) {
                s.lump(id, &t, 0.0);
            }
        }
    }
}
