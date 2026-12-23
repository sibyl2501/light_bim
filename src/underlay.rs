//! 下図の読み込み：画像、PDF、DXF。

use crate::asset::{Asset, Content, Picture};
use anyhow::{Context, Result, bail};
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_interpret::font::FontQuery;
use hayro::hayro_syntax::Pdf;
use hayro::{RenderSettings, render_pdf};
use std::path::Path;
use std::sync::Arc;

/// 画像の長い辺の画素数。これより大きい画像は縮める。
const LIMIT: f32 = 3500.0;

/// 読み込んだ下図と、置くときの初めの値
pub struct Loaded {
    pub asset: Asset,
    /// 素材の長さ1あたりの mm
    pub scale: f64,
    /// 素材の原点を置く位置
    pub at: [f64; 2],
    /// 隠しておくレイヤー
    pub off: Vec<u16>,
    /// 実際の大きさが分かっているか
    pub sized: bool,
}

fn extension(path: &Path) -> String {
    path.extension().map_or(String::new(), |e| e.to_string_lossy().to_lowercase())
}

/// PDF のページ数。ほかの形式では 1。
pub fn pages(path: &Path) -> Result<usize> {
    if extension(path) != "pdf" {
        return Ok(1);
    }
    Ok(open_pdf(path)?.pages().len())
}

fn open_pdf(path: &Path) -> Result<Pdf> {
    let bytes = std::fs::read(path).with_context(|| format!("{} を読めない", path.display()))?;
    Pdf::new(bytes).map_err(|_| anyhow::anyhow!("PDFとして読めない（パスワードが付いているか、壊れている）"))
}

/// paper は、紙の図面の縮尺の分母（1/100 なら 100）。DXF と写真では使わない。
pub fn load(path: &Path, page: usize, paper: f64) -> Result<Loaded> {
    let name = path.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
    let picture = |p: Picture, scale: f64, sized: bool| Loaded {
        asset: Asset { name: name.clone(), content: Content::Picture(p.into()) }, scale, at: [0.0; 2], off: vec![], sized,
    };
    match extension(path).as_str() {
        "dxf" => {
            let bytes = std::fs::read(path).with_context(|| format!("{} を読めない", path.display()))?;
            let (lines, off) = crate::dxf::read(&bytes)?;
            let o = lines.origin;
            // 遠く離れた座標で描かれた図面は、左下を原点に寄せる
            let at = if o[0].abs().max(o[1].abs()) < 1e6 { o } else { [0.0; 2] };
            Ok(Loaded { asset: Asset { name, content: Content::Lines(lines.into()) }, scale: 1.0, at, off, sized: true })
        }
        "dwg" => bail!("DWGは読めない。CADソフトでDXFに保存し直してから読み込んでください"),
        "pdf" => {
            let pdf = open_pdf(path)?;
            let (w, h) = pdf.pages().get(page).context("そのページはない")?.render_dimensions();
            let k = LIMIT / w.max(h).max(1.0);
            let font: Option<Arc<&'static [u8]>> = crate::app::japanese_font().map(Arc::new);
            let settings = InterpreterSettings {
                // 埋め込まれていない日本語の文字は、端末のフォントで描く
                font_resolver: Arc::new(move |q| match q {
                    FontQuery::Fallback(f) if f.character_collection.is_some() && font.is_some() => font.clone().map(|f| (f as _, 0)),
                    FontQuery::Fallback(f) => Some(f.pick_standard_font().get_font_data()),
                    FontQuery::Standard(s) => Some(s.get_font_data()),
                }),
                ..Default::default()
            };
            let map = render_pdf(&pdf, k, settings, &RenderSettings::default(), Some(page..=page)).and_then(|mut v| v.pop()).context("PDFを描けない")?;
            let rgba: Vec<u8> = map.data_as_u8_slice().to_vec();
            let p = Picture::new(map.width() as u32, map.height() as u32, &rgba);
            Ok(picture(p, 25.4 / 72.0 / k as f64 * paper, true))
        }
        _ => {
            let image = image::ImageReader::open(path)?.with_guessed_format()?.decode().context("画像として読めない（PNG、JPEG、BMP、WebP、PDF、DXFに対応）")?;
            let long = image.width().max(image.height()) as f32;
            let image = if long > LIMIT { image.resize(LIMIT as u32, LIMIT as u32, image::imageops::FilterType::Triangle) } else { image };
            let rgba = image.to_rgba8();
            // 大きさが分からないので、幅を20mとしておき、後で縮尺を合わせてもらう
            Ok(picture(Picture::new(rgba.width(), rgba.height(), &rgba), 20_000.0 / rgba.width() as f64, false))
        }
    }
}

/// 紙の白を透明にした画素。白い紙に重ねれば元の色に戻る。赤・緑・青は不透明度を掛けた値。
pub fn ink(rgba: &[u8]) -> Vec<[u8; 4]> {
    rgba.chunks_exact(4)
        .map(|p| {
            let on_white = |c: u8| (c as u32 * p[3] as u32 / 255 + 255 - p[3] as u32) as u8;
            let c = [on_white(p[0]), on_white(p[1]), on_white(p[2])];
            let low = c[0].min(c[1]).min(c[2]);
            [c[0] - low, c[1] - low, c[2] - low, 255 - low]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn white_paper_becomes_clear_and_colors_are_kept() {
        let v = ink(&[255, 255, 255, 255, 0, 0, 0, 255, 200, 50, 50, 255, 0, 0, 0, 0]);
        assert_eq!(v, [[0, 0, 0, 0], [0, 0, 0, 255], [150, 0, 0, 205], [0, 0, 0, 0]]);
    }

    #[test]
    fn own_pdf_is_read_at_full_size() {
        use crate::sheet::{Dash, Page, Prim};
        use glam::DVec2;
        let Some(font) = crate::app::japanese_font() else { return };
        // A3 の紙の、左下から (100, 50) mm の位置に、100mm の太い線を引く
        let line = Prim::Line { a: DVec2::new(100.0, 50.0), b: DVec2::new(200.0, 50.0), width: 2.0, dash: Dash::Solid };
        let page = Page { size: DVec2::new(420.0, 297.0), title: "試験".into(), scale: 100.0, prims: vec![line], shift: DVec2::ZERO, layers: vec![] };
        let path = std::env::temp_dir().join(format!("light-bim-underlay-{}.pdf", std::process::id()));
        std::fs::write(&path, crate::pdf::write(&[page], &font).unwrap()).unwrap();
        assert_eq!(pages(&path).unwrap(), 1);
        let l = load(&path, 0, 100.0).unwrap();
        let Content::Picture(p) = &l.asset.content else { panic!() };
        // 縮尺 1/100 なので、紙の幅は 42m になる
        assert!((p.w as f64 * l.scale - 42_000.0).abs() < 30.0, "{}", p.w as f64 * l.scale);
        let dark = |x: f64, y: f64| {
            let (px, py) = ((x / l.scale) as usize, p.h as usize - 1 - (y / l.scale) as usize);
            ink(&p.rgba())[py * p.w as usize + px][3] > 200
        };
        assert!(dark(15_000.0, 5000.0) && !dark(15_000.0, 6000.0) && !dark(21_000.0, 5000.0));
        let _ = std::fs::remove_file(path);
    }
}
