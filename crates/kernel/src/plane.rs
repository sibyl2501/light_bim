//! 整数の係数で表した平面と、平面3枚の交点。表裏の判定に誤差がない。

use crate::int::{I256, I576, inverse, mul_mod};
use std::cmp::Ordering;

/// 0.01mm を1とする整数の座標
pub type Point = [i64; 3];

/// 座標の絶対値の上限（約335m）。これを守れば、判定の途中の値が256bitに収まる。
pub const LIMIT: i64 = 1 << 25;

/// 平面 n·p + d = 0。係数は互いに素で、n の0でない最初の成分は正。
/// 同じ平面は必ず同じ値になるので、面が重なるかどうかは値の比較だけで分かる。
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Plane {
    pub n: [i64; 3],
    pub d: i128,
}

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

#[inline]
fn cross(a: [i64; 3], b: [i64; 3]) -> [i128; 3] {
    let m = |i: usize, j: usize| a[i] as i128 * b[j] as i128 - a[j] as i128 * b[i] as i128;
    [m(1, 2), m(2, 0), m(0, 1)]
}

impl Plane {
    /// 3点を通る平面。2つ目の値は、a→b→c が反時計回りに見える側が n の反対側なら真。
    /// 3点が一直線に並ぶときは None。
    pub fn through(a: Point, b: Point, c: Point) -> Option<(Plane, bool)> {
        let sub = |p: Point| [p[0] - a[0], p[1] - a[1], p[2] - a[2]];
        let n = cross(sub(b), sub(c)).map(|v| v as i64);
        let g = n.iter().fold(0, |g, v| gcd(g, v.unsigned_abs())) as i64;
        let first = *n.iter().find(|v| **v != 0)?;
        let n = n.map(|v| v / if first < 0 { -g } else { g });
        let d = -(0..3).map(|i| n[i] as i128 * a[i] as i128).sum::<i128>();
        Some((Plane { n, d }, first < 0))
    }

    /// 座標軸 axis に垂直で、その座標が v の平面
    pub fn level(axis: usize, v: i64) -> Plane {
        let mut n = [0; 3];
        n[axis] = 1;
        Plane { n, d: -v as i128 }
    }

    pub fn normal(&self) -> [f64; 3] {
        let n = self.n.map(|v| v as f64);
        let len = n.iter().map(|v| v * v).sum::<f64>().sqrt();
        n.map(|v| v / len)
    }

    /// 平面2枚の交線の向き。平行なら 0。
    pub fn meet_direction(&self, o: &Plane) -> [i128; 3] {
        cross(self.n, o.n)
    }

    /// 向き dir に進むと平面の表側へ向かうか
    pub fn slope(&self, dir: [i128; 3]) -> i32 {
        (0..3).fold(I256::from(0), |s, i| s + I256::from(self.n[i] as i128) * I256::from(dir[i])).sign()
    }
}

/// 平面3枚の交点（同次座標）。w は必ず正。
#[derive(Clone, Copy, Debug)]
pub struct Meet {
    x: [I256; 3],
    w: I256,
}

impl Meet {
    /// 3枚が1点で交わらなければ None
    pub fn new(a: &Plane, b: &Plane, c: &Plane) -> Option<Meet> {
        let m = [cross(b.n, c.n), cross(c.n, a.n), cross(a.n, b.n)].map(|v| v.map(I256::from));
        let d = [a.d, b.d, c.d].map(|d| I256::from(-d));
        let x = std::array::from_fn(|i| d[0] * m[0][i] + d[1] * m[1][i] + d[2] * m[2][i]);
        let n = a.n.map(|v| I256::from(v as i128));
        let w = n[0] * m[0][0] + n[1] * m[0][1] + n[2] * m[0][2];
        match w.sign() {
            0 => None,
            1 => Some(Meet { x, w }),
            _ => Some(Meet { x: x.map(|v| -v), w: -w }),
        }
    }

    /// 平面の表（n の側）なら 1、裏なら −1、真上なら 0
    #[inline]
    pub fn side(&self, p: &Plane) -> i32 {
        let n = p.n.map(|v| I256::from(v as i128));
        (n[0] * self.x[0] + n[1] * self.x[1] + n[2] * self.x[2] + I256::from(p.d) * self.w).sign()
    }

    pub fn to_f64(&self) -> [f64; 3] {
        let w = self.w.to_f64();
        self.x.map(|v| v.to_f64() / w)
    }

    /// 3点の回る向き。座標軸 k の正の側から見て、a→b→c が反時計回りなら 1、一直線なら 0。
    pub fn turn(a: &Meet, b: &Meet, c: &Meet, k: usize) -> i32 {
        let [a, b, c] = [a, b, c].map(|p| [p.x[(k + 1) % 3], p.x[(k + 2) % 3], p.w].map(|v| v.wide::<9>()));
        let m = |i: usize, j: usize| b[i] * c[j] + -(b[j] * c[i]);
        (a[0] * m(1, 2) + a[1] * m(2, 0) + a[2] * m(0, 1)).sign()
    }

    /// ちょうど整数の座標にある点なら、その座標
    pub fn whole(&self) -> Option<Point> {
        let p = self.to_f64().map(|v| v.round() as i128);
        (0..3).all(|k| I256::from(p[k]) * self.w == self.x[k]).then(|| p.map(|v| v as i64))
    }

    /// 座標軸 k の座標の大小
    pub fn compare(&self, o: &Meet, k: usize) -> Ordering {
        let m = |a: I256, b: I256| -> I576 { a.wide::<9>() * b.wide() };
        (m(self.x[k], o.w) + -m(o.x[k], self.w)).sign().cmp(&0)
    }

    /// 同じ点なら、どの平面から求めても同じ値になるキー。
    /// 違う点が同じキーになる確率は約 2^-61 で、使う側で side により確かめる。
    pub fn key(&self) -> [u64; 3] {
        let w = inverse(self.w.residue());
        self.x.map(|v| mul_mod(v.residue(), w))
    }
}

/// 平面2枚の交線のキー。同じ直線なら、どの平面から求めても同じ値になる。平行なら None。
pub fn line_key(a: &Plane, b: &Plane) -> Option<[u64; 6]> {
    let r = |v: i128| I256::from(v).residue();
    let dir = a.meet_direction(b).map(r);
    let (da, db) = (r(a.d), r(-b.d));
    let m: [u64; 3] = std::array::from_fn(|i| {
        let v = mul_mod(r(a.n[i] as i128), db) + mul_mod(r(b.n[i] as i128), da);
        v % crate::int::PRIME
    });
    let k = inverse(*dir.iter().find(|v| **v != 0)?);
    Some([dir[0], dir[1], dir[2], m[0], m[1], m[2]].map(|v| mul_mod(v, k)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_plane_has_same_value() {
        let (p, f) = Plane::through([0, 0, 500], [10, 0, 500], [0, 10, 500]).unwrap();
        assert_eq!((p, f), (Plane::level(2, 500), false));
        let (q, f) = Plane::through([70, -30, 500], [0, 10, 500], [1234, 77, 500]).unwrap();
        assert_eq!((q, f), (p, true));
        assert!(Plane::through([0, 0, 0], [1, 2, 3], [2, 4, 6]).is_none());
    }

    #[test]
    fn same_point_and_line_have_same_key() {
        // どれも点 (100, 200, 300) を通る
        let q = [100, 200, 300];
        let through = |a, b| Plane::through(q, a, b).unwrap().0;
        let p = [through([5, 9, 1], [7, 7, 7]), through([-50, 3, 8], [1, 0, 0]), through([11, 12, 90], [-4, 5, -6]), through([0, 0, 1], [9, -9, 2])];
        let a = Meet::new(&p[0], &p[1], &p[2]).unwrap();
        let b = Meet::new(&p[3], &p[1], &p[0]).unwrap();
        assert_eq!(a.key(), b.key());
        assert_eq!(a.key(), q.map(|v| v as u64));
        assert!(p.iter().all(|p| a.side(p) == 0));
        // 直線 x = 100, y = 200
        let (x, y) = (Plane::level(0, 100), Plane::level(1, 200));
        let z = Plane::through([100, 200, 0], [100, 200, 9], [317, -45, 0]).unwrap().0;
        assert_eq!(line_key(&x, &y), line_key(&z, &x));
        assert_ne!(line_key(&x, &y), line_key(&x, &Plane::level(1, 201)));
        assert_eq!(line_key(&x, &Plane::level(0, 5)), None);
    }
}
