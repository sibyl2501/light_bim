//! 図面の割り付け：縮尺、通り芯、寸法、符号、図面枠。単位は紙の上の mm で、左下が原点。

use crate::derive::Model;
use crate::doc::{Body, Data, Dim, Id, Material, Role};
use crate::drawing::{Drawing, Eye, draw};
use crate::path::Path;
use crate::tables::Kind;
use glam::{DVec2, DVec3};
use std::collections::HashSet;

/// 図面1枚の種類。長さは mm。
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sheet {
    /// 平面図
    Plan(Id),
    /// 伏図：床を除き、梁と柱の符号を書く
    Framing(Id),
    /// 断面図。along_y なら x = at、そうでなければ y = at の鉛直面で切る。
    Section { along_y: bool, at: f64, depth: f64 },
    /// 立面図（南・東・北・西）
    Elevation(usize),
    /// 表と、そのページ番号
    Table(Kind, usize),
}

pub const SIDES: [&str; 4] = ["南", "東", "北", "西"];

impl Sheet {
    /// 図面の名前
    pub fn title(&self, data: &Data) -> String {
        let level = |id: &Id| data.levels.get(id).map_or(String::new(), |l| l.name.clone());
        match self {
            Sheet::Plan(l) => format!("{} 平面図", level(l)),
            Sheet::Framing(l) => format!("{} 伏図", level(l)),
            Sheet::Section { along_y, at, .. } => {
                let grid = data.grids.values().find(|g| g.along_y == *along_y && (g.pos - at).abs() < 1.0);
                let side = |after: bool| {
                    let list = data.grids.values().filter(|g| g.along_y == *along_y && (g.pos > *at) == after);
                    list.min_by(|a, b| (a.pos - at).abs().total_cmp(&(b.pos - at).abs())).map(|g| g.name.as_str())
                };
                match (grid, side(false), side(true)) {
                    (Some(g), ..) => format!("{} 通り 断面図", g.name),
                    (_, Some(a), Some(b)) => format!("{a}〜{b} 間 断面図"),
                    _ => format!("{} = {at:.0} 断面図", if *along_y { "x" } else { "y" }),
                }
            }
            Sheet::Elevation(i) => format!("{}立面図", SIDES[*i % 4]),
            Sheet::Table(k, 0) => k.title().into(),
            Sheet::Table(k, n) => format!("{}（{}）", k.title(), n + 1),
        }
    }
}

/// 線の種類
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dash {
    Solid,
    /// 一点鎖線
    Chain,
    /// 破線
    Dashed,
}

/// 紙に描くもの
#[derive(Clone, Debug)]
pub enum Prim {
    Line { a: DVec2, b: DVec2, width: f64, dash: Dash },
    /// 偶数回囲まれた部分を白く抜く塗りつぶし。gray は 0 が黒、1 が白。
    Fill { rings: Vec<Vec<DVec2>>, gray: f64, width: f64 },
    Circle { c: DVec2, r: f64, width: f64 },
    /// at を中心に、angle（度）だけ傾けて書く。anchor は横方向の基準（0 左、0.5 中央、1 右）。
    Text { at: DVec2, size: f64, text: String, anchor: f64, angle: f64 },
}

/// 図面1枚分の図形。PDF と DXF の書き出し、画面の下見で共通に使う。座標は紙の左下からの mm。
/// ここまでに位置と線の太さがすべて決まるので、書き出す側は図形を1つずつ変換するだけでよい。
#[derive(Clone, Debug, Default)]
pub struct Page {
    pub size: DVec2,
    pub title: String,
    /// 縮尺の分母
    pub scale: f64,
    pub prims: Vec<Prim>,
    /// 紙の上で、図面の原点が来る位置
    pub shift: DVec2,
    /// 種類の区切り：(最初の要素の番号, 種類の名前)
    pub layers: Vec<(usize, &'static str)>,
}

/// 用紙の大きさ（mm、横置き）
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Paper {
    pub name: &'static str,
    pub w: f64,
    pub h: f64,
}

pub const PAPERS: [Paper; 4] = [
    Paper { name: "A3", w: 420.0, h: 297.0 },
    Paper { name: "A4", w: 297.0, h: 210.0 },
    Paper { name: "A2", w: 594.0, h: 420.0 },
    Paper { name: "A1", w: 841.0, h: 594.0 },
];

/// 自動で縮尺を決めるときの候補（分母）
const SCALES: [f64; 16] =
    [10.0, 20.0, 30.0, 50.0, 60.0, 75.0, 100.0, 150.0, 200.0, 250.0, 300.0, 400.0, 500.0, 600.0, 800.0, 1000.0];

/// 図面の体裁
pub struct Settings {
    pub building: String,
    pub date: String,
    pub paper: Paper,
    /// 縮尺の分母。0 なら紙に入る最も大きい縮尺を選ぶ。
    pub scale: f64,
}

/// 図の外側に、寸法と記号のために空ける幅
const LEFT: f64 = 40.0;
const BOTTOM: f64 = 36.0;
const EDGE: f64 = 14.0;
const FRAME: f64 = 8.0;
const TITLE: f64 = 14.0;

/// 描いている途中の図面。図面の座標（m）を紙の位置に直しながら、図形をためていく。
struct Canvas {
    prims: Vec<Prim>,
    scale: f64,
    /// 紙の上で、図面の原点（m）が来る位置
    shift: DVec2,
    layers: Vec<(usize, &'static str)>,
}

impl Canvas {
    /// 以後に描くものの種類。DXF ではレイヤーの名前になる。
    fn layer(&mut self, name: &'static str) {
        self.layers.push((self.prims.len(), name));
    }
    /// 図面の座標（m）を紙の位置に直す
    fn at(&self, p: DVec2) -> DVec2 {
        p * 1000.0 / self.scale + self.shift
    }
    fn line(&mut self, a: DVec2, b: DVec2, width: f64) {
        self.prims.push(Prim::Line { a, b, width, dash: Dash::Solid });
    }
    fn text(&mut self, at: DVec2, size: f64, text: impl Into<String>, anchor: f64, angle: f64) {
        self.prims.push(Prim::Text { at, size, text: text.into(), anchor, angle });
    }
    /// 紙の上の2点 a, b を、on を通る寸法線に投影して寸法を書く。d は測る向き。
    fn dimension(&mut self, a: DVec2, b: DVec2, on: DVec2, d: DVec2, mm: f64) {
        let foot = |p: DVec2| on + d * (p - on).dot(d);
        let (p, q) = (foot(a), foot(b));
        for (from, to) in [(a, p), (b, q)] {
            let v = (to - from).normalize_or_zero();
            if from.distance(to) > 1.5 {
                self.line(from + v * 1.5, to + v * 1.0, 0.08);
            }
        }
        self.line(p, q, 0.1);
        for c in [p, q] {
            self.prims.push(Prim::Fill { rings: vec![dot(c, 0.45)], gray: 0.0, width: 0.0 });
        }
        // 文字は、図の下か右から読める向きにそろえる
        let mut angle = (q - p).to_angle().to_degrees();
        if angle > 90.5 { angle -= 180.0 } else if angle <= -89.5 { angle += 180.0 }
        let up = DVec2::from_angle((angle + 90.0).to_radians());
        let label = crate::text::number(mm);
        let room = p.distance(q);
        // 狭いときは文字を小さくし、それでも入らなければ寸法線の外へ出す
        let size = (room / (label.len() as f64 * 0.62)).clamp(1.5, 2.6);
        let outside = room < label.len() as f64 * 0.62 * 1.5;
        let at = (p + q) / 2.0 + up * if outside { 3.4 } else { 1.7 };
        // 通り芯などと重なっても読めるように、文字の下を白く抜く
        let (w, h) = (DVec2::from_angle(angle.to_radians()) * label.len() as f64 * 0.3 * size, up * size * 0.5);
        self.prims.push(Prim::Fill { rings: vec![vec![at - w - h, at + w - h, at + w + h, at - w + h]], gray: 1.0, width: 0.0 });
        self.text(at, size, label, 0.5, angle);
    }
}

/// 中心 c、半径 r の円を、12角形で表した輪郭。寸法線の端の黒い点に使う。
fn dot(c: DVec2, r: f64) -> Vec<DVec2> {
    (0..12).map(|i| c + DVec2::from_angle(i as f64 / 12.0 * std::f64::consts::TAU) * r).collect()
}

/// 切り口を塗る濃さ。0 が黒、1 が白。木や板は明るい灰色に、断面の細い鋼材は、見落とさないように濃い灰色にする。
fn gray(m: Material) -> f64 {
    match m {
        Material::Concrete => 0.72,
        Material::Timber => 0.86,
        Material::Steel => 0.15,
        Material::Panel => 0.93,
        Material::Glass => 1.0,
    }
}

/// 表1ページに入る行数。用紙が変わっても、文字の大きさを変えて同じ行数にする。
pub const ROWS: usize = 36;

/// 表のページ。n は何ページ目か。
fn table(data: &Data, model: &Model, kind: Kind, n: usize, set: &Settings, number: (usize, usize)) -> Page {
    let t = kind.table(data, model);
    let paper = DVec2::new(set.paper.w, set.paper.h);
    let mut c = Canvas { prims: vec![], scale: 1.0, shift: DVec2::ZERO, layers: vec![] };
    c.layer("表");
    // k は、A3 の縦 297mm に対する用紙の縦の比。文字と行の高さに掛け、どの用紙にも同じ行数が入るようにする。
    let k = paper.y / 297.0;
    let (x0, x1, y1) = (FRAME + 12.0 * k, paper.x - FRAME - 12.0 * k, paper.y - FRAME - 12.0 * k);
    let row = 6.2 * k;
    c.text(DVec2::new(x0, y1), 5.0 * k, kind.title(), 0.0, 0.0);
    c.text(DVec2::new(x0, y1 - 7.0 * k), 2.4 * k, t.note, 0.0, 0.0);
    let top = y1 - 11.0 * k;
    let total: f64 = t.widths.iter().sum();
    // Rust の文法：scan は、値を持ち越しながら順に変換する。ここでは、それまでの幅の合計 a を持ち越し、列ごとの左端の位置を出す。
    let xs: Vec<f64> = t.widths.iter().scan(0.0, |a, w| { let x = *a; *a += w; Some(x) }).chain([total]).map(|w| x0 + (x1 - x0) * w / total).collect();
    let head: Vec<String> = t.head.iter().map(|h| h.to_string()).collect();
    let rows: Vec<&Vec<String>> = std::iter::once(&head).chain(t.rows.iter().skip(n * ROWS).take(ROWS)).collect();
    let ring = |y: f64| vec![DVec2::new(x0, y), DVec2::new(x1, y), DVec2::new(x1, y - row), DVec2::new(x0, y - row)];
    c.prims.push(Prim::Fill { rings: vec![ring(top)], gray: 0.9, width: 0.0 });
    for (i, r) in rows.iter().enumerate() {
        let y = top - row * i as f64;
        c.line(DVec2::new(x0, y), DVec2::new(x1, y), if i < 2 { 0.3 } else { 0.1 });
        for (j, text) in r.iter().enumerate() {
            // 文字列の幅の見込み。全角を 1、半角を 0.6 と数え、列の幅に収まる文字の大きさを求める。
            let units: f64 = text.chars().map(|c| if c.is_ascii() { 0.6 } else { 1.0 }).sum();
            let size = (3.0 * k).min((xs[j + 1] - xs[j] - 3.0) / units.max(1.0));
            // 数値の列は右にそろえる
            let right = i > 0 && !text.is_empty() && text.chars().all(|c| c.is_ascii_digit() || ".,-".contains(c));
            let (x, anchor) = if right { (xs[j + 1] - 1.5, 1.0) } else { (xs[j] + 1.5, 0.0) };
            c.text(DVec2::new(x, y - row / 2.0), size, text.clone(), anchor, 0.0);
        }
    }
    let bottom = top - row * rows.len() as f64;
    c.line(DVec2::new(x0, bottom), DVec2::new(x1, bottom), 0.3);
    for x in xs {
        c.line(DVec2::new(x, top), DVec2::new(x, bottom), 0.1);
    }
    c.layer("図面枠");
    let title = Sheet::Table(kind, n).title(data);
    frame(&mut c, paper, set, &title, number);
    Page { size: paper, title, scale: 1.0, prims: c.prims, shift: DVec2::ZERO, layers: c.layers }
}

/// 図面の見方と、描かない種類の部材
fn view(data: &Data, sheet: Sheet) -> (Eye, HashSet<Role>) {
    let level_z = |id: Id| data.levels.get(&id).map_or(0.0, |l| l.z);
    // 立面図の視点は、建物から十分に離しつつ、奥行きの精度が落ちない距離にする
    let far = 500.0;
    let mut skip: HashSet<Role> = HashSet::new();
    let eye = match sheet {
        Sheet::Plan(l) => Eye::plan(level_z(l) / 1000.0 + 1.2, 2.7),
        Sheet::Framing(l) => {
            skip.extend([Role::Floor, Role::Roof, Role::Wall, Role::Curtain, Role::Stair, Role::Stud]);
            skip.extend([Role::Railing, Role::Ceiling, Role::Object, Role::Site, Role::Trim, Role::Pipe]);
            Eye::plan(level_z(l) / 1000.0 + 0.03, 1.5)
        }
        Sheet::Section { along_y: true, at, depth } => Eye::vertical(DVec3::X * at / 1000.0, DVec3::NEG_X, depth / 1000.0),
        Sheet::Section { at, depth, .. } => Eye::vertical(DVec3::Y * at / 1000.0, DVec3::Y, depth / 1000.0),
        Sheet::Elevation(_) | Sheet::Table(..) => {
            let i = if let Sheet::Elevation(i) = sheet { i } else { 0 };
            let dir = [DVec3::Y, DVec3::NEG_X, DVec3::NEG_Y, DVec3::X][i % 4];
            Eye::vertical(-dir * far, dir, far * 2.0)
        }
    };
    (eye, skip)
}

/// 図面1枚を紙に割り付ける。
/// 見方を決める → 図を計算する → 縮尺を選ぶ → 図、通り芯、寸法、符号、枠の順に描く。
pub fn compose(data: &Data, model: &Model, sheet: Sheet, set: &Settings, number: (usize, usize)) -> Page {
    if let Sheet::Table(kind, n) = sheet {
        return table(data, model, kind, n, set, number);
    }
    let level_z = |id: &Id| data.levels.get(id).map_or(0.0, |l| l.z);
    let zs: Vec<f64> = data.sorted_levels().iter().map(|l| l.1.z).collect();
    let (eye, skip) = view(data, sheet);
    let flat = matches!(sheet, Sheet::Plan(_) | Sheet::Framing(_));
    // 最も下の階の平面図は、敷地まで描いて配置図にする
    let lowest = data.sorted_levels().first().map(|l| l.0);
    let crop = if matches!(sheet, Sheet::Plan(l) if Some(l) == lowest) { None } else { Some(1.5) };
    let d: Drawing = draw(data, model, &eye, &skip, crop);

    // 通り芯：(紙の横方向の線か, 図面での位置 m, 名前)
    let mut across: Vec<(f64, &str)> = vec![];
    let mut along: Vec<(f64, &str)> = vec![];
    for g in data.grids.values() {
        let p = g.pos / 1000.0;
        if flat {
            if g.along_y { across.push((p, &g.name)) } else { along.push((p, &g.name)) }
        } else if (eye.right.x.abs() > 0.5) == g.along_y {
            across.push((p * (eye.right.x + eye.right.y), &g.name));
        }
    }
    if !flat {
        along = data.levels.values().map(|l| (l.z / 1000.0, l.name.as_str())).collect();
    }
    across.sort_by(|a, b| a.0.total_cmp(&b.0));
    along.sort_by(|a, b| a.0.total_cmp(&b.0));

    // 図の範囲
    let (mut lo, mut hi) = (d.min, d.max);
    let mut include = |x: Option<f64>, y: Option<f64>| {
        if let Some(x) = x { (lo.x, hi.x) = (lo.x.min(x), hi.x.max(x)); }
        if let Some(y) = y { (lo.y, hi.y) = (lo.y.min(y), hi.y.max(y)); }
    };
    across.iter().for_each(|g| include(Some(g.0), None));
    along.iter().for_each(|g| include(None, Some(g.0)));
    if lo.x > hi.x { (lo.x, hi.x) = (0.0, 1.0) }
    if lo.y > hi.y { (lo.y, hi.y) = (0.0, 1.0) }
    let size = hi - lo;

    let (paper, scale, area) = fit_paper(set, size);
    // 余白を除いた範囲の中央に、図を置く
    let corner = DVec2::new(FRAME + LEFT, FRAME + TITLE + BOTTOM);
    let shift = corner + (area - size * 1000.0 / scale) / 2.0 - lo * 1000.0 / scale;
    let mut c = Canvas { prims: vec![], scale, shift, layers: vec![] };
    let (p0, p1) = (c.at(lo), c.at(hi));

    figure(&mut c, &d);
    axes(&mut c, &across, &along, flat, p0, p1);

    // 書き込んだ寸法
    if let Sheet::Plan(l) | Sheet::Framing(l) = sheet {
        for Dim { a, b, on, dir, .. } in data.dims.values().filter(|d| d.level == l) {
            let f = |p: &[f64; 2]| DVec2::from(*p) / 1000.0;
            let mm = (DVec2::from(*b) - DVec2::from(*a)).dot(DVec2::from(*dir)).abs();
            let (a, b, on) = (c.at(f(a)), c.at(f(b)), c.at(f(on)));
            c.dimension(a, b, on, DVec2::from(*dir), mm);
        }
    }
    if let Sheet::Plan(l) = sheet {
        strokes(&mut c, data, l);
        plan_marks(&mut c, data, l);
    }
    if let Sheet::Framing(l) = sheet {
        c.layer("符号");
        marks(data, &mut c, level_z(&l));
    }
    if let (Sheet::Elevation(_) | Sheet::Section { .. }, Some(ground)) = (sheet, zs.first()) {
        let y = c.at(DVec2::new(0.0, *ground / 1000.0)).y;
        c.layer("地盤");
        c.line(DVec2::new(p0.x - 4.0, y), DVec2::new(p1.x + 4.0, y), 0.5);
    }
    c.layer("図面枠");
    frame(&mut c, paper, set, &sheet.title(data), number);
    Page { size: paper, title: sheet.title(data), scale, prims: c.prims, shift, layers: c.layers }
}

/// 図の大きさ size（m）に合わせて、紙の向きと縮尺を決める。戻り値は、紙の大きさ（mm）、縮尺の分母、余白を除いた大きさ（mm）。
/// 縮尺は、設定（`set.scale`）で決めていればその値、なければ `SCALES`（1/50、1/100 など）のうち紙に収まる最も大きく描けるものになる。
fn fit_paper(set: &Settings, size: DVec2) -> (DVec2, f64, DVec2) {
    // 縦長の図は、紙も縦に使った方が大きく描けるときは縦にする
    let room = |w: f64, h: f64| DVec2::new(w - LEFT - EDGE - FRAME * 2.0, h - BOTTOM - EDGE - TITLE - FRAME * 2.0);
    let need = |r: DVec2| (size.x * 1000.0 / r.x).max(size.y * 1000.0 / r.y);
    let (wide, tall) = (need(room(set.paper.w, set.paper.h)), need(room(set.paper.h, set.paper.w)));
    let paper = if tall < wide * 0.8 { DVec2::new(set.paper.h, set.paper.w) } else { DVec2::new(set.paper.w, set.paper.h) };
    let fit = wide.min(if paper.x < paper.y { tall } else { wide });
    let scale = if set.scale > 0.0 { set.scale } else { SCALES.iter().copied().find(|s| *s >= fit - 1e-6).unwrap_or((fit / 100.0).ceil() * 100.0) };
    (paper, scale, room(paper.x, paper.y))
}

/// 平面に描いた線（作図線）を、階 l の平面図に加える。`style` は実線、破線、一点鎖線、`width` は紙の上での太さ（mm）になる。
/// 縮尺を変えても、破線の間隔と線の太さは、紙の上では変わらない（`c.scale` を掛けて、実際の長さに直している）。
fn strokes(c: &mut Canvas, data: &Data, l: Id) {
    let mut lines = data.elements.values().filter(|e| e.is_line() && e.points()[0].level == l).peekable();
    if lines.peek().is_some() {
        c.layer("作図線");
    }
    for e in lines {
        let (Body::Line { style, width, .. }, Some(path)) = (&e.body, e.path()) else { continue };
        let dash = [Dash::Solid, Dash::Dashed, Dash::Chain][(*style).min(2) as usize];
        if path.theta == 0.0 {
            c.prims.push(Prim::Line { a: c.at(path.a / 1000.0), b: c.at(path.b / 1000.0), width: *width, dash });
            continue;
        }
        // 円弧は短い線分に分けるので、破線の途切れる位置もここで決める
        let ink: &[(f64, f64)] = match dash {
            Dash::Solid => &[(0.0, 1.0)],
            Dash::Dashed => &[(0.0, 2.5)],
            Dash::Chain => &[(0.0, 6.0), (7.0, 7.4)],
        };
        let (cycle, len) = ([1.0, 3.9, 8.4][(*style).min(2) as usize] * c.scale, path.len());
        for n in 0..(len / cycle).ceil() as usize {
            for (s0, s1) in ink.iter().map(|i| (n as f64 * cycle + i.0 * c.scale, n as f64 * cycle + i.1 * c.scale)).filter(|i| i.0 < len) {
                let (a, b) = (path.point(s0), path.point(s1.min(len)));
                c.prims.push(Prim::Line { a: c.at(a / 1000.0), b: c.at(b / 1000.0), width: *width, dash: Dash::Solid });
            }
        }
    }
}

/// 切り口と、奥に見える線
fn figure(c: &mut Canvas, d: &Drawing) {
    c.layer("見える線");
    for l in &d.lines {
        let (a, b) = (c.at(l[0]), c.at(l[1]));
        c.line(a, b, 0.13);
    }
    c.layer("切り口");
    for cut in &d.cuts {
        let place = |c: &Canvas, r: &[Vec<DVec2>]| -> Vec<Vec<DVec2>> { r.iter().map(|r| r.iter().map(|p| c.at(*p)).collect()).collect() };
        let rings = place(c, &cut.rings);
        // 層の線は、つぶれずに見える縮尺でだけ描く
        if cut.layers.is_empty() || c.scale > 60.0 {
            c.prims.push(Prim::Fill { rings, gray: gray(cut.material), width: if c.scale > 250.0 { 0.25 } else { 0.4 } });
            continue;
        }
        c.prims.push(Prim::Fill { rings: rings.clone(), gray: 1.0, width: 0.1 });
        for (stuff, r) in &cut.layers {
            let r = place(c, r);
            c.prims.push(Prim::Fill { rings: r, gray: stuff.info().gray, width: 0.08 });
        }
        // 外形は、層より太い線で囲む
        for r in &rings {
            for i in 0..r.len() {
                c.line(r[i], r[(i + 1) % r.len()], 0.35);
            }
        }
    }
}

/// 通り芯（断面図と立面図では階の高さも）と、その寸法（間隔と全体）。p0、p1 は紙の上での図の範囲。
fn axes(c: &mut Canvas, across: &[(f64, &str)], along: &[(f64, &str)], flat: bool, p0: DVec2, p1: DVec2) {
    let bubble = |c: &mut Canvas, at: DVec2, name: &str| {
        c.prims.push(Prim::Circle { c: at, r: 4.0, width: 0.15 });
        c.text(at, if name.chars().count() > 2 { 2.4 } else { 3.0 }, name, 0.5, 0.0);
    };
    let base = DVec2::new(p0.x - 6.0, p0.y - 6.0);
    c.layer("通り芯");
    let mut before = (f64::MIN, 0.0);
    // 記号が隣と重なるときは、1つ分だけ外へずらす
    let mut dodge = |v: f64| {
        let out = if v - before.0 < 8.6 && before.1 == 0.0 { 8.6 } else { 0.0 };
        before = (v, out);
        out
    };
    for (x, name) in across {
        let x = c.at(DVec2::new(*x, 0.0)).x;
        let out = dodge(x);
        c.prims.push(Prim::Line { a: DVec2::new(x, base.y - 18.0), b: DVec2::new(x, p1.y + 6.0), width: 0.1, dash: Dash::Chain });
        c.line(DVec2::new(x, base.y - 18.0 - out), DVec2::new(x, base.y - 18.0), 0.1);
        bubble(c, DVec2::new(x, base.y - 22.0 - out), name);
    }
    let mut before = (f64::MIN, 0.0);
    let mut dodge = |v: f64| {
        let out = if v - before.0 < 8.6 && before.1 == 0.0 { 8.6 } else { 0.0 };
        before = (v, out);
        out
    };
    for (y, name) in along {
        let y = c.at(DVec2::new(0.0, *y)).y;
        c.prims.push(Prim::Line { a: DVec2::new(base.x - 18.0, y), b: DVec2::new(p1.x + 6.0, y), width: 0.1, dash: Dash::Chain });
        if flat {
            let out = dodge(y);
            c.line(DVec2::new(base.x - 18.0 - out, y), DVec2::new(base.x - 18.0, y), 0.1);
            bubble(c, DVec2::new(base.x - 22.0 - out, y), name);
        } else {
            c.text(DVec2::new(base.x - 19.0, y), 2.8, *name, 1.0, 0.0);
        }
    }
    c.layer("寸法");
    for (list, d, row) in [(across, DVec2::X, DVec2::NEG_Y), (along, DVec2::Y, DVec2::NEG_X)] {
        let place = |c: &Canvas, v: f64| c.at(d * v) * d + base * DVec2::new(d.y, d.x);
        for w in list.windows(2) {
            let (a, b) = (place(c, w[0].0), place(c, w[1].0));
            // 高さの近い階（GLと1Fなど）では、寸法が重なるほど狭ければ省く
            if a.distance(b) > 3.0 {
                c.dimension(a, b, a + row * 5.0, d, (w[1].0 - w[0].0) * 1000.0);
            }
        }
        if let (Some(a), Some(b), true) = (list.first(), list.last(), list.len() > 2) {
            let (p, q) = (place(c, a.0), place(c, b.0));
            c.dimension(p, q, p + row * 12.0, d, (b.0 - a.0) * 1000.0);
        }
    }
}

/// 平面図だけに描くもの：建具の記号と、部屋の名前
fn plan_marks(c: &mut Canvas, data: &Data, l: Id) {
    c.layer("建具記号");
    for path in crate::symbols::openings(data, l, |_| true) {
        for w in path.windows(2) {
            let (a, b) = (c.at(w[0] / 1000.0), c.at(w[1] / 1000.0));
            c.line(a, b, 0.13);
        }
    }
    // 建具表と同じ記号
    for (p, out, text) in crate::symbols::marks(data, l) {
        let at = c.at(p / 1000.0) + out * 3.4;
        c.prims.push(Prim::Circle { c: at, r: 2.4, width: 0.1 });
        c.text(at, if text.len() > 2 { 1.6 } else { 1.9 }, text, 0.5, 0.0);
    }
    c.layer("部屋名");
    for room in data.rooms.values().filter(|r| r.level == l) {
        let at = c.at(room.center() / 1000.0);
        // 狭い部屋では、幅に収まるまで文字を小さくする
        let xs = room.outline.iter().map(|p| p[0] / c.scale);
        let width = xs.clone().fold(f64::MIN, f64::max) - xs.fold(f64::MAX, f64::min) - 3.0;
        for (dy, size, text) in [(1.8, 3.2f64, room.name.clone()), (-2.2, 2.4, format!("{:.2} m²", room.area()))] {
            let units: f64 = text.chars().map(|k| if k.is_ascii() { 0.32 } else { 0.55 }).sum();
            let size = size.min(width / units / 2.0).max(1.2);
            let w = units * size;
            let (p, h) = (at + DVec2::Y * dy, size * 0.65);
            let ring = vec![p + DVec2::new(-w, -h), p + DVec2::new(w, -h), p + DVec2::new(w, h), p + DVec2::new(-w, h)];
            c.prims.push(Prim::Fill { rings: vec![ring], gray: 1.0, width: 0.0 });
            c.text(p, size, text, 0.5, 0.0);
        }
    }
}

/// 梁と柱の符号
fn marks(data: &Data, c: &mut Canvas, z: f64) {
    let mut ids: Vec<&Id> = data.elements.keys().collect();
    ids.sort_unstable();
    let mut used: Vec<DVec2> = vec![];
    for id in ids {
        let e = &data.elements[id];
        let (Some(t), Body::Member { a, b, bulge, .. }) = (data.types.get(&e.ty), &e.body) else { continue };
        let (za, zb) = (data.z(a), data.z(b));
        let size = 2.0;
        let width = t.name.chars().map(|ch| if ch.is_ascii() { 0.6 } else { 1.0 }).sum::<f64>() * size;
        let (at, angle) = if t.role == Role::Column {
            if za.min(zb) > z + 50.0 || za.max(zb) < z + 50.0 {
                continue;
            }
            let half = t.section.size().0 / 2.0 / c.scale;
            (c.at(a.xy() / 1000.0) + DVec2::new(half + 1.0 + width / 2.0, -half - 1.8), 0.0)
        } else {
            let framing = matches!(t.role, Role::Girder | Role::Beam | Role::Sill | Role::Purlin | Role::Footing);
            let path = Path::new(a.xy(), b.xy(), *bulge);
            if !framing || (za - z).abs() > 60.0 || (zb - z).abs() > 60.0 || path.len() / c.scale < width + 2.0 {
                continue;
            }
            let mid = path.point(path.len() / 2.0);
            let mut angle = path.tangent(path.len() / 2.0).to_angle().to_degrees();
            if angle > 90.5 { angle -= 180.0 } else if angle <= -89.5 { angle += 180.0 }
            let up = DVec2::from_angle((angle + 90.0).to_radians());
            (c.at(mid / 1000.0) + up * (t.section.size().0 / 2.0 / c.scale + 1.6), angle)
        };
        // 重なる符号は、先に書いたものだけを残す
        if used.iter().all(|p| p.distance(at) > size) {
            used.push(at);
            c.text(at, size, t.name.clone(), 0.5, angle);
        }
    }
}

/// 図面枠と、下の欄（建物、図面の名前、縮尺、日付、番号）
fn frame(c: &mut Canvas, paper: DVec2, set: &Settings, title: &str, number: (usize, usize)) {
    let (lo, hi) = (DVec2::splat(FRAME), paper - FRAME);
    let ring = [lo, DVec2::new(hi.x, lo.y), hi, DVec2::new(lo.x, hi.y)];
    for i in 0..4 {
        c.line(ring[i], ring[(i + 1) % 4], 0.5);
    }
    let y = lo.y + TITLE;
    c.line(DVec2::new(lo.x, y), DVec2::new(hi.x, y), 0.35);
    let scale = if c.scale == 1.0 { format!("-（{}）", set.paper.name) } else { format!("1/{}（{}）", c.scale, set.paper.name) };
    // 欄の名前、中身、枠の幅に対する割合（合わせて 1）
    let cells = [
        ("建物名", set.building.clone(), 0.34),
        ("図面名", title.to_owned(), 0.30),
        ("縮尺", scale, 0.15),
        ("日付", set.date.clone(), 0.13),
        ("図番", format!("{} / {}", number.0, number.1), 0.08),
    ];
    let mut x = lo.x;
    for (label, value, share) in cells {
        let w = (hi.x - lo.x) * share;
        if x > lo.x {
            c.line(DVec2::new(x, lo.y), DVec2::new(x, y), 0.15);
        }
        c.text(DVec2::new(x + 2.0, y - 2.8), 2.0, label, 0.0, 0.0);
        let units: f64 = value.chars().map(|c| if c.is_ascii() { 0.6 } else { 1.0 }).sum();
        c.text(DVec2::new(x + w / 2.0, lo.y + 5.0), (4.2f64).min((w - 4.0) / units.max(1.0)), value, 0.5, 0.0);
        x += w;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::{Template, create};
    use crate::doc::Doc;
    use crate::scene::Scene;

    /// 描いた階の平面図にだけ線が載り、線の種類が PDF と DXF の線種になる
    #[test]
    fn plan_lines_appear_only_on_their_level() {
        use crate::doc::{Element, Item, Point, Type};
        let path = std::env::temp_dir().join(format!("light-bim-lines-{}.lbim", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut d = Doc::open(&path).unwrap();
        create(&mut d, Template::Concrete);
        let levels: Vec<Id> = d.data.sorted_levels().iter().map(|l| l.0).collect();
        let (ty, id) = (d.new_id(), d.new_id());
        let p = |x| Point { x, y: 1000.0, level: levels[1], dz: 0.0 };
        let mut m = Model::default();
        let count = |d: &Doc, m: &mut Model, level: Id| {
            m.rebuild(&d.data, &mut Scene::default());
            let set = Settings { building: "見本".into(), date: "2026-12-26".into(), paper: PAPERS[0], scale: 0.0 };
            let page = compose(&d.data, m, Sheet::Plan(level), &set, (1, 1));
            page.prims.iter().filter(|p| matches!(p, Prim::Line { width, dash: Dash::Dashed, .. } if *width == 0.35)).count()
        };
        assert_eq!(count(&d, &mut m, levels[1]), 0);
        let body = Body::Line { a: p(0.0), b: p(5000.0), bulge: 0.0, style: 1, width: 0.35 };
        d.commit("線を描く", vec![(ty, Some(Item::Type(Type { name: "作図線".into(), role: Role::Line, ..Default::default() }))), (id, Some(Item::Element(Element { ty, body })))]);
        assert_eq!((count(&d, &mut m, levels[1]), count(&d, &mut m, levels[2])), (1, 0));
    }

    #[test]
    fn plan_has_grid_dimensions_and_fits_paper() {
        let path = std::env::temp_dir().join(format!("light-bim-sheet-{}.lbim", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut d = Doc::open(&path).unwrap();
        create(&mut d, Template::Concrete);
        let mut m = Model::default();
        m.rebuild(&d.data, &mut Scene::default());
        let set = Settings { building: "見本".into(), date: "2026-12-23".into(), paper: PAPERS[0], scale: 0.0 };
        let levels: Vec<Id> = d.data.sorted_levels().iter().map(|l| l.0).collect();
        let texts = |p: &Page| -> Vec<String> {
            p.prims.iter().filter_map(|p| if let Prim::Text { text, .. } = p { Some(text.clone()) } else { None }).collect()
        };
        for sheet in [Sheet::Plan(levels[1]), Sheet::Framing(levels[1]), Sheet::Section { along_y: false, at: 3000.0, depth: 8000.0 }, Sheet::Elevation(0)] {
            let page = compose(&d.data, &m, sheet, &set, (1, 1));
            let t = texts(&page);
            // 6500×4 の間隔と全長
            assert_eq!(t.iter().filter(|t| *t == "6,500").count(), 4, "{sheet:?}: {t:?}");
            assert!(t.contains(&"26,000".into()) && t.contains(&"X3".into()));
            for p in &page.prims {
                let points = match p {
                    Prim::Line { a, b, .. } => vec![*a, *b],
                    Prim::Fill { rings, .. } => rings.concat(),
                    Prim::Circle { c, .. } => vec![*c],
                    Prim::Text { at, .. } => vec![*at],
                };
                assert!(points.iter().all(|q| q.cmpge(DVec2::splat(FRAME - 0.01)).all() && q.cmple(page.size - FRAME + 0.01).all()), "{sheet:?}: 枠からはみ出した {p:?}");
            }
            if let Sheet::Framing(_) = sheet {
                assert_eq!((t.iter().filter(|t| *t == "C1").count(), t.iter().filter(|t| *t == "B1").count()), (15, 8));
            }
        }
        let section = compose(&d.data, &m, Sheet::Section { along_y: false, at: 3000.0, depth: 8000.0 }, &set, (1, 1));
        assert_eq!(texts(&section).iter().filter(|t| *t == "3,500").count(), 5, "階高の寸法");
        drop(d);
        let _ = std::fs::remove_file(path);
    }
}
