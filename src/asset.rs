//! 取り込んだ画像・線・立体。容量が大きいので、部材や下図からは番号で参照し、
//! 位置や向きを変えても中身を履歴に書き直さないようにする。

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::{Arc, LazyLock, RwLock, Weak};

/// 三角形の集まり。原点は外接直方体の中心、長さは m。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shape3 {
    pub pos: Vec<[f32; 3]>,
    pub idx: Vec<u32>,
    /// 頂点ごとの素材（geometry.rs の番号）。空ならすべて部材の色。
    pub mat: Vec<u8>,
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
    fn bytes(&self) -> Vec<u8> {
        let mut v = vec![];
        for n in [self.pos.len(), self.idx.len(), self.mat.len()] {
            v.extend((n as u32).to_le_bytes());
        }
        v.extend_from_slice(bytemuck::cast_slice(&self.pos));
        v.extend_from_slice(bytemuck::cast_slice(&self.idx));
        v.extend_from_slice(&self.mat);
        v
    }
    fn parse(v: &[u8]) -> Option<Shape3> {
        let word = |i: usize| Some(u32::from_le_bytes(v.get(i * 4..i * 4 + 4)?.try_into().ok()?));
        let (p, i, m) = (word(0)? as usize, word(1)? as usize, word(2)? as usize);
        let end = 12 + p * 12 + i * 4 + m;
        if v.len() != end {
            return None;
        }
        let float = |k: usize| Some(f32::from_bits(word(3 + k)?));
        let pos = (0..p).map(|k| Some([float(k * 3)?, float(k * 3 + 1)?, float(k * 3 + 2)?])).collect::<Option<Vec<_>>>()?;
        let idx = (0..i).map(|k| word(3 + p * 3 + k)).collect::<Option<Vec<_>>>()?;
        if idx.iter().any(|k| *k as usize >= p) {
            return None;
        }
        Some(Shape3 { pos, idx, mat: v[end - m..].to_vec() })
    }
    /// 内容から決まる番号。同じ形なら同じ値になる。
    pub fn key(&self) -> u64 {
        use std::hash::{DefaultHasher, Hasher};
        let mut h = DefaultHasher::new();
        h.write(&self.bytes());
        h.finish()
    }
    pub fn half(&self) -> glam::Vec3 {
        self.pos.iter().fold(glam::Vec3::splat(1e-4), |a, p| a.max(glam::Vec3::from(*p).abs()))
    }
}

impl Serialize for Content {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let text = |tag: &str, v: &[u8]| format!("{tag}:{}", STANDARD.encode(v));
        s.serialize_str(&match self {
            Content::Shape(m) => text("shape", &pack(&m.bytes())),
            Content::Picture(p) => text(&format!("picture,{},{}", p.w, p.h), &p.packed),
            Content::Lines(l) => text("lines", &pack(&serde_json::to_vec(l.as_ref()).map_err(serde::ser::Error::custom)?)),
        })
    }
}

impl<'de> Deserialize<'de> for Content {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        let bad = || D::Error::custom("素材を読めない");
        let (tag, body) = s.split_once(':').ok_or_else(bad)?;
        let body = STANDARD.decode(body).map_err(D::Error::custom)?;
        let raw = || unpack(&body).map_err(D::Error::custom);
        Ok(match tag.split(',').collect::<Vec<_>>()[..] {
            ["shape"] => Content::Shape(Arc::new(Shape3::parse(&raw()?).ok_or_else(bad)?)),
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
/// 建物を閉じたら消えるよう、持ち主にはならない。
static SHAPES: LazyLock<RwLock<HashMap<u64, Weak<Shape3>>>> = LazyLock::new(Default::default);

impl Asset {
    /// 建物に加わったときに呼ぶ
    pub fn register(&self) {
        if let Content::Shape(m) = &self.content {
            let mut all = SHAPES.write().unwrap();
            all.retain(|_, w| w.strong_count() > 0);
            all.insert(m.key(), Arc::downgrade(m));
        }
    }
}

/// 番号を、誤差なく f32 に入る16ビットずつに分ける
pub fn split_key(k: u64) -> [f32; 4] {
    std::array::from_fn(|i| (k >> (i * 16) & 0xFFFF) as f32)
}

pub fn find(p: &[f32]) -> Option<Arc<Shape3>> {
    let k = (0..4).fold(0u64, |a, i| a | (p[i] as u64) << (i * 16));
    SHAPES.read().unwrap().get(&k)?.upgrade()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contents_survive_saving() {
        let shape = Shape3 { pos: vec![[0.0, 0.5, -1.25], [1.0, 0.0, 0.0], [0.0, 0.0, 3.0]], idx: vec![0, 1, 2], mat: vec![0, 1, 2] };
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
}
