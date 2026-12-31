//! glTF 2.0（.glb と .gltf）の3Dモデルを読み、部品として置ける立体と材料にする。
//!
//! 流れは、`open`（ファイルと画像を読む）→ `Model::pose`（骨組みと動きから姿勢を決め、三角形を並べる）→
//! `Model::make`（大きさを合わせ、画面用の粗い形と材料を作る）。
//! glTF は y が上、+z が正面なので、z が上、-y が正面のこのアプリの向きに直す。

use crate::asset::{Shape3, Texture};
use crate::paint::{self, Images, Paint};
use anyhow::{Context, Result, bail, ensure};
use base64::Engine;
use glam::{Mat3, Mat4, Quat, Vec2, Vec3, Vec4};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

/// これより三角形の多いモデルは読まない。メモリを使い切るのを防ぐ。
const MOST: usize = 4_000_000;
/// 画面と図面で使う粗い形の、三角形の数の目安
const COARSE: usize = 12_000;
/// 色の画像と、凹凸やつやの画像の、長い辺の画素数の上限
const COLOR: u32 = 2048;
const DETAIL: u32 = 2048;
const GLOSS: u32 = 1024;

/// 読み終えたファイル
pub struct Model {
    pub name: String,
    json: Value,
    buffers: Vec<Vec<u8>>,
    /// 画像の、元の形式のままのバイト列
    images: Vec<Vec<u8>>,
    /// 動きの (名前, 長さ（秒）)
    pub moves: Vec<(String, f32)>,
    /// glTF には書かれていないが、同じ所に置かれていた画像
    pub beside: Beside,
}

/// 一緒に配られた画像のうち、glTF から参照されていないもの。スキャンした人のモデルなどでは、
/// 凹凸とつやの画像だけが、名前をそろえた別のファイルになっていることがある。
#[derive(Default)]
pub struct Beside {
    pub normal: Option<Vec<u8>>,
    pub rough: Option<Vec<u8>>,
}

impl Beside {
    /// ファイル名が stem で始まり、「_normal」「_roughness」のような言葉を含む画像を探す
    fn find(path: &Path) -> Beside {
        let mut out = Beside::default();
        let (Some(dir), Some(stem)) = (path.parent(), path.file_stem().map(|s| s.to_string_lossy().to_lowercase())) else { return out };
        let mut files: Vec<_> = ["", "tex", "textures", "maps"].iter().filter_map(|d| std::fs::read_dir(dir.join(d)).ok()).flat_map(|d| d.flatten().map(|f| f.path())).collect();
        files.sort();
        for f in files {
            let name = f.file_name().map_or(String::new(), |n| n.to_string_lossy().to_lowercase());
            let Some((rest, kind)) = name.strip_prefix(&stem).and_then(|r| r.rsplit_once('.')) else { continue };
            if !matches!(kind, "jpg" | "jpeg" | "png" | "webp") {
                continue;
            }
            let slot = if rest.contains("normal") { &mut out.normal } else if rest.contains("rough") { &mut out.rough } else { continue };
            if slot.is_none() {
                *slot = std::fs::read(&f).ok();
            }
        }
        out
    }
}

/// 姿勢を決めて並べた三角形。位置は m、向きはこのアプリの向き。
#[derive(Default, Clone)]
pub struct Posed {
    pos: Vec<Vec3>,
    normal: Vec<Vec3>,
    uv: Vec<Vec2>,
    /// 頂点ごとの色（sRGB の 0〜1）と不透明度
    color: Vec<Vec4>,
    idx: Vec<u32>,
    /// 三角形ごとの材料の番号。材料のない面は、材料の数と同じ値。
    mat: Vec<usize>,
}

impl Posed {
    pub fn triangles(&self) -> usize {
        self.mat.len()
    }
    /// 幅、奥行き、高さ（m）
    pub fn size(&self) -> Vec3 {
        let (lo, hi) = self.bounds();
        (hi - lo).max(Vec3::ZERO)
    }
    fn bounds(&self) -> (Vec3, Vec3) {
        self.idx.iter().map(|i| self.pos[*i as usize]).fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(p), b.max(p)))
    }
}

/// 建物に加える内容。paints の slot と、images の番号は、この中だけのもの。
pub struct Ready {
    pub shape: Shape3,
    pub paints: Vec<Paint>,
    pub images: Vec<Texture>,
    /// mm
    pub size: [f64; 3],
}

fn num(v: &Value, key: &str) -> Option<usize> {
    v.get(key)?.as_u64().map(|n| n as usize)
}

fn real(v: &Value, key: &str, or: f32) -> f32 {
    v.get(key).and_then(Value::as_f64).map_or(or, |n| n as f32)
}

fn floats<const N: usize>(v: &Value, key: &str, or: [f32; N]) -> [f32; N] {
    let list = v.get(key).and_then(Value::as_array);
    list.map_or(or, |l| std::array::from_fn(|i| l.get(i).and_then(Value::as_f64).map_or(or[i], |n| n as f32)))
}

fn list<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// data: で始まる埋め込みか、同じフォルダのファイルを読む
fn resource(uri: &str, dir: &Path) -> Result<Vec<u8>> {
    if let Some(rest) = uri.strip_prefix("data:") {
        let (_, body) = rest.split_once(";base64,").context("埋め込まれたデータの書き方に対応していない")?;
        return Ok(base64::engine::general_purpose::STANDARD.decode(body)?);
    }
    ensure!(!uri.contains("://"), "インターネット上のファイルを参照している。必要なファイルを同じフォルダに置いてください");
    // %20 のような表記を文字に直す
    let mut bytes = vec![];
    let mut it = uri.bytes();
    while let Some(b) = it.next() {
        let hex = if b == b'%' { it.next().zip(it.next()).and_then(|(a, b)| u8::from_str_radix(std::str::from_utf8(&[a, b]).ok()?, 16).ok()) } else { Some(b) };
        bytes.push(hex.context("ファイル名を読めない")?);
    }
    let name = String::from_utf8(bytes)?;
    let path = dir.join(&name);
    std::fs::read(&path).with_context(|| format!("一緒に使うファイル「{name}」がない。.gltf は、.bin や画像と同じフォルダに置いてください"))
}

pub fn open(path: &Path) -> Result<Model> {
    let bytes = std::fs::read(path).with_context(|| format!("{} を読めない", path.display()))?;
    let name = path.file_stem().map_or("モデル".into(), |n| n.to_string_lossy().into_owned());
    let mut m = parse(&bytes, path.parent().unwrap_or(Path::new(".")), name)?;
    m.beside = Beside::find(path);
    Ok(m)
}

/// 1つにまとめた .glb の中身を読む
pub fn read(bytes: &[u8]) -> Result<Model> {
    parse(bytes, Path::new("."), "モデル".into())
}

/// JSON と、形・画像のデータに分けて読む。.glb は1つのファイルに両方が入り、.gltf は dir にある別のファイルを読む。
fn parse(bytes: &[u8], dir: &Path, name: String) -> Result<Model> {
    let word = |i: usize| bytes.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let (json, mut own): (&[u8], Option<&[u8]>) = if bytes.starts_with(b"glTF") {
        ensure!(word(4) == Some(2), "glTF のバージョンが古い。2.0 で書き出してください");
        // 12バイトの見出しの後ろに、(長さ, 種類, 中身) のまとまりが続く
        let (mut at, mut json, mut bin) = (12, None, None);
        while let (Some(n), Some(kind)) = (word(at), word(at + 4)) {
            let body = bytes.get(at + 8..(at + 8).saturating_add(n)).context("ファイルが途中で切れている")?;
            // 2つの数は、「JSON」と「BIN」の文字を4バイトの整数として読んだ値
            match kind {
                0x4E4F_534A => json = json.or(Some(body)),
                0x004E_4942 => bin = bin.or(Some(body)),
                _ => {}
            }
            at += 8 + n;
        }
        (json.context("glTF の中身がない")?, bin)
    } else {
        (bytes, None)
    };
    let json: Value = serde_json::from_slice(json).context("glTF として読めない")?;
    let version = json.pointer("/asset/version").and_then(Value::as_str).unwrap_or("");
    ensure!(version.starts_with("2."), "glTF 2.0 のファイルではない");
    // 対応していない圧縮などが必須になっているファイルは、理由を示してエラーにする
    const KNOWN: [&str; 9] = [
        "KHR_mesh_quantization", "KHR_texture_transform", "KHR_materials_unlit", "KHR_materials_pbrSpecularGlossiness", "KHR_materials_emissive_strength",
        "KHR_materials_transmission", "KHR_materials_ior", "KHR_materials_specular", "EXT_texture_webp",
    ];
    let missing: Vec<&str> = list(&json, "extensionsRequired").iter().filter_map(Value::as_str).filter(|e| !KNOWN.contains(e)).collect();
    if !missing.is_empty() {
        let packed = missing.iter().any(|e| e.contains("draco") || e.contains("meshopt") || e.contains("basisu"));
        bail!("対応していない機能を使っている（{}）。{}", missing.join("、"), if packed { "圧縮しない設定で書き出し直してください" } else { "この機能を使わずに書き出し直してください" });
    }
    let mut buffers = vec![];
    for b in list(&json, "buffers") {
        buffers.push(match b.get("uri").and_then(Value::as_str) {
            Some(u) => resource(u, dir)?,
            None => own.take().context("形のデータが入っていない")?.to_vec(),
        });
    }
    let mut m = Model { name, json, buffers, images: vec![], moves: vec![], beside: Beside::default() };
    let mut images = vec![];
    for i in list(&m.json, "images") {
        images.push(match (i.get("uri").and_then(Value::as_str), num(i, "bufferView")) {
            (Some(u), _) => resource(u, dir)?,
            (None, Some(v)) => m.view(v).context("画像のデータが足りない")?.0.to_vec(),
            _ => vec![],
        });
    }
    m.images = images;
    m.moves = list(&m.json, "animations").iter().enumerate().map(|(i, a)| {
        let ends = list(a, "samplers").iter().filter_map(|s| m.accessor(num(s, "input")?, 1)?.into_iter().last());
        (a.get("name").and_then(Value::as_str).filter(|n| !n.is_empty()).map_or(format!("動き {}", i + 1), str::to_owned), ends.fold(0.0, f32::max))
    }).collect();
    Ok(m)
}

/// 節の、親からの位置・向き・大きさ
#[derive(Clone)]
struct Place {
    at: Vec3,
    turn: Quat,
    scale: Vec3,
    /// 行列で書かれているときは、こちらを使う
    fixed: Option<Mat4>,
    /// 形の変化（表情など）の強さ
    weights: Vec<f32>,
}

impl Model {
    /// bufferView の中身と、並びの間隔
    fn view(&self, i: usize) -> Option<(&[u8], usize)> {
        let v = list(&self.json, "bufferViews").get(i)?;
        let from = num(v, "byteOffset").unwrap_or(0);
        let b = self.buffers.get(num(v, "buffer")?)?.get(from..from.checked_add(num(v, "byteLength")?)?)?;
        Some((b, num(v, "byteStride").unwrap_or(0)))
    }

    /// 数の並びを読む。width は1つ分の数。整数で書かれた値は、必要なら 0〜1 か -1〜1 に直す。
    fn accessor(&self, i: usize, width: usize) -> Option<Vec<f32>> {
        let a = list(&self.json, "accessors").get(i)?;
        let count = num(a, "count")?;
        let have = match a.get("type")?.as_str()? {
            "SCALAR" => 1, "VEC2" => 2, "VEC3" => 3, "VEC4" | "MAT2" => 4, "MAT3" => 9, "MAT4" => 16, _ => return None,
        };
        if have < width || count > MOST * 3 {
            return None;
        }
        let unit = a.get("normalized").and_then(Value::as_bool).unwrap_or(false);
        let kind = num(a, "componentType")?;
        // 数の種類の番号：5120 i8、5121 u8、5122 i16、5123 u16、5125 u32、5126 f32
        let read = |b: &[u8], kind: usize| -> Option<f32> {
            Some(match kind {
                5120 => { let v = *b.first()? as i8 as f32; if unit { (v / 127.0).max(-1.0) } else { v } }
                5121 => { let v = *b.first()? as f32; if unit { v / 255.0 } else { v } }
                5122 => { let v = i16::from_le_bytes([*b.first()?, *b.get(1)?]) as f32; if unit { (v / 32767.0).max(-1.0) } else { v } }
                5123 => { let v = u16::from_le_bytes([*b.first()?, *b.get(1)?]) as f32; if unit { v / 65535.0 } else { v } }
                5125 => u32::from_le_bytes(b.get(..4)?.try_into().ok()?) as f32,
                5126 => f32::from_le_bytes(b.get(..4)?.try_into().ok()?),
                _ => return None,
            })
        };
        let bytes = |kind: usize| match kind { 5120 | 5121 => 1, 5122 | 5123 => 2, _ => 4 };
        let mut out = vec![0.0; count * width];
        if let Some(v) = num(a, "bufferView") {
            let (b, stride) = self.view(v)?;
            let stride = if stride > 0 { stride } else { bytes(kind) * have };
            let b = b.get(num(a, "byteOffset").unwrap_or(0)..)?;
            for (n, o) in out.chunks_mut(width).enumerate() {
                for (k, o) in o.iter_mut().enumerate() {
                    *o = read(b.get(n * stride + k * bytes(kind)..)?, kind)?;
                }
            }
        }
        // 一部だけを書き換える指定
        if let Some(s) = a.get("sparse") {
            let (at, to) = (s.get("indices")?, s.get("values")?);
            let size = num(at, "componentType")?;
            let from = |v: &Value| self.view(num(v, "bufferView")?)?.0.get(num(v, "byteOffset").unwrap_or(0)..);
            let (ib, vb) = (from(at)?, from(to)?);
            for n in 0..num(s, "count")? {
                let i = self.index(ib, n, size)? as usize;
                for k in 0..width {
                    *out.get_mut(i * width + k)? = read(vb.get((n * have + k) * bytes(kind)..)?, kind)?;
                }
            }
        }
        out.iter().all(|v| v.is_finite()).then_some(out)
    }

    /// 頂点の番号の並び b の n 番目。kind は glTF の決まりで、5121 が1バイト、5123 が2バイト、5125 が4バイトの整数。
    fn index(&self, b: &[u8], n: usize, kind: usize) -> Option<u32> {
        Some(match kind {
            5121 => *b.get(n)? as u32,
            5123 => u16::from_le_bytes(b.get(n * 2..n * 2 + 2)?.try_into().ok()?) as u32,
            5125 => u32::from_le_bytes(b.get(n * 4..n * 4 + 4)?.try_into().ok()?),
            _ => return None,
        })
    }

    /// 頂点の番号の並び。f32 では大きな番号が丸まるので、整数のまま読む。
    fn indices(&self, i: usize) -> Option<Vec<u32>> {
        let a = list(&self.json, "accessors").get(i)?;
        let b = self.view(num(a, "bufferView")?)?.0.get(num(a, "byteOffset").unwrap_or(0)..)?;
        let kind = num(a, "componentType")?;
        (0..num(a, "count")?.min(MOST * 3)).map(|n| self.index(b, n, kind)).collect()
    }

    /// 節の初めの配置。motion は (動きの番号, 時刻（秒）)。
    fn places(&self, motion: Option<(usize, f32)>) -> Vec<Place> {
        let nodes = list(&self.json, "nodes");
        let meshes = list(&self.json, "meshes");
        let mut out: Vec<Place> = nodes.iter().map(|n| {
            let weights = |v: &Value| list(v, "weights").iter().filter_map(|w| w.as_f64().map(|w| w as f32)).collect::<Vec<_>>();
            let own = weights(n);
            Place {
                at: floats(n, "translation", [0.0; 3]).into(),
                turn: Quat::from_array(floats(n, "rotation", [0.0, 0.0, 0.0, 1.0])).normalize(),
                scale: floats(n, "scale", [1.0; 3]).into(),
                fixed: n.get("matrix").map(|_| Mat4::from_cols_array(&floats(n, "matrix", Mat4::IDENTITY.to_cols_array()))),
                weights: if own.is_empty() { num(n, "mesh").and_then(|m| meshes.get(m)).map_or(vec![], weights) } else { own },
            }
        }).collect();
        if let Some((anim, t)) = motion.and_then(|(i, t)| Some((list(&self.json, "animations").get(i)?, t))) {
            for c in list(anim, "channels") {
                let _ = self.channel(anim, c, t, &mut out);
            }
        }
        out
    }

    /// 動きの1つの項目を、時刻 t の値にする
    fn channel(&self, anim: &Value, c: &Value, t: f32, out: &mut [Place]) -> Option<()> {
        let target = c.get("target")?;
        let p = out.get_mut(num(target, "node")?)?;
        let s = list(anim, "samplers").get(num(c, "sampler")?)?;
        let path = target.get("path")?.as_str()?;
        let times = self.accessor(num(s, "input")?, 1)?;
        let width = match path { "rotation" => 4, "weights" => p.weights.len().max(1), _ => 3 };
        // 形の変化の強さは、1つずつの数として並んでいる
        let values = self.accessor(num(s, "output")?, if path == "weights" { 1 } else { width })?;
        let how = s.get("interpolation").and_then(Value::as_str).unwrap_or("LINEAR");
        let cubic = how == "CUBICSPLINE";
        let get = |i: usize, part: usize| values.get((if cubic { i * 3 + part } else { i }) * width..)?.get(..width);
        let k = times.partition_point(|v| *v <= t).saturating_sub(1);
        let next = (k + 1).min(times.len().checked_sub(1)?);
        let span = times[next] - times[k];
        let u = if span > 0.0 { ((t - times[k]) / span).clamp(0.0, 1.0) } else { 0.0 };
        let (a, b) = (get(k, 1)?, get(next, 1)?);
        let v: Vec<f32> = match how {
            "STEP" => a.to_vec(),
            "CUBICSPLINE" => {
                let (m0, m1) = (get(k, 2)?, get(next, 0)?);
                let (u2, u3) = (u * u, u * u * u);
                (0..width).map(|i| (2.0 * u3 - 3.0 * u2 + 1.0) * a[i] + span * (u3 - 2.0 * u2 + u) * m0[i] + (3.0 * u2 - 2.0 * u3) * b[i] + span * (u3 - u2) * m1[i]).collect()
            }
            _ if path == "rotation" => Quat::from_slice(a).normalize().slerp(Quat::from_slice(b).normalize(), u).to_array().to_vec(),
            _ => (0..width).map(|i| a[i] + (b[i] - a[i]) * u).collect(),
        };
        match path {
            "translation" => p.at = Vec3::from_slice(&v),
            "rotation" => p.turn = Quat::from_slice(&v).normalize(),
            "scale" => p.scale = Vec3::from_slice(&v),
            "weights" => p.weights = v,
            _ => return None,
        }
        p.fixed = None;
        Some(())
    }

    /// 姿勢を決めて、すべての三角形を1つの並びにする
    pub fn pose(&self, motion: Option<(usize, f32)>) -> Result<Posed> {
        let nodes = list(&self.json, "nodes");
        let places = self.places(motion);
        // 親から順に、全体での配置を求める。おかしなファイルで参照が循環していても終わるように、1つの節は1回だけ通る。
        let mut world: Vec<Option<Mat4>> = vec![None; nodes.len()];
        let scene = list(&self.json, "scenes").get(num(&self.json, "scene").unwrap_or(0));
        let ids = |v: &[Value]| v.iter().filter_map(|n| n.as_u64().map(|n| n as usize)).collect::<Vec<_>>();
        let roots = scene.map_or_else(|| (0..nodes.len()).collect(), |s| ids(list(s, "nodes")));
        let mut todo: Vec<(usize, Mat4)> = roots.into_iter().map(|r| (r, Mat4::IDENTITY)).collect();
        while let Some((i, up)) = todo.pop() {
            let (Some(p), Some(None)) = (places.get(i), world.get(i)) else { continue };
            let m = up * p.fixed.unwrap_or_else(|| Mat4::from_scale_rotation_translation(p.scale, p.turn, p.at));
            world[i] = Some(m);
            todo.extend(ids(list(&nodes[i], "children")).into_iter().map(|c| (c, m)));
        }
        let mut out = Posed::default();
        for (i, n) in nodes.iter().enumerate() {
            let (Some(m), Some(mesh)) = (world[i], num(n, "mesh").and_then(|m| list(&self.json, "meshes").get(m))) else { continue };
            // 骨組みのある形は、節の配置ではなく、骨の配置で決まる
            let bones = num(n, "skin").and_then(|s| list(&self.json, "skins").get(s)).map(|s| {
                let back = num(s, "inverseBindMatrices").and_then(|a| self.accessor(a, 16)).unwrap_or_default();
                ids(list(s, "joints")).into_iter().enumerate().map(|(k, j)| {
                    let b = back.get(k * 16..k * 16 + 16).map_or(Mat4::IDENTITY, Mat4::from_cols_slice);
                    world.get(j).copied().flatten().unwrap_or(Mat4::IDENTITY) * b
                }).collect::<Vec<_>>()
            });
            for p in list(mesh, "primitives") {
                self.primitive(p, m, bones.as_deref(), &places[i].weights, &mut out);
                ensure!(out.triangles() <= MOST, "三角形が多すぎる（上限 {} 万個）。形を軽くして書き出し直してください", MOST / 10_000);
            }
        }
        ensure!(!out.idx.is_empty(), "面のある形が入っていない");
        Ok(out)
    }

    /// 面のまとまり1つを、姿勢を反映した三角形にして out に加える。
    /// m は配置、bones は骨ごとの変換（骨のない形では None）、weights は表情などの変形の度合い。
    fn primitive(&self, p: &Value, m: Mat4, bones: Option<&[Mat4]>, weights: &[f32], out: &mut Posed) {
        let Some(attr) = p.get("attributes") else { return };
        let read = |v: &Value, key: &str, w: usize| num(v, key).and_then(|a| self.accessor(a, w));
        let Some(mut pos) = read(attr, "POSITION", 3) else { return };
        let count = pos.len() / 3;
        let mut normal = read(attr, "NORMAL", 3).filter(|n| n.len() == pos.len());
        for (t, w) in list(p, "targets").iter().zip(weights).filter(|t| *t.1 != 0.0) {
            for (key, to) in [("POSITION", Some(&mut pos)), ("NORMAL", normal.as_mut())] {
                if let (Some(d), Some(to)) = (read(t, key, 3), to) {
                    to.iter_mut().zip(d).for_each(|(a, b)| *a += b * w);
                }
            }
        }
        // 画像の位置の組は、材料が使う方を選ぶ
        let mat = num(p, "material");
        let set = mat.and_then(|m| list(&self.json, "materials").get(m)).and_then(|m| m.pointer("/pbrMetallicRoughness/baseColorTexture/texCoord")?.as_u64()).unwrap_or(0);
        let uv = read(attr, &format!("TEXCOORD_{set}"), 2).filter(|v| v.len() == count * 2);
        let wide = num(attr, "COLOR_0").and_then(|a| list(&self.json, "accessors").get(a)).is_some_and(|a| a.get("type").and_then(Value::as_str) == Some("VEC4"));
        let tint = read(attr, "COLOR_0", if wide { 4 } else { 3 });
        let (joints, force) = (read(attr, "JOINTS_0", 4), read(attr, "WEIGHTS_0", 4));
        let base = out.pos.len() as u32;
        // z を上にする：(x, y, z) → (x, -z, y)
        let up = |v: Vec3| Vec3::new(v.x, -v.z, v.y);
        for i in 0..count {
            let mut at = m;
            if let (Some(b), Some(j), Some(w)) = (bones, &joints, &force) {
                let (j, w) = (&j[(i * 4).min(j.len())..], &w[(i * 4).min(w.len())..]);
                let sum: f32 = w.iter().take(4).sum();
                if sum > 1e-6 {
                    at = Mat4::ZERO;
                    j.iter().zip(w).take(4).for_each(|(j, w)| at += b.get(*j as usize).copied().unwrap_or(Mat4::IDENTITY) * (*w / sum));
                }
            }
            out.pos.push(up(at.transform_point3(Vec3::from_slice(&pos[i * 3..]))));
            let turn = Mat3::from_mat4(at);
            let turn = if turn.determinant().abs() > 1e-20 { turn.inverse().transpose() } else { turn };
            out.normal.push(normal.as_ref().map_or(Vec3::ZERO, |n| up(turn * Vec3::from_slice(&n[i * 3..])).normalize_or_zero()));
            out.uv.push(uv.as_ref().map_or(Vec2::ZERO, |v| Vec2::from_slice(&v[i * 2..])));
            let w = if wide { 4 } else { 3 };
            out.color.push(tint.as_ref().and_then(|t| t.get(i * w..i * w + w)).map_or(Vec4::ONE, |c| Vec4::new(c[0], c[1], c[2], c.get(3).copied().unwrap_or(1.0))));
        }
        let idx = match num(p, "indices") {
            Some(a) => self.indices(a).unwrap_or_default(),
            None => (0..count as u32).collect(),
        };
        let mut faces: Vec<[u32; 3]> = match num(p, "mode").unwrap_or(4) {
            4 => idx.chunks_exact(3).map(|t| [t[0], t[1], t[2]]).collect(),
            // 帯では、1つおきに回り方が逆になる
            5 => idx.windows(3).enumerate().map(|(i, t)| if i % 2 == 0 { [t[0], t[1], t[2]] } else { [t[1], t[0], t[2]] }).collect(),
            6 => (1..idx.len().saturating_sub(1)).map(|i| [idx[0], idx[i], idx[i + 1]]).collect(),
            _ => vec![],
        };
        faces.retain(|t| t.iter().all(|v| (*v as usize) < count) && t[0] != t[1] && t[1] != t[2] && t[2] != t[0]);
        // 左右を反転した配置では、面が裏返る
        let mirrored = bones.is_none() && m.determinant() < 0.0;
        let mat = mat.unwrap_or(list(&self.json, "materials").len());
        for t in faces {
            let t = if mirrored { [t[0], t[2], t[1]] } else { t };
            out.idx.extend(t.map(|v| v + base));
            out.mat.push(mat);
        }
    }

    /// 材料が使う画像の番号と、画像の位置の変換（ずらす量、角度、倍率）
    fn texture(&self, t: Option<&Value>) -> Option<(usize, [f32; 5])> {
        let t = t?;
        let tex = list(&self.json, "textures").get(num(t, "index")?)?;
        let image = tex.pointer("/extensions/EXT_texture_webp/source").and_then(Value::as_u64).map(|v| v as usize).or(num(tex, "source"))?;
        let x = t.pointer("/extensions/KHR_texture_transform");
        let (o, r, s) = x.map_or(([0.0; 2], 0.0, [1.0; 2]), |x| (floats(x, "offset", [0.0; 2]), real(x, "rotation", 0.0), floats(x, "scale", [1.0; 2])));
        self.images.get(image).filter(|b| !b.is_empty()).map(|_| (image, [o[0], o[1], r, s[0], s[1]]))
    }

    /// 建物に加える形にする。height は高さ（mm）で、None ならファイルの大きさのまま（1 が 1m）。
    pub fn make(&self, posed: &Posed, height: Option<f64>) -> Result<Ready> {
        let size = posed.size();
        ensure!(size.is_finite() && size.max_element() > 1e-6, "形の大きさがない");
        let k = height.map_or(1.0, |h| (h / 1000.0) as f32 / size.z.max(1e-6));
        ensure!((size * k).max_element() < 2000.0, "大きすぎる（{:.0}m）。高さを指定してください", (size * k).max_element());
        let (lo, hi) = posed.bounds();
        let mid = (lo + hi) / 2.0;

        // 使われている材料だけを、面の多い順に並べる
        let mut used: HashMap<usize, usize> = HashMap::new();
        posed.mat.iter().for_each(|m| *used.entry(*m).or_default() += 1);
        let mut order: Vec<usize> = used.keys().copied().collect();
        order.sort_by_key(|m| (std::cmp::Reverse(used[m]), *m));
        ensure!(order.len() <= 60, "材料が多すぎる（{}種）。60種までにまとめてください", order.len());
        let blank = Value::Null;
        let mut images: Vec<Texture> = vec![];
        let mut known: HashMap<(usize, u32), Option<usize>> = HashMap::new();
        let mut paints: Vec<Paint> = vec![];
        let mut looks: HashMap<usize, Skin> = HashMap::new();
        for m in order {
            let json = list(&self.json, "materials").get(m).unwrap_or(&blank);
            let pbr = json.get("pbrMetallicRoughness").unwrap_or(&blank);
            let old = json.pointer("/extensions/KHR_materials_pbrSpecularGlossiness");
            let (base, tex) = match old {
                Some(o) => (floats(o, "diffuseFactor", [1.0; 4]), o.get("diffuseTexture")),
                None => (floats(pbr, "baseColorFactor", [1.0; 4]), pbr.get("baseColorTexture")),
            };
            let mut keep = |t: Option<&Value>, most: u32| -> Option<(u32, [f32; 5])> {
                let (i, x) = self.texture(t)?;
                let at = known.entry((i, most)).or_insert_with(|| {
                    images.push(Texture::new(&self.images[i], most).ok()?);
                    Some(images.len() - 1)
                });
                at.map(|a| (a as u32, x))
            };
            let color = keep(tex, COLOR);
            let bumps = keep(json.get("normalTexture"), DETAIL).filter(|_| color.is_some() || !posed.uv.is_empty());
            let gloss = if old.is_none() { keep(pbr.get("metallicRoughnessTexture"), GLOSS) } else { None };
            // 別のファイルの画像は、材料が1つで、どの面の画像かに迷わないときだけ使う
            let (mut bumps, mut gloss, mut rough) = (bumps, gloss, None);
            if used.len() == 1 && color.is_some() {
                let mut put = |b: &Option<Vec<u8>>, most: u32| {
                    images.push(Texture::new(b.as_ref()?, most).ok()?);
                    Some((images.len() as u32 - 1, [0.0, 0.0, 0.0, 1.0, 1.0]))
                };
                bumps = bumps.or_else(|| put(&self.beside.normal, DETAIL));
                if gloss.is_none() {
                    gloss = put(&self.beside.rough, GLOSS);
                    // 粗さは画像の値をそのまま使い、灰色の画像の青を金属らしさと読み違えないようにする
                    rough = gloss.map(|_| (1.0, 0.0));
                }
            }
            let mode = json.get("alphaMode").and_then(Value::as_str).unwrap_or("OPAQUE");
            let through = json.pointer("/extensions/KHR_materials_transmission/transmissionFactor").and_then(Value::as_f64).unwrap_or(0.0) > 0.3;
            // 画像がなく、全体が透けるものは、ガラスとみなす
            let glass = through || mode == "BLEND" && color.is_none() && base[3] < 0.7;
            let glow = floats(json, "emissiveFactor", [0.0; 3]);
            let lamp = color.is_none() && glow.iter().cloned().fold(0.0, f32::max) > 0.3;
            let choice = if glass { paint::GLASS } else if lamp { paint::LAMP } else { paint::PLAIN };
            let srgb = |v: f32| if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
            let rgb = if lamp { glow } else { [base[0], base[1], base[2]] }.map(|v| (srgb(v.clamp(0.0, 1.0)) * 255.0).round() as u8);
            let cut = match mode {
                "MASK" => real(json, "alphaCutoff", 0.5).clamp(0.01, 1.0),
                // 半透明の縁は、画素ごとの確率で決めて、なめらかに見せる
                "BLEND" if !glass => -1.0,
                _ => 0.0,
            };
            let name = json.get("name").and_then(Value::as_str).filter(|n| !n.is_empty()).map_or(format!("材料 {}", paints.len() + 1), str::to_owned);
            let shift = color.or(bumps).or(gloss).map_or([0.0, 0.0, 0.0, 1.0, 1.0], |c| c.1);
            let any = color.is_some() || bumps.is_some() || gloss.is_some();
            looks.insert(m, Skin { slot: paints.len() as u8, base, map: color.map(|c| c.0 as usize), shift, cut });
            paints.push(Paint {
                name: format!("{}／{name}", self.name),
                slot: paints.len() as u8,
                rgb: Some(rgb),
                choice,
                tint: Some(rgb),
                rough: rough.map(|r| r.0).or(Some(real(pbr, "roughnessFactor", if old.is_some() { 0.7 } else { 1.0 }).clamp(0.04, 1.0))),
                metal: rough.map(|r| r.1).or(Some(if old.is_some() { 0.0 } else { real(pbr, "metallicFactor", 1.0).clamp(0.0, 1.0) })),
                images: (any && choice == paint::PLAIN).then(|| Images { base: color.map(|c| c.0), normal: bumps.map(|c| c.0), gloss: gloss.map(|c| c.0), cut }),
            });
        }

        let shape = self.shape(posed, &looks, &images, |p| (p - mid) * k)?;
        let mm = (size * k).as_dvec3() * 1000.0;
        Ok(Ready { shape, paints, images, size: mm.to_array().map(|v| (v * 10.0).round() / 10.0) })
    }

    /// 頂点をまとめ直し、画面で使う色を画像から写す
    fn shape(&self, posed: &Posed, looks: &HashMap<usize, Skin>, images: &[Texture], to: impl Fn(Vec3) -> Vec3) -> Result<Shape3> {
        // 頂点に写す色は、画像を縮めてから取り、細かい模様のちらつきを除く
        let small: Vec<Option<(u32, u32, Vec<u8>)>> = images.iter().map(|t| t.pixels(256).ok()).collect();
        let pick = |map: Option<usize>, uv: Vec2| map.and_then(|k| small[k].as_ref()).map_or(Vec4::ONE, |(w, h, px)| {
            let at = |v: f32, n: u32| ((v.rem_euclid(1.0) * n as f32) as u32).min(n - 1);
            let k = ((at(uv.y, *h) * w + at(uv.x, *w)) * 4) as usize;
            Vec4::new(px[k] as f32, px[k + 1] as f32, px[k + 2] as f32, px[k + 3] as f32) / 255.0
        });
        let mut out = Shape3::default();
        let mut made: HashMap<(u32, usize), u32> = HashMap::new();
        // 縁を抜く面のうち、大半が透けるもの。画面では抜けないので、描かない。
        let mut gone: Vec<bool> = Vec::with_capacity(posed.mat.len());
        for (t, m) in posed.idx.chunks_exact(3).zip(&posed.mat) {
            let skin = &looks[m];
            let ids = [t[0], t[1], t[2]].map(|v| {
                *made.entry((v, *m)).or_insert_with(|| {
                    let i = v as usize;
                    let [ox, oy, r, sx, sy] = skin.shift;
                    let q = posed.uv[i] * Vec2::new(sx, sy);
                    let (s, c) = r.sin_cos();
                    let uv = Vec2::new(c * q.x + s * q.y + ox, c * q.y - s * q.x + oy);
                    let c = pick(skin.map, uv) * posed.color[i] * Vec4::new(1.0, 1.0, 1.0, skin.base[3]);
                    out.pos.push(to(posed.pos[i]).into());
                    out.mat.push(skin.slot);
                    out.uv.push(uv.into());
                    out.tone.push(u32::from_le_bytes(c.to_array().map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)));
                    out.normal.push(crate::render::pack_normal(posed.normal[i]));
                    out.pos.len() as u32 - 1
                })
            });
            out.idx.extend(ids);
            gone.push(skin.cut != 0.0 && {
                let uv = ids.map(|v| Vec2::from(out.uv[v as usize]));
                let mid = (uv[0] + uv[1] + uv[2]) / 3.0;
                let seen: f32 = uv.iter().map(|q| pick(skin.map, mid.lerp(*q, 0.5)).w).sum::<f32>() + pick(skin.map, mid).w;
                seen < 1.4
            });
        }
        // 向きが1つも書かれていなければ、面から求める
        if posed.normal.iter().all(|n| *n == Vec3::ZERO) {
            out.normal.clear();
        }
        let coarse = coarse(&out, &gone);
        out.coarse = (coarse.idx.len() != out.idx.len()).then(|| Arc::new(coarse));
        Ok(out)
    }
}

/// 材料の見た目のうち、頂点に色を写すのに使う値
struct Skin {
    slot: u8,
    base: [f32; 4],
    map: Option<usize>,
    shift: [f32; 5],
    cut: f32,
}

/// 画面と図面で使う粗い形。近い頂点を1つにまとめ、三角形を COARSE 個ほどに減らす。
/// gone は、描かない三角形。
fn coarse(s: &Shape3, gone: &[bool]) -> Shape3 {
    let solid: Vec<u32> = s.idx.chunks_exact(3).zip(gone).filter(|t| !t.1).flat_map(|t| t.0).copied().collect();
    let gather = |cell: f32| {
        let mut out = Shape3::default();
        let mut at: HashMap<([i32; 3], u8), u32> = HashMap::new();
        // まとめる頂点の位置と色の合計
        let mut sum: Vec<(Vec3, Vec4, f32)> = vec![];
        let map: Vec<u32> = s.pos.iter().zip(&s.mat).zip(&s.tone).map(|((p, m), c)| {
            let p = Vec3::from(*p);
            let i = *at.entry(((p / cell).floor().as_ivec3().to_array(), *m)).or_insert_with(|| {
                out.mat.push(*m);
                sum.push(Default::default());
                sum.len() as u32 - 1
            });
            let e = &mut sum[i as usize];
            let c = Vec4::from(c.to_le_bytes().map(f32::from));
            *e = (e.0 + p, e.1 + c, e.2 + 1.0);
            i
        }).collect();
        let mut seen = std::collections::HashSet::new();
        for t in solid.chunks_exact(3) {
            let t = [t[0], t[1], t[2]].map(|v| map[v as usize]);
            // 同じ3点の三角形は1つにする
            let first = (0..3).min_by_key(|i| t[*i]).unwrap_or(0);
            if t[0] != t[1] && t[1] != t[2] && t[2] != t[0] && seen.insert([t[first], t[(first + 1) % 3], t[(first + 2) % 3]]) {
                out.idx.extend(t);
            }
        }
        out.pos = sum.iter().map(|e| (e.0 / e.2).into()).collect();
        out.tone = sum.iter().map(|e| u32::from_le_bytes((e.1 / e.2).to_array().map(|v| v.round() as u8))).collect();
        out
    };
    if solid.len() / 3 <= COARSE {
        return Shape3 { pos: s.pos.clone(), idx: solid, mat: s.mat.clone(), tone: s.tone.clone(), ..Default::default() };
    }
    // 面の広さから、まとめる幅の見当を付け、数が収まるまで広げる
    let p = |i: u32| Vec3::from(s.pos[i as usize]);
    let area: f32 = solid.chunks_exact(3).map(|t| (p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0])).length() * 0.5).sum();
    let mut cell = (area / COARSE as f32 * 1.6).sqrt().max(1e-4);
    for _ in 0..24 {
        let c = gather(cell);
        if c.idx.len() / 3 <= COARSE {
            return c;
        }
        cell *= 1.15;
    }
    gather(cell)
}

/// 2×1 の画像：左が赤、右が青
fn dots() -> Vec<u8> {
    let mut out = std::io::Cursor::new(vec![]);
    image::RgbaImage::from_raw(2, 1, vec![255, 0, 0, 255, 0, 0, 255, 255]).unwrap().write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// 試験に使う .glb：骨が2本ある、高さ2mの板。上の骨を x 軸まわりに曲げる動きが付いている。
pub fn board() -> Vec<u8> {
    use serde_json::json;
    let mut bin: Vec<u8> = vec![];
    let mut views = vec![];
    let mut put = |b: Vec<u8>| {
        while bin.len() % 4 != 0 { bin.push(0); }
        views.push(json!({"buffer": 0, "byteOffset": bin.len(), "byteLength": b.len()}));
        bin.extend(b);
        views.len() - 1
    };
    let f = |v: &[f32]| v.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    // 下、中ほど、上の3段。幅1m、+z を向く。
    let pos: Vec<f32> = [0.0f32, 1.0, 2.0].iter().flat_map(|y| [-0.5, *y, 0.0, 0.5, *y, 0.0]).collect();
    let a = put(f(&pos));
    let n = put(f(&[0.0, 0.0, 1.0].repeat(6)));
    let uv = put(f(&[0.25, 0.5, 0.75, 0.5].repeat(3)));
    let i = put([0u16, 1, 3, 0, 3, 2, 2, 3, 5, 2, 5, 4].iter().flat_map(|v| v.to_le_bytes()).collect());
    let j = put([[0u8, 0, 0, 0]; 4].into_iter().chain([[1, 0, 0, 0]; 2]).flatten().collect());
    let w = put(f(&[1.0, 0.0, 0.0, 0.0].repeat(6)));
    let back = |y: f32| Mat4::from_translation(Vec3::new(0.0, -y, 0.0)).to_cols_array();
    let b = put(f(&[back(0.0), back(1.0)].concat()));
    let t = put(f(&[0.0, 1.0]));
    let half = std::f32::consts::FRAC_1_SQRT_2;
    let r = put(f(&[0.0, 0.0, 0.0, 1.0, half, 0.0, 0.0, half]));
    let image = put(dots());
    let acc = |v: usize, kind: u32, count: usize, ty: &str| json!({"bufferView": v, "componentType": kind, "count": count, "type": ty});
    let doc = json!({
        "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0, 1]}],
        "nodes": [{"mesh": 0, "skin": 0, "translation": [9.0, 9.0, 9.0]}, {"children": [2]}, {"translation": [0.0, 1.0, 0.0]}],
        "skins": [{"joints": [1, 2], "inverseBindMatrices": 6}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2, "JOINTS_0": 4, "WEIGHTS_0": 5}, "indices": 3, "material": 0}]}],
        "materials": [{"name": "布", "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}, "metallicFactor": 0.0, "roughnessFactor": 0.8}, "alphaMode": "MASK"}],
        "textures": [{"source": 0}], "images": [{"bufferView": image, "mimeType": "image/png"}],
        "animations": [{"name": "曲げる", "channels": [{"sampler": 0, "target": {"node": 2, "path": "rotation"}}], "samplers": [{"input": 7, "output": 8}]}],
        "accessors": [acc(a, 5126, 6, "VEC3"), acc(n, 5126, 6, "VEC3"), acc(uv, 5126, 6, "VEC2"), acc(i, 5123, 12, "SCALAR"), acc(j, 5121, 6, "VEC4"),
            acc(w, 5126, 6, "VEC4"), acc(b, 5126, 2, "MAT4"), acc(t, 5126, 2, "SCALAR"), acc(r, 5126, 2, "VEC4")],
        "bufferViews": views, "buffers": [{"byteLength": bin.len()}],
    });
    let mut json = doc.to_string().into_bytes();
    while json.len() % 4 != 0 { json.push(b' '); }
    while bin.len() % 4 != 0 { bin.push(0); }
    let word = |v: usize| (v as u32).to_le_bytes();
    [b"glTF".to_vec(), word(2).to_vec(), word(12 + 8 + json.len() + 8 + bin.len()).to_vec(), word(json.len()).to_vec(), b"JSON".to_vec(), json, word(bin.len()).to_vec(), b"BIN\0".to_vec(), bin].concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skinned_and_animated_models_are_posed() {
        let m = parse(&board(), Path::new("."), "板".into()).unwrap();
        assert_eq!(m.moves, [("曲げる".to_owned(), 1.0)]);
        // 初めの姿勢では、高さ2mのまっすぐな板。骨組みがあるので、節の位置のずれは使わない。
        let p = m.pose(None).unwrap();
        assert!((p.size() - Vec3::new(1.0, 0.0, 2.0)).abs().max_element() < 1e-5, "{}", p.size());
        // +z の正面は、このアプリの -y になる
        assert!((p.normal[0] - Vec3::NEG_Y).length() < 1e-5);
        // 90度曲げると、上の半分が手前へ倒れる
        let p = m.pose(Some((0, 1.0))).unwrap();
        assert!((p.pos[5] - Vec3::new(0.5, -1.0, 1.0)).length() < 1e-4, "{}", p.pos[5]);
        // 途中の時刻は、向きをなめらかにつなぐ
        let p = m.pose(Some((0, 0.5))).unwrap();
        let h = std::f32::consts::FRAC_1_SQRT_2;
        assert!((p.pos[5] - Vec3::new(0.5, -h, 1.0 + h)).length() < 1e-4, "{}", p.pos[5]);
    }

    #[test]
    fn materials_images_and_scale_are_kept() {
        let m = parse(&board(), Path::new("."), "板".into()).unwrap();
        let r = m.make(&m.pose(None).unwrap(), Some(1700.0)).unwrap();
        assert_eq!((r.size, r.paints.len(), r.images.len()), ([850.0, 0.0, 1700.0], 1, 1));
        let p = &r.paints[0];
        assert_eq!((p.name.as_str(), p.rough, p.metal), ("板／布", Some(0.8), Some(0.0)));
        assert_eq!(p.images.as_ref().unwrap().cut, 0.5);
        // 左の頂点は赤、右の頂点は青
        assert_eq!((r.shape.tone[0] & 0xffffff, r.shape.tone[1] & 0xffffff), (0x0000ff, 0xff0000));
        assert_eq!((r.shape.uv.len(), r.shape.normal.len(), r.shape.idx.len()), (6, 6, 12));
        // 保存して読み直しても同じ
        assert_eq!(Shape3::parse(&r.shape.bytes()).unwrap(), r.shape);
    }

    #[test]
    fn dense_models_get_a_light_shape_for_the_screen() {
        // 細かく分けた、半径1mの球
        let (n, k) = (300u32, 200u32);
        let mut p = Posed::default();
        for i in 0..=k {
            for j in 0..n {
                let (a, b) = (std::f32::consts::PI * i as f32 / k as f32, std::f32::consts::TAU * j as f32 / n as f32);
                let d = Vec3::new(a.sin() * b.cos(), a.sin() * b.sin(), a.cos());
                p.pos.push(d);
                p.normal.push(d);
                p.uv.push(Vec2::ZERO);
                p.color.push(Vec4::ONE);
            }
        }
        for i in 0..k {
            for j in 0..n {
                let (a, b) = (i * n + j, i * n + (j + 1) % n);
                p.idx.extend([a, a + n, b, b, a + n, b + n]);
                p.mat.extend([0, 0]);
            }
        }
        let m = parse(&board(), Path::new("."), "球".into()).unwrap();
        let r = m.make(&p, None).unwrap();
        let c = r.shape.coarse.as_ref().unwrap();
        assert_eq!(r.shape.idx.len() / 3, 120_000);
        assert!((4000..=COARSE).contains(&(c.idx.len() / 3)), "{}", c.idx.len() / 3);
        // 向きがそろったまま、体積もほとんど変わらない
        let v = |s: &Shape3| crate::geometry::Mesh { pos: s.pos.clone(), idx: s.idx.clone(), ..Default::default() }.volume();
        assert!((v(c) / v(&r.shape) - 1.0).abs() < 0.03, "{} {}", v(c), v(&r.shape));
    }

    /// 参照されていない凹凸とつやの画像を、名前から見つけて使う
    #[test]
    fn images_beside_the_file_are_used() {
        let dir = std::env::temp_dir().join(format!("light-bim-gltf-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("tex")).unwrap();
        std::fs::write(dir.join("Person_01.glb"), board()).unwrap();
        for n in ["tex/Person_01_normals.png", "tex/Person_01_Roughness.png", "tex/Person_02_roughness.png", "Person_01_preview.png"] {
            std::fs::write(dir.join(n), dots()).unwrap();
        }
        let m = open(&dir.join("Person_01.glb")).unwrap();
        let r = m.make(&m.pose(None).unwrap(), None).unwrap();
        let p = &r.paints[0];
        let i = p.images.as_ref().unwrap();
        assert_eq!((i.base, i.normal, i.gloss, p.rough, p.metal, r.images.len()), (Some(0), Some(1), Some(2), Some(1.0), Some(0.0), 3));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 壊れたファイルを読んでも、異常終了せずに終わる
    #[test]
    fn damaged_files_never_crash() {
        let good = board();
        let mut x = 88172645463325252u64;
        let mut rand = |n: usize| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; (x % n as u64) as usize };
        for _ in 0..3000 {
            let mut b = good.clone();
            for _ in 0..1 + rand(5) {
                let i = 20 + rand(b.len() - 20);
                b[i] = if rand(2) == 0 { b"0123456789.,-[]{}\"e"[rand(19)] } else { rand(256) as u8 };
            }
            if let Ok(m) = parse(&b, Path::new("/nonexistent"), "x".into()) {
                for t in [None, Some((0, 0.4))] {
                    let _ = m.pose(t).and_then(|p| m.make(&p, Some(1000.0)));
                }
            }
        }
        assert!(parse(&good[..good.len() / 2], Path::new("."), "x".into()).is_err());
        assert!(parse(b"PK\x03\x04", Path::new("."), "x".into()).is_err());
    }
}
