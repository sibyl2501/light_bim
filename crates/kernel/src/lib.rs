//! 平面だけで囲まれた立体を、誤差なしで足し引きする。設計は docs/kernel-plan.md。
//!
//! 座標は 0.01mm を1とする整数で受け取り、面は整数の係数の平面、頂点は平面3枚の交点として持つ。
//! 何度切っても、面は必ず入力にあった平面のどれかになるので、誤差がたまらない。
//!
//! ```
//! use bim_kernel::{Body, mm};
//! // 長さ6m、厚さ150mm、高さ2.7m の壁に、幅1.6m、高さ1.1m の窓をあける
//! let wall = Body::cuboid(0, [0, 0, 0], [mm(6000.0), mm(150.0), mm(2700.0)]).unwrap();
//! let window = Body::cuboid(1, [mm(1000.0), mm(-50.0), mm(900.0)], [mm(2600.0), mm(200.0), mm(2000.0)]).unwrap();
//! let cut = wall.subtract(&[window]).unwrap();
//! assert!((cut.volume() - (6.0 * 2.7 - 1.6 * 1.1) * 0.15).abs() < 1e-12);
//! // 外側の6面（うち2面は穴あき）と、開口の内側の4面
//! assert_eq!(cut.shell().unwrap().faces.len(), 10);
//! ```

mod align;
mod body;
mod boolean;
#[cfg(test)]
mod check;
mod heal;
pub mod int;
mod make;
mod mesh;
pub mod plane;
mod shell;
mod tree;
mod triangulate;
mod wind;

pub use align::{Aligned, TOLERANCE};
pub use body::{Body, Origin};
pub use boolean::Op;
pub use heal::{Fixes, Healed};
pub use make::Cap;
pub use plane::{LIMIT, Point};
pub use shell::{Face, Mesh, Shell};

/// 座標の1あたりの長さ（m）
pub const UNIT: f64 = 1e-5;

/// mm を座標の整数に直す
pub fn mm(v: f64) -> i64 {
    (v * 100.0).round() as i64
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// 座標が約±335mの範囲を超えている
    TooLarge,
    /// 厚さや面積のない形になる
    Flat,
    /// 輪郭が交わるか、触れている
    Crossing,
    /// 平面だけでは範囲が閉じない
    Unbounded,
    /// 表面が自分自身と交わるか、触れている
    Tangled,
    /// 閉じた立体にならない
    Open,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            Error::TooLarge => "立体が大きすぎます（基準点から335mまで）",
            Error::Flat => "厚さのない立体になります",
            Error::Crossing => "輪郭が交わっています",
            Error::Unbounded => "面が足りず、立体が閉じません",
            Error::Tangled => "立体の表面が、自分自身と交わるか触れています",
            Error::Open => "閉じた立体になりません",
        })
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;
