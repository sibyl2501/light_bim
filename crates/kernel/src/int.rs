//! 桁数の多い符号付き整数。平面と点の判定に必要な演算だけを持つ。
//!
//! 桁あふれは検査しない。plane.rs の座標の範囲を守れば、平面と点の判定は244bit、
//! 点どうしの判定は543bitに収まる。

/// 64bit を N 個並べた整数。2の補数で、下の桁から並べる。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
// Rust の文法：const N: usize は、型の一部になる数。Int<4> と Int<9> は別の型になり、長さの違うものを足すとコンパイルエラーになる。
pub struct Int<const N: usize>([u64; N]);

/// 平面と点の判定に使う
pub type I256 = Int<4>;
/// 平面の交点どうしの判定に使う
pub type I576 = Int<9>;

/// 交点が同じかを比べるときに使う素数（2^61 − 1）
pub const PRIME: u64 = (1 << 61) - 1;

impl<const N: usize> From<i128> for Int<N> {
    // 負の数では、上の桁をすべて1で埋める（符号拡張）
    fn from(v: i128) -> Self {
        let mut r = [(v >> 127) as u64; N];
        (r[0], r[1]) = (v as u64, (v >> 64) as u64);
        Int(r)
    }
}

// Rust の文法：Add を実装すると、自分で作った型でも a + b と書ける。下の Mul は *、Neg は、前に付ける - に当たる。
impl<const N: usize> std::ops::Add for Int<N> {
    type Output = Self;
    #[inline]
    // c は下の桁からの繰り上がり。いちばん上の桁からの繰り上がりは捨てるので、2の補数の負の数もそのまま足せる。
    fn add(self, o: Self) -> Self {
        let mut r = [0; N];
        let mut c = 0u128;
        for (i, r) in r.iter_mut().enumerate() {
            c += self.0[i] as u128 + o.0[i] as u128;
            *r = c as u64;
            c >>= 64;
        }
        Int(r)
    }
}

impl<const N: usize> std::ops::Mul for Int<N> {
    type Output = Self;
    #[inline]
    // 筆算と同じ方法で、1桁ずつ掛けて足す。N 桁より上は計算しない。
    fn mul(self, o: Self) -> Self {
        let mut r = [0u64; N];
        for i in 0..N {
            let mut c = 0u128;
            for j in 0..N - i {
                c += self.0[i] as u128 * o.0[j] as u128 + r[i + j] as u128;
                r[i + j] = c as u64;
                c >>= 64;
            }
        }
        Int(r)
    }
}

impl<const N: usize> std::ops::Neg for Int<N> {
    type Output = Self;
    #[inline]
    // 2の補数では、全ビットを反転して1を足すと符号が変わる
    fn neg(self) -> Self {
        Int(self.0.map(|v| !v)) + Self::from(1)
    }
}

impl<const N: usize> Int<N> {
    /// 正なら 1、負なら −1、0 なら 0。いちばん上のビットが1なら負。
    #[inline]
    pub fn sign(self) -> i32 {
        if (self.0[N - 1] as i64) < 0 { -1 } else { (self.0 != [0; N]) as i32 }
    }

    fn abs(self) -> [u64; N] {
        if self.sign() < 0 { (-self).0 } else { self.0 }
    }

    pub fn to_f64(self) -> f64 {
        let v = self.abs().iter().rev().fold(0.0, |a, v| a * 18446744073709551616.0 + *v as f64);
        if self.sign() < 0 { -v } else { v }
    }

    /// 桁数を増やす
    pub fn wide<const M: usize>(self) -> Int<M> {
        Int(std::array::from_fn(|i| if i < N { self.0[i] } else { ((self.0[N - 1] as i64) >> 63) as u64 }))
    }

    /// PRIME で割った余り（0 以上）
    pub fn residue(self) -> u64 {
        // 2^64 を PRIME で割った余りは 8
        let r = self.abs().iter().rev().fold(0u128, |a, v| (a * 8 + (*v % PRIME) as u128) % PRIME as u128) as u64;
        if self.sign() < 0 && r > 0 { PRIME - r } else { r }
    }
}

/// PRIME を法とする掛け算。2^61 を PRIME で割った余りは 1 なので、上の桁と下の桁を足すだけで余りが求まる。
pub fn mul_mod(a: u64, b: u64) -> u64 {
    let v = a as u128 * b as u128;
    let r = (v & PRIME as u128) as u64 + (v >> 61) as u64;
    if r >= PRIME { r - PRIME } else { r }
}

/// PRIME を法とする逆数。0 の逆数は 0 とする。
pub fn inverse(a: u64) -> u64 {
    let (mut base, mut e, mut r) = (a, PRIME - 2, 1);
    while e > 0 {
        if e & 1 == 1 {
            r = mul_mod(r, base);
        }
        base = mul_mod(base, base);
        e >>= 1;
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_i128_and_carries() {
        let v = [0i128, 1, -1, 7, -13, i64::MAX as i128, i64::MIN as i128, (1 << 62) + 12345, -(1 << 63) - 99];
        for a in v {
            for b in v {
                assert_eq!(I256::from(a) * I256::from(b), I256::from(a * b));
                assert_eq!(I256::from(a) + I256::from(b), I256::from(a + b));
                assert_eq!((I256::from(a) * I256::from(b)).sign() as i128, (a * b).signum());
                assert_eq!((I256::from(a) * I256::from(b)).residue() as i128, (a * b).rem_euclid(PRIME as i128));
            }
            assert_eq!(-I256::from(a), I256::from(-a));
            assert_eq!(I256::from(a).to_f64(), a as f64);
        }
        // (2^120 + 1)^2 = 2^240 + 2^121 + 1
        let x = I256::from((1i128 << 120) + 1);
        assert_eq!(x * x, Int([1, 1 << 57, 0, 1 << 48]));
        assert_eq!((-x * x).sign(), -1);
        assert_eq!((x * x + -x * x).sign(), 0);
        // 桁を増やしても値が変わらない。(2^240)^2 = 2^480 も収まる。
        let y: I576 = (-x * x).wide();
        assert_eq!((y.sign(), y.to_f64()), (-1, (-x * x).to_f64()));
        assert_eq!((y * y).to_f64(), (x * x).to_f64().powi(2));
    }

    #[test]
    fn inverses() {
        for a in [1, 2, 3, 1234567, PRIME - 1] {
            assert_eq!(mul_mod(a, inverse(a)), 1);
        }
    }
}
