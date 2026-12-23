//! 複数の部材をまとめて作る処理：初期の符号、通り芯への一括配置、割付、小屋組、見本の建物。
//! どれも Edit の材料（IDと内容の組）を返すだけで、適用と記録は呼び出し側が行う。

use crate::derive::shift_level;
use crate::doc::*;
use glam::{DVec2, DVec3};
use std::collections::HashMap;

pub type Items = Vec<(Id, Option<Item>)>;

const RC: Material = Material::Concrete;
const WOOD: Material = Material::Timber;
const STEEL: Material = Material::Steel;
const PANEL: Material = Material::Panel;

fn rect(b: f64, h: f64) -> Section {
    Section::Rect { b, h }
}
fn plate(t: f64) -> Section {
    Section::Plate { t }
}

/// 最初から用意しておく符号
pub fn presets() -> Vec<Type> {
    let t = |name: &str, role, material, section| Type { name: name.into(), role, material, section };
    use Role::*;
    vec![
        t("通し柱", Column, WOOD, rect(120.0, 120.0)),
        t("管柱", Column, WOOD, rect(105.0, 105.0)),
        t("小屋束", Column, WOOD, rect(90.0, 90.0)),
        t("間柱", Stud, WOOD, rect(30.0, 105.0)),
        t("土台", Sill, WOOD, rect(120.0, 120.0)),
        t("胴差・桁", Girder, WOOD, rect(120.0, 240.0)),
        t("床梁", Beam, WOOD, rect(120.0, 210.0)),
        t("根太", Beam, WOOD, rect(45.0, 105.0)),
        t("筋かい", Brace, WOOD, rect(45.0, 90.0)),
        t("母屋", Purlin, WOOD, rect(90.0, 90.0)),
        t("棟木", Purlin, WOOD, rect(105.0, 105.0)),
        t("垂木", Rafter, WOOD, rect(45.0, 60.0)),
        t("丸太柱", Column, WOOD, Section::Round { d: 240.0, t: 0.0 }),
        t("構造用合板 床", Floor, PANEL, plate(24.0)),
        t("野地板", Roof, PANEL, plate(12.0)),
        t("耐力面材", Wall, PANEL, plate(9.0)),
        t("基礎立上り", Footing, RC, plate(150.0)),
        t("C1", Column, RC, rect(800.0, 800.0)),
        t("C2", Column, RC, rect(600.0, 600.0)),
        t("C3 円柱", Column, RC, Section::Round { d: 700.0, t: 0.0 }),
        t("G1", Girder, RC, rect(450.0, 800.0)),
        t("G2", Girder, RC, rect(350.0, 700.0)),
        t("B1", Beam, RC, rect(300.0, 600.0)),
        t("W18", Wall, RC, plate(180.0)),
        t("EW25", Wall, RC, plate(250.0)),
        t("S18", Floor, RC, plate(180.0)),
        t("ST15", Stair, RC, plate(150.0)),
        t("F1 独立基礎", Footing, RC, rect(2500.0, 2500.0)),
        t("FG1 基礎梁", Footing, RC, rect(400.0, 1200.0)),
        t("FS べた基礎", Footing, RC, plate(200.0)),
        t("SC1", Column, STEEL, Section::Tube { b: 500.0, h: 500.0, t: 22.0 }),
        t("SC2", Column, STEEL, Section::Tube { b: 350.0, h: 350.0, t: 16.0 }),
        t("SG1", Girder, STEEL, Section::H { h: 700.0, b: 300.0, tw: 13.0, tf: 24.0 }),
        t("SG2", Girder, STEEL, Section::H { h: 588.0, b: 300.0, tw: 12.0, tf: 20.0 }),
        t("SB1", Beam, STEEL, Section::H { h: 400.0, b: 200.0, tw: 8.0, tf: 13.0 }),
        t("SV1", Brace, STEEL, Section::H { h: 250.0, b: 250.0, tw: 9.0, tf: 14.0 }),
        t("SV2 鋼管", Brace, STEEL, Section::Round { d: 216.3, t: 8.2 }),
        t("DS 合成スラブ", Floor, RC, plate(150.0)),
    ]
}

/// "6000*3, 8000" のような書き方の間隔を読む
pub fn parse_spans(s: &str) -> Result<Vec<f64>, String> {
    let mut out = vec![];
    for part in s.split([',', '、', ' ', '\n']).map(str::trim).filter(|p| !p.is_empty()) {
        let (len, n) = part.split_once(['*', '×', 'x', '@']).unwrap_or((part, "1"));
        let bad = || format!("「{part}」を読み取れません（例：6000*3, 8000）");
        let (len, n) = (len.trim().parse::<f64>().map_err(|_| bad())?, n.trim().parse::<usize>().map_err(|_| bad())?);
        if len <= 0.0 || !len.is_finite() || n == 0 || out.len() + n > 200 {
            return Err(bad());
        }
        out.extend(std::iter::repeat_n(len, n));
    }
    Ok(out)
}

/// 間隔の列を、同じ値をまとめた書き方に直す
pub fn format_spans(v: &[f64]) -> String {
    v.chunk_by(|a, b| (a - b).abs() < 0.5)
        .map(|c| if c.len() > 1 { format!("{}*{}", c[0], c.len()) } else { c[0].to_string() })
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn grid_positions(data: &Data, along_y: bool) -> Vec<f64> {
    let mut v: Vec<f64> = data.grids.values().filter(|g| g.along_y == along_y).map(|g| g.pos).collect();
    v.sort_by(f64::total_cmp);
    v
}

/// 通り芯の間隔を変える。follow なら、部材も通り芯に合わせて動かす。
pub fn set_grids(doc: &mut Doc, xs: &[f64], ys: &[f64], follow: bool) -> Items {
    let mut items: Items = doc.data.grids.keys().map(|i| (*i, None)).collect();
    let mut maps = vec![];
    for (along_y, spans) in [(true, xs), (false, ys)] {
        let old = grid_positions(&doc.data, along_y);
        let mut pos = old.first().copied().unwrap_or(0.0);
        let mut new = vec![pos];
        for s in spans {
            pos += s;
            new.push(pos);
        }
        for (i, p) in new.iter().enumerate() {
            let name = if along_y { format!("X{}", i + 1) } else { format!("Y{}", i + 1) };
            items.push((doc.new_id(), Some(Item::Grid(Grid { name, along_y, pos: *p }))));
        }
        maps.push((old, new));
    }
    if follow {
        // 通り芯の間は比例配分し、両端の外側は端の通り芯と同じだけ動かす
        let warp = |(old, new): &(Vec<f64>, Vec<f64>), v: f64| {
            let n = old.len().min(new.len());
            if n == 0 {
                return v;
            }
            let i = old[..n].partition_point(|o| *o <= v + 0.5);
            if i == 0 {
                v + new[0] - old[0]
            } else if i == n {
                v + new[n - 1] - old[n - 1]
            } else {
                let t = (v - old[i - 1]) / (old[i] - old[i - 1]);
                ((new[i - 1] + (new[i] - new[i - 1]) * t) * 100.0).round() / 100.0
            }
        };
        for (id, e) in &doc.data.elements {
            let mut e = e.clone();
            for p in e.points_mut() {
                p.set_xy(DVec2::new(warp(&maps[0], p.x), warp(&maps[1], p.y)));
            }
            if let Body::Slab { outline, holes, .. } = &mut e.body {
                for p in outline.iter_mut().chain(holes.iter_mut().flatten()) {
                    *p = [warp(&maps[0], p[0]), warp(&maps[1], p[1])];
                }
            }
            items.push((*id, Some(Item::Element(e))));
        }
    }
    items
}

/// 部材を作りためる道具
pub struct Builder<'a> {
    pub doc: &'a mut Doc,
    pub items: Items,
}

impl<'a> Builder<'a> {
    pub fn new(doc: &'a mut Doc) -> Self {
        Builder { doc, items: vec![] }
    }

    pub fn add(&mut self, ty: Id, body: Body) -> Id {
        let id = self.doc.new_id();
        self.items.push((id, Some(Item::Element(Element { ty, body }))));
        id
    }

    /// 高さ z（mm）の点。階は自動で選ぶ。
    pub fn point(&self, p: DVec3) -> Point {
        self.doc.data.point_at(p)
    }

    pub fn member(&mut self, ty: Id, a: DVec3, b: DVec3) -> Id {
        let align = self.doc.data.types.get(&ty).map_or(Align::Center, |t| t.role.align());
        let (a, b) = (self.point(a), self.point(b));
        self.add(ty, Body::Member { a, b, roll: 0.0, align })
    }

    pub fn wall(&mut self, ty: Id, a: DVec3, b: DVec2, top: f64, openings: Vec<Opening>) -> Id {
        let (pa, pb, top) = (self.point(a), self.point(b.extend(a.z)), self.point(a.truncate().extend(top)));
        self.add(ty, Body::Wall { a: pa, b: pb, top, offset: 0.0, openings })
    }

    pub fn slab(&mut self, ty: Id, at: DVec3, outline: Vec<DVec2>, slope: DVec2) -> Id {
        let at = self.point(at);
        let outline = outline.into_iter().map(Into::into).collect();
        self.add(ty, Body::Slab { at, outline, holes: vec![], slope: slope.into() })
    }

    /// 2本の線分 a、b の間に、線材を pitch 以下の間隔で並べる
    pub fn spread(&mut self, ty: Id, a: [DVec3; 2], b: [DVec3; 2], pitch: f64, ends: bool) {
        let len = a[0].distance(a[1]);
        let n = (len / pitch - 1e-6).ceil().max(1.0) as i32;
        for i in 0..=n {
            // 最後の1本だけ端に合わせ、ほかは pitch の倍数の位置に置く
            let t = (i as f64 * pitch / len).min(1.0);
            if !ends && (i == 0 || i == n) {
                continue;
            }
            self.member(ty, a[0].lerp(a[1], t), b[0].lerp(b[1], t));
        }
    }

    /// 通り芯の交点すべてに柱を置く
    pub fn columns_on_grid(&mut self, ty: Id, z0: f64, z1: f64) {
        for x in grid_positions(&self.doc.data, true) {
            for y in grid_positions(&self.doc.data, false) {
                self.member(ty, DVec3::new(x, y, z0), DVec3::new(x, y, z1));
            }
        }
    }

    /// 隣り合う交点の間すべてに梁を架ける
    pub fn beams_on_grid(&mut self, ty: Id, z: f64) {
        let (xs, ys) = (grid_positions(&self.doc.data, true), grid_positions(&self.doc.data, false));
        for y in &ys {
            for w in xs.windows(2) {
                self.member(ty, DVec3::new(w[0], *y, z), DVec3::new(w[1], *y, z));
            }
        }
        for x in &xs {
            for w in ys.windows(2) {
                self.member(ty, DVec3::new(*x, w[0], z), DVec3::new(*x, w[1], z));
            }
        }
    }

    /// 通り芯で囲まれた区画すべてに床を張る
    pub fn slabs_on_grid(&mut self, ty: Id, z: f64) {
        let (xs, ys) = (grid_positions(&self.doc.data, true), grid_positions(&self.doc.data, false));
        for x in xs.windows(2) {
            for y in ys.windows(2) {
                self.slab(ty, DVec3::new(x[0], y[0], z), corners(DVec2::new(x[0], y[0]), DVec2::new(x[1], y[1])), DVec2::ZERO);
            }
        }
    }

    /// 切妻または片流れの小屋組。lo〜hi は軸組の外周、z は桁の上端。
    pub fn roof(&mut self, r: &Roof, lo: DVec2, hi: DVec2, z: f64) {
        // 棟に沿う向きを u、勾配の向きを v とする
        let at = |u: f64, v: f64, z: f64| if r.ridge_x { DVec3::new(u, v, z) } else { DVec3::new(v, u, z) };
        let (lo, hi) = if r.ridge_x { (lo, hi) } else { (DVec2::new(lo.y, lo.x), DVec2::new(hi.y, hi.x)) };
        let g = r.pitch / 10.0;
        let size = |data: &Data, ty: Id| data.types.get(&ty).map_or(0.0, |t| t.section.size().1);
        let rafter_v = size(&self.doc.data, r.rafter) * (1.0 + g * g).sqrt();
        // (軒の位置, 棟の位置)
        let sides = if r.gable {
            let mid = (lo.y + hi.y) / 2.0;
            vec![(lo.y, mid), (hi.y, mid)]
        } else {
            vec![(lo.y, hi.y)]
        };
        for (s, (eave, top)) in sides.into_iter().enumerate() {
            let sign = (top - eave).signum();
            let run = (top - eave).abs();
            let height = |d: f64| z + d * g;
            // 母屋：軒から910mmごと。棟には棟木を置く。
            let mut d = r.purlin_pitch;
            while d < run - 100.0 {
                let v = eave + sign * d;
                self.member(r.purlin, at(lo.x, v, height(d)), at(hi.x, v, height(d)));
                self.posts(r, &at, lo.x, hi.x, v, z, height(d));
                d += r.purlin_pitch;
            }
            if s == 0 {
                self.member(r.ridge, at(lo.x, top, height(run)), at(hi.x, top, height(run)));
                self.posts(r, &at, lo.x, hi.x, top, z, height(run));
            }
            let (e, k) = (eave - sign * r.eaves, height(-r.eaves));
            // 片流れでは棟側にも軒の出をとる
            let (t, h) = if r.gable { (top, height(run)) } else { (top + sign * r.eaves, height(run + r.eaves)) };
            let (u0, u1) = (lo.x - r.verge, hi.x + r.verge);
            self.spread(r.rafter, [at(u0, e, k), at(u1, e, k)], [at(u0, t, h), at(u1, t, h)], r.rafter_pitch, true);
            let board = size(&self.doc.data, r.board) * (1.0 + g * g).sqrt();
            let ring = [(u0, e), (u1, e), (u1, t), (u0, t)].map(|(u, v)| at(u, v, 0.0).truncate()).to_vec();
            let slope = at(0.0, sign * g, 0.0).truncate();
            self.slab(r.board, at(u0, e, k + rafter_v + board), ring, slope);
        }
    }

    /// 母屋や棟木を支える束を、下で交わる梁の上に立てる。梁がなければ1820mm以下の間隔で立てる。
    fn posts(&mut self, r: &Roof, at: &impl Fn(f64, f64, f64) -> DVec3, u0: f64, u1: f64, v: f64, z: f64, top: f64) {
        let data = &self.doc.data;
        let made = self.items.iter().filter_map(|(_, i)| match i {
            Some(Item::Element(e)) => Some(e),
            _ => None,
        });
        let mut us: Vec<f64> = data
            .elements
            .values()
            .chain(made)
            .filter(|e| data.types.get(&e.ty).is_some_and(|t| matches!(t.role, Role::Girder | Role::Beam)))
            .filter_map(|e| {
                let Body::Member { a, b, .. } = &e.body else { return None };
                let (a, b) = (data.at(a), data.at(b));
                let ((ua, va), (ub, vb)) = if r.ridge_x { ((a.x, a.y), (b.x, b.y)) } else { ((a.y, a.x), (b.y, b.x)) };
                let hit = (a.z - z).abs() < 1.0 && (b.z - z).abs() < 1.0 && (ua - ub).abs() < 1.0
                    && va.min(vb) <= v + 1.0 && va.max(vb) >= v - 1.0 && ua > u0 - 1.0 && ua < u1 + 1.0;
                hit.then_some(ua)
            })
            .collect();
        us.sort_by(f64::total_cmp);
        us.dedup_by(|a, b| (*a - *b).abs() < 1.0);
        if us.len() < 2 {
            let n = ((u1 - u0) / 1820.0 - 1e-6).ceil().max(1.0);
            us = (0..=n as i32).map(|i| u0 + (u1 - u0) * i as f64 / n).collect();
        }
        for u in us {
            self.member(r.post, at(u, v, z), at(u, v, top));
        }
    }
}

pub fn corners(a: DVec2, b: DVec2) -> Vec<DVec2> {
    let (lo, hi) = (a.min(b), a.max(b));
    vec![lo, DVec2::new(hi.x, lo.y), hi, DVec2::new(lo.x, hi.y)]
}

pub struct Roof {
    pub gable: bool,
    pub ridge_x: bool,
    /// 勾配（寸）
    pub pitch: f64,
    /// 軒の出、けらばの出
    pub eaves: f64,
    pub verge: f64,
    pub rafter_pitch: f64,
    pub purlin_pitch: f64,
    pub rafter: Id,
    pub purlin: Id,
    pub ridge: Id,
    pub post: Id,
    pub board: Id,
}

/// 選択した部材を、from 階上から to 階上まで複写する。行き先の階がない部材は飛ばす。
pub fn copy_levels(doc: &mut Doc, ids: &[Id], from: i32, to: i32) -> Items {
    let mut items = vec![];
    for n in from..=to {
        if n == 0 {
            continue;
        }
        for id in ids {
            let Some(mut e) = doc.data.elements.get(id).cloned() else { continue };
            let moved: Vec<bool> = e.points_mut().into_iter().map(|p| shift_level(&doc.data, p, n)).collect();
            if moved.into_iter().all(|m| m) {
                items.push((doc.new_id(), Some(Item::Element(e))));
            }
        }
    }
    items
}

pub fn type_ids(data: &Data) -> HashMap<String, Id> {
    data.types.iter().map(|(i, t)| (t.name.clone(), *i)).collect()
}

/// 新しい建物の種類
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Template {
    Empty,
    House,
    Concrete,
    Tower,
}

impl Template {
    pub const ALL: [(Template, &str, &str); 4] = [
        (Template::Empty, "空の建物", "3階建て、6m間隔の通り芯だけを用意"),
        (Template::House, "木造2階建て", "基礎・土台・軸組・筋かい・切妻の小屋組"),
        (Template::Concrete, "RC造5階建て", "ラーメン構造、耐震壁、階段"),
        (Template::Tower, "高層ビル 高さ100m", "鉄骨造25階、コア、外周ブレース、上層のセットバック"),
    ];
}

/// 空のファイルに、符号・階・通り芯と見本の部材を入れる
pub fn create(doc: &mut Doc, template: Template) {
    let (levels, xs, ys): (Vec<(String, f64)>, Vec<f64>, Vec<f64>) = match template {
        Template::House => {
            let l = [("GL", 0.0), ("1F", 550.0), ("2F", 3500.0), ("軒高", 6300.0)];
            (l.map(|(n, z)| (n.into(), z)).to_vec(), vec![2730.0, 1820.0, 2730.0, 2730.0], vec![2730.0, 1820.0, 2730.0])
        }
        Template::Tower => {
            let mut l = vec![("1F".to_string(), 0.0)];
            l.extend((1..25).map(|i| (format!("{}F", i + 1), 5200.0 + (i - 1) as f64 * 3950.0)));
            l.push(("RF".into(), 100_000.0));
            (l, vec![7200.0; 6], vec![9000.0, 7200.0, 9000.0])
        }
        Template::Concrete => {
            let mut l: Vec<_> = (0..5).map(|i| (format!("{}F", i + 1), i as f64 * 3500.0)).collect();
            l.push(("RF".into(), 17_500.0));
            (l, vec![6500.0; 4], vec![7500.0, 6000.0])
        }
        Template::Empty => {
            let mut l: Vec<_> = (0..3).map(|i| (format!("{}F", i + 1), i as f64 * 3500.0)).collect();
            l.push(("RF".into(), 10_500.0));
            (l, vec![6000.0; 3], vec![6000.0; 2])
        }
    };
    let mut items: Items = vec![];
    for t in presets() {
        items.push((doc.new_id(), Some(Item::Type(t))));
    }
    for (name, z) in levels {
        items.push((doc.new_id(), Some(Item::Level(Level { name, z }))));
    }
    doc.commit("建物を作成", items);
    let grids = set_grids(doc, &xs, &ys, false);
    doc.commit("通り芯を作成", grids);
    let ty = type_ids(&doc.data);
    let zs: Vec<f64> = doc.data.sorted_levels().iter().map(|l| l.1.z).collect();
    let mut b = Builder::new(doc);
    match template {
        Template::Empty => return,
        Template::House => house(&mut b, &ty, &zs),
        Template::Concrete => concrete(&mut b, &ty, &zs),
        Template::Tower => tower(&mut b, &ty, &zs),
    }
    let items = b.items;
    doc.commit("見本の部材を配置", items);
}

fn house(b: &mut Builder, ty: &HashMap<String, Id>, z: &[f64]) {
    let v = |x: f64, y: f64, z: f64| DVec3::new(x, y, z);
    let (xs, ys) = (grid_positions(&b.doc.data, true), grid_positions(&b.doc.data, false));
    let (w, d) = (xs[xs.len() - 1], ys[ys.len() - 1]);
    // 外周と、間仕切りの下に当たる通り。間仕切りは X3 と Y2。
    let lines: Vec<([f64; 2], [f64; 2])> = vec![
        ([0.0, 0.0], [w, 0.0]), ([w, 0.0], [w, d]), ([w, d], [0.0, d]), ([0.0, d], [0.0, 0.0]),
        ([xs[2], 0.0], [xs[2], d]), ([0.0, ys[1]], [w, ys[1]]),
    ];
    let sill = z[1] - 40.0;
    for (p, q) in &lines {
        b.wall(ty["基礎立上り"], v(p[0], p[1], -100.0), (*q).into(), sill - 120.0, vec![]);
        b.member(ty["土台"], v(p[0], p[1], sill), v(q[0], q[1], sill));
    }
    let ring = corners(DVec2::splat(-75.0), DVec2::new(w + 75.0, d + 75.0));
    b.slab(ty["FS べた基礎"], v(0.0, 0.0, -100.0), ring, DVec2::ZERO);
    b.slab(ty["構造用合板 床"], v(0.0, 0.0, z[1] - 16.0), corners(DVec2::ZERO, DVec2::new(w, d)), DVec2::ZERO);

    let corner = |x: f64, y: f64| (x == 0.0 || x == w) && (y == 0.0 || y == d);
    for storey in 0..2 {
        let (z0, z1) = ([sill, z[2]][storey], z[storey + 2]);
        let mut done: Vec<DVec2> = vec![];
        for (n, (p, q)) in lines.iter().enumerate() {
            let (p, q) = (DVec2::from(*p), DVec2::from(*q));
            let len = p.distance(q);
            let mut stops: Vec<f64> = (0..).map(|i| i as f64 * 1820.0).take_while(|t| *t < len - 400.0).collect();
            // 通り芯との交点にも柱を立てる
            stops.extend(xs.iter().chain(&ys).map(|g| g - if (q - p).x != 0.0 { p.x } else { p.y }).map(f64::abs));
            stops.retain(|t| *t <= len + 0.5);
            stops.push(len);
            stops.sort_by(f64::total_cmp);
            stops.dedup_by(|a, b| (*a - *b).abs() < 500.0);
            for t in &stops {
                let c = p.lerp(q, t / len);
                let c = DVec2::new(c.x.round(), c.y.round());
                if done.iter().any(|o| o.distance(c) < 300.0) {
                    continue;
                }
                done.push(c);
                if !corner(c.x, c.y) {
                    b.member(ty["管柱"], c.extend(z0), c.extend(z1));
                } else if storey == 0 {
                    b.member(ty["通し柱"], c.extend(z0), c.extend(z[3]));
                }
            }
            b.member(ty["胴差・桁"], p.extend(z1), q.extend(z1));
            for (k, s) in stops.windows(2).enumerate() {
                let (a, c) = (p.lerp(q, s[0] / len), p.lerp(q, s[1] / len));
                b.spread(ty["間柱"], [a.extend(z0), c.extend(z0)], [a.extend(z1), c.extend(z1)], 455.0, false);
                // 外周の角に近い区画に筋かいを入れる
                if n < 4 && (k == 0 || k + 2 == stops.len()) {
                    let (l, r) = if k == 0 { (a, c) } else { (c, a) };
                    b.member(ty["筋かい"], l.extend(z0 + 60.0), r.extend(z1 - 300.0));
                }
            }
        }
        if storey == 0 {
            let mut x = 1820.0;
            while x < w - 100.0 {
                if (x - xs[2]).abs() > 300.0 {
                    b.member(ty["床梁"], v(x, 0.0, z1), v(x, ys[1], z1));
                    b.member(ty["床梁"], v(x, ys[1], z1), v(x, d, z1));
                }
                x += 1820.0;
            }
            b.slab(ty["構造用合板 床"], v(0.0, 0.0, z1 + 24.0), corners(DVec2::ZERO, DVec2::new(w, d)), DVec2::ZERO);
        }
    }
    let mut x = 1820.0;
    while x < w - 100.0 {
        if (x - xs[2]).abs() > 300.0 {
            b.member(ty["床梁"], v(x, 0.0, z[3]), v(x, d, z[3]));
        }
        x += 1820.0;
    }
    let roof = default_roof(ty);
    b.roof(&roof, DVec2::ZERO, DVec2::new(w, d), z[3]);
}

pub fn default_roof(ty: &HashMap<String, Id>) -> Roof {
    let id = |n: &str| ty.get(n).copied().unwrap_or(0);
    Roof {
        gable: true,
        ridge_x: true,
        pitch: 4.0,
        eaves: 600.0,
        verge: 455.0,
        rafter_pitch: 455.0,
        purlin_pitch: 910.0,
        rafter: id("垂木"),
        purlin: id("母屋"),
        ridge: id("棟木"),
        post: id("小屋束"),
        board: id("野地板"),
    }
}

fn concrete(b: &mut Builder, ty: &HashMap<String, Id>, z: &[f64]) {
    let v = |x: f64, y: f64, z: f64| DVec3::new(x, y, z);
    let (xs, ys) = (grid_positions(&b.doc.data, true), grid_positions(&b.doc.data, false));
    for x in &xs {
        for y in &ys {
            b.member(ty["F1 独立基礎"], v(*x, *y, -2000.0), v(*x, *y, -1200.0));
            b.member(ty["C1"], v(*x, *y, -1200.0), v(*x, *y, 0.0));
        }
    }
    b.beams_on_grid(ty["FG1 基礎梁"], 0.0);
    for (i, w) in z.windows(2).enumerate() {
        b.columns_on_grid(ty[if i < 3 { "C1" } else { "C2" }], w[0], w[1]);
        b.beams_on_grid(ty[if i < 3 { "G1" } else { "G2" }], w[1]);
        for (k, x) in xs.windows(2).enumerate() {
            for (j, y) in ys.windows(2).enumerate() {
                let mid = (x[0] + x[1]) / 2.0;
                b.member(ty["B1"], v(mid, y[0], w[1]), v(mid, y[1], w[1]));
                // 階段室の床は抜く
                if (k, j) != (0, 1) || i + 2 == z.len() {
                    b.slab(ty["S18"], v(x[0], y[0], w[1]), corners(DVec2::new(x[0], y[0]), DVec2::new(x[1], y[1])), DVec2::ZERO);
                }
            }
        }
        b.slab(ty["S18"], v(0.0, 0.0, w[0]), corners(DVec2::new(xs[0], ys[1]), DVec2::new(1500.0, ys[2])), DVec2::ZERO);
        // 両妻面と階段室まわりの耐震壁
        let door = vec![Opening { at: 1200.0, sill: 0.0, w: 1000.0, h: 2100.0 }];
        b.wall(ty["EW25"], v(xs[0], ys[1], w[0]), DVec2::new(xs[0], ys[2]), w[1], vec![]);
        b.wall(ty["EW25"], v(xs[4], ys[0], w[0]), DVec2::new(xs[4], ys[1]), w[1], vec![Opening { at: 2500.0, sill: 900.0, w: 2400.0, h: 1200.0 }]);
        b.wall(ty["W18"], v(xs[1], ys[1], w[0]), DVec2::new(xs[1], ys[2]), w[1], door);
        if i + 2 < z.len() {
            let (from, to) = (b.point(v(1500.0, ys[2] - 1600.0, w[0])), b.point(v(5900.0, ys[2] - 1600.0, w[1])));
            b.add(ty["ST15"], Body::Stair { a: from, b: to, width: 1500.0 });
        }
    }
}

fn tower(b: &mut Builder, ty: &HashMap<String, Id>, z: &[f64]) {
    let v = |x: f64, y: f64, z: f64| DVec3::new(x, y, z);
    let (xs, ys) = (grid_positions(&b.doc.data, true), grid_positions(&b.doc.data, false));
    let (nx, ny) = (xs.len(), ys.len());
    for x in &xs {
        for y in &ys {
            b.member(ty["F1 独立基礎"], v(*x, *y, -2400.0), v(*x, *y, -1200.0));
            b.member(ty["SC1"], v(*x, *y, -1200.0), v(*x, *y, 0.0));
        }
    }
    b.beams_on_grid(ty["FG1 基礎梁"], 0.0);
    b.slabs_on_grid(ty["DS 合成スラブ"], 0.0);
    for (i, w) in z.windows(2).enumerate() {
        // 上層は両端を1スパンずつ段々に縮める
        let cut = if i >= 21 { 2 } else if i >= 15 { 1 } else { 0 };
        let above = if i + 1 >= 21 { 2 } else if i + 1 >= 15 { 1 } else { 0 };
        let used = &xs[..nx - cut];
        let column = ty[if i < 12 { "SC1" } else { "SC2" }];
        let girder = ty[if i < 12 { "SG1" } else { "SG2" }];
        for x in used {
            for y in &ys {
                b.member(column, v(*x, *y, w[0]), v(*x, *y, w[1]));
            }
            for y in ys.windows(2) {
                b.member(girder, v(*x, y[0], w[1]), v(*x, y[1], w[1]));
            }
        }
        for (k, x) in used.windows(2).enumerate() {
            for y in &ys {
                b.member(girder, v(x[0], *y, w[1]), v(x[1], *y, w[1]));
            }
            let core = (2..4).contains(&k);
            for (j, y) in ys.windows(2).enumerate() {
                for t in [1.0, 2.0] {
                    let gx = x[0] + (x[1] - x[0]) * t / 3.0;
                    b.member(ty["SB1"], v(gx, y[0], w[1]), v(gx, y[1], w[1]));
                }
                let (p, q) = (DVec2::new(x[0], y[0]), DVec2::new(x[1], y[1]));
                // コアの片側はエレベーターの吹き抜け
                if !(core && j == 1 && k == 2) || i + 2 == z.len() {
                    b.slab(ty["DS 合成スラブ"], p.extend(w[1]), corners(p, q), DVec2::ZERO);
                }
            }
        }
        // コアの壁
        let door = || vec![Opening { at: 2800.0, sill: 0.0, w: 1100.0, h: 2200.0 }];
        for (p, q, o) in [
            ([xs[2], ys[1]], [xs[3], ys[1]], door()), ([xs[3], ys[1]], [xs[4], ys[1]], door()),
            ([xs[2], ys[2]], [xs[3], ys[2]], door()), ([xs[3], ys[2]], [xs[4], ys[2]], door()),
            ([xs[2], ys[1]], [xs[2], ys[2]], vec![]), ([xs[4], ys[1]], [xs[4], ys[2]], vec![]),
        ] {
            b.wall(ty["EW25"], v(p[0], p[1], w[0]), q.into(), w[1], o);
        }
        // 階段：コアの右半分
        let (y0, y1) = (ys[1] + 1000.0, ys[2] - 1000.0);
        let x = if i % 2 == 0 { xs[3] + 1500.0 } else { xs[3] + 3200.0 };
        let (from, to) = if i % 2 == 0 { (y0, y1) } else { (y1, y0) };
        let (from, to) = (b.point(v(x, from, w[0])), b.point(v(x, to, w[1])));
        b.add(ty["ST15"], Body::Stair { a: from, b: to, width: 1400.0 });
        // 妻面は2層ごとに向きを変えるブレース
        for x in [xs[0], used[used.len() - 1]] {
            let (l, r) = (ys[1], ys[2]);
            let (p, q) = if i % 2 == 0 { (l, r) } else { (r, l) };
            b.member(ty["SV1"], v(x, p, w[0]), v(x, q, w[1]));
        }
        // セットバックした階の外周に、斜めの柱を立てて上の層を支える
        if above > cut {
            let edge = xs[nx - 1 - cut];
            for y in &ys[..ny] {
                b.member(ty["SV2 鋼管"], v(edge, *y, w[0]), v(xs[nx - 1 - above], *y, w[1]));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::derive::Model;
    use crate::scene::Scene;

    pub fn sample(t: Template) -> Doc {
        let path = std::env::temp_dir().join(format!("light-bim-build-{t:?}-{}.lbim", std::process::id()));
        for s in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{s}", path.display()));
        }
        let mut d = Doc::open(&path).unwrap();
        create(&mut d, t);
        d
    }

    #[test]
    fn spans_are_parsed_and_formatted() {
        assert_eq!(parse_spans("6000*2, 8000").unwrap(), [6000.0, 6000.0, 8000.0]);
        assert_eq!(format_spans(&[6000.0, 6000.0, 8000.0]), "6000*2, 8000");
        assert!(parse_spans("6000*a").is_err() && parse_spans("-1").is_err());
    }

    #[test]
    fn sample_buildings_have_no_structural_warnings() {
        for t in [Template::House, Template::Concrete, Template::Tower] {
            let d = sample(t);
            let (mut m, mut s) = (Model::default(), Scene::default());
            m.rebuild(&d.data, &mut s);
            s.check();
            let w = m.check(&d.data);
            assert!(w.is_empty(), "{t:?} {}件: {:?}", w.len(), &w[..w.len().min(8)]);
            assert_eq!(m.net.len(), d.data.elements.len());
        }
    }

    #[test]
    fn grid_change_moves_members_with_it() {
        let mut d = sample(Template::Concrete);
        let items = set_grids(&mut d, &[8000.0, 6500.0, 6500.0, 6500.0], &[7500.0, 6000.0], true);
        d.commit("通り芯", items);
        let xs = grid_positions(&d.data, true);
        assert_eq!(xs[..3], [0.0, 8000.0, 14500.0]);
        let ty = type_ids(&d.data);
        for e in d.data.elements.values().filter(|e| e.ty == ty["C1"]) {
            assert!(xs.contains(&e.points()[0].x), "柱が通り芯から外れた");
        }
        // 小梁はスパンの中央に残る
        assert!(d.data.elements.values().any(|e| e.ty == ty["B1"] && e.points()[0].x == 4000.0));
    }

    #[test]
    fn copy_to_upper_levels_skips_missing_levels() {
        let mut d = sample(Template::Empty);
        let ty = type_ids(&d.data);
        let mut b = Builder::new(&mut d);
        let id = b.member(ty["C1"], DVec3::ZERO, DVec3::new(0.0, 0.0, 3500.0));
        let items = b.items;
        d.commit("柱", items);
        let items = copy_levels(&mut d, &[id], 1, 5);
        assert_eq!(items.len(), 2, "階は RF までなので、2階と3階の分だけできる");
    }
}
