//! 霞が関の官庁街。範囲、建物ごとの外観、公園、視点を決める。
//!
//! 建物の外形と道路は PLATEAU による。PLATEAU に入っていない庁舎は、OpenStreetMap の輪郭と階数から作る。
//! 窓割り、外壁の色、街路樹や街灯の位置は、実測ではなく、見た目が近くなるように選んだもの。

use super::gml::{self, Use};
use super::land::{self, Cells, Dem, Land, bounds, inside};
use super::shell::{self, FINS, GLAZED, GRID, MASONRY, RIBBON, Style};
use super::soup::Soup;
use super::street::{self, Spread, Thing, pick};
use super::{Frame, osm};
use crate::asset::{Asset, Content};
use crate::build::{Builder, Template};
use crate::doc::*;
use crate::geometry::{BASE, WINDOW};
use crate::parts::Part;
use crate::region;
use crate::render::Settings;
use anyhow::{Context, Result, ensure};
use glam::{DVec2, DVec3};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// 原点。桜田通りの東、農林水産省と東京高等裁判所の間の辺り。
const HERE: Frame = Frame { lat: 35.6742, lon: 139.7512 };
/// 元のデータの出典と、加工したことの表示
const SOURCE: &str = "3D都市モデル（Project PLATEAU）千代田区（2025年度）、地理院タイル（標高タイル）、© OpenStreetMap contributors（ODbL）を加工して作成。窓割り、外壁の色、街路樹などは推定";
/// 作る範囲（m）。標高データのタイル2枚に収まる広さにする。
const LO: DVec2 = DVec2::new(-450.0, -470.0);
const HI: DVec2 = DVec2::new(440.0, 470.0);
/// 公園や庭園の中の1点：日比谷公園、国会前庭（北、南）、桜田濠の内側、皇居外苑
const PARKS: [(f64, f64); 5] = [(35.6735, 139.7553), (35.6770, 139.7477), (35.6752, 139.7480), (35.6783, 139.7497), (35.6778, 139.7549)];

/// 外壁の仕上げ
#[derive(Clone, Copy, PartialEq)]
struct Skin {
    /// 仕上げの番号（FINISHES）、色、目地の間隔（mm）
    finish: u8,
    tint: [u8; 3],
    joint: [f64; 2],
    style: Style,
}

const fn skin(finish: u8, tint: [u8; 3], joint: [f64; 2], style: Style) -> Skin {
    Skin { finish, tint, joint, style }
}

const TILE: [f64; 2] = [227.0, 60.0];
const SLAB: [f64; 2] = [1200.0, 900.0];

/// 名前の分かる建物の外観。名前の一部が合うものを、上から順に探す。
/// 主な庁舎の色と窓割りは、現地の写真を見て合わせた。寸法は目測。
const KNOWN: [(&str, Skin); 21] = [
    // 明るい灰色の壁に、縦長の窓が2つ1組で並ぶ
    ("財務省", skin(8, [180, 174, 162], TILE, Style { bay: 4.6, pier: 2.0, split: 0.5, band: 2.0, deep: 0.32, lift: 0.3, ..MASONRY })),
    // 茶色のタイルと、細い縦の柱型
    ("旧文部省", skin(8, [152, 108, 78], TILE, Style { bay: 4.2, pier: 1.3, split: 0.35, band: 1.7, deep: 0.5, ..MASONRY })),
    ("第1号館", skin(8, [194, 191, 181], TILE, Style { floor: 3.7, bay: 5.4, pier: 1.0, split: 0.14, band: 1.8, deep: 0.22, lift: 0.18, ..GRID })),
    // 彫りの深い格子。妻側は、両脇が壁で、中央に横長の窓が並ぶ
    ("第2号館", skin(31, [206, 203, 194], SLAB, Style { floor: 4.2, ground: 7.5, bay: 6.0, pier: 1.4, band: 1.8, deep: 0.8, lift: 0.75, gable: 36.0, ..GRID })),
    // 各階の床が深い庇のように張り出す
    ("第3号館", skin(2, [152, 145, 134], [0.0; 2], Style { band: 1.15, lift: 1.3, ..RIBBON })),
    ("第4号館", skin(14, [206, 204, 198], [0.0; 2], RIBBON)),
    ("第5号館 本館", skin(14, [212, 205, 190], [0.0; 2], Style { floor: 4.1, bay: 3.6, pier: 0.8, band: 1.7, deep: 0.45, lift: 0.4, ..GRID })),
    ("第5号館", skin(8, [194, 190, 180], TILE, GRID)),
    ("第6号館", skin(31, [204, 196, 182], SLAB, Style { floor: 4.0, bay: 3.2, pier: 1.4, ..GRID })),
    // クリーム色の縦の柱型と、暗い縦長の窓
    ("第7号館", skin(31, [208, 198, 184], SLAB, Style { floor: 4.2, bay: 3.0, pier: 1.15, band: 0.9, deep: 0.55, lift: 0.08, ..FINS })),
    ("経済産業省総合庁舎 本館", skin(31, [206, 202, 192], SLAB, Style { floor: 4.0, ground: 8.0, bay: 5.6, pier: 1.5, band: 1.9, deep: 0.65, lift: 0.6, ..GRID })),
    // 薄い柱型の間に、横長の窓
    ("経済産業省", skin(8, [198, 194, 188], TILE, Style { bay: 6.0, pier: 0.6, band: 2.0, deep: 0.35, lift: 0.2, ..GRID })),
    ("外務省", skin(8, [202, 199, 189], TILE, Style { floor: 3.7, bay: 5.4, pier: 1.6, split: 0.12, band: 1.7, deep: 0.25, lift: 0.2, ..GRID })),
    ("裁判所", skin(31, [202, 198, 190], SLAB, Style { floor: 4.3, bay: 6.0, pier: 0.5, band: 2.0, deep: 0.36, lift: 0.3, ..GRID })),
    ("警視庁", skin(31, [208, 200, 186], SLAB, Style { floor: 4.0, bay: 3.6, pier: 1.2, band: 1.8, deep: 0.5, lift: 0.42, ..GRID })),
    ("警察総合庁舎", skin(31, [204, 198, 184], SLAB, GRID)),
    ("弁護士会館", skin(31, [176, 160, 146], SLAB, FINS)),
    ("日本郵政", skin(8, [184, 176, 162], TILE, RIBBON)),
    ("特許庁", skin(31, [184, 180, 174], SLAB, FINS)),
    ("霞が関ビル", skin(6, [170, 176, 180], [0.0; 2], Style { floor: 3.9, bay: 3.2, pier: 0.5, band: 1.6, deep: 0.25, lift: 0.3, ..GLAZED })),
    ("公会堂", skin(8, [142, 96, 70], TILE, MASONRY)),
];

/// 名前の分からない建物の外観
const COMMON: [Skin; 7] = [
    skin(31, [190, 186, 178], SLAB, GRID),
    skin(8, [176, 160, 140], TILE, GRID),
    skin(14, [208, 206, 200], [0.0; 2], RIBBON),
    skin(6, [168, 176, 182], [0.0; 2], GLAZED),
    skin(8, [150, 142, 134], TILE, RIBBON),
    skin(31, [164, 160, 156], SLAB, FINS),
    skin(8, [204, 194, 178], TILE, GRID),
];

fn look(name: &str, i: usize) -> Skin {
    KNOWN.iter().find(|k| name.contains(k.0)).map_or(COMMON[i % COMMON.len()], |k| k.1)
}

/// 高さの分からない建物の高さ。庁舎の階の高さを 3.9m とみなす。
fn guess(b: &osm::Building) -> f64 {
    b.height.unwrap_or(match b.storeys {
        // 外務省の、階数の書かれていない棟は、隣の南庁舎と同じ8階とする
        0 if b.name.contains("外務省") => 32.0,
        0 => 8.0,
        n => 2.0 + n as f64 * 3.9,
    })
}

/// 建物1棟を作るための情報
struct Plan {
    name: String,
    /// 地上の階数。分からなければ 0。
    storeys: u32,
    outline: Vec<DVec2>,
    skin: Skin,
    body: Body3,
}

enum Body3 {
    Faces(Vec<gml::Face>),
    /// 穴と、高さの範囲
    Raised(Vec<Vec<DVec2>>, (f64, f64)),
    /// 法務省旧本館
    Brick(f64),
}

fn mm(r: &[DVec2]) -> region::Ring {
    r.iter().map(|p| [p.x * 1000.0, p.y * 1000.0]).collect()
}

fn center(r: &[DVec2]) -> DVec2 {
    let (lo, hi) = bounds(r.iter().copied());
    (lo + hi) / 2.0
}

/// 2つの出典の建物をまとめる。PLATEAU にある建物はその形を使い、ない所だけを OpenStreetMap で補う。
fn plans(city: Vec<gml::Building>, map: Vec<osm::Building>, land: &Land) -> Vec<Plan> {
    let within = |c: DVec2| c.cmpgt(LO + 5.0).all() && c.cmplt(HI - 5.0).all();
    let mut out: Vec<Plan> = vec![];
    let mut cells = Cells::new(40.0);
    for (i, b) in city.into_iter().enumerate() {
        let outline: Vec<DVec2> = if b.outline.len() >= 3 { b.outline.iter().map(|p| p.truncate()).collect() } else { b.faces[0].rings[0].iter().map(|p| p.truncate()).collect() };
        if !within(center(&outline)) {
            continue;
        }
        let (lo, hi) = bounds(outline.iter().copied());
        cells.add(lo, hi, out.len());
        out.push(Plan { skin: look(&b.name, i), name: b.name, storeys: b.storeys, outline, body: Body3::Faces(b.faces) });
    }
    let known = out.len();
    for (i, b) in map.into_iter().enumerate() {
        if !within(center(&b.outline)) || crate::roof::area(&b.outline) < 40.0 {
            continue;
        }
        let ring = mm(&b.outline);
        let (lo, hi) = bounds(b.outline.iter().copied());
        let hits: Vec<(f64, usize)> = cells.near(lo, hi).into_iter().map(|k| (region::overlap(&ring, &mm(&out[k].outline)), k)).collect();
        if hits.iter().map(|h| h.0).sum::<f64>() > region::size(&ring) * 0.3 {
            // 同じ建物なら、名前だけを使う
            if let Some((a, k)) = hits.into_iter().max_by(|a, b| a.0.total_cmp(&b.0)) {
                if k < known && !b.name.is_empty() && a > region::size(&mm(&out[k].outline)) * 0.5 {
                    out[k].skin = look(&b.name, k);
                    out[k].name = b.name;
                }
            }
            continue;
        }
        let z: Vec<f64> = b.outline.iter().map(|p| land.z(*p)).collect();
        let (low, mean) = (z.iter().copied().fold(f64::MAX, f64::min), z.iter().sum::<f64>() / z.len() as f64);
        let body = if b.name.contains("旧本館") { Body3::Brick(mean) } else { Body3::Raised(b.holes.clone(), (low - 1.0, mean + guess(&b))) };
        out.push(Plan { skin: look(&b.name, i), name: b.name, storeys: b.storeys, outline: b.outline, body });
    }
    out
}

/// 階数が分かるとき、窓の段の数を階数に合わせる。塔屋などを含む高さなので、極端な値にはしない。
fn fit(style: Style, storeys: u32, tall: f64) -> Style {
    if storeys < 2 { style } else { Style { floor: ((tall - style.ground) / (storeys - 1) as f64).clamp(3.3, 5.0), ..style } }
}

/// 小さな出入りを省いた輪郭。省いた点は、残した辺から tol 以内にある。
fn coarse(r: &[DVec2], tol: f64) -> Vec<DVec2> {
    fn split(r: &[DVec2], tol: f64, out: &mut Vec<DVec2>) {
        let (a, b) = (r[0], r[r.len() - 1]);
        let d = (b - a).normalize_or_zero();
        let far = (1..r.len() - 1).map(|i| ((r[i] - a).perp_dot(d).abs(), i)).max_by(|x, y| x.0.total_cmp(&y.0));
        match far {
            Some((e, i)) if e > tol => {
                split(&r[..=i], tol, out);
                split(&r[i..], tol, out);
            }
            _ => out.push(a),
        }
    }
    // 始まりの点は、必ず残る角にする
    let c = center(r);
    let far = |p: DVec2| (0..r.len()).max_by(|i, j| r[*i].distance(p).total_cmp(&r[*j].distance(p))).unwrap_or(0);
    let a = far(c);
    let turned: Vec<DVec2> = (0..=r.len()).map(|i| r[(a + i) % r.len()]).collect();
    let b = (0..turned.len()).max_by(|i, j| turned[*i].distance(turned[0]).total_cmp(&turned[*j].distance(turned[0]))).unwrap_or(0);
    let mut out = vec![];
    split(&turned[..=b], tol, &mut out);
    split(&turned[b..], tol, &mut out);
    out
}

/// 法務省旧本館の立体
#[derive(Default)]
struct Brick {
    brick: Soup,
    stone: Soup,
    slate: Soup,
    copper: Soup,
}

/// 軒の高さ
const EAVES: f64 = 15.5;
/// 正面の中央の張り出し。北の角と南の角。地図の輪郭の、桜田通りの側にある。
const FRONT: [DVec2; 2] = [DVec2::new(194.0, 262.0), DVec2::new(181.0, 237.0)];
/// 正面の両端の張り出し
const WINGS: [[DVec2; 2]; 2] = [[DVec2::new(217.5, 308.5), DVec2::new(210.0, 294.0)], [DVec2::new(163.0, 204.0), DVec2::new(155.0, 189.0)]];

impl Brick {
    /// 腰石、各階の石の帯、軒の蛇腹、角石。a から b へ進むとき、右側が外。
    fn trim(&mut self, a: DVec2, b: DVec2, z: f64) {
        let (d, l) = ((b - a).normalize_or_zero(), a.distance(b));
        let out = -d.perp().extend(0.0);
        let bands = [(-1.0, 1.9, 0.42), (2.6, 0.22, 0.36), (3.6, 0.22, 0.36), (5.0, 0.45, 0.4), (9.7, 0.35, 0.4), (EAVES - 0.9, 0.9, 0.75)];
        for (z0, tall, deep) in bands {
            self.stone.slab((a - d * deep).extend(z + z0), d.extend(0.0) * (l + 2.0 * deep), DVec3::Z * tall, out * deep, BASE);
        }
        for right in [false, true] {
            for k in 0..12 {
                let wide = if k % 2 == 0 { 0.9 } else { 0.6 };
                let at = if right { l - wide } else { 0.0 };
                self.stone.slab((a + d * at).extend(z + 1.0 + k as f64 * 1.12), d.extend(0.0) * wide, DVec3::Z * 0.56, out * 0.36, BASE);
            }
        }
    }

    /// 屋根窓：石の枠に、小さな三角の破風と窓。p は屋根の縁の上の点で、d は辺の向き。
    fn dormer(&mut self, p: DVec2, d: DVec2, z: f64) {
        let base = p.extend(z);
        self.stone.block(base, d, DVec3::new(-0.95, -0.9, 0.0), DVec3::new(0.95, 1.6, 2.5), BASE);
        let out = -d.perp().extend(0.0);
        let face = base + out * 0.92 + DVec3::Z * 0.5;
        let (u, v) = (d.extend(0.0) * 0.5, DVec3::Z * 1.6);
        self.stone.face(&[vec![face - u, face + u, face + u + v, face - u + v]], WINDOW);
        // 破風
        let (u, top) = (d.extend(0.0) * 1.2, base + DVec3::Z * 2.5);
        let (f, k, up) = (out * 1.05, -out * 2.2, DVec3::Z * 0.8);
        self.stone.face(&[vec![top + f - u, top + f + u, top + f + up]], BASE);
        self.slate.face(&[vec![top + f + u, top + k + u, top + k + up, top + f + up]], BASE);
        self.slate.face(&[vec![top + f - u, top + f + up, top + k + up, top + k - u]], BASE);
    }

    /// 急な勾配の屋根をのせた張り出し。a から b へ進むとき、右側が外。tall は屋根の高さ。
    fn pavilion(&mut self, [a, b]: [DVec2; 2], depth: f64, z: f64, tall: f64, dormers: usize) {
        let d = (b - a).normalize_or_zero();
        let ring = [a, b, b + d.perp() * depth, a + d.perp() * depth];
        let style = Style { floor: 4.6, ground: 5.4, bay: 4.6, pier: 2.4, band: 1.9, deep: 0.3, lift: 0.22, ..MASONRY };
        self.brick.append(shell::from_outline(&ring, &[], &style, (z - 1.0, z + EAVES + 0.6)).wall);
        for i in 0..4 {
            self.trim(ring[i], ring[(i + 1) % 4], z);
        }
        let run = tall * 0.62;
        self.slate.append(shell::mansard(&ring, z + EAVES + 0.6, (run, tall), 0.05));
        // 緑青の棟飾り
        let top = z + EAVES + 0.6 + tall;
        let (l, inset) = (a.distance(b) + 1.0, run - 0.1);
        let mid = (a + b) / 2.0 + d.perp() * depth / 2.0;
        let (h, w) = (l / 2.0 - inset, (depth + 1.0) / 2.0 - inset);
        self.copper.block(mid.extend(top - 0.35), d, DVec3::new(-h, -w, 0.0), DVec3::new(h, w, 0.55), BASE);
        for (i, j) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let p = mid + d * h * i + d.perp() * w * j;
            self.copper.column(p.extend(top), 0.09, 2.0, BASE);
        }
        for k in 0..dormers {
            let p = a + d * a.distance(b) * (k as f64 + 0.5) / dormers as f64 + d.perp() * 1.5;
            self.dormer(p, d, z + EAVES + 1.3);
        }
    }

    /// 正面中央：1階の石の縞の柱、2階と3階を通る石の円柱、手すり、軒の水平材
    fn loggia(&mut self, [a, b]: [DVec2; 2], z: f64) {
        let (d, l) = ((b - a).normalize_or_zero(), a.distance(b));
        let out = -d.perp();
        const N: usize = 6;
        let first = 2.6;
        let step = (l - 2.0 * first) / (N - 1) as f64;
        let line = |s: &mut Soup, z0: f64, tall: f64, near: f64, far: f64| {
            let o = a + d * (first - 0.8) + out * near;
            s.slab(o.extend(z + z0), d.extend(0.0) * (l - 2.0 * first + 1.6), out.extend(0.0) * (far - near), DVec3::Z * tall, BASE);
        };
        for k in 0..N {
            let c = a + d * (first + step * k as f64) + out * 1.6;
            // れんがと石が交互に積まれた柱
            for i in 0..8 {
                let s = if i % 2 == 0 { &mut self.stone } else { &mut self.brick };
                s.block(c.extend(z + i as f64 * 0.65), d, DVec3::new(-0.6, -0.6, 0.0), DVec3::new(0.6, 0.6, 0.65), BASE);
            }
            self.stone.block(c.extend(z + 5.6), d, DVec3::new(-0.55, -0.55, 0.0), DVec3::new(0.55, 0.55, 1.1), BASE);
            self.stone.column(c.extend(z + 6.7), 0.4, 6.2, BASE);
            self.stone.block(c.extend(z + 12.9), d, DVec3::new(-0.55, -0.55, 0.0), DVec3::new(0.55, 0.55, 0.35), BASE);
            // 手すり子
            if k + 1 < N {
                for i in 1..10 {
                    let q = c + d * step * i as f64 / 10.0;
                    self.stone.column(q.extend(z + 5.65), 0.09, 0.8, BASE);
                }
            }
        }
        line(&mut self.stone, 5.2, 0.45, 0.0, 2.4);
        line(&mut self.stone, 6.45, 0.22, 1.45, 1.75);
        line(&mut self.stone, 13.25, 1.5, 0.0, 2.3);
        line(&mut self.stone, 14.75, 0.35, 0.0, 2.8);
    }
}

/// 法務省旧本館：赤れんがの壁、白い石の帯、急な勾配のスレート屋根。正面には、石の円柱が並ぶ。
fn red_brick(outline: &[DVec2], z: f64) -> Brick {
    let r = coarse(outline, 2.6);
    let style = Style { floor: 4.6, ground: 5.4, bay: 3.9, pier: 2.3, band: 1.9, deep: 0.3, lift: 0.22, ..MASONRY };
    let mut out = Brick { brick: shell::from_outline(&r, &[], &style, (z - 1.0, z + EAVES)).wall, ..Default::default() };
    for i in 0..r.len() {
        out.trim(r[i], r[(i + 1) % r.len()], z);
    }
    out.slate = shell::mansard(&r, z + EAVES, (2.6, 4.2), 0.45);
    for i in 0..r.len() {
        let (a, b) = (r[i], r[(i + 1) % r.len()]);
        let (d, l) = ((b - a).normalize_or_zero(), a.distance(b));
        let n = ((l - 6.0) / 7.8).floor().max(0.0) as usize;
        for k in 0..n {
            out.dormer(a + d * (l * (k as f64 + 0.5) / n as f64) + d.perp() * 1.3, d, z + EAVES + 0.4);
        }
    }
    // 張り出しは、実際の輪郭の位置にだけ付ける
    let near = |p: DVec2| outline.iter().any(|q| q.distance(p) < 3.0);
    if FRONT.into_iter().all(near) {
        out.pavilion(FRONT, 15.0, z, 7.0, 3);
        out.loggia(FRONT, z);
        for w in WINGS {
            out.pavilion(w, 15.0, z, 6.0, 1);
        }
    }
    out
}

/// 道路や水面で囲まれた、公園の範囲
struct Green(HashSet<(i32, i32)>);

impl Green {
    const STEP: f64 = 4.0;
    fn key(p: DVec2) -> (i32, i32) {
        ((p.x / Self::STEP).floor() as i32, (p.y / Self::STEP).floor() as i32)
    }
    fn new(land: &Land) -> Green {
        let mut seen = HashSet::new();
        for (lat, lon) in PARKS {
            let mut list = vec![Self::key(HERE.plane(lat, lon))];
            while let Some(k) = list.pop() {
                let p = (DVec2::new(k.0 as f64, k.1 as f64) + 0.5) * Self::STEP;
                let open = p.cmpge(LO).all() && p.cmple(HI).all() && land.roads.at(p).is_none() && !land.dem.is_water(p);
                if open && seen.insert(k) {
                    list.extend([(1, 0), (-1, 0), (0, 1), (0, -1)].map(|d| (k.0 + d.0, k.1 + d.1)));
                }
            }
        }
        Green(seen)
    }
    fn has(&self, p: DVec2) -> bool {
        self.0.contains(&Self::key(p))
    }
}

/// 部材を加える道具
struct Yard<'a> {
    b: Builder<'a>,
    types: HashMap<String, Id>,
    name: &'static str,
}

impl Yard<'_> {
    fn ty(&mut self, t: Type) -> Id {
        if let Some(i) = self.types.get(&t.name) {
            return *i;
        }
        let id = self.b.doc.new_id();
        self.types.insert(t.name.clone(), id);
        self.b.items.push((id, Some(Item::Type(t))));
        id
    }

    fn lump(&mut self, ty: Id, s: &Soup, angle: f64) {
        let Some((mid, shape)) = s.shape(angle) else { return };
        let id = self.b.doc.new_id();
        self.b.items.push((id, Some(Item::Asset(Asset { name: self.name.into(), content: Content::Shape(shape.into()) }))));
        let at = self.b.point((mid * 1000.0).round());
        self.b.add(ty, Body::Mesh { at, angle: angle.to_degrees(), flip: false, shape: id, cuts: vec![] });
    }

    /// 広い面。まとめて描画から外せるよう、区画に分ける。
    fn spread(&mut self, ty: Id, s: &Soup) {
        for t in s.tiles(110.0) {
            self.lump(ty, &t, 0.0);
        }
    }

    fn shot(&mut self, name: &str, eye: [f32; 3], yaw: f32, pitch: f32, set: impl FnOnce(&mut Settings)) {
        let mut s = Settings { samples: 128, clouds: 0.4, latitude: HERE.lat, longitude: HERE.lon, month: 10, day: 20, ..Default::default() };
        set(&mut s);
        let id = self.b.doc.new_id();
        let level = self.b.doc.data.sorted_levels().first().map_or(0, |l| l.0);
        self.b.items.push((id, Some(Item::Scenery(Scenery { name: name.into(), eye, yaw: yaw.to_radians(), pitch: pitch.to_radians(), hidden: 0, range: 0, level, shot: Some(s) }))));
    }
}

fn plain(name: &str, role: Role, material: Material, finish: u8, tint: [u8; 3], joint: [f64; 2]) -> Type {
    Type { name: name.into(), role, material, section: Section::Block { w: 1000.0, d: 1000.0, h: 1000.0 }, finish, tint: Some(tint), joint, ..Default::default() }
}

fn part(name: &str, p: Part, [w, d, h]: [f64; 3], tint: Option<[u8; 3]>) -> Type {
    Type { name: name.into(), role: Role::Site, material: Material::Panel, section: Section::Block { w, d, h }, part: Some(p), tint, ..Default::default() }
}

/// 角度を step 度刻みにする。IFC を読み込むと、向きの違う部品は別の形として扱われるので、種類を減らしておく。
fn snap(angle: f64, step: f64) -> f64 {
    ((angle / step).round() * step).rem_euclid(360.0)
}

/// 元のデータのフォルダを読み、建物のファイルを作る
pub fn command(dir: &Path, out: &Path) -> Result<()> {
    ensure!(!out.exists(), "{} がすでにある", out.display());
    let time = std::time::Instant::now();
    let mut files: Vec<_> = std::fs::read_dir(dir).with_context(|| format!("{} を開けない", dir.display()))?.collect::<std::io::Result<Vec<_>>>()?.into_iter().map(|f| f.path()).collect();
    files.sort();
    let named = |p: &Path, end: &str| p.to_string_lossy().ends_with(end);
    let models = files.par_iter().filter(|p| named(p, ".gml") || named(p, ".gml.gz")).map(|p| gml::load(p, &HERE).with_context(|| format!("{} を読めない", p.display()))).collect::<Result<Vec<_>>>()?;
    let mut city = gml::Model::default();
    for m in models {
        city.buildings.extend(m.buildings);
        city.roads.extend(m.roads);
    }
    let mut map = osm::Map::default();
    for p in files.iter().filter(|p| named(p, ".json")) {
        let m = osm::parse(&std::fs::read_to_string(p)?, &HERE).with_context(|| format!("{} を読めない", p.display()))?;
        map.buildings.extend(m.buildings);
        map.trees.extend(m.trees);
    }
    ensure!(!city.roads.is_empty(), "{} に、道路の CityGML がない", dir.display());
    println!("読み込み {:.1}秒  建物 {}（PLATEAU）{}（OpenStreetMap）  道路の面 {}  樹木 {}", time.elapsed().as_secs_f32(), city.buildings.len(), map.buildings.len(), city.roads.len(), map.trees.len());

    let land = Land::new(Dem::load(HERE, &land::tiles(dir)?)?, city.roads, LO, HI);
    let plans = plans(city.buildings, map.buildings, &land);
    let mut doc = Doc::open(out)?;
    crate::build::create(&mut doc, Template::Blank);
    // 高さは東京湾平均海面（T.P.）から測る
    let levels = [("T.P. 0m", 0.0), ("桜田通り", 8000.0)].map(|(n, z)| (doc.new_id(), Some(Item::Level(Level { name: n.into(), z }))));
    doc.commit("階を作成", levels.into());
    // 出典は、建物のファイルと、書き出す IFC の両方に残る
    let site = crate::doc::Site { latitude: Some(HERE.lat), longitude: Some(HERE.lon), north: 0.0, source: SOURCE.into(), ..Default::default() };
    let id = doc.new_id();
    doc.commit("敷地の位置と出典を記録", vec![(id, Some(Item::Site(site)))]);
    let items = compose(&mut doc, &land, &plans, &map.trees);
    doc.commit("霞が関の街並みを配置", items);
    println!("{} 部材  {:.1}秒", doc.data.elements.len(), time.elapsed().as_secs_f32());
    Ok(())
}

fn compose(doc: &mut Doc, land: &Land, plans: &[Plan], trees: &[DVec2]) -> crate::build::Items {
    use Material::{Concrete as RC, Panel as PN};
    let mut s = Yard { types: doc.data.types.iter().map(|(i, t)| (t.name.clone(), *i)).collect(), b: Builder::new(doc), name: "霞が関" };
    // ---- 地面と道路 ----
    let green = Green::new(land);
    let (stone, grass, water, bank) = land.ground(|p| green.has(p));
    for (t, m) in [
        (plain("敷地の舗装", Role::Site, RC, 34, [142, 139, 132], [300.0, 100.0]), &stone), (plain("公園の芝生", Role::Site, PN, 11, [86, 100, 58], [0.0; 2]), &grass),
        (plain("お濠の水", Role::Site, PN, 35, [38, 58, 52], [0.0; 2]), &water), (plain("お濠の石垣", Role::Site, RC, 29, [126, 120, 110], [0.0; 2]), &bank),
    ] {
        let id = s.ty(t);
        s.spread(id, m);
    }
    for (of, m) in land.paving() {
        let t = match of {
            Use::Carriage | Use::Crossing => plain("道路 アスファルト", Role::Site, RC, 33, [72, 73, 76], [0.0; 2]),
            Use::Walk => plain("道路 歩道", Role::Site, RC, 34, [150, 142, 130], [300.0, 300.0]),
            Use::Island => plain("道路 分離帯", Role::Site, RC, 2, [150, 150, 146], [0.0; 2]),
        };
        let id = s.ty(t);
        s.spread(id, &m);
    }
    let (grass, curb) = land.median();
    for (t, m) in [
        (plain("分離帯の芝生", Role::Site, PN, 11, [104, 124, 58], [0.0; 2]), &grass), (plain("分離帯の縁石", Role::Site, RC, 2, [158, 157, 152], [0.0; 2]), &curb),
        (plain("道路の下地", Role::Site, RC, 33, [72, 73, 76], [0.0; 2]), &land.base()),
    ] {
        let id = s.ty(t);
        s.spread(id, m);
    }
    let id = s.ty(plain("道路 白線", Role::Site, PN, 1, [222, 222, 218], [0.0; 2]));
    s.spread(id, &street::lines(land));

    // ---- 建物 ----
    let top = s.ty(plain("屋上", Role::Roof, RC, 14, [150, 150, 146], [0.0; 2]));
    let mut foot = Cells::new(20.0);
    for (i, p) in plans.iter().enumerate() {
        let (lo, hi) = bounds(p.outline.iter().copied());
        foot.add(lo, hi, i);
        let angle = shell::axis(&p.outline);
        let k = p.skin;
        if let Body3::Brick(z) = p.body {
            let b = red_brick(&p.outline, z);
            for (t, m) in [
                (plain("赤れんが", Role::Wall, RC, 3, [160, 72, 48], [0.0; 2]), &b.brick), (plain("白い石", Role::Wall, RC, 7, [206, 200, 188], [900.0, 450.0]), &b.stone),
                (plain("天然スレート", Role::Roof, PN, 28, [70, 76, 82], [0.0; 2]), &b.slate), (plain("緑青の棟飾り", Role::Roof, PN, 10, [92, 126, 114], [0.0; 2]), &b.copper),
            ] {
                let id = s.ty(t);
                s.lump(id, m, angle);
            }
            continue;
        }
        let shell = match &p.body {
            Body3::Faces(f) => {
                let (low, high) = f.iter().flat_map(|f| &f.rings[0]).fold((f64::MAX, f64::MIN), |(l, h), q| (l.min(q.z), h.max(q.z)));
                shell::from_faces(f, &fit(k.style, p.storeys, high - low), low)
            }
            Body3::Raised(holes, z) => shell::from_outline(&p.outline, holes, &fit(k.style, p.storeys, z.1 - z.0 - 1.0), *z),
            Body3::Brick(_) => continue,
        };
        let id = s.ty(plain(&format!("外壁 {} {:02x}{:02x}{:02x}", FINISHES[k.finish as usize - 1], k.tint[0], k.tint[1], k.tint[2]), Role::Wall, RC, k.finish, k.tint, k.joint));
        s.lump(id, &shell.wall, angle);
        s.lump(top, &shell.top, angle);
    }

    // ---- 街路樹、街灯、人、車 ----
    let blocked = |p: DVec2| foot.near(p, p).into_iter().any(|i| inside(p, &plans[i].outline));
    let tree = [("街路樹 高さ9m", 7000.0, 9000.0), ("街路樹 高さ10.5m", 7800.0, 10_500.0), ("街路樹 高さ12m", 8600.0, 12_000.0)].map(|(n, w, h)| s.ty(part(n, Part::Tree, [w, w, h], None)));
    let wood = [("公園の木 高さ11m", 8000.0, 11_000.0), ("公園の木 高さ14m", 10_000.0, 14_000.0), ("公園の木 高さ8m", 6500.0, 8000.0)].map(|(n, w, h)| s.ty(part(n, Part::Tree, [w, w, h], None)));
    let yard = [("敷地の木 高さ6m", 4500.0, 6000.0), ("敷地の木 高さ7.5m", 5200.0, 7500.0)].map(|(n, w, h)| s.ty(part(n, Part::Tree, [w, w, h], None)));
    let hedge = s.ty(part("植え込み", Part::Hedge, [2300.0, 1100.0, 900.0], None));
    let lamp = s.ty(part("街路灯 高さ8m", Part::StreetLamp, [300.0, 2200.0, 8000.0], None));
    let people = [(Part::Walker, [128, 92, 62]), (Part::Woman, [232, 226, 214]), (Part::Person, [62, 66, 78]), (Part::Walker, [44, 50, 64]), (Part::Woman, [96, 104, 122]), (Part::Walker, [88, 90, 94])];
    let people = people.map(|(p, c)| s.ty(part(&format!("人物 {} {:02x}{:02x}{:02x}", p.info().name, c[0], c[1], c[2]), p, p.info().size, Some(c))));
    let cars = [(Part::Car, [236, 236, 234]), (Part::Car, [28, 30, 34]), (Part::Van, [32, 33, 36]), (Part::Car, [34, 52, 92]), (Part::Car, [160, 162, 166]), (Part::Van, [230, 230, 226]), (Part::Car, [30, 32, 34])];
    let cars = cars.map(|(p, c)| s.ty(part(&format!("車 {} {:02x}{:02x}{:02x}", p.info().name, c[0], c[1], c[2]), p, p.info().size, Some(c))));
    for (i, t) in street::furnish(land, trees, blocked).into_iter().enumerate() {
        let r = pick(i, 21);
        let id = match t.of {
            Thing::Tree => tree[(r * 3.0) as usize],
            Thing::Yard => yard[(r * 2.0) as usize],
            Thing::Hedge => hedge,
            Thing::Lamp | Thing::Median => lamp,
            Thing::Person => people[(r * people.len() as f64) as usize],
            Thing::Car => cars[(r * cars.len() as f64) as usize],
        };
        s.b.object(id, (t.at * 1000.0).round(), snap(t.angle, if matches!(t.of, Thing::Tree | Thing::Yard) { 45.0 } else { 5.0 }));
    }
    // 公園の木は、間隔を空けて散らす
    let mut used = Spread::new();
    let mut spots: Vec<_> = green.0.iter().copied().collect();
    spots.sort_unstable();
    for (i, k) in spots.iter().enumerate() {
        let p = (DVec2::new(k.0 as f64, k.1 as f64) + DVec2::new(pick(i, 31), pick(i, 32))) * Green::STEP;
        if pick(i, 33) < 0.45 && green.has(p) && used.clear(p, 8.0) && [DVec2::X, DVec2::Y, -DVec2::X, -DVec2::Y].iter().all(|d| !blocked(p + *d * 4.0)) {
            used.add(p);
            s.b.object(wood[(pick(i, 34) * 3.0) as usize], (p.extend(land.z(p)) * 1000.0).round(), snap(pick(i, 35) * 360.0, 45.0));
        }
    }

    // ---- 視点 ----
    s.shot("桜田通り 南を見る", [82.0, 146.0, 9.6], -115.5, 9.0, |s| (s.hour, s.lens, s.haze) = (12.5, 20.0, 0.6));
    s.shot("桜田通り 北を見る", [-97.0, -222.0, 9.2], 66.0, 9.0, |s| (s.hour, s.lens, s.haze) = (13.0, 20.0, 0.6));
    s.shot("霞が関の交差点の上から", [-90.0, -215.0, 60.0], 64.0, -8.0, |s| (s.hour, s.lens, s.haze) = (13.0, 22.0, 0.3));
    s.shot("上空から", [-190.0, -560.0, 300.0], 72.0, -32.0, |s| (s.hour, s.lens, s.haze) = (13.0, 24.0, 0.1));
    s.shot("法務省旧本館", [150.0, 268.0, 9.3], -28.0, 14.0, |s| (s.month, s.day, s.hour, s.lens, s.haze, s.glow) = (6, 10, 15.3, 19.0, 0.4, 0.1));
    s.b.items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_steps_are_dropped_from_outlines() {
        let p = DVec2::new;
        // 40m×20m の長方形に、1m の出入りがある
        let r = [p(0., 0.), p(40., 0.), p(40., 20.), p(25., 20.), p(25., 21.), p(15., 21.), p(15., 20.), p(0., 20.)];
        let c = coarse(&r, 2.0);
        assert_eq!(c.len(), 4, "{c:?}");
        assert!((crate::roof::area(&c) - 800.0).abs() < 45.0);
    }

    #[test]
    fn names_choose_the_look() {
        assert!(look("中央合同庁舎第5号館 本館", 0) == look("厚生労働省 第5号館 本館", 3));
        assert!(look("中央合同庁舎第5号館 別館", 0) != look("中央合同庁舎第5号館 本館", 0));
        assert!(KNOWN.iter().map(|k| k.1).chain(COMMON).all(|k| (1..=FINISHES.len()).contains(&(k.finish as usize))));
    }

    #[test]
    fn the_red_brick_building_is_closed_at_the_eaves() {
        let r = crate::build::corners(DVec2::ZERO, DVec2::new(90.0, 20.0));
        // 位置の合わない建物には、正面の張り出しを付けない
        let plain = red_brick(&r, 7.0);
        assert!(plain.copper.idx.is_empty() && !plain.stone.idx.is_empty());
        // 屋根は、壁より少し外まで覆う
        assert!(plain.slate.seen_from_above() > 91.0 * 21.0 - 0.1, "{}", plain.slate.seen_from_above());
        let mut front = Brick::default();
        front.pavilion(FRONT, 15.0, 7.0, 7.0, 3);
        front.loggia(FRONT, 7.0);
        // 円柱は、正面の外側（西）に並ぶ
        let mid = (FRONT[0] + FRONT[1]) / 2.0;
        let west = front.stone.pos.iter().filter(|p| (p.truncate() - mid).dot(DVec2::new(-0.887, 0.46)) > 1.5).count();
        assert!(west > 500, "{west}");
    }
}
