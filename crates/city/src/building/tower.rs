//! 主要な建物を、1棟ずつ別のファイルにする。
//!
//! 街全体のファイルでは外壁と家具をまとめた立体で表すが、ここでは、階、通り芯、壁、窓、部屋、家具、照明器具を
//! 1つずつの部材にする。建物の向きを図面の向きに合わせ、真北の角度を敷地の情報に残す。

use crate::Frame;
use crate::frame::{self, Body, Prism, area, extent, within};
use crate::interior::Fitter;
use crate::plan::Use;
use crate::site::{Skin, Yard, center, plain, snap};
use light_bim::build::Template;
use light_bim::derive::Model;
use light_bim::doc::*;
use light_bim::export;
use light_bim::region::{self, Region, Ring};
use light_bim::scene::Scene;
use light_bim::sheet::{Dash, PAPERS, Page, Prim, Settings, Sheet, compose};
use anyhow::{Context, Result, ensure};
use glam::{DVec2, DVec3};
use std::path::Path;

/// 1棟分の情報。body は街全体の座標（mm）で、skins は階ごとの外壁。
pub struct Lot {
    pub title: &'static str,
    pub body: Body,
    pub skins: Vec<Skin>,
    pub here: Frame,
    pub source: String,
}

fn mm1(r: &[DVec2]) -> region::Ring {
    r.iter().map(|p| p.round().into()).collect()
}

/// 階 k の外壁の線 p〜q のうち、建物を通り抜ける開口に当たらない部分
fn outside(b: &Body, k: usize, p: DVec2, q: DVec2) -> Vec<(DVec2, DVec2)> {
    let (d, len) = ((q - p).normalize_or_zero(), p.distance(q));
    let mut runs: Vec<(f64, f64)> = vec![(0.0, len)];
    for v in b.voids.iter().filter(|v| v.gate && (v.floors.0..=v.floors.1).contains(&k)) {
        // 線が開口の四角に入る範囲（軸ごとに求めて、重なりをとる）
        let (mut t0, mut t1) = (f64::MIN, f64::MAX);
        for i in 0..2 {
            let (lo, hi) = (v.at[i] - v.size[i] / 2.0 - p[i], v.at[i] + v.size[i] / 2.0 - p[i]);
            if d[i].abs() < 1e-9 {
                if lo > 0.0 || hi < 0.0 {
                    t0 = f64::MAX;
                }
            } else {
                t0 = t0.max((lo / d[i]).min(hi / d[i]));
                t1 = t1.min((lo / d[i]).max(hi / d[i]));
            }
        }
        if t0 < t1 {
            runs = runs.iter().flat_map(|(a, z)| [(*a, z.min(t0)), (a.max(t1), *z)]).filter(|(a, z)| z - a > 1.0).collect();
        }
    }
    runs.into_iter().map(|(a, z)| (p + d * a, p + d * z)).collect()
}

/// 外壁の厚さ
const COAT: f64 = 200.0;

impl Lot {
    /// 建物の中心を原点に、建物の向きを x 軸に、1階の床を高さ 0 に合わせる
    fn turned(&self) -> (Body, DVec2, f64) {
        let ring: Vec<DVec2> = self.body.prisms.iter().flat_map(|p| p.ring.iter().map(|q| DVec2::from(*q))).collect();
        let mid = center(&ring).round();
        let back = DVec2::from_angle(-self.body.angle);
        let base = self.body.floors[0];
        let to = |p: DVec2| back.rotate(p - mid).round();
        let b = &self.body;
        let body = Body {
            prisms: b.prisms.iter().map(|p| Prism { ring: p.ring.iter().map(|q| to((*q).into()).into()).collect(), z: (p.z.0 - base, p.z.1 - base), over: p.over }).collect(),
            angle: 0.0,
            floors: b.floors.iter().map(|z| (z - base).round()).collect(),
            voids: b.voids.iter().map(|v| frame::Void { at: to(v.at), ..*v }).collect(),
            seed: b.seed,
            uses: b.uses.clone(),
            zones: b.zones.iter().map(|z| frame::Zone { at: to(z.at), ..*z }).collect(),
        };
        (body, mid, self.body.angle)
    }

    /// ファイル dir/名前.lbim を作る
    pub fn build(&self, path: &Path) -> Result<Doc> {
        let (body, mid, angle) = self.turned();
        let mut doc = Doc::open(path)?;
        light_bim::build::create(&mut doc, Template::Blank);
        let top = body.prisms.iter().map(|p| p.z.1).fold(f64::MIN, f64::max) - crate::shell::PARAPET.1 * 1000.0;
        let mut items: light_bim::build::Items = body.floors.iter().enumerate().map(|(k, z)| (doc.new_id(), Some(Item::Level(Level { name: format!("{}階", k + 1), z: *z })))).collect();
        items.push((doc.new_id(), Some(Item::Level(Level { name: "屋上".into(), z: top.round() }))));
        // 図面の +y が真北から東へ傾いている角度は、建物を回した角度の逆になる
        let (lat, lon) = (self.here.lat + mid.y / 1000.0 / 110_940.0, self.here.lon + mid.x / 1000.0 / (111_320.0 * self.here.lat.to_radians().cos()));
        items.push((doc.new_id(), Some(Item::Site(Site { latitude: Some(lat), longitude: Some(lon), north: snap(-angle.to_degrees(), 0.01), source: self.source.clone(), ..Default::default() }))));
        doc.commit("階と敷地を作成", items);

        let mut s = Yard::new(&mut doc, self.title, self.here);
        let (_, bones) = frame::build(&mut s, &body);
        let bones = bones.context("躯体を作れない大きさ")?;
        self.axes(&mut s, &bones);
        let mut fit = Fitter::new(true);
        fit.fit(&mut s, &body, &bones);
        let people = crate::plaza::build(&mut s, &body, &bones);
        s.things(&people);
        self.skin(&mut s, &body, &bones.outer);
        self.gates(&mut s, &body, &bones.outer);
        self.ground(&mut s, &bones.outer[0]);
        self.shots(&mut s, &body, &bones.outer);
        let items = std::mem::take(&mut s.b.items);
        doc.commit("建物を組み立て", items);
        println!("{}  {}階  部材 {}  部屋 {}  家具 {}", self.title, body.floors.len(), doc.data.elements.len(), doc.data.rooms.len(), fit.pieces);
        Ok(doc)
    }

    /// 柱の格子に合わせた通り芯
    fn axes(&self, s: &mut Yard, f: &frame::Bones) {
        let Some((o, pitch)) = f.grid else { return };
        let (lo, hi) = extent(&f.outer[0], DVec2::X);
        for (along_y, name, o, step, lo, hi) in [(true, "X", o.x, pitch.x, lo.x, hi.x), (false, "Y", o.y, pitch.y, lo.y, hi.y)] {
            let from = ((lo - o) / step).ceil() as i64;
            for (n, i) in (from..=((hi - o) / step).floor() as i64).enumerate() {
                let id = s.b.doc.new_id();
                s.b.items.push((id, Some(Item::Grid(Grid { name: format!("{name}{}", n + 1), along_y, pos: (o + step * i as f64).round() }))));
            }
        }
    }

    /// 外壁：ガラスの多い階はカーテンウォール、ほかは窓のあいた壁
    fn skin(&self, s: &mut Yard, b: &Body, outer: &[Vec<Region>]) {
        for (k, z) in b.floors.iter().enumerate() {
            let skin = &self.skins[k];
            let st = &skin.style;
            let up = outer.get(k + 1);
            let glazed = k == 0 && b.uses[k] != Use::Parking || st.bay > 0.0 && st.pier / st.bay < 0.2 && b.uses[k] != Use::Plant;
            let coat = s.ty(Type { role: Role::Wall, section: Section::Plate { t: COAT }, ..plain(&format!("外壁 {:02}-{:02x}{:02x}{:02x}", skin.finish, skin.tint[0], skin.tint[1], skin.tint[2]), Role::Wall, Material::Panel, if skin.finish == 6 { 1 } else { skin.finish }, skin.tint, skin.joint) });
            let glass = s.ty(Type { role: Role::Curtain, section: Section::Plate { t: 120.0 }, ..plain("外壁 カーテンウォール", Role::Curtain, Material::Panel, 6, [150, 156, 160], [0.0; 2]) });
            let mut edges: Vec<(DVec2, DVec2)> = vec![];
            for r in region::grow(&outer[k], -COAT / 2.0) {
                for ring in std::iter::once(&r.outline).chain(&r.holes) {
                    let ring = tidy(ring);
                    edges.extend((0..ring.len()).flat_map(|i| outside(b, k, ring[i], ring[(i + 1) % ring.len()])));
                }
            }
            // 1階の長い辺から順に、出入口を2つ付ける
            let mut long: Vec<usize> = (0..edges.len()).collect();
            long.sort_by(|a, b| edges[*b].0.distance(edges[*b].1).total_cmp(&edges[*a].0.distance(edges[*a].1)));
            let doors: Vec<usize> = if k == 0 { long.into_iter().take(2).collect() } else { vec![] };
            for (i, (p, q)) in edges.iter().enumerate() {
                let (d, len) = ((*q - *p).normalize_or_zero(), p.distance(*q));
                // 上の階がなければ、屋根の縁まで立ち上げる
                let inside = (*p + *q) / 2.0 + d.perp() * 700.0;
                let high = match up {
                    Some(r) if within(inside, r) => b.floors[k + 1],
                    _ => b.prisms.iter().filter(|r| region::inside(inside, &r.ring) && r.z.1 > z + 1000.0).map(|r| r.z.1).fold(z + b.storey(k), f64::max),
                };
                let storey = b.storey(k);
                let at = |t: f64| (*p + d * t).extend(*z);
                if doors.contains(&i) && len > 9000.0 {
                    let mid = len / 2.0;
                    let holes = [-1900.0, 100.0].map(|x| Opening { at: 2500.0 + x, sill: 0.0, w: 1800.0, h: 2500.0, fill: Fill::GlassDoor, flip: 0 }).to_vec();
                    s.b.wall(coat, at(mid - 2500.0), (*p + d * (mid + 2500.0)).round(), high, holes);
                    self.pane(s, glass, at(0.0), at(mid - 2500.0), high, st.bay);
                    self.pane(s, glass, at(mid + 2500.0), at(len), high, st.bay);
                } else if glazed && len > 600.0 {
                    let low = if k > 0 && st.band > 0.6 { st.band * 550.0 } else { 0.0 };
                    if low > 0.0 {
                        s.b.wall(coat, at(0.0), *q, z + low, vec![]);
                    }
                    let lift = DVec3::Z * low;
                    self.pane(s, glass, at(0.0) + lift, at(len) + lift, high, st.bay);
                } else {
                    let (bay, wide) = if st.bay > 0.0 { (st.bay * 1000.0, (st.bay - st.pier) * 1000.0) } else { (3200.0, 3050.0) };
                    let (sill, tall) = (st.band * 550.0, storey - st.band * 1000.0);
                    let n = ((len - 500.0) / bay).floor().max(0.0);
                    let from = (len - n * bay) / 2.0 + (bay - wide) / 2.0;
                    let fill = if b.uses[k] == Use::Plant { Fill::Louver } else { Fill::Window };
                    let holes = (0..n as usize).filter(|_| tall > 500.0).map(|i| Opening { at: (from + i as f64 * bay).round(), sill: sill.round(), w: wide.round(), h: tall.round(), fill, flip: 0 }).collect();
                    s.b.wall(coat, at(0.0), *q, high, holes);
                }
            }
        }
    }

    /// 建物を通り抜ける開口の縁：部屋に面した所はガラスの壁、床の端には手すり
    fn gates(&self, s: &mut Yard, b: &Body, outer: &[Vec<Region>]) {
        let glass = s.ty(Type { role: Role::Curtain, section: Section::Plate { t: 120.0 }, ..plain("開口 ガラスの壁", Role::Curtain, Material::Panel, 6, [120, 112, 100], [0.0; 2]) });
        let rail = s.ty(Type { role: Role::Railing, material: Material::Steel, section: Section::Rect { b: 50.0, h: 1200.0 }, finish: 6, name: "内装 ガラスの手すり 高さ1200".into(), ..Default::default() });
        let gates: Vec<&frame::Void> = b.voids.iter().filter(|v| v.gate).collect();
        let open = |v: &frame::Void, k: usize, p: DVec2| (v.floors.0..=v.floors.1).contains(&k) && (p - v.at).abs().cmplt(v.size / 2.0).all();
        for (n, v) in gates.iter().enumerate() {
            for k in v.floors.0..=v.floors.1 {
                let ring = light_bim::build::corners(v.at - v.size / 2.0, v.at + v.size / 2.0);
                for r in region::meet(&[Region { outline: mm1(&ring), holes: vec![] }], &region::grow(&outer[k], -COAT)) {
                    let ring = tidy(&r.outline);
                    for i in 0..ring.len() {
                        let (p, q) = (ring[i], ring[(i + 1) % ring.len()]);
                        let d = (q - p).normalize_or_zero();
                        let mid = (p + q) / 2.0;
                        let (inside, beyond) = (mid + d.perp() * 400.0, mid - d.perp() * 400.0);
                        let (a, z) = (s.b.point(p.extend(b.floors[k]).round()), s.b.point(q.extend(b.floors[k]).round()));
                        let next = gates.iter().find(|w| open(w, k, beyond));
                        if !within(beyond, &outer[k]) && k == v.floors.0 || next.is_some_and(|w| w.floors.0 == k && v.floors.0 < k) {
                            s.b.add(rail, light_bim::doc::Body::Railing { a, b: z, bulge: 0.0, style: 1 });
                        } else if within(beyond, &outer[k]) && next.is_none() && !gates[..n].iter().any(|w| open(w, k, inside)) {
                            self.pane(s, glass, p.extend(b.floors[k]), q.extend(b.floors[k]), b.floors[k + 1], 1.8);
                        }
                    }
                }
            }
        }
    }

    fn pane(&self, s: &mut Yard, ty: Id, a: DVec3, b: DVec3, high: f64, bay: f64) {
        if a.distance(b) < 300.0 {
            return;
        }
        let top = s.b.point(a.with_z(high));
        let (a, b) = (s.b.point(a.round()), s.b.point(b.round()));
        let u = if bay > 0.0 { (bay * 1000.0).max(1500.0) } else { 1800.0 };
        s.b.add(ty, light_bim::doc::Body::Curtain { a, b, top, offset: 0.0, bulge: 0.0, u, v: 3000.0 });
    }

    fn ground(&self, s: &mut Yard, outer: &[Region]) {
        let (lo, hi) = extent(outer, DVec2::X);
        let (lo, hi) = (lo - 12_000.0, hi + 12_000.0);
        let ty = s.ty(Type { section: Section::Plate { t: 150.0 }, ..plain("敷地の舗装", Role::Site, Material::Concrete, 34, [150, 146, 138], [300.0, 300.0]) });
        let ring = [(lo.x, lo.y), (hi.x, lo.y), (hi.x, hi.y), (lo.x, hi.y)].map(|p| p.into()).to_vec();
        s.b.slab(ty, DVec3::new(0.0, 0.0, -20.0), ring, DVec2::ZERO);
    }

    fn shots(&self, s: &mut Yard, b: &Body, outer: &[Vec<Region>]) {
        let (lo, hi) = extent(&outer[0], DVec2::X);
        let (size, tall) = ((hi - lo) / 1000.0, b.prisms.iter().map(|p| p.z.1).fold(0.0, f64::max) / 1000.0);
        let far = size.max_element().max(tall) * 0.95 + 12.0;
        let eye = [(lo.x / 1000.0 - far * 0.55) as f32, (lo.y / 1000.0 - far * 0.85) as f32, (tall * 0.45 + 8.0) as f32];
        let yaw = (-(eye[1] as f64)).atan2(-(eye[0] as f64)).to_degrees() as f32;
        s.shot("外観", eye, yaw, 0.0, |s| (s.hour, s.lens, s.haze) = (13.0, 22.0, 0.1));
        s.shot("夜の外観", eye, yaw, 0.0, |s| (s.hour, s.lens, s.haze, s.exposure, s.glow) = (18.0, 22.0, 0.1, -2.6, 0.03));
    }

    /// 図面にする階：用途と範囲の同じ階が続くとき、そのうちの最初の階だけを選ぶ。(階, 続く最後の階)
    pub fn typical(b: &Body, outer: &[Vec<Region>]) -> Vec<(usize, usize)> {
        let holes = |k: usize| b.voids.iter().map(|v| (v.floors.0..=v.floors.1).contains(&k)).collect::<Vec<_>>();
        let zone = |k: usize| b.zones.iter().map(|z| (z.floors.0..=z.floors.1).contains(&k)).collect::<Vec<_>>();
        let mut out: Vec<(usize, usize)> = vec![];
        for k in 0..b.floors.len() {
            if area(&outer[k]) < 25e0 {
                continue;
            }
            match out.last_mut() {
                // 1階は、2階から上と外壁が違うので分ける
                Some((j, last)) if *j > 0 && b.uses[*j] == b.uses[k] && holes(*j) == holes(k) && zone(*j) == zone(k) && (area(&outer[*j]) - area(&outer[k])).abs() < area(&outer[k]) * 0.01 => *last = k,
                _ => out.push((k, k)),
            }
        }
        out
    }

    /// 図面を PDF に書き出す。dxf なら、1枚ずつの DXF も作る。
    pub fn draw(&self, doc: &Doc, dir: &Path, dxf: bool) -> Result<usize> {
        let time = std::time::Instant::now();
        let (body, ..) = self.turned();
        let outer = frame::plates(&body);
        let mut model = Model::default();
        model.rebuild(&doc.data, &mut Scene::default());
        let levels = doc.data.sorted_levels();
        let level = |k: usize| levels.iter().find(|l| l.1.name == format!("{}階", k + 1)).map(|l| l.0);
        let list = Lot::typical(&body, &outer);
        let mut sheets: Vec<(Sheet, String)> = vec![];
        let range = |(a, b): (usize, usize)| if a == b { String::new() } else { format!("（{}〜{}階）", a + 1, b + 1) };
        for r in &list {
            sheets.extend(level(r.0).map(|l| (Sheet::Plan(l), range(*r))));
        }
        // 伏図は、1階の上と、同じ平面がいちばん多く続く階
        let most = list.iter().copied().max_by_key(|r| r.1 - r.0).unwrap_or((0, 0));
        for r in if most.0 > 1 { vec![(1, 1), most] } else { vec![most] } {
            sheets.extend(level(r.0).map(|l| (Sheet::Framing(l), range(r))));
        }
        // 断面図は、高層部の中央に近い柱の間で切る
        let tower = outer[most.0].iter().max_by(|a, b| a.area().total_cmp(&b.area())).map_or(DVec2::ZERO, |r| center(&region::points(&r.outline)));
        for (along_y, at) in [(true, tower.x), (false, tower.y)] {
            let g = light_bim::build::grid_positions(&doc.data, along_y);
            if let Some(w) = g.windows(2).min_by(|a, b| ((a[0] + a[1]) / 2.0 - at).abs().total_cmp(&((b[0] + b[1]) / 2.0 - at).abs())) {
                sheets.push((Sheet::Section { along_y, at: (w[0] + (w[1] - w[0]) * 0.35).round(), depth: (w[1] - w[0]).round() }, String::new()));
            }
        }
        sheets.extend((0..4).map(|i| (Sheet::Elevation(i), String::new())));
        let paper = *PAPERS.iter().find(|p| p.name == "A1").context("A1 の用紙がない")?;
        let count = sheets.len();
        let pages: Vec<Page> = sheets.into_iter().enumerate().map(|(i, (s, note))| {
            let set = Settings { building: format!("{}{note}", self.title), date: export::today(), paper, scale: 0.0 };
            let mut p = compose(&doc.data, &model, s, &set, (i + 1, count));
            thin(&mut p);
            p
        }).collect();
        ensure!(!pages.is_empty(), "図面がない");
        export::write_pdf(&dir.join(format!("{}.pdf", self.title)), &pages)?;
        if dxf {
            export::write_dxf(&dir.join("dxf").join(self.title), self.title, &pages)?;
        }
        println!("  図面 {}枚  {:.1}秒", pages.len(), time.elapsed().as_secs_f32());
        Ok(pages.len())
    }
}

/// 紙の上で 0.25mm より短い実線を除く。家具の丸みなどの、印刷しても見えない線で、図面の大きさの大半を占める。
fn thin(p: &mut Page) {
    let mut keep = vec![];
    let mut layers = p.layers.iter().peekable();
    let mut moved = vec![];
    for (i, q) in std::mem::take(&mut p.prims).into_iter().enumerate() {
        while let Some(l) = layers.next_if(|l| l.0 <= i) {
            moved.push((keep.len(), l.1));
        }
        if !matches!(&q, Prim::Line { a, b, dash: Dash::Solid, .. } if a.distance(*b) < 0.25) {
            keep.push(q);
        }
    }
    moved.extend(layers.map(|l| (keep.len(), l.1)));
    (p.prims, p.layers) = (keep, moved);
}

/// 短い辺と、ほぼまっすぐに並んだ点を除く
fn tidy(r: &Ring) -> Vec<DVec2> {
    let mut v: Vec<DVec2> = vec![];
    for p in r.iter().map(|p| DVec2::from(*p).round()) {
        if v.last().is_none_or(|q| q.distance(p) > 250.0) {
            v.push(p);
        }
    }
    while v.len() > 3 && v[0].distance(v[v.len() - 1]) < 250.0 {
        v.pop();
    }
    let mut i = 0;
    while i < v.len() && v.len() > 3 {
        let n = v.len();
        let (a, b, c) = (v[(i + n - 1) % n], v[i], v[(i + 1) % n]);
        let d = (c - a).normalize_or_zero();
        if (b - a).perp_dot(d).abs() < 40.0 && (b - a).dot(d) > 0.0 && (c - b).dot(d) > 0.0 { v.remove(i); } else { i += 1; }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::GRID;
    use glam::dvec2;
    use crate::site::{SLAB, skin};

    fn lot() -> Lot {
        // 30度傾いた、低層部と高層部のある建物
        let a = DVec2::from_angle(0.5);
        let ring = |x: f64, y: f64| -> Ring { [(-x, -y), (x, -y), (x, y), (-x, y)].map(|p| (a.rotate(dvec2(p.0, p.1)) + dvec2(80_000.0, 40_000.0)).into()).to_vec() };
        let floors: Vec<f64> = (0..12).map(|k| 5000.0 + 4500.0 * k as f64).collect();
        let body = Body {
            prisms: vec![Prism { ring: ring(30_000.0, 22_000.0), z: (5000.0, 23_500.0), over: false }, Prism { ring: ring(24_000.0, 16_000.0), z: (5000.0, 60_000.0), over: false }],
            angle: 0.5, uses: (0..12).map(|k| if k < 4 { Use::Shop } else { Use::Hotel }).collect(), floors, voids: vec![], seed: 3, zones: vec![],
        };
        Lot { title: "試験の建物", skins: vec![skin(31, [200, 196, 188], SLAB, GRID); 12], body, here: Frame { lat: 34.7, lon: 135.5 }, source: "試験".into() }
    }

    #[test]
    fn gates_open_the_outer_wall() {
        let b = Body { prisms: vec![], angle: 0.0, floors: vec![0.0; 6], voids: vec![frame::Void { at: DVec2::ZERO, size: DVec2::new(8000.0, 20_000.0), floors: (2, 3), sky: false, gate: true }], seed: 0, uses: vec![], zones: vec![] };
        let (p, q) = (DVec2::new(-15_000.0, -9000.0), DVec2::new(15_000.0, -9000.0));
        assert_eq!(outside(&b, 1, p, q), [(p, q)]);
        assert_eq!(outside(&b, 2, p, q), [(p, DVec2::new(-4000.0, -9000.0)), (DVec2::new(4000.0, -9000.0), q)]);
        // 開口から離れた壁は、そのまま
        assert_eq!(outside(&b, 2, p + DVec2::Y * 30_000.0, q + DVec2::Y * 30_000.0).len(), 1);
    }

    #[test]
    fn one_building_becomes_editable_parts_and_drawings() {
        let dir = std::env::temp_dir().join(format!("light-bim-tower-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let l = lot();
        let doc = l.build(&dir.join("a.lbim")).unwrap();
        let d = &doc.data;
        assert_eq!(d.sorted_levels().iter().map(|l| l.1.name.as_str()).collect::<Vec<_>>()[..2], ["1階", "2階"]);
        assert!(d.grids.values().filter(|g| g.along_y).count() >= 5 && d.grids.values().filter(|g| !g.along_y).count() >= 4);
        assert!((d.sites.values().next().unwrap().north - (360.0 - 0.5f64.to_degrees())).abs() < 0.01);
        // 外壁は軸に平行で、窓がある
        let walls: Vec<_> = d.elements.values().filter(|e| d.types[&e.ty].name.starts_with("外壁") && matches!(e.body, light_bim::doc::Body::Wall { .. })).collect();
        assert!(walls.len() >= 44, "{}", walls.len());
        for w in &walls {
            let light_bim::doc::Body::Wall { a, b, openings, .. } = &w.body else { unreachable!() };
            assert!((a.x - b.x).abs() < 3.0 || (a.y - b.y).abs() < 3.0);
            assert!(openings.iter().all(|o| o.at >= 0.0 && o.at + o.w <= a.xy().distance(b.xy()) + 1.0));
        }
        // 客室には番号が付き、部屋どうしは重ならない
        let level = d.sorted_levels()[6].0;
        let rooms: Vec<_> = d.rooms.values().filter(|r| r.level == level).collect();
        assert!(rooms.iter().filter(|r| r.name.starts_with("客室 7")).count() > 8, "{:?}", rooms.iter().map(|r| &r.name).collect::<Vec<_>>());
        for (i, a) in rooms.iter().enumerate() {
            for b in &rooms[i + 1..] {
                let o: f64 = region::meet(&[Region { outline: a.outline.clone(), holes: a.holes.clone() }], &[Region { outline: b.outline.clone(), holes: b.holes.clone() }]).iter().map(Region::area).sum();
                assert!(o < 0.3e6, "{} と {} が重なる", a.name, b.name);
            }
        }
        let n = l.draw(&doc, &dir, true).unwrap();
        // 1階、低層部、高層部の平面図と、伏図、断面図2枚、立面図4枚
        assert!((9..=14).contains(&n), "{n}");
        assert!(dir.join("試験の建物.pdf").exists());
        assert_eq!(std::fs::read_dir(dir.join("dxf/試験の建物")).unwrap().count(), n);
        drop(doc);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
