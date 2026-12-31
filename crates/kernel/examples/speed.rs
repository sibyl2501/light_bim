//! 計算の時間を測る。
//! cargo run --release --example speed

use bim_kernel::{Body, Cap, Op, Point, mm};
use std::hint::black_box;
use std::time::Instant;

/// f を count 回実行し、時間の中央値と最大を表示する。1回目は、メモリの確保などを含むので数えない。
fn time(name: &str, count: usize, mut f: impl FnMut()) {
    f();
    let mut t: Vec<f64> = (0..count).map(|_| {
        let t = Instant::now();
        f();
        t.elapsed().as_secs_f64() * 1000.0
    }).collect();
    t.sort_by(f64::total_cmp);
    println!("{name}: 中央値 {:.3}ms  最大 {:.3}ms", t[count / 2], t[count - 1]);
}

fn window(part: u32, x: f64, z: f64) -> Body {
    Body::cuboid(part, [mm(x), 0, mm(z)], [mm(x + 600.0), mm(200.0), mm(z + 900.0)]).unwrap()
}

fn round(n: usize, x: f64, z: f64, r: f64) -> Body {
    let a = |i: usize| i as f64 / n as f64 * std::f64::consts::TAU;
    let ring = (0..n).map(|i| [mm(z + r * a(i).cos()), mm(x + r * a(i).sin())]).collect();
    Body::prism(1, 1, &[ring], Cap::At(mm(-10.0)), Cap::At(mm(210.0))).unwrap()
}

/// 表面を波打たせた輪。三角形の数は 2 × n × m。中心は (x, 0, 0)、半径は約2m。
fn ring(n: usize, m: usize, x: f64) -> (Vec<Point>, Vec<[u32; 3]>) {
    let turn = |i: usize, n: usize| i as f64 / n as f64 * std::f64::consts::TAU;
    let points = (0..n * m).map(|k| {
        let (a, b) = (turn(k / m, n), turn(k % m, m));
        let r = 600.0 + 60.0 * (7.0 * a).sin() * (3.0 * b).cos();
        let d = 1500.0 + r * b.cos();
        [mm(x + d * a.cos()), mm(d * a.sin()), mm(r * b.sin())]
    }).collect();
    let at = |i: usize, j: usize| ((i % n) * m + j % m) as u32;
    let tris = (0..n * m).flat_map(|k| {
        let (i, j) = (k / m, k % m);
        let [a, b, c, d] = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
        [[a, b, c], [a, c, d]]
    }).collect();
    (points, tris)
}

fn main() {
    let wall = Body::cuboid(0, [0; 3], [mm(6000.0), mm(200.0), mm(3000.0)]).unwrap();
    let one = [window(1, 1000.0, 900.0)];
    let big = Body::cuboid(0, [0; 3], [mm(20_000.0), mm(200.0), mm(20_000.0)]).unwrap();
    let many: Vec<Body> = (0..100).map(|i| window(i + 1, 500.0 + 1900.0 * (i % 10) as f64, 500.0 + 1900.0 * (i / 10) as f64)).collect();
    let pipe = [round(48, 2000.0, 1500.0, 75.0)];
    let post = Body::prism(0, 1, &[(0..1000).map(|i| i as f64 / 1000.0 * std::f64::consts::TAU).map(|a| [mm(5000.0 * a.cos()), mm(5000.0 * a.sin())]).collect()], Cap::At(0), Cap::At(mm(200.0))).unwrap();

    time("窓1つ：引き算だけ", 500, || drop(black_box(wall.subtract(&one).unwrap())));
    time("窓1つ：三角形まで", 500, || drop(black_box(wall.subtract(&one).unwrap().shell().unwrap().mesh().unwrap())));
    time("48角形の穴：三角形まで", 200, || drop(black_box(wall.subtract(&pipe).unwrap().shell().unwrap().mesh().unwrap())));
    time("窓100個：引き算だけ", 30, || drop(black_box(big.subtract(&many).unwrap())));
    let cut = big.subtract(&many).unwrap();
    time("窓100個：面をまとめる", 30, || drop(black_box(cut.shell().unwrap())));
    let shell = cut.shell().unwrap();
    time("窓100個：三角形に分ける", 30, || drop(black_box(shell.mesh().unwrap())));
    time("窓100個：三角形まで", 30, || drop(black_box(big.subtract(&many).unwrap().shell().unwrap().mesh().unwrap())));
    time("1000角形の柱から窓1つ：三角形まで", 30, || drop(black_box(post.subtract(&[window(1, -300.0, -450.0)]).unwrap().shell().unwrap().mesh().unwrap())));
    println!("窓100個の壁：多角形 {}、面 {}、三角形 {}", cut.pieces(), shell.faces.len(), shell.mesh().unwrap().tris.len());

    for (n, m) in [(50, 20), (100, 50), (200, 100)] {
        let (p, t) = ring(n, m, 0.0);
        let name = format!("三角形{}", t.len());
        time(&format!("{name}：取り込み"), 10, || drop(black_box(Body::mesh(0, &p, &t).unwrap())));
        let a = Body::mesh(0, &p, &t).unwrap();
        time(&format!("{name}：近い面をまとめる"), 10, || drop(black_box(a.flatten().unwrap())));
        time(&format!("{name}：面をまとめて三角形に分ける"), 10, || drop(black_box(a.shell().unwrap().mesh().unwrap())));
        let small = Body::cuboid(1, [mm(1000.0), mm(-400.0), mm(-1000.0)], [mm(2500.0), mm(400.0), mm(300.0)]).unwrap();
        let large = Body::cuboid(1, [mm(-3000.0), mm(-3000.0), mm(13.0)], [mm(3000.0), mm(3000.0), mm(3000.0)]).unwrap();
        time(&format!("{name} − 小さな直方体：引き算だけ"), 10, || drop(black_box(a.subtract(std::slice::from_ref(&small)).unwrap())));
        time(&format!("{name} − 小さな直方体：三角形まで"), 10, || drop(black_box(a.subtract(std::slice::from_ref(&small)).unwrap().shell().unwrap().mesh().unwrap())));
        time(&format!("{name} − 半分を覆う直方体：三角形まで"), 10, || drop(black_box(a.subtract(std::slice::from_ref(&large)).unwrap().shell().unwrap().mesh().unwrap())));
        let (p, t) = ring(n, m, 1234.0);
        let b = Body::mesh(1, &p, &t).unwrap();
        time(&format!("{name} − {name}：引き算だけ"), 10, || drop(black_box(a.combine(&b, Op::Subtract).unwrap())));
        time(&format!("{name} − {name}：三角形まで"), 10, || drop(black_box(a.combine(&b, Op::Subtract).unwrap().shell().unwrap().mesh().unwrap())));
        // 体積の等式が成り立つか
        let [cut, both, sum] = [Op::Subtract, Op::Intersect, Op::Union].map(|op| a.combine(&b, op).unwrap());
        for x in [&cut, &both, &sum] {
            x.shell().unwrap().mesh().unwrap();
        }
        println!("{name}：体積 {:.6}m³、等式のずれ {:.1e}、{:.1e}、引いた後の多角形 {}、面 {}", a.volume(), cut.volume() + both.volume() - a.volume(), sum.volume() + both.volume() - a.volume() - b.volume(), cut.pieces(), cut.shell().unwrap().faces.len());
    }
}
