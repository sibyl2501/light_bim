//! 道路をまたぐ横断歩道橋。長さは m。橋と階段の位置は地図のデータから取り、桁の高さ、手すり、色は写真を見て決めた。

use crate::city::deck::{self, rings};
use crate::city::osm::Way;
use crate::city::river::beam;
use crate::city::roads::{steps, widen};
use crate::city::site::{Yard, plain};
use crate::city::soup::Soup;
use crate::city::street::{Spot, Thing, heading, pick};
use crate::doc::*;
use crate::geometry::BASE;
use crate::region::{self, Region};
use glam::{DVec2, DVec3};

/// 歩道橋1か所の、範囲と色
pub struct Form {
    pub lo: DVec2,
    pub hi: DVec2,
    pub girder: [u8; 3],
    pub rail: [u8; 3],
}

/// 地面から床までの高さと、桁の厚さ。桁の下は、車の通れる高さ（4.7m）になる。
const RISE: f64 = 5.4;
const THICK: f64 = 0.7;
const WIDE: f64 = 3.0;
/// 階段の幅
const FLIGHT: f64 = 2.0;

/// 歩道橋1か所。長さは m（floor だけは mm）。
pub struct Overpass<'a> {
    form: &'a Form,
    floor: Vec<Region>,
    /// 床の中心線
    lines: Vec<Vec<DVec2>>,
    /// 床の高さ
    z: f64,
    /// 階段の中心線（床につながる点から始まる）と、下の端の地面の高さ
    flights: Vec<(Vec<DVec2>, f64)>,
}

impl Overpass<'_> {
    /// 範囲の中の、歩行者用の橋と階段を1つにまとめる
    pub fn new<'a>(form: &'a Form, ways: &[Way], ground: impl Fn(DVec2) -> f64) -> Overpass<'a> {
        let own = |w: &&Way, kind: &str| w.tag("highway") == kind && w.tag("bridge") == "yes" && w.line.len() > 1 && w.line.iter().all(|p| p.cmpgt(form.lo).all() && p.cmplt(form.hi).all());
        let lines: Vec<Vec<DVec2>> = ways.iter().filter(|w| own(w, "footway")).map(|w| w.line.clone()).collect();
        let floor = region::union(&lines.iter().flat_map(|l| widen(l, WIDE / 2.0)).collect::<Vec<_>>());
        let z = lines.iter().flatten().map(|p| ground(*p)).fold(f64::MIN, f64::max) + RISE;
        let top = |p: DVec2| lines.iter().flatten().any(|q| q.distance(p) < 0.05);
        let flights = ways.iter().filter(|w| own(w, "steps")).filter_map(|w| {
            let mut l = w.line.clone();
            if !top(l[0]) {
                l.reverse();
            }
            let foot = l[l.len() - 1];
            (top(l[0]) && !top(foot)).then(|| (l, ground(foot)))
        }).collect();
        Overpass { form, floor, lines, z, flights }
    }

    /// 点の上に橋か階段があれば、地面から桁の下までの高さ。階段の下は 0 とする。
    pub fn over(&self, p: DVec2) -> Option<f64> {
        let near = |l: &[DVec2], r: f64| steps(l, 1.0).iter().any(|s| s.0.distance(p) < r);
        if self.flights.iter().any(|f| near(&f.0, FLIGHT / 2.0 + 0.8)) {
            return Some(0.0);
        }
        self.lines.iter().any(|l| near(l, WIDE / 2.0 + 1.5)).then_some(RISE)
    }

    /// 桁、床、手すり、階段、柱を作り、上を歩く人を置く
    pub fn build(&self, s: &mut Yard) {
        let (mut girder, mut floor, mut rail) = (Soup::default(), Soup::default(), Soup::default());
        deck::slab(&mut girder, &self.floor, self.z, THICK);
        deck::slab(&mut floor, &region::grow(&self.floor, -80.0), self.z + 0.03, 0.03);
        let open = |p: DVec2| self.flights.iter().any(|f| f.0[0].distance(p) < WIDE / 2.0 + 0.35);
        for r in self.floor.iter().flat_map(rings) {
            for i in 0..r.len() {
                let (a, b) = (r[i], r[(i + 1) % r.len()]);
                // 1m ごとに分けて、階段につながる所だけを空ける
                let n = a.distance(b).ceil().max(1.0) as usize;
                let at = |k: usize| a.lerp(b, k as f64 / n as f64);
                let mut k = 0;
                while k < n {
                    let m = (k..n).take_while(|j| !open(at(*j).midpoint(at(j + 1)))).count();
                    if m > 0 {
                        fence(&mut rail, at(k).extend(self.z), at(k + m).extend(self.z));
                    }
                    k += m.max(1);
                }
            }
        }
        let mut feet: Vec<DVec2> = vec![];
        for (l, foot) in &self.flights {
            deck::stairs(&mut floor, &mut Soup::default(), l, FLIGHT, (self.z, *foot));
            let run: f64 = l.windows(2).map(|w| w[0].distance(w[1])).sum();
            let mut gone = 0.0;
            for w in l.windows(2) {
                let side = (w[1] - w[0]).normalize_or_zero().perp() * FLIGHT / 2.0;
                let z = |d: f64| self.z + (foot - self.z) * d / run;
                let (a, b) = (w[0].extend(z(gone)), w[1].extend(z(gone + w[0].distance(w[1]))));
                gone += w[0].distance(w[1]);
                for e in [side.extend(0.0), -side.extend(0.0)] {
                    beam(&mut girder, a + e, b + e, 0.12, (-0.5, 0.08));
                    fence(&mut rail, a + e, b + e);
                }
            }
            if feet.iter().all(|q| q.distance(l[0]) > 3.0) {
                feet.push(l[0]);
                girder.column(l[0].extend(foot - 0.3), 0.32, self.z - THICK - foot + 0.3, BASE);
            }
        }
        let f = self.form;
        for (name, tint, m) in [("歩道橋の桁", f.girder, &girder), ("歩道橋の床", [150, 142, 134], &floor), ("歩道橋の手すり", f.rail, &rail)] {
            let id = s.ty(plain(&format!("{name} {:02x}{:02x}{:02x}", tint[0], tint[1], tint[2]), Role::Object, Material::Steel, 1, tint, [0.0; 2]));
            s.spread(id, m);
        }
        let walkers: Vec<Spot> = self.lines.iter().flat_map(|l| steps(l, 3.0)).enumerate().filter(|(i, _)| pick(*i, 613) < 0.2).map(|(i, (p, d))| {
            let d = if pick(i, 614) < 0.5 { d } else { -d };
            Spot { of: Thing::Person, at: (p + d.perp() * 0.7).extend(self.z + 0.03), angle: heading(d) }
        }).collect();
        s.things(&walkers);
    }
}

/// a から b へ続く、縦の桟の手すり
fn fence(out: &mut Soup, a: DVec3, b: DVec3) {
    beam(out, a, b, 0.07, (1.02, 1.1));
    beam(out, a, b, 0.05, (0.1, 0.16));
    let d = (b - a).truncate();
    let n = (d.length() / 0.2).ceil().max(1.0) as usize;
    for k in 0..n {
        out.block(a.lerp(b, (k as f64 + 0.5) / n as f64), d.normalize_or_zero(), DVec3::new(-0.015, -0.015, 0.1), DVec3::new(0.015, 0.015, 1.04), BASE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::dvec2;

    #[test]
    fn overpasses_join_stairs_to_the_deck() {
        let way = |kind: &str, line: &[(f64, f64)]| Way { tags: [("highway", kind), ("bridge", "yes")].iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), line: line.iter().map(|p| dvec2(p.0, p.1)).collect() };
        let ways = [
            way("footway", &[(0.0, 0.0), (0.0, 30.0)]),
            // 向きの違う2つの階段と、橋につながらない階段、範囲の外の橋
            way("steps", &[(0.0, 0.0), (12.0, 0.0)]),
            way("steps", &[(12.0, 30.0), (0.0, 30.0)]),
            way("steps", &[(20.0, 5.0), (30.0, 5.0)]),
            way("footway", &[(0.0, 80.0), (0.0, 120.0)]),
        ];
        let form = Form { lo: dvec2(-50.0, -50.0), hi: dvec2(50.0, 50.0), girder: [0; 3], rail: [0; 3] };
        let o = Overpass::new(&form, &ways, |_| 2.0);
        assert!(o.flights.len() == 2 && o.flights.iter().all(|f| f.0[0].x == 0.0 && f.1 == 2.0));
        assert!((o.z - 2.0 - RISE).abs() < 1e-9);
        assert!((o.floor.iter().map(Region::area).sum::<f64>() / 1e6 - 30.0 * WIDE).abs() < 12.0);
        assert!(o.over(dvec2(0.5, 15.0)) == Some(RISE) && o.over(dvec2(6.0, 0.0)) == Some(0.0) && o.over(dvec2(12.0, 15.0)).is_none());
    }
}
