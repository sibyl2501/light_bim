//! 図面の計算：建物を平面で切り、切り口と、その奥に見える線を求める。
//!
//! 隠れた線は、奥行きの画像（各画素で最も手前の面までの距離）と比べて取り除く。
//! 結果は線分なので、拡大しても粗くならない。
//! 街並みでは部材が数十万個になるので、形は同じものを1つだけ持ち、図面の座標へは使うたびに移す。

use crate::derive::Model;
use crate::doc::{Data, Id, Material, Role};
use crate::geometry::{self, Kind, Mesh};
use crate::ids::Build;
use crate::joint::Solid;
use crate::layers::Stuff;
use glam::{DQuat, DVec2, DVec3, Vec2, Vec3};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};

/// 平行投影の見方。長さは m。
#[derive(Clone, Copy, Debug)]
pub struct Eye {
    /// 切断面上の点
    pub origin: DVec3,
    /// 図面の右と上
    pub right: DVec3,
    pub up: DVec3,
    /// 切断面から奥へ見る距離
    pub depth: f64,
}

impl Eye {
    pub fn plan(z: f64, depth: f64) -> Self {
        Eye { origin: DVec3::Z * z, right: DVec3::X, up: DVec3::Y, depth }
    }
    /// 鉛直面で切り、水平な向き dir を見る
    pub fn vertical(origin: DVec3, dir: DVec3, depth: f64) -> Self {
        Eye { origin, right: dir.cross(DVec3::Z), up: DVec3::Z, depth }
    }
    fn dir(&self) -> DVec3 {
        self.up.cross(self.right)
    }
    /// 図面上の位置と、切断面からの奥行き
    pub fn see(&self, p: DVec3) -> (DVec2, f64) {
        (DVec2::new(p.dot(self.right), p.dot(self.up)), (p - self.origin).dot(self.dir()))
    }
}

/// 部材1つの切り口。
/// material で塗りの濃さが、layers で層の境の線が決まる。
pub struct Cut {
    pub rings: Vec<Vec<DVec2>>,
    pub material: Material,
    /// 層ごとの切り口
    pub layers: Vec<(Stuff, Vec<Vec<DVec2>>)>,
}

/// 1つの切断面から描いた図。座標は図面の上での m。
/// sheet.rs が縮尺を決めて Page に置く。cuts は太い線と塗りに、lines は細い線になる。
#[derive(Default)]
pub struct Drawing {
    pub cuts: Vec<Cut>,
    /// 奥に見える線
    pub lines: Vec<[DVec2; 2]>,
    pub min: DVec2,
    pub max: DVec2,
}

/// 部材の形。同じ形の部材で共有する。
struct Form {
    mesh: Mesh,
    /// 2個以上の部材が使う形では、辺のつながりを一度だけ求めて残す
    shared: bool,
    edges: OnceLock<Vec<Edge>>,
}

/// 2つの面の境目の辺
#[derive(Clone, Copy)]
struct Edge {
    /// 両端の頂点。番号の小さい方が先。
    ends: [u32; 2],
    /// 両側の三角形の番号。片側にしか面がなければ、2つ目は NONE。
    sides: [u32; 2],
    /// 植栽の葉か人の一部か
    soft: bool,
}

const NONE: u32 = u32::MAX;

impl Form {
    /// 辺の一覧。頂点の番号の順に並べる。
    fn edges(&self) -> Vec<Edge> {
        let mut faces: HashMap<(u32, u32), [u32; 2], Build> = HashMap::with_capacity_and_hasher(self.mesh.idx.len() / 2, Build::default());
        for (n, t) in self.mesh.idx.chunks_exact(3).enumerate() {
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                let e = faces.entry((a.min(b), a.max(b))).or_insert([NONE; 2]);
                e[(e[0] != NONE) as usize] = n as u32;
            }
        }
        let leaf = geometry::is_soft(&self.mesh);
        let mut out: Vec<Edge> = faces.into_iter().map(|((a, b), sides)| Edge { ends: [a, b], sides, soft: leaf(a) }).collect();
        out.sort_unstable_by_key(|e| e.ends);
        out
    }
}

/// 形を置く位置と向き
struct Placed {
    form: Arc<Form>,
    center: DVec3,
    rot: DQuat,
}

impl Placed {
    /// 頂点を図面の座標へ移す。x, y が図面上の位置、z が奥行き。
    fn seen(&self, eye: &Eye) -> Vec<Vec3> {
        let place = |p: &[f32; 3]| {
            let (q, d) = eye.see(self.center + self.rot * Vec3::from(*p).as_dvec3());
            Vec3::new(q.x as f32, q.y as f32, d as f32)
        };
        self.form.mesh.pos.iter().map(place).collect()
    }
}

/// 図に入る部材
struct Piece {
    body: Placed,
    material: Material,
    layers: Vec<(Stuff, Placed)>,
    /// 外構や植栽。図の大きさを決めるときは数えない。
    site: bool,
    /// 図面の座標での範囲
    lo: Vec3,
    hi: Vec3,
}

/// 図に入る部材と、その範囲を求める
fn pieces(data: &Data, model: &Model, eye: &Eye, skip: &HashSet<Role>) -> Vec<Piece> {
    let ids: Vec<Id> = {
        let mut v: Vec<Id> = data.elements.keys().copied().collect();
        v.sort_unstable();
        v
    };
    let joiner = model.joiner(data);
    // 途中の結果：部材の立体と、床を持ち上げる量、層ごとの立体
    struct Found {
        solid: Solid,
        lift: f64,
        layers: Vec<(Stuff, Solid)>,
        material: Material,
        site: bool,
    }
    let found: Vec<Found> = ids.par_iter()
        .filter_map(|id| {
            let e = &data.elements[id];
            let t = data.types.get(&e.ty)?;
            if skip.contains(&t.role) {
                return None;
            }
            let s = joiner.solid(*id, e)?;
            // 画面と同じく、床は2mm上げて、同じ高さにある梁の線が床を通して見えないようにする
            let lift = if t.role == Role::Floor { 0.002 } else { 0.0 };
            let (_, d) = eye.see(s.center + DVec3::Z * lift);
            let reach = s.half.length() as f64;
            if d + reach < 0.0 || d - reach > eye.depth {
                return None;
            }
            // 層は、切断面に掛かる部材でだけ求める
            let layers = if d.abs() < reach { model.layers(data, *id).iter().map(|(l, s)| (l.stuff, s.clone())).collect() } else { vec![] };
            Some(Found { solid: s, lift, layers, material: t.material, site: t.role == Role::Site })
        })
        .collect();

    // 同じ形をまとめ、1つずつ三角形にする
    let key = |s: &Solid| match &s.params {
        Some((k, p)) => (*k, p.iter().map(|v| v.to_bits()).collect::<Vec<u32>>()),
        None => (Kind::Column, (s.half * 2.0).to_array().map(f32::to_bits).to_vec()),
    };
    let mut numbers: HashMap<(Kind, Vec<u32>), usize> = HashMap::new();
    let mut uses: Vec<u32> = vec![];
    let mut number = |s: &Solid| {
        let n = *numbers.entry(key(s)).or_insert_with(|| {
            uses.push(0);
            uses.len() - 1
        });
        uses[n] += 1;
        n
    };
    let which: Vec<(usize, Vec<usize>)> = found.iter().map(|f| (number(&f.solid), f.layers.iter().map(|l| number(&l.1)).collect())).collect();
    let mut list: Vec<((Kind, Vec<u32>), usize)> = numbers.into_iter().collect();
    list.sort_unstable_by_key(|l| l.1);
    let forms: Vec<Arc<Form>> = list.into_par_iter().map(|((kind, bits), n)| {
        let p: Vec<f32> = bits.into_iter().map(f32::from_bits).collect();
        Arc::new(Form { mesh: geometry::build(kind, &p), shared: uses[n] > 1, edges: OnceLock::new() })
    }).collect();
    let place = |s: &Solid, lift: f64, n: usize| Placed { form: forms[n].clone(), center: s.center + DVec3::Z * lift, rot: s.rot };
    found.into_par_iter().zip(which).map(|(f, (n, inner))| {
        let body = place(&f.solid, f.lift, n);
        let (lo, hi) = body.seen(eye).into_iter().fold((Vec3::MAX, Vec3::MIN), |(l, h), p| (l.min(p), h.max(p)));
        let layers = f.layers.iter().zip(inner).map(|((stuff, s), n)| (*stuff, place(s, f.lift, n))).collect();
        Piece { body, material: f.material, layers, site: f.site, lo, hi }
    }).collect()
}

/// 切断面を面の境目からわずかにずらし、面と切断面がちょうど重なるのを避ける
const NUDGE: f32 = 2e-5;

/// 立体を z = 0 で切った輪郭。pos は図面の座標へ移した頂点、idx は三角形。
fn section(pos: &[Vec3], idx: &[u32]) -> Vec<Vec<DVec2>> {
    // 切り口の点は、切った辺ごとに1つ。辺の番号でつなぐので、誤差で途切れない。
    type Key = (u32, u32);
    let front = |i: u32| pos[i as usize].z < NUDGE;
    // 大半の部材は切断面に掛からない
    let ahead = pos.iter().filter(|p| p.z < NUDGE).count();
    if ahead == 0 || ahead == pos.len() {
        return vec![];
    }
    let mut next: HashMap<Key, Vec<Key>, Build> = HashMap::default();
    let mut at: HashMap<Key, DVec2, Build> = HashMap::default();
    for t in idx.chunks_exact(3) {
        let (mut enter, mut leave) = (None, None);
        // 切断面をまたぐ三角形では、辺のうち2つが切断面と交わる。手前から奥へ向かう辺を leave、逆を enter とすると、
        // 隣の三角形とは向きが逆になるので、enter から leave へつなぐだけで輪郭が一周する。
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            if front(a) == front(b) {
                continue;
            }
            let key = (a.min(b), a.max(b));
            at.entry(key).or_insert_with(|| {
                let (p, q) = (pos[key.0 as usize], pos[key.1 as usize]);
                p.lerp(q, (NUDGE - p.z) / (q.z - p.z)).truncate().as_dvec2()
            });
            if front(a) { leave = Some(key) } else { enter = Some(key) }
        }
        if let (Some(a), Some(b)) = (enter, leave) {
            next.entry(a).or_default().push(b);
        }
    }
    let mut rings = vec![];
    let mut starts: Vec<Key> = next.keys().copied().collect();
    starts.sort_unstable();
    for s in starts {
        // 始めの点に戻るまで、次の点をたどる
        while let Some(mut k) = next.get_mut(&s).and_then(Vec::pop) {
            let mut ring = vec![at[&s]];
            while k != s {
                ring.push(at[&k]);
                let Some(n) = next.get_mut(&k).and_then(Vec::pop) else { break };
                k = n;
            }
            let ring = straighten(ring);
            if ring.len() >= 3 {
                rings.push(ring);
            }
        }
    }
    rings
}

/// 一直線上の点を除く
fn straighten(ring: Vec<DVec2>) -> Vec<DVec2> {
    let n = ring.len();
    let mut out: Vec<DVec2> = vec![];
    for i in 0..n {
        let (a, b, c) = (out.last().copied().unwrap_or(ring[(i + n - 1) % n]), ring[i], ring[(i + 1) % n]);
        if a.distance(b) > 1e-5 && (b - a).normalize_or_zero().perp_dot((c - b).normalize_or_zero()).abs() > 1e-4 {
            out.push(b);
        }
    }
    out
}

/// 奥行きの画像
struct Depth {
    min: Vec2,
    px: f32,
    w: usize,
    h: usize,
    data: Vec<AtomicU32>,
}

impl Depth {
    fn new(min: Vec2, max: Vec2) -> Self {
        let size = (max - min).max(Vec2::splat(0.1));
        let px = (size.max_element() / 4000.0).max(0.002);
        let (w, h) = ((size.x / px) as usize + 3, (size.y / px) as usize + 3);
        let far = f32::MAX.to_bits();
        Depth { min: min - px, px, w, h, data: (0..w * h).map(|_| AtomicU32::new(far)).collect() }
    }
    fn put(&self, x: usize, y: usize, d: f32) {
        // 正の値だけなので、ビット列の大小が値の大小と一致する
        let (cell, d) = (&self.data[y * self.w + x], d.max(0.0).to_bits());
        // 読むだけなら処理が軽いので、手前になるときだけ書き換える
        if d < cell.load(Ordering::Relaxed) {
            cell.fetch_min(d, Ordering::Relaxed);
        }
    }
    fn cell(&self, p: Vec2) -> Vec2 {
        (p - self.min) / self.px - 0.5
    }
    /// 画素の列のうち、多角形の辺で区切られた区間を塗る
    fn fill(&self, rings: &[Vec<DVec2>]) {
        let c: Vec<Vec<Vec2>> = rings.iter().map(|r| r.iter().map(|p| self.cell(p.as_vec2())).collect()).collect();
        let (lo, hi) = c.iter().flatten().fold((f32::MAX, f32::MIN), |(l, h), p| (l.min(p.y), h.max(p.y)));
        if hi < 0.0 || lo > self.h as f32 - 1.0 {
            return;
        }
        for y in lo.ceil().max(0.0) as usize..=(hi.floor().max(0.0) as usize).min(self.h - 1) {
            let mut xs: Vec<f32> = vec![];
            for r in &c {
                for i in 0..r.len() {
                    let (a, b) = (r[i], r[(i + 1) % r.len()]);
                    if (a.y > y as f32) != (b.y > y as f32) {
                        xs.push(a.x + (y as f32 - a.y) / (b.y - a.y) * (b.x - a.x));
                    }
                }
            }
            // 行 y と輪郭の交点を左から並べると、1つ目から2つ目、3つ目から4つ目の間が内側になる。
            // 切り口は切断面の上にあるので、奥行きは 0。
            xs.sort_by(f32::total_cmp);
            for s in xs.chunks_exact(2).filter(|s| s[1] >= 0.0 && s[0] <= self.w as f32 - 1.0) {
                for x in s[0].ceil().max(0.0) as usize..=(s[1].floor().max(0.0) as usize).min(self.w - 1) {
                    self.put(x, y, 0.0);
                }
            }
        }
    }
    /// 三角形を奥行きの画像に描く
    fn triangle(&self, p: [Vec3; 3]) {
        let c = p.map(|p| self.cell(p.truncate()));
        let area = (c[1] - c[0]).perp_dot(c[2] - c[0]);
        if area.abs() < 1e-6 {
            return;
        }
        let lo = c[0].min(c[1]).min(c[2]).ceil().max(Vec2::ZERO);
        let hi = c[0].max(c[1]).max(c[2]).floor().min(Vec2::new(self.w as f32 - 1.0, self.h as f32 - 1.0));
        // 奥行きは画面上で1次式になるので、行ごとに両端を求め、その間を塗る
        // 三角形の中で値 f が、x と y に1画素進むごとにどれだけ増えるか
        let grad = |f: fn(&Vec3) -> f32| {
            let (d1, d2) = (f(&p[1]) - f(&p[0]), f(&p[2]) - f(&p[0]));
            let (e1, e2) = (c[1] - c[0], c[2] - c[0]);
            Vec2::new(d1 * e2.y - d2 * e1.y, d2 * e1.x - d1 * e2.x) / area
        };
        let slope = grad(|v| v.z);
        if lo.y > hi.y || lo.x > hi.x {
            return;
        }
        for y in lo.y as usize..=hi.y as usize {
            let (mut x0, mut x1) = (f32::MAX, f32::MIN);
            for i in 0..3 {
                let (a, b) = (c[i], c[(i + 1) % 3]);
                let t = (y as f32 - a.y) / (b.y - a.y);
                if (0.0..=1.0).contains(&t) {
                    let x = a.x + (b.x - a.x) * t;
                    (x0, x1) = (x0.min(x), x1.max(x));
                } else if a.y == b.y && a.y == y as f32 {
                    (x0, x1) = (x0.min(a.x).min(b.x), x1.max(a.x).max(b.x));
                }
            }
            let (x0, x1) = (x0.ceil().max(lo.x), x1.floor().min(hi.x));
            if x0 > x1 {
                continue;
            }
            for x in x0 as usize..=x1 as usize {
                let d = p[0].z + slope.dot(Vec2::new(x as f32, y as f32) - c[0]);
                // 切断面より手前の部分は、切り取られていて見えない
                if d >= NUDGE {
                    self.put(x, y, d);
                }
            }
        }
    }
    /// 奥行き d の点が見えるか。周囲の画素のうち最も奥の値と比べ、輪郭の線が消えないようにする。
    fn sees(&self, p: Vec2, d: f32) -> bool {
        let c = self.cell(p).round();
        let (x, y) = (c.x as i64, c.y as i64);
        if x < 1 || y < 1 || x + 1 >= self.w as i64 || y + 1 >= self.h as i64 {
            return true;
        }
        (y as usize - 1..=y as usize + 1).any(|y| {
            let row = &self.data[y * self.w + x as usize - 1..][..3];
            row.iter().any(|v| d <= f32::from_bits(v.load(Ordering::Relaxed)) + 0.001)
        })
    }
    /// lo から hi までの範囲に収まる部材が、手前の面にすべて隠れるか。true なら、中のどの点でも sees は false になる。
    fn hides(&self, lo: Vec3, hi: Vec3) -> bool {
        // sees が見る周囲の1画素に、計算の誤差の分をもう1画素加える
        let (a, b) = (self.cell(lo.truncate()).round() - 2.0, self.cell(hi.truncate()).round() + 2.0);
        if a.x < 0.0 || a.y < 0.0 || b.x >= self.w as f32 || b.y >= self.h as f32 {
            return false;
        }
        (a.y as usize..=b.y as usize).all(|y| {
            let row = &self.data[y * self.w..][a.x as usize..=b.x as usize];
            row.iter().all(|v| lo.z > f32::from_bits(v.load(Ordering::Relaxed)) + 0.001)
        })
    }
}

/// 図に描く辺：角になっている辺と、曲面の輪郭。pos は図面の座標へ移した頂点。
fn outlines(form: &Form, pos: &[Vec3], mut each: impl FnMut(Vec3, Vec3)) {
    let idx = &form.mesh.idx;
    let normal = |t: u32| {
        let [a, b, c] = [0, 1, 2].map(|k| pos[idx[t as usize * 3 + k] as usize]);
        (b - a).cross(c - a).normalize_or_zero()
    };
    let own;
    let edges = if form.shared { form.edges.get_or_init(|| form.edges()) } else { own = form.edges(); &own };
    for e in edges {
        // 描くのは、片側にしか面のない辺、2つの面の向きが30度以上違う辺、曲面で表と裏の境目になる辺
        let drawn = e.sides[1] == NONE || {
            let (a, b) = (normal(e.sides[0]), normal(e.sides[1]));
            // 植栽の葉と人は、外側の輪郭だけを描く
            a.dot(b) < 0.866 && !e.soft || (a.z > 1e-4) != (b.z > 1e-4) && a.dot(b) < 0.9999
        };
        if drawn {
            each(pos[e.ends[0] as usize], pos[e.ends[1] as usize]);
        }
    }
}

/// 1枚の図を計算する。crop なら、建物の周囲 crop（m）までで切り抜く。None なら外構も含めて全体を描く。
///
/// 1. 図に入る部材を選び、図面の座標での範囲を求める（pieces）
/// 2. 部材の面を奥行きの画像（Depth）に描く。切断面に掛かる部材は、切り口の輪郭も求める（section）
/// 3. 部材の辺（outlines）のうち、手前の面に隠れない部分だけを線にする（visible）
/// 4. 範囲からはみ出した線を切り詰め、重なった線を1本にする
///
/// 2 をすべて終えてから 3 に進む。途中の画像と比べると、後から描く面に隠れる線が残ってしまう。
pub fn draw(data: &Data, model: &Model, eye: &Eye, skip: &HashSet<Role>, crop: Option<f64>) -> Drawing {
    // 1. 図に入る部材。crop を指定したときは、建物の周りの一定の範囲だけを残す。
    let mut list = pieces(data, model, eye, skip);
    let bounds = |list: &[Piece], site: bool| {
        let all = list.iter().filter(|p| site || !p.site);
        all.fold((Vec3::MAX, Vec3::MIN), |a, p| (a.0.min(p.lo), a.1.max(p.hi)))
    };
    let window = crop.map(|c| (bounds(&list, false), c)).filter(|((lo, hi), _)| lo.x <= hi.x).map(|((lo, hi), c)| (lo.truncate().as_dvec2() - c, hi.truncate().as_dvec2() + c));
    if let Some((lo, hi)) = window {
        list.retain(|p| {
            let (a, b) = (p.lo.truncate().as_dvec2(), p.hi.truncate().as_dvec2());
            // 植栽や車は、途中で切れるなら描かない
            let whole = a.cmpge(lo).all() && b.cmple(hi).all();
            a.cmple(hi).all() && b.cmpge(lo).all() && (whole || !p.site || p.body.form.mesh.triangles() <= 12)
        });
    }
    let depth_limit = eye.depth as f32;
    let (mut lo, mut hi) = bounds(&list, true);
    if let Some((l, h)) = window {
        lo = lo.max(l.as_vec2().extend(f32::MIN));
        hi = hi.min(h.as_vec2().extend(f32::MAX));
    }
    if list.is_empty() || lo.x > hi.x {
        return Drawing::default();
    }
    // 2. 奥行きの画像と、切り口の輪郭
    let buffer = Depth::new(lo.truncate(), hi.truncate());
    let cuts: Vec<Cut> = list
        .par_iter()
        .filter_map(|p| {
            // 切断面に掛からず、すでに描いた面に隠れている部材は、描いても画像が変わらない
            if p.lo.z >= NUDGE && buffer.hides(p.lo, p.hi) {
                return None;
            }
            let (pos, idx) = (p.body.seen(eye), &p.body.form.mesh.idx);
            for t in idx.chunks_exact(3) {
                let v = [t[0], t[1], t[2]].map(|i| pos[i as usize]);
                if v.iter().any(|v| v.z > 0.0) {
                    buffer.triangle(v);
                }
            }
            let rings = section(&pos, idx);
            buffer.fill(&rings);
            let layers = p.layers.iter().map(|(l, m)| (*l, section(&m.seen(eye), &m.form.mesh.idx))).filter(|l| !l.1.is_empty()).collect();
            (!rings.is_empty()).then_some(Cut { rings, material: p.material, layers })
        })
        .collect();
    // 3. 手前の面に隠れない線
    let lines: Vec<[DVec2; 2]> = list
        .par_iter()
        .flat_map_iter(|p| {
            let mut out = vec![];
            if !buffer.hides(p.lo.max(Vec3::new(f32::MIN, f32::MIN, NUDGE)), p.hi) {
                outlines(&p.body.form, &p.body.seen(eye), |a, b| visible(&buffer, a, b, depth_limit, &mut out));
            }
            out
        })
        .collect();
    // 4. 範囲の外を除き、重なった線を1本にまとめて、全体の範囲を求める
    let lines = match window {
        Some((lo, hi)) => lines.into_iter().filter_map(|l| clip(l, lo, hi)).collect(),
        None => lines,
    };
    let cuts = cuts.into_iter().filter(|c| window.is_none_or(|(lo, hi)| c.rings.iter().flatten().all(|p| p.cmpge(lo).all() && p.cmple(hi).all()))).collect();
    // 手前と奥で完全に重なる線は1本にする
    let mut seen: HashSet<_, Build> = HashSet::default();
    let lines: Vec<_> = lines
        .into_iter()
        .filter(|l| {
            let k = |p: DVec2| ((p.x * 500.0).round() as i64, (p.y * 500.0).round() as i64);
            let (a, b) = (k(l[0]), k(l[1]));
            seen.insert((a.min(b), a.max(b)))
        })
        .collect();
    let mut d = Drawing { cuts, lines, min: DVec2::MAX, max: DVec2::MIN };
    for p in d.lines.iter().flatten().chain(d.cuts.iter().flat_map(|c| c.rings.iter().flatten())) {
        d.min = d.min.min(*p);
        d.max = d.max.max(*p);
    }
    d
}

/// 線分を長方形の中に切り詰める
fn clip([a, b]: [DVec2; 2], lo: DVec2, hi: DVec2) -> Option<[DVec2; 2]> {
    let d = b - a;
    let (mut t0, mut t1) = (0f64, 1f64);
    for k in 0..2 {
        if d[k].abs() < 1e-12 {
            if a[k] < lo[k] || a[k] > hi[k] {
                return None;
            }
        } else {
            let (p, q) = ((lo[k] - a[k]) / d[k], (hi[k] - a[k]) / d[k]);
            (t0, t1) = (t0.max(p.min(q)), t1.min(p.max(q)));
        }
    }
    (t1 - t0 > 1e-9).then(|| [a + d * t0, a + d * t1])
}

/// 辺のうち見える部分を線分にする
fn visible(buffer: &Depth, mut a: Vec3, mut b: Vec3, limit: f32, out: &mut Vec<[DVec2; 2]>) {
    // 切断面より奥、かつ見る範囲より手前に切り詰める
    for (z, keep_far) in [(NUDGE, true), (limit, false)] {
        let inside = |p: Vec3| if keep_far { p.z >= z } else { p.z <= z };
        match (inside(a), inside(b)) {
            (false, false) => return,
            (true, true) => {}
            (ia, _) => {
                let m = a.lerp(b, (z - a.z) / (b.z - a.z));
                if ia { b = m } else { a = m }
            }
        }
    }
    let len = a.truncate().distance(b.truncate());
    if len < 1e-4 {
        return; // 奥へまっすぐ伸びる辺は、図では点になる
    }
    let n = (len / buffer.px).ceil().max(2.0) as usize;
    // 辺の上に1画素おきに点を取り、見えるかを調べる。見える点が続く範囲（runs）を、1本の線にする。
    let seen: Vec<bool> = (0..=n).map(|i| a.lerp(b, i as f32 / n as f32)).map(|p| buffer.sees(p.truncate(), p.z)).collect();
    // 画素の粗さによる1〜2点の途切れはつなぎ、同じ長さの切れ端は捨てる
    let mut runs: Vec<(usize, usize)> = vec![];
    for i in (0..=n).filter(|i| seen[*i]) {
        match runs.last_mut() {
            Some(r) if i - r.1 <= 3 => r.1 = i,
            _ => runs.push((i, i)),
        }
    }
    let at = |i: usize| a.lerp(b, i as f32 / n as f32).truncate().as_dvec2();
    for (s, e) in runs {
        if e - s > 2 || (s == 0 && e == n) {
            out.push([at(s), at(e)]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::{Builder, Template, corners, create, type_ids};
    use crate::doc::{Doc, Item};
    use crate::scene::Scene;

    fn empty(name: &str) -> Doc {
        let path = std::env::temp_dir().join(format!("light-bim-draw-{name}-{}.lbim", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut d = Doc::open(&path).unwrap();
        create(&mut d, Template::Empty);
        d
    }

    fn model(d: &Doc) -> Model {
        let mut m = Model::default();
        m.rebuild(&d.data, &mut Scene::default());
        m
    }

    fn area(r: &[DVec2]) -> f64 {
        crate::roof::area(r)
    }

    fn has(d: &Drawing, a: [f64; 2], b: [f64; 2]) -> bool {
        let (a, b) = (DVec2::from(a), DVec2::from(b));
        let near = |p: DVec2, q: DVec2| p.distance(q) < 0.03;
        d.lines.iter().any(|l| near(l[0], a) && near(l[1], b) || near(l[0], b) && near(l[1], a))
    }

    #[test]
    fn cut_areas_match_sections() {
        let mut doc = empty("cut");
        let ty = type_ids(&doc.data);
        let mut b = Builder::new(&mut doc);
        b.member(ty["C1"], DVec3::ZERO, DVec3::new(0.0, 0.0, 3500.0));
        b.member(ty["SC1"], DVec3::new(6000.0, 0.0, 0.0), DVec3::new(6000.0, 0.0, 3500.0));
        b.member(ty["C3 円柱"], DVec3::new(12_000.0, 0.0, 0.0), DVec3::new(12_000.0, 0.0, 3500.0));
        let items = b.items;
        doc.commit("柱", items);
        let d = draw(&doc.data, &model(&doc), &Eye::plan(1.2, 3.0), &HashSet::new(), None);
        let sizes: Vec<f64> = d.cuts.iter().map(|c| c.rings.iter().map(|r| area(r)).sum::<f64>().abs()).collect();
        let tube = 0.5 * 0.5 - 0.456 * 0.456;
        let round = 0.35f64.powi(2) * std::f64::consts::PI;
        for (got, want) in sizes.iter().zip([0.64, tube, round]) {
            assert!((got / want - 1.0).abs() < 0.01, "切り口の面積 {got} が {want} と違う");
        }
        assert_eq!(d.cuts[1].rings.len(), 2, "角形鋼管は内側の輪郭も持つ");
    }

    #[test]
    fn floor_hides_beams_below_but_not_edges() {
        let mut doc = empty("hidden");
        let ty = type_ids(&doc.data);
        let mut b = Builder::new(&mut doc);
        let beam = b.member(ty["G1"], DVec3::new(-3000.0, 3000.0, 3500.0), DVec3::new(9000.0, 3000.0, 3500.0));
        b.slab(ty["S18"], DVec3::new(0.0, 0.0, 3500.0), corners(DVec2::ZERO, DVec2::splat(6000.0)), DVec2::ZERO);
        let items = b.items;
        doc.commit("梁と床", items);
        let m = model(&doc);
        let eye = Eye::plan(4.7, 3.0);
        let d = draw(&doc.data, &m, &eye, &HashSet::new(), None);
        assert!(has(&d, [0.0, 0.0], [6.0, 0.0]), "床の縁が見えない");
        assert!(has(&d, [-3.0, 3.225], [0.0, 3.225]), "床の外に出た梁が見えない");
        assert!(!d.lines.iter().any(|l| (l[0].y - 3.225).abs() < 0.02 && l[0].x.min(l[1].x) < 3.0 && l[0].x.max(l[1].x) > 3.0), "床の下の梁が見えている");
        // 伏図では床を除くので、梁が端まで見える
        let d = draw(&doc.data, &m, &eye, &[Role::Floor].into(), None);
        assert!(has(&d, [-3.0, 3.225], [9.0, 3.225]));
        // 見る範囲の外にある部材は描かない
        doc.commit("床を削除", vec![(beam, None::<Item>)]);
        assert!(draw(&doc.data, &model(&doc), &Eye::plan(20.0, 2.0), &HashSet::new(), None).lines.is_empty());
    }

    #[test]
    fn vertical_section_shows_storeys() {
        let mut doc = empty("section");
        let ty = type_ids(&doc.data);
        let mut b = Builder::new(&mut doc);
        b.wall(ty["W18"], DVec3::new(0.0, 0.0, 0.0), DVec2::new(0.0, 6000.0), 3500.0, vec![]);
        b.slab(ty["S18"], DVec3::new(0.0, 0.0, 3500.0), corners(DVec2::ZERO, DVec2::new(8000.0, 6000.0)), DVec2::ZERO);
        let items = b.items;
        doc.commit("壁と床", items);
        // y = 3m で切り、北を見る。右が東になる。
        let eye = Eye::vertical(DVec3::new(0.0, 3.0, 0.0), DVec3::Y, 10.0);
        assert_eq!((eye.right, eye.dir()), (DVec3::X, DVec3::Y));
        let d = draw(&doc.data, &model(&doc), &eye, &HashSet::new(), None);
        assert_eq!(d.cuts.len(), 2);
        assert!((area(&d.cuts[0].rings[0]).abs() - 0.18 * 3.5).abs() < 1e-3);
        assert!((d.max.y - 3.502).abs() < 1e-3 && (d.max.x - 8.0).abs() < 1e-3);
    }
}
