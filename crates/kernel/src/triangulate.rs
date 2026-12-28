//! 穴のある多角形を三角形に分ける（耳切り法）。
//!
//! 点は番号で受け取り、判定は呼び出す側が渡す。座標は、つなぐ相手を選ぶ順序だけに使う。

/// rings[0] は外周（反時計回り）、残りは穴（時計回り）。orient(a, b, c) は反時計回りなら正。
/// between(a, b, x) は、一直線に並ぶ3点で、x が a と b の間（両端を除く）にあるか。
/// 分けられなければ None。
pub fn triangulate(rings: &[Vec<u32>], at: impl Fn(u32) -> [f64; 2], orient: impl Fn(u32, u32, u32) -> i32, between: impl Fn(u32, u32, u32) -> bool) -> Option<Vec<[u32; 3]>> {
    let mut ring = rings.first()?.clone();
    let mut holes: Vec<Vec<u32>> = rings[1..].to_vec();
    // 穴は左端の点を先頭にし、左にある穴から外周につなぐ
    let left = |a: &u32, b: &u32| at(*a).partial_cmp(&at(*b)).unwrap_or(std::cmp::Ordering::Equal);
    for h in &mut holes {
        let k = (0..h.len()).min_by(|a, b| left(&h[*a], &h[*b]))?;
        h.rotate_left(k);
    }
    holes.sort_by(|a, b| left(&a[0], &b[0]));
    while !holes.is_empty() {
        // ふつうは最も左の穴の左端からつなげる。左端が並ぶなどして見つからなければ、ほかの穴や点も試す。
        let (i, j, k) = (0..holes.len()).find_map(|i| {
            (0..holes[i].len()).find_map(|s| bridge(&ring, &holes, (i, s), &at, &orient, &between).map(|(j, k)| (i, j, k)))
        })?;
        let mut add = holes.remove(i);
        add.rotate_left(k);
        add.extend([add[0], ring[j]]);
        ring.splice(j + 1..j + 1, add);
    }
    clip_ears(&ring, orient)
}

/// i 番目の穴の s 番目の点とつなぐ、外周側の点の位置と、穴の側の位置。
/// まだつないでいない穴も横切らないようにする。
/// 1点で自分に触れる輪郭では同じ点が2回現れるので、どちらも、つなぐ線が面の内側に出る方を選ぶ。
fn bridge(ring: &[u32], holes: &[Vec<u32>], (i, s): (usize, usize), at: &impl Fn(u32) -> [f64; 2], orient: &impl Fn(u32, u32, u32) -> i32, between: &impl Fn(u32, u32, u32) -> bool) -> Option<(usize, usize)> {
    let hole = &holes[i];
    let h = hole[s];
    let p = at(h);
    let far = |i: usize| {
        let q = at(ring[i]);
        (q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2)
    };
    // 外周側の近い点から順に試す
    let mut order: Vec<(f64, usize)> = (0..ring.len()).map(|i| (far(i), i)).collect();
    order.sort_by(|a, b| a.0.total_cmp(&b.0));
    // つなぐ線 h-o が、辺 a-b と交わるか触れるか。互いの両端が相手の線の両側に分かれていれば交わる。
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
    // 輪郭 r の i 番目の点から見て、x が面の内側の向きにあるか
    let inward = |r: &[u32], i: usize, x: u32| {
        let (a, o, b) = (r[(i + r.len() - 1) % r.len()], r[i], r[(i + 1) % r.len()]);
        let (s, t) = (orient(a, o, x) > 0, orient(o, b, x) > 0);
        if orient(a, o, b) > 0 { s && t } else { s || t }
    };
    order.into_iter().map(|o| o.1).find_map(|j| {
        let o = ring[j];
        let clear = |r: &[u32]| !(0..r.len()).any(|i| blocked(o, r[i], r[(i + 1) % r.len()]));
        let ok = o != h && inward(ring, j, h) && clear(ring) && holes.iter().all(|r| clear(r));
        let k = (0..hole.len()).find(|k| ok && hole[*k] == h && inward(hole, *k, o))?;
        Some((j, k))
    })
}

/// 耳切り法：隣り合う3点の三角形のうち、ほかの点を含まないもの（耳）を1つずつ切り取る。切り取れなくなれば None。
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
                    // 1回目は縁の上の点も避け、進めなくなったら内側の点だけを避ける
                    let least = loose as i32;
                    if orient(p, q, v) >= least && orient(q, r, v) >= least && orient(r, p, v) >= least {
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

/// 誤差のない座標での between
pub fn middle(a: [f64; 2], b: [f64; 2], x: [f64; 2]) -> bool {
    (x[0] - a[0]) * (x[0] - b[0]) + (x[1] - a[1]) * (x[1] - b[1]) < 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(p: &[[f64; 2]], rings: &[Vec<u32>]) -> (usize, f64) {
        let at = |i: u32| p[i as usize];
        let cross = |a: u32, b: u32, c: u32| {
            let (a, b, c) = (at(a), at(b), at(c));
            (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
        };
        let t = triangulate(rings, at, |a, b, c| cross(a, b, c).total_cmp(&0.0) as i32 * (cross(a, b, c) != 0.0) as i32, |a, b, x| middle(at(a), at(b), at(x))).unwrap();
        (t.len(), t.iter().map(|t| cross(t[0], t[1], t[2])).inspect(|a| assert!(*a >= 0.0)).sum::<f64>() / 2.0)
    }

    /// 2つの三角の穴が、左端の1点で触れている。輪郭のどちらの順で渡しても分けられる。
    #[test]
    fn hole_touching_itself_at_its_left_end() {
        let p = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0], [3.0, 5.0], [7.0, 9.0], [7.0, 7.0], [7.0, 3.0], [7.0, 1.0]];
        for hole in [vec![4, 5, 6, 4, 7, 8], vec![4, 7, 8, 4, 5, 6], vec![5, 6, 4, 7, 8, 4]] {
            assert_eq!(split(&p, &[vec![0, 1, 2, 3], hole]), (10, 92.0));
        }
    }
}
