//! 図面をPDFに書き出す。文字は字形の輪郭として書くので、フォントのない環境でも同じに見える。
//! その代わり、PDFの中の文字は検索や選択ができない。

use crate::sheet::{Dash, Page, Prim};
use crate::text::Fixed;
use anyhow::{Context, Result};
use glam::DVec2;
use rayon::prelude::*;
use std::fmt::Write as _;
use std::io::Write;

/// 座標は小数点以下3桁で書く
fn num(v: f64) -> Fixed<3> {
    Fixed(v)
}

/// 1mm当たりのポイント
const PT: f64 = 72.0 / 25.4;

/// フォントの字形を、PDF の線の命令に直す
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

/// 1ページの内容を、PDFの描画の命令にする。長くなるので、少しずつ out へ書く。
fn content(page: &Page, face: &ttf_parser::Face, out: &mut impl Write) -> std::io::Result<()> {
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
    // PDF の命令：m 始点、l 直線、c 3次曲線、h 閉じる、S 線を引く、f 塗る、B 塗って線を引く、
    // w 線の太さ、d 破線、g 灰色の濃さ。f* と B* は、内側の輪郭を穴として抜く。
    for p in &page.prims {
        if s.len() >= 1 << 16 {
            out.write_all(s.as_bytes())?;
            s.clear();
        }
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
                // 円を、4本の3次曲線で近似する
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
    out.write_all(s.as_bytes())
}

/// 圧縮を済ませたページ
pub struct Packed {
    size: DVec2,
    data: Vec<u8>,
}

/// 1ページの内容を圧縮する。書き出しの中で最も時間がかかるので、数ページを同時に進めるとよい。
pub fn pack(page: &Page, font: &[u8]) -> Result<Packed> {
    let face = ttf_parser::Face::parse(font, 0).context("日本語フォントを読めない")?;
    let mut z = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::default());
    content(page, &face, &mut z)?;
    Ok(Packed { size: page.size, data: z.finish()? })
}

/// PDF を先頭から順に書く。各ページの内容の後に、項目の位置の一覧（xref）を付ける。
pub struct Writer<W: Write> {
    out: W,
    /// 書き終えたバイト数と、項目ごとの始まりの位置
    len: usize,
    offsets: Vec<usize>,
}

impl<W: Write> Writer<W> {
    /// count はページの数。先頭に書くページの一覧で使う。
    pub fn new(out: W, count: usize) -> std::io::Result<Self> {
        let mut w = Writer { out, len: 0, offsets: vec![] };
        w.put(b"%PDF-1.5\n%\xE2\xE3\xCF\xD3\n")?;
        // 1: 目録、2: ページの一覧、以降はページごとに (ページ, 内容)
        let kids: String = (0..count).map(|i| format!("{} 0 R ", 3 + i * 2)).collect();
        w.object(&[b"<< /Type /Catalog /Pages 2 0 R >>"])?;
        w.object(&[format!("<< /Type /Pages /Count {count} /Kids [{kids}] >>").as_bytes()])?;
        Ok(w)
    }

    fn put(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.len += bytes.len();
        self.out.write_all(bytes)
    }

    fn object(&mut self, parts: &[&[u8]]) -> std::io::Result<()> {
        self.offsets.push(self.len);
        self.put(format!("{} 0 obj\n", self.offsets.len()).as_bytes())?;
        parts.iter().try_for_each(|p| self.put(p))?;
        self.put(b"\nendobj\n")
    }

    /// 次のページを書く
    pub fn page(&mut self, page: &Packed) -> std::io::Result<()> {
        let (w, h) = (page.size.x * PT, page.size.y * PT);
        let content = self.offsets.len() + 2;
        self.object(&[format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w:.3} {h:.3}] /Resources << >> /Contents {content} 0 R >>").as_bytes()])?;
        self.object(&[format!("<< /Length {} /Filter /FlateDecode >>\nstream\n", page.data.len()).as_bytes(), &page.data, b"\nendstream"])
    }

    /// 項目の位置の一覧を書いて終える
    pub fn finish(mut self) -> std::io::Result<()> {
        let (start, size) = (self.len, self.offsets.len() + 1);
        let mut s = format!("xref\n0 {size}\n0000000000 65535 f \n");
        for o in &self.offsets {
            let _ = writeln!(s, "{o:010} 00000 n ");
        }
        let _ = write!(s, "trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n");
        self.put(s.as_bytes())?;
        self.out.flush()
    }
}

/// すべてのページを書く。圧縮はページごとに並列に進める。
pub fn write(pages: &[Page], font: &[u8], out: impl Write) -> Result<()> {
    let packed: Vec<Packed> = pages.par_iter().map(|p| pack(p, font)).collect::<Result<_>>()?;
    let mut w = Writer::new(out, pages.len())?;
    packed.iter().try_for_each(|p| w.page(p))?;
    Ok(w.finish()?)
}
