//! 図面をPDFに書き出す。文字は字形の輪郭として書くので、フォントのない環境でも同じに見える。
//! その代わり、PDFの中の文字は検索や選択ができない。

use crate::sheet::{Dash, Page, Prim};
use crate::text::Fixed;
use anyhow::{Context, Result};
use glam::DVec2;
use rayon::prelude::*;
use std::fmt::Write as _;
use std::io::Write as _;

/// 座標は小数点以下3桁で書く
fn num(v: f64) -> Fixed<3> {
    Fixed(v)
}

/// 1mm当たりのポイント
const PT: f64 = 72.0 / 25.4;

struct Glyph<'a> {
    out: &'a mut String,
    /// 字形の座標を紙の位置（ポイント）に直す
    map: &'a dyn Fn(f32, f32) -> DVec2,
    last: (f32, f32),
}

impl ttf_parser::OutlineBuilder for Glyph<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        let p = (self.map)(x, y);
        let _ = writeln!(self.out, "{} {} m", num(p.x), num(p.y));
        self.last = (x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let p = (self.map)(x, y);
        let _ = writeln!(self.out, "{} {} l", num(p.x), num(p.y));
        self.last = (x, y);
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        // 2次曲線を3次曲線に直す
        let (lx, ly) = self.last;
        let k = 2.0 / 3.0;
        self.curve_to(lx + (cx - lx) * k, ly + (cy - ly) * k, x + (cx - x) * k, y + (cy - y) * k, x, y);
    }
    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        let (a, b, p) = ((self.map)(ax, ay), (self.map)(bx, by), (self.map)(x, y));
        let _ = writeln!(self.out, "{} {} {} {} {} {} c", num(a.x), num(a.y), num(b.x), num(b.y), num(p.x), num(p.y));
        self.last = (x, y);
    }
    fn close(&mut self) {
        self.out.push_str("h\n");
    }
}

/// 1ページの内容を、PDFの描画の命令にする
fn content(page: &Page, face: &ttf_parser::Face) -> String {
    let mut s = String::from("1 J 1 j\n");
    let mut state = (f64::NAN, Dash::Solid);
    let stroke = |s: &mut String, width: f64, dash: Dash, state: &mut (f64, Dash)| {
        if state.0 != width {
            let _ = writeln!(s, "{} w", num(width * PT));
        }
        if state.1 != dash {
            s.push_str(match dash { Dash::Chain => "[17 3 1 3] 0 d\n", Dash::Dashed => "[7 4] 0 d\n", Dash::Solid => "[] 0 d\n" });
        }
        *state = (width, dash);
    };
    let em = face.units_per_em() as f64;
    for p in &page.prims {
        match p {
            Prim::Line { a, b, width, dash } => {
                stroke(&mut s, *width, *dash, &mut state);
                let (a, b) = (*a * PT, *b * PT);
                let _ = writeln!(s, "{} {} m {} {} l S", num(a.x), num(a.y), num(b.x), num(b.y));
            }
            Prim::Fill { rings, gray, width } => {
                let _ = writeln!(s, "{gray:.3} g");
                for r in rings {
                    for (i, q) in r.iter().enumerate() {
                        let _ = writeln!(s, "{} {} {}", num(q.x * PT), num(q.y * PT), if i == 0 { "m" } else { "l" });
                    }
                    s.push_str("h\n");
                }
                if *width > 0.0 {
                    stroke(&mut s, *width, Dash::Solid, &mut state);
                }
                s.push_str(if *width > 0.0 { "B*\n" } else { "f*\n" });
            }
            Prim::Circle { c, r, width } => {
                stroke(&mut s, *width, Dash::Solid, &mut state);
                let (c, r) = (*c * PT, r * PT);
                let k = r * 0.5523;
                let _ = writeln!(s, "1 g {} {} m", num(c.x + r), num(c.y));
                for (dx, dy) in [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)] {
                    let (d, n) = (DVec2::new(dx, dy), DVec2::new(-dy, dx));
                    let (a, b, q) = (c + d * r + n * k, c + n * r + d * k, c + n * r);
                    let _ = writeln!(s, "{} {} {} {} {} {} c", num(a.x), num(a.y), num(b.x), num(b.y), num(q.x), num(q.y));
                }
                s.push_str("h B\n");
            }
            Prim::Text { at, size, text, anchor, angle } => {
                let glyphs: Vec<_> = text.chars().map(|c| face.glyph_index(c).unwrap_or_default()).collect();
                let advance = |g| face.glyph_hor_advance(g).unwrap_or(0) as f64 / em * size;
                let total: f64 = glyphs.iter().map(|g| advance(*g)).sum();
                let turn = DVec2::from_angle(angle.to_radians());
                let mut x = -total * anchor;
                s.push_str("0 g\n");
                for g in glyphs {
                    // 文字の高さの中央が基準点に来るようにする
                    let map = |gx: f32, gy: f32| {
                        let q = DVec2::new(x + gx as f64 / em * size, (gy as f64 / em - 0.36) * size);
                        (*at + turn.rotate(q)) * PT
                    };
                    let mut glyph = Glyph { out: &mut s, map: &map, last: (0.0, 0.0) };
                    if face.outline_glyph(g, &mut glyph).is_some() {
                        s.push_str("f\n");
                    }
                    x += advance(g);
                }
            }
        }
    }
    s
}

/// PDF全体。各ページの内容の後に、項目の位置の一覧（xref）を付ける。
pub fn write(pages: &[Page], font: &[u8]) -> Result<Vec<u8>> {
    let face = ttf_parser::Face::parse(font, 0).context("日本語フォントを読めない")?;
    let mut out: Vec<u8> = b"%PDF-1.5\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = vec![];
    let mut object = |out: &mut Vec<u8>, body: &[u8]| {
        offsets.push(out.len());
        let _ = write!(out, "{} 0 obj\n", offsets.len());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    };
    // 1: 目録、2: ページの一覧、以降はページごとに (ページ, 内容)
    let kids: String = (0..pages.len()).map(|i| format!("{} 0 R ", 3 + i * 2)).collect();
    object(&mut out, b"<< /Type /Catalog /Pages 2 0 R >>");
    object(&mut out, format!("<< /Type /Pages /Count {} /Kids [{kids}] >>", pages.len()).as_bytes());
    // 文字にする処理と圧縮に時間がかかるので、ページごとに並列に進める
    let streams = pages.par_iter().map(|p| {
        let mut z = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::default());
        z.write_all(content(p, &face).as_bytes())?;
        z.finish()
    });
    let streams: Vec<Vec<u8>> = streams.collect::<std::io::Result<_>>()?;
    for (i, (p, data)) in pages.iter().zip(streams).enumerate() {
        let (w, h) = (p.size.x * PT, p.size.y * PT);
        object(
            &mut out,
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w:.3} {h:.3}] /Resources << >> /Contents {} 0 R >>", 4 + i * 2).as_bytes(),
        );
        let mut body = format!("<< /Length {} /Filter /FlateDecode >>\nstream\n", data.len()).into_bytes();
        body.extend(data);
        body.extend(b"\nendstream");
        object(&mut out, &body);
    }
    let start = out.len();
    write!(out, "xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1)?;
    for o in &offsets {
        write!(out, "{o:010} 00000 n \n")?;
    }
    write!(out, "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n", offsets.len() + 1)?;
    Ok(out)
}
