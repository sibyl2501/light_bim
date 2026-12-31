//! どの街並みでも同じ処理：ファイルの作成、2つの出典の建物の照合、建物の組分け、外壁と地面の配置、歩道の人と照明。長さは m。
//!
//! 範囲、建物の外観、駅や川のように街ごとに違うものは、umeda.rs や nakanoshima.rs で決める。

use crate::city::frame::{self, Prism};
use crate::city::gml::{self, Use};
use crate::city::land::{Cells, Land, bounds, inside};
use crate::city::landmark::Carved;
use crate::city::night::{Glow, Night};
use crate::city::osm::{self, Way};
use crate::city::plan;
use crate::city::roads::{Net, steps};
use crate::city::shell::{self, Shell, Style};
use crate::city::site::{Body3, METAL, Plan, Skin, Yard, center, coat, fit, mm, part, plain, snap};
use crate::city::soup::Soup;
use crate::city::street::{Spot, Spread, Thing, heading, pick};
use crate::city::Frame;
use crate::build::Template;
use crate::doc::*;
use crate::parts::Part;
use crate::region;
use anyhow::Result;
use glam::{DVec2, dvec2};
use std::collections::BTreeMap;
use std::f64::consts::TAU;
use std::ops::Range;
use std::path::Path;
use std::time::Instant;

/// 階と敷地の位置だけを入れたファイルを作る。levels は、階の名前と高さ（mm）。
pub fn create(out: &Path, here: Frame, source: &str, levels: &[(&str, f64)]) -> Result<Doc> {
    let mut doc = Doc::open(out)?;
    crate::build::create(&mut doc, Template::Blank);
    let levels = levels.iter().map(|(n, z)| (doc.new_id(), Some(Item::Level(Level { name: (*n).into(), z: *z })))).collect();
    doc.commit("階を作成", levels);
    // 出典は、建物のファイルと、書き出す IFC の両方に残る
    let site = Site { latitude: Some(here.lat), longitude: Some(here.lon), north: 0.0, source: source.into(), ..Default::default() };
    let id = doc.new_id();
    doc.commit("敷地の位置と出典を記録", vec![(id, Some(Item::Site(site)))]);
    Ok(doc)
}

/// 部材の数を表示してファイルを閉じ、組み立てる途中の操作の履歴を消す
pub fn finish(doc: Doc, out: &Path, time: Instant) -> Result<()> {
    println!("{} 部材  {:.1}秒", doc.data.elements.len(), time.elapsed().as_secs_f32());
    drop(doc);
    crate::save::forget(out)
}

/// 中心は lo〜hi の外にあるが、範囲の中へ入り込んでいる建物の輪郭
pub fn guests(city: &[gml::Building], lo: DVec2, hi: DVec2) -> Vec<Vec<DVec2>> {
    let inner = |p: DVec2| p.cmpgt(lo).all() && p.cmplt(hi).all();
    let over = |r: &Vec<DVec2>| { let (a, b) = bounds(r.iter().copied()); a.cmplt(hi).all() && b.cmpgt(lo).all() };
    city.iter().map(gml::Building::footprint).filter(|r| !inner(center(r)) && over(r)).collect()
}

/// PLATEAU と OpenStreetMap の建物を、重なりを調べながら1つの一覧にまとめる
pub struct Gather {
    pub list: Vec<Plan>,
    cells: Cells,
}

impl Gather {
    pub fn new() -> Gather {
        Gather { list: vec![], cells: Cells::new(40.0) }
    }

    /// 後から加える建物との重なりを調べる建物を加える
    pub fn add(&mut self, p: Plan) {
        let (lo, hi) = bounds(p.outline.iter().copied());
        self.cells.add(lo, hi, self.list.len());
        self.list.push(p);
    }

    /// 輪郭の近くにある建物の、重なりの面積（mm²）と番号
    pub fn overlaps(&self, outline: &[DVec2]) -> Vec<(f64, usize)> {
        let ring = mm(outline);
        let (lo, hi) = bounds(outline.iter().copied());
        self.cells.near(lo, hi).into_iter().map(|k| (region::overlap(&ring, &mm(&self.list[k].outline)), k)).collect()
    }

    /// 地図の建物 b の3割より広い範囲が、すでにある建物と重なるか。
    /// 重なる相手のうち、番号が of に入る名前のない建物には、b の名前と、その名前の外観を付ける。
    pub fn covers(&mut self, b: &osm::Building, of: Range<usize>, look: impl Fn(&str, usize) -> Skin) -> bool {
        let hits = self.overlaps(&b.outline);
        if hits.iter().map(|h| h.0).sum::<f64>() <= region::size(&mm(&b.outline)) * 0.3 {
            return false;
        }
        // 棟に分かれている建物では、それぞれの棟に付ける
        for (a, k) in hits {
            let p = &mut self.list[k];
            if of.contains(&k) && !b.name.is_empty() && p.name.is_empty() && a > region::size(&mm(&p.outline)) * 0.5 {
                p.skin = look(&b.name, k);
                p.name = b.name.clone();
            }
        }
        true
    }
}

/// 1棟として扱う建物の組。低層部と高層部などが別の輪郭になっている建物を、1つにまとめる。
#[derive(Clone)]
pub struct Set<'a> {
    pub of: Vec<&'a Plan>,
    /// いちばん高い部分
    pub main: &'a Plan,
    /// 足元と屋上の高さ
    pub foot: f64,
    pub high: f64,
    pub style: Style,
    /// いちばん広い部分の面積（m²）
    pub size: f64,
    /// 組の最初の建物の番号。建物ごとに違う乱数を選ぶのに使う。
    pub seed: usize,
}

/// 建物を組に分ける。team が同じ名前を返す建物を、1つの組にする。None の建物は、1つだけで組になる。
pub fn sets<'a>(plans: &'a [Plan], team: impl Fn(&Plan) -> Option<&'static str>) -> Vec<Set<'a>> {
    let mut sets: BTreeMap<String, Vec<usize>> = Default::default();
    for (i, p) in plans.iter().enumerate() {
        sets.entry(team(p).map_or_else(|| format!("{i:05}"), str::to_owned)).or_default().push(i);
    }
    sets.into_values().map(|list| {
        let of: Vec<&Plan> = list.iter().map(|i| &plans[*i]).collect();
        let main = of.iter().copied().max_by(|a, b| a.span().1.total_cmp(&b.span().1)).expect("1棟以上ある");
        let (low, high) = of.iter().map(|p| p.span()).fold((f64::MAX, f64::MIN), |(l, h), s| (l.min(s.0), h.max(s.1)));
        let size = of.iter().map(|p| crate::roof::area(&p.outline).abs()).fold(0.0, f64::max);
        let foot = if matches!(main.body, Body3::Raised(..)) { low + 0.5 } else { low };
        Set { style: fit(main.skin.style, main.storeys, high - low), of, main, foot, high, size, seed: list[0] }
    }).collect()
}

impl Set<'_> {
    /// 部分 p の窓割り。1階と基準階の高さは、組の中でそろえる。
    pub fn style_of(&self, p: &Plan) -> Style {
        Style { ground: self.style.ground, floor: self.style.floor, ..p.skin.style }
    }

    /// 躯体の範囲。足元のくぼみなどを除く。
    pub fn prisms(&self) -> Vec<Prism> {
        self.of.iter().flat_map(|p| match Carved::of(&p.name, &p.outline, self.foot) { Some(c) => c.prisms(p.prisms()), None => p.prisms() }).collect()
    }

    /// 吹き抜けと、用途を決めた区画のない躯体。levels は2階から上の床の高さ。
    pub fn body(&self, land: &Land, levels: &[f64], uses: Vec<plan::Use>) -> frame::Body {
        let ground = land.z(center(&self.main.outline)).max(self.foot) + 0.12;
        let floors = std::iter::once(&ground).chain(levels).map(|z| (z * 1000.0).round()).collect();
        frame::Body { prisms: self.prisms(), angle: shell::axis(&self.main.outline), floors, voids: vec![], seed: self.seed, uses, zones: vec![] }
    }

    /// 歩道に面した1階の上に、店先の光の帯を付ける
    pub fn shopfront(&self, night: &mut Night, land: &Land, p: &Plan) {
        let front = self.foot + self.style.ground.min(5.0) - 0.75;
        if p.span().0 < self.foot + 1.0 && self.high - self.foot > 6.0 {
            let glow = if pick(self.seed, 95) < 0.12 { Glow::Warm } else { Glow::White };
            night.band(glow, &p.outline, (front, front + 0.16), 0.75, |q, out| matches!(land.roads.of(q + out * 2.5), Some(Use::Walk)));
        }
    }
}

/// 外壁と屋上を置く。pave があれば、そのくぼみの床を舗装する。foot は組の足元の高さ、top は屋上の符号。
pub fn clad(s: &mut Yard, land: &Land, p: &Plan, shell: &Shell, pave: Option<&Carved>, foot: f64, top: Id) {
    let angle = shell::axis(&p.outline);
    for (k, m) in std::iter::once((&p.skin, &shell.wall)).chain(shell.coats.iter().map(|c| (&c.0, &c.1))) {
        let id = s.ty(coat(k));
        s.lump(id, m, angle);
    }
    if let Some(c) = pave {
        c.pave(s, land.z(center(&p.outline)).max(foot) + 0.1);
    }
    s.lump(top, &shell.top, angle);
}

/// 日が沈むと光る面と、照明を収める枠
pub fn lights(s: &mut Yard, night: &Night) {
    for (g, m) in &night.lit {
        let (name, tint) = g.tint();
        let id = s.ty(plain(&format!("照明 {name}"), Role::Object, Material::Panel, 41, tint, METAL));
        s.spread(id, m);
    }
    let id = s.ty(plain("照明の枠", Role::Object, Material::Steel, 1, [150, 152, 154], METAL));
    s.spread(id, &night.frame);
}

/// 歩道や広場の人。近づきすぎないように、間隔を空けて置く。
pub struct Crowd {
    used: Spread,
    pub list: Vec<Spot>,
}

impl Crowd {
    pub fn new() -> Crowd {
        Crowd { used: Spread::new(), list: vec![] }
    }

    /// i は、向きを決める番号
    pub fn stand(&mut self, p: DVec2, z: f64, i: usize) {
        if self.used.clear(p, 1.6) {
            self.used.add(p);
            self.list.push(Spot { of: Thing::Person, at: p.extend(z), angle: heading(DVec2::from_angle(pick(i, 74) * TAU)) });
        }
    }
}

/// 細かく作る範囲と、そこにある建物、道路、地図
pub struct Area<'a> {
    pub land: &'a Land,
    pub net: &'a Net,
    pub plans: &'a [Plan],
    pub map: &'a osm::Map,
    /// plans のほかに、道路や木を置かない所：個別に作る建物と、隣の範囲から入り込んでいる建物の輪郭
    pub taken: &'a [Vec<DVec2>],
}

impl<'a> Area<'a> {
    /// 範囲の中か
    pub fn inner(&self, p: DVec2) -> bool {
        p.cmpgt(self.land.lo).all() && p.cmplt(self.land.hi).all()
    }

    /// 範囲に掛かる地図の線のうち、項目 k の値が v のどれかであるもの
    pub fn ways<'b>(&'b self, k: &'b str, v: &'b [&'b str]) -> impl Iterator<Item = &'a Way> + 'b {
        self.map.ways.iter().filter(move |w| v.contains(&w.tag(k)) && w.line.iter().any(|p| self.inner(*p)))
    }

    /// 公園や広場の歩道。車道に沿った歩道、地下道、デッキの上は除く。
    fn paths(&self) -> impl Iterator<Item = &'a Way> + '_ {
        self.ways("highway", &["footway", "pedestrian", "path"]).filter(|w| w.tag("tunnel").is_empty() && w.tag("footway").is_empty() && w.layer() == 0.0)
    }

    /// 建物のある所か
    pub fn blocked(&self) -> impl Fn(DVec2) -> bool + '_ {
        let list: Vec<&Vec<DVec2>> = self.plans.iter().map(|p| &p.outline).chain(self.taken).collect();
        let mut foot = Cells::new(20.0);
        for (i, r) in list.iter().enumerate() {
            let (lo, hi) = bounds(r.iter().copied());
            foot.add(lo, hi, i);
        }
        move |p| foot.near(p, p).into_iter().any(|i| inside(p, list[i]))
    }

    /// 地面、車道と歩道、白線。stone は敷地の舗装、base は道路の下地の面。tints は敷地と歩道の色。
    pub fn ground(&self, s: &mut Yard, stone: &Soup, base: &Soup, tints: [[u8; 3]; 2]) {
        use Material::{Concrete as RC, Panel as PN};
        let id = s.ty(plain("敷地の舗装", Role::Site, RC, 34, tints[0], [300.0, 300.0]));
        s.spread(id, stone);
        for (of, m) in self.land.paving() {
            let t = match of {
                Use::Carriage | Use::Crossing => plain("道路 アスファルト", Role::Site, RC, 33, [72, 73, 76], METAL),
                Use::Walk => plain("道路 歩道", Role::Site, RC, 34, tints[1], [300.0, 300.0]),
                Use::Island => plain("道路 交通島", Role::Site, RC, 14, [150, 150, 146], METAL),
            };
            let id = s.ty(t);
            s.spread(id, &m);
        }
        let id = s.ty(plain("道路の下地", Role::Site, RC, 33, [72, 73, 76], METAL));
        s.spread(id, base);
        let id = s.ty(plain("道路 白線", Role::Site, PN, 1, [222, 222, 218], METAL));
        s.spread(id, &self.net.lines(self.land));
        s.things(&self.net.rails(self.land, self.blocked()));
    }

    /// 林、芝生、植え込みの範囲に、木（wood の3種）と低木を散らす。
    /// lawn は、中央を空けておく芝生の面積（m²）と、木を置く縁の幅。n は乱数の番号で、置いてみるたびに増やす。
    pub fn grove(&self, s: &mut Yard, wood: [Id; 3], lawn: (f64, f64), used: &mut Spread, n: &mut usize, free: impl Fn(DVec2) -> bool) {
        let bush = s.ty(part("低木", Part::Shrub, [1300.0, 1300.0, 900.0], None));
        for (k, v, gap, tree) in [("landuse", &["forest"][..], 5.0, true), ("natural", &["wood"][..], 6.0, true), ("landuse", &["grass"][..], 9.0, true), ("natural", &["shrubbery", "scrub"][..], 1.5, false)] {
            for r in self.ways(k, v).filter_map(|w| w.ring()) {
                let (lo, hi) = bounds(r.iter().copied());
                let size = ((hi - lo) / (gap * 0.6)).ceil();
                for i in 0..(size.x * size.y).min(4000.0) as usize {
                    *n += 1;
                    let p = lo + (hi - lo) * dvec2(pick(*n, 31), pick(*n, 32));
                    let mid = tree && gap == 9.0 && crate::roof::area(&r).abs() > lawn.0 && (0..8).all(|i| inside(p + DVec2::from_angle(i as f64 * TAU / 8.0) * lawn.1, &r));
                    if inside(p, &r) && !mid && used.clear(p, gap * (0.75 + 0.4 * pick(i, 33))) && self.land.roads.at(p).is_none() && free(p) {
                        used.add(p);
                        let id = if tree { wood[(pick(*n, 34) * 3.0) as usize] } else { bush };
                        s.b.object(id, (p.extend(self.land.z(p) + 0.05) * 1000.0).round(), snap(pick(*n, 35) * 360.0, 45.0));
                    }
                }
            }
        }
    }

    /// 公園や広場の歩道に人を散らす。share は 2m ごとに人を置く割合、free は人を置いてよい所か。
    pub fn people(&self, crowd: &mut Crowd, share: f64, free: impl Fn(DVec2) -> bool) {
        let roads = &self.land.roads;
        for (k, w) in self.paths().enumerate() {
            for (i, (p, d)) in steps(&w.line, 2.0).into_iter().enumerate() {
                let n = i + k * 1000 + 100_000;
                let q = p + d.perp() * (pick(n, 72) - 0.5) * 3.0;
                if pick(n, 71) < share && !matches!(roads.of(q), Some(Use::Carriage | Use::Crossing)) && free(q) {
                    crowd.stand(q, roads.z(q).unwrap_or(self.land.z(q)), n);
                }
            }
        }
    }

    /// 公園や広場の歩道の脇に、低い庭園灯を step ごとに並べる
    pub fn bollards(&self, s: &mut Yard, step: f64, free: impl Fn(DVec2) -> bool) {
        let post = s.ty(part("庭園灯 昼白色", Part::CoolBollard, [160.0, 160.0, 900.0], None));
        let mut used = Spread::new();
        for w in self.paths() {
            for (p, d) in steps(&w.line, step) {
                let q = p + d.perp() * 1.9;
                if used.clear(q, step - 1.0) && self.land.roads.of(q).is_none() && free(q) {
                    used.add(q);
                    s.b.object(post, (q.extend(self.land.z(q)) * 1000.0).round(), 0.0);
                }
            }
        }
    }

    /// 車と歩行者の信号機。free は、信号機を置いてよい所か。
    pub fn signals(&self, s: &mut Yard, blocked: impl Fn(DVec2) -> bool, free: impl Fn(DVec2) -> bool) {
        let land = self.land;
        let (cars, walks) = self.net.lights(land, blocked);
        for (list, p) in [(cars, Part::TrafficSignal), (walks, Part::WalkSignal)] {
            let id = s.ty(part(p.info().name, p, p.info().size, None));
            for (q, a) in list.into_iter().filter(|l| free(l.0)) {
                s.b.object(id, (q.extend(land.roads.z(q).unwrap_or(land.z(q))) * 1000.0).round(), snap(a, 5.0));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::city::shell::GRID;
    use crate::city::site::skin;
    use super::*;

    fn square(x: f64, size: f64) -> Vec<DVec2> {
        crate::build::corners(dvec2(x, 0.0), dvec2(x + size, size)).to_vec()
    }
    fn plan(name: &str, x: f64, z: f64) -> Plan {
        Plan { name: name.into(), storeys: 0, usage: 0, outline: square(x, 20.0), skin: skin(1, [200; 3], METAL, GRID), body: Body3::Raised(vec![], (0.0, z)) }
    }
    fn mapped(name: &str, x: f64, size: f64) -> osm::Building {
        osm::Building { name: name.into(), storeys: 0, height: None, outline: square(x, size), holes: vec![] }
    }

    #[test]
    fn names_come_from_the_map_only_when_the_buildings_overlap() {
        let mut g = Gather::new();
        for (i, name) in ["", "元からの名前", ""].into_iter().enumerate() {
            g.add(plan(name, i as f64 * 30.0, 10.0));
        }
        let look = |_: &str, _: usize| skin(2, [100; 3], METAL, GRID);
        assert!(g.covers(&mapped("駅ビル", 0.0, 20.0), 0..3, look));
        assert!(g.covers(&mapped("別の名前", 30.0, 20.0), 0..3, look));
        // 番号の範囲の外にある建物は、重なっていても名前を変えない
        assert!(g.covers(&mapped("範囲の外", 60.0, 20.0), 0..2, look));
        assert!(!g.covers(&mapped("新しいビル", 200.0, 20.0), 0..3, look));
        assert_eq!(g.list.iter().map(|p| (p.name.as_str(), p.skin.finish)).collect::<Vec<_>>(), [("駅ビル", 2), ("元からの名前", 1), ("", 1)]);
    }

    #[test]
    fn parts_of_one_building_share_the_foot_and_the_storeys() {
        let plans = [plan("別のビル", 100.0, 30.0), plan("塔 低層部", 0.0, 20.0), plan("塔", 0.0, 90.0)];
        let sets = sets(&plans, |p| p.name.starts_with('塔').then_some("塔"));
        assert_eq!(sets.iter().map(|s| (s.main.name.as_str(), s.of.len(), s.seed)).collect::<Vec<_>>(), [("別のビル", 1, 0), ("塔", 2, 1)]);
        assert_eq!((sets[1].foot, sets[1].high, sets[1].size), (0.5, 90.0, 400.0));
    }
}
