//! 判定を外部の多倍長整数と照合するためのデータを書き出す（check/predicate.py で使う）。
//! 使い方：cases <件数> <乱数の種>

use bim_kernel::plane::{LIMIT, Meet, Plane};
use std::io::Write;

fn main() {
    let arg = |i: usize, d: u64| std::env::args().nth(i).and_then(|v| v.parse().ok()).unwrap_or(d);
    let (count, mut s) = (arg(1, 10_000), arg(2, 1).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut next = move |r: i64| {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        (s % (2 * r as u64 + 1)) as i64 - r
    };
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    let mut done = 0;
    while done < count {
        // 0: 4枚が1点を通る。1: 4枚目だけ最小単位ずれる。2: 無関係。3: 範囲の端。4: 粗い格子
        let mode = done % 5;
        let r = if mode == 4 { 3 } else { LIMIT };
        let mut p = |r: i64| [next(r), next(r), next(r)];
        let q = p(r);
        let mut t: [[[i64; 3]; 3]; 4] = std::array::from_fn(|i| {
            let first = match mode {
                0 => q,
                1 if i < 3 => q,
                1 => [q[0], q[1], q[2] - q[2].signum()],
                _ => p(r),
            };
            [first, p(r), p(r)]
        });
        if mode == 3 {
            t.iter_mut().flatten().flatten().for_each(|v| *v = if *v < 0 { -LIMIT } else { LIMIT });
        }
        let planes = t.map(|t| Plane::through(t[0], t[1], t[2]));
        let [Some(a), Some(b), Some(c), Some(d)] = planes else { continue };
        let Some(m) = Meet::new(&a.0, &b.0, &c.0) else { continue };
        // 入力の3点が反時計回りに見える側を正とする
        let side = m.side(&d.0) * if d.1 { -1 } else { 1 };
        for v in t.iter().flatten().flatten() {
            write!(out, "{v} ").unwrap();
        }
        // 交点どうしの判定。3つ目の点は、もう1つの点か、2点を結ぶ直線の上の別の点
        let (Some(u), Some(v)) = (Meet::new(&a.0, &b.0, &d.0), Meet::new(&a.0, &c.0, &d.0)) else {
            writeln!(out, "{side}").unwrap();
            done += 1;
            continue;
        };
        let k = done as usize / 5 % 3;
        writeln!(out, "{side} {k} {} {}", Meet::turn(&m, &u, &v, k), m.compare(&u, k) as i32).unwrap();
        done += 1;
    }
}
