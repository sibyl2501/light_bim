//! 人と乗り物。作り方の決まりは parts/mod.rs にある。

use super::*;

/// 自転車
pub(super) fn bicycle(m: &mut Mesh, x: f32, y: f32, h: f32) {
    let r = 0.33f32.min(h * 0.32);
    for v in [-y + r, y - r] {
        let ring = |k: f32| circle(v, r, r * k, 28);
        grille_x(m, &ring(1.0), &ring(0.9), -0.02, 0.02, RUBBER);
        m.across(&[(ring(0.1), -0.05), (ring(0.1), 0.05)], CHROME);
        for i in 0..6 {
            let a = i as f32 / 6.0 * TAU;
            m.with(CHROME, |m| m.bar([0.0, v, r], [0.0, v + a.cos() * r * 0.92, r + a.sin() * r * 0.92], 0.003));
        }
    }
    let (seat, head) = ([0.0, y * 0.22, h * 0.8], [0.0, -y + r * 1.5, h * 0.82]);
    let crank = [0.0, y * 0.05, r * 0.9];
    for (a, b) in [(crank, seat), (crank, head), (seat, head), (crank, [0.0, y - r, r]), (seat, [0.0, y - r, r]), (head, [0.0, -y + r, r]), (head, [0.0, -y + r * 1.65, h - 0.02])] {
        m.with(CAR, |m| m.bar(a, b, 0.016));
    }
    m.with(DARK, |m| m.bar([-x, -y + r * 1.8, h - 0.02], [x, -y + r * 1.8, h - 0.02], 0.014));
    soft(m, [-0.08, y * 0.1, h * 0.8], [0.08, y * 0.4, h * 0.86], 0.02, DARK);
    m.with(CHROME, |m| m.bar([-0.16, crank[1], crank[2] - 0.1], [0.16, crank[1], crank[2] + 0.1], 0.012));
}

/// 乗用車とワゴン車。長さ方向が y で、-y が前。
pub(super) fn car(m: &mut Mesh, part: Part, x: f32, y: f32, h: f32) {
    let van = part == Part::Van;
    let wheel = (h * 0.225).min(y * 0.16);
    let (front, rear) = (-y * 0.62, y * 0.60);
    // 横から見た車体の上の線：前から後ろへ、ボンネット、窓の下端、トランク
    let hood = if van { 0.60 } else { 0.56 };
    let line = curve(&[[-0.995, 0.30], [-0.985, 0.43], [-0.90, 0.51], [-0.55, hood], [-0.30, 0.61], [0.30, 0.63], [0.75, 0.635], [0.95, 0.60], [0.995, 0.46], [0.985, 0.30]], 5);
    let mut side: Vec<P2> = line.iter().map(|p| [p[0] * y, p[1] * h]).collect();
    // 下の線には、車輪の収まる切り欠きを付ける
    let arch = |c: f32| (0..=8).map(move |i| i as f32 / 8.0 * PI).map(move |a| [c + (wheel * 1.18) * a.cos(), wheel * 0.95 + (wheel * 1.16) * a.sin()]);
    side.push([y * 0.93, h * 0.15]);
    side.extend(arch(rear).filter(|p| p[1] > h * 0.15));
    side.extend(arch(front).filter(|p| p[1] > h * 0.15));
    side.push([-y * 0.93, h * 0.15]);
    let mid = h * 0.42;
    let at = |k: f32| -> Vec<P2> { side.iter().map(|p| [p[0] * (0.965 + 0.035 * k), mid + (p[1] - mid) * (0.90 + 0.10 * k)]).collect() };
    m.across(&[(at(0.0), -x), (at(0.6), -x + 0.03), (at(0.92), -x + 0.10), (at(1.0), -x + 0.22), (at(1.0), x - 0.22), (at(0.92), x - 0.10), (at(0.6), x - 0.03), (at(0.0), x)], CAR);
    cube(m, [-x + 0.12, -y * 0.9, h * 0.12], [x - 0.12, y * 0.9, h * 0.32], DARK);
    // 客室：窓の下端から屋根まで、少しずつ細くする
    let (belt, top) = (h * 0.60, h);
    let (f0, f1, r0, r1) = if van { (-0.50, -0.14, 0.93, 0.86) } else { (-0.40, -0.02, 0.76, 0.44) };
    let ring = |t: f32, grow: f32| {
        let inset = 0.05 + 0.13 * t - grow;
        round_rect(-x + inset, (f0 + (f1 - f0) * t) * y - grow, x - inset, (r0 + (r1 - r0) * t) * y + grow, 0.16)
    };
    let z = |t: f32| belt + (top - belt) * t;
    m.loft(&[(ring(0.0, 0.0), z(0.0) - 0.04), (ring(0.45, 0.0), z(0.45)), (ring(0.90, 0.0), z(0.90))], SCREEN);
    m.loft(&[(ring(0.86, 0.008), z(0.86)), (ring(0.93, 0.004), z(0.95)), (ring(1.0, -0.05), z(0.99)), (ring(1.0, -0.22), z(1.0))], CAR);
    // 窓の間の柱
    for s in [-1.0, 1.0] {
        for (a, b) in if van { vec![(0.02, 0.10), (0.48, 0.50)] } else { vec![(0.20, 0.20)] } {
            let (p, q) = ([s * (x - 0.045), a * y, z(0.0)], [s * (x - 0.165), b * y, z(0.88)]);
            m.with(DARK, |m| m.bar(p, q, 0.022));
        }
        for (a, b, c, d) in [(f0, f1, 0.0, 0.88), (r0, r1, 0.0, 0.88)] {
            let k = if a < 0.0 { 0.07 } else { -0.07 };
            let (p, q) = ([s * (x - 0.075), a * y + k, z(c)], [s * (x - 0.19), (a + (b - a) * d) * y + k, z(d)]);
            m.with(CAR, |m| m.bar(p, q, 0.03));
        }
        // 鏡、取っ手、灯火
        soft(m, [s * (x - 0.02) - 0.07, f0 * y * 0.72 - 0.05, belt], [s * (x - 0.02) + 0.07, f0 * y * 0.72 + 0.06, belt + 0.11], 0.03, CAR);
        for v in [-0.02, 0.36] {
            cube(m, [s * x - 0.012, v * y, h * 0.53], [s * x + 0.004, v * y + 0.13, h * 0.545], CHROME);
        }
        let e = s * (x - 0.21);
        soft(m, [e - 0.17, -y * 0.985, h * 0.40], [e + 0.17, -y * 0.93, h * 0.47], 0.02, WHITE);
        soft(m, [e - 0.15, y * 0.94, h * 0.46], [e + 0.15, y * 0.995, h * 0.55], 0.02, RED);
    }
    soft(m, [-x * 0.5, -y, h * 0.24], [x * 0.5, -y * 0.96, h * 0.36], 0.02, DARK);
    cube(m, [-0.17, -y - 0.002, h * 0.27], [0.17, -y + 0.01, h * 0.33], PAPER);
    cube(m, [-0.17, y - 0.02, h * 0.35], [0.17, y, h * 0.42], PAPER);
    for c in [front, rear] {
        for s in [-1.0, 1.0] {
            let tire = |k: f32| circle(c, wheel, wheel * k, 28);
            let (a, b) = if s < 0.0 { (-x + 0.015, -x + 0.21) } else { (x - 0.21, x - 0.015) };
            m.across(&[(tire(0.93), a), (tire(1.0), a + 0.025), (tire(1.0), b - 0.025), (tire(0.93), b)], RUBBER);
            let (a, b) = if s < 0.0 { (-x + 0.008, -x + 0.05) } else { (x - 0.05, x - 0.008) };
            m.across(&[(tire(0.64), a), (tire(0.64), b)], CHROME);
            for i in 0..5 {
                let t = (i as f32 / 5.0 + 0.1) * TAU;
                let (u, v) = (c + t.cos() * wheel * 0.36, wheel + t.sin() * wheel * 0.36);
                let (a, b) = if s < 0.0 { (-x + 0.004, -x + 0.02) } else { (x - 0.02, x - 0.004) };
                m.across(&[(circle(u, v, wheel * 0.12, 10), a), (circle(u, v, wheel * 0.12, 10), b)], DARK);
            }
        }
    }
}

/// 立っている人と歩いている人。stride は歩幅の半分（m）。
pub(super) fn person(m: &mut Mesh, h: f32, stride: f32, skirt: bool) {
    let k = h / 1.7;
    let oval = |rx: f32, ry: f32, cx: f32, cy: f32| -> Vec<P2> {
        (0..20).map(|i| i as f32 / 20.0 * TAU).map(|a| [cx * k + rx * k * a.cos(), cy * k + ry * k * a.sin()]).collect()
    };
    let slim = if skirt { 0.88 } else { 1.0 };
    for s in [-1.0f32, 1.0] {
        let step = |z: f32| s * stride * (1.0 - z / 0.86).max(0.0);
        let legs = if skirt { SKIN } else { DENIM };
        // 靴、脚
        let f = step(0.03);
        m.loft(&[(oval(0.046, 0.125, s * 0.085, f - 0.035), 0.0), (oval(0.048, 0.125, s * 0.085, f - 0.035), 0.035 * k), (oval(0.040, 0.07, s * 0.085, f), 0.085 * k)], DARK);
        let leg = |z: f32, r: f32| (oval(r * slim, r * 1.08 * slim, s * (0.085 - 0.005 * z), step(z)), z * k);
        m.loft(&[leg(0.06, 0.042), leg(0.12, 0.045), leg(0.30, 0.060), leg(0.45, 0.056), leg(0.52, 0.060), leg(0.70, 0.078), leg(0.86, 0.088)], legs);
        // 腕：脚と逆に振る
        let swing = |z: f32| s * stride * 0.7 * ((1.38 - z) / 0.6).max(0.0) + 0.01;
        let arm = |z: f32, r: f32, x: f32| (oval(r * slim, r * 1.1 * slim, s * x * slim, swing(z)), z * k);
        m.loft(&[arm(0.92, 0.030, 0.250), arm(1.05, 0.036, 0.246), arm(1.16, 0.040, 0.236), arm(1.30, 0.050, 0.212), arm(1.385, 0.048, 0.180)], CLOTH);
        m.loft(&[arm(0.76, 0.018, 0.248), arm(0.80, 0.034, 0.250), arm(0.86, 0.032, 0.252), arm(0.93, 0.026, 0.250)], SKIN);
    }
    let body = |z: f32, rx: f32, ry: f32| (oval(rx * slim, ry * slim, 0.0, 0.0), z * k);
    if skirt {
        m.loft(&[body(0.50, 0.215, 0.175), body(0.70, 0.195, 0.155), body(0.90, 0.172, 0.125), body(1.02, 0.135, 0.100)], DENIM);
        m.loft(&[body(0.98, 0.142, 0.105), body(1.10, 0.135, 0.098), body(1.25, 0.168, 0.118), body(1.36, 0.185, 0.105), body(1.42, 0.120, 0.080), body(1.45, 0.062, 0.058)], CLOTH);
    } else {
        m.loft(&[body(0.80, 0.150, 0.110), body(0.90, 0.168, 0.118), body(0.96, 0.160, 0.112)], DENIM);
        m.loft(&[body(0.90, 0.176, 0.126), body(1.05, 0.164, 0.116), body(1.20, 0.184, 0.124), body(1.32, 0.200, 0.120), body(1.39, 0.170, 0.095), body(1.43, 0.100, 0.075), body(1.455, 0.062, 0.060)], CLOTH);
    }
    let head = |z: f32, rx: f32, ry: f32, cy: f32| (oval(rx, ry, 0.0, cy), z * k);
    m.loft(&[head(1.42, 0.050, 0.052, 0.0), head(1.475, 0.046, 0.050, -0.004), head(1.495, 0.056, 0.074, -0.016), head(1.53, 0.068, 0.090, -0.012), head(1.58, 0.074, 0.096, -0.006), head(1.63, 0.070, 0.092, -0.002), head(1.67, 0.050, 0.070, 0.0)], SKIN);
    // 髪：頭の後ろと上を覆う
    let low = if skirt { 1.40 } else { 1.53 };
    m.loft(&[head(low, 0.052, 0.040, 0.062), head(1.56, 0.078, 0.066, 0.040), head(1.61, 0.081, 0.090, 0.016), head(1.655, 0.074, 0.092, 0.004), head(1.685, 0.052, 0.068, 0.002), head(1.70, 0.018, 0.024, 0.002)], FRAME_BRONZE);
}

/// 横（x）を向いた輪。a が外、b が内の輪郭 (y, z)。
fn grille_x(m: &mut Mesh, a: &[P2], b: &[P2], x0: f32, x1: f32, mat: u8) {
    m.with(mat, |m| {
        let from = m.pos.len();
        let tri = m.idx.len();
        m.ring_plate(a, b, x0, x1);
        // x と y を入れ替えると裏返るので、面の向きも戻す
        m.pos[from..].iter_mut().for_each(|p| p.swap(0, 1));
        m.idx[tri..].chunks_exact_mut(3).for_each(|t| t.swap(1, 2));
    });
}

/// 角を丸めた長方形の輪郭
fn round_rect(x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> Vec<P2> {
    let r = r.min((x1 - x0) / 2.0).min((y1 - y0) / 2.0);
    let mut out = vec![];
    for (k, (cx, cy)) in [(x1 - r, y1 - r), (x0 + r, y1 - r), (x0 + r, y0 + r), (x1 - r, y0 + r)].into_iter().enumerate() {
        for i in 0..=5 {
            let a = (k as f32 + i as f32 / 5.0) * PI / 2.0;
            out.push([cx + r * a.cos(), cy + r * a.sin()]);
        }
    }
    out
}

/// 点を通る滑らかな曲線（両端を含む）
fn curve(p: &[P2], n: usize) -> Vec<P2> {
    let at = |i: isize| p[i.clamp(0, p.len() as isize - 1) as usize];
    let mut out = vec![];
    for i in 0..p.len() - 1 {
        let (a, b, c, d) = (at(i as isize - 1), at(i as isize), at(i as isize + 1), at(i as isize + 2));
        for k in 0..n {
            let t = k as f32 / n as f32;
            out.push([0, 1].map(|j| 0.5 * (2.0 * b[j] + (c[j] - a[j]) * t + (2.0 * a[j] - 5.0 * b[j] + 4.0 * c[j] - d[j]) * t * t + (3.0 * b[j] - a[j] - 3.0 * c[j] + d[j]) * t * t * t)));
        }
    }
    out.push(p[p.len() - 1]);
    out
}
