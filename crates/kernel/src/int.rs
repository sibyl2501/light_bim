//! 符号付き256bit整数。平面と点の判定に必要な演算だけを持つ。
//!
//! 桁あふれは検査しない。plane.rs の座標の範囲を守れば、値は244bitに収まる。

/// 2の補数。下の桁から並べる。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct I256([u64; 4]);

/// 交点が同じかを比べるときに使う素数（2^61 − 1）
pub const PRIME: u64 = (1 << 61) - 1;

impl From<i128> for I256 {
    fn from(v: i128) -> Self {
        let s = (v >> 127) as u64;
        I256([v as u64, (v >> 64) as u64, s, s])
    }
}

impl std::ops::Add for I256 {
    type Output = I256;
    #[inline]
    fn add(self, o: I256) -> I256 {
        let mut r = [0; 4];
        let mut c = 0u128;
        for (i, r) in r.iter_mut().enumerate() {
            c += self.0[i] as u128 + o.0[i] as u128;
            *r = c as u64;
            c >>= 64;
        }
        I256(r)
    }
}

impl std::ops::Mul for I256 {
    type Output = I256;
    #[inline]
    fn mul(self, o: I256) -> I256 {
        let mut r = [0u64; 4];
        for i in 0..4 {
            let mut c = 0u128;
            for j in 0..4 - i {
                c += self.0[i] as u128 * o.0[j] as u128 + r[i + j] as u128;
                r[i + j] = c as u64;
                c >>= 64;
            }
        }
        I256(r)
    }
}

impl std::ops::Neg for I256 {
    type Output = I256;
    #[inline]
    fn neg(self) -> I256 {
        I256(self.0.map(|v| !v)) + I256([1, 0, 0, 0])
    }
}

impl I256 {
    #[inline]
    pub fn sign(self) -> i32 {
        if (self.0[3] as i64) < 0 { -1 } else { (self.0 != [0; 4]) as i32 }
    }

    fn abs(self) -> [u64; 4] {
        if self.sign() < 0 { (-self).0 } else { self.0 }
    }

    pub fn to_f64(self) -> f64 {
        let v = self.abs().iter().rev().fold(0.0, |a, v| a * 18446744073709551616.0 + *v as f64);
        if self.sign() < 0 { -v } else { v }
    }

    /// PRIME で割った余り（0 以上）
    pub fn residue(self) -> u64 {
        // 2^64 を PRIME で割った余りは 8
        let r = self.abs().iter().rev().fold(0u128, |a, v| (a * 8 + (*v % PRIME) as u128) % PRIME as u128) as u64;
        if self.sign() < 0 && r > 0 { PRIME - r } else { r }
    }
}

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
        assert_eq!(x * x, I256([1, 1 << 57, 0, 1 << 48]));
        assert_eq!((-x * x).sign(), -1);
        assert_eq!((x * x + -x * x).sign(), 0);
    }

    #[test]
    fn inverses() {
        for a in [1, 2, 3, 1234567, PRIME - 1] {
            assert_eq!(mul_mod(a, inverse(a)), 1);
        }
    }
}
