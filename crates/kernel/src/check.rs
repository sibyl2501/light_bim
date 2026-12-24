//! 足し引きの確認。正解は、カーネルを使わない方法（ます目の数え上げ、点の内外判定）で求める。

use crate::body::Origin;
use crate::{Body, Cap, Error, Mesh, Op, Point, UNIT, mm};
use std::collections::{HashMap, HashSet};

// ---- 道具 ----

struct Dice(u64);

impl Dice {
    fn new(seed: u64) -> Self {
        Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    fn roll(&mut self, n: i64) -> i64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 11) % n as u64) as i64
    }
    /// 粗い格子の上の点。面・辺・頂点がわざと重なるようにする。
    fn point(&mut self, n: i64) -> Point {
        std::array::from_fn(|_| self.roll(n + 1))
    }
}

/// すべての辺に、逆向きの相手が同じ数だけあるか
fn closed(m: &Mesh) -> bool {
    let mut n: HashMap<(u32, u32), i32> = HashMap::new();
    for t in &m.tris {
        for i in 0..3 {
            let (a, b) = (t[i], t[(i + 1) % 3]);
            *n.entry((a.min(b), a.max(b))).or_default() += if a < b { 1 } else { -1 };
        }
    }
    n.values().all(|v| *v == 0)
}

fn mesh_volume(m: &Mesh) -> f64 {
    m.tris.iter().map(|t| t.map(|i| m.pos[i as usize])).map(|[a, b, c]| {
        a[0] * (b[1] * c[2] - b[2] * c[1]) + a[1] * (b[2] * c[0] - b[0] * c[2]) + a[2] * (b[0] * c[1] - b[1] * c[0])
    }).sum::<f64>() / 6.0
}

/// 点のまわりを表面が何周するか。内側なら1、外側なら0。
fn winding(m: &Mesh, p: [f64; 3]) -> f64 {
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    m.tris.iter().map(|t| {
        let [a, b, c] = t.map(|i| std::array::from_fn(|k| m.pos[i as usize][k] - p[k]));
        let [x, y, z] = [a, b, c].map(|v| dot(v, v).sqrt());
        let det = a[0] * (b[1] * c[2] - b[2] * c[1]) + a[1] * (b[2] * c[0] - b[0] * c[2]) + a[2] * (b[0] * c[1] - b[1] * c[0]);
        2.0 * det.atan2(x * y * z + dot(a, b) * z + dot(b, c) * x + dot(c, a) * y)
    }).sum::<f64>() / (4.0 * std::f64::consts::PI)
}

/// 形を表す値。面の由来と、求めた順序にはよらない。
fn signature(b: &Body) -> Vec<Vec<Vec<[u64; 3]>>> {
    let (s, source) = b.gather(|_| Origin { part: 0, face: 0 }).unwrap();
    let mut out: Vec<Vec<Vec<[u64; 3]>>> = s.faces.iter().map(|f| {
        let mut loops: Vec<Vec<[u64; 3]>> = f.loops.iter().map(|r| {
            let mut r: Vec<[u64; 3]> = r.iter().map(|v| b.verts[source[*v as usize] as usize].at.key()).collect();
            // 同じ頂点を2回通る輪郭もあるので、並び全体が最小になる始点を選ぶ
            let k = (0..r.len()).min_by_key(|i| [&r[*i..], &r[..*i]].concat()).unwrap();
            r.rotate_left(k);
            r
        }).collect();
        loops.sort();
        loops
    }).collect();
    out.sort();
    out
}

/// 閉じた立体であることを確かめて、体積を返す
fn sound(b: &Body) -> f64 {
    let s = b.shell().unwrap();
    let m = s.mesh().unwrap_or_else(|e| {
        // どの面で失敗したかを示す
        let bad = s.faces.iter().filter(|f| crate::Shell { verts: s.verts.clone(), faces: vec![(*f).clone()] }.mesh().is_err());
        let at = |v: &u32| s.verts[*v as usize].map(|v| v / UNIT);
        let list: Vec<_> = bad.map(|f| (f.normal, f.loops.iter().map(|r| r.iter().map(|v| (*v, at(v))).collect::<Vec<_>>()).collect::<Vec<_>>())).collect();
        panic!("{e}: {list:?}")
    });
    assert!(closed(&m));
    let v = b.volume();
    assert!((mesh_volume(&m) - v).abs() <= v * 1e-9 + 1e-13, "{} {v}", mesh_volume(&m));
    v
}

// ---- 面・辺・頂点が重なる場合 ----

fn cuboid(part: u32, lo: [f64; 3], hi: [f64; 3]) -> Body {
    Body::cuboid(part, lo.map(mm), hi.map(mm)).unwrap()
}

/// 長さ4m、厚さ200mm、高さ3m の壁
fn wall() -> Body {
    cuboid(0, [0.0; 3], [4000.0, 200.0, 3000.0])
}

#[test]
fn openings_in_a_wall() {
    // 開口の範囲（mm）、取り除かれる体積（m³）、結果の面の数
    type Case = (&'static str, [f64; 3], [f64; 3], f64, usize);
    let cases: [Case; 14] = [
        ("貫通する窓", [1000.0, -10.0, 900.0], [2600.0, 210.0, 2000.0], 1.6 * 0.2 * 1.1, 10),
        ("壁の両面とそろう", [1000.0, 0.0, 900.0], [2600.0, 200.0, 2000.0], 1.6 * 0.2 * 1.1, 10),
        ("床まで開く", [1000.0, 0.0, 0.0], [1900.0, 200.0, 2100.0], 0.9 * 0.2 * 2.1, 10),
        ("上端までで壁が2つに分かれる", [1000.0, 0.0, 0.0], [1900.0, 200.0, 3000.0], 0.9 * 0.2 * 3.0, 12),
        ("端の角を切り欠く", [0.0, 0.0, 2000.0], [500.0, 200.0, 3000.0], 0.5 * 0.2 * 1.0, 8),
        ("厚さの途中まで", [1000.0, 0.0, 900.0], [2600.0, 50.0, 2000.0], 1.6 * 0.05 * 1.1, 11),
        ("壁の中の空洞", [1000.0, 50.0, 900.0], [2600.0, 150.0, 2000.0], 1.6 * 0.1 * 1.1, 12),
        ("壁をちょうど覆う", [0.0, 0.0, 0.0], [4000.0, 200.0, 3000.0], 2.4, 0),
        ("壁を大きく覆う", [-1.0, -1.0, -1.0], [4001.0, 201.0, 3001.0], 2.4, 0),
        ("面で接する", [1000.0, 200.0, 900.0], [2600.0, 400.0, 2000.0], 0.0, 6),
        ("辺で接する", [4000.0, 200.0, 0.0], [5000.0, 300.0, 3000.0], 0.0, 6),
        ("頂点で接する", [4000.0, 200.0, 3000.0], [5000.0, 300.0, 4000.0], 0.0, 6),
        ("離れている", [9000.0, 0.0, 0.0], [9100.0, 200.0, 100.0], 0.0, 6),
        ("0.01mm だけ掛かる", [3999.99, -1.0, -1.0], [5000.0, 201.0, 3001.0], 0.00001 * 0.2 * 3.0, 6),
    ];
    for (name, lo, hi, gone, faces) in cases {
        let cut = wall().subtract(&[cuboid(1, lo, hi)]).unwrap();
        assert!((sound(&cut) - (2.4 - gone)).abs() < 1e-12, "{name}: {}", cut.volume());
        assert_eq!(cut.shell().unwrap().faces.len(), faces, "{name}");
        let both = wall().combine(&cuboid(1, lo, hi), Op::Intersect).unwrap();
        assert!((sound(&both) - gone).abs() < 1e-12, "{name}（重なり）");
        let sum = wall().combine(&cuboid(1, lo, hi), Op::Union).unwrap();
        let tool = cuboid(1, lo, hi).volume();
        assert!((sound(&sum) - (2.4 + tool - gone)).abs() < 1e-11, "{name}（和）");
    }
}

#[test]
fn neighbouring_openings() {
    let base = wall();
    let hole = |x0, z0, x1, z1| cuboid(1, [x0, 0.0, z0], [x1, 200.0, z1]);
    // 辺を共有する2つの窓は、1つの大きな窓になる
    let two = base.subtract(&[hole(1000.0, 1000.0, 1500.0, 2000.0), hole(1500.0, 1000.0, 2000.0, 2000.0)]).unwrap();
    let one = base.subtract(&[hole(1000.0, 1000.0, 2000.0, 2000.0)]).unwrap();
    assert_eq!(signature(&two), signature(&one));
    // 重なる窓、同じ窓を2回
    let lap = base.subtract(&[hole(1000.0, 1000.0, 1700.0, 2000.0), hole(1300.0, 1000.0, 2000.0, 2000.0)]).unwrap();
    assert_eq!(signature(&lap), signature(&one));
    let twice = one.subtract(&[hole(1000.0, 1000.0, 2000.0, 2000.0)]).unwrap();
    assert_eq!(signature(&twice), signature(&one));
    // 角だけで接する2つの窓。接する線では4枚の面が出会う。
    let corner = base.subtract(&[hole(1000.0, 1000.0, 1500.0, 1500.0), hole(1500.0, 1500.0, 2000.0, 2000.0)]).unwrap();
    assert!((sound(&corner) - (2.4 - 2.0 * 0.05)).abs() < 1e-12);
    // 引いた部分を足し戻すと、元の壁に戻る
    let back = one.combine(&hole(1000.0, 1000.0, 2000.0, 2000.0), Op::Union).unwrap();
    assert_eq!(signature(&back), signature(&base));
}

#[test]
fn origins_and_areas_survive() {
    // 開口の内側の面だけの面積（額縁の見込みの面積）
    let cut = wall().subtract(&[cuboid(7, [1000.0, 0.0, 900.0], [2600.0, 200.0, 2000.0])]).unwrap();
    assert!((cut.area(|o| o.part == 7) - 2.0 * (1.6 + 1.1) * 0.2).abs() < 1e-12);
    // 手前の面（番号2）は、開口の分だけ減る
    assert!((cut.area(|o| o == Origin { part: 0, face: 2 }) - (4.0 * 3.0 - 1.6 * 1.1)).abs() < 1e-12);
    let s = cut.shell().unwrap();
    let front = s.faces.iter().find(|f| f.origin == Origin { part: 0, face: 2 }).unwrap();
    assert_eq!(front.loops.iter().map(Vec::len).collect::<Vec<_>>(), [4, 4]);
    assert_eq!(front.normal, [0.0, -1.0, 0.0]);
}

#[test]
fn slopes_and_round_holes() {
    // 屋根の勾配で上端を切った壁に、斜めの梁を通す
    let ring = vec![vec![[0, 0], [mm(4000.0), 0], [mm(4000.0), mm(200.0)], [0, mm(200.0)]]];
    let top = [[0, 0, mm(2000.0)], [mm(4000.0), 0, mm(3000.0)], [0, mm(200.0), mm(2000.0)]];
    let w = Body::prism(0, 2, &ring, Cap::At(0), Cap::Through(top)).unwrap();
    assert!((sound(&w) - 4.0 * 0.2 * 2.5).abs() < 1e-12);
    let beam = Body::brick(1, [mm(1000.0), mm(-300.0), mm(1000.0)], [mm(120.0), mm(35.0), 0], [mm(-210.0), mm(720.0), 0], [0, 0, mm(240.0)]).unwrap();
    let cut = w.subtract(std::slice::from_ref(&beam)).unwrap();
    // 壁の厚さを斜めに横切る平行四辺形の面積 × 高さ
    let width = 120.0 + 35.0 * 210.0 / 720.0;
    assert!((w.volume() - sound(&cut) - width * 200.0 * 240.0 * 1e-9).abs() < 1e-12);

    // 48角形の配管の穴。面を細かく分けても、残る面は1枚に戻る。
    let r = |i: usize| i as f64 / 48.0 * std::f64::consts::TAU;
    let circle: Vec<[i64; 2]> = (0..48).map(|i| [mm(1500.0 + 75.0 * r(i).cos()), mm(2000.0 + 75.0 * r(i).sin())]).collect();
    let pipe = Body::prism(1, 1, &[circle], Cap::At(mm(-50.0)), Cap::At(mm(250.0))).unwrap();
    let hole = wall().subtract(std::slice::from_ref(&pipe)).unwrap();
    assert!((2.4 - sound(&hole) - pipe.volume() * 200.0 / 300.0).abs() < 1e-12);
    assert_eq!(hole.shell().unwrap().faces.len(), 6 + 48);
}

#[test]
fn bad_input_is_refused() {
    let e = |r: crate::Result<Body>| r.map(|_| ()).unwrap_err();
    let up = |r: &[[i64; 2]]| Body::prism(0, 2, &[r.to_vec()], Cap::At(0), Cap::At(100));
    assert_eq!(e(up(&[[0, 0], [10, 10], [10, 0], [0, 10]])), Error::Crossing);
    assert_eq!(e(up(&[[0, 0], [10, 0], [20, 0]])), Error::Flat);
    assert_eq!(e(up(&[[0, 0], [crate::LIMIT + 1, 0], [0, 10]])), Error::TooLarge);
    assert_eq!(e(Body::cuboid(0, [0; 3], [10, 0, 10])), Error::Flat);
    assert_eq!(e(Body::brick(0, [0; 3], [10, 0, 0], [0, 10, 0], [10, 10, 0])), Error::Flat);
    assert_eq!(e(Body::convex(0, &[[[0, 0, 0], [1, 0, 0], [0, 1, 0]], [[0, 0, 0], [0, 0, 1], [1, 0, 0]]])), Error::Unbounded);
    // 渡した点は範囲内でも、残りの角が範囲を出る。どの向きでも断る。
    let far = crate::LIMIT / 2 + 1;
    let long = [[far, 0, 0], [far, 9, 0], [0, 0, 9]];
    for k in 0..3 {
        let [u, v, w] = long.map(|p| [p[k], p[(k + 1) % 3], p[(k + 2) % 3]]);
        assert_eq!(e(Body::brick(0, [0; 3], u, v, w)), Error::TooLarge);
    }
    // 端の面が、途中で入れ替わる
    let ring = vec![vec![[0, 0], [100, 0], [100, 100], [0, 100]]];
    assert_eq!(e(Body::prism(0, 2, &ring, Cap::At(50), Cap::Through([[0, 0, 0], [100, 0, 100], [0, 100, 0]]))), Error::Flat);
    // 穴が外周に触れる
    let holed = vec![ring[0].clone(), vec![[0, 20], [50, 20], [50, 50]]];
    assert_eq!(e(Body::prism(0, 2, &holed, Cap::At(0), Cap::At(10))), Error::Crossing);
    let l = up(&[[0, 0], [30, 0], [30, 10], [10, 10], [10, 30], [0, 30]]).unwrap();
    assert!(!l.is_convex());
    assert_eq!(e(wall().subtract(&[l])), Error::NotConvex);
}

// ---- 無作為な立体 ----

/// 直方体だけなら、ます目を数えて体積の正解が分かる
#[test]
fn random_boxes_match_cell_count() {
    for seed in 0..600 {
        let mut d = Dice::new(seed + 1);
        let n = 5;
        let boxed = |d: &mut Dice| -> (Point, Point) {
            let (a, b) = (d.point(n - 1), d.point(n - 1));
            let lo = std::array::from_fn(|k| a[k].min(b[k]));
            (lo, std::array::from_fn(|k| a[k].max(b[k]) + 1))
        };
        let make = |part, b: (Point, Point)| Body::cuboid(part, b.0.map(|v| v * 997), b.1.map(|v| v * 997)).unwrap();
        let cells: Vec<Point> = (0..n * n * n).map(|i| [i / n / n, i / n % n, i % n]).collect();
        let first = boxed(&mut d);
        let mut body = make(0, first);
        let inside = |b: (Point, Point), c: &Point| (0..3).all(|k| b.0[k] <= c[k] && c[k] < b.1[k]);
        let mut full: HashSet<Point> = cells.iter().filter(|c| inside(first, c)).copied().collect();
        for part in 1..6 {
            let t = boxed(&mut d);
            let op = [Op::Subtract, Op::Subtract, Op::Union, Op::Union, Op::Intersect][d.roll(5) as usize];
            let tool: HashSet<Point> = cells.iter().filter(|c| inside(t, c)).copied().collect();
            full = match op {
                Op::Subtract => &full - &tool,
                Op::Union => &full | &tool,
                Op::Intersect => &full & &tool,
            };
            body = body.combine(&make(part, t), op).unwrap();
            let want = full.len() as f64 * (997.0 * UNIT).powi(3);
            assert!((sound(&body) - want).abs() < 1e-13, "種 {seed} の {part} 回目 {op:?}: {} {want}", body.volume());
        }
    }
}

#[derive(Clone, Debug)]
enum Spec {
    Prism { axis: usize, rings: Vec<Vec<[i64; 2]>>, from: i64, to: [Point; 3] },
    Tetra([Point; 4]),
    Brick([Point; 4]),
}

const STEP: i64 = 997;

impl Spec {
    fn tool(d: &mut Dice, n: i64) -> Spec {
        match d.roll(4) {
            0 => Spec::Tetra(std::array::from_fn(|_| d.point(n))),
            1 => Spec::Brick([d.point(n), d.point(n), d.point(n), d.point(n)]),
            2 => {
                let (a, b) = (d.point(n), d.point(n));
                let e = |k: usize| std::array::from_fn(|i| if i == k { b[k] - a[k] } else { 0 });
                Spec::Brick([a, e(0), e(1), e(2)])
            }
            _ => {
                let (x, y) = (d.roll(n), d.roll(n));
                let ring = vec![[x + 1, y], [x + 2, y], [x + 3, y + 1], [x + 3, y + 2], [x + 2, y + 3], [x + 1, y + 3], [x, y + 2], [x, y + 1]];
                let (a, b) = (d.roll(n), d.roll(n) + 1);
                let axis = d.roll(3) as usize;
                Spec::Prism { axis, rings: vec![ring], from: a, to: Spec::level(axis, a + b) }
            }
        }
    }
    fn level(axis: usize, v: i64) -> [Point; 3] {
        [[0, 0], [1, 0], [0, 1]].map(|p| Spec::lift(axis, p, v))
    }
    fn lift(axis: usize, p: [i64; 2], w: i64) -> Point {
        let mut q = [0; 3];
        (q[axis], q[(axis + 1) % 3], q[(axis + 2) % 3]) = (w, p[0], p[1]);
        q
    }
    /// 元の立体。へこみ、穴、斜めの上端のあるもの。
    fn base(d: &mut Dice, n: i64) -> Spec {
        let axis = d.roll(3) as usize;
        let ring = match d.roll(3) {
            0 => vec![vec![[0, 0], [n, 0], [n, n], [0, n]]],
            1 => vec![vec![[0, 0], [n, 0], [n, 2], [2, 2], [2, n], [0, n]]],
            _ => vec![vec![[0, 0], [n, 0], [n, n], [0, n]], vec![[1, 1], [1, 3], [3, 3], [3, 1]]],
        };
        let to = [[0, 0], [n, 0], [0, n]].map(|p| Spec::lift(axis, p, 2 + d.roll(n - 1)));
        Spec::Prism { axis, rings: ring, from: 0, to }
    }
    fn build(&self, part: u32) -> crate::Result<Body> {
        let s = |p: &Point| p.map(|v| v * STEP);
        match self {
            Spec::Prism { axis, rings, from, to } => {
                let rings: Vec<Vec<[i64; 2]>> = rings.iter().map(|r| r.iter().map(|p| p.map(|v| v * STEP)).collect()).collect();
                Body::prism(part, *axis, &rings, Cap::At(from * STEP), Cap::Through([s(&to[0]), s(&to[1]), s(&to[2])]))
            }
            Spec::Tetra(p) => {
                let p = [s(&p[0]), s(&p[1]), s(&p[2]), s(&p[3])];
                let f = if det(&p) > 0.0 { p } else { [p[1], p[0], p[2], p[3]] };
                Body::convex(part, &[[f[0], f[2], f[1]], [f[0], f[1], f[3]], [f[1], f[2], f[3]], [f[2], f[0], f[3]]])
            }
            Spec::Brick(p) => Body::brick(part, s(&p[0]), s(&p[1]), s(&p[2]), s(&p[3])),
        }
    }
    /// 座標軸を x→y→z→x と回す
    fn turned(&self) -> Spec {
        let t = |p: &Point| [p[2], p[0], p[1]];
        match self {
            Spec::Prism { axis, rings, from, to } => Spec::Prism { axis: (axis + 1) % 3, rings: rings.clone(), from: *from, to: [t(&to[0]), t(&to[1]), t(&to[2])] },
            Spec::Tetra(p) => Spec::Tetra([t(&p[0]), t(&p[1]), t(&p[2]), t(&p[3])]),
            Spec::Brick(p) => Spec::Brick([t(&p[0]), t(&p[1]), t(&p[2]), t(&p[3])]),
        }
    }
    /// 点（格子の単位）が内側にあるか。カーネルを使わず、f64 で直接求める。
    fn contains(&self, q: [f64; 3]) -> bool {
        let f = |p: &Point| p.map(|v| v as f64);
        let solve = |o: Point, e: [Point; 3]| -> [f64; 3] {
            let (o, e) = (f(&o), [f(&e[0]), f(&e[1]), f(&e[2])]);
            let r: [f64; 3] = std::array::from_fn(|k| q[k] - o[k]);
            let m = |a: [f64; 3], b: [f64; 3], c: [f64; 3]| a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0]) + a[2] * (b[0] * c[1] - b[1] * c[0]);
            let w = m(e[0], e[1], e[2]);
            [m(r, e[1], e[2]) / w, m(e[0], r, e[2]) / w, m(e[0], e[1], r) / w]
        };
        match self {
            Spec::Tetra(p) => {
                let e = [1, 2, 3].map(|i| std::array::from_fn(|k| p[i][k] - p[0][k]));
                let s = solve(p[0], e);
                s.iter().all(|v| *v > 0.0) && s.iter().sum::<f64>() < 1.0
            }
            Spec::Brick(p) => solve(p[0], [p[1], p[2], p[3]]).iter().all(|v| *v > 0.0 && *v < 1.0),
            Spec::Prism { axis, rings, from, to } => {
                let (w, u, v) = (q[*axis], q[(axis + 1) % 3], q[(axis + 2) % 3]);
                // 上端の平面の高さ
                let t: Vec<[f64; 3]> = to.iter().map(|p| [p[(axis + 1) % 3] as f64, p[(axis + 2) % 3] as f64, p[*axis] as f64]).collect();
                let (a, b) = ([t[1][0] - t[0][0], t[1][1] - t[0][1], t[1][2] - t[0][2]], [t[2][0] - t[0][0], t[2][1] - t[0][1], t[2][2] - t[0][2]]);
                let k = a[0] * b[1] - a[1] * b[0];
                let (x, y) = (u - t[0][0], v - t[0][1]);
                let top = t[0][2] + (x * b[1] - y * b[0]) / k * a[2] + (y * a[0] - x * a[1]) / k * b[2];
                let odd = rings.iter().flat_map(|r| (0..r.len()).map(move |i| (r[i], r[(i + 1) % r.len()]))).filter(|(a, b)| {
                    let (a, b) = (a.map(|v| v as f64), b.map(|v| v as f64));
                    (a[1] > v) != (b[1] > v) && u < (b[0] - a[0]) * (v - a[1]) / (b[1] - a[1]) + a[0]
                }).count() % 2 == 1;
                odd && w > *from as f64 && w < top
            }
        }
    }
}

fn det(p: &[Point; 4]) -> f64 {
    let e: Vec<[f64; 3]> = (1..4).map(|i| std::array::from_fn(|k| (p[i][k] - p[0][k]) as f64)).collect();
    e[0][0] * (e[1][1] * e[2][2] - e[1][2] * e[2][1]) - e[0][1] * (e[1][0] * e[2][2] - e[1][2] * e[2][0]) + e[0][2] * (e[1][0] * e[2][1] - e[1][1] * e[2][0])
}

/// 調べた組の数、うち相手が元の立体に掛かった数
fn random_solids(seeds: std::ops::Range<u64>) -> (usize, usize) {
    let (mut done, mut hit) = (0, 0);
    for seed in seeds {
        let mut d = Dice::new(seed + 1);
        let n = 4;
        let base = std::iter::repeat_with(|| Spec::base(&mut d, n)).find(|s| s.build(0).is_ok()).unwrap();
        let tools: Vec<Spec> = std::iter::repeat_with(|| Spec::tool(&mut d, n)).filter(|t| t.build(0).is_ok()).take(3).collect();
        let build = |f: &dyn Fn(&Spec) -> Spec| -> (Body, Vec<Body>) {
            (f(&base).build(0).unwrap(), tools.iter().zip(1..).map(|(t, i)| f(t).build(i).unwrap()).collect())
        };
        let (a, t) = build(&|s| s.clone());
        let mut now = a.clone();
        for (i, t) in t.iter().enumerate() {
            // 体積の等式
            let [cut, both, sum] = [Op::Subtract, Op::Intersect, Op::Union].map(|op| now.combine(t, op).unwrap_or_else(|e| panic!("種 {seed} の {i} 回目 {op:?}: {e}")));
            let [v, vc, vb, vs, vt] = [&now, &cut, &both, &sum, t].map(sound);
            assert!((vc + vb - v).abs() < 1e-13, "種 {seed} の {i} 回目: 差 {vc} ＋ 積 {vb} ≠ {v}");
            assert!((vs + vb - v - vt).abs() < 1e-13, "種 {seed} の {i} 回目: 和 {vs} ＋ 積 {vb} ≠ {v} ＋ {vt}");
            hit += (vb > 0.0) as usize;
            done += 1;
            now = cut;
        }
        // 引く順序を入れ替えても、まったく同じ立体になる
        let other = a.subtract(&[t[2].clone(), t[0].clone(), t[1].clone()]).unwrap();
        assert_eq!(signature(&now), signature(&other), "種 {seed}: 引く順序で結果が違う");
        // 全体を回しても、体積と面の数が変わらない
        let (a, t) = build(&Spec::turned);
        let turned = a.subtract(&t).unwrap();
        assert!((turned.volume() - now.volume()).abs() < 1e-13, "種 {seed}: 回すと体積が違う");
        assert_eq!(turned.shell().unwrap().faces.len(), now.shell().unwrap().faces.len(), "種 {seed}: 回すと面の数が違う");
        // 無作為な点の内外が、定義から直接求めた答えと合う
        let m = now.shell().unwrap().mesh().unwrap();
        for _ in 0..40 {
            let p: [f64; 3] = std::array::from_fn(|_| d.roll(1 << 40) as f64 / (1u64 << 40) as f64 * (n as f64 + 1.0) - 0.5);
            let want = base.contains(p) && !tools.iter().any(|t| t.contains(p));
            let w = winding(&m, p.map(|v| v * STEP as f64 * UNIT));
            assert!((w - want as i32 as f64).abs() < 1e-6, "種 {seed}: 点 {p:?} の内外が違う（{w}）");
        }
    }
    (done, hit)
}

#[test]
fn random_solids_keep_identities() {
    let (done, hit) = random_solids(0..400);
    assert!(hit * 2 > done, "相手が掛からない組が多すぎる: {hit}/{done}");
}

/// 多くの組で試す。SEED から始めて COUNT 組。
/// SEED=0 COUNT=5000 cargo test --release -- --ignored many
#[test]
#[ignore]
fn many_random_solids() {
    let get = |k: &str, d: u64| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
    let start = get("SEED", 0);
    let (done, hit) = random_solids(start..start + get("COUNT", 1000));
    println!("{done}回の演算、うち重なりあり{hit}回");
}
