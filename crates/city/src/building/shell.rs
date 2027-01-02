//! 建物の外形に窓割りを付ける。長さは m。
//! 元のデータの壁は1枚の平らな面なので、面全体を窓とし、その手前に柱型と腰壁の箱を並べて凹凸を作る。

use crate::gml::{Face, Side};
use crate::landmark::{self, Carved, Parts};
use crate::site::Skin;
use crate::soup::{Soup, normal};
use light_bim::geometry::{BASE, LOWE, TINT, WINDOW};
use light_bim::roof;
use glam::{DVec2, DVec3};

/// 外壁の窓割りの決め方。長さは m。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    /// 階の高さと、1階の高さの目安
    pub floor: f64,
    pub ground: f64,
    /// 柱型の間隔と幅。間隔が 0 なら、柱型を付けない（横に連続する窓）。
    pub bay: f64,
    pub pier: f64,
    /// 腰壁の高さ
    pub band: f64,
    /// 柱型と腰壁の出
    pub deep: f64,
    pub lift: f64,
    /// 柱型の間を2つに分ける、細い柱の幅。0 なら分けない。
    pub split: f64,
    /// これより幅の狭い壁は、両脇を窓のない壁にし、中央に横長の窓だけを並べる。0 なら区別しない。
    pub gable: f64,
    pub relief: Relief,
}

/// 柱型を縦に通すほかに、壁の手前に付けられる形
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Relief {
    Straight,
    /// 柱型の位置を、階ごとに半分ずつずらす
    Stagger,
    /// 階ごとにずらした柱型を、対角線で折れた薄い板にする
    Slant,
    /// 壁全体を、三角形に折れたガラスにする。折れの出は、足元で最も大きく、この高さで 0 になる。
    Fold(f64),
}

/// 縦横の格子に窓が並ぶ外壁
pub const GRID: Style = Style { floor: 3.8, ground: 4.6, bay: 3.6, pier: 1.3, band: 1.7, deep: 0.35, lift: 0.28, split: 0.0, gable: 0.0, relief: Relief::Straight };
/// 横に連続する窓
pub const RIBBON: Style = Style { floor: 3.8, ground: 4.6, bay: 0.0, pier: 0.0, band: 1.8, deep: 0.0, lift: 0.3, split: 0.0, gable: 0.0, relief: Relief::Straight };
/// 縦の線を強調した外壁
pub const FINS: Style = Style { floor: 3.9, ground: 5.5, bay: 3.2, pier: 0.7, band: 1.2, deep: 0.6, lift: 0.15, split: 0.0, gable: 0.0, relief: Relief::Straight };
/// ガラスの外壁
pub const GLAZED: Style = Style { floor: 4.0, ground: 5.5, bay: 1.8, pier: 0.12, band: 0.35, deep: 0.16, lift: 0.1, split: 0.0, gable: 0.0, relief: Relief::Straight };
/// 石やれんがの外壁に、小さめの窓があいた古い建物
pub const MASONRY: Style = Style { floor: 4.4, ground: 5.0, bay: 3.6, pier: 2.1, band: 1.9, deep: 0.3, lift: 0.3, split: 0.0, gable: 0.0, relief: Relief::Straight };

/// 建物1棟の立体。wall は外壁（窓を含む）、top は屋上と屋根。
#[derive(Default)]
pub struct Shell {
    pub wall: Soup,
    pub top: Soup,
    /// 建物の一部だけ外観の違う外壁
    pub coats: Vec<(Skin, Soup)>,
}

/// 建物の外観：全体の窓割り、部分ごとの外観、足元のくぼみ
#[derive(Clone, Default)]
pub struct Look<'a> {
    pub style: Style,
    pub parts: Parts,
    pub cut: Option<&'a Carved>,
    /// 屋上の塔屋と設備を、別に作る（rooftop.rs）
    pub plain: bool,
    /// 屋上の物だけを、別に置く（gear.rs）
    pub clear: bool,
}

impl Default for Style {
    fn default() -> Style {
        GRID
    }
}

impl From<&Style> for Look<'_> {
    fn from(s: &Style) -> Self {
        Look { style: *s, ..Default::default() }
    }
}

impl Shell {
    fn coat(&mut self, k: &Skin) -> &mut Soup {
        // 窓割りが違っても、仕上げと色が同じなら、同じ部材にまとめる
        let same = |a: &Skin| (a.finish, a.tint, a.joint) == (k.finish, k.tint, k.joint);
        let i = self.coats.iter().position(|c| same(&c.0)).unwrap_or_else(|| {
            self.coats.push((*k, Soup::default()));
            self.coats.len() - 1
        });
        &mut self.coats[i].1
    }

    /// 壁を1枚加える。外観の変わる高さで切り分け、足元のくぼみの所は除く。
    fn clad(&mut self, rings: &[Vec<DVec3>], look: &Look, z: f64, open: Option<&[f64]>) {
        let above = look.cut.map(|c| rings.iter().map(|r| landmark::slice(r, c.z, f64::MAX)).filter(|r| r.len() > 2).collect::<Vec<_>>());
        let rings = above.as_deref().unwrap_or(rings);
        if rings.is_empty() {
            return;
        }
        if look.parts.is_empty() {
            return wall(&mut self.wall, rings, &look.style, z, open, NARROW);
        }
        for (piece, part) in look.parts.split(rings) {
            let Some(p) = part else {
                wall(&mut self.wall, &piece, &look.style, z, open, NARROW);
                continue;
            };
            let s = Style { floor: look.style.floor, ground: look.style.ground, ..p.skin.style };
            wall(self.coat(&p.skin), &piece, &s, z, open, 0.4);
            if s.relief == Relief::Slant {
                hedges(self.coat(&Skin { tint: [84, 104, 58], finish: 11, joint: [0.0; 2], style: s }), &piece, &s, z, open);
            }
            if let Some((tint, tall, deep)) = p.trim {
                rim(self.coat(&Skin { tint, finish: 1, joint: [0.0; 2], style: s }), &piece, &s, z, open, tall, deep);
            }
        }
    }

    /// 足元のくぼみの、奥の壁と天井
    fn recess(&mut self, look: &Look, z: f64, open: Option<&[f64]>) {
        let Some(c) = look.cut else { return };
        let inner = Look { cut: None, ..look.clone() };
        for q in c.walls(z) {
            self.clad(&[q], &inner, z, open);
        }
        c.soffit(&mut self.wall);
    }
}

type Span = (f64, f64);

/// 輪郭のうち、2つ目の座標が at の線の上にある範囲
fn spans(rings: &[Vec<DVec2>], at: f64) -> Vec<Span> {
    let mut hit: Vec<f64> = vec![];
    for r in rings {
        for i in 0..r.len() {
            let (a, b) = (r[i], r[(i + 1) % r.len()]);
            if (a.y > at) != (b.y > at) {
                hit.push(a.x + (at - a.y) / (b.y - a.y) * (b.x - a.x));
            }
        }
    }
    hit.sort_by(f64::total_cmp);
    hit.chunks_exact(2).map(|h| (h[0], h[1])).collect()
}

/// 両方に含まれる範囲
fn both(a: &[Span], b: &[Span]) -> Vec<Span> {
    a.iter().flat_map(|p| b.iter().map(move |q| (p.0.max(q.0), p.1.min(q.1)))).filter(|s| s.1 - s.0 > 0.05).collect()
}

/// 窓を付けるのに必要な、壁の幅と高さ
const NARROW: f64 = 3.0;
const SHORT: f64 = 3.0;

/// 階の床の高さ。1階を除く。階の高さは、足元 z から top までを割り切る値にする。
pub fn levels(s: &Style, z: f64, top: f64) -> Vec<f64> {
    let count = ((top - z - s.ground) / s.floor).round().max(0.0);
    let step = if count > 0.0 { (top - z - s.ground) / count } else { s.floor };
    (0..count as usize).map(|k| z + s.ground + k as f64 * step).collect()
}

/// 1枚の壁の面。位置は、面の上の横の距離と高さ（m）で表す。
struct Plane {
    /// 横の距離と高さが 0 の点
    foot: DVec3,
    /// 横の向きと、外への向き
    u: DVec3,
    n: DVec3,
    /// 面の内側へ延ばす厚さ。中が見える建物だけで使う。
    back: f64,
}

impl Plane {
    /// 横の範囲 a、高さの範囲 b の板を、面から d だけ外へ出す。中が見えるときは、裏の面でもふさぐ。
    fn put(&self, out: &mut Soup, a: Span, b: Span, d: f64) {
        let (o, w, h) = (self.foot + self.u * a.0 + DVec3::Z * b.0 - self.n * self.back, self.u * (a.1 - a.0), DVec3::Z * (b.1 - b.0));
        out.slab(o, w, h, self.n * (d + self.back), BASE);
        if self.back > 0.0 {
            out.face(&[vec![o, o + h, o + w + h, o + w]], BASE);
        }
    }
}

/// 1枚の壁。z は建物の足元の高さ。
/// open は、中に躯体がある建物の階の高さ。窓を透けるガラスにし、柱型と腰壁に、室内から見える裏の面も付ける。
/// slim は、窓を付けるのに必要な壁の幅。
fn wall(out: &mut Soup, rings: &[Vec<DVec3>], s: &Style, z: f64, open: Option<&[f64]>, slim: f64) {
    let n = normal(&rings[0]).normalize_or_zero();
    let u = DVec3::Z.cross(n).normalize_or_zero();
    let flat: Vec<Vec<DVec2>> = rings.iter().map(|r| r.iter().map(|p| DVec2::new(p.dot(u), p.z)).collect()).collect();
    let (lo, hi) = crate::land::bounds(flat[0].iter().copied());
    // 中が見える建物では、曲面を分けた細い壁にも窓を付ける
    let slim = if open.is_some() { 0.4 } else { slim };
    if n.z.abs() > 0.05 || hi.x - lo.x < slim || hi.y - lo.y < SHORT {
        if open.is_some() {
            out.face(&rings.iter().map(|r| r.iter().rev().map(|p| *p - n * 0.05).collect()).collect::<Vec<_>>(), BASE);
        }
        return out.face(rings, BASE);
    }
    if let Relief::Fold(high) = s.relief {
        // 四角い面だけを折る
        if rings.len() == 1 && rings[0].len() == 4 && hi.x - lo.x > s.bay * 0.6 {
            let o = n * rings[0][0].dot(n) + u * lo.x + DVec3::Z * lo.y;
            return landmark::folds(out, o, u, hi - lo, n, DVec2::new(s.bay, s.floor * 2.0), s.deep, (z, z + high));
        }
    }
    // 柱型の細いガラス張りの外壁には、空を映す熱線反射ガラスを使う
    let pane = if s.pier < 0.4 && s.bay > 0.0 && s.band < 1.5 { TINT } else { LOWE };
    out.face(rings, if open.is_some() { pane } else { WINDOW });
    // 中が見えるときは、ガラスの内側まで厚みを持たせる
    let on = Plane { foot: n * rings[0][0].dot(n), u, n, back: if open.is_some() { 0.12 } else { 0.0 } };
    let turned: Vec<Vec<DVec2>> = flat.iter().map(|r| r.iter().map(|p| DVec2::new(p.y, p.x)).collect()).collect();
    // 腰壁：階ごとに1本。階の高さは、建物の高さをちょうど割り切る値にする。
    let top = hi.y;
    let floors = open.map_or_else(|| levels(s, z, top), |f| f.iter().copied().filter(|f| *f < top - 1.5).collect());
    let bands_at = floors.clone();
    let mut bands: Vec<Span> = floors.into_iter().map(|f| (f - s.band * 0.45, f + s.band * 0.55)).collect();
    bands.push((z - 2.0, z + 0.5));
    bands.push((top - (s.band * 0.6).max(0.5), top));
    for b in bands {
        let b = (b.0.max(lo.y), b.1.min(hi.y));
        if b.1 - b.0 < 0.1 {
            continue;
        }
        for a in both(&spans(&flat, b.0 + 0.01), &spans(&flat, b.1 - 0.01)) {
            on.put(out, (a.0 - s.lift, a.1 + s.lift), b, s.lift);
        }
    }
    // 柱型：両端には必ず立てる
    let wide = hi.x - lo.x;
    if wide < NARROW {
        // 曲面の途中：柱型は片側だけに、間隔に応じて立てる
        if s.bay > 0.0 && s.bay < 2.0 {
            for b in both(&spans(&turned, lo.x + 0.01), &spans(&turned, (lo.x + s.pier.min(wide * 0.6)) - 0.01)) {
                on.put(out, (lo.x, lo.x + s.pier.min(wide * 0.6)), b, s.deep);
            }
        }
        return;
    }
    let gable = wide < s.gable;
    let edge = if gable { wide * 0.24 } else { s.pier.max(0.5) };
    let deep = if s.bay > 0.0 { s.deep } else { s.lift - 0.03 };
    let mut piers = vec![(lo.x, lo.x + edge, deep), (hi.x - edge, hi.x, deep)];
    if s.bay > 0.0 && !gable {
        let n = ((wide - edge) / s.bay).round().max(1.0);
        let step = (wide - edge) / n;
        let at = |k: f64| lo.x + edge / 2.0 + k * step;
        let around = |c: f64, w: f64, d: f64| (c - w / 2.0, c + w / 2.0, d);
        piers.extend((1..n as usize).map(|k| around(at(k as f64), s.pier, deep)));
        if s.split > 0.0 {
            piers.extend((0..n as usize).map(|k| around(at(k as f64 + 0.5), s.split, deep * 0.6)));
        }
    }
    if s.relief != Relief::Straight && s.bay > 0.0 {
        // 両端のほかは、階の間ごとに、位置をずらして立てる
        piers.truncate(2);
        let mut cuts = vec![lo.y.max(z)];
        cuts.extend(bands_at.iter().copied().filter(|f| *f > z + 0.5 && *f < top - 1.0));
        cuts.push(top);
        staggered(out, &on, s, &turned, &cuts, (lo.x, hi.x), edge);
    }
    for (x0, x1, d) in piers {
        for b in both(&spans(&turned, x0 + 0.01), &spans(&turned, x1 - 0.01)) {
            on.put(out, (x0, x1), b, d);
        }
    }
}

/// 階の間（cuts）ごとに、半分ずつ位置をずらして立てる柱型。`Relief::Slant` なら、対角線で折れた板にする。
/// 折れた板は、2つの面の向きが違うので、光の当たり方に差が出て、外壁に細かい明暗が付く。edge は、両端の柱型の幅（m）。
fn staggered(out: &mut Soup, on: &Plane, s: &Style, turned: &[Vec<DVec2>], cuts: &[f64], (left, right): Span, edge: f64) {
    let wide = right - left;
    let count = ((wide - edge) / s.bay).round().max(1.0);
    let step = (wide - edge) / count;
    for (k, c) in cuts.windows(2).enumerate() {
        for i in 0..count as usize {
            let c0 = left + edge / 2.0 + (i as f64 + if k % 2 == 0 { 0.0 } else { 0.5 }) * step;
            let (x0, x1) = (c0.max(left + edge), (c0 + s.pier).min(right - edge));
            if x1 - x0 > 0.2 {
                for b in both(&spans(turned, x0 + 0.01), &spans(turned, x1 - 0.01)) {
                    let b = (b.0.max(c[0]), b.1.min(c[1]));
                    if b.1 - b.0 > 0.3 && s.relief == Relief::Slant {
                        // 対角線で折れた板。右下の角を、最も外へ出す。
                        let p = |x: f64, y: f64, d: f64| on.foot + on.u * x + DVec3::Z * y + on.n * d;
                        let q = [p(x0, b.0, 0.12), p(x1, b.0, s.deep), p(x1, b.1, 0.12), p(x0, b.1, s.deep * 0.45)];
                        for t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
                            out.face(&[t.to_vec()], BASE);
                            out.face(&[t.iter().rev().map(|p| *p - on.n * 0.03).collect()], BASE);
                        }
                    } else if b.1 - b.0 > 0.3 {
                        on.put(out, (x0, x1), b, s.deep);
                    }
                }
            }
        }
    }
}

/// 折れた板の間の開口の足元に、ところどころ置く植栽
fn hedges(out: &mut Soup, rings: &[Vec<DVec3>], s: &Style, z: f64, open: Option<&[f64]>) {
    let n = normal(&rings[0]).normalize_or_zero();
    let u = DVec3::Z.cross(n).normalize_or_zero();
    let (lo, hi) = crate::land::bounds(rings[0].iter().map(|p| DVec2::new(p.dot(u), p.z)));
    let (foot, wide) = (n * rings[0][0].dot(n), s.bay - s.pier - 0.3);
    let floors = open.map_or_else(|| levels(s, z, hi.y), <[f64]>::to_vec);
    for (k, f) in floors.into_iter().enumerate().filter(|f| f.1 > lo.y && f.1 < hi.y - 2.5) {
        for i in 0..((hi.x - lo.x) / s.bay) as usize {
            if crate::street::pick(i * 37 + k * 1009, 412) < 0.3 {
                let x = lo.x + (i as f64 + if k % 2 == 0 { 0.62 } else { 0.12 }) * s.bay;
                out.slab(foot + u * x + DVec3::Z * (f + s.band * 0.5), u * wide, DVec3::Z * (0.5 + 0.5 * crate::street::pick(i, 413 + k)), n * 0.42, BASE);
            }
        }
    }
}

/// 階の高さを回る帯。高さ tall、出 deep。
fn rim(out: &mut Soup, rings: &[Vec<DVec3>], s: &Style, z: f64, open: Option<&[f64]>, tall: f64, deep: f64) {
    let n = normal(&rings[0]).normalize_or_zero();
    let u = DVec3::Z.cross(n).normalize_or_zero();
    let flat: Vec<Vec<DVec2>> = rings.iter().map(|r| r.iter().map(|p| DVec2::new(p.dot(u), p.z)).collect()).collect();
    let (lo, hi) = crate::land::bounds(flat[0].iter().copied());
    let foot = n * rings[0][0].dot(n);
    let floors = open.map_or_else(|| levels(s, z, hi.y), <[f64]>::to_vec);
    for f in floors.into_iter().chain([hi.y - tall / 2.0]).filter(|f| *f - tall / 2.0 > lo.y - 0.01 && *f + tall / 2.0 < hi.y + 0.01) {
        for a in spans(&flat, f) {
            out.slab(foot + u * (a.0 - deep) + DVec3::Z * (f - tall / 2.0), u * (a.1 - a.0 + deep * 2.0), DVec3::Z * tall, n * deep, BASE);
        }
    }
}

/// 面の集まりでできた建物。z は足元の高さ。
pub fn from_faces(faces: &[Face], s: &Style, z: f64, open: Option<&[f64]>) -> Shell {
    dressed(faces, &s.into(), z, open)
}

/// 部分ごとの外観を付けた、面の集まりでできた建物
pub fn dressed(faces: &[Face], look: &Look, z: f64, open: Option<&[f64]>) -> Shell {
    let mut out = Shell::default();
    for f in faces {
        let n = normal(&f.rings[0]).normalize_or_zero();
        // 底の面は見えない
        if f.side == Side::Ground || n.z < -0.9 {
            continue;
        }
        if n.z > 0.05 || f.side == Side::Roof { out.top.face(&f.rings, BASE) } else { out.clad(&f.rings, look, z, open) }
    }
    out.recess(look, z, open);
    out
}

/// 重なった点と、一直線上にある点を除く（roof.rs は mm で計算する）
fn clean(r: &[DVec2]) -> Vec<DVec2> {
    let r: Vec<DVec2> = r.iter().map(|p| *p * 1000.0).collect();
    roof::simplify(&r).into_iter().map(|p| p / 1000.0).collect()
}

fn lift(r: &[DVec2], z: f64) -> Vec<DVec3> {
    r.iter().map(|p| p.extend(z)).collect()
}

/// 輪郭の向きに沿った壁の面。外周が反時計回りなら外を、時計回りなら内を向く。
fn sides(r: &[DVec2], z: (f64, f64)) -> Vec<Vec<DVec3>> {
    (0..r.len()).map(|i| (r[i], r[(i + 1) % r.len()])).map(|(a, b)| vec![a.extend(z.0), b.extend(z.0), b.extend(z.1), a.extend(z.1)]).collect()
}

/// パラペットの厚さと高さ
pub const PARAPET: (f64, f64) = (0.45, 1.1);

/// 輪郭を z.0 から z.1 まで立ち上げた、平らな屋上の建物
pub fn from_outline(outline: &[DVec2], holes: &[Vec<DVec2>], s: &Style, z: (f64, f64), open: Option<&[f64]>) -> Shell {
    raised(outline, holes, &s.into(), z, open)
}

/// 輪郭を立ち上げた建物の、屋上の高さ。パラペットの作れない輪郭では、上端と同じになる。
pub fn roof_z(outline: &[DVec2], z: (f64, f64)) -> f64 {
    let inner = roof::expand(&clean(outline), -PARAPET.0);
    if z.1 - z.0 > 6.0 && roof::is_simple(&inner) && roof::area(&inner) > 0.0 { z.1 - PARAPET.1 } else { z.1 }
}

/// 部分ごとの外観を付けた、輪郭を立ち上げた建物
pub fn raised(outline: &[DVec2], holes: &[Vec<DVec2>], look: &Look, z: (f64, f64), open: Option<&[f64]>) -> Shell {
    let mut out = Shell::default();
    let outer = clean(outline);
    for r in std::iter::once(&outer).chain(holes) {
        for q in sides(r, z) {
            out.clad(&[q], look, z.0 + 1.0, open);
        }
    }
    out.recess(look, z.0, open);
    // 屋上は、パラペットの分だけ低い。内側へ縮めた輪郭が作れないときは、低くしない。
    let mut inner = roof::expand(&outer, -PARAPET.0);
    let mut sound = roof::is_simple(&inner) && roof::area(&inner) > 0.0;
    if look.plain && !sound {
        // 曲がった輪郭では、短い辺がつぶれるので、多角形の演算で縮める
        let r = [light_bim::region::Region { outline: outer.iter().map(|p| [p.x * 1000.0, p.y * 1000.0]).collect(), holes: vec![] }];
        let list = light_bim::region::grow(&r, -PARAPET.0 * 1000.0);
        if let Some(r) = list.into_iter().max_by(|a, b| a.area().total_cmp(&b.area())) {
            inner = light_bim::region::points(&r.outline).into_iter().map(|p| p / 1000.0).collect();
            sound = true;
        }
    }
    let sunk = z.1 - z.0 > 6.0 && sound;
    let top = if sunk { z.1 - PARAPET.1 } else { z.1 };
    if sunk {
        let hole: Vec<DVec2> = inner.iter().rev().copied().collect();
        // 別に作る屋上では、笠木が上の面を覆う
        if !look.plain {
            out.wall.face(&[lift(&outer, z.1), lift(&hole, z.1)], BASE);
        }
        for q in sides(&hole, (top, z.1)) {
            out.wall.face(&[q], BASE);
        }
    }
    let mut rings = vec![lift(if sunk { &inner } else { &outer }, top)];
    rings.extend(holes.iter().map(|h| lift(h, top)));
    out.top.face(&rings, BASE);
    if sunk && z.1 - z.0 > 15.0 && !look.plain && !look.clear {
        penthouse(&mut out, &inner, holes, top);
    }
    out
}

/// 屋上の塔屋と設備。輪郭からはみ出さない所にだけ置く。
fn penthouse(out: &mut Shell, r: &[DVec2], holes: &[Vec<DVec2>], z: f64) {
    let a = DVec2::from_angle(axis(r));
    let local: Vec<DVec2> = r.iter().map(|p| DVec2::new(p.dot(a), p.dot(a.perp()))).collect();
    let (lo, hi) = crate::land::bounds(local.iter().copied());
    let fits = |c: DVec2, h: DVec2| {
        let at = |i: f64, j: f64| {
            let q = c + h * DVec2::new(i, j);
            a * q.x + a.perp() * q.y
        };
        let ok = |p: DVec2| crate::land::inside(p, r) && !holes.iter().any(|h| crate::land::inside(p, h));
        [-1.15, -0.5, 0.0, 0.5, 1.15].iter().all(|i| [-1.15, 0.0, 1.15].iter().all(|j| ok(at(*i, *j))))
    };
    let size = hi - lo;
    let mut put = |c: DVec2, h: DVec2, tall: f64| {
        let o = a * c.x + a.perp() * c.y;
        out.wall.block(o.extend(z), a, (-h).extend(0.0), h.extend(tall), BASE);
    };
    // 大きい順に試し、最初に収まった所に塔屋を置く
    // Rust の文法：'find: は、繰り返しに付ける名前。内側の繰り返しから break 'find と書くと、外側の繰り返しまで一度に抜ける。
    'find: for k in [0.22, 0.16, 0.1] {
        for (i, j) in [(0.5, 0.5), (0.35, 0.5), (0.65, 0.5), (0.5, 0.3), (0.5, 0.7), (0.25, 0.25), (0.75, 0.75), (0.25, 0.75), (0.75, 0.25)] {
            let (c, h) = (lo + size * DVec2::new(i, j), size * k);
            if h.min_element() > 1.5 && fits(c, h) {
                put(c, h, 5.0);
                break 'find;
            }
        }
    }
    for i in 0..12 {
        let c = lo + size * DVec2::new((0.13 + i as f64 * 0.618).fract(), (0.4 + i as f64 * 0.382).fract());
        let h = DVec2::new(1.6, 1.0) * (1.0 + 0.3 * (i % 3) as f64);
        if fits(c, h) {
            put(c, h, 1.6 + 0.4 * (i % 2) as f64);
        }
    }
}

/// いちばん長い辺の向き（ラジアン、0〜90度）
pub fn axis(r: &[DVec2]) -> f64 {
    let d = (0..r.len()).map(|i| r[(i + 1) % r.len()] - r[i]).max_by(|a, b| a.length_squared().total_cmp(&b.length_squared())).unwrap_or(DVec2::X);
    d.to_angle().rem_euclid(std::f64::consts::FRAC_PI_2)
}

/// 腰から上が急な勾配の屋根（マンサード屋根）。下の勾配の部分の奥行きと高さ、上の部分の勾配を指定する。
pub fn mansard(outline: &[DVec2], z: f64, low: (f64, f64), slope: f64) -> Soup {
    let mut out = Soup::default();
    let outer = roof::expand(&clean(outline), 0.5);
    let inner = roof::expand(&outer, -low.0);
    let n = outer.len();
    if inner.len() != n || !roof::is_simple(&inner) {
        out.face(&[lift(&outer, z)], BASE);
        return out;
    }
    for i in 0..n {
        let j = (i + 1) % n;
        out.face(&[vec![outer[i].extend(z), outer[j].extend(z), inner[j].extend(z + low.1), inner[i].extend(z + low.1)]], BASE);
    }
    let wide: Vec<DVec2> = inner.iter().map(|p| *p * 1000.0).collect();
    for f in roof::faces(&wide) {
        let (a, b) = (inner[f.edge], inner[(f.edge + 1) % n]);
        let up = (b - a).normalize_or_zero().perp();
        let ring = f.outline.iter().map(|p| *p / 1000.0).map(|p| p.extend(z + low.1 + (p - a).dot(up).max(0.0) * slope)).collect();
        out.face(&[ring], BASE);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(w: f64, d: f64) -> Vec<DVec2> {
        light_bim::build::corners(DVec2::ZERO, DVec2::new(w, d))
    }

    #[test]
    fn walls_get_windows_only_when_large_enough() {
        let big = from_outline(&rect(30.0, 20.0), &[], &GRID, (0.0, 20.0), None);
        assert!(big.wall.mat.contains(&WINDOW) && !big.top.idx.is_empty());
        let hut = from_outline(&rect(2.5, 2.0), &[], &GRID, (0.0, 2.6), None);
        assert!(!hut.wall.mat.contains(&WINDOW));
        // 屋上の面積：パラペットの内側が低くなり、穴はあいたまま
        let court = vec![vec![DVec2::new(10.0, 8.0), DVec2::new(10.0, 12.0), DVec2::new(20.0, 12.0), DVec2::new(20.0, 8.0)]];
        let s = from_outline(&rect(30.0, 20.0), &court, &GRID, (0.0, 12.0), None);
        assert!((s.top.seen_from_above() - (29.1 * 19.1 - 40.0)).abs() < 1e-6, "{}", s.top.seen_from_above());
    }

    #[test]
    fn folded_boards_stay_on_the_wall() {
        // 板の枚数が多くても、折れの深さより外へは出ず、壁の範囲からもはみ出さない
        let p = |x: f64, z: f64| DVec3::new(x, 0.0, z);
        let style = Style { relief: Relief::Slant, bay: 2.7, pier: 1.75, deep: 0.6, lift: 0.08, ..GRID };
        let mut s = Soup::default();
        wall(&mut s, &[vec![p(0., 0.), p(40., 0.), p(40., 30.), p(0., 30.)]], &style, 0.0, None, NARROW);
        assert!(s.pos.iter().all(|q| q.y > -0.61 && q.y < 0.1 && q.x > -0.1 && q.x < 40.1 && q.z < 30.1));
        assert!(s.pos.iter().any(|q| q.y < -0.59));
    }

    #[test]
    fn piers_stay_inside_the_wall() {
        // 右上が欠けた壁。欠けた所には、柱型も腰壁も出ない。
        let p = |x: f64, z: f64| DVec3::new(x, 0.0, z);
        let mut s = Soup::default();
        wall(&mut s, &[vec![p(0., 0.), p(24., 0.), p(24., 10.), p(12., 10.), p(12., 30.), p(0., 30.)]], &GRID, 0.0, None, NARROW);
        assert!(s.pos.iter().all(|q| q.z < 10.01 || q.x < 12.0 + GRID.lift + 0.01), "欠けた所に部材がある");
        assert!(s.pos.iter().all(|q| q.y < 1e-9 && q.y > -GRID.deep - 1e-9), "壁の裏へ出ている");
    }

    #[test]
    fn mansard_roofs_cover_the_outline() {
        let s = mansard(&rect(30.0, 12.0), 10.0, (1.5, 3.5), 0.5);
        assert!((s.seen_from_above() - 31.0 * 13.0).abs() < 0.01, "{}", s.seen_from_above());
        let top = s.pos.iter().map(|p| p.z).fold(0.0, f64::max);
        assert!((top - (13.5 + 5.0 * 0.5)).abs() < 1e-3, "{top}");
    }
}
