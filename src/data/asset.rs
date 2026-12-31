//! 取り込んだ画像・線・立体。容量が大きいので、部材や下図からは番号で参照し、
//! 位置や向きを変えても中身を履歴に書き直さないようにする。
//!
//! 後半は、下図にする画像、PDF、DXF の読み込み。

use anyhow::{Context, Result, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use glam::Vec3;
use hayro::{RenderSettings, render_pdf};
use hayro::hayro_interpret::font::FontQuery;
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::{Arc, LazyLock, RwLock, Weak};

/// 三角形の集まり。原点は外接直方体の中心、長さは m。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shape3 {
    pub pos: Vec<[f32; 3]>,
    pub idx: Vec<u32>,
    /// 頂点ごとの素材（geometry.rs の番号）。空ならすべて部材の色。
    pub mat: Vec<u8>,
    /// 頂点ごとの、画像の上での位置。画像を使わない立体では空。
    pub uv: Vec<[f32; 2]>,
    /// 頂点ごとの色（赤、緑、青、不透明度を8ビットずつ）。画面では、画像の代わりにこれを使う。
    pub tone: Vec<u32>,
    /// 頂点ごとの面の向き（render::pack_normal の形）。空なら面から求める。
    pub normal: Vec<u32>,
    /// 画面と図面で使う、粗い形
    pub coarse: Option<Arc<Shape3>>,
    pub(crate) stamp: Stamp,
    pub(crate) blocks: Blocks,
    pub(crate) loose: Loose,
}

/// 求めた番号を保存しておく欄。複製した立体は中身を変えることがあるので、引き継がない。
#[derive(Debug, Default)]
pub(crate) struct Stamp(std::sync::OnceLock<u64>);

impl Clone for Stamp {
    fn clone(&self) -> Self {
        Stamp::default()
    }
}

impl PartialEq for Stamp {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// 続いて並ぶ三角形を BLOCK 枚ずつ囲む箱（最小、最大）。初めて指されたときに求める。
/// 取り込んだ立体では隣り合う三角形が近い番号になることが多いので、並べ替えなくても、離れた三角形をまとめて除ける。
#[derive(Debug, Default)]
pub(crate) struct Blocks(std::sync::OnceLock<Vec<(Vec3, Vec3)>>);

/// 1つの箱に入れる三角形の数
pub(crate) const BLOCK: usize = 64;

impl Clone for Blocks {
    fn clone(&self) -> Self {
        Blocks::default()
    }
}

impl PartialEq for Blocks {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// Shape3::is_loose の結果を保存しておく欄
#[derive(Debug, Default)]
pub(crate) struct Loose(std::sync::OnceLock<bool>);

impl Clone for Loose {
    fn clone(&self) -> Self {
        Loose::default()
    }
}

impl PartialEq for Loose {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// これより縦横とも広い立体（m）は、いくつもの建物や部品をまとめたものとみなす
const WIDE: f32 = 90.0;

/// 立体に貼る画像。JPEG や PNG に圧縮したまま持ち、レンダリングのときだけ画素に戻す。
#[derive(Clone, Debug, PartialEq)]
pub struct Texture {
    bytes: Vec<u8>,
    /// 長い辺の画素数の上限
    most: u32,
}

impl Texture {
    /// 画像ファイルの中身から作る。長い辺が most 画素を超える画像は、縮めてから持つ。
    pub fn new(bytes: &[u8], most: u32) -> Result<Texture> {
        let size = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?.into_dimensions().context("画像として読めない")?;
        anyhow::ensure!(size.0 > 0 && size.1 > 0 && size.0.max(size.1) <= 16_384, "画像が大きすぎる");
        if size.0.max(size.1) <= most {
            return Ok(Texture { bytes: bytes.to_vec(), most });
        }
        // 大きな画像は、使う大きさに縮めて持つ。使うたびに元の画像を開くと、一時的に多くのメモリを使う。
        let (w, h, px) = Texture { bytes: bytes.to_vec(), most }.pixels(most)?;
        let mut out = std::io::Cursor::new(vec![]);
        let rgba = image::RgbaImage::from_raw(w, h, px).context("画像を縮められない")?;
        if rgba.pixels().all(|p| p[3] == 255) {
            let rgb = image::DynamicImage::ImageRgba8(rgba).to_rgb8();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 93).encode_image(&rgb)?;
        } else {
            rgba.write_to(&mut out, image::ImageFormat::Png)?;
        }
        Ok(Texture { bytes: out.into_inner(), most })
    }
    /// 白い1画素
    pub fn blank() -> Texture {
        Texture { bytes: vec![], most: 1 }
    }
    /// 長い辺を most 画素以下にした、(幅, 高さ, 赤・緑・青・不透明度の並び)
    pub fn pixels(&self, most: u32) -> Result<(u32, u32, Vec<u8>)> {
        let i = image::ImageReader::new(std::io::Cursor::new(&self.bytes)).with_guessed_format()?.decode()?;
        let most = most.min(self.most);
        let i = if i.width().max(i.height()) > most { i.resize(most, most, image::imageops::FilterType::Triangle) } else { i }.to_rgba8();
        Ok((i.width(), i.height(), i.into_raw()))
    }
    /// レンダリングで使う大きさの画素
    pub fn full(&self) -> Result<(u32, u32, Vec<u8>)> {
        self.pixels(self.most)
    }
}

/// 画像。rgba は圧縮したまま持ち、表示するときだけ戻す。
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub w: u32,
    pub h: u32,
    packed: Vec<u8>,
}

/// 図面から読んだ線と文字。長さは mm で、origin からの差で持つ。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Lines {
    pub origin: [f64; 2],
    pub layers: Vec<String>,
    /// (レイヤーの番号, 折れ線の点)
    pub paths: Vec<(u16, Vec<[f32; 2]>)>,
    pub texts: Vec<Label>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Label {
    pub layer: u16,
    pub at: [f32; 2],
    pub size: f32,
    /// 度
    pub angle: f32,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Shape(Arc<Shape3>),
    Picture(Arc<Picture>),
    Lines(Arc<Lines>),
    /// 部材ごとの、IFC に入っていた情報
    Facts(Arc<Facts>),
    Texture(Arc<Texture>),
}

/// 見出しと、名前と値の並び
pub type Fact = (String, Vec<(String, String)>);

/// 部材ごとの、IFC に入っていた情報。部材を選んだときだけ読むので、512個ずつ圧縮したまま持つ。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    /// (含まれる最初の部材の番号, 圧縮した内容)
    parts: Vec<(u32, Vec<u8>)>,
}

impl Facts {
    /// list は番号の小さい順に並べておく
    pub fn new(list: &[(u32, Vec<&Fact>)]) -> Facts {
        use rayon::prelude::*;
        Facts { parts: list.par_chunks(512).map(|c| (c[0].0, pack(&serde_json::to_vec(c).unwrap_or_default()))).collect() }
    }
    pub fn of(&self, id: u32) -> Vec<Fact> {
        let k = self.parts.partition_point(|p| p.0 <= id);
        let Some((_, z)) = k.checked_sub(1).map(|k| &self.parts[k]) else { return vec![] };
        let list: Vec<(u32, Vec<Fact>)> = unpack(z).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        list.into_iter().find(|l| l.0 == id).map_or(vec![], |l| l.1)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Asset {
    pub name: String,
    pub content: Content,
}

fn pack(v: &[u8]) -> Vec<u8> {
    let mut z = ZlibEncoder::new(vec![], Compression::fast());
    // メモリへの書き込みは失敗しない
    let _ = z.write_all(v);
    z.finish().unwrap_or_default()
}

fn unpack(v: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut out = vec![];
    ZlibDecoder::new(v).read_to_end(&mut out)?;
    Ok(out)
}

impl Picture {
    pub fn new(w: u32, h: u32, rgba: &[u8]) -> Picture {
        assert_eq!(rgba.len(), w as usize * h as usize * 4);
        Picture { w, h, packed: pack(rgba) }
    }
    pub fn rgba(&self) -> Vec<u8> {
        let mut v = unpack(&self.packed).unwrap_or_default();
        v.resize(self.w as usize * self.h as usize * 4, 255);
        v
    }
}

impl Shape3 {
    /// 外接直方体で代用すると、元の形と大きく違って見えるか。
    /// 直方体の3組の面のうち2組以上を、半分ほど覆っていれば、似ているとみなす。
    pub(crate) fn is_loose(&self) -> bool {
        *self.loose.0.get_or_init(|| {
            let at = |i: u32| Vec3::from(self.pos[i as usize]);
            let (lo, hi) = self.pos.iter().fold((Vec3::MAX, Vec3::MIN), |(l, h), p| (l.min((*p).into()), h.max((*p).into())));
            let size = (hi - lo).max(Vec3::splat(1e-3));
            let face = Vec3::new(size.y * size.z, size.z * size.x, size.x * size.y);
            // 向きごとの、三角形を正面から見た面積の合計。閉じた直方体では、面の面積の2倍になる。
            let seen = self.idx.chunks_exact(3).map(|t| ((at(t[1]) - at(t[0])).cross(at(t[2]) - at(t[0])) / 2.0).abs()).sum::<Vec3>() / face / 2.0;
            let thin = size.min_element() * 20.0 < size.max_element();
            if thin {
                // 板や棒：いちばん広い面を覆っているか。高低差のある広い地面は、箱にすると低い建物を覆う。
                let k = (0..3).max_by(|a, b| face[*a].total_cmp(&face[*b])).unwrap_or(0);
                return seen[k] < 0.25 || size.x.min(size.y) > WIDE && size.z > 0.5;
            }
            size.x.min(size.y) > WIDE || seen.to_array().iter().filter(|v| **v >= 0.45).count() < 2
        })
    }

    /// 保存するときのバイトの並び。頂点・番号・素材の数、それぞれの中身の順。読むのは parse。
    pub(crate) fn bytes(&self) -> Vec<u8> {
        let mut v = vec![];
        for n in [self.pos.len(), self.idx.len(), self.mat.len()] {
            v.extend((n as u32).to_le_bytes());
        }
        v.extend_from_slice(bytemuck::cast_slice(&self.pos));
        v.extend_from_slice(bytemuck::cast_slice(&self.idx));
        v.extend_from_slice(&self.mat);
        // 画像を使う立体だけ、続きを書く。画像のない立体は、前のバージョンと同じ並びになる。
        if !(self.uv.is_empty() && self.tone.is_empty() && self.normal.is_empty() && self.coarse.is_none()) {
            let coarse = self.coarse.as_ref().map_or(vec![], |c| c.bytes());
            for n in [self.uv.len(), self.tone.len(), self.normal.len(), coarse.len()] {
                v.extend((n as u32).to_le_bytes());
            }
            v.extend_from_slice(bytemuck::cast_slice(&self.uv));
            v.extend_from_slice(bytemuck::cast_slice(&self.tone));
            v.extend_from_slice(bytemuck::cast_slice(&self.normal));
            v.extend(coarse);
        }
        v
    }

    /// pack する前のバイト列から立体を読む。長さが合わなければ None。
    pub(crate) fn parse(v: &[u8]) -> Option<Shape3> {
        let mut at = 0usize;
        let mut take = |n: usize| {
            let b = v.get(at..at.checked_add(n)?)?;
            at += n;
            Some(b)
        };
        let words = |b: &[u8]| b.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect::<Vec<u32>>();
        let real = |b: &[u8]| words(b).into_iter().map(f32::from_bits).collect::<Vec<f32>>();
        let n = words(take(12)?);
        let (p, i, m) = (n[0] as usize, n[1] as usize, n[2] as usize);
        let pos = real(take(p.checked_mul(12)?)?).chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect();
        let idx = words(take(i.checked_mul(4)?)?);
        let mat = take(m)?.to_vec();
        if idx.iter().any(|k| *k as usize >= p) {
            return None;
        }
        let mut s = Shape3 { pos, idx, mat, ..Default::default() };
        if let Some(n) = take(16).map(words) {
            let [a, b, c, d] = [n[0], n[1], n[2], n[3]].map(|n| n as usize);
            if [a, b, c].iter().any(|n| *n != 0 && *n != p) {
                return None;
            }
            s.uv = real(take(a * 8)?).chunks_exact(2).map(|c| [c[0], c[1]]).collect();
            s.tone = words(take(b * 4)?);
            s.normal = words(take(c * 4)?);
            s.coarse = if d > 0 { Some(Arc::new(Shape3::parse(take(d)?)?)) } else { None };
        }
        (at == v.len()).then_some(s)
    }

    /// 三角形を BLOCK 枚ずつ囲む箱。中の三角形を調べる前に、光線が届かないものを除くのに使う。
    pub(crate) fn blocks(&self) -> &[(Vec3, Vec3)] {
        self.blocks.0.get_or_init(|| {
            self.idx
                .chunks(BLOCK * 3)
                .map(|t| t.iter().map(|k| Vec3::from(self.pos[*k as usize])).fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(p), b.max(p))))
                .collect()
        })
    }

    /// 内容から決まる番号。同じ形なら同じ値になる。
    pub fn key(&self) -> u64 {
        *self.stamp.0.get_or_init(|| {
            use std::hash::{DefaultHasher, Hasher};
            let mut h = DefaultHasher::new();
            h.write(&self.bytes());
            h.finish()
        })
    }
    pub fn half(&self) -> Vec3 {
        self.pos.iter().fold(Vec3::splat(1e-4), |a, p| a.max(Vec3::from(*p).abs()))
    }
}

/// 建物のファイルには「種類,大きさ:中身を base64 にした文字」という書式で書く
impl Serialize for Content {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let text = |tag: &str, v: &[u8]| format!("{tag}:{}", STANDARD.encode(v));
        s.serialize_str(&match self {
            Content::Shape(m) => text("shape", &pack(&m.bytes())),
            Content::Picture(p) => text(&format!("picture,{},{}", p.w, p.h), &p.packed),
            Content::Lines(l) => text("lines", &pack(&serde_json::to_vec(l.as_ref()).map_err(serde::ser::Error::custom)?)),
            Content::Texture(t) => format!("texture,{}:{}", t.most, STANDARD.encode(&t.bytes)),
            Content::Facts(f) => {
                let list = f.parts.iter().map(|(n, z)| format!("{n},{}", STANDARD.encode(z))).collect::<Vec<_>>();
                format!("facts:{}", list.join(";"))
            }
        })
    }
}

impl<'de> Deserialize<'de> for Content {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        let bad = || D::Error::custom("素材を読めない");
        let (tag, body) = s.split_once(':').ok_or_else(bad)?;
        if tag == "facts" {
            let parts = body.split(';').filter(|p| !p.is_empty()).map(|p| p.split_once(',').and_then(|(n, z)| Some((n.parse().ok()?, STANDARD.decode(z).ok()?))));
            return Ok(Content::Facts(Arc::new(Facts { parts: parts.collect::<Option<_>>().ok_or_else(bad)? })));
        }
        let body = STANDARD.decode(body).map_err(D::Error::custom)?;
        let raw = || unpack(&body).map_err(D::Error::custom);
        Ok(match tag.split(',').collect::<Vec<_>>()[..] {
            ["shape"] => Content::Shape(Arc::new(Shape3::parse(&raw()?).ok_or_else(bad)?)),
            ["texture", most] => Content::Texture(Arc::new(Texture { most: most.parse().map_err(D::Error::custom)?, bytes: body })),
            ["lines"] => Content::Lines(Arc::new(serde_json::from_slice(&raw()?).map_err(D::Error::custom)?)),
            ["picture", w, h] => {
                let (w, h) = (w.parse().map_err(D::Error::custom)?, h.parse().map_err(D::Error::custom)?);
                Content::Picture(Arc::new(Picture { w, h, packed: body }))
            }
            _ => return Err(bad()),
        })
    }
}

/// 立体を番号から引く表。形状は別のスレッドで番号だけから作るので、ここに登録しておく。
/// 建物を閉じたら消えるように、弱い参照（Weak）だけを持つ。同じ形を持つ建物を2つ開くことがあるので、番号ごとにすべての参照を記録する。
static SHAPES: LazyLock<RwLock<HashMap<u64, Vec<Weak<Shape3>>>>> = LazyLock::new(Default::default);

impl Asset {
    /// 建物に加わったときに呼ぶ
    pub fn register(&self) {
        if let Content::Shape(m) = &self.content {
            let mut all = SHAPES.write().unwrap();
            all.retain(|_, l| {
                l.retain(|w| w.strong_count() > 0);
                !l.is_empty()
            });
            let list = all.entry(m.key()).or_default();
            if !list.iter().any(|w| std::ptr::eq(w.as_ptr(), Arc::as_ptr(m))) {
                list.push(Arc::downgrade(m));
            }
        }
    }
}

/// 番号を、誤差なく f32 に入る16ビットずつに分ける
pub fn split_key(k: u64) -> [f32; 4] {
    std::array::from_fn(|i| (k >> (i * 16) & 0xFFFF) as f32)
}

pub fn find(p: &[f32]) -> Option<Arc<Shape3>> {
    let k = (0..4).fold(0u64, |a, i| a | (p[i] as u64) << (i * 16));
    SHAPES.read().unwrap().get(&k)?.iter().find_map(Weak::upgrade)
}

// ---- 下図の読み込み ----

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
            let font: Option<Arc<&'static [u8]>> = crate::text::japanese_font().map(Arc::new);
            let settings = InterpreterSettings {
                // 埋め込まれていない日本語の文字は、この Mac のフォントで描く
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

    /// 中心と、寸法の半分で表した箱をまとめた立体
    fn boxes(list: &[([f32; 3], [f32; 3])]) -> Shape3 {
        let mut s = Shape3::default();
        for (c, h) in list {
            let n = s.pos.len() as u32;
            s.pos.extend((0..8).map(|k| std::array::from_fn::<f32, 3, _>(|i| c[i] + if k >> i & 1 == 1 { h[i] } else { -h[i] })));
            for q in [[0, 1, 3, 2], [4, 5, 7, 6], [0, 1, 5, 4], [2, 3, 7, 6], [0, 2, 6, 4], [1, 3, 7, 5]] {
                s.idx.extend([q[0], q[1], q[2], q[0], q[2], q[3]].map(|i| n + i));
            }
        }
        s
    }

    #[test]
    fn scattered_parts_are_not_replaced_by_their_box() {
        let tower = ([0.0, 0.0, 50.0], [15.0, 20.0, 50.0]);
        assert!(!boxes(&[tower]).is_loose(), "1棟のビルは、箱で代用できる");
        // 天井のない外壁だけの立体も、箱に見える
        let mut wall = boxes(&[tower]);
        wall.idx.drain(..12);
        assert!(!wall.is_loose());
        // ビルの角にある4つの小さな灯り
        let lamp = |x: f32, y: f32, z: f32| ([x, y, z], [0.2, 0.2, 0.2]);
        assert!(boxes(&[lamp(0.0, 0.0, 100.0), lamp(40.0, 0.0, 100.0), lamp(40.0, 60.0, 60.0), lamp(0.0, 60.0, 60.0)]).is_loose());
        // 街区ごとにまとめた建物
        let town: Vec<_> = (0..64).map(|k| ([(k % 8) as f32 * 25.0, (k / 8) as f32 * 25.0, 10.0], [11.0, 11.0, 10.0])).collect();
        assert!(boxes(&town).is_loose());
        // 床は箱で代用できるが、高低差のある広い地面はできない
        assert!(!boxes(&[([0.0; 3], [100.0, 100.0, 0.1])]).is_loose());
        assert!(boxes(&[([0.0; 3], [100.0, 100.0, 2.0])]).is_loose());
    }

    /// 同じ形を持つ建物を2つ開き、どちらを先に閉じても、残った方の形は消えない
    #[test]
    fn shapes_stay_while_any_owner_remains() {
        let make = || Arc::new(Shape3 { pos: vec![[0.0, 0.0, 0.0], [7.125, 0.0, 0.0], [0.0, 3.375, 0.0]], idx: vec![0, 1, 2], ..Default::default() });
        let (a, b) = (make(), make());
        let key = split_key(a.key());
        for s in [&a, &b, &a] {
            Asset { name: String::new(), content: Content::Shape(s.clone()) }.register();
        }
        drop(b);
        assert!(find(&key).is_some());
        let c = make();
        Asset { name: String::new(), content: Content::Shape(c.clone()) }.register();
        drop(a);
        assert!(find(&key).is_some());
        drop(c);
        assert!(find(&key).is_none());
    }

    #[test]
    fn contents_survive_saving() {
        let shape = Shape3 { pos: vec![[0.0, 0.5, -1.25], [1.0, 0.0, 0.0], [0.0, 0.0, 3.0]], idx: vec![0, 1, 2], mat: vec![0, 1, 2], ..Default::default() };
        let lines = Lines { origin: [1e6, 2e6], layers: vec!["壁".into()], paths: vec![(0, vec![[0.0, 1.0], [2.5, 3.0]])], texts: vec![] };
        let picture = Picture::new(2, 1, &[1, 2, 3, 4, 5, 6, 7, 8]);
        for content in [Content::Shape(shape.clone().into()), Content::Lines(lines.into()), Content::Picture(picture.into())] {
            let a = Asset { name: "試験".into(), content };
            let json = serde_json::to_string(&a).unwrap();
            assert_eq!(serde_json::from_str::<Asset>(&json).unwrap(), a);
        }
        let m = Arc::new(shape);
        Asset { name: String::new(), content: Content::Shape(m.clone()) }.register();
        assert_eq!(find(&split_key(m.key())).as_deref(), Some(&*m));
    }

    #[test]
    fn large_textures_are_stored_at_the_size_they_are_used() {
        let png = |alpha: u8| {
            let mut out = std::io::Cursor::new(vec![]);
            image::RgbaImage::from_fn(600, 300, |x, _| image::Rgba([if x < 300 { 200 } else { 20 }, 90, 40, if x < 300 { 255 } else { alpha }])).write_to(&mut out, image::ImageFormat::Png).unwrap();
            out.into_inner()
        };
        // 透ける所のない画像は JPEG に、ある画像は PNG にする
        for (alpha, head) in [(255, &b"\xff\xd8"[..]), (0, &b"\x89PNG"[..])] {
            let t = Texture::new(&png(alpha), 200).unwrap();
            assert!(t.bytes.starts_with(head));
            let (w, h, px) = t.full().unwrap();
            assert_eq!((w, h), (200, 100));
            assert!(px[0].abs_diff(200) < 6 && px[(199 * 4) as usize].abs_diff(20) < 6 && px[199 * 4 + 3] == alpha);
        }
        // 小さい画像は、元のまま持つ
        assert_eq!(Texture::new(&png(0), 2048).unwrap().bytes, png(0));
    }

    #[test]
    fn white_paper_becomes_clear_and_colors_are_kept() {
        let v = ink(&[255, 255, 255, 255, 0, 0, 0, 255, 200, 50, 50, 255, 0, 0, 0, 0]);
        assert_eq!(v, [[0, 0, 0, 0], [0, 0, 0, 255], [150, 0, 0, 205], [0, 0, 0, 0]]);
    }

    #[test]
    fn own_pdf_is_read_at_full_size() {
        use crate::sheet::{Dash, Page, Prim};
        use glam::DVec2;
        let Some(font) = crate::text::japanese_font() else { return };
        // A3 の紙の、左下から (100, 50) mm の位置に、100mm の太い線を引く
        let line = Prim::Line { a: DVec2::new(100.0, 50.0), b: DVec2::new(200.0, 50.0), width: 2.0, dash: Dash::Solid };
        let page = Page { size: DVec2::new(420.0, 297.0), title: "試験".into(), scale: 100.0, prims: vec![line], shift: DVec2::ZERO, layers: vec![] };
        let path = std::env::temp_dir().join(format!("light-bim-underlay-{}.pdf", std::process::id()));
        crate::pdf::write(&[page], font, std::fs::File::create(&path).unwrap()).unwrap();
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
