//! 足し引きの確認。正解は、カーネルを使わない方法（ます目の数え上げ、点の内外判定）で求める。

use crate::body::Origin;
use crate::{Body, Cap, Error, Mesh, Op, Point, UNIT, mm};
use std::collections::{HashMap, HashSet};

// ---- 共通の関数 ----

/// 乱数（xorshift）。種が同じなら同じ並びになるので、失敗した例を再現できる。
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
    let crate::shell::Gathered { shell: s, source, .. } = b.gather(|_| Origin { part: 0, face: 0 }).unwrap();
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
        let bad = s.faces.iter().filter(|f| crate::Shell { faces: vec![(*f).clone()], ..s.clone() }.mesh().is_err());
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
    // 渡した点は範囲内でも、残りの角が範囲を出る。どの向きでもエラーになる。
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

/// 試す立体の作り方。カーネルの立体と、正解を求めるための内外判定の両方を、ここから作る。
#[derive(Clone, Debug)]
enum Spec {
    Prism { axis: usize, rings: Vec<Vec<[i64; 2]>>, from: i64, to: [Point; 3] },
    Tetra([Point; 4]),
    Brick([Point; 4]),
}

/// 格子の間隔。素数にして、割り切れる場合だけがたまたま正しくなるのを避ける。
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
    /// へこみや穴のある立体を、ずらして置いたもの
    fn rough(d: &mut Dice, n: i64) -> Spec {
        let by = d.point(n);
        let Spec::Prism { axis, rings, from, to } = Spec::base(d, n) else { unreachable!() };
        let (u, v) = (by[(axis + 1) % 3], by[(axis + 2) % 3]);
        let rings = rings.into_iter().map(|r| r.into_iter().map(|p| [p[0] + u, p[1] + v]).collect()).collect();
        Spec::Prism { axis, rings, from: from + by[axis], to: to.map(|p| std::array::from_fn(|k| p[k] + by[k])) }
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

/// 2つの立体の足し引きについて、体積の等式と、別の求め方との一致を確かめる。差・積・和を返す。
fn pair(name: &str, a: &Body, b: &Body) -> [Body; 3] {
    let run = |x: &Body, y: &Body, op| x.combine(y, op).unwrap_or_else(|e| panic!("{name} {op:?}: {e}"));
    let r = [Op::Subtract, Op::Intersect, Op::Union].map(|op| run(a, b, op));
    let [cut, both, sum] = &r;
    let [va, vb, vc, vi, vs] = [a, b, cut, both, sum].map(sound);
    let slack = 1e-13 + (va + vb) * 1e-12;
    assert!((vc + vi - va).abs() <= slack, "{name}: 差 {vc} ＋ 積 {vi} ≠ {va}");
    assert!((vs + vi - va - vb).abs() <= slack, "{name}: 和 {vs} ＋ 積 {vi} ≠ {va} ＋ {vb}");
    // 積と和は、どちらを先にしても同じ。差と積を合わせると、元に戻る。
    assert_eq!(signature(both), signature(&run(b, a, Op::Intersect)), "{name}: 積の順序");
    assert_eq!(signature(sum), signature(&run(b, a, Op::Union)), "{name}: 和の順序");
    assert_eq!(signature(&run(cut, both, Op::Union)), signature(a), "{name}: 差と積の和");
    // A−B を和から引くと B になる
    assert_eq!(signature(&run(sum, cut, Op::Subtract)), signature(b), "{name}: 和から差を引く");
    r
}

/// へこみや穴のある立体どうし、足し引きした結果どうしの演算。調べた組の数と、重なりのあった数を返す。
fn random_rough(seeds: std::ops::Range<u64>) -> (usize, usize) {
    let (mut done, mut hit) = (0, 0);
    for seed in seeds {
        let mut d = Dice::new(seed + 1);
        let n = 4;
        let any = |d: &mut Dice, part| std::iter::repeat_with(|| if d.roll(3) == 0 { Spec::tool(d, n) } else { Spec::rough(d, n) }).find_map(|s| s.build(part).ok().map(|b| (s, b))).unwrap();
        let s: Vec<(Spec, Body)> = (0..4).map(|i| any(&mut d, i)).collect();
        let [a, b, c, e] = [0, 1, 2, 3].map(|i| &s[i].1);
        // 凸の相手には、面で順に切る方法と、木で調べる方法が使える。同じ結果になるか。
        for (_, t) in s[1..].iter().filter(|t| t.1.is_convex()) {
            for op in [Op::Subtract, Op::Intersect, Op::Union] {
                let [x, y] = [true, false].map(|clip| a.combine_by(t, op, clip).unwrap_or_else(|e| panic!("種 {seed}: {e}")));
                assert_eq!(signature(&x), signature(&y), "種 {seed} {op:?}: 2つの方法で結果が違う");
            }
        }
        let ab = pair(&format!("種 {seed} A,B"), a, b);
        let ce = pair(&format!("種 {seed} C,D"), c, e);
        // 足し引きした結果どうし
        let (i, j) = (d.roll(3) as usize, d.roll(3) as usize);
        let both = pair(&format!("種 {seed} 結果{i},{j}"), &ab[i], &ce[j]);
        // A−(B∪C) ＝ (A−B)−C
        let sum = b.combine(c, Op::Union).unwrap();
        let one = a.combine(&sum, Op::Subtract).unwrap();
        assert_eq!(signature(&one), signature(&ab[0].combine(c, Op::Subtract).unwrap()), "種 {seed}: まとめて引く");
        assert_eq!(signature(&one), signature(&a.subtract(&[c.clone(), b.clone()]).unwrap()), "種 {seed}: 引く順序");
        hit += [&ab[1], &ce[1], &both[1]].iter().filter(|b| !b.is_empty()).count();
        done += 3;
        // 無作為な点の内外
        let m = both.map(|b| b.shell().unwrap().mesh().unwrap());
        for _ in 0..25 {
            let p: [f64; 3] = std::array::from_fn(|_| d.roll(1 << 40) as f64 / (1u64 << 40) as f64 * (2.0 * n as f64 + 1.0) - 0.5);
            let h = [0, 1, 2, 3].map(|i| s[i].0.contains(p));
            let op = |k: usize, a: bool, b: bool| [a && !b, a && b, a || b][k];
            let (x, y) = (op(i, h[0], h[1]), op(j, h[2], h[3]));
            for (k, m) in m.iter().enumerate() {
                let w = winding(m, p.map(|v| v * STEP as f64 * UNIT));
                assert!((w - op(k, x, y) as i32 as f64).abs() < 1e-6, "種 {seed}: 点 {p:?} の内外が違う（{w}）");
            }
        }
    }
    (done, hit)
}

#[test]
fn rough_solids_keep_identities() {
    let (done, hit) = random_rough(0..150);
    assert!(hit * 2 > done, "重ならない組が多すぎる: {hit}/{done}");
}

#[test]
#[ignore]
fn many_rough_solids() {
    let get = |k: &str, d: u64| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
    let start = get("SEED", 0);
    let (done, hit) = random_rough(start..start + get("COUNT", 1000));
    println!("{done}組、うち重なりあり{hit}組");
}

#[test]
fn random_solids_keep_identities() {
    let (done, hit) = random_solids(0..400);
    assert!(hit * 2 > done, "相手が掛からない組が多すぎる: {hit}/{done}");
}

// ---- 三角形の取り込みと、面をそろえる処理 ----

/// 三角形にした立体。頂点が整数の座標に載っていること。
fn triangles(b: &Body) -> (Vec<Point>, Vec<[u32; 3]>) {
    let m = b.shell().unwrap().mesh().unwrap();
    (m.pos.iter().map(|p| p.map(|v| (v / UNIT).round() as i64)).collect(), m.tris)
}

#[test]
fn meshes_come_back() {
    let mut n = 0;
    for seed in 0..400 {
        let mut d = Dice::new(seed + 1);
        let s = if d.roll(2) == 0 { Spec::rough(&mut d, 4) } else { Spec::tool(&mut d, 4) };
        let Ok(b) = s.build(0) else { continue };
        let whole = |b: &Body| b.verts.iter().all(|v| v.pos.iter().all(|v| (v - v.round()).abs() < 1e-6));
        if !whole(&b) {
            continue;
        }
        let (p, mut t) = triangles(&b);
        // 裏表が逆でも、正しい向きに直る
        if d.roll(2) == 0 {
            t.iter_mut().for_each(|t| t.swap(0, 1));
        }
        let m = Body::mesh(3, &p, &t).unwrap();
        assert_eq!(signature(&m), signature(&b), "種 {seed}");
        assert_eq!(m.is_convex(), b.is_convex(), "種 {seed}");
        let f = m.flatten().unwrap();
        assert_eq!(signature(&f.body), signature(&b), "種 {seed}");
        assert_eq!(f.body.shell().unwrap().faces.len(), signature(&b).len(), "種 {seed}");
        assert!(f.left.is_empty());
        n += 1;
    }
    assert!(n > 100, "{n}");
}

#[test]
fn bad_meshes_are_refused() {
    let e = |p: &[Point], t: &[[u32; 3]]| Body::mesh(0, p, t).map(|_| ()).unwrap_err();
    let cube = |at: Point, size: i64| triangles(&Body::cuboid(0, at, at.map(|v| v + size)).unwrap());
    let both = |a: (Vec<Point>, Vec<[u32; 3]>), b: (Vec<Point>, Vec<[u32; 3]>)| {
        let n = a.0.len() as u32;
        ([a.0, b.0].concat(), a.1.into_iter().chain(b.1.into_iter().map(|t| t.map(|i| i + n))).collect::<Vec<_>>())
    };
    let (p, t) = cube([0; 3], 100);
    assert_eq!(e(&p, &t[1..]), Error::Open);
    // 1枚だけ裏返っている
    let mut one = t.clone();
    one[0].swap(0, 1);
    assert_eq!(e(&p, &one), Error::Open);
    // 交わる、面で接する、辺で接する、1点が面に触れる
    for (at, size) in [([50, 50, 50], 100), ([50, 50, 50], 10_000), ([100, 0, 0], 100), ([100, 20, 20], 50), ([100, 100, 0], 100), ([-10, 40, 40], 120)] {
        let (p, t) = both(cube([0; 3], 100), cube(at, size));
        assert_eq!(e(&p, &t), Error::Tangled, "{at:?} {size}");
    }
    // 空洞と、その中の島。向きはそろえ直される。
    let (p, t) = both(both(cube([0; 3], 100), cube([10; 3], 50)), cube([20; 3], 10));
    let b = Body::mesh(0, &p, &t).unwrap();
    assert!((sound(&b) / UNIT.powi(3) - (1e6 - 125e3 + 1e3)).abs() < 1e-3);
    // 離れた2つの部分
    let (p, t) = both(cube([0; 3], 100), cube([200, 0, 0], 100));
    assert!((sound(&Body::mesh(0, &p, &t).unwrap()) / UNIT.powi(3) - 2e6).abs() < 1e-3);
}

/// 原点 o に置き、水平に a、さらに傾けて b だけ回した点。0.01mm に丸める。
fn turned(p: [f64; 3], o: [f64; 3], a: f64, b: f64) -> Point {
    let q = [p[0], p[1] * b.cos() - p[2] * b.sin(), p[1] * b.sin() + p[2] * b.cos()];
    [q[0] * a.cos() - q[1] * a.sin() + o[0], q[0] * a.sin() + q[1] * a.cos() + o[1], q[2] + o[2]].map(mm)
}

/// 立体の頂点を回して丸め、三角形として取り込む
fn placed(part: u32, b: &Body, o: [f64; 3], a: f64, c: f64) -> Body {
    let (p, t) = triangles(b);
    let p: Vec<Point> = p.iter().map(|p| turned(p.map(|v| v as f64 / 100.0), o, a, c)).collect();
    Body::mesh(part, &p, &t).unwrap()
}

#[test]
fn rounded_faces_become_flat() {
    let l = Body::prism(0, 2, &[[[0, 0], [mm(3000.0), 0], [mm(3000.0), mm(200.0)], [mm(200.0), mm(200.0)], [mm(200.0), mm(2000.0)], [0, mm(2000.0)]].to_vec()], Cap::At(0), Cap::At(mm(2700.0))).unwrap();
    for i in 0..300 {
        let mut d = Dice::new(i + 1);
        let mut r = |n: f64| d.roll(1 << 30) as f64 / (1u64 << 30) as f64 * n;
        let (o, a, c) = ([r(9000.0), r(9000.0), r(9000.0)], r(6.0), r(1.0));
        let raw = placed(0, &l, o, a, c);
        let f = raw.flatten().unwrap();
        assert_eq!((f.body.shell().unwrap().faces.len(), f.left.len()), (8, 0), "{i}");
        // 動いた量は、表面積 × 0.05mm より小さい
        let v = sound(&f.body);
        assert!((v - l.volume()).abs() < l.area(|_| true) * 5e-5, "{i}: {v} {}", l.volume());
    }
}

/// 斜めの壁の両面にそろえたはずの窓が、丸めでずれても、薄い膜が残らない
#[test]
fn openings_align_with_a_turned_wall() {
    let (w, h) = (cuboid(0, [0.0; 3], [4000.0, 200.0, 3000.0]), cuboid(1, [1000.0, 0.0, 900.0], [2600.0, 200.0, 2000.0]));
    let mut films = 0;
    for i in 0..300 {
        let mut d = Dice::new(i + 1);
        let mut r = |n: f64| d.roll(1 << 30) as f64 / (1u64 << 30) as f64 * n;
        let (o, a, c) = ([r(9000.0), r(9000.0), r(9000.0)], r(6.0), r(1.0));
        let [w, h] = [&w, &h].map(|b| placed(b.polys[0].origin.part, b, o, a, c).flatten().unwrap().body);
        assert!(w.is_convex() && h.is_convex());
        films += (w.subtract(std::slice::from_ref(&h)).unwrap().shell().unwrap().faces.len() != 10) as usize;
        let t = h.align(&w).unwrap();
        assert!(t.left.is_empty());
        let cut = w.subtract(&[t.body]).unwrap();
        assert_eq!(cut.shell().unwrap().faces.len(), 10, "{i}");
        assert!((sound(&cut) - (2.4 - 1.6 * 1.1 * 0.2)).abs() < 2e-3, "{i}");
    }
    assert!(films > 200, "そろえなくても膜が残らない組が多く、試験にならない: {films}");
}

/// 無作為な2つの立体を同じだけ回して丸め、面をそろえてから引く。
/// 組の数、エラーになった数、残した面のある数、丸めないときと面の数が同じになった数を返す。
fn random_placed(seeds: std::ops::Range<u64>) -> [usize; 4] {
    let mut n = [0; 4];
    for seed in seeds {
        let mut d = Dice::new(seed + 1);
        let mut any = |part| loop {
            let s = if d.roll(2) == 0 { Spec::tool(&mut d, 4) } else { Spec::rough(&mut d, 4) };
            if let Ok(b) = s.build(part)
                && b.verts.iter().all(|v| v.pos.iter().all(|v| (v - v.round()).abs() < 1e-6))
            {
                break b;
            }
        };
        let [a, b] = [any(0), any(1)];
        let mut r = |n: f64| d.roll(1 << 30) as f64 / (1u64 << 30) as f64 * n;
        let (o, t, c) = ([r(9000.0), r(9000.0), r(9000.0)], r(6.0), r(1.0));
        // 1目盛を約0.5mにする
        let put = |part, b: &Body| {
            let (p, t2) = triangles(b);
            let p: Vec<Point> = p.iter().map(|p| turned(p.map(|v| v as f64 / 100.0 * 50.0), o, t, c)).collect();
            Body::mesh(part, &p, &t2).unwrap().flatten()
        };
        n[0] += 1;
        let done = put(0, &a).and_then(|x| Ok((put(1, &b)?.body.align(&x.body)?, x)));
        let Ok((y, x)) = done else {
            n[1] += 1;
            continue;
        };
        n[2] += (!y.left.is_empty() || !x.left.is_empty()) as usize;
        let [cut, both, sum] = [Op::Subtract, Op::Intersect, Op::Union].map(|op| x.body.combine(&y.body, op).unwrap());
        let [va, vb, vc, vi, vs] = [&x.body, &y.body, &cut, &both, &sum].map(sound);
        assert!((vc + vi - va).abs() < 1e-9 && (vs + vi - va - vb).abs() < 1e-9, "種 {seed}: {va} {vb} {vc} {vi} {vs}");
        let exact = a.combine(&b, Op::Subtract).unwrap();
        // 面が動いた分（表面積 × 0.1mm）より大きくは違わない
        let slack = (a.area(|_| true) + b.area(|_| true)) * 2500.0 * 1e-4;
        assert!((vc - sound(&exact) * 125e3).abs() < slack, "種 {seed}: {vc} {}", exact.volume() * 125e3);
        let faces = |b: &Body| b.gather(|_| Origin { part: 0, face: 0 }).unwrap().shell.faces.len();
        n[3] += (faces(&cut) == faces(&exact)) as usize;
    }
    n
}

/// 面を突き抜ける針の先が、一辺 10⁻⁶目盛（10⁻¹¹m）の穴をあける。f64 では頂点を区別できない大きさ。
#[test]
fn needle_hole() {
    let m = 1_000_000;
    let base = Body::cuboid(0, [-m; 3], [m, m, 0]).unwrap();
    for (x, y) in [(0, 0), (314_159, -271_828)] {
        let p = [[x, y, 1], [x, y, 1 - m], [x + 1, y, 1 - m], [x, y + 1, 1 - m]];
        let needle = Body::convex(1, &[[p[1], p[3], p[2]], [p[0], p[1], p[2]], [p[0], p[2], p[3]], [p[0], p[3], p[1]]]).unwrap();
        let [cut, _, _] = pair("針", &base, &needle);
        let s = cut.shell().unwrap();
        assert_eq!((s.faces.len(), s.faces.iter().filter(|f| f.loops.len() == 2).count()), (10, 1));
    }
}

#[test]
fn placed_solids_align() {
    let [all, refused, _, same] = random_placed(0..300);
    assert!(refused * 50 < all && same * 10 > all * 7, "{all}組のうち、断った数 {refused}、面の数が同じ {same}");
}

#[test]
#[ignore]
fn many_placed_solids() {
    let get = |k: &str, d: u64| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
    let start = get("SEED", 0);
    println!("[組、断った数、残した面あり、面の数が同じ] ＝ {:?}", random_placed(start..start + get("COUNT", 1000)));
}

/// 波打った輪どうし。面の数が多く、空間を分ける処理が何度も使われる。
#[test]
fn curved_meshes_keep_identities() {
    let ring = |part, x: f64, z: f64, (n, m): (usize, usize)| {
        let turn = |i: usize, n: usize| i as f64 / n as f64 * std::f64::consts::TAU;
        let p: Vec<Point> = (0..n * m).map(|k| {
            let (a, b) = (turn(k / m, n), turn(k % m, m));
            let r = 600.0 + 60.0 * (7.0 * a).sin() * (3.0 * b).cos();
            let d = 1500.0 + r * b.cos();
            [x + d * a.cos(), d * a.sin(), z + r * b.sin()].map(mm)
        }).collect();
        let at = |i: usize, j: usize| ((i % n) * m + j % m) as u32;
        let t: Vec<[u32; 3]> = (0..n * m).map(|k| (k / m, k % m)).flat_map(|(i, j)| [[at(i, j), at(i + 1, j), at(i + 1, j + 1)], [at(i, j), at(i + 1, j + 1), at(i, j + 1)]]).collect();
        Body::mesh(part, &p, &t).unwrap()
    };
    let a = ring(0, 0.0, 0.0, (40, 20));
    let b = ring(1, 1234.0, 321.0, (36, 18));
    let r = pair("輪どうし", &a, &b);
    pair("輪と箱", &r[0], &cuboid(2, [500.0, -700.0, -900.0], [2500.0, 800.0, 100.0]));
    // 同じ立体どうし。すべての面が重なる。
    let [cut, both, sum] = pair("同じ輪", &a, &a);
    assert!(cut.is_empty() && signature(&both) == signature(&a) && signature(&sum) == signature(&a));
    let f = a.flatten().unwrap();
    assert!((sound(&f.body) - a.volume()).abs() < a.area(|_| true) * 1e-4);
}

#[test]
fn aligning_keeps_or_refuses() {
    let w = wall();
    // 0.05mm までのずれはそろい、それより離れていれば変わらない
    let hole = |y: f64| cuboid(1, [1000.0, y, 900.0], [2600.0, 200.0 - y, 2000.0]);
    let faces = |t: &Body| w.subtract(&[t.align(&w).unwrap().body]).unwrap().shell().unwrap().faces.len();
    assert_eq!([0.0, 0.03, 0.05, -0.05].map(|y| faces(&hole(y))), [10; 4]);
    assert_eq!(faces(&hole(0.06)), 12);
    // 0.04mm の板は、両面が同じ平面に載って厚さがなくなる
    let thin = cuboid(1, [1000.0, 199.98, 900.0], [2600.0, 200.02, 2000.0]);
    assert_eq!(thin.align(&w).map(|_| ()).unwrap_err(), Error::Flat);
    // 四角錐の頂点には面が4枚集まる。側面の1枚だけを動かすと頂点が決まらないので、その面は残す。
    let (p, t) = (vec![[0, 0, 0], [1000, 0, 0], [1000, 1000, 0], [0, 1000, 0], [0, 0, 1000]], vec![[0, 2, 1], [0, 3, 2], [0, 1, 4], [1, 2, 4], [2, 3, 4], [3, 0, 4]]);
    let cone = Body::mesh(1, &p, &t).unwrap().flatten().unwrap().body;
    assert_eq!(cone.shell().unwrap().faces.len(), 5);
    let side = Body::cuboid(0, [-5000, -5000, -5000], [3, 5000, 5000]).unwrap();
    let r = cone.align(&side).unwrap();
    assert_eq!((r.left.len(), signature(&r.body) == signature(&cone)), (1, true));
}

// ---- 不完全なメッシュ ----

/// 点と三角形
type Raw = (Vec<Point>, Vec<[u32; 3]>);

fn both(a: &Raw, b: &Raw) -> Raw {
    let n = a.0.len() as u32;
    ([&a.0[..], &b.0[..]].concat(), a.1.iter().copied().chain(b.1.iter().map(|t| t.map(|i| i + n))).collect())
}

/// 頂点を共有しない形に直し、1つずつ別の点にする
fn loose(a: &Raw) -> Raw {
    (a.1.iter().flatten().map(|i| a.0[*i as usize]).collect(), (0..a.1.len() as u32).map(|i| [i * 3, i * 3 + 1, i * 3 + 2]).collect())
}

/// 頂点が整数の座標に載る、無作為な立体
fn whole_solid(d: &mut Dice, part: u32) -> Body {
    loop {
        let s = if d.roll(2) == 0 { Spec::tool(d, 4) } else { Spec::rough(d, 4) };
        if let Ok(b) = s.build(part)
            && b.verts.iter().all(|v| v.pos.iter().all(|v| (v - v.round()).abs() < 1e-6))
        {
            return b;
        }
    }
}

/// b が a に完全に含まれるか
fn covered(a: &Body, b: &Body) -> bool {
    b.combine(a, Op::Subtract).unwrap().is_empty()
}

/// 面で接することなく完全に含まれる部分は、空洞とみなされる
fn nested(a: &Body, b: &Body) -> bool {
    let sum = |x: &Body| x.area(|_| true);
    covered(a, b) && (sum(&a.combine(b, Op::Subtract).unwrap()) - sum(a) - sum(b)).abs() < 1e-12
}

/// 壊し方ごとに試した数と、直せた数
fn random_broken(seeds: std::ops::Range<u64>) -> Vec<(&'static str, usize, usize)> {
    let mut n = vec![("重ねる", 0, 0), ("裏返す", 0, 0), ("二重にする", 0, 0), ("面を欠く", 0, 0), ("ずらす", 0, 0), ("全部", 0, 0)];
    for seed in seeds {
        let mut d = Dice::new(seed + 1);
        let (a, b) = (whole_solid(&mut d, 0), whole_solid(&mut d, 0));
        let (ra, rb) = (triangles(&a), triangles(&b));

        // 2つの立体をそのまま重ねると、和になる
        n[0].1 += 1;
        let h = Body::heal(0, &both(&ra, &rb).0, &both(&ra, &rb).1).unwrap_or_else(|e| panic!("種 {seed}: 重ねる {e}"));
        let want = match (nested(&a, &b), nested(&b, &a)) {
            (true, _) => a.combine(&b, Op::Subtract).unwrap(),
            (_, true) => b.combine(&a, Op::Subtract).unwrap(),
            _ => a.combine(&b, Op::Union).unwrap(),
        };
        sound(&h.body);
        assert_eq!(signature(&h.body), signature(&want), "種 {seed}: 重ねる {:?}", h.fixes);
        n[0].2 += 1;

        // 一部の三角形が裏返っている（半分より少なく）
        let flip = |d: &mut Dice, r: &Raw| -> Raw {
            let mut r = r.clone();
            for _ in 0..1 + d.roll((r.1.len() as i64 / 3).max(1)) {
                let k = d.roll(r.1.len() as i64) as usize;
                r.1[k].swap(0, 1);
            }
            r
        };
        let r = flip(&mut d, &ra);
        n[1].1 += 1;
        if let Ok(h) = Body::heal(0, &r.0, &r.1) {
            assert_eq!(signature(&h.body), signature(&a), "種 {seed}: 裏返す {:?}", h.fixes);
            n[1].2 += 1;
        }

        // 同じ三角形が2枚ある
        let mut r = ra.clone();
        for _ in 0..1 + d.roll(5) {
            let mut t = r.1[d.roll(ra.1.len() as i64) as usize];
            t.rotate_left(d.roll(3) as usize);
            r.1.push(t);
        }
        n[2].1 += 1;
        let h = Body::heal(0, &r.0, &r.1).unwrap_or_else(|e| panic!("種 {seed}: 二重 {e}"));
        assert_eq!(signature(&h.body), signature(&a), "種 {seed}: 二重 {:?}", h.fixes);
        n[2].2 += 1;

        // 面が1枚欠けている
        let s = a.shell().unwrap();
        let m = s.mesh().unwrap();
        let gone = d.roll(s.faces.len() as i64) as u32;
        let mut r = ra.clone();
        let mut k = m.face.iter();
        r.1.retain(|_| k.next() != Some(&gone));
        n[3].1 += 1;
        if let Ok(h) = Body::heal(0, &r.0, &r.1) {
            assert_eq!(signature(&h.body), signature(&a), "種 {seed}: 欠く {:?}", h.fixes);
            n[3].2 += 1;
        }

        // 三角形ごとに、頂点が 0.02mm までずれている。大きさは1目盛を約0.5mにする。
        let big = |r: &Raw| -> Raw { (r.0.iter().map(|p| p.map(|v| v * 50)).collect(), r.1.clone()) };
        let shake = |d: &mut Dice, r: &Raw| -> Raw {
            let mut r = loose(r);
            r.0.iter_mut().flatten().for_each(|v| *v += d.roll(3) - 1);
            r
        };
        let r = shake(&mut d, &big(&ra));
        let v = a.volume() * 125e3;
        let slack = a.area(|_| true) * 2500.0 * 1e-4;
        n[4].1 += 1;
        if let Ok(h) = Body::heal(0, &r.0, &r.1) {
            assert!((sound(&h.body) - v).abs() < slack, "種 {seed}: ずらす {} {v} {:?}", h.body.volume(), h.fixes);
            n[4].2 += 1;
        }

        // すべてを同時に起こす。片方が含まれる組は、ずれると空洞かどうかが決まらないので除く。
        if covered(&a, &b) || covered(&b, &a) {
            continue;
        }
        let mut r = both(&big(&ra), &big(&rb));
        r.1.push(r.1[d.roll(r.1.len() as i64) as usize]);
        let r = shake(&mut d, &r);
        let v = want.volume() * 125e3;
        let slack = (a.area(|_| true) + b.area(|_| true)) * 2500.0 * 2e-4;
        n[5].1 += 1;
        match Body::heal(0, &r.0, &r.1) {
            Ok(h) if (sound(&h.body) - v).abs() < slack => n[5].2 += 1,
            Ok(h) => println!("種 {seed}: 誤り 体積 {} 正解 {v} 元 {} {} {:?}", h.body.volume(), a.volume() * 125e3, b.volume() * 125e3, h.fixes),
            Err(e) => println!("種 {seed}: 断る {e}"),
        }
    }
    n
}

#[test]
fn broken_meshes_are_healed() {
    let n = random_broken(0..200);
    println!("{n:?}");
    assert!(n.iter().all(|n| n.2 * 10 >= n.1 * 9), "{n:?}");
}

#[test]
#[ignore]
fn many_broken_meshes() {
    let get = |k: &str, d: u64| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
    let start = get("SEED", 0);
    println!("{:?}", random_broken(start..start + get("COUNT", 1000)));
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
