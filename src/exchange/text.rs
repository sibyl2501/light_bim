//! 文字：数の書き方と、OSに入っている日本語フォント。

use std::path::PathBuf;
use std::sync::OnceLock;

/// 小数点以下 N 桁の数。`format!("{:.N}")` と同じ文字になるが、数倍速い。
/// 図面や IFC には数百万個の座標を書くので、その時間が無視できない。
pub struct Fixed<const N: usize>(pub f64);

impl<const N: usize> std::fmt::Display for Fixed<N> {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let x = self.0 * 10f64.powi(N as i32);
        let r = x.round();
        // 掛け算の誤差で丸めの向きが変わりうる値（端数がほぼ 0.5）と、-0 になる値、大きすぎる値は、標準の処理に任せる
        if !(x.abs() < 1e13 && (x - r).abs() < 0.49) || r == 0.0 && x.is_sign_negative() {
            return write!(f, "{:.N$}", self.0);
        }
        // 下の桁から順に書く
        let (mut buf, mut at, mut v) = ([b'0'; 24], 24, r.abs() as u64);
        while v > 0 || 24 - at < N + 2 {
            at -= 1;
            if 24 - at == N + 1 {
                buf[at] = b'.';
                continue;
            }
            buf[at] = b'0' + (v % 10) as u8;
            v /= 10;
        }
        if r < 0.0 {
            at -= 1;
            buf[at] = b'-';
        }
        f.write_str(std::str::from_utf8(&buf[at..]).unwrap_or_default())
    }
}

/// 3桁ごとに区切った mm
pub fn number(v: f64) -> String {
    let s = format!("{:.0}", v.abs().round());
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if v.round() < 0.0 { format!("-{out}") } else { out }
}

/// OSに入っている日本語フォントを使う。太さは W3 か W6 のように指定する。
/// 約10MBあるので、読み込まずにファイルをそのまま割り当て、使う部分だけをメモリに置く。
fn system_font(weight: &str, others: &[&str]) -> Option<&'static [u8]> {
    let end = format!("{weight}.ttc");
    let mut files: Vec<PathBuf> = std::fs::read_dir("/System/Library/Fonts")
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('ヒ') && n.to_string_lossy().ends_with(&end)))
        .collect();
    files.extend(others.iter().map(PathBuf::from));
    files.into_iter().find_map(|f| {
        let file = std::fs::File::open(f).ok()?;
        // OSのフォントは、動作中に書き換えられることがない
        let map = unsafe { memmap2::Mmap::map(&file) }.ok()?;
        // Rust の文法：Box::leak は、値をわざと捨てずに残し、プログラムが終わるまで使える参照（&'static）にする。フォントは最後まで使うので、解放しなくてよい。
        Some(&**Box::leak(Box::new(map)))
    })
}

/// 標準の太さの日本語フォント。1度探した結果を使い回す。
pub fn japanese_font() -> Option<&'static [u8]> {
    // Rust の文法：OnceLock は、中身を1度だけ入れられる入れ物。get_or_init は、空なら計算して入れ、2回目からは入っている値を返す。
    static FONT: OnceLock<Option<&'static [u8]>> = OnceLock::new();
    *FONT.get_or_init(|| system_font("W3", &["C:/Windows/Fonts/YuGothM.ttc", "C:/Windows/Fonts/meiryo.ttc", "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc"]))
}

/// 太字の日本語フォント
pub fn bold_font() -> Option<&'static [u8]> {
    static FONT: OnceLock<Option<&'static [u8]>> = OnceLock::new();
    *FONT.get_or_init(|| system_font("W6", &["C:/Windows/Fonts/YuGothB.ttc", "C:/Windows/Fonts/meiryob.ttc", "/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc"]))
}

#[cfg(test)]
mod tests {
    use super::Fixed;

    #[test]
    fn fixed_writes_the_same_text_as_format() {
        let mut seed = 1u64;
        let check = |v: f64| {
            assert_eq!(Fixed::<3>(v).to_string(), format!("{v:.3}"), "{v:e}");
            assert_eq!(Fixed::<4>(v).to_string(), format!("{v:.4}"), "{v:e}");
            assert_eq!(Fixed::<6>(v).to_string(), format!("{v:.6}"), "{v:e}");
        };
        for v in [0.0, -0.0, 0.5, 1.0, 9.9995, 0.0005, 0.0015, 0.0025, 0.000_000_5, 1e-9, 999.999_999_9, 1e7, 1e12, 1e18, f64::MAX, f64::INFINITY] {
            check(v);
            check(-v);
        }
        for i in 0..300_000 {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            let v = (seed >> 11) as f64 / (1u64 << 53) as f64 - 0.5;
            check(v * 10f64.powi(i % 12 - 4));
            // 丸めの境目に近い値
            check(((v * 1e6).round() + 0.5) / 1e3);
        }
    }
}
