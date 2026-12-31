//! 太陽の位置と空の明るさ。

use glam::Vec3;
use std::f64::consts::PI;

/// 太陽の (高度, 方位)（度）。方位は北を0として東回り。時刻は中央標準時などの標準時で、
/// zone は協定世界時との差（時間）。大気による屈折は考えない。
pub fn position(latitude: f64, longitude: f64, zone: f64, day_of_year: f64, hour: f64) -> (f64, f64) {
    let (lat, rad) = (latitude.to_radians(), PI / 180.0);
    // 1年の角度による近似式（Spencer）
    let g = 2.0 * PI / 365.0 * (day_of_year - 1.0 + (hour - 12.0) / 24.0);
    // dec は赤緯（太陽が赤道面から南北に離れる角度、ラジアン）
    let dec = 0.006918 - 0.399912 * g.cos() + 0.070257 * g.sin() - 0.006758 * (2.0 * g).cos() + 0.000907 * (2.0 * g).sin()
        - 0.002697 * (3.0 * g).cos() + 0.00148 * (3.0 * g).sin();
    // 均時差（分）
    let eot = 229.18 * (0.000075 + 0.001868 * g.cos() - 0.032077 * g.sin() - 0.014615 * (2.0 * g).cos() - 0.040849 * (2.0 * g).sin());
    // solar は真太陽時（太陽が真南に来る時刻を12時とする）、h は時角（真南からの角度）
    let solar = hour + (longitude - zone * 15.0) / 15.0 + eot / 60.0;
    let h = (solar - 12.0) * 15.0 * rad;
    // 太陽の向きの、上、東、北の成分
    let up = lat.sin() * dec.sin() + lat.cos() * dec.cos() * h.cos();
    let east = -dec.cos() * h.sin();
    let north = lat.cos() * dec.sin() - lat.sin() * dec.cos() * h.cos();
    (up.clamp(-1.0, 1.0).asin().to_degrees(), east.atan2(north).to_degrees().rem_euclid(360.0))
}

/// 月日から、1月1日を1とする通し日数（平年）
pub fn day_of_year(month: u32, day: u32) -> f64 {
    const DAYS: [u32; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    (DAYS[(month.clamp(1, 12) - 1) as usize] + day) as f64
}

/// 建物の座標での太陽の向き。north は、建物の +y が真北から東へ傾いている角度（度）。
pub fn direction(altitude: f64, azimuth: f64, north: f64) -> Vec3 {
    let (a, b) = (altitude.to_radians(), (azimuth - north).to_radians());
    Vec3::new((a.cos() * b.sin()) as f32, (a.cos() * b.cos()) as f32, a.sin() as f32)
}

/// 空の明るさの表。縦が高度、横が太陽からの方位。
pub const SKY_W: usize = 128;
pub const SKY_H: usize = 64;

/// 大気での光の散乱を1回だけ考えて、空の各方向の明るさと、地上に達する太陽の明るさを求める。
/// 夕焼けや太陽の周りの明るさも、この計算だけで表せる。
pub fn sky(altitude: f64, haze: f64) -> (Vec<[f32; 4]>, [f32; 3]) {
    // 地球の半径、大気の厚さ（km）、空気分子とちりの散乱係数（1/km）
    const EARTH: f64 = 6360.0;
    const TOP: f64 = 6440.0;
    const RAY: [f64; 3] = [5.8e-3, 13.5e-3, 33.1e-3];
    // オゾンによる吸収。日没前後の空の青さに影響する。
    const OZONE: [f64; 3] = [0.65e-3, 1.88e-3, 0.085e-3];
    let mie = 4.0e-3 * haze.max(0.05);
    let a = altitude.to_radians();
    let sun = [a.cos(), 0.0, a.sin()];
    // 点 p から向き d へ進んで、半径 r の球に入るまでと、出るまでの距離。交わらなければ None。
    let exit = |p: [f64; 3], d: [f64; 3], r: f64| {
        let b = p[0] * d[0] + p[1] * d[1] + p[2] * d[2];
        let c = p[0] * p[0] + p[1] * p[1] + p[2] * p[2] - r * r;
        let q = b * b - c;
        (q >= 0.0).then(|| (-b - q.max(0.0).sqrt(), -b + q.max(0.0).sqrt()))
    };
    // 高さ h での密度（空気分子、ちり、オゾン）
    let density = |h: f64| [(-h / 8.0).exp(), (-h / 1.2).exp(), (1.0 - (h - 25.0).abs() / 15.0).max(0.0)];
    let at = |p: [f64; 3], d: [f64; 3], t: f64| [p[0] + d[0] * t, p[1] + d[1] * t, p[2] + d[2] * t];
    let height = |p: [f64; 3]| (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt() - EARTH;
    // 点 p から向き d へ大気の外まで進む間に、通り抜ける空気分子、ちり、オゾンの量
    let depth = |p: [f64; 3], d: [f64; 3], n: usize| -> Option<[f64; 3]> {
        if exit(p, d, EARTH).is_some_and(|h| h.0 > 0.0) {
            return None; // 地面に隠れる
        }
        let len = exit(p, d, TOP)?.1;
        let mut s = [0.0; 3];
        for i in 0..n {
            let q = density(height(at(p, d, (i as f64 + 0.5) / n as f64 * len)));
            for k in 0..3 { s[k] += q[k] * len / n as f64; }
        }
        Some(s)
    };
    // 量 s を通り抜けた後に残る光の割合（赤、緑、青）。青ほど空気分子に散らされやすい。
    let fade = |s: [f64; 3]| -> [f64; 3] { std::array::from_fn(|k| (-(RAY[k] * s[0] + mie * 1.1 * s[1] + OZONE[k] * s[2])).exp()) };
    let eye = [0.0, 0.0, EARTH + 0.05];
    let direct = depth(eye, sun, 40).map_or([0.0; 3], fade);
    let mut out = vec![[0f32; 4]; SKY_W * SKY_H];
    for y in 0..SKY_H {
        // 地平線の近くを細かくする
        let v = (y as f64 + 0.5) / SKY_H as f64;
        let alt = v * v * PI / 2.0;
        for x in 0..SKY_W {
            let az = (x as f64 + 0.5) / SKY_W as f64 * PI;
            let d = [alt.cos() * az.cos(), alt.cos() * az.sin(), alt.sin()];
            // mu は、視線と太陽の間の角度の cos。ray と dust は、その角度へ散らばる割合で、
            // 空気分子（レイリー散乱）はどの向きにもほぼ均等に、ちり（ミー散乱）は太陽の近くへ強く散らばる。
            let mu = d[0] * sun[0] + d[2] * sun[2];
            let ray = 3.0 / (16.0 * PI) * (1.0 + mu * mu);
            let g: f64 = 0.76;
            let dust = 3.0 / (8.0 * PI) * (1.0 - g * g) * (1.0 + mu * mu) / ((2.0 + g * g) * (1.0 + g * g - 2.0 * g * mu).powf(1.5));
            let len = exit(eye, d, TOP).map_or(0.0, |t| t.1);
            let (mut sum, mut seen) = ([0.0; 3], [0.0; 3]);
            let n = 24;
            for i in 0..n {
                // 空気の濃い手前ほど、間隔を細かくして足し合わせる
                let t = ((i as f64 + 0.5) / n as f64).powi(2) * len;
                let step = (((i + 1) as f64 / n as f64).powi(2) - (i as f64 / n as f64).powi(2)) * len;
                let p = at(eye, d, t);
                let q = density(height(p));
                for k in 0..3 { seen[k] += q[k] * step; }
                if let Some(s) = depth(p, sun, 10) {
                    let f = fade([seen[0] + s[0], seen[1] + s[1], seen[2] + s[2]]);
                    for k in 0..3 { sum[k] += f[k] * (RAY[k] * q[0] * ray + mie * q[1] * dust) * step; }
                }
            }
            // 2回以上の散乱と地面からの照り返しを数えていない分を、空からの照度の割合が
            // 実際の快晴に近くなる倍率で補う。日没後にも薄明かりを残す。
            let twilight = [0.0011, 0.0023, 0.0050].map(|v| v * ((altitude + 12.0) / 12.0).clamp(0.02, 1.0).powi(2) * (0.6 + 0.4 * d[2]));
            out[y * SKY_W + x] = [0, 1, 2].map(|k| ((sum[k] * 2.5 + twilight[k]) * SUN) as f32).into_iter().chain([0.0]).collect::<Vec<_>>().try_into().unwrap_or_default();
        }
    }
    (out, direct.map(|v| (v * SUN) as f32))
}

/// 大気の外での太陽の明るさ（相対値）。地上で日の当たる白い面が、およそ 1〜6 になる。
const SUN: f64 = 20.0;

/// 水平面の照度：(空から, 太陽から)
#[cfg(test)]
pub fn horizontal(altitude: f64, haze: f64) -> (f64, f64) {
    let (t, sun) = sky(altitude, haze);
    let y = |c: &[f32]| 0.2126 * c[0] as f64 + 0.7152 * c[1] as f64 + 0.0722 * c[2] as f64;
    let mut e = 0.0;
    for j in 0..SKY_H {
        let edge = |k: usize| (k as f64 / SKY_H as f64).powi(2) * PI / 2.0;
        let (a, b) = (edge(j), edge(j + 1));
        let weight = (b.sin().powi(2) - a.sin().powi(2)) / 2.0 * 2.0 * PI / SKY_W as f64;
        e += (0..SKY_W).map(|i| y(&t[j * SKY_W + i])).sum::<f64>() * weight;
    }
    (e, y(&sun) * altitude.to_radians().sin())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_known_positions() {
        // 東京（北緯35.68度、東経139.77度）。南中高度は 90 − 緯度 ± 23.4。
        let at = |m, d, h| position(35.68, 139.77, 9.0, day_of_year(m, d), h);
        let noon = |m, d| (0..240).map(|i| at(m, d, 10.0 + i as f64 / 60.0)).max_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
        for (m, d, want) in [(6, 21, 77.8), (12, 22, 30.9), (3, 21, 54.4)] {
            let (alt, az) = noon(m, d);
            assert!((alt - want).abs() < 0.5, "{m}/{d}: 高度 {alt}");
            assert!((az - 180.0).abs() < 1.0, "{m}/{d}: 方位 {az}");
        }
        // 春分は、ほぼ真東から昇り、6時ごろに地平線にある
        let (alt, az) = at(3, 21, 5.75);
        assert!(alt.abs() < 1.5 && (az - 90.0).abs() < 2.0, "{alt} {az}");
        // 冬至の朝は南東、夏至の夕方は北西
        assert!((100.0..140.0).contains(&at(12, 22, 8.0).1) && (285.0..305.0).contains(&at(6, 21, 18.5).1));
        let south = direction(30.0, 180.0, 0.0);
        assert!(south.y < -0.8 && south.x.abs() < 1e-6 && (south.z - 0.5).abs() < 1e-6);
    }

    #[test]
    fn sky_light_has_realistic_share() {
        // 快晴では、水平面の照度のうち空からの分は、太陽の高度が高いほど小さい（およそ1〜3割）
        for (alt, lo, hi) in [(60.0, 0.10, 0.25), (30.0, 0.14, 0.35), (10.0, 0.3, 0.8)] {
            let (s, d) = horizontal(alt, 1.0);
            println!("高度 {alt}: 空 {s:.2} 太陽 {d:.2} 割合 {:.3}", s / (s + d));
            assert!((lo..hi).contains(&(s / (s + d))), "高度 {alt}: {}", s / (s + d));
        }
    }

    #[test]
    fn sky_is_blue_at_noon_and_red_at_sunset() {
        let (noon, sun) = sky(60.0, 1.0);
        let zenith = noon[(SKY_H - 4) * SKY_W + 90];
        assert!(zenith[2] > zenith[0] * 1.8, "天頂が青くない: {zenith:?}");
        let (_, low) = sky(2.0, 1.0);
        assert!(low[0] > low[2] * 4.0, "夕日が赤くない: {low:?}");
        assert!(sun[1] > low[1] * 3.0);
        assert!(noon.iter().flatten().all(|v| v.is_finite() && *v >= 0.0));
        assert_eq!(sky(-10.0, 1.0).1, [0.0; 3]);
    }
}
