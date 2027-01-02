//! 街の中心に建つ塔の外観。白い板の外壁と鏡面のガラスを組み合わせ、面取り、斜めの屋根、筋交い、アンテナで輪郭を変える。
//! 特定の作品の設定画を写したものではなく、形はこの中で決めている。長さは m。

use crate::classic::lathe;
use crate::shell::{FINS, GLAZED, GRID, RIBBON, Style};
use crate::site::{METAL, SLAB, Skin, skin};
use crate::soup::Soup;
use crate::street::pick;
use light_bim::build::corners;
use light_bim::geometry::BASE;
use glam::{DVec2, DVec3, dvec2, dvec3};

/// 外観の種類の数と、いちばん高い双塔に使う種類
pub const KINDS: usize = 8;
pub const TWIN: usize = 8;
/// 塔の上端から、アンテナの先までの高さの上限
pub const MAST: f64 = 24.0;

/// 窓割りのある段：輪郭、高さの範囲、外観
pub struct Tier {
    pub ring: Vec<DVec2>,
    pub z: (f64, f64),
    pub look: Skin,
}

/// 塔1棟。中心を原点とし、足元を高さ 0 とする。
#[derive(Default)]
pub struct Spire {
    pub tiers: Vec<Tier>,
    /// 白い板、鏡面のガラス、暗い金属、細いアンテナ
    pub white: Soup,
    pub mirror: Soup,
    pub dark: Soup,
    pub mast: Soup,
}

pub const PLATE: [u8; 3] = [234, 238, 240];
/// 白い板の間に、細い横長の窓が並ぶ外壁
const SLIT: Style = Style { floor: 4.2, ground: 6.0, bay: 0.0, band: 3.1, lift: 1.5, ..RIBBON };
/// 目地だけが見える、窓のほとんどない外壁
const BLANK: Style = Style { floor: 8.4, ground: 8.4, bay: 0.0, band: 7.9, lift: 0.1, ..RIBBON };
/// 白い板に、縦長の窓を並べた外壁
const SLOT: Style = Style { floor: 4.2, ground: 6.0, bay: 4.2, pier: 2.9, band: 0.9, deep: 0.4, ..GRID };

const fn white(style: Style) -> Skin {
    skin(1, [232, 236, 238], METAL, style)
}
const fn pale(style: Style) -> Skin {
    skin(1, [212, 221, 226], METAL, style)
}
const GLASS: Skin = skin(6, [96, 138, 184], METAL, Style { floor: 4.2, ground: 6.0, bay: 2.8, pier: 0.12, band: 0.3, ..GLAZED });
const SHADE: Skin = skin(14, [120, 132, 142], SLAB, SLIT);

/// 角を cut だけ落とした長方形
pub fn octagon(h: DVec2, cut: f64) -> Vec<DVec2> {
    let (x, y, c) = (h.x, h.y, cut);
    [(c - x, -y), (x - c, -y), (x, c - y), (x, y - c), (x - c, y), (c - x, y), (-x, y - c), (-x, c - y)].map(|p| dvec2(p.0, p.1)).to_vec()
}

fn rect(x: (f64, f64), y: (f64, f64)) -> Vec<DVec2> {
    corners(dvec2(x.0, y.0), dvec2(x.1, y.1))
}

/// 下の輪郭 a と上の輪郭 b をつなぐ側面。点の数は同じにする。
fn loft(out: &mut Soup, a: &[DVec2], z0: f64, b: &[DVec2], z1: f64) {
    for i in 0..a.len() {
        let j = (i + 1) % a.len();
        let q = [a[i].extend(z0), a[j].extend(z0), b[j].extend(z1), b[i].extend(z1)];
        // 平らでない面にならないように、三角形に分ける
        out.face(&[vec![q[0], q[1], q[2]]], BASE);
        out.face(&[vec![q[0], q[2], q[3]]], BASE);
    }
}

/// 面の上に置く、a から b までの帯。n は面の外向き、wide は帯の幅、deep は出。
fn strut(out: &mut Soup, a: DVec3, b: DVec3, n: DVec3, wide: f64, deep: f64) {
    let u = b - a;
    let v = n.cross(u).normalize_or_zero() * wide;
    out.slab(a - v / 2.0, u, v, n * deep, BASE);
}

impl Spire {
    fn tier(&mut self, ring: Vec<DVec2>, z: (f64, f64), look: Skin) {
        self.tiers.push(Tier { ring, z, look });
    }

    /// x の向き（side は 1 か -1）の面に張る、鏡面のガラスと、その横の目地
    fn pane(&mut self, side: f64, x: f64, y: (f64, f64), z: (f64, f64), gap: f64) {
        let mut q = vec![dvec3(side * x, y.0, z.0), dvec3(side * x, y.1, z.0), dvec3(side * x, y.1, z.1), dvec3(side * x, y.0, z.1)];
        if side < 0.0 {
            q.reverse();
        }
        self.mirror.face(&[q], BASE);
        let n = ((z.1 - z.0) / gap).round().max(1.0) as usize;
        for i in 1..n {
            let h = z.0 + (z.1 - z.0) * i as f64 / n as f64;
            strut(&mut self.dark, dvec3(side * x, y.0, h), dvec3(side * x, y.1, h), DVec3::X * side, 0.16, 0.05);
        }
    }

    /// 屋上の設備の箱と、細いアンテナ
    fn masts(&mut self, at: DVec2, z: f64, seed: usize, many: usize) {
        self.dark.block(at.extend(z), DVec2::X, dvec3(-2.6, -2.0, 0.0), dvec3(2.6, 2.0, 2.6), BASE);
        for i in 0..many {
            let p = at + (dvec2(pick(seed + i, 701), pick(seed + i, 702)) - 0.5) * dvec2(4.6, 3.4);
            let tall = 8.0 + (MAST - 8.5) * pick(seed + i, 703);
            lathe(&mut self.mast, p, 0.0, 6, &[(0.32, z), (0.26, z + tall * 0.5), (0.13, z + tall * 0.52), (0.09, z + tall), (0.0, z + tall + 0.1)]);
        }
    }

    /// 4つの面の筋交い。z の範囲を、every ごとに折り返す。
    fn braces(&mut self, h: DVec2, inner: f64, z: (f64, f64), every: f64) {
        let n = ((z.1 - z.0) / every).round().max(1.0) as usize;
        for (d, out, wide) in [(DVec2::X, h.x, h.y - inner), (-DVec2::X, h.x, h.y - inner), (DVec2::Y, h.y, h.x - inner), (-DVec2::Y, h.y, h.x - inner)] {
            let at = |s: f64, k: usize| (d * (out + 0.05) + d.perp() * s * wide).extend(z.0 + (z.1 - z.0) * k as f64 / n as f64);
            for k in 0..n {
                let s = if k % 2 == 0 { 1.0 } else { -1.0 };
                strut(&mut self.dark, at(-s, k), at(s, k + 1), d.extend(0.0), 0.55, 0.3);
            }
        }
    }
}

/// 種類 kind の塔。h は平面の大きさの半分で、どの部分もこの中に収まる。高さは tall + MAST まで。
pub fn spire(kind: usize, h: DVec2, tall: f64, seed: usize) -> Spire {
    let mut s = Spire::default();
    match kind {
        // 面取りの大きい八角の塔。正面に縦の窓の帯を通し、頂部を細くする。
        0 => octagonal(&mut s, h, tall, seed),
        // 白い太い枠の間に、鏡面のガラスを張る。枠は、中ほどでくびれる。
        1 => framed(&mut s, h, tall, seed),
        // 片側へ傾いた屋根。高い方の壁を縦に見せる。
        2 => sloped(&mut s, h, tall, seed),
        // 下の3分の1が片側へ張り出し、斜めの面で上の細い塔につながる。側面に筋交い。
        3 => cantilevered(&mut s, h, tall, seed),
        // 細い横長の窓が並ぶ、角を落とした塔
        4 => slitted(&mut s, h, tall, seed),
        // 青いガラスの板のような塔。片側に、白い設備の棟が付く。
        5 => glazed(&mut s, h, tall, seed),
        // 高さの違う2枚の薄い板を、途中の階でつなぐ
        6 => paired(&mut s, h, tall, seed),
        // 外側に筋交いの見える八角の塔
        7 => braced(&mut s, h, tall, seed),
        // 街の中心の双塔。縦の線をそろえ、頂部を3段に細くする。
        _ => twin(&mut s, h, tall, seed),
    }
    s
}

/// 八角の塔
fn octagonal(s: &mut Spire, h: DVec2, tall: f64, seed: usize) {
    let m = h.min_element();
    let (body, neck) = (octagon(h, m * 0.55), octagon(h * 0.78, m * 0.42));
    s.tier(body.clone(), (0.0, tall * 0.9), white(BLANK));
    loft(&mut s.white, &body, tall * 0.9, &neck, tall * 0.93);
    s.tier(neck, (tall * 0.93, tall), pale(SLIT));
    for side in [-1.0, 1.0] {
        s.pane(side, h.x + 0.05, (-1.6, 1.6), (10.0, tall * 0.88), 4.2);
    }
    s.masts(DVec2::ZERO, tall, seed, 3);
}

/// 太い枠の間に鏡面のガラスを張った塔
fn framed(s: &mut Spire, h: DVec2, tall: f64, seed: usize) {
    let m = h.min_element();
    let (t, waist) = (m * 0.26, (tall * 0.34, tall * 0.5));
    s.tier(rect((1.4 - h.x, h.x - 1.4), (t - h.y, h.y - t)), (0.0, tall - 5.0), SHADE);
    for side in [-1.0, 1.0] {
        s.pane(side, h.x - 1.3, (t - h.y, h.y - t), (6.0, tall - 9.0), 7.0);
        for (z, deep) in [((0.0, waist.0), 0.0), (waist, 1.0), ((waist.1, tall), 0.0)] {
            let (y0, y1) = if side > 0.0 { (h.y - t, h.y - 0.5) } else { (0.5 - h.y, t - h.y) };
            s.tier(rect((deep - h.x, h.x - deep), (y0, y1)), z, white(BLANK));
        }
        // 枠の外側に並ぶ、小さな箱
        for k in 0..(tall / 16.0) as usize {
            if pick(seed * 31 + k * 2 + (side > 0.0) as usize, 711) < 0.55 {
                let (z, d) = (12.0 + k as f64 * 15.0, dvec2(0.0, side));
                s.white.block((d * (h.y - 0.5)).extend(z), -d.perp(), dvec3(-h.x * 0.45, -0.5, 0.0), dvec3(h.x * 0.45, 0.5, 5.0), BASE);
            }
        }
    }
    // 左右の枠を、頂部と足元でつなぐ
    s.white.block(DVec3::Z * (tall - 9.0), DVec2::X, dvec3(-h.x, t - h.y, 0.0), dvec3(h.x, h.y - t, 7.0), BASE);
    s.masts(dvec2(0.0, h.y - t), tall, seed, 4);
}

/// 片側へ傾いた屋根の塔
fn sloped(s: &mut Spire, h: DVec2, tall: f64, seed: usize) {
    let low = tall * 0.8;
    s.tier(rect((-h.x, h.x), (-h.y, h.y)), (0.0, low), white(SLOT));
    let p = |x: f64, y: f64, z: f64| dvec3(x * h.x, y * h.y, z);
    for y in [-1.0, 1.0] {
        let mut q = vec![p(-1.0, y, low), p(1.0, y, low), p(1.0, y, tall)];
        if y > 0.0 {
            q.reverse();
        }
        s.white.face(&[q], BASE);
    }
    s.white.face(&[vec![p(1.0, -1.0, low), p(1.0, 1.0, low), p(1.0, 1.0, tall), p(1.0, -1.0, tall)]], BASE);
    s.mirror.face(&[vec![p(1.0, -1.0, tall), p(1.0, 1.0, tall), p(-1.0, 1.0, low), p(-1.0, -1.0, low)]], BASE);
    for y in [-1.0, 1.0] {
        strut(&mut s.white, p(-1.0, y * 0.94, low), p(1.0, y * 0.94, tall), dvec3(low - tall, 0.0, 2.0 * h.x).normalize(), 1.2, 0.5);
    }
    s.masts(dvec2(h.x - 3.2, 0.0), tall - 3.0, seed, 2);
}

/// 足元が片側へ張り出した塔
fn cantilevered(s: &mut Spire, h: DVec2, tall: f64, seed: usize) {
    let x = -h.x * 0.05;
    let (upper, foot, knee) = (rect((x, h.x), (-h.y * 0.86, h.y * 0.86)), rect((-h.x, h.x), (-h.y, h.y)), (tall * 0.3, tall * 0.46));
    s.tier(foot.clone(), (0.0, knee.0), white(SLIT));
    loft(&mut s.white, &foot, knee.0, &upper, knee.1);
    s.tier(upper, (knee.1, tall), white(BLANK));
    for y in [-1.0, 1.0] {
        let n = ((tall - knee.1) / 15.0).round() as usize;
        for k in 0..n {
            let z = |k: usize| knee.1 + (tall - knee.1) * k as f64 / n as f64;
            let (a, b) = if k % 2 == 0 { (x + 0.8, h.x - 0.8) } else { (h.x - 0.8, x + 0.8) };
            strut(&mut s.dark, dvec3(a, y * h.y * 0.86, z(k)), dvec3(b, y * h.y * 0.86, z(k + 1)), DVec3::Y * y, 0.6, 0.35);
        }
    }
    s.pane(1.0, h.x + 0.05, (-h.y * 0.5, h.y * 0.5), (knee.1 + 4.0, tall - 6.0), 8.4);
    s.masts(dvec2(h.x * 0.45, 0.0), tall, seed, 3);
}

/// 横長の窓が並ぶ塔
fn slitted(s: &mut Spire, h: DVec2, tall: f64, seed: usize) {
    s.tier(octagon(h, 2.6), (0.0, tall * 0.94), white(SLIT));
    s.tier(octagon(h - 2.2, 2.2), (tall * 0.94, tall), SHADE);
    for side in [-1.0, 1.0] {
        s.white.block(dvec3(0.0, side * (h.y - 0.05), 0.0), DVec2::X, dvec3(-2.2, -0.4, 0.0), dvec3(2.2, 0.05, tall * 0.94), BASE);
    }
    s.masts(dvec2(h.x * 0.3, 0.0), tall, seed, 2);
}

/// 青いガラスの塔
fn glazed(s: &mut Spire, h: DVec2, tall: f64, seed: usize) {
    s.tier(rect((-h.x, h.x), (-h.y, h.y - 5.0)), (0.0, tall - 6.0), GLASS);
    s.tier(rect((-h.x * 0.8, h.x * 0.8), (h.y - 5.0, h.y)), (0.0, tall), white(BLANK));
    s.tier(rect((2.0 - h.x, h.x - 2.0), (2.0 - h.y, h.y - 5.0)), (tall - 6.0, tall - 1.0), SHADE);
    s.masts(dvec2(0.0, h.y - 2.5), tall, seed, 2);
}

/// 2枚の薄い板をつないだ塔
fn paired(s: &mut Spire, h: DVec2, tall: f64, seed: usize) {
    let t = h.y * 0.62;
    s.tier(rect((-h.x, h.x), (-h.y, t - h.y)), (0.0, tall * 0.9), white(SLIT));
    s.tier(rect((-h.x * 0.86, h.x), (h.y - t, h.y)), (0.0, tall), pale(SLOT));
    for (z0, z1) in [(0.0, 0.08), (0.42, 0.47), (0.72, 0.77)] {
        s.tier(rect((-h.x * 0.6, h.x * 0.6), (t - h.y, h.y - t)), (tall * z0, tall * z1), SHADE);
    }
    for side in [-1.0, 1.0] {
        s.pane(side, h.x * if side > 0.0 { 1.0 } else { 0.86 } + 0.05, (h.y - t + 1.0, h.y - 1.0), (tall * 0.12, tall - 5.0), 8.4);
    }
    s.masts(dvec2(0.0, h.y - t / 2.0), tall, seed, 3);
}

/// 筋交いの見える八角の塔
fn braced(s: &mut Spire, h: DVec2, tall: f64, seed: usize) {
    let m = h.min_element();
    let c = m * 0.4;
    s.tier(octagon(h - 0.5, c), (0.0, tall * 0.92), pale(Style { band: 2.4, ..SLIT }));
    s.braces(h - 0.5, c, (4.0, tall * 0.9), 21.0);
    let ring = octagon(h - 0.2, c);
    loft(&mut s.white, &octagon(h - 0.5, c), tall * 0.92, &ring, tall * 0.94);
    s.tier(ring, (tall * 0.94, tall), white(BLANK));
    s.masts(DVec2::ZERO, tall, seed, 5);
}

/// 街の中心に2本立てる塔
fn twin(s: &mut Spire, h: DVec2, tall: f64, seed: usize) {
    let m = h.min_element();
    const RIB: Style = Style { floor: 4.2, ground: 8.4, bay: 3.4, pier: 1.7, band: 1.3, deep: 0.7, ..FINS };
    let c = m * 0.3;
    let (a, b) = (tall * 0.88, tall * 0.95);
    // 一定の高さごとに、設備の階の白い帯を通す
    for k in 0..6 {
        let (z0, z1) = (a * k as f64 / 6.0, a * (k + 1) as f64 / 6.0);
        s.tier(octagon(h, c), (z0, z1 - 5.0), white(RIB));
        s.tier(octagon(h - 0.4, c), (z1 - 5.0, z1), SHADE);
    }
    s.tier(octagon(h - 2.6, c), (a, b), white(RIB));
    s.tier(octagon(h - 5.6, c), (b, tall), pale(BLANK));
    for side in [-1.0, 1.0] {
        s.pane(side, h.x + 0.75, (-1.5, 1.5), (12.0, a - 6.0), 8.4);
    }
    s.masts(DVec2::ZERO, tall, seed, 4);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn towers_stay_inside_their_shaft() {
        for kind in 0..=KINDS {
            let h = dvec2(15.0, 18.0);
            let s = spire(kind, h, 150.0, 7);
            for t in &s.tiers {
                assert!(light_bim::roof::area(&t.ring) > 0.0 && light_bim::roof::is_simple(&t.ring) && t.z.0 < t.z.1, "{kind}");
                assert!(t.ring.iter().all(|p| p.x.abs() <= h.x + 1e-9 && p.y.abs() <= h.y + 1e-9) && t.z.1 <= 150.0 + 1e-9, "{kind}");
            }
            for m in [&s.white, &s.mirror, &s.dark, &s.mast] {
                assert!(m.pos.iter().all(|p| p.x.abs() <= h.x + 0.95 && p.y.abs() <= h.y + 0.95 && (-0.01..=150.0 + MAST).contains(&p.z)), "{kind}");
            }
        }
    }
}
