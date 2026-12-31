//! 画像を展開しておく時間と、色の成分の詰め方を変えて、メモリの使用量を比べる試験。レンダリングの処理とは独立している。
//! 条件ごとに別のプロセスで実行する。前提と結果は docs/texture-memory.md にある。

use anyhow::{Result, ensure};
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use rayon::prelude::*;
use std::io::Cursor;
use std::time::Instant;

/// 画像の用途
#[derive(Clone, Copy)]
enum Map {
    /// 色と透明度
    Color,
    /// 凹凸を表す、面の向き
    Normal,
    /// 粗さと金属度
    Gloss,
}

/// 用途ごとに、残す成分の番号（赤、緑、青、透明度の順）
fn channels(map: Map) -> &'static [usize] {
    let channels: &[usize] = match map {
        Map::Color => &[0, 1, 2, 3],
        Map::Normal => &[0, 1, 2],
        Map::Gloss => &[1, 2],
    };
    channels
}

/// 試験用の PNG を作る。切り抜き、なだらかな変化、境目を含み、seed ごとに内容が違う。
/// バイトが保たれるかを調べるためのもので、実際の素材の画質を調べるものではない。
fn make(map: Map, seed: u32) -> Result<Vec<u8>> {
    let n = if matches!(map, Map::Gloss) {
        1024
    } else {
        2048
    };
    let image = RgbaImage::from_fn(n, n, |x, y| {
        let a = (x / 8 + seed * 13) as u8;
        let b = (y / 8 + seed * 17) as u8;
        Rgba(match map {
            Map::Color => [a, b, a ^ b, if a % 17 == 0 { 0 } else { 255 }],
            Map::Normal => [96 + a / 4, 96 + b / 4, 250, 255],
            Map::Gloss => [28, a, b, 255],
        })
    });
    let mut data = Cursor::new(Vec::new());
    image.write_to(&mut data, ImageFormat::Png)?;
    Ok(data.into_inner())
}

/// 残す成分だけを、画像1枚につき1本の u32 の並びに詰める。余白を入れるのは末尾だけなので、
/// 3つの成分が2つの u32 にまたがる画素では、GPU は隣り合う2つを読むことになる。
fn pack(pixels: &[u8], keep: &[usize]) -> Vec<u32> {
    let mut words = vec![0; (pixels.len() / 4 * keep.len()).div_ceil(4)];
    for (i, px) in pixels.chunks_exact(4).enumerate() {
        for (c, &k) in keep.iter().enumerate() {
            let j = i * keep.len() + c;
            words[j / 4] |= (px[k] as u32) << (8 * (j % 4));
        }
    }
    words
}

/// 詰めた並びから成分を取り出し、元の画素と1つずつ比べる
fn check(pixels: &[u8], keep: &[usize], words: &[u32]) -> Result<()> {
    for (i, px) in pixels.chunks_exact(4).enumerate() {
        for (c, &k) in keep.iter().enumerate() {
            let j = i * keep.len() + c;
            ensure!(
                (words[j / 4] >> (8 * (j % 4))) as u8 == px[k],
                "texel {i} channel {k}"
            );
        }
    }
    Ok(())
}

/// PNG を画素に戻す
fn decode(bytes: &[u8]) -> Result<DynamicImage> {
    Ok(image::load_from_memory_with_format(
        bytes,
        ImageFormat::Png,
    )?)
}

fn main() -> Result<()> {
    // 1. 条件を読む。batch は、同時に展開しておく画像の枚数
    let args: Vec<_> = std::env::args().collect();
    let mode = args.get(1).map(String::as_str).unwrap_or("one");
    let sets = args.get(2).map_or(Ok(4), |s| s.parse::<u32>())?;
    ensure!((1..=8).contains(&sets), "sets: 1..8");
    let batch = match mode {
        "all" => sets as usize * 3,
        "two" => 2,
        "one" | "packed" => 1,
        _ => anyhow::bail!("usage: texture_probe [all|two|one|packed] [sets]"),
    };
    // 2. 1組3枚（色、面の向き、粗さと金属度）の画像を作る
    let mut images = Vec::new();
    for i in 0..sets {
        for map in [Map::Color, Map::Normal, Map::Gloss] {
            images.push((map, make(map, i)?));
        }
    }
    // 3. batch 枚ずつ展開し、同時に持っていたバイト数の最大（peak）と、GPU へ送る量（payload）を数える
    let start = Instant::now();
    let (mut peak, mut payload, mut sum) = (0, 0, 0u64);
    for chunk in images.chunks(batch) {
        let decoded = chunk
            .par_iter()
            .map(|(map, data)| Ok((*map, decode(data)?.to_rgba8().into_raw())))
            .collect::<Result<Vec<_>>>()?;
        let held = decoded.iter().map(|(_, rgba)| rgba.len()).sum::<usize>();
        peak = peak.max(held);
        for (map, rgba) in &decoded {
            if mode == "packed" && !matches!(map, Map::Color) {
                let words = pack(rgba, channels(*map));
                check(rgba, channels(*map), &words)?;
                peak = peak.max(held + words.len() * 4);
                payload += words.len() * 4;
            } else {
                payload += rgba.len();
            }
            sum += rgba.iter().map(|&v| v as u64).sum::<u64>();
        }
    }
    println!(
        "mode={mode} sets={sets} peak_live_bytes={peak} payload_bytes={payload} sum={sum} time_ms={}",
        start.elapsed().as_millis()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn odd_and_even_counts_round_trip() {
        for n in 1..=17 {
            let bytes: Vec<_> = (0..n * 4).map(|i| (i * 43 + 11) as u8).collect();
            for map in [Map::Color, Map::Normal, Map::Gloss] {
                let keep = channels(map);
                let words = pack(&bytes, keep);
                assert_eq!(words.len(), (n * keep.len()).div_ceil(4));
                check(&bytes, keep, &words).unwrap();
            }
        }
    }
}
