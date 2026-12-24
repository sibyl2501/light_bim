//! 計算の時間を測る。
//! cargo run --release --example speed

use bim_kernel::{Body, Cap, mm};
use std::hint::black_box;
use std::time::Instant;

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
}
