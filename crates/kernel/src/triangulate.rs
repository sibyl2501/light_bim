//! 穴のある多角形を三角形に分ける（耳切り法）。
//!
//! 点は番号で受け取り、向きの判定は呼び出す側が渡す。
//! 整数の座標なら誤差のない判定、計算の結果の頂点なら f64 の判定を使う。

/// rings[0] は外周（反時計回り）、残りは穴（時計回り）。orient(a, b, c) は反時計回りなら正。
/// 分けられなければ None。
pub fn triangulate(rings: &[Vec<u32>], at: impl Fn(u32) -> [f64; 2], orient: impl Fn(u32, u32, u32) -> i32) -> Option<Vec<[u32; 3]>> {
    let mut ring = rings.first()?.clone();
    let mut holes: Vec<Vec<u32>> = rings[1..].to_vec();
    // 穴は左端の点を先頭にし、左にある穴から外周につなぐ
    let left = |a: &u32, b: &u32| at(*a).partial_cmp(&at(*b)).unwrap_or(std::cmp::Ordering::Equal);
    for h in &mut holes {
        let k = (0..h.len()).min_by(|a, b| left(&h[*a], &h[*b]))?;
        h.rotate_left(k);
    }
    holes.sort_by(|a, b| left(&a[0], &b[0]));
    for h in &holes {
        let j = bridge(&ring, h, &at, &orient)?;
        let mut add = h.clone();
        add.extend([h[0], ring[j]]);
        ring.splice(j + 1..j + 1, add);
    }
    clip_ears(&ring, orient)
}

/// 穴の先頭の点とつなぐ、外周側の点
fn bridge(ring: &[u32], hole: &[u32], at: &impl Fn(u32) -> [f64; 2], orient: &impl Fn(u32, u32, u32) -> i32) -> Option<usize> {
    let h = hole[0];
    let p = at(h);
    let far = |i: usize| {
        let q = at(ring[i]);
        (q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2)
    };
    let mut order: Vec<(f64, usize)> = (0..ring.len()).map(|i| (far(i), i)).collect();
    order.sort_by(|a, b| a.0.total_cmp(&b.0));
    // 一直線に並ぶ3点で、x が a と b の間にあるか
    let between = |a: u32, b: u32, x: u32| {
        let (a, b, x) = (at(a), at(b), at(x));
        (x[0] - a[0]) * (x[0] - b[0]) + (x[1] - a[1]) * (x[1] - b[1]) < 0.0
    };
    let blocked = |o: u32, a: u32, b: u32| {
        let shared = |v: u32| v == h || v == o;
        match (shared(a), shared(b)) {
            (true, true) => false,
            (true, false) => orient(h, o, b) == 0 && between(h, o, b),
            (false, true) => orient(h, o, a) == 0 && between(h, o, a),
            _ => {
                let s = [orient(h, o, a), orient(h, o, b), orient(a, b, h), orient(a, b, o)];
                if s == [0; 4] { between(h, o, a) || between(h, o, b) || between(a, b, h) } else { s[0] * s[1] <= 0 && s[2] * s[3] <= 0 }
            }
        }
    };
    let n = ring.len();
    order.into_iter().map(|o| o.1).find(|&j| {
        let (a, o, b) = (ring[(j + n - 1) % n], ring[j], ring[(j + 1) % n]);
        let (l, r) = (orient(a, o, h) > 0, orient(o, b, h) > 0);
        let inside = if orient(a, o, b) > 0 { l && r } else { l || r };
        inside && o != h && !(0..n).any(|i| blocked(o, ring[i], ring[(i + 1) % n])) && !(0..hole.len()).any(|i| blocked(o, hole[i], hole[(i + 1) % hole.len()]))
    })
}

fn clip_ears(ring: &[u32], orient: impl Fn(u32, u32, u32) -> i32) -> Option<Vec<[u32; 3]>> {
    let n = ring.len();
    if n < 3 {
        return None;
    }
    let mut next: Vec<usize> = (1..=n).map(|i| i % n).collect();
    let mut prev: Vec<usize> = (0..n).map(|i| (i + n - 1) % n).collect();
    let mut out = Vec::with_capacity(n - 2);
    let (mut i, mut left, mut stuck, mut loose) = (0, n, 0, false);
    while left > 3 {
        let (a, b) = (prev[i], next[i]);
        let (p, q, r) = (ring[a], ring[i], ring[b]);
        let turn = orient(p, q, r);
        let ear = (turn > 0 || loose && turn == 0) && {
            let mut k = next[b];
            loop {
                if k == a {
                    break true;
                }
                let v = ring[k];
                if v != p && v != q && v != r {
                    let s = [orient(p, q, v), orient(q, r, v), orient(r, p, v)];
                    // 1回目は縁の上の点も避け、進めなくなったら内側の点だけを避ける
                    if s.iter().all(|s| if loose { *s > 0 } else { *s >= 0 }) {
                        break false;
                    }
                }
                k = next[k];
            }
        };
        if ear {
            out.push([p, q, r]);
            (next[a], prev[b]) = (b, a);
            (left, stuck, loose) = (left - 1, 0, false);
            // 1つ飛ばして進み、細長い三角形が続くのを避ける
            i = next[b];
        } else {
            i = next[i];
            stuck += 1;
            if stuck > left {
                if loose {
                    return None;
                }
                (loose, stuck) = (true, 0);
            }
        }
    }
    out.push([ring[prev[i]], ring[i], ring[next[i]]]);
    Some(out)
}
