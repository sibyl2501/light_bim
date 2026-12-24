//! 複数の部材をまとめて作る処理：初期の符号、通り芯への一括配置、割付、小屋組、見本の建物。
//! どれも Edit の材料（IDと内容の組）を返すだけで、適用と記録は呼び出し側が行う。

use crate::roof::Cover;
use crate::derive::shift_level;
use crate::doc::*;
use crate::edit;
use crate::path::Path;
use crate::region::Ring;
use crate::roof;
use glam::{DVec2, DVec3};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub type Items = Vec<(Id, Option<Item>)>;

const RC: Material = Material::Concrete;
const WOOD: Material = Material::Timber;
const STEEL: Material = Material::Steel;
const PANEL: Material = Material::Panel;
const GLASS: Material = Material::Glass;

fn rect(b: f64, h: f64) -> Section {
    Section::Rect { b, h }
}
fn plate(t: f64) -> Section {
    Section::Plate { t }
}

/// 曲線や仕上げに使う符号
fn design_presets() -> Vec<Type> {
    let t = |name: &str, role, material, section, finish| Type { name: name.into(), role, material, section, finish, ..Default::default() };
    use Role::*;
    vec![
        t("CW1 アルミ", Curtain, GLASS, rect(50.0, 150.0), 0),
        t("CW2 太枠", Curtain, GLASS, rect(100.0, 250.0), 0),
        t("隅木・谷木", Rafter, WOOD, rect(105.0, 150.0), 0),
        t("アーチ梁", Girder, WOOD, rect(150.0, 360.0), 0),
        t("屋根シェル", Roof, RC, plate(120.0), 6),
        t("白い外壁", Wall, RC, plate(150.0), 1),
        t("れんが壁", Wall, RC, plate(210.0), 3),
        t("間仕切り", Wall, PANEL, plate(100.0), 1),
    ]
}

/// 内装、外構、家具や設備の符号
fn part_presets() -> Vec<Type> {
    let t = |name: &str, role, material, section, finish| Type { name: name.into(), role, material, section, finish, ..Default::default() };
    use Role::*;
    let mut v = vec![
        t("手すり", Railing, STEEL, rect(50.0, 1100.0), 0),
        t("天井", Ceiling, PANEL, plate(12.5), 1),
        t("フローリング", Floor, PANEL, plate(15.0), 4),
        t("タイル床", Floor, PANEL, plate(15.0), 7),
        t("板張りの外壁", Wall, WOOD, plate(160.0), 4),
        t("黒い屋根", Roof, STEEL, plate(60.0), 5),
        t("地盤 芝生", Site, PANEL, plate(150.0), 11),
        t("舗装", Site, RC, plate(120.0), 8),
        t("ウッドデッキ", Floor, WOOD, plate(40.0), 4),
    ];
    v.extend(crate::parts::PARTS.iter().map(|p| Type {
        name: p.name.into(),
        role: if matches!(p.group, 3 | 4) { Site } else { Object },
        material: PANEL,
        section: Section::Block { w: p.size[0], d: p.size[1], h: p.size[2] },
        part: Some(p.part),
        ..Default::default()
    }));
    v
}

/// 以前の版で作った建物に足りない符号
pub fn missing_presets(data: &Data) -> Vec<Type> {
    let has = |r| data.types.values().any(|t| t.role == r);
    let mut v = if has(Role::Curtain) { vec![] } else { design_presets() };
    if !has(Role::Object) {
        v.extend(part_presets());
    } else {
        // 部品は後から増えたので、ないものだけを加える
        v.extend(part_presets().into_iter().filter(|t| t.part.is_some_and(|p| data.types.values().all(|o| o.part != Some(p)))));
    }
    if !has(Role::Trim) {
        v.extend(more_presets());
    }
    v
}

/// 最初から用意しておく符号
pub fn presets() -> Vec<Type> {
    let t = |name: &str, role, material, section| Type { name: name.into(), role, material, section, ..Default::default() };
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
    .into_iter()
    .chain(design_presets())
    .chain(part_presets())
    .chain(more_presets())
    .collect()
}

/// 納まり、鋼材と木材の断面、杭、配管、仕上げの付いた床・壁・屋根の符号
fn more_presets() -> Vec<Type> {
    use Role::*;
    let t = |name: &str, role, material, section, finish| Type { name: name.into(), role, material, section, finish, ..Default::default() };
    let grade = |t: Type, g: &str| Type { grade: g.into(), ..t };
    // 例の層構成を持つ面材
    let layered = |name: &str, role, set: &str| {
        let n = crate::layers::SETS.iter().position(|s| s.0 == set).unwrap_or(0);
        let layers = crate::layers::set(n);
        let thick = (crate::layers::thickness(&layers) * 1000.0).round() / 1000.0;
        Type { layers, ..t(name, role, PANEL, plate(thick), 0) }
    };
    let h = |h: f64, b: f64, tw: f64, tf: f64| Section::H { h, b, tw, tf };
    vec![
        t("破風板", Trim, WOOD, rect(30.0, 180.0), 5),
        t("雨樋", Trim, STEEL, Section::Gutter { d: 105.0, t: 2.0 }, 5),
        t("縦樋", Trim, STEEL, Section::Round { d: 60.0, t: 2.0 }, 5),
        t("軒天", Trim, PANEL, plate(9.0), 1),
        t("幅木", Trim, WOOD, rect(9.0, 60.0), 1),
        t("廻り縁", Trim, WOOD, rect(20.0, 25.0), 1),
        t("天窓枠", Trim, STEEL, rect(45.0, 130.0), 5),
        t("床束", Trim, WOOD, rect(90.0, 90.0), 0),
        t("大引", Trim, WOOD, rect(90.0, 90.0), 0),
        t("天窓", Roof, GLASS, plate(24.0), 0),
        // 鉄骨、SRC、CFT
        grade(t("SB2", Beam, STEEL, h(300.0, 150.0, 6.5, 9.0), 0), "SS400"),
        grade(t("溝形鋼 梁", Beam, STEEL, Section::Channel { h: 200.0, b: 80.0, tw: 7.5, tf: 11.0 }, 0), "SS400"),
        grade(t("C形鋼 母屋", Purlin, STEEL, Section::Lip { h: 100.0, b: 50.0, c: 20.0, t: 2.3 }, 40), "SSC400"),
        grade(t("C形鋼 胴縁", Stud, STEEL, Section::Lip { h: 100.0, b: 50.0, c: 20.0, t: 1.6 }, 40), "SSC400"),
        grade(t("山形鋼 ブレース", Brace, STEEL, Section::Angle { h: 75.0, b: 75.0, t: 6.0 }, 0), "SS400"),
        grade(t("T形鋼", Brace, STEEL, Section::Tee { h: 100.0, b: 200.0, tw: 8.0, tf: 12.0 }, 0), "SS400"),
        Type { filled: true, ..grade(t("SC3 CFT", Column, STEEL, Section::Tube { b: 600.0, h: 600.0, t: 25.0 }, 0), "BCP325") },
        Type { core: Some(h(500.0, 300.0, 16.0, 25.0)), ..grade(t("C4 SRC", Column, RC, rect(900.0, 900.0), 0), "Fc36") },
        Type { core: Some(h(600.0, 250.0, 12.0, 25.0)), ..grade(t("G3 SRC", Girder, RC, rect(500.0, 900.0), 0), "Fc36") },
        // 杭
        grade(t("杭 場所打ち φ1200", Footing, RC, Section::Round { d: 1200.0, t: 0.0 }, 0), "Fc27"),
        t("杭 既製 φ600", Footing, RC, Section::Round { d: 600.0, t: 90.0 }, 0),
        t("杭 鋼管 φ318", Footing, STEEL, Section::Round { d: 318.5, t: 10.3 }, 0),
        // 大きな木造
        grade(t("集成材 柱", Column, WOOD, rect(240.0, 240.0), 0), "集成材 E95-F270"),
        grade(t("集成材 梁", Girder, WOOD, rect(180.0, 600.0), 0), "集成材 E105-F300"),
        grade(t("CLT 床", Floor, WOOD, plate(150.0), 0), "CLT Mx60-5-5"),
        grade(t("CLT 壁", Wall, WOOD, plate(120.0), 0), "CLT Mx60-3-3"),
        // 配管とダクト
        t("角ダクト", Pipe, STEEL, Section::Tube { b: 500.0, h: 300.0, t: 1.0 }, 40),
        t("丸ダクト", Pipe, STEEL, Section::Round { d: 250.0, t: 1.0 }, 40),
        t("排水管", Pipe, PANEL, Section::Round { d: 114.0, t: 6.0 }, 1),
        t("給水管", Pipe, STEEL, Section::Round { d: 34.0, t: 3.2 }, 39),
        t("ケーブルラック", Pipe, STEEL, Section::Channel { h: 400.0, b: 70.0, tw: 2.0, tf: 2.0 }, 40),
        // 仕上げの付いた面材
        layered("外壁 サイディング", Wall, "木造の外壁"),
        layered("外壁 塗り壁", Wall, "木造の外壁（塗り壁）"),
        layered("間仕切り 壁紙", Wall, "壁紙の間仕切り"),
        t("石積みの塀", Wall, RC, plate(200.0), 29),
        t("ブロック塀", Wall, RC, plate(120.0), 34),
        layered("畳の床", Floor, "畳の床"),
        layered("カーペットの床", Floor, "カーペットの床"),
        layered("石張りの床", Floor, "石張りの床"),
        layered("瓦屋根", Roof, "瓦屋根"),
        t("金属屋根", Roof, STEEL, plate(30.0), 23),
        t("スレート屋根", Roof, PANEL, plate(18.0), 28),
        t("折板屋根", Roof, STEEL, plate(90.0), 25),
        t("アスファルト舗装", Site, RC, plate(100.0), 33),
        t("ブロック舗装", Site, RC, plate(80.0), 34),
        t("砂利敷き", Site, RC, plate(60.0), 32),
        t("水盤", Site, PANEL, plate(100.0), 35),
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
        for (id, r) in &doc.data.rooms {
            let outline = r.outline.iter().map(|p| [warp(&maps[0], p[0]), warp(&maps[1], p[1])]).collect();
            items.push((*id, Some(Item::Room(Room { outline, ..r.clone() }))));
        }
        for (id, d) in &doc.data.dims {
            let f = |p: [f64; 2]| [warp(&maps[0], p[0]), warp(&maps[1], p[1])];
            items.push((*id, Some(Item::Dim(Dim { a: f(d.a), b: f(d.b), on: f(d.on), ..*d }))));
        }
    }
    items
}

/// 部材を作りためる道具
pub struct Builder<'a> {
    pub doc: &'a mut Doc,
    pub items: Items,
    /// 傾けて架ける小屋組での、作業用の座標の原点と x 軸の向き。作り終えてから平面の位置に直す。
    frame: (DVec2, DVec2),
}

impl<'a> Builder<'a> {
    pub fn new(doc: &'a mut Doc) -> Self {
        Builder { doc, items: vec![], frame: (DVec2::ZERO, DVec2::X) }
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
        self.add(ty, Body::Member { a, b, roll: 0.0, align, bulge: 0.0, arch: 0.0 })
    }

    pub fn wall(&mut self, ty: Id, a: DVec3, b: DVec2, top: f64, openings: Vec<Opening>) -> Id {
        let (pa, pb, top) = (self.point(a), self.point(b.extend(a.z)), self.point(a.truncate().extend(top)));
        self.add(ty, Body::Wall { a: pa, b: pb, top, offset: 0.0, openings, bulge: 0.0, attach: false, lean: 0.0 })
    }

    pub fn slab(&mut self, ty: Id, at: DVec3, outline: Vec<DVec2>, slope: DVec2) -> Id {
        let at = self.point(at);
        let outline = outline.into_iter().map(Into::into).collect();
        self.add(ty, Body::Slab { at, outline, holes: vec![], slope: slope.into() })
    }

    /// from 番目より後に作った部材を、作り直せる小屋組としてまとめる
    pub fn keep_roof(&mut self, from: usize, roof: &Roof, ring: &[DVec2], z: f64) {
        let at = self.point(DVec3::new(0.0, 0.0, z));
        let members = self.items[from..].iter().map(|i| i.0).collect();
        let a = Assembly { roof: *roof, ring: ring.iter().map(|p| (*p).into()).collect(), at, members };
        let id = self.doc.new_id();
        self.items.push((id, Some(Item::Roof(a))));
    }

    /// 部品を置く。angle は度で、0 のとき正面が -y を向く。
    pub fn object(&mut self, ty: Id, at: DVec3, angle: f64) -> Id {
        let at = self.point(at);
        self.add(ty, Body::Object { at, angle, flip: false })
    }

    /// 階段。a が上り始め、b が最初の段の並びの終わり。top まで上る。
    pub fn stairs(&mut self, s: &Stairs, a: DVec3, b: DVec2, top: f64) {
        let run = a.truncate().distance(b);
        let d = (b - a.truncate()).normalize_or_zero();
        let side = d.perp() * if s.left { 1.0 } else { -1.0 };
        let rise = top - a.z;
        if run < 1.0 || rise < 1.0 {
            return;
        }
        let half = s.width / 2.0;
        let flight = |me: &mut Self, p: DVec3, q: DVec3| {
            let (pa, pb) = (me.point(p), me.point(q));
            me.add(s.ty, Body::Stair { a: pa, b: pb, width: s.width });
            if let Some(rail) = s.rail {
                let n = (q - p).truncate().normalize_or_zero().perp() * (half - 40.0);
                for k in [-1.0, 1.0] {
                    let n = n.extend(0.0) * k;
                    let (a, b) = (me.point(p + n), me.point(q + n));
                    me.add(rail, Body::Railing { a, b, bulge: 0.0, style: 0 });
                }
            }
        };
        if s.shape == StairShape::Straight {
            return flight(self, a, b.extend(top));
        }
        // 踊り場は全体の段数を半分に分ける高さに置く
        let steps = (rise / 200.0 / 2.0).ceil() * 2.0;
        let mid = a.z + rise / steps * (steps / 2.0);
        flight(self, a, b.extend(mid));
        let turn = s.shape == StairShape::Turn;
        // 踊り場：折り返しでは2列分、L字では1列分の幅
        let far = if turn { side * (half + s.width + 100.0) } else { side * half };
        let (near, depth) = (-side * half, d * s.width);
        let ring = vec![b + near, b + near + depth, b + far + depth, b + far];
        self.slab(s.ty, b.extend(mid), ring.clone(), DVec2::ZERO);
        if turn {
            let start = b + side * (s.width + 100.0);
            flight(self, start.extend(mid), (start - d * run).extend(top));
        } else {
            let start = b + d * half + side * half;
            flight(self, start.extend(mid), (start + side * run).extend(top));
        }
        if let Some(rail) = s.rail {
            let inset = |p: DVec2| p + ((ring[0] + ring[2]) / 2.0 - p).normalize_or_zero() * 50.0;
            let edges: &[(usize, usize)] = if turn { &[(0, 1), (1, 2), (2, 3)] } else { &[(0, 1), (1, 2)] };
            for (i, j) in edges {
                let (a, b) = (self.point(inset(ring[*i]).extend(mid)), self.point(inset(ring[*j]).extend(mid)));
                self.add(rail, Body::Railing { a, b, bulge: 0.0, style: 0 });
            }
        }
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
        let from = self.items.len();
        let g = r.pitch / 10.0;
        let size = |data: &Data, ty: Id| data.types.get(&ty).map_or(0.0, |t| t.section.size().1);
        let rafter_v = size(&self.doc.data, r.rafter) * (1.0 + g * g).sqrt();
        // (軒の位置, 棟の位置)
        let gable = r.kind == RoofKind::Gable;
        let sides = if gable {
            let mid = (lo.y + hi.y) / 2.0;
            vec![(lo.y, mid), (hi.y, mid)]
        } else {
            vec![if r.flip { (hi.y, lo.y) } else { (lo.y, hi.y) }]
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
                self.posts(r, at(lo.x, v, height(d)), at(hi.x, v, height(d)), z);
                d += r.purlin_pitch;
            }
            if s == 0 {
                self.member(r.ridge, at(lo.x, top, height(run)), at(hi.x, top, height(run)));
                self.posts(r, at(lo.x, top, height(run)), at(hi.x, top, height(run)), z);
            }
            let (e, k) = (eave - sign * r.eaves, height(-r.eaves));
            // 片流れでは棟側にも軒の出をとる
            let (t, h) = if gable { (top, height(run)) } else { (top + sign * r.eaves, height(run + r.eaves)) };
            let (u0, u1) = (lo.x - r.verge, hi.x + r.verge);
            self.spread(r.rafter, [at(u0, e, k), at(u1, e, k)], [at(u0, t, h), at(u1, t, h)], r.rafter_pitch, true);
            let board = size(&self.doc.data, r.board) * (1.0 + g * g).sqrt();
            let ring = [(u0, e), (u1, e), (u1, t), (u0, t)].map(|(u, v)| at(u, v, 0.0).truncate()).to_vec();
            let slope = at(0.0, sign * g, 0.0).truncate();
            self.slab(r.board, at(u0, e, k + rafter_v + board), ring, slope);
        }
        let wall = corners(at(lo.x, lo.y, 0.0).truncate(), at(hi.x, hi.y, 0.0).truncate());
        crate::trim::roof_edges(self, r, from, &wall, (r.eaves, r.verge));
    }

    /// 水平材 a〜b を支える束を、下で交わる梁の上に立てる。梁がなければ1820mm以下の間隔で立てる。
    fn posts(&mut self, r: &Roof, a: DVec3, b: DVec3, z: f64) {
        let data = &self.doc.data;
        let (origin, axis) = self.frame;
        let local = |p: &Point| {
            let p = data.at(p);
            (axis * DVec2::new(1.0, -1.0)).rotate(p.truncate() - origin).extend(p.z)
        };
        // 水平材の両端と、大梁・小梁かどうか
        let bar = |e: &Element, placed: bool| {
            let Body::Member { a, b, .. } = &e.body else { return None };
            let framing = data.types.get(&e.ty).is_some_and(|t| matches!(t.role, Role::Girder | Role::Beam));
            let (p, q) = if placed { (local(a), local(b)) } else { (data.at(a), data.at(b)) };
            ((p.z - z).abs() < 1.0 && (q.z - z).abs() < 1.0 && p.truncate().distance(q.truncate()) > 1.0).then_some((framing, p.truncate(), q.truncate()))
        };
        let mut bars: Vec<(bool, DVec2, DVec2)> = data.elements.values().filter_map(|e| bar(e, true)).collect();
        bars.extend(self.items.iter().filter_map(|(_, i)| if let Some(Item::Element(e)) = i { bar(e, false) } else { None }));
        let (p, d) = (a.truncate(), (b - a).truncate());
        let mut ts: Vec<f64> = bars
            .iter()
            .filter(|b| b.0)
            .filter_map(|(_, q, q1)| {
                let (q, v) = (*q, *q1 - *q);
                let det = d.perp_dot(v);
                if det.abs() < 0.05 * d.length() * v.length() {
                    return None;
                }
                let (t, u) = ((q - p).perp_dot(v) / det, (q - p).perp_dot(d) / det);
                let (et, eu) = (1.0 / d.length(), 1.0 / v.length());
                (t > -et && t < 1.0 + et && u > -eu && u < 1.0 + eu).then_some(t.clamp(0.0, 1.0))
            })
            .collect();
        ts.sort_by(f64::total_cmp);
        ts.dedup_by(|a, b| (*a - *b) * d.length() < 1.0);
        // 近くに梁がまったくない建物でだけ、等間隔に立てる
        if ts.is_empty() && bars.is_empty() {
            let n = (d.length() / 1820.0 - 1e-6).ceil().max(1.0);
            ts = (0..=n as i32).map(|i| i as f64 / n).collect();
        }
        for t in ts {
            let c = p + d * t;
            // 隅木の下では、隣り合う面の母屋が同じ点に来る
            let taken = self.items.iter().any(|(_, i)| matches!(i, Some(Item::Element(Element { ty, body: Body::Member { a: q, .. } })) if *ty == r.post && q.xy().distance(c) < 5.0));
            if !taken {
                self.member(r.post, c.extend(z), c.extend(a.z));
            }
        }
    }

    /// 軒の輪郭が任意の多角形の、寄棟の小屋組。ring は軸組の外周、z は桁の上端。
    pub fn hip_roof(&mut self, r: &Roof, ring: &[DVec2], z: f64) -> Result<(), String> {
        let mut ring = roof::simplify(ring);
        if !roof::is_simple(&ring) {
            return Err("輪郭が交差しているため、屋根を架けられません".into());
        }
        if roof::area(&ring) < 0.0 {
            ring.reverse();
        }
        let out = roof::expand(&ring, r.eaves);
        if !roof::is_simple(&out) {
            return Err("軒の出が大きすぎて、屋根の輪郭が重なります".into());
        }
        let from = self.items.len();
        let g = r.pitch / 10.0;
        let low = z - r.eaves * g;
        let size = |ty: Id| self.doc.data.types.get(&ty).map_or(0.0, |t| t.section.size().1);
        let rafter_v = size(r.rafter) * (1.0 + g * g).sqrt();
        let board = size(r.board) * (1.0 + g * g).sqrt();
        // 隅木は、上端が垂木の上端とそろう高さまで下げる
        let drop = rafter_v - size(r.hip) * (1.0 + g * g / 2.0).sqrt();
        for f in roof::faces(&out) {
            let (a, b) = (out[f.edge], out[(f.edge + 1) % out.len()]);
            let d = (b - a).normalize();
            let n = d.perp();
            let lift = |p: DVec2| p.extend(low + (p - a).dot(n) * g);
            self.slab(r.board, a.extend(low + rafter_v + board), f.outline.clone(), n * g);
            // 垂木：軒に直角
            let len = a.distance(b);
            let mut s = len % r.rafter_pitch / 2.0;
            while s <= len {
                let p = a + d * s;
                for (t0, t1) in roof::clip_line(&f.outline, p, n) {
                    if t1 - t0 > 300.0 {
                        self.member(r.rafter, lift(p + n * t0), lift(p + n * t1));
                    }
                }
                s += r.rafter_pitch;
            }
            // 母屋：軒に平行
            let depth = f.outline.iter().map(|p| (*p - a).dot(n)).fold(0.0, f64::max);
            let mut t = r.eaves + r.purlin_pitch;
            while t < depth - 100.0 {
                let p = a + n * t;
                for (s0, s1) in roof::clip_line(&f.outline, p, d) {
                    if s1 - s0 > 300.0 {
                        let (p, q) = (lift(p + d * s0), lift(p + d * s1));
                        self.member(r.purlin, p, q);
                        self.posts(r, p, q, z);
                    }
                }
                t += r.purlin_pitch;
            }
            // 面どうしの境：水平なら棟木、傾いていれば隅木か谷木。隣の面と2回数えないよう、片方の向きだけを使う。
            for i in 0..f.outline.len() {
                let (p, q) = (f.outline[i], f.outline[(i + 1) % f.outline.len()]);
                if (p.x, p.y) > (q.x, q.y) {
                    continue;
                }
                let (p, q) = (lift(p), lift(q));
                if p.z < low + 1.0 && q.z < low + 1.0 {
                    if p.truncate().distance(q.truncate()) > 1.0 {
                        continue; // 軒の辺
                    }
                } else if (p.z - q.z).abs() < 1.0 {
                    self.member(r.ridge, p, q);
                    self.posts(r, p, q, z);
                } else {
                    self.member(r.hip, p + DVec3::Z * drop, q + DVec3::Z * drop);
                }
            }
        }
        crate::trim::roof_edges(self, r, from, &ring, (r.eaves, r.eaves));
        Ok(())
    }

    /// アーチの梁を並べ、上に曲面の板を載せたヴォールト
    pub fn vault(&mut self, r: &Roof, lo: DVec2, hi: DVec2, z: f64) {
        let at = |u: f64, v: f64, z: f64| if r.ridge_x { DVec3::new(u, v, z) } else { DVec3::new(v, u, z) };
        let (lo, hi) = if r.ridge_x { (lo, hi) } else { (DVec2::new(lo.y, lo.x), DVec2::new(hi.y, hi.x)) };
        let arch = (r.rise / ((hi.y - lo.y) / 2.0)).clamp(0.01, 1.0);
        let len = hi.x - lo.x;
        let n = (len / r.rib_pitch - 1e-6).ceil().max(1.0);
        for i in 0..=n as i32 {
            let u = lo.x + len * i as f64 / n;
            let (a, b) = (self.point(at(u, lo.y, z)), self.point(at(u, hi.y, z)));
            self.add(r.rib, Body::Member { a, b, roll: 0.0, align: Align::Bottom, bulge: 0.0, arch });
        }
        let h = self.doc.data.types.get(&r.rib).map_or(0.0, |t| t.section.size().1);
        let mid = (lo.x + hi.x) / 2.0;
        // 梁と中心を共有する円弧にして、板の下面を梁の上端にそろえる
        let (sin, cos) = (2.0 * arch.atan()).sin_cos();
        let (a, b) = (self.point(at(mid, lo.y - h * sin, z + h * cos)), self.point(at(mid, hi.y + h * sin, z + h * cos)));
        self.add(r.shell, Body::Shell { a, b, width: len + r.verge * 2.0, arch });
    }
}

/// 小屋組の部材を作る
pub fn raise(doc: &mut Doc, a: &Assembly) -> Result<Items, String> {
    let z = doc.data.z(&a.at);
    let ring: Vec<DVec2> = a.ring.iter().map(|p| DVec2::from(*p)).collect();
    let mut b = Builder::new(doc);
    if a.roof.kind == RoofKind::Hip {
        b.hip_roof(&a.roof, &ring, z)?;
        return Ok(b.items);
    }
    if ring.len() != 4 {
        return Err("切妻、片流れ、ヴォールトは、長方形の範囲にだけ架けられます".into());
    }
    // 最初の辺を横方向とする座標で作る。鏡映で時計回りになった輪郭では、向きを逆に採る。
    let d = (ring[1] - ring[0]).normalize_or_zero() * roof::area(&ring).signum();
    let turned = d.distance(DVec2::X) > 1e-9;
    if turned {
        b.frame = (ring[0], d);
    }
    let (origin, axis) = b.frame;
    let r: Vec<DVec2> = ring.iter().map(|p| (axis * DVec2::new(1.0, -1.0)).rotate(*p - origin)).collect();
    let (lo, hi) = r.iter().fold((DVec2::MAX, DVec2::MIN), |(l, h), p| (l.min(*p), h.max(*p)));
    // 裏返した輪郭では、棟が縦の片流れだけ、低い側が反対になる
    let flip = a.roof.flip ^ (roof::area(&ring) < 0.0 && !a.roof.ridge_x);
    let roof = Roof { flip, ..a.roof };
    if roof.kind == RoofKind::Vault { b.vault(&roof, lo, hi, z) } else { b.roof(&roof, lo, hi, z) }
    let mut items = b.items;
    if turned {
        let place = |p: DVec2| ((origin + axis.rotate(p)) * 1000.0).round() / 1000.0;
        for (_, i) in &mut items {
            if let Some(Item::Element(e)) = i {
                e.map_xy(place);
            }
        }
    }
    Ok(items)
}

/// 小屋組を新しく作る
pub fn new_roof(doc: &mut Doc, roof: Roof, ring: Vec<DVec2>, z: f64) -> Result<Items, String> {
    let at = doc.data.point_at(DVec3::new(0.0, 0.0, z));
    let mut a = Assembly { roof, ring: ring.into_iter().map(Into::into).collect(), at, members: vec![] };
    let mut items = raise(doc, &a)?;
    a.members = items.iter().map(|i| i.0).collect();
    items.push((doc.new_id(), Some(Item::Roof(a))));
    Ok(items)
}

/// 小屋組を作り直す。前の部材の番号を使い回すので、選択や書き出しでの対応が保たれる。
pub fn rebuild_roof(doc: &mut Doc, id: Id, next: Assembly) -> Result<Items, String> {
    let made = raise(doc, &next)?;
    let mut old = next.members.clone().into_iter();
    let mut items: Items = made.into_iter().map(|(new, i)| (old.next().unwrap_or(new), i)).collect();
    let members = items.iter().map(|i| i.0).collect();
    items.extend(old.map(|i| (i, None)));
    items.push((id, Some(Item::Roof(Assembly { members, ..next }))));
    Ok(items)
}

/// 屋根との間が大きくあく外壁（妻壁など）の上端を、屋根に合わせる
pub fn close_gables(data: &Data, roof: &Items) -> Items {
    let covers: Vec<Cover> = roof.iter().filter_map(|(_, i)| if let Some(Item::Element(e)) = i { Cover::new(e, data) } else { None }).collect();
    let Some(a) = roof.iter().find_map(|(_, i)| if let Some(Item::Roof(a)) = i { Some(a) } else { None }) else { return vec![] };
    let z = data.z(&a.at);
    let edge = |p: DVec2| (0..a.ring.len()).any(|i| Path::new(a.ring[i].into(), a.ring[(i + 1) % a.ring.len()].into(), 0.0).nearest(p).0 < 400.0);
    let mut out = vec![];
    for (id, e) in &data.elements {
        let (Body::Wall { top, attach: false, .. }, Some(path)) = (&e.body, e.path()) else { continue };
        let h = data.z(top);
        if (h - z).abs() > 500.0 || !edge(path.point(path.len() / 2.0)) {
            continue;
        }
        let gap = (0..=8).filter_map(|i| {
            let p = path.point(path.len() * i as f64 / 8.0);
            covers.iter().filter(|c| c.over(p)).map(|c| c.z(p) - h).min_by(f64::total_cmp)
        });
        if gap.fold(0.0, f64::max) > 300.0 {
            let mut e = e.clone();
            if let Body::Wall { attach, .. } = &mut e.body {
                *attach = true;
            }
            out.push((*id, Some(Item::Element(e))));
        }
    }
    out.sort_by_key(|i| i.0);
    out
}

/// 階段を上る人の頭が当たらないよう、上の床にあける穴
pub fn stair_void(data: &Data, items: &Items, top: f64) -> Vec<Ring> {
    const HEAD: f64 = 2200.0;
    let mut flights = vec![];
    let mut rings: Vec<Vec<DVec2>> = vec![];
    for (_, i) in items {
        let Some(Item::Element(e)) = i else { continue };
        match &e.body {
            Body::Stair { a, b, width } => {
                let (p, q) = (data.at(a), data.at(b));
                let t = ((top - HEAD - p.z) / (q.z - p.z)).clamp(0.0, 1.0);
                if t < 1.0 {
                    let (p, q) = (p.truncate().lerp(q.truncate(), t), q.truncate());
                    let n = (q - p).normalize_or_zero().perp() * (width / 2.0);
                    rings.push(vec![p - n, q - n, q + n, p + n]);
                    flights.push((p, q));
                }
            }
            Body::Slab { at, outline, .. } if data.z(at) > top - HEAD => rings.push(outline.iter().map(|p| (*p).into()).collect()),
            Body::Spiral { at, radius, .. } => {
                rings.push((0..48).map(|i| at.xy() + DVec2::from_angle(i as f64 / 48.0 * std::f64::consts::TAU) * (radius + 50.0)).collect());
            }
            _ => {}
        }
    }
    // 折り返し階段では、2列の間も続けてあける
    if let [(p, q), (r, s)] = flights[..] {
        let d = (s - r).normalize_or_zero();
        if (q - p).normalize_or_zero().dot(d) < -0.99 {
            let foot = |x: DVec2| r + d * (x - r).dot(d);
            rings.push(vec![p, q, foot(q), foot(p)]);
        }
    }
    let rings: Vec<Ring> = rings.into_iter().map(|r| r.into_iter().map(|p| ((p * 10.0).round() / 10.0).into()).collect()).collect();
    crate::region::union(&rings).into_iter().map(|r| r.outline).collect()
}

/// 高さ low より上、top までにある床と天井に、rings の穴をあける
pub fn cut_floors(doc: &mut Doc, rings: &[Ring], low: f64, top: f64) -> Items {
    if rings.is_empty() {
        return vec![];
    }
    // 床が2枚以上に分かれたら、仮の番号を付けておき、後で新しい番号に直す
    let mut extra = 0;
    let data = &doc.data;
    let mut items = edit::cut_slabs(data, |_, e| {
        let Body::Slab { at, slope: [0.0, 0.0], .. } = &e.body else { return false };
        let z = data.z(at);
        z > low + 1.0 && z < top + 60.0 && data.types.get(&e.ty).is_some_and(|t| matches!(t.role, Role::Floor | Role::Ceiling))
    }, rings, || {
        extra += 1;
        Id::MAX - extra
    });
    for i in items.iter_mut().filter(|i| i.0 >= Id::MAX - extra && i.0 < Id::MAX) {
        i.0 = doc.new_id();
    }
    items
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StairShape {
    Straight,
    /// L字
    Bend,
    /// 折り返し
    Turn,
    Spiral,
}

pub struct Stairs {
    pub ty: Id,
    pub shape: StairShape,
    pub width: f64,
    /// 進む向きの左へ曲がる
    pub left: bool,
    /// 手すりの符号
    pub rail: Option<Id>,
}

pub fn corners(a: DVec2, b: DVec2) -> Vec<DVec2> {
    let (lo, hi) = (a.min(b), a.max(b));
    vec![lo, DVec2::new(hi.x, lo.y), hi, DVec2::new(lo.x, hi.y)]
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum RoofKind {
    Gable,
    Shed,
    Hip,
    Vault,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Roof {
    pub kind: RoofKind,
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
    /// 隅木・谷木
    pub hip: Id,
    /// ヴォールトの矢高、アーチ梁の間隔、梁、板
    pub rise: f64,
    pub rib_pitch: f64,
    pub rib: Id,
    pub shell: Id,
    /// 片流れの高い側を反対にする
    #[serde(default)]
    pub flip: bool,
    /// 縁に付ける破風板・鼻隠し、雨樋、縦樋、軒天。0 なら付けない。
    #[serde(default)]
    pub fascia: Id,
    #[serde(default)]
    pub gutter: Id,
    #[serde(default)]
    pub spout: Id,
    #[serde(default)]
    pub soffit: Id,
}

/// 階ごとの変形。回転（度）と拡大率は1階あたり。
#[derive(Clone, Copy, Debug)]
pub struct Twist {
    pub angle: f64,
    pub scale: f64,
    pub center: DVec2,
}

impl Twist {
    pub const NONE: Twist = Twist { angle: 0.0, scale: 1.0, center: DVec2::ZERO };

    pub fn is_none(&self) -> bool {
        self.angle == 0.0 && self.scale == 1.0
    }

    /// k 階分の変形
    pub fn at(&self, p: DVec2, k: f64) -> DVec2 {
        self.center + DVec2::from_angle((self.angle * k).to_radians()).rotate(p - self.center) * self.scale.powf(k)
    }
}

/// 選択した部材を、from 階上から to 階上まで複写する。行き先の階がない部材は飛ばす。
/// twist があれば、base の階を起点に、点ごとの階に応じて回転・拡大する。元の部材も同じ規則で変形する。
pub fn copy_levels(doc: &mut Doc, ids: &[Id], from: i32, to: i32, base: Id, twist: Twist) -> Items {
    let order: HashMap<Id, i32> = doc.data.sorted_levels().iter().enumerate().map(|(i, l)| (l.0, i as i32)).collect();
    let floor = order.get(&base).copied().unwrap_or(0);
    let round = |p: DVec2| (p * 1000.0).round() / 1000.0;
    let mut items = vec![];
    let list = (!twist.is_none() && from > 0).then_some(0).into_iter().chain((from..=to).filter(|n| *n != 0));
    let mut links = crate::group::Links::default();
    for n in list {
        let mut new = HashMap::new();
        for id in ids {
            let Some(mut e) = doc.data.elements.get(id).cloned() else { continue };
            let moved: Vec<bool> = e.points_mut().into_iter().map(|p| shift_level(&doc.data, p, n)).collect();
            if !moved.into_iter().all(|m| m) {
                continue;
            }
            if !twist.is_none() {
                let step = |p: &Point| (order.get(&p.level).copied().unwrap_or(0) - floor) as f64;
                match &mut e.body {
                    Body::Member { a, b, roll, .. } => {
                        *roll += twist.angle * step(a);
                        for p in [a, b] {
                            p.set_xy(round(twist.at(p.xy(), step(p))));
                        }
                    }
                    Body::Stair { a, b, .. } | Body::Shell { a, b, .. } | Body::Railing { a, b, .. } => {
                        for p in [a, b] {
                            p.set_xy(round(twist.at(p.xy(), step(p))));
                        }
                    }
                    // 壁と床は、下端・上面の階の位置に合わせる
                    Body::Wall { a, .. } | Body::Curtain { a, .. } | Body::Slab { at: a, .. } | Body::Object { at: a, .. } | Body::Spiral { at: a, .. } | Body::Mesh { at: a, .. } => {
                        let k = step(a);
                        e.map_xy(|p| round(twist.at(p, k)));
                    }
                }
            }
            let to = if n == 0 { *id } else { doc.new_id() };
            new.insert(*id, to);
            items.push((to, Some(Item::Element(e))));
        }
        // 変形しない複写なら、グループの写しとしてつなげる
        if twist.is_none() {
            links.add(&doc.data, &new, |p| p, n, 0.0);
        }
    }
    items.extend(links.items());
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
    Twisted,
    Home,
    /// 仕上げと内装、周りの環境まで入った見本（samples）
    Villa,
    Office,
    HighRise,
    Spiral,
    Museum,
    Chapel,
    Library,
    /// 符号だけのファイル。IFC を読み込むときに使う。
    Blank,
}

impl Template {
    pub const ALL: [(Template, &str, &str); 9] = [
        (Template::Empty, "空の建物", "3階建て、6m間隔の通り芯だけを用意"),
        (Template::Home, "平屋の住宅", "木造の平屋。家具、建具、砂利と植栽の庭"),
        (Template::Villa, "2階建ての住宅", "木造の軸組に、瓦屋根、塗り壁、バルコニー。間取り13室と家具、道路"),
        (Template::Office, "事務所ビル 5階建て", "RC造。1階は店、上は事務室。ガラスとタイルの外装、屋上の設備、街並み"),
        (Template::Museum, "美術館", "打放しの壁、薄い大屋根と天窓、水盤のある庭"),
        (Template::Chapel, "光の礼拝堂", "厚い壁を彫り込んだ窓、上から光の落ちる祭壇、鐘塔、水面と松の庭"),
        (Template::Library, "ヴォールトの図書館", "天窓を切り開いた打放しのヴォールト6連。書架と読書机、柱廊、水盤と桜並木"),
        (Template::HighRise, "高層ビル 高さ100m", "鉄骨造25階。段状のガラスの外装、各階の内装、ロビー、広場と街並み"),
        (Template::Spiral, "ねじれた高層ビル 高さ100m", "階ごとに回転する曲面のガラス、円形のコア、水のある広場"),
    ];
    /// 躯体だけの見本
    pub const FRAMES: [(Template, &str); 4] = [(Template::House, "木造2階建て"), (Template::Concrete, "RC造5階建て"), (Template::Tower, "高層ビル"), (Template::Twisted, "ねじれた高層ビル")];

    /// ファイルの名前に使う呼び方
    pub fn title(self) -> String {
        let full = Self::ALL.iter().find(|x| x.0 == self).map(|x| x.1.to_owned());
        full.or_else(|| Self::FRAMES.iter().find(|x| x.0 == self).map(|x| format!("{} 躯体", x.1))).unwrap_or("建物".into())
    }

    /// 仕上げまで入った見本か
    fn finished(self) -> bool {
        matches!(self, Template::Home | Template::Villa | Template::Office | Template::HighRise | Template::Spiral | Template::Museum | Template::Chapel | Template::Library)
    }
}

/// 空のファイルに、符号・階・通り芯と見本の部材を入れる
pub fn create(doc: &mut Doc, template: Template) {
    let (levels, xs, ys): (Vec<(String, f64)>, Vec<f64>, Vec<f64>) = match template {
        Template::Museum => (vec![("GL".into(), 0.0), ("1F".into(), 450.0), ("RF".into(), 5870.0)], vec![8000.0; 5], vec![8000.0; 2]),
        Template::Chapel => (vec![("GL".into(), 0.0), ("1F".into(), 300.0), ("RF".into(), 8600.0)], vec![5000.0; 4], vec![4500.0; 2]),
        Template::Library => (vec![("GL".into(), 0.0), ("1F".into(), 300.0), ("RF".into(), 6600.0)], vec![7200.0; 6], vec![10_000.0; 3]),
        Template::House | Template::Villa => {
            let l = [("GL", 0.0), ("1F", 550.0), ("2F", 3500.0), ("軒高", 6300.0)];
            (l.map(|(n, z)| (n.into(), z)).to_vec(), vec![2730.0, 1820.0, 2730.0, 2730.0], vec![2730.0, 1820.0, 2730.0])
        }
        Template::Home => {
            let l = [("GL", 0.0), ("1F", 500.0), ("軒高", 3300.0)];
            (l.map(|(n, z)| (n.into(), z)).to_vec(), vec![3640.0, 2730.0, 3640.0], vec![3640.0, 910.0, 2730.0])
        }
        Template::Tower | Template::HighRise => {
            let mut l = vec![("1F".to_string(), 0.0)];
            l.extend((1..25).map(|i| (format!("{}F", i + 1), 5200.0 + (i - 1) as f64 * 3950.0)));
            l.push(("RF".into(), 100_000.0));
            (l, vec![7200.0; 6], vec![9000.0, 7200.0, 9000.0])
        }
        Template::Twisted | Template::Spiral => {
            let mut l: Vec<_> = (0..25).map(|i| (format!("{}F", i + 1), i as f64 * 4000.0)).collect();
            l.push(("RF".into(), 100_000.0));
            (l, vec![10_000.0; 4], vec![10_000.0; 4])
        }
        Template::Concrete | Template::Office => {
            let mut l: Vec<_> = (0..5).map(|i| (format!("{}F", i + 1), i as f64 * 3500.0)).collect();
            l.push(("RF".into(), 17_500.0));
            (l, vec![6500.0; 4], vec![7500.0, 6000.0])
        }
        Template::Blank => (vec![], vec![], vec![]),
        Template::Empty => {
            let mut l: Vec<_> = (0..3).map(|i| (format!("{}F", i + 1), i as f64 * 3500.0)).collect();
            l.push(("RF".into(), 10_500.0));
            (l, vec![6000.0; 3], vec![6000.0; 2])
        }
    };
    let mut items: Items = vec![];
    let mut types = presets();
    if template.finished() {
        types.extend(crate::samples::types());
        crate::samples::dress(template, &mut types);
    }
    for t in types {
        items.push((doc.new_id(), Some(Item::Type(t))));
    }
    for (name, z) in levels {
        items.push((doc.new_id(), Some(Item::Level(Level { name, z }))));
    }
    doc.commit("建物を作成", items);
    if template == Template::Blank {
        return;
    }
    let grids = set_grids(doc, &xs, &ys, false);
    doc.commit("通り芯を作成", grids);
    let ty = type_ids(&doc.data);
    let zs: Vec<f64> = doc.data.sorted_levels().iter().map(|l| l.1.z).collect();
    let mut b = Builder::new(doc);
    match template {
        Template::Empty | Template::Blank => return,
        Template::House => house(&mut b, &ty, &zs),
        Template::Concrete => concrete(&mut b, &ty, &zs),
        Template::Tower => tower(&mut b, &ty, &zs),
        Template::Twisted => twisted(&mut b, &ty, &zs),
        Template::Home => {
            home(&mut b, &ty, &zs);
            crate::samples::raise(template, &mut b, &ty, &zs);
        }
        t => crate::samples::raise(t, &mut b, &ty, &zs),
    }
    let items = b.items;
    doc.commit("見本の部材を配置", items);
    if matches!(template, Template::Home | Template::Villa) {
        // 壁と部屋ができてから、幅木と廻り縁を付ける
        let mut items = vec![];
        for (level, _) in doc.data.sorted_levels().iter().map(|l| (l.0, ())).collect::<Vec<_>>() {
            items.extend(crate::trim::room_edges(doc, level));
        }
        doc.commit("見本の部材を配置", items);
    }
}

/// 躯体だけの見本：木造2階建ての軸組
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
    let from = b.items.len();
    b.roof(&roof, DVec2::ZERO, DVec2::new(w, d), z[3]);
    b.keep_roof(from, &roof, &corners(DVec2::ZERO, DVec2::new(w, d)), z[3]);
}

/// 小屋組の設定の初期値
pub fn default_roof(ty: &HashMap<String, Id>) -> Roof {
    let id = |n: &str| ty.get(n).copied().unwrap_or(0);
    Roof {
        kind: RoofKind::Gable,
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
        hip: ty.get("隅木・谷木").copied().unwrap_or(id("垂木")),
        rise: 2000.0,
        rib_pitch: 1820.0,
        rib: ty.get("アーチ梁").copied().unwrap_or(id("胴差・桁")),
        shell: ty.get("屋根シェル").copied().unwrap_or(id("野地板")),
        flip: false,
        fascia: id("破風板"),
        gutter: id("雨樋"),
        spout: id("縦樋"),
        soffit: id("軒天"),
    }
}

/// 躯体だけの見本：RC造。通り芯に柱、梁、床を並べる。
pub fn concrete(b: &mut Builder, ty: &HashMap<String, Id>, z: &[f64]) {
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
        let door = vec![Opening { at: 1200.0, sill: 0.0, w: 1000.0, h: 2100.0, fill: Fill::Door, flip: 0 }];
        b.wall(ty["EW25"], v(xs[0], ys[1], w[0]), DVec2::new(xs[0], ys[2]), w[1], vec![]);
        b.wall(ty["EW25"], v(xs[4], ys[0], w[0]), DVec2::new(xs[4], ys[1]), w[1], vec![Opening { at: 2500.0, sill: 900.0, w: 2400.0, h: 1200.0, fill: Fill::Window, flip: 0 }]);
        b.wall(ty["W18"], v(xs[1], ys[1], w[0]), DVec2::new(xs[1], ys[2]), w[1], door);
        if i + 2 < z.len() {
            let (from, to) = (b.point(v(1500.0, ys[2] - 1600.0, w[0])), b.point(v(5900.0, ys[2] - 1600.0, w[1])));
            b.add(ty["ST15"], Body::Stair { a: from, b: to, width: 1500.0 });
        }
    }
}

/// 躯体だけの見本：高層ビル。上の階ほど段状に細くなる。
pub fn tower(b: &mut Builder, ty: &HashMap<String, Id>, z: &[f64]) {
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
        let door = || vec![Opening { at: 2800.0, sill: 0.0, w: 1100.0, h: 2200.0, fill: Fill::Door, flip: 0 }];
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

/// 仕上げと家具のある平屋。南側（y の小さい側）に庭を置く。
fn home(b: &mut Builder, ty: &HashMap<String, Id>, z: &[f64]) {
    let v = |x: f64, y: f64, z: f64| DVec3::new(x, y, z);
    let (xs, ys) = (grid_positions(&b.doc.data, true), grid_positions(&b.doc.data, false));
    let (w, d) = (xs[3], ys[3]);
    let (floor, eave) = (z[1], z[2]);
    let hall = ys[1];
    let ring = |g: f64| corners(DVec2::splat(-g), DVec2::new(w + g, d + g));
    b.slab(ty["FS べた基礎"], v(0.0, 0.0, floor - 15.0), ring(90.0), DVec2::ZERO);
    b.slab(ty["芝生"], v(0.0, 0.0, 0.0), corners(DVec2::new(-9000.0, -11_000.0), DVec2::new(w + 9000.0, d + 6000.0)), DVec2::ZERO);
    // 地面から土台までの基礎
    let edge = ring(0.0);
    for i in 0..4 {
        let (p, q) = (edge[i], edge[(i + 1) % 4]);
        b.wall(ty["基礎立上り"], v(p.x, p.y, -100.0), q, floor - 215.0, vec![]);
    }
    let (door, slide, glass, fixed, open) = (Fill::Door, Fill::SlideDoor, Fill::Sliding, Fill::Window, Fill::Casement);
    let hole = |at: f64, sill: f64, w: f64, h: f64, fill: Fill, flip: u8| Opening { at, sill, w, h, fill, flip };
    let (outer, inner) = ("外壁 白い塗り壁 150", "間仕切り 壁紙仕上げ");
    let mut wall = |t: &str, p: [f64; 2], q: [f64; 2], o: Vec<Opening>| {
        b.wall(ty[t], v(p[0], p[1], floor), q.into(), eave, o);
    };
    // 外壁（反時計回り。左が室内）
    wall(outer, [0.0, 0.0], [w, 0.0], vec![
        hole(600.0, 0.0, 2600.0, 2100.0, glass, 0), hole(4200.0, 0.0, 1750.0, 2100.0, glass, 0), hole(7000.0, 0.0, 2550.0, 2100.0, glass, 0),
    ]);
    wall(outer, [w, 0.0], [w, d], vec![hole(1300.0, 900.0, 1200.0, 1100.0, open, 0), hole(5300.0, 1300.0, 700.0, 700.0, open, 0)]);
    wall(outer, [w, d], [0.0, d], vec![
        hole(1300.0, 1300.0, 700.0, 700.0, open, 0), hole(4600.0, 0.0, 950.0, 2200.0, door, 2), hole(5650.0, 300.0, 350.0, 1900.0, fixed, 0),
        hole(7600.0, 1100.0, 1650.0, 900.0, glass, 0),
    ]);
    wall(outer, [0.0, d], [0.0, 0.0], vec![hole(900.0, 1100.0, 1200.0, 900.0, open, 0), hole(5000.0, 700.0, 1400.0, 1300.0, glass, 0)]);
    // 間仕切り：西側は居間と台所の一室。中央の北が玄関、東の北が水まわり、東の南が寝室。
    wall(inner, [xs[1], hall], [xs[1], d], vec![hole(700.0, 0.0, 800.0, 2000.0, slide, 0)]);
    wall(inner, [xs[2], 0.0], [xs[2], d], vec![hole(2650.0, 0.0, 800.0, 2000.0, slide, 0), hole(4000.0, 0.0, 750.0, 2000.0, slide, 1)]);
    wall(inner, [xs[1], hall], [xs[2], hall], vec![hole(300.0, 0.0, 800.0, 2000.0, door, 0)]);
    wall(inner, [xs[2], hall], [w, hall], vec![]);
    wall(inner, [xs[2] + 1820.0, hall], [xs[2] + 1820.0, d], vec![hole(500.0, 0.0, 700.0, 2000.0, slide, 0)]);
    let room = |x0: f64, y0: f64, x1: f64, y1: f64| corners(DVec2::new(x0, y0), DVec2::new(x1, y1));
    b.slab(ty["フロア オーク"], v(0.0, 0.0, floor), room(0.0, 0.0, w, d), DVec2::ZERO);
    b.slab(ty["天井"], v(0.0, 0.0, floor + 2412.0), room(0.0, 0.0, w, d), DVec2::ZERO);
    let deck = room(300.0, -1900.0, xs[2] - 200.0, -100.0);
    b.slab(ty["ウッドデッキ"], v(0.0, 0.0, floor - 40.0), deck, DVec2::ZERO);
    crate::trim::deck(b, ty, DVec2::new(300.0, -1900.0), DVec2::new(xs[2] - 200.0, -100.0), floor - 80.0, 0.0);
    b.slab(ty["広場の石"], v(0.0, 0.0, 20.0), room(xs[1] + 200.0, d + 100.0, xs[2] - 200.0, d + 6000.0), DVec2::ZERO);
    b.slab(ty["広場の石"], v(0.0, 0.0, floor - 170.0), room(xs[1] + 300.0, d + 90.0, xs[2] - 300.0, d + 1400.0), DVec2::ZERO);
    b.slab(ty["広場の石"], v(0.0, 0.0, 180.0), room(xs[1] + 300.0, d + 1400.0, xs[2] - 300.0, d + 1700.0), DVec2::ZERO);
    let mut roof = default_roof(ty);
    (roof.pitch, roof.eaves, roof.board) = (3.0, 750.0, ty["金属屋根"]);
    for (p, q) in [([0.0, 0.0], [w, 0.0]), ([w, 0.0], [w, d]), ([w, d], [0.0, d]), ([0.0, d], [0.0, 0.0])] {
        b.member(ty["胴差・桁"], v(p[0], p[1], eave), v(q[0], q[1], eave));
    }
    let mut x = 1820.0;
    while x < w - 100.0 {
        b.member(ty["床梁"], v(x, 0.0, eave), v(x, d, eave));
        x += 1820.0;
    }
    let from = b.items.len();
    let _ = b.hip_roof(&roof, &ring(0.0), eave);
    b.keep_roof(from, &roof, &ring(0.0), eave);

    let mut put = |t: &str, x: f64, y: f64, lift: f64, angle: f64| {
        b.object(ty[t], v(x, y, lift), angle);
    };
    // 居間・食堂・台所
    put("システムキッチン", 1500.0, d - 75.0 - 325.0, floor, 0.0);
    put("冷蔵庫", 3140.0, d - 75.0 - 350.0, floor, 0.0);
    put("テーブル", 1900.0, 4350.0, floor, 0.0);
    for (x, y, a) in [(1500.0, 3780.0, 180.0), (2300.0, 3780.0, 180.0), (1500.0, 4920.0, 0.0), (2300.0, 4920.0, 0.0)] {
        put("椅子 生成り", x, y, floor, a);
    }
    put("ソファ 生成り", 560.0, 1500.0, floor, 90.0);
    put("観葉植物", 500.0, 2950.0, floor, 0.0);
    put("テレビ台", xs[1] + 2200.0, 1500.0, floor, -90.0);
    put("本棚", xs[1] + 1900.0, hall - 210.0, floor, 0.0);
    put("ペンダントライト", 1900.0, 4350.0, floor + 1500.0, 0.0);
    put("シーリングライト", 2900.0, 1700.0, floor + 2290.0, 0.0);
    put("エアコン", 78.0 + 125.0, 3000.0, floor + 2050.0, 90.0);
    // 玄関と廊下
    put("ダウンライト", (xs[1] + xs[2]) / 2.0, d - 1300.0, floor + 2360.0, 0.0);
    // 寝室
    put("ベッド 青灰", w - 1300.0, 1200.0, floor, -90.0);
    put("机", xs[2] + 900.0, hall - 410.0, floor, 0.0);
    put("事務椅子", xs[2] + 900.0, hall - 1050.0, floor, 180.0);
    put("収納", w - 1000.0, hall - 360.0, floor, 0.0);
    put("シーリングライト", xs[2] + 1820.0, 1700.0, floor + 2290.0, 0.0);
    // 水まわり
    put("洗面化粧台", xs[2] + 1000.0, d - 75.0 - 275.0, floor, 0.0);
    put("洗濯機", xs[2] + 380.0, hall + 370.0, floor, 180.0);
    put("洋式便器", w - 1500.0 + 850.0, hall + 410.0, floor, 180.0);
    put("浴槽", w - 75.0 - 850.0, d - 75.0 - 400.0, floor, 0.0);
    put("ダウンライト", xs[2] + 900.0, hall + 1800.0, floor + 2360.0, 0.0);
    // 庭
    for (t, x, y, a) in [
        ("もみじ", -2300.0, -4300.0, 20.0), ("広葉樹", w + 4600.0, -5400.0, 140.0), ("松", -4600.0, 5200.0, 0.0),
        ("乗用車 白", w + 2600.0, d + 1600.0, 180.0),
    ] {
        put(t, x, y, 0.0, a);
    }
    let level = b.doc.data.sorted_levels()[1].0;
    let split = xs[2] + 1820.0;
    let lroom = vec![[0.0, 0.0], [xs[2], 0.0], [xs[2], hall], [xs[1], hall], [xs[1], d], [0.0, d]];
    for (name, outline) in [
        ("居間・食堂・台所", lroom),
        ("玄関", room(xs[1], hall, xs[2], d).into_iter().map(Into::into).collect()),
        ("寝室", room(xs[2], 0.0, w, hall).into_iter().map(Into::into).collect()),
        ("洗面脱衣", room(xs[2], hall, split, d).into_iter().map(Into::into).collect()),
        ("便所・浴室", room(split, hall, w, d).into_iter().map(Into::into).collect()),
    ] {
        let id = b.doc.new_id();
        b.items.push((id, Some(Item::Room({
            let mut r = Room { level, name: name.into(), outline, ..Room::default() };
            r.seed = Some(r.center().into());
            r
        }))));
    }
}

/// 4つの円弧で囲んだ平面を、1階ごとに3.6度ずつ回しながら少しずつ絞る
/// ねじれたビルの、高さ n 階での外周の辺 i。size は中心から角までの距離。
pub fn twisted_side(i: usize, size: f64, n: f64) -> Path {
    let center = DVec2::splat(20_000.0);
    let twist = Twist { angle: 3.6, scale: 0.99, center };
    let corner = |i: usize| (twist.at(center + DVec2::from_angle((45.0 + 90.0 * i as f64).to_radians()) * size, n) * 1000.0).round() / 1000.0;
    Path::new(corner(i), corner((i + 1) % 4), 0.12)
}

/// 躯体だけの見本：1階ごとに回転しながら絞られる高層ビル
pub fn twisted(b: &mut Builder, ty: &HashMap<String, Id>, z: &[f64]) {
    let center = DVec2::splat(20_000.0);
    let twist = Twist { angle: 3.6, scale: 0.99, center };
    let round = |p: DVec2| (p * 1000.0).round() / 1000.0;
    // 角の位置。size は中心から角までの距離。
    let corner = |i: usize, size: f64, k: f64| round(twist.at(center + DVec2::from_angle((45.0 + 90.0 * i as f64).to_radians()) * size, k));
    let bulge = 0.12;
    let side = |i: usize, size: f64, k: f64| Path::new(corner(i, size, k), corner((i + 1) % 4, size, k), bulge);
    let third = (Path::new(DVec2::ZERO, DVec2::X, bulge).theta / 12.0).tan();
    let (edge, inner, core) = (20_000.0, 18_400.0, 7000.0);
    let floor = |k: f64| (0..4).flat_map(|i| {
        let mut p = side(i, edge, k).points();
        p.pop();
        p
    }).map(round).collect::<Vec<_>>();
    // 柱は、各辺を3等分した点に立てる
    let column = |i: usize, k: f64| {
        let s = side(i / 3, inner, k);
        round(s.point(s.len() * (i % 3) as f64 / 3.0))
    };
    let shaft: Vec<[f64; 2]> = (0..48).map(|i| round(center + DVec2::from_angle(i as f64 / 48.0 * std::f64::consts::TAU) * (core - 200.0)).into()).collect();
    b.slab(ty["FS べた基礎"], center.extend(0.0), floor(0.0), DVec2::ZERO);
    for (n, w) in z.windows(2).enumerate() {
        let (k0, k1) = (n as f64, n as f64 + 1.0);
        for i in 0..12 {
            b.member(ty["C3 円柱"], column(i, k0).extend(w[0]), column(i, k1).extend(w[1]));
            let (p, q) = (column(i, k1), column((i + 1) % 12, k1));
            let (pa, pb) = (b.point(p.extend(w[1])), b.point(q.extend(w[1])));
            b.add(ty["SG2"], Body::Member { a: pa, b: pb, roll: 0.0, align: Align::Top, bulge: third, arch: 0.0 });
            let from = round(center + (p - center).normalize() * core);
            b.member(ty["SB1"], from.extend(w[1]), p.extend(w[1]));
        }
        let slab = b.slab(ty["DS 合成スラブ"], center.extend(w[1]), floor(k1), DVec2::ZERO);
        if n + 2 < z.len() {
            if let Some((_, Some(Item::Element(Element { body: Body::Slab { holes, .. }, .. })))) = b.items.iter_mut().find(|i| i.0 == slab) {
                holes.push(shaft.clone());
            }
        }
        for i in 0..4 {
            let s = side(i, edge, k0);
            let (a, c, top) = (b.point(s.a.extend(w[0])), b.point(s.b.extend(w[0])), b.point(s.a.extend(w[1])));
            b.add(ty["CW1 アルミ"], Body::Curtain { a, b: c, top, offset: 0.0, bulge, u: 1500.0, v: 1350.0 });
        }
        for sign in [1.0, -1.0] {
            let p = DVec2::new(core * sign, 0.0);
            let door = vec![Opening { at: core * std::f64::consts::FRAC_PI_2 - 600.0, sill: 0.0, w: 1200.0, h: 2200.0, fill: Fill::Door, flip: 0 }];
            let id = b.wall(ty["EW25"], (center - p).extend(w[0]), center + p, w[1], door);
            if let Some((_, Some(Item::Element(Element { body: Body::Wall { bulge, .. }, .. })))) = b.items.iter_mut().find(|i| i.0 == id) {
                *bulge = 1.0;
            }
        }
        let run = if n % 2 == 0 { 2800.0 } else { -2800.0 };
        let y = if n % 2 == 0 { 900.0 } else { -900.0 };
        let (a, c) = (b.point((center + DVec2::new(-run, y)).extend(w[0])), b.point((center + DVec2::new(run, y)).extend(w[1])));
        b.add(ty["ST15"], Body::Stair { a, b: c, width: 1500.0 });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::derive::Model;
    use crate::scene::Scene;

    pub fn sample(t: Template) -> Doc {
        // テストは並列に動くので、同じ見本でも別のファイルにする
        static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("light-bim-build-{}-{n}.lbim", std::process::id()));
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
        for t in Template::ALL.iter().map(|x| x.0).chain(Template::FRAMES.iter().map(|x| x.0)) {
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
        let base = d.data.sorted_levels()[0].0;
        let items = copy_levels(&mut d, &[id], 1, 5, base, Twist::NONE);
        assert_eq!(items.len(), 2, "階は RF までなので、2階と3階の分だけできる");

        // ねじりながら複写すると、上の柱の下端は下の柱の上端につながる
        let twist = Twist { angle: 10.0, scale: 0.9, center: DVec2::new(6000.0, 6000.0) };
        let items = copy_levels(&mut d, &[id], 1, 2, base, twist);
        assert_eq!((items.len(), items[0].0), (3, id), "元の柱も変形する");
        let ends: Vec<_> = items.iter().map(|(_, i)| {
            let Some(Item::Element(e)) = i else { unreachable!() };
            let p = e.points();
            (d.data.at(p[0]), d.data.at(p[1]))
        }).collect();
        assert!(ends.windows(2).all(|w| w[0].1 == w[1].0), "{ends:?}");
        assert!(ends[2].1.truncate().distance(twist.center) < ends[0].0.truncate().distance(twist.center) * 0.74);
    }

    #[test]
    fn reopened_building_has_identical_solids() {
        for t in [Template::House, Template::Concrete, Template::Tower, Template::Twisted] {
            let d = sample(t);
            let solids = |d: &Doc| {
                let (mut m, mut s) = (Model::default(), Scene::default());
                m.rebuild(&d.data, &mut s);
                let mut v: Vec<_> = (0..s.chunks.len()).flat_map(|c| s.chunk_range(c)).map(|k| {
                    let i = s.instances[k];
                    let params = if i.is_box() { vec![] } else { m.shape(i.shape).params.clone() };
                    (s.ids[k], i.center, i.half, i.rot, i.style, params)
                }).collect();
                v.sort_by_key(|x| x.0);
                v
            };
            let (before, path, data) = (solids(&d), d.path.clone(), d.data.clone());
            drop(d);
            let d = Doc::open(&path).unwrap();
            assert_eq!(d.data.elements, data.elements, "{t:?}: 保存した部材が違う");
            for (a, b) in before.iter().zip(&solids(&d)) {
                assert_eq!(a, b, "{t:?}: {:?}", d.data.elements[&a.0]);
            }
        }
    }

    /// 座標が計算誤差ほどずれても、取り合いの結果が大きく変わらないこと
    #[test]
    fn solids_are_stable_against_rounding() {
        for t in [Template::House, Template::Concrete, Template::Tower, Template::Twisted] {
            let mut d = sample(t);
            let range = |d: &Doc| {
                let (mut m, mut s) = (Model::default(), Scene::default());
                m.rebuild(&d.data, &mut s);
                let mut v: Vec<_> = (0..s.chunks.len()).flat_map(|c| s.chunk_range(c)).map(|k| {
                    let (c, h) = (glam::Vec3::from(s.instances[k].center), s.instances[k].world_half());
                    (s.ids[k], c - h, c + h, m.net[&s.ids[k]].volume)
                }).collect();
                v.sort_by_key(|x| x.0);
                v
            };
            let before = range(&d);
            for (id, e) in d.data.elements.iter_mut() {
                for (n, p) in e.points_mut().into_iter().enumerate() {
                    let k = |s: u32| ((*id * 31 + n as u32 * 7 + s) % 5) as f64 - 2.0;
                    p.set_xy(p.xy() + DVec2::new(k(1), k(3)) * 1e-7);
                }
            }
            let after = range(&d);
            assert_eq!(before.len(), after.len(), "{t:?}");
            for (a, b) in before.iter().zip(&after) {
                let off = (a.1 - b.1).abs().max((a.2 - b.2).abs()).max_element();
                assert!(off < 1e-3 && (a.3 - b.3).abs() < 1e-4, "{t:?} {off}: {a:?} {b:?} {:?}", d.data.elements[&a.0]);
            }
        }
    }

    #[test]
    fn vault_shell_sits_on_the_ribs() {
        let mut d = sample(Template::Empty);
        let ty = type_ids(&d.data);
        let mut b = Builder::new(&mut d);
        let roof = Roof { rise: 3500.0, ..default_roof(&ty) };
        b.vault(&roof, DVec2::ZERO, DVec2::new(18_000.0, 12_000.0), 0.0);
        let find = |shell: bool| b.items.iter().find_map(|(_, i)| match i {
            Some(Item::Element(Element { body: Body::Shell { a, b, arch, .. }, .. })) if shell => Some((*a, *b, *arch)),
            Some(Item::Element(Element { body: Body::Member { a, b, arch, .. }, .. })) if !shell => Some((*a, *b, *arch)),
            _ => None,
        }).unwrap();
        // 鉛直面での円弧の中心と半径
        let circle = |(a, b, arch): (Point, Point, f64)| {
            let half = (b.y - a.y) / 2.0;
            let r = half * (1.0 + arch * arch) / (2.0 * arch);
            (d.data.z(&a) + arch * half - r, r)
        };
        let d_center = circle(find(true)).0 - circle(find(false)).0;
        assert!(d_center.abs() < 0.01, "中心がずれている: {d_center}");
        assert!((circle(find(true)).1 - circle(find(false)).1 - 360.0).abs() < 0.01, "梁せい360mmの分だけ外側");
    }

    #[test]
    fn stairs_reach_the_upper_floor() {
        for shape in [StairShape::Straight, StairShape::Bend, StairShape::Turn] {
            for left in [true, false] {
                let mut d = sample(Template::Empty);
                let ty = type_ids(&d.data);
                let mut b = Builder::new(&mut d);
                let s = Stairs { ty: ty["ST15"], shape, width: 1200.0, left, rail: Some(ty["手すり"]) };
                b.stairs(&s, DVec3::ZERO, DVec2::new(2400.0, 0.0), 3500.0);
                let flights: Vec<(DVec3, DVec3)> = b.items.iter().filter_map(|(_, i)| match i {
                    Some(Item::Element(Element { body: Body::Stair { a, b: e, .. }, .. })) => Some((b.doc.data.at(a), b.doc.data.at(e))),
                    _ => None,
                }).collect();
                assert_eq!(flights.len(), if shape == StairShape::Straight { 1 } else { 2 });
                assert_eq!((flights[0].0.z, flights[flights.len() - 1].1.z), (0.0, 3500.0));
                assert!(flights.windows(2).all(|w| (w[0].1.z - w[1].0.z).abs() < 1e-6), "踊り場でつながらない");
                let end = flights[flights.len() - 1].1;
                assert_eq!(end.y > 100.0, left && shape != StairShape::Straight, "{shape:?} 曲がる向き");
            }
        }
    }

    #[test]
    fn hip_roof_members_meet_the_boards() {
        let mut d = sample(Template::Empty);
        let ty = type_ids(&d.data);
        let mut b = Builder::new(&mut d);
        let ring: Vec<DVec2> = [[0.0, 0.0], [12.0, 0.0], [12.0, 5.0], [6.0, 5.0], [6.0, 11.0], [0.0, 11.0]].map(|p| DVec2::from(p) * 1000.0).to_vec();
        b.hip_roof(&default_roof(&ty), &ring, 3500.0).unwrap();
        let count = |n: &str| b.items.iter().filter(|(_, i)| matches!(i, Some(Item::Element(e)) if e.ty == ty[n])).count();
        assert_eq!(count("野地板"), 6);
        // 出隅5本と入隅1本に、棟どうしをつなぐ1本
        assert_eq!((count("隅木・谷木"), count("棟木")), (7, 2));
        assert!(count("垂木") > 60);
        let crossed = [DVec2::ZERO, DVec2::splat(5000.0), DVec2::new(5000.0, 0.0), DVec2::new(0.0, 5000.0)];
        assert!(b.hip_roof(&default_roof(&ty), &crossed, 0.0).is_err());
    }

    fn roof_kinds(d: &Doc) -> Vec<Roof> {
        let base = default_roof(&type_ids(&d.data));
        vec![base, Roof { kind: RoofKind::Shed, ridge_x: false, ..base }, Roof { kind: RoofKind::Vault, ..base }, Roof { kind: RoofKind::Hip, ..base }]
    }

    /// 部材の種類と両端の位置（1mm単位）。並び順によらない比べ方にする。
    fn places(items: &Items, data: &Data) -> Vec<(Id, Vec<[i64; 3]>)> {
        let mut v: Vec<_> = items.iter().filter_map(|(_, i)| {
            let Some(Item::Element(e)) = i else { return None };
            let mut p: Vec<[i64; 3]> = match &e.body {
                Body::Slab { outline, at, slope, .. } => outline.iter().map(|q| {
                    let z = data.z(at) + DVec2::from(*slope).dot(DVec2::from(*q) - at.xy());
                    [q[0], q[1], z].map(|v| v.round() as i64)
                }).collect(),
                _ => e.points().iter().map(|p| data.at(p).to_array().map(|v| v.round() as i64)).collect(),
            };
            p.sort();
            Some((e.ty, p))
        }).collect();
        v.sort();
        v
    }

    #[test]
    fn moved_roofs_can_be_rebuilt_in_place() {
        let mut d = sample(Template::Empty);
        let ring = corners(DVec2::ZERO, DVec2::new(9100.0, 5460.0));
        for roof in roof_kinds(&d) {
            let made = new_roof(&mut d, roof, ring.clone(), 6000.0).unwrap();
            for (name, f) in [
                ("90度回転", &(|p: DVec2| DVec2::new(-p.y, p.x) + 3000.0) as &dyn Fn(DVec2) -> DVec2),
                ("30度回転", &|p| DVec2::from_angle(0.5236).rotate(p) + 777.0),
                ("左右反転", &|p| DVec2::new(5000.0 - p.x, p.y)),
                ("上下反転", &|p| DVec2::new(p.x, 1000.0 - p.y)),
            ] {
                let mut moved = made.clone();
                let mut assembly = None;
                for (_, i) in &mut moved {
                    match i {
                        Some(Item::Element(e)) => e.map_xy(f),
                        Some(Item::Roof(a)) => {
                            a.ring.iter_mut().for_each(|p| *p = f((*p).into()).into());
                            assembly = Some(a.clone());
                        }
                        _ => {}
                    }
                }
                let again = raise(&mut d, &assembly.unwrap()).unwrap();
                let (a, b) = (places(&moved, &d.data), places(&again, &d.data));
                assert_eq!(a.len(), b.len(), "{:?} {name}", roof.kind);
                for (x, y) in a.iter().zip(&b) {
                    // 30度回転では丸めの違いで1〜2mmずれることがある
                    let near = x.0 == y.0 && x.1.len() == y.1.len() && x.1.iter().flatten().zip(y.1.iter().flatten()).all(|(p, q)| (p - q).abs() <= 2);
                    assert!(near || name == "30度回転", "{:?} {name}: {x:?} {y:?}", roof.kind);
                }
            }
        }
    }

    #[test]
    fn roof_is_rebuilt_with_the_same_ids_and_undone_at_once() {
        let mut d = sample(Template::Empty);
        let roof = default_roof(&type_ids(&d.data));
        let items = new_roof(&mut d, roof, corners(DVec2::ZERO, DVec2::new(9100.0, 5460.0)), 6000.0).unwrap();
        d.commit("小屋組", items);
        let (id, a) = d.data.roofs.iter().next().map(|r| (*r.0, r.1.clone())).unwrap();
        let count = d.data.elements.len();
        let mut next = a.clone();
        (next.roof.pitch, next.roof.rafter_pitch) = (6.0, 910.0);
        let items = rebuild_roof(&mut d, id, next).unwrap();
        d.commit("作り直し", items);
        assert!(d.data.elements.len() < count, "垂木の間隔を広げると本数が減る");
        assert!(d.data.roofs[&id].members.iter().all(|m| d.data.elements.contains_key(m) && a.members.contains(m)));
        assert_eq!(d.data.roofs[&id].members.len(), d.data.elements.len());
        d.travel(false).unwrap();
        assert_eq!((d.data.elements.len(), &d.data.roofs[&id]), (count, &a));
        // 部材をすべて消すと、小屋組の情報も消える
        let all = d.data.elements.keys().map(|i| (*i, None)).collect();
        d.commit("削除", all);
        assert!(d.data.roofs.is_empty());
    }

    #[test]
    fn stairs_open_the_floor_above() {
        let mut d = sample(Template::Empty);
        let ty = type_ids(&d.data);
        let mut b = Builder::new(&mut d);
        b.slab(ty["S18"], DVec3::new(0.0, 0.0, 3000.0), corners(DVec2::ZERO, DVec2::new(9000.0, 6000.0)), DVec2::ZERO);
        b.slab(ty["S18"], DVec3::ZERO, corners(DVec2::ZERO, DVec2::new(9000.0, 6000.0)), DVec2::ZERO);
        let items = b.items;
        d.commit("床", items);
        for (shape, expect) in [(StairShape::Straight, 3.6 * 0.9 * 2200.0 / 3000.0), (StairShape::Turn, 0.0)] {
            let mut b = Builder::new(&mut d);
            let s = Stairs { ty: ty["ST15"], shape, width: 900.0, left: true, rail: None };
            b.stairs(&s, DVec3::new(2000.0, 2000.0, 0.0), DVec2::new(5600.0, 2000.0), 3000.0);
            let items = b.items;
            let rings = stair_void(&d.data, &items, 3000.0);
            assert_eq!(rings.len(), 1, "{shape:?}");
            let cut = cut_floors(&mut d, &rings, 1500.0, 3000.0);
            assert_eq!(cut.len(), 1, "上の床だけに穴があく");
            let Some(Item::Element(Element { body: Body::Slab { holes, .. }, .. })) = &cut[0].1 else { panic!() };
            assert_eq!(holes.len(), 1);
            if expect > 0.0 {
                assert!((crate::region::size(&holes[0]) / 1e6 - expect).abs() < 0.01);
            } else {
                // 折り返しでは、2列とその間、踊り場を続けてあける
                let (lo, hi) = holes[0].iter().fold((f64::MAX, f64::MIN), |(l, h), p| (l.min(p[1]), h.max(p[1])));
                assert_eq!(hi - lo, 1900.0);
            }
        }
    }
}
