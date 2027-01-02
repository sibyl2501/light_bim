//! 建物の内装：階を区画に分け、plan.rs の設計を割り付けて、家具、間仕切り、天井、床の仕上げ、照明、昇降機を置く。長さは mm。
//!
//! 同じ用途で形の同じ階には、同じ割り付けを複写する。
//! 街全体では、区画の家具をまとめて1つの立体にし、同じ形を使い回す。棟ごとのファイルでは、1つずつ動かせる部品として置く。

use crate::frame::{self, Body, Bones, Core, within};
use crate::plan::{K, Kit, Lamp, Use, design};
use crate::site::{Yard, center, part, plain, snap};
use crate::soup::Soup;
use crate::street::{Spot, Thing, pick};
use light_bim::asset::{Asset, Content};
use light_bim::doc::*;
use light_bim::geometry::{BASE, DARK, FRAME_SILVER, GLASS, LAMP, WHITE};
use light_bim::parts::Part;
use light_bim::region::{self, Region, Ring};
use glam::{DVec2, DVec3, dvec2};
use std::collections::HashMap;

/// 階の中の1区画
#[derive(Clone, Debug)]
struct Bay {
    at: DVec2,
    /// 区画の x の向き。+y が窓の側になる。
    dir: DVec2,
    size: DVec2,
    of: Use,
    /// 外壁に面しているか
    out: bool,
    /// 窓の側の縁から外壁までの距離
    gap: f64,
    /// エレベーターや階段のある、建物のコアの近くか
    core: bool,
    /// 位置から決めた 0〜11 の番号。同じ用途の区画で、家具の配置を変えるために使う。
    n: usize,
}

/// 調べる点の数（区画の1辺あたり）と、これより小さい区画には何も置かない幅
const N: usize = 12;
const SMALL: f64 = 2700.0;

/// true の並ぶ、いちばん広い長方形：始まりと終わりの番号
fn widest(ok: &[[bool; N]; N], cell: DVec2) -> Option<([usize; 2], [usize; 2])> {
    let mut best: Option<(f64, [usize; 2], [usize; 2])> = None;
    for i0 in 0..N {
        let mut line = [true; N];
        for i1 in i0..N {
            (0..N).for_each(|j| line[j] &= ok[i1][j]);
            let mut j0 = 0;
            for j in 0..=N {
                if j < N && line[j] {
                    continue;
                }
                let size = dvec2((i1 + 1 - i0) as f64 * cell.x, (j - j0) as f64 * cell.y);
                // 細長い範囲より、正方形に近い範囲を選ぶ
                let score = size.x * size.y * (size.min_element() / size.max_element().max(1.0)).powf(0.3);
                if j > j0 && size.min_element() >= SMALL && best.is_none_or(|b| b.0 < score) {
                    best = Some((score, [i0, j0], [i1 + 1, j]));
                }
                j0 = j + 1;
            }
        }
    }
    best.map(|b| (b.1, b.2))
}

/// 輪郭 r を、d だけ外へ広げた範囲
fn grown(r: &Ring, d: f64) -> Vec<Region> {
    region::grow(&[Region { outline: r.clone(), holes: vec![] }], d)
}

/// 階 k を、柱の格子に合わせた区画に分ける
fn bays(b: &Body, f: &Bones, k: usize, step: f64) -> Vec<Bay> {
    let Some((o, pitch)) = f.grid else { return vec![] };
    let list = &f.inner[k];
    let mut cut: Vec<Region> = vec![];
    for (c, h, _) in f.cores.iter().filter(|c| k < c.1) {
        let _ = h;
        let half = Core::size(c.lifts) / 2.0 + 1500.0;
        cut.push(Region { outline: c.rect(-half, half), holes: vec![] });
    }
    for (r, _) in f.voids.iter().filter(|(_, (lo, hi))| (*lo..=*hi).contains(&k)) {
        // 1階の吹き抜けの下は、広場としてあけておく。上の階では、手すりの幅を空ける。
        cut.extend(grown(r, 1100.0));
    }
    cut.extend(b.low(k));
    let free = region::minus(&region::grow(list, -120.0), &cut);
    // 柱の格子に沿った座標で、1升ずつ調べる。o は格子の原点、pitch は柱の間隔、world は元の座標に戻す計算。
    let (lo, hi) = frame::extent(list, f.a);
    let (i0, i1) = (((lo - o) / pitch).floor(), ((hi - o) / pitch).ceil());
    let world = |q: DVec2| f.a * q.x + f.a.perp() * q.y;
    let mut out = vec![];
    for i in i0.x as i64..i1.x as i64 {
        for j in i0.y as i64..i1.y as i64 {
            let from = o + pitch * dvec2(i as f64, j as f64);
            let cell = pitch / N as f64;
            let mid = world(from + pitch / 2.0);
            // 格子から外れた柱が中にあれば、その前後を避ける
            let posts: Vec<DVec2> = f.posts.iter().filter(|p| k < p.1 && p.0.distance(mid) < pitch.length()).map(|p| dvec2(p.0.dot(f.a), p.0.dot(f.a.perp())) - from)
                .filter(|q| q.cmpgt(DVec2::splat(900.0)).all() && q.cmplt(pitch - 900.0).all()).collect();
            // 升目を N×N に分け、床があって柱に当たらない所を true にする
            let mut ok = [[false; N]; N];
            for (x, line) in ok.iter_mut().enumerate() {
                for (y, v) in line.iter_mut().enumerate() {
                    let q = cell * (dvec2(x as f64, y as f64) + 0.5);
                    *v = within(world(from + q), &free) && posts.iter().all(|p| (q - *p).abs().max_element() > 700.0);
                }
            }
            let Some((s, e)) = widest(&ok, cell) else { continue };
            let (a, c) = (from + cell * dvec2(s[0] as f64, s[1] as f64), from + cell * dvec2(e[0] as f64, e[1] as f64));
            let (mid, half) = ((a + c) / 2.0, (c - a) / 2.0);
            // 外壁に面した辺を探す。いくつもあれば、長い辺を選ぶ。
            let open = |d: DVec2| {
                let side = d.perp() * half;
                [-0.6, 0.0, 0.6].iter().filter(|t| {
                    let p = world(mid + d * (half + 1700.0) + side * **t);
                    !list.iter().any(|r| region::inside(p, &r.outline))
                }).count() >= 2
            };
            let of = b.use_at(k, world(mid));
            let dirs = [(DVec2::NEG_X, DVec2::Y, half.x), (DVec2::X, DVec2::NEG_Y, half.x), (DVec2::Y, DVec2::X, half.y), (DVec2::NEG_Y, DVec2::NEG_X, half.y)];
            let front = dirs.iter().map(|(x, y, l)| (-*x, *y, *l)).map(|(x, y, l)| (if y.x == 0.0 { DVec2::new(y.y, 0.0) } else { DVec2::new(0.0, -y.x) }, y, l, x)).filter(|d| open(d.1)).max_by(|a, b| a.2.total_cmp(&b.2));
            let fixed = matches!(of, Use::Theater | Use::Station);
            let (x, y) = if fixed { (DVec2::X, DVec2::Y) } else { front.map_or((DVec2::X, DVec2::Y), |d| (d.0, d.1)) };
            let size = if x.x != 0.0 { half * 2.0 } else { dvec2(half.y, half.x) * 2.0 };
            // 同じ形を多くの区画で使えるように、寸法をそろえる。余りは通路の側に残す。
            let whole = (size / step).floor() * step;
            let at = world(mid + y * (size.y - whole.y) / 2.0);
            let near = f.cores.iter().any(|(c, h, _)| {
                let d = at - c.at;
                let gap = dvec2(d.dot(c.dir), d.dot(c.dir.perp())).abs() - Core::size(c.lifts) / 2.0 - half.max_element();
                k < *h && gap.max_element() < 2600.0
            });
            // 外壁が斜めのときは、近い方に合わせる
            let out_ = world(y);
            let gap = [-0.45, 0.0, 0.45].iter().map(|t| {
                let p = at + world(x) * whole.x * *t + out_ * whole.y / 2.0;
                (1..40).map(|i| i as f64 * 100.0).take_while(|g| within(p + out_ * *g, list)).last().unwrap_or(0.0)
            }).fold(f64::MAX, f64::min);
            let gap = if front.is_some() && gap < 3800.0 { (gap / (step / 4.0)).floor() * step / 4.0 } else { 0.0 };
            if whole.min_element() >= SMALL - step {
                out.push(Bay { at, dir: world(x), size: whole, of, out: front.is_some(), gap, core: near, n: (pick((i + 500) as usize * 1009 + (j + 500) as usize, 221) * 12.0) as usize });
            }
        }
    }
    out
}

/// 部品の形と、画面用の簡単な形。どちらも、立体どうしのつながりごとに整理してある。
struct Form {
    fine: Soup,
    rough: Vec<(DVec3, DVec3, u8)>,
}

/// 部品を、街全体で使う形にする。角の丸い板や細い脚は、見た目の変わらない直方体に置き換えて、三角形を減らす。
fn form(k: K) -> Form {
    let [w, d, h] = k.size().map(|v| (v / 1000.0) as f32);
    let mut mesh = light_bim::parts::build(k.info().part, w, d, h);
    mesh.mat.iter_mut().filter(|m| **m == BASE).for_each(|m| *m = k.info().mat);
    // つながっている頂点を、同じ組にまとめる。同じ位置の頂点は、つながっているとみなす。
    fn root(set: &mut [u32], mut i: u32) -> u32 {
        while set[i as usize] != i {
            set[i as usize] = set[set[i as usize] as usize];
            i = set[i as usize];
        }
        i
    }
    let mut set: Vec<u32> = (0..mesh.pos.len() as u32).collect();
    let mut at: HashMap<([i32; 3], u8), u32> = HashMap::new();
    for i in 0..mesh.pos.len() as u32 {
        let key = (mesh.pos[i as usize].map(|v| (v * 1e5).round() as i32), mesh.mat[i as usize]);
        set[i as usize] = *at.entry(key).or_insert(i);
    }
    for t in mesh.idx.chunks_exact(3) {
        let r = root(&mut set, t[0]);
        for v in &t[1..] {
            let q = root(&mut set, *v);
            set[q as usize] = r;
        }
    }
    let p = |i: u32| glam::Vec3::from(mesh.pos[i as usize]).as_dvec3();
    let mut groups: std::collections::BTreeMap<u32, Vec<u32>> = Default::default();
    for t in mesh.idx.chunks_exact(3) {
        groups.entry(root(&mut set, t[0])).or_default().extend(t);
    }
    let whole = DVec3::new(w as f64, d as f64, h as f64).length();
    let mut fine = Soup::default();
    let mut rough = vec![];
    for g in groups.into_values() {
        let (lo, hi) = g.iter().fold((DVec3::MAX, DVec3::MIN), |(l, h), i| (l.min(p(*i)), h.max(p(*i))));
        let mat = mesh.mat[g[0] as usize];
        let size = hi - lo;
        let full = g.chunks_exact(3).map(|t| p(t[0]).dot(p(t[1]).cross(p(t[2]))) / 6.0).sum::<f64>() / size.element_product().max(1e-12);
        let mut side = size.to_array();
        side.sort_by(f64::total_cmp);
        rough.push((lo, hi, mat));
        if g.len() > 36 && (full > 0.82 || side[1] < 0.06 && full > 0.6) {
            fine.block(DVec3::ZERO, DVec2::X, lo, hi, mat);
            // 机の天板のように、下から見える面もふさぐ
            let c = |x: f64, y: f64| DVec3::new(x, y, lo.z);
            fine.face(&[vec![c(lo.x, lo.y), c(lo.x, hi.y), c(hi.x, hi.y), c(hi.x, lo.y)]], mat);
        } else {
            // 車やマネキンのような細かい曲面は、頂点を粗い格子に寄せて、面積のなくなった三角形を除く
            let cell = if g.len() > 300 { whole * 0.028 } else { 0.0 };
            let snap = |q: DVec3| if cell > 0.0 { ((q - lo) / cell).round() * cell + lo } else { q };
            for t in g.chunks_exact(3) {
                let q = [t[0], t[1], t[2]].map(|i| snap(p(i)));
                if (q[1] - q[0]).cross(q[2] - q[0]).length() < 1e-7 {
                    continue;
                }
                let base = fine.pos.len() as u32;
                fine.pos.extend(q);
                fine.mat.extend(t.iter().map(|i| mesh.mat[*i as usize]));
                fine.idx.extend([base, base + 1, base + 2]);
            }
        }
    }
    // 大きい順に、輪郭が分かる数だけ残す
    rough.sort_by(|a, b| (b.1 - b.0).length().total_cmp(&(a.1 - a.0).length()));
    rough.truncate(7);
    rough.retain(|b| (b.1 - b.0).length() > (whole * 0.25).max(0.25));
    Form { fine, rough }
}

/// 同じ設計の区画で使い回す立体
#[derive(Clone, Copy)]
struct Made {
    shape: Id,
    /// 立体の中心の、区画の中央からの位置（mm）
    mid: DVec3,
    faces: usize,
}

/// 家具と間仕切りの並びを見分ける番号
fn sign(kit: &Kit, h: f64) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut s = DefaultHasher::new();
    let mut put = |v: f64| (v.round() as i64).hash(&mut s);
    for (k, p, z, a) in &kit.pieces {
        [*k as usize as f64, p.x, p.y, *z, *a].into_iter().for_each(&mut put);
    }
    for l in kit.lamps.iter().filter(|l| matches!(l.0, Lamp::Pendant | Lamp::Chandelier)) {
        [h / 200.0, l.1.x, l.1.y].into_iter().for_each(&mut put);
    }
    for w in &kit.walls {
        [h / 200.0, w.a.x, w.a.y, w.b.x, w.b.y, w.door.unwrap_or(-1.0), w.glass as u8 as f64].into_iter().for_each(&mut put);
    }
    s.finish()
}

/// 間仕切りの厚さ
const THIN: f64 = 100.0;

/// 内装を加えるための型。建物をまたいで、同じ形を使い回す。
#[derive(Default)]
pub struct Fitter {
    /// 1つずつ動かせる部品として置く（棟ごとのファイル）
    pub detail: bool,
    forms: HashMap<K, Form>,
    /// 家具と間仕切りの並びから求めた番号ごとの立体
    made: HashMap<u64, Option<Made>>,
    lobby: HashMap<(usize, bool), Option<Made>>,
    pub bays: usize,
    pub pieces: usize,
    /// 用途ごとの、作った立体の三角形の数
    by: std::collections::BTreeMap<Use, usize>,
    pub people: Vec<Spot>,
    /// いま作っている階の番号（1階は 1）、名前ごとの部屋の数、部屋の輪郭
    floor: usize,
    count: HashMap<&'static str, usize>,
    taken: Vec<Ring>,
    /// 置いた間仕切りの線。隣の区画と同じ所に、二重に置かないために使う。
    lines: Vec<(DVec2, DVec2)>,
}

impl Fitter {
    pub fn new(detail: bool) -> Fitter {
        Fitter { detail, ..Default::default() }
    }

    fn kind(s: &mut Yard, k: K) -> Id {
        let i = k.info();
        let role = Role::Object;
        s.ty(Type { role, ..part(i.name, i.part, k.size(), i.tint) })
    }

    /// 家具と間仕切りを、まとめて1つの立体にする
    fn merge(&mut self, s: &mut Yard, kit: &Kit, tall: f64) -> Option<Made> {
        let (mut fine, mut rough) = (Soup::default(), Soup::default());
        for (k, at, z, angle) in &kit.pieces {
            let f = self.forms.entry(*k).or_insert_with(|| form(*k));
            let a = DVec2::from_angle(angle.to_radians());
            let c = DVec3::new(at.x, at.y, z + k.size()[2] / 2.0) / 1000.0;
            let put = |p: DVec3| c + a.rotate(p.truncate()).extend(p.z);
            let base = fine.pos.len() as u32;
            fine.pos.extend(f.fine.pos.iter().map(|p| put(*p)));
            fine.mat.extend(&f.fine.mat);
            fine.idx.extend(f.fine.idx.iter().map(|i| i + base));
            for (lo, hi, m) in &f.rough {
                rough.block(c, a, *lo, *hi, *m);
            }
        }
        for w in &kit.walls {
            let (d, len) = ((w.b - w.a).normalize_or_zero(), w.a.distance(w.b) / 1000.0);
            let o = (w.a / 1000.0).extend(0.0);
            let t = if w.glass { 0.012 } else { THIN / 1000.0 };
            let mat = if w.glass { GLASS } else { WHITE };
            let h = tall / 1000.0;
            // 扉のある所は、上だけを壁にする
            let door = w.door.map(|d| (d / 1000.0 - 0.45, d / 1000.0 + 0.45));
            let mut runs = vec![(0.0, len, 0.0, h)];
            if let Some((x0, x1)) = door {
                runs = vec![(0.0, x0, 0.0, h), (x1, len, 0.0, h), (x0, x1, 2.1, h)];
            }
            for m in [&mut fine, &mut rough] {
                for (x0, x1, z0, z1) in &runs {
                    m.block(o, d, DVec3::new(*x0, -t / 2.0, *z0), DVec3::new(*x1, t / 2.0, *z1), mat);
                    // 押し出す箱には底がない。裏の面は、下から見えないので作らない。
                }
                if w.glass {
                    m.block(o, d, DVec3::new(0.0, -0.025, h - 0.06), DVec3::new(len, 0.025, h), FRAME_SILVER);
                    m.block(o, d, DVec3::new(0.0, -0.025, 0.0), DVec3::new(len, 0.025, 0.06), FRAME_SILVER);
                }
            }
        }
        // 天井から下げた照明
        for (l, p, ..) in kit.lamps.iter().filter(|l| matches!(l.0, Lamp::Pendant | Lamp::Chandelier)) {
            let (r, z, h) = if *l == Lamp::Pendant { (0.16, 1.75, 0.22) } else { (0.5, tall / 1000.0 - 1.1, 0.35) };
            let c = (*p / 1000.0).extend(0.0);
            for m in [&mut fine, &mut rough] {
                m.block(c, DVec2::X, DVec3::new(-r, -r, z), DVec3::new(r, r, z + h), LAMP);
                let q = |x: f64, y: f64| c + DVec3::new(x * r, y * r, z);
                m.face(&[vec![q(-1.0, 1.0), q(1.0, 1.0), q(1.0, -1.0), q(-1.0, -1.0)]], LAMP);
            }
            fine.block(c, DVec2::X, DVec3::new(-0.01, -0.01, z + h), DVec3::new(0.01, 0.01, tall / 1000.0), DARK);
        }
        let (mid, mut shape) = fine.shape(0.0)?;
        shape.coarse = Some(rough.around(mid));
        let faces = shape.idx.len() / 3;
        let id = s.b.doc.new_id();
        s.b.items.push((id, Some(Item::Asset(Asset { name: "内装の区画".into(), content: Content::Shape(shape.into()) }))));
        Some(Made { shape: id, mid: mid * 1000.0, faces })
    }

    fn lay(&mut self, s: &mut Yard, m: Option<Made>, ty: Id, at: DVec3, dir: DVec2) {
        if let Some(m) = m {
            let at = s.b.point((at + dir.rotate(m.mid.truncate()).extend(m.mid.z)).round());
            s.b.add(ty, light_bim::doc::Body::Mesh { at, angle: snap(dir.to_angle().to_degrees(), 0.01), flip: false, shape: m.shape, cuts: vec![] });
        }
    }

    /// 家具と間仕切りを、1つずつ部材として置く
    fn spread(&mut self, s: &mut Yard, kit: &Kit, tall: f64, at: DVec3, dir: DVec2, level: Option<Id>) {
        let world = |p: DVec2, z: f64| at + dir.rotate(p).extend(z);
        let turn = dir.to_angle().to_degrees();
        for (k, p, z, angle) in &kit.pieces {
            let ty = Self::kind(s, *k);
            s.b.object(ty, world(*p, *z).round(), snap(angle + turn, 0.5));
        }
        let solid = Type { role: Role::Wall, material: Material::Panel, section: Section::Plate { t: THIN }, finish: 36, name: "内装 間仕切り LGS 厚100".into(), ..Default::default() };
        let clear = Type { role: Role::Curtain, material: Material::Panel, section: Section::Plate { t: 50.0 }, finish: 2, name: "内装 ガラスの間仕切り".into(), ..Default::default() };
        for w in &kit.walls {
            let (a, b) = (world(w.a, 0.0), world(w.b, 0.0));
            let len = w.a.distance(w.b);
            let near = |p: DVec2, (a, b): (DVec2, DVec2)| {
                let t = ((p - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
                a.lerp(b, t).distance(p) < 160.0
            };
            let line = (a.truncate(), b.truncate());
            if w.door.is_none() && self.lines.iter().any(|l| near(line.0, *l) && near(line.1, *l)) {
                continue;
            }
            self.lines.push(line);
            if w.glass {
                let id = s.ty(clear.clone());
                let top = s.b.point(a + DVec3::Z * tall);
                let mut run = |p: DVec3, q: DVec3| {
                    if p.distance(q) > 300.0 {
                        let (a, b) = (s.b.point(p), s.b.point(q));
                        s.b.add(id, light_bim::doc::Body::Curtain { a, b, top, offset: 0.0, bulge: 0.0, u: 1200.0, v: 2700.0 });
                    }
                };
                match w.door {
                    Some(d) => {
                        run(a, a.lerp(b, (d - 450.0) / len));
                        run(a.lerp(b, (d + 450.0) / len), b);
                    }
                    None => run(a, b),
                }
            } else {
                let id = s.ty(solid.clone());
                let hole = w.door.map(|d| Opening { at: d - 450.0, sill: 0.0, w: 900.0, h: 2100.0, fill: Fill::Door, flip: 0 });
                s.b.wall(id, a, b.truncate(), a.z + tall, hole.into_iter().collect());
            }
        }
        if let Some(level) = level {
            for (i, (name, lo, hi)) in kit.rooms.iter().enumerate() {
                let ring = |lo: DVec2, hi: DVec2| -> Ring { [(lo.x, lo.y), (hi.x, lo.y), (hi.x, hi.y), (lo.x, hi.y)].map(|p| world(p.into(), 0.0).truncate().round().into()).to_vec() };
                let whole = ring(*lo, *hi);
                self.taken.push(whole.clone());
                // 中に別の部屋（客室の浴室など）があれば、その分を除く
                let inner: Vec<Region> = kit.rooms.iter().enumerate().filter(|(j, r)| *j != i && r.1.cmpge(*lo - 1.0).all() && r.2.cmple(*hi + 1.0).all()).map(|(_, r)| Region { outline: ring(r.1, r.2), holes: vec![] }).collect();
                let name = if matches!(*name, "客室" | "店舗" | "飲食店" | "会議室" | "教室") {
                    let n = self.count.entry(*name).or_default();
                    *n += 1;
                    format!("{name} {}{:02}", self.floor, n)
                } else {
                    name.to_string()
                };
                for r in region::minus(&[Region { outline: whole, holes: vec![] }], &inner) {
                    room(s, level, &name, r.outline, r.holes, tall);
                }
            }
        }
    }

    /// 階 k の照明の色をそろえる。基本は青みのある白にして、たまに電球色の階を混ぜる。
    /// 客席や客室のある階では、電球色の階を少し増やす。
    fn tone(kit: &mut Kit, of: Use, seed: usize, k: usize) {
        let cosy = matches!(of, Use::Food | Use::Hotel | Use::Hall | Use::Theater) && crate::street::pick(seed * 61 + k, 409) < 0.25;
        let warm = cosy || crate::night::floor_glow(seed, k) == crate::night::Glow::Warm;
        kit.lamps.iter_mut().for_each(|l| l.3 = warm);
    }

    /// 照明。街全体では光る面、棟ごとのファイルでは照明器具の部品を置く。
    fn light(&self, s: &mut Yard, kit: &Kit, tall: f64, at: DVec3, dir: DVec2) {
        let turn = dir.to_angle().to_degrees();
        if self.detail {
            for (l, p, angle, _) in &kit.lamps {
                let q = at + dir.rotate(*p).extend(0.0);
                let (name, part_, size, low) = match l {
                    Lamp::Line => ("照明 ライン 幅1250", Part::LineLight, [1250.0, 180.0, 60.0], 60.0),
                    Lamp::Panel => ("照明 パネル 600角", Part::Panel, [600.0, 600.0, 50.0], 50.0),
                    Lamp::Down => ("照明 ダウンライト", Part::Downlight, [150.0, 150.0, 40.0], 40.0),
                    Lamp::Spots => ("照明 レールとスポットライト", Part::Spots, [1500.0, 130.0, 230.0], 230.0),
                    Lamp::Pendant => ("照明 ペンダント", Part::Pendant, [380.0, 380.0, 1100.0], 1100.0),
                    Lamp::Chandelier => ("照明 シャンデリア", Part::Chandelier, [1500.0, 1500.0, 1200.0], 1200.0),
                };
                let ty = s.ty(Type { role: Role::Object, ..part(name, part_, size, None) });
                s.b.object(ty, (q + DVec3::Z * (tall - low)).round(), snap(angle + turn, 0.5));
            }
            return;
        }
        // 区画ごとに1つの、範囲に並べた照明を置く。客室では、部屋ごとに分ける。
        let ceiling: Vec<_> = kit.lamps.iter().filter(|l| !matches!(l.0, Lamp::Pendant | Lamp::Chandelier)).collect();
        let rooms: Vec<(DVec2, DVec2)> = kit.rooms.iter().filter(|r| r.0 == "客室").map(|r| (r.1, r.2)).collect();
        let whole = if rooms.is_empty() { vec![(DVec2::splat(-1e6), DVec2::splat(1e6))] } else { rooms };
        for (lo, hi) in whole {
            let inside: Vec<_> = ceiling.iter().filter(|l| l.1.cmpge(lo).all() && l.1.cmple(hi).all()).collect();
            let Some(first) = inside.first() else { continue };
            let (a, b) = inside.iter().fold((DVec2::MAX, DVec2::MIN), |(a, b), l| (a.min(l.1), b.max(l.1)));
            let size = (((b - a) + 300.0) / 600.0).round().max(DVec2::splat(2.0)) * 600.0;
            let (name, of, thick) = if first.3 { ("ダウンライトの格子", Part::LightGrid, 40.0) } else { ("ライン照明の列", Part::LightRows, 60.0) };
            let ty = s.ty(Type { role: Role::Object, ..part(&format!("照明 {name} {:.0}×{:.0}", size.x, size.y), of, [size.x, size.y, thick], None) });
            s.b.object(ty, (at + dir.rotate((a + b) / 2.0).extend(tall - thick)).round(), snap(turn, 0.5));
        }
    }

    /// 建物1棟の内装。層の名前は、棟ごとのファイルの部屋に使う。
    pub fn fit(&mut self, s: &mut Yard, b: &Body, f: &Bones) {
        let ceil = s.ty(Type { role: Role::Ceiling, material: Material::Panel, section: Section::Plate { t: 15.0 }, finish: 36, name: "内装 天井 石こうボード".into(), ..Default::default() });
        let mut last: Option<(usize, Vec<Bay>)> = None;
        let level = |s: &Yard, z: f64| s.b.doc.data.sorted_levels().iter().rev().find(|l| l.1.z <= z + 1.0).map(|l| l.0);
        for k in 0..b.floors.len() {
            if frame::area(&f.inner[k]) < 25.0 {
                continue;
            }
            let storey = b.storey(k);
            if storey < 2300.0 {
                continue;
            }
            // 下の階と、範囲、用途、柱、吹き抜けが同じなら、割り付けを複写する
            let same = |j: usize| {
                let (p, q) = (&f.inner[j], &f.inner[k]);
                let holes = |k: usize| f.voids.iter().map(|v| (v.1.0..=v.1.1).contains(&k)).collect::<Vec<_>>();
                let zone = |k: usize| b.zones.iter().map(|z| (z.floors.0..=z.floors.1).contains(&k)).collect::<Vec<_>>();
                let posts = |k: usize| f.posts.iter().filter(|p| k < p.1).count();
                let core = |k: usize| f.cores.iter().filter(|c| k < c.1).count();
                b.uses[j] == b.uses[k] && holes(j) == holes(k) && zone(j) == zone(k) && posts(j) == posts(k) && core(j) == core(k)
                    && p.len() == q.len() && (frame::area(p) - frame::area(q)).abs() < 0.5 && frame::extent(p, f.a).0.distance(frame::extent(q, f.a).0) < 5.0
            };
            let list = match last.take() {
                Some((j, l)) if same(j) => l,
                _ => bays(b, f, k, if self.detail { 10.0 } else { 1200.0 }),
            };
            self.floor(s, b, f, k, &list, ceil, level(s, b.floors[k]));
            last = Some((k, list));
        }
        self.lifts(s, b, f);
    }

    /// 使い回す立体の数と、三角形の合計
    pub fn weight(&self) -> (usize, usize) {
        (self.made.len() + self.lobby.len(), self.by.values().sum())
    }

    /// 1つの階の内装。区画ごとに設計を割り付け、天井と部屋も作る。k は階の順番。
    #[allow(clippy::too_many_arguments)]
    fn floor(&mut self, s: &mut Yard, b: &Body, f: &Bones, k: usize, list: &[Bay], ceil: Id, level: Option<Id>) {
        (self.floor, self.taken, self.lines) = (k + 1, vec![], vec![]);
        self.count.clear();
        let of = b.uses[k];
        let storey = b.storey(k);
        let tall = of.ceiling(storey);
        let z = b.floors[k] + 12.0;
        let cores: Vec<Region> = f.cores.iter().filter(|c| k < c.1).map(|(c, ..)| {
            let half = Core::size(c.lifts) / 2.0 + frame::WALL / 2.0;
            Region { outline: c.rect(-half, half), holes: vec![] }
        }).collect();
        let hole = |k: usize| -> Vec<Region> { f.voids.iter().filter(|(_, v)| k > v.0 && k <= v.1).map(|(r, _)| Region { outline: r.clone(), holes: vec![] }).collect() };
        let plate = |s: &mut Yard, ty: Id, r: &[Region], z: f64| {
            for r in r.iter().filter(|r| r.area() > 4e6) {
                let at = s.b.point(DVec3::new(0.0, 0.0, z));
                s.b.add(ty, light_bim::doc::Body::Slab { at, outline: r.outline.clone(), holes: r.holes.clone(), slope: [0.0; 2] });
            }
        };
        // コアの中のエレベーターホールにも、床と天井を張る
        let mut solid: Vec<Region> = vec![];
        for (c, ..) in f.cores.iter().filter(|c| k < c.1) {
            let len = Core::size(c.lifts).x / 2.0 + frame::WALL / 2.0;
            for (y, side, ..) in c.sides() {
                let (y0, y1) = (y - side * frame::WALL / 2.0, y + side * (frame::DEEP + frame::WALL / 2.0));
                solid.push(Region { outline: c.rect(dvec2(-len, y0.min(y1)), dvec2(len, y0.max(y1))), holes: vec![] });
            }
        }
        // すぐ上が屋根の所には、床の仕上げも天井も張らない
        solid.extend(b.low(k));
        let whole = region::minus(&region::minus(&f.inner[k], &solid), &hole(k));
        // 塔が2つある階では、塔ごとに用途が違うことがある。床の仕上げと廊下の名前は、範囲の中央の用途に合わせる。
        let used = |r: &Region| {
            let p = region::points(&r.outline);
            let (lo, hi) = p.iter().fold((p[0], p[0]), |(a, b), q| (a.min(*q), b.max(*q)));
            b.use_at(k, (lo + hi) / 2.0)
        };
        for r in &whole {
            let Some((name, finish, tint, joint)) = used(r).floor() else { continue };
            let ty = s.ty(Type { section: Section::Plate { t: 12.0 }, ..plain(&format!("内装 {name}"), Role::Floor, Material::Panel, finish, tint, joint) });
            plate(s, ty, std::slice::from_ref(r), z);
        }
        if let Some(h) = tall {
            // 上の階の床がある所にだけ張る。吹き抜けの中は、最後の階の上まであける。
            let above = f.inner.get(k + 1).filter(|r| frame::area(r) > 25.0);
            let up = above.map_or_else(|| whole.clone(), |_| region::minus(&region::minus(&f.inner[k], &solid), &hole(k + 1)));
            // 屋根の低い所では、天井も下げる。屋根のすぐ下に収まらない所には張らない。
            let short = b.pierced(z + h + 15.0);
            plate(s, ceil, &region::minus(&up, &short), z + h + 15.0);
            for r in region::meet(&up, &short) {
                let p = region::points(&r.outline);
                let low = p.iter().map(|q| b.under(q.lerp(center(&p), 0.05))).filter(|v| *v > z).fold(f64::MAX, f64::min);
                if low > z + 2200.0 && low < z + h + 15.0 {
                    plate(s, ceil, &[r], low.round());
                }
            }
        }
        let h = tall.unwrap_or(storey - 1100.0).max(2300.0);
        let busy = pick(b.seed * 131 + k, 91);
        let most = h;
        for (i, y) in list.iter().enumerate() {
            self.bay(s, b, f, k, (i, y), (z, most, busy), level);
        }
        if let (true, Some(level)) = (self.detail, level) {
            let open = region::minus(&region::minus(&region::minus(&region::minus(&f.inner[k], &cores), &hole(k)), &b.low(k)), &region::union(&self.taken));
            for r in open.iter().filter(|r| r.area() > 12e6) {
                room(s, level, used(r).rest(), r.outline.clone(), r.holes.clone(), tall.unwrap_or(0.0));
            }
        }
        self.hall(s, b, f, k, h, level);
    }

    /// 区画1つに、家具、間仕切り、照明、人を置く。i は区画の順番、z は床、most は天井の高さの上限（mm）。
    /// busy は、階ごとの乱数（0〜1）。`Use::lit` が、用途に応じて明かりのつく割合に直す。区画の乱数がその割合より小さい所だけに照明を付けるので、夜は明るい窓と暗い窓が混ざって見える。
    #[allow(clippy::too_many_arguments)]
    fn bay(&mut self, s: &mut Yard, b: &Body, f: &Bones, k: usize, (i, y): (usize, &Bay), (z, most, busy): (f64, f64, f64), level: Option<Id>) {
        // 照明や間仕切りも、その場所の天井の高さに合わせる
        let h = most.min(((b.under(y.at) - z) / 100.0).floor() * 100.0).max(2300.0);
        // 街全体では、机の椅子の乱れ方などの種類を減らして、立体を使い回す
        let n = if self.detail { y.n } else if y.core { y.n % 6 } else { y.n % 4 };
        let mut kit = design(y.of, y.size.x, y.size.y, y.out, y.core, n);
        kit.reach(y.size.y, y.gap);
        Self::tone(&mut kit, y.of, b.seed, k);
        if kit.pieces.is_empty() && kit.lamps.is_empty() {
            return;
        }
        self.bays += 1;
        self.pieces += kit.pieces.len();
        let at = y.at.extend(z);
        if self.detail {
            self.spread(s, &kit, h, at, y.dir, level);
        } else {
            // 間仕切りは外壁までの距離で形が変わるので、家具とは別の立体にして、家具の立体を使い回す
            let walls = Kit { walls: std::mem::take(&mut kit.walls), ..Default::default() };
            let ty = s.ty(plain(&format!("内装 {}", y.of.label()), Role::Object, Material::Panel, 1, [196, 190, 182], [0.0; 2]));
            for part in [&kit, &walls] {
                let key = sign(part, h);
                let made = match self.made.get(&key) {
                    Some(m) => *m,
                    None => {
                        let m = self.merge(s, part, (h / 200.0).round() * 200.0);
                        *self.by.entry(y.of).or_default() += m.map_or(0, |m| m.faces);
                        self.made.insert(key, m);
                        m
                    }
                };
                self.lay(s, made, ty, at, y.dir);
            }
        }
        let room = b.seed * 7919 + k * 977 + i;
        if self.detail || pick(room, 92) < y.of.lit(busy) {
            self.light(s, &kit, h, at, y.dir);
        }
        for (j, p) in kit.people.iter().enumerate().filter(|(j, _)| pick(room * 5 + j, 222) < 0.6) {
            let q = at + y.dir.rotate(*p).extend(0.0);
            if within(q.truncate(), &f.inner[k]) {
                self.people.push(Spot { of: Thing::Person, at: q / 1000.0, angle: (pick(room * 5 + j, 223) * 360.0).round() });
            }
        }
    }

    /// エレベーターの乗場の扉と、ホールの照明、階段室の誘導灯
    #[allow(clippy::too_many_arguments)]
    fn hall(&mut self, s: &mut Yard, b: &Body, f: &Bones, k: usize, h: f64, level: Option<Id>) {
        for (i, (c, count, _)) in f.cores.iter().enumerate().filter(|(_, c)| k < c.1) {
            if b.floors[k] + 2300.0 > f.cores[i].2 {
                continue;
            }
            let _ = count;
            let mut kit = Kit::default();
            for (y, side, x, d) in c.sides() {
                let face = |t: f64, off: f64| dvec2(x + d * t, y - side * off);
                let turn = if side > 0.0 { 0.0 } else { 180.0 };
                for i in 0..c.count() {
                    kit.pieces.push((K::LiftDoor, face(frame::WELL + (i as f64 + 0.5) * frame::SHAFT, frame::WALL / 2.0 - 30.0), 0.0, turn));
                }
                kit.pieces.push((K::ExitSign, face(frame::LAND * 0.55 + 100.0, frame::WALL / 2.0 + 36.0), 2180.0, turn));
            }
            let len = Core::size(c.lifts).x;
            for i in 0..(len / 2600.0) as usize {
                let y = if c.lifts == 0 { c.sides()[0].0 - 900.0 } else { 0.0 };
                kit.lamps.push((Lamp::Panel, dvec2((i as f64 + 0.5) * 2600.0 - len / 2.0, y), 0.0, false));
            }
            let at = c.at.extend(b.floors[k] + 12.0);
            if self.detail {
                self.spread(s, &kit, h, at, c.dir, None);
                if let Some(level) = level {
                    if c.lifts > 0 {
                        let (x, y) = (len / 2.0, frame::HALL - frame::WALL / 2.0);
                        room(s, level, "エレベーターホール", c.rect(dvec2(-x, -y), dvec2(x, y)), vec![], h);
                    }
                    for (y, side, x, d) in c.sides() {
                        let p = |t: f64, off: f64| dvec2(x + d * t, y + side * off);
                        let (p, q) = (p(frame::WALL / 2.0, frame::WALL / 2.0), p(frame::WELL - frame::WALL / 2.0, frame::DEEP - frame::WALL / 2.0));
                        room(s, level, "階段室", c.rect(p.min(q), p.max(q)), vec![], 0.0);
                    }
                }
            } else {
                let key = (c.lifts, false);
                let made = match self.lobby.get(&key) {
                    Some(m) => *m,
                    None => {
                        let m = self.merge(s, &kit, h);
                        self.lobby.insert(key, m);
                        m
                    }
                };
                let ty = s.ty(plain("エレベーターの乗場", Role::Object, Material::Steel, 39, [186, 188, 190], [0.0; 2]));
                self.lay(s, made, ty, at, c.dir);
            }
            self.light(s, &kit, h, at, c.dir);
        }
    }

    /// エレベーターのかごと、エスカレーター
    fn lifts(&mut self, s: &mut Yard, b: &Body, f: &Bones) {
        let cage = Self::kind(s, K::Lift);
        for (n, (c, count, _)) in f.cores.iter().enumerate() {
            for (j, (y, side, x, d)) in c.sides().into_iter().enumerate() {
                for i in 0..c.count() {
                    // かごは、昇降路ごとに違う階に止めておく
                    let k = (pick(b.seed * 97 + n * 31 + j * 13 + i, 224) * *count as f64) as usize;
                    let p = c.p(x + d * (frame::WELL + (i as f64 + 0.5) * frame::SHAFT), y + side * (frame::WALL / 2.0 + 40.0 + K::Lift.size()[1] / 2.0));
                    let turn = c.dir.to_angle().to_degrees() + if side > 0.0 { 0.0 } else { 180.0 };
                    s.b.object(cage, p.extend(b.floors[k.min(b.floors.len() - 1)] + 12.0).round(), snap(turn, 0.01));
                }
            }
        }
        if let Some((at, dir, long, last)) = f.escalator {
            for k in 0..last {
                let rise = b.storey(k);
                let size = [1650.0, long, rise + 1000.0];
                let ty = s.ty(Type { role: Role::Object, ..part(&format!("エスカレーター 階高{:.0}", rise), Part::Escalator, size, None) });
                for e in [-1.0, 1.0] {
                    let p = at + dir.perp() * e * (frame::MOVING / 4.0);
                    s.b.object(ty, p.extend(b.floors[k] + 12.0).round(), snap(dir.to_angle().to_degrees() - 90.0, 0.01));
                }
            }
        }
        // 吹き抜けの縁の手すり
        let rail = s.ty(Type { role: Role::Railing, material: Material::Steel, section: Section::Rect { b: 50.0, h: 1200.0 }, finish: 6, name: "内装 ガラスの手すり 高さ1200".into(), ..Default::default() });
        for (i, (r, (lo, hi))) in f.voids.iter().enumerate() {
            // ガラス屋根の吹き抜けは plaza.rs で、建物を通り抜ける開口は station.rs で、手すりを付ける
            if b.voids.get(i).is_some_and(|v| v.sky || v.gate) {
                continue;
            }
            let moving = f.escalator.is_some() && i + 1 == f.voids.len();
            for k in lo + 1..=*hi {
                for e in 0..r.len() {
                    let (p, q) = (DVec2::from(r[e]), DVec2::from(r[(e + 1) % r.len()]));
                    // エスカレーターの乗り降りする側は、あけておく
                    let d = (q - p).normalize_or_zero();
                    if moving && f.escalator.is_some_and(|m| m.1.dot(d).abs() < 0.5) {
                        continue;
                    }
                    let z = b.floors[k] + 12.0;
                    if within((p + q) / 2.0 + d.perp() * -200.0, &f.inner[k]) {
                        let (a, b) = (s.b.point(p.extend(z)), s.b.point(q.extend(z)));
                        s.b.add(rail, light_bim::doc::Body::Railing { a, b, bulge: 0.0, style: 1 });
                    }
                }
            }
        }
    }
}

/// 部屋の名前と範囲
fn room(s: &mut Yard, level: Id, name: &str, outline: Ring, holes: Vec<Ring>, ceiling: f64) {
    let id = s.b.doc.new_id();
    s.b.items.push((id, Some(Item::Room(Room { level, name: name.into(), outline, seed: None, finish: crate::plan::trim(name), ceiling, holes, note: 0 }))));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 部品ごとの三角形の数（調べるとき用）
    #[test]
    #[ignore]
    fn weights() {
        for i in 0..crate::plan::KINDS.len() {
            let k = crate::plan::ALL[i];
            let f = form(k);
            println!("{:6} {:3} {}", f.fine.idx.len() / 3, f.rough.len(), k.info().name);
        }
    }

    #[test]
    fn the_widest_free_part_of_a_bay_is_used() {
        let mut ok = [[true; N]; N];
        let cell = DVec2::splat(800.0);
        assert_eq!(widest(&ok, cell), Some(([0, 0], [N, N])));
        // 左の3列がふさがっている
        ok[..3].iter_mut().for_each(|l| *l = [false; N]);
        assert_eq!(widest(&ok, cell), Some(([3, 0], [N, N])));
        // 残りが狭すぎる
        ok[..N - 2].iter_mut().for_each(|l| *l = [false; N]);
        assert_eq!(widest(&ok, cell), None);
    }

    #[test]
    fn bays_face_the_window_and_avoid_the_core() {
        let ring = |x: f64, y: f64| -> Ring { vec![[0.0, 0.0], [x, 0.0], [x, y], [0.0, y]] };
        let prisms = vec![frame::Prism { ring: ring(60_000.0, 40_000.0), z: (0.0, 50_000.0), over: false }];
        let floors: Vec<f64> = (0..11).map(|k| 4400.0 * k as f64).collect();
        let b = Body { prisms, angle: 0.0, uses: vec![Use::Office; floors.len()], floors, voids: vec![], seed: 1, zones: vec![] };
        let dir = std::env::temp_dir().join(format!("light-bim-interior-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for detail in [false, true] {
            let path = dir.join(format!("{detail}.lbim"));
            let _ = std::fs::remove_file(&path);
            let mut doc = Doc::open(&path).unwrap();
            light_bim::build::create(&mut doc, light_bim::build::Template::Blank);
            let level = doc.new_id();
            doc.commit("階", vec![(level, Some(Item::Level(Level { name: "0".into(), z: 0.0 })))]);
            let mut s = Yard::new(&mut doc, "試験", crate::Frame { lat: 34.7, lon: 135.5 });
            let f = frame::build(&mut s, &b).1.unwrap();
            let list = bays(&b, &f, 3, 600.0);
            assert!(list.len() >= 20, "{}", list.len());
            for y in &list {
                let half = y.size / 2.0;
                let at = |x: f64, z: f64| y.at + y.dir.rotate(dvec2(x, z) * half);
                assert!([(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].iter().all(|q| within(at(q.0 * 0.99, q.1 * 0.99), &f.inner[3])), "{y:?} が床の外");
                let c = &f.cores[0].0;
                assert!(region::overlap(&[(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|q| at(q.0, q.1).into()).to_vec(), &c.rect(Core::size(c.lifts) / -2.0, Core::size(c.lifts) / 2.0)) < 1.0, "{y:?} がコアに重なる");
                // 窓に面した区画では、+y の先が建物の外になる
                assert!(!y.out || !within(at(0.0, 1.0) + y.dir.perp() * 2500.0, &f.inner[3]), "{y:?} の向き");
            }
                let mut fit = Fitter::new(detail);
            fit.fit(&mut s, &b, &f);
            let items = std::mem::take(&mut s.b.items);
            doc.commit("内装", items);
            let (mut model, mut scene) = (light_bim::derive::Model::default(), light_bim::scene::Scene::default());
            model.rebuild(&doc.data, &mut scene);
            println!("{detail}: {} 部材 {} 区画 {} 個 形 {}", doc.data.elements.len(), fit.bays, fit.pieces, doc.data.assets.len());
            // 街全体では、形を使い回して部材を減らす
            if detail {
                assert!(doc.data.elements.len() > 4000 && doc.data.rooms.len() > 20);
            } else {
                assert!(doc.data.assets.len() < 60);
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
