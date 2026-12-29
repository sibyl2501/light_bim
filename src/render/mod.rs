//! レンダリング：建物の形状と素材から、光の反射を計算した画像を作る。
//! 計算はGPUで少しずつ進め、その間も画面の操作を続けられる。

pub mod bvh;
mod rays;
pub mod sights;
pub mod sun;
pub mod town;
mod worker;

use crate::camera::Camera;
use crate::derive::Model;
use crate::engine::Gpu;
use crate::geometry::{self, Kind, LAMP, LAMP_WHITE};
use crate::palette::{LOOKS, Row};
use crate::parts::Part;
use crate::model::Shape;
use crate::scene::{Instance, Scene};
use anyhow::{Context, Result};
use bvh::Node;
use glam::{Vec2, Vec3};
use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;
pub use worker::Worker;

/// 作る画像と光の条件
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Settings {
    pub width: u32,
    pub height: u32,
    /// 1画素あたりの標本の数
    pub samples: u32,
    /// 反射を追う回数
    pub bounces: u32,
    /// レンズの焦点距離（縦24mmの撮像面に換算、mm）
    pub lens: f32,
    /// 縦の線を平行にそろえる（建築写真のあおり）
    pub upright: bool,
    pub latitude: f64,
    pub longitude: f64,
    pub month: u32,
    pub day: u32,
    pub hour: f64,
    /// 建物の +y が、真北から東へ傾いている角度（度）
    pub north: f64,
    /// 空気のかすみ。0 でなし、0.2 で約50km、1 で約10km先まで見通せる。
    pub haze: f64,
    /// 雲の量（0〜1）
    pub clouds: f32,
    /// 露出の補正（段）
    pub exposure: f32,
    /// 明るい所からにじむ光の強さ（0〜1）
    pub glow: f32,
    /// 色の鮮やかさ（1 でそのまま）
    pub vivid: f32,
    /// 日が沈んだ後の暗さを残す。None は、この設定がなかったバージョンで保存した視点。
    pub dusk: Option<bool>,
    /// ピントの合わない所のぼけ（0〜1）。レンズの口の広さに当たる。
    pub blur: f32,
    /// ピントを合わせる距離（m）。0 なら、画面の中央に写る物に合わせる。
    pub focus: f32,
    pub lamps: bool,
    /// 範囲の外に並べる想像の街並み（town.rs の番号）。建物の日当たりには影響しない。
    pub town: u32,
    /// 素材を白一色にする
    pub white: bool,
    pub denoise: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            width: 1280, height: 720, samples: 256, bounces: 6, lens: 22.0, upright: true,
            latitude: 35.68, longitude: 139.77, month: 4, day: 20, hour: 10.0, north: 0.0, haze: 1.0, clouds: 0.0,
            exposure: 0.0, glow: 0.3, vivid: 1.0, dusk: None, blur: 0.0, focus: 0.0, lamps: true, town: town::NONE, white: false, denoise: true,
        }
    }
}

impl Settings {
    /// 太陽の (高度, 方位)（度）
    pub fn sun(&self) -> (f64, f64) {
        sun::position(self.latitude, self.longitude, 9.0, sun::day_of_year(self.month, self.day), self.hour)
    }

    /// 夜の度合い。太陽の高度が6度より高ければ 0、地平線の6度下より低ければ 1。
    pub fn night(&self) -> f32 {
        let t = ((6.0 - self.sun().0) / 12.0).clamp(0.0, 1.0) as f32;
        t * t * (3.0 - 2.0 * t)
    }

    /// 保存した視点の設定 saved を呼び出す。計算にかける時間は、今の設定を使う。
    /// 「夜は暗く写す」の設定がなかったバージョンで保存した視点（dusk が None）では、鮮やかさと縦の線の補正は選んだものではなく初期値なので、これも今の設定を使う。
    pub fn recall(&self, saved: Settings) -> Settings {
        let mut s = Settings { samples: self.samples, denoise: self.denoise, bounces: self.bounces, ..saved };
        if s.dusk.is_none() {
            if s.vivid == 1.0 {
                s.vivid = self.vivid;
            }
            s.upright = self.upright;
            s.town = self.town;
            // 夜の視点は、明るさを手で下げてあるので、さらに暗くしない
            s.dusk = Some(s.night() == 0.0);
        }
        s
    }
}

/// 画像にするときに決まる値。変えても、光の計算はやり直さない。
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Tone {
    pub exposure: f32,
    pub glow: f32,
    pub vivid: f32,
    /// 夜の暗さを残す度合い（0〜1）
    pub dusk: f32,
}

impl Settings {
    pub fn tone(&self) -> Tone {
        let dusk = if self.dusk == Some(true) { self.night() } else { 0.0 };
        Tone { exposure: self.exposure, glow: self.glow, vivid: self.vivid, dusk }
    }
}

/// 形状と素材のデータ。視点や光の条件を変えても作り直さない。
pub struct World {
    nodes: Vec<Node>,
    items: Vec<Item>,
    triangles: Vec<Triangle>,
    lights: Vec<Light>,
    /// 場所ごとに、近くて明るい照明の一覧（nearby を参照）
    near: Vec<u32>,
    /// 素材の表（光の計算に使う色）
    looks: Vec<Row>,
    ground: f32,
    ground_look: u32,
    pub clip: Vec2,
    /// 画像を貼る三角形の頂点の、画像の上での位置。triangles の先頭から、3つずつ並ぶ。
    places: Vec<[f32; 2]>,
    base: Arc<Base>,
    /// GPUに送った nodes、items、triangles、places、画像の一覧、画素。送った後は、元の並びを空にする。
    sent: Option<Sent>,
    /// 街の外側に想像の建物を並べたか
    town: bool,
    /// 建物の範囲の中心と、角までの長さ
    core: [f32; 4],
}

/// GPU に送ったもの
#[derive(Clone)]
struct Sent {
    /// nodes、items、triangles、places、画像の一覧、画素
    buffers: [wgpu::Buffer; 6],
    /// 専用の回路で当たり判定をするときの、部材を並べた構造。このとき nodes には、芝の階層だけが入る。
    tlas: Option<wgpu::Tlas>,
    /// 芝の1区画の階層の先頭。なければ BOX。
    lawn: u32,
}

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Item {
    center: [f32; 3],
    root: u32,
    half: [f32; 3],
    look: u32,
    rot: [f32; 4],
}

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Triangle {
    v: [f32; 3],
    mat: u32,
    e1: [f32; 3],
    p1: u32,
    e2: [f32; 3],
    p2: u32,
}

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Light {
    at: [f32; 3],
    r: f32,
    normal: [f32; 3],
    glow: f32,
    rgb: [f32; 3],
    pad: f32,
}

/// 計算するときの1つの形状：階層と三角形と、画像の上での位置
type Mesh = (Vec<Node>, Vec<Triangle>, Vec<[f32; 2]>);

const BOX: u32 = u32::MAX;
/// 部材の種類の番号（side）で、街の外側の想像の建物を表すもの
const TOWN: u32 = 3;

/// 形ごとの階層と三角形のうち、位置を探すための表。GPU に送ったデータと一緒に、次の World へ引き継げる。
struct Base {
    /// 部材の階層のために空けてある節の数。形ごとの階層は、その後に並ぶ。
    room: u32,
    /// 形の番号から、形と、その階層の先頭（room から数える）を引く表。面積のない面だけの形には階層がない。
    roots: HashMap<u32, (Arc<Shape>, Option<u32>)>,
    /// 芝の1区画の階層の先頭。なければ BOX。
    lawn: u32,
    /// 貼る画像と、画像を貼る三角形の数
    images: Vec<Arc<crate::asset::Texture>>,
    mapped: u32,
    /// 形の階層の先頭から、三角形の範囲と素材を引く表
    marks: HashMap<u32, rays::Mark>,
    /// 専用の回路で当たり判定をするときの、形ごとの構造
    shapes: Option<rays::Shapes>,
}

/// World を作る材料。すぐに写し取れるので、作る処理は別のスレッドに任せられる。
pub struct Stock {
    /// 部材と、部材ごとに決まる番号
    list: Vec<(Instance, u32)>,
    /// 隠した部材も含めた、部材の数
    all: usize,
    model: Arc<Model>,
    looks: Vec<Row>,
    images: Vec<Arc<crate::asset::Texture>>,
    clip: Vec2,
    ground: f32,
    town: u32,
}

/// 部材を並べた結果
struct Placed {
    /// 部材の階層
    tree: Vec<Node>,
    /// root は、形ごとの階層の先頭から数えた位置
    items: Vec<Item>,
    lights: Vec<Light>,
    ground: f32,
    ground_look: u32,
    town: bool,
    core: [f32; 4],
}

impl Stock {
    /// hidden は隠す分類、clip は表示する高さの範囲、ground は地面の高さ（m）。
    /// town は、範囲の外に並べる想像の街並み（town.rs の番号）で、切断して見せるときは並べない。
    pub fn new(scene: &Scene, model: &Model, hidden: u32, clip: Vec2, ground: f32, town: u32) -> Stock {
        let list = (0..scene.chunks.len())
            .flat_map(|c| scene.chunk_range(c))
            .map(|k| (scene.instances[k], tag(scene.ids.get(k).copied().unwrap_or(k as u32))))
            .filter(|(i, _)| hidden >> i.category() & 1 == 0)
            .collect();
        Stock { list, all: (0..scene.chunks.len()).map(|c| scene.chunk_range(c).len()).sum(), model: model.share(), looks: scene.looks.iter().map(|l| l.linear()).collect(), images: scene.images.clone(), clip, ground, town }
    }

    /// World を作り、GPU へ送る。old は前に作ったもので、形が同じなら、形ごとの階層と三角形を使い回す。
    pub fn send(mut self, gpu: &Gpu, old: Option<Arc<World>>) -> Result<World> {
        let ids = self.ids();
        let world = match old.filter(|o| self.fits(o, &ids)).and_then(|o| self.rearrange(gpu, &o)) {
            Some(w) => w,
            // 使い回せない前の World は、ここまでに破棄している。2つ分のメモリを同時に使わないため。
            None => self.fresh(&ids, Some(gpu))?,
        };
        // 計算の手順の準備にも時間がかかるので、ここで済ませておく
        give_back();
        gpu.programs.get_or_init(|| Programs::new(gpu)).trace(gpu, world.base.mapped > 0, world.town);
        Ok(world)
    }

    /// World を手元に作る。光線の行き先を CPU で調べるときに使い、GPU へは World::load か Render を作るときに送る。
    pub fn make(mut self) -> Result<World> {
        let ids = self.ids();
        self.fresh(&ids, None)
    }

    /// 使っている形の番号
    fn ids(&self) -> Vec<u32> {
        let mut ids: Vec<u32> = self.list.iter().filter(|i| !i.0.is_box()).map(|i| i.0.shape).collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    /// 使う形と画像が、すべて前の World に含まれているか
    fn fits(&self, old: &World, ids: &[u32]) -> bool {
        let base = &old.base;
        let images = base.images.len() == self.images.len() && base.images.iter().zip(&self.images).all(|(a, b)| Arc::ptr_eq(a, b));
        old.sent.is_some() && images && ids.iter().all(|id| base.roots.get(id).is_some_and(|r| Arc::ptr_eq(&r.0, &self.model.shape(*id))))
    }

    /// 前の World の形はそのままにして、部材だけを並べ直す。前より多くて階層が入らないときなどは None。
    fn rearrange(&mut self, gpu: &Gpu, old: &World) -> Option<World> {
        let sent = old.sent.as_ref()?;
        let mut p = self.place(&old.base.roots)?;
        if p.tree.len() > old.base.room as usize || old.base.lawn == BOX && self.lawned(&p) || sent.tlas.is_some() != gpu.rays {
            return None;
        }
        p.items.iter_mut().filter(|i| i.root != BOX).for_each(|i| i.root += old.base.room);
        if let Some(shapes) = &old.base.shapes {
            let tlas = shapes.place(gpu, &old.base.marks, &mut p.items, &self.looks)?;
            let mut buffers = sent.buffers.clone();
            buffers[1] = filled(gpu, "items", bytemuck::cast_slice(&std::mem::take(&mut p.items)));
            return Some(self.world(p, old.base.clone(), Some(Sent { buffers, tlas: Some(tlas), lawn: sent.lawn })));
        }
        let lawn = sent.lawn;
        let sent = &sent.buffers;
        // 前の World は、まだ計算に使われていることがあるので、書き換えずに複製する
        let nodes = gpu.buffer("nodes", sent[0].size(), wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
        let from = old.base.room as u64 * size_of::<Node>() as u64;
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&sent[0], from, &nodes, from, sent[0].size() - from);
        gpu.submit(encoder.finish());
        gpu.queue.write_buffer(&nodes, 0, bytemuck::cast_slice(&p.tree));
        let items = filled(gpu, "items", bytemuck::cast_slice(&p.items));
        let [_, _, triangles, places, maps, texels] = sent.clone();
        p.items = vec![];
        Some(self.world(p, old.base.clone(), Some(Sent { buffers: [nodes, items, triangles, places, maps, texels], tlas: None, lawn })))
    }

    /// 形ごとの階層と三角形から、すべて作る。gpu があれば、作ったものから GPU へ送り、手元には残さない。
    fn fresh(&mut self, ids: &[u32], gpu: Option<&Gpu>) -> Result<World> {
        let mut meshes: Vec<(u32, Arc<Shape>, Mesh)> = ids.par_iter().map(|id| self.model.shape(*id)).map(|s| (0, s.clone(), mesh(&s))).collect();
        meshes.iter_mut().zip(ids).for_each(|(m, id)| m.0 = *id);
        // 画像を貼る形を先に並べ、番号だけで見分けられるようにする
        meshes.sort_by_key(|m| m.2.2.is_empty());
        let mut n = 0;
        let mut roots = HashMap::with_capacity(meshes.len());
        for (id, shape, (tree, tris, _)) in &meshes {
            // 面積のない面だけの部材には、描く三角形がない。残すと、光線を追う処理が終わらなくなる。
            roots.insert(*id, (shape.clone(), (!tris.is_empty()).then_some(n)));
            n += tree.len() as u32;
        }
        let mut p = self.place(&roots).context("描く部材がありません")?;
        // 部材の階層の節は、部材の数の2倍より少ない。隠した部材を後で出しても入るように、全部材の分を空けておく。
        let room = p.tree.len().max(self.all * 2) as u32;
        p.items.iter_mut().filter(|i| i.root != BOX).for_each(|i| i.root += room);
        let mut first = 0;
        let marks: HashMap<u32, rays::Mark> = meshes.iter().filter_map(|(id, _, (_, tris, _))| {
            let mark = roots[id].1.map(|r| (r + room, rays::Mark::new(first, tris)));
            first += tris.len() as u32;
            mark
        }).collect();
        // 専用の回路を使うなら、形ごとの構造と、部材を並べた構造を作る。自前の階層は、芝の分だけを送る。
        let hard = gpu.filter(|g| g.rays);
        let shapes = hard.map(|g| {
            let tris = meshes.iter().filter_map(|(id, _, m)| Some((roots[id].1? + room, &m.1[..])));
            rays::Shapes::new(g, &marks, &p.items, &self.looks, tris)
        }).transpose()?;
        let tlas = match (hard, &shapes) {
            (Some(g), Some(s)) => Some(s.place(g, &marks, &mut p.items, &self.looks).context("部材を並べられない")?),
            _ => None,
        };
        let mut meshes: Vec<Mesh> = meshes.into_iter().map(|m| m.2).collect();
        if tlas.is_some() {
            meshes.iter_mut().for_each(|m| m.0 = vec![]);
            p.tree = vec![];
        }
        // 芝のある敷地では、近くの地面に敷く芝を1区画だけ持つ
        let lawn = if self.lawned(&p) { room + n } else { BOX };
        if lawn != BOX {
            meshes.push(pack(&crate::foliage::lawn()));
        }
        // 大きさは先に分かるので、1度で確保する
        let sum = |len: fn(&Mesh) -> usize| meshes.iter().map(len).sum::<usize>();
        let space = if tlas.is_some() { 0 } else { room as usize };
        let mut nodes = Joined::new(gpu, "nodes", space + sum(|m| m.0.len()));
        let (mut triangles, mut places) = (Joined::new(gpu, "triangles", sum(|m| m.1.len()).max(1)), Joined::new(gpu, "places", sum(|m| m.2.len())));
        nodes.extend(std::mem::take(&mut p.tree));
        nodes.extend((nodes.len()..space).map(|_| bytemuck::Zeroable::zeroed()));
        for (tree, tris, uv) in meshes {
            let (n, t) = (nodes.len() as u32, triangles.len() as u32);
            nodes.extend(tree.into_iter().map(|mut k| {
                k.first += if k.count > 0 { t } else { n };
                k
            }));
            triangles.extend(tris);
            places.extend(uv);
        }
        if triangles.len() == 0 {
            triangles.extend([bytemuck::Zeroable::zeroed()]);
        }
        let base = Base { room, roots, lawn, images: std::mem::take(&mut self.images), mapped: places.len() as u32 / 3, marks, shapes };
        let mut world = self.world(p, base.into(), None);
        let (nodes, triangles, places) = (nodes.finish(), triangles.finish(), places.finish());
        match gpu {
            Some(gpu) => {
                let [maps, texels] = world.pictures(gpu);
                let items = filled(gpu, "items", bytemuck::cast_slice(&std::mem::take(&mut world.items)));
                let buffers = [nodes.1, Some(items), triangles.1, places.1, Some(maps), Some(texels)].map(|b| b.expect("GPU へ送っている"));
                let lawn = if tlas.is_some() && lawn != BOX { 0 } else { lawn };
                world.sent = Some(Sent { buffers, tlas, lawn });
            }
            None => (world.nodes, world.triangles, world.places) = (nodes.0, triangles.0, places.0),
        }
        Ok(world)
    }

    fn world(&mut self, p: Placed, base: Arc<Base>, sent: Option<Sent>) -> World {
        World {
            nodes: vec![], items: p.items, triangles: vec![], places: vec![], near: nearby(&p.lights), lights: p.lights, looks: std::mem::take(&mut self.looks),
            ground: p.ground, ground_look: p.ground_look, clip: self.clip, town: p.town, core: p.core, base, sent,
        }
    }

    /// 地面か部材に、芝を敷くか
    fn lawned(&self, p: &Placed) -> bool {
        let grass = |look: u32| self.looks.get(look as usize).is_some_and(|l| l.pattern == crate::palette::Pattern::Grass as u32);
        grass(p.ground_look) || p.items.iter().any(|i| grass(i.look & 255))
    }

    /// 部材を並べ、その階層を作る。描く部材がなければ None。
    fn place(&self, roots: &HashMap<u32, (Arc<Shape>, Option<u32>)>) -> Option<Placed> {
        let (mut list, mut tags): (Vec<_>, Vec<_>) = self.list.iter().filter(|i| i.0.is_box() || roots[&i.0.shape].1.is_some()).copied().unzip();
        if list.is_empty() {
            return None;
        }
        let model = &*self.model;
        let core = town::core(&list);
        // 想像の建物は、本物の部材の後に並べて見分ける
        let real = list.len();
        if self.town != town::NONE && self.clip == crate::engine::NO_CLIP {
            list.extend(town::beyond(self.town, &list, model, self.ground));
            tags.extend((real..list.len()).map(|k| tag(k as u32)));
        }
        let boxes: Vec<_> = list.iter().map(|i| (Vec3::from(i.center) - i.world_half(), Vec3::from(i.center) + i.world_half())).collect();
        // 部材ごとに向きを変えて調べ直すので、葉には1つだけ入れる（2つより、室内で7〜9%速い）
        let (tree, order) = bvh::build(&boxes, 1);
        let mut lights = vec![];
        let (ground, ground_look) = ground(&list, model, self.ground);
        let items: Vec<Item> = order
            .iter()
            .map(|k| {
                let i = &list[*k as usize];
                let look = i.style & 255;
                if !i.is_box() {
                    let s = &roots[&i.shape].0;
                    if s.kind == Kind::Part {
                        if let Some(p) = Part::from_u8(s.params[3] as u8).filter(|p| p.light()) {
                            lights.push(light(p, i.center.into(), i.half.into()));
                        }
                    }
                }
                let side = if *k as usize >= real { TOWN } else { side(i.category()) };
                let root = if i.is_box() { None } else { roots[&i.shape].1 };
                Item { center: i.center, root: root.unwrap_or(BOX), half: i.half, look: look | side << 8 | tags[*k as usize] << 16, rot: i.rot }
            })
            .collect();
        Some(Placed { tree, items, lights, ground, ground_look, town: list.len() > real, core })
    }
}

impl World {
    /// hidden は隠す分類、clip は表示する高さの範囲、ground は地面の高さ（m）
    pub fn new(scene: &Scene, model: &Model, hidden: u32, clip: Vec2, ground: f32) -> Result<World> {
        World::with_town(scene, model, hidden, clip, ground, town::NONE)
    }

    /// 範囲の外に、想像の街並み（town.rs の番号）も並べる。切断して見せるときは並べない。
    pub fn with_town(scene: &Scene, model: &Model, hidden: u32, clip: Vec2, ground: f32, town: u32) -> Result<World> {
        Stock::new(scene, model, hidden, clip, ground, town).make()
    }

    /// 形状をGPUに送り、手元の並びを捨てる。視点を変えて何度も計算するとき、メモリの使用量が半分になり、送り直しも要らない。
    pub fn load(&mut self, gpu: &Gpu) -> Result<()> {
        if self.sent.is_none() {
            self.sent = Some(self.upload(gpu)?);
            (self.nodes, self.items, self.triangles, self.places) = (vec![], vec![], vec![], vec![]);
            give_back();
        }
        Ok(())
    }

    /// 手元の並びを GPU へ送る
    fn upload(&self, gpu: &Gpu) -> Result<Sent> {
        let [maps, texels] = self.pictures(gpu);
        let (mut items, mut nodes, mut lawn) = (std::borrow::Cow::from(&self.items), std::borrow::Cow::from(&self.nodes), self.base.lawn);
        let mut tlas = None;
        if gpu.rays {
            // 形は、三角形の並びの中で、先頭の番号の順に並んでいる
            let mut order: Vec<_> = self.base.marks.iter().map(|m| (m.1.first as usize, *m.0)).collect();
            order.sort_unstable();
            let end = if lawn == BOX { self.triangles.len() } else { self.triangles.len() - lawn_size() };
            let tris = order.iter().enumerate().map(|(k, (a, root))| (*root, &self.triangles[*a..order.get(k + 1).map_or(end, |n| n.0)]));
            let shapes = rays::Shapes::new(gpu, &self.base.marks, &self.items, &self.looks, tris)?;
            tlas = Some(shapes.place(gpu, &self.base.marks, items.to_mut(), &self.looks).context("部材を並べられない")?);
            nodes = if lawn == BOX { vec![] } else {
                self.nodes[lawn as usize..].iter().map(|n| Node { first: if n.count == 0 { n.first - lawn } else { n.first }, ..*n }).collect()
            }.into();
            lawn = if lawn == BOX { BOX } else { 0 };
        }
        let list: [(&str, &[u8]); 4] = [("nodes", bytemuck::cast_slice(&nodes)), ("items", bytemuck::cast_slice(&items)), ("triangles", bytemuck::cast_slice(&self.triangles)), ("places", bytemuck::cast_slice(&self.places))];
        let [nodes, items, triangles, places] = list.map(|(label, data)| filled(gpu, label, data));
        Ok(Sent { buffers: [nodes, items, triangles, places, maps, texels], tlas, lawn })
    }

    /// 計算で読むデータ。まだ送っていなければ、ここで GPU へ送る。
    fn buffers(&self, gpu: &Gpu) -> Sent {
        self.sent.clone().unwrap_or_else(|| self.upload(gpu).expect("形状を GPU へ送れない"))
    }

    /// 貼る画像の一覧と画素を GPU へ送る。画像は、送るときだけ画素に戻す。読めないものは白い1画素にする。
    fn pictures(&self, gpu: &Gpu) -> [wgpu::Buffer; 2] {
        let pixels: Vec<(u32, u32, Vec<u8>)> = self.base.images.par_iter().map(|t| t.full().unwrap_or((1, 1, vec![255; 4]))).collect();
        let mut maps: Vec<[u32; 4]> = vec![];
        let mut size = 0;
        for (w, h, _) in &pixels {
            maps.push([size, *w, *h, 0]);
            size += w * h;
        }
        let texels = gpu.buffer("texels", (size as u64 * 4).max(64), wgpu::BufferUsages::STORAGE);
        for (m, (.., data)) in maps.iter().zip(&pixels) {
            gpu.queue.write_buffer(&texels, m[0] as u64 * 4, data);
        }
        [filled(gpu, "maps", bytemuck::cast_slice(&maps)), texels]
    }

    /// 階層、部材、三角形の大きさの合計（バイト）
    pub fn bytes(&self) -> usize {
        self.sent.as_ref().map_or(size_of_val(&self.nodes[..]) + size_of_val(&self.items[..]) + size_of_val(&self.triangles[..]), |s| s.buffers[..3].iter().map(|b| b.size() as usize).sum())
    }

    /// 点 o から d の向きに進む光線が、最初に当たるまでの距離。far より遠ければ None。視点を選ぶときに使う。
    pub fn reach(&self, o: Vec3, d: Vec3, far: f32) -> Option<f32> {
        let enters = |n: &Node, o: Vec3, inv: Vec3, best: f32| {
            let (a, b) = ((Vec3::from(n.min) - o) * inv, (Vec3::from(n.max) - o) * inv);
            let (near, out) = (a.min(b).max_element(), a.max(b).min_element());
            near <= out && out > 0.0 && near < best
        };
        // 0 で割ると、面に沿った光線で判定が乱れる
        let safe = |d: Vec3| Vec3::from(d.to_array().map(|v| 1.0 / if v.abs() < 1e-9 { 1e-9 } else { v }));
        let mut best = far;
        let mut stack = vec![(0u32, None::<usize>)];
        let inv = safe(d);
        while let Some((n, item)) = stack.pop() {
            let node = &self.nodes[n as usize];
            // 部材の中では、その向きに合わせて光線を回す
            let (lo, ld, linv) = match item {
                None => (o, d, inv),
                Some(i) => {
                    let i = &self.items[i];
                    let back = glam::Quat::from_array(i.rot).inverse();
                    let ld = back * d;
                    (back * (o - Vec3::from(i.center)), ld, safe(ld))
                }
            };
            if !enters(node, lo, linv, best) {
                continue;
            }
            if node.count == 0 {
                stack.extend([(node.first, item), (node.first + 1, item)]);
                continue;
            }
            for k in node.first..node.first + node.count {
                match item {
                    None => {
                        let i = &self.items[k as usize];
                        if i.root != BOX {
                            stack.push((i.root, Some(k as usize)));
                            continue;
                        }
                        let back = glam::Quat::from_array(i.rot).inverse();
                        let (lo, linv, half) = (back * (o - Vec3::from(i.center)), safe(back * d), Vec3::from(i.half));
                        let (a, b) = ((-half - lo) * linv, (half - lo) * linv);
                        let (near, out) = (a.min(b).max_element(), a.max(b).min_element());
                        if near <= out && out > 0.0 {
                            best = best.min(near.max(0.0));
                        }
                    }
                    Some(_) => {
                        let t = &self.triangles[k as usize];
                        let (e1, e2, s) = (Vec3::from(t.e1), Vec3::from(t.e2), lo - Vec3::from(t.v));
                        let p = ld.cross(e2);
                        let det = e1.dot(p);
                        let (u, q) = (s.dot(p) / det, s.cross(e1));
                        let (v, at) = (ld.dot(q) / det, e2.dot(q) / det);
                        if det.abs() > 1e-12 && u >= 0.0 && v >= 0.0 && u + v <= 1.0 && at > 0.0 {
                            best = best.min(at);
                        }
                    }
                }
            }
        }
        (best < far).then_some(best)
    }

    pub fn triangles(&self) -> usize {
        self.sent.as_ref().map_or(self.triangles.len(), |s| s.buffers[2].size() as usize / size_of::<Triangle>())
    }
}

/// 敷地の外へ続ける地面の (高さ, 素材)。敷地の面のうち、いちばん広いものに合わせる。なければ、高さ ground の芝にする。
/// 起伏のある地形では、いちばん低い所の高さにする。
pub fn ground(list: &[Instance], model: &Model, ground: f32) -> (f32, u32) {
    let mut site = (100.0f32, ground, 20u32);
    for i in list.iter().filter(|i| i.category() == crate::derive::GROUND) {
        let area = i.half[0] * i.half[1] * 4.0;
        if area > site.0 {
            if i.is_box() {
                site = (area, i.center[2] + i.half[2] - 0.001, i.style & 255);
            } else if let Some(m) = terrain(i, model) {
                site = (area, i.center[2] - i.half[2] + 0.001, m);
            }
        }
    }
    (site.1, site.2)
}

/// 取り込んだ地形なら、表面の素材の表での位置
fn terrain(i: &Instance, model: &Model) -> Option<u32> {
    let s = model.shape(i.shape);
    if s.kind != Kind::Mesh {
        return None;
    }
    let mat = crate::asset::find(&s.params[3..]).and_then(|m| m.mat.first().copied()).unwrap_or(geometry::BASE);
    Some(if mat == geometry::BASE { i.style & 255 } else { crate::palette::of_material(mat) })
}

/// 画面の中央に写る物までの距離（m）
pub fn center_distance(scene: &Scene, model: &Model, look: &crate::engine::Look) -> f32 {
    let (dir, _, _) = look.cam.axes();
    crate::pick::pick(scene, model, look, look.cam.eye, dir).map_or(20.0, |h| h.1.distance(look.cam.eye)).max(0.3)
}

/// 部材のIDから決まる、0〜65535 の番号。続きのIDでも、似た値にならないようにする。
pub fn tag(id: u32) -> u32 {
    let h = (id ^ id >> 15).wrapping_mul(0x2C1B_3C6D);
    (h ^ h >> 12).wrapping_mul(0x297A_2D39) >> 16
}

/// 内側の仕上げを使う面：1 は壁の左の面、2 は床や屋根の下の面
fn side(category: u32) -> u32 {
    use crate::doc::Role;
    match category {
        c if c == Role::Wall as u32 => 1,
        c if [Role::Floor, Role::Roof, Role::Ceiling].iter().any(|r| *r as u32 == c) => 2,
        _ => 0,
    }
}

/// 芝の1区画の三角形の数
fn lawn_size() -> usize {
    static SIZE: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *SIZE.get_or_init(|| pack(&crate::foliage::lawn()).1.len())
}

fn mesh(s: &Shape) -> Mesh {
    let made = plant(s).unwrap_or_else(|| geometry::finest(s.kind, &s.params));
    // 取り込んだ木は、葉の塊の表面に葉を付ける
    pack(&if s.kind == Kind::Mesh { crate::foliage::clothe(made) } else { made })
}

/// 植栽なら、葉を1枚ずつ作った形
fn plant(s: &Shape) -> Option<geometry::Mesh> {
    let part = (s.kind == Kind::Part).then(|| Part::from_u8(s.params[3] as u8)).flatten()?;
    crate::foliage::grow(part, s.params[0] / 2.0, s.params[1] / 2.0, s.params[2])
}

/// レンダリングで、作図用の形 built の代わりに使う細かい形。同じ形を使うなら None。
pub fn detailed(s: &Shape, built: &geometry::Mesh) -> Option<geometry::Mesh> {
    let made = match s.kind {
        Kind::Part => plant(s)?,
        Kind::Mesh => crate::foliage::clothe(geometry::finest(s.kind, &s.params)),
        _ => return None,
    };
    (made.triangles() != built.triangles()).then_some(made)
}

/// 三角形を、計算用の階層と並びにする
fn pack(m: &geometry::Mesh) -> Mesh {
    let p = |i: u32| Vec3::from(m.pos[i as usize]);
    let list: Vec<[u32; 3]> = m.idx.chunks_exact(3).map(|t| [t[0], t[1], t[2]]).filter(|t| (p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0])).length_squared() > 1e-16).collect();
    let boxes: Vec<_> = list.iter().map(|t| {
        let [a, b, c] = t.map(p);
        (a.min(b).min(c), a.max(b).max(c))
    }).collect();
    let (nodes, order) = bvh::build(&boxes, 3);
    // 折れ目の浅い辺では、隣の面と向きを平均して、曲面を滑らかに見せる
    let flat: Vec<Vec3> = list.iter().map(|t| {
        let [a, b, c] = t.map(p);
        (b - a).cross(c - a)
    }).collect();
    let unit: Vec<Vec3> = flat.iter().map(|n| n.normalize_or_zero()).collect();
    // 頂点ごとの面の一覧を、1本の並びに詰める。頂点の数だけ小さな配列を作るより速い。
    let mut start = vec![0u32; m.pos.len() + 1];
    list.iter().flatten().for_each(|v| start[*v as usize + 1] += 1);
    for i in 1..start.len() {
        start[i] += start[i - 1];
    }
    let (mut around, mut next) = (vec![0u32; list.len() * 3], start.clone());
    for (n, t) in list.iter().enumerate() {
        for v in t {
            around[next[*v as usize] as usize] = n as u32;
            next[*v as usize] += 1;
        }
    }
    let smooth = |n: usize, v: u32| {
        let own = unit[n];
        let near = &around[start[v as usize] as usize..start[v as usize + 1] as usize];
        let sum: Vec3 = near.iter().map(|k| *k as usize).filter(|k| unit[*k].dot(own) > 0.77).map(|k| flat[k]).sum();
        pack_normal(sum.normalize_or(own))
    };
    let tris = order.iter().map(|i| {
        let t = list[*i as usize];
        let [a, b, c] = t.map(p);
        let mat = m.mat.get(t[0] as usize).copied().unwrap_or(0) as u32;
        // 向きを持つ形では、そのまま使う
        let n = t.map(|v| m.normal.get(v as usize).copied().unwrap_or_else(|| smooth(*i as usize, v)));
        Triangle { v: a.into(), mat: mat | n[0] << 8, e1: (b - a).into(), p1: n[1], e2: (c - a).into(), p2: n[2] }
    }).collect();
    let uv = if m.uv.is_empty() { vec![] } else { order.iter().flat_map(|i| list[*i as usize]).map(|v| m.uv[v as usize]).collect() };
    (nodes, tris, uv)
}

/// 向きを24ビットに収める（八面体に展開した位置を12ビットずつ）
pub fn pack_normal(n: Vec3) -> u32 {
    let k = n.abs().element_sum().max(1e-9);
    let mut p = Vec2::new(n.x, n.y) / k;
    if n.z < 0.0 {
        let sign = |v: f32| if v >= 0.0 { 1.0 } else { -1.0 };
        p = Vec2::new((1.0 - p.y.abs()) * sign(p.x), (1.0 - p.x.abs()) * sign(p.y));
    }
    let q = |v: f32| ((v * 0.5 + 0.5) * 4095.0).round() as u32;
    q(p.x) | q(p.y) << 12
}

/// pack_normal で収めた向きを、左右に反転する
pub fn mirror_normal(v: u32) -> u32 {
    let mut p = Vec2::new((v & 4095) as f32, (v >> 12 & 4095) as f32) / 4095.0 * 2.0 - 1.0;
    let z = 1.0 - p.x.abs() - p.y.abs();
    if z < 0.0 {
        let sign = |v: f32| if v >= 0.0 { 1.0 } else { -1.0 };
        p = Vec2::new((1.0 - p.y.abs()) * sign(p.x), (1.0 - p.x.abs()) * sign(p.y));
    }
    pack_normal(Vec3::new(-p.x, p.y, z).normalize_or(Vec3::Z))
}

/// 1区画に入れる照明の数の上限と、この数までは区画に分けない照明の数
const NEAR: usize = 24;
const FEW: usize = 32;

/// 区画の数の上限と、区画の高さ（m）
const CELLS: f32 = 65_536.0;
const STEP: f32 = 4.0;
/// 照明を探すときの、大きな区画の幅（m）
const BLOCK: f32 = 48.0;

/// 照明 l が、a から b までの区画を照らす明るさの目安
fn shine(l: &Light, a: Vec3, b: Vec3) -> f32 {
    let p = Vec3::from(l.at);
    let far = p.distance_squared(p.clamp(a, b)).max(4.0);
    // 下を向いた照明は、それより上を照らさず、真横に近い向きには弱い
    let used = if l.normal[2] < -0.5 { ((p.z - a.z) / far.sqrt()).clamp(0.0, 1.0) } else { 1.0 };
    used * l.glow * l.r * l.r / far
}

/// 照明を近いものどうしでまとめた階層。暗いまとまりは、中の照明を1つずつ調べずに除ける。
struct Lamps<'a> {
    lights: &'a [Light],
    nodes: Vec<Node>,
    order: Vec<u32>,
    /// 節ごとの、最も強い照明の強さと、下を向いた照明だけかどうか
    most: Vec<(f32, bool)>,
}

impl Lamps<'_> {
    fn new(lights: &[Light]) -> Lamps<'_> {
        let points: Vec<(Vec3, Vec3)> = lights.iter().map(|l| (l.at.into(), l.at.into())).collect();
        let (nodes, order) = bvh::build(&points, 8);
        let mut most = vec![(0.0, true); nodes.len()];
        // 子の番号は親より大きいので、後ろから求める
        for (n, k) in nodes.iter().enumerate().rev() {
            let first = k.first as usize;
            let join = |a: (f32, bool), b: (f32, bool)| (a.0.max(b.0), a.1 && b.1);
            most[n] = if k.count == 0 {
                join(most[first], most[first + 1])
            } else {
                order[first..first + k.count as usize].iter().map(|i| &lights[*i as usize]).map(|l| (l.glow * l.r * l.r, l.normal[2] < -0.5)).fold((0.0, true), join)
            };
        }
        Lamps { lights, nodes, order, most }
    }

    /// 節 n の照明が、a から b までの区画を照らす明るさの上限（shine がこれを超えることはない）
    fn limit(&self, n: usize, a: Vec3, b: Vec3) -> f32 {
        let (lo, hi) = (Vec3::from(self.nodes[n].min), Vec3::from(self.nodes[n].max));
        let far = (lo - b).max(a - hi).max(Vec3::ZERO).length_squared().max(4.0);
        let (most, down) = self.most[n];
        let used = if down { ((hi.z - a.z) / far.sqrt()).clamp(0.0, 1.0) } else { 1.0 };
        used * most / far
    }

    /// a から b までの区画を明るく照らす照明を、全体から明るい順に NEAR 個選ぶ
    fn brightest(&self, a: Vec3, b: Vec3) -> Vec<u32> {
        let mut best: Vec<(f32, u32)> = Vec::with_capacity(NEAR + 1);
        let mut stack = vec![(f32::MAX, 0)];
        while let Some((limit, n)) = stack.pop() {
            if best.len() == NEAR && limit <= best[NEAR - 1].0 {
                continue;
            }
            let k = self.nodes[n];
            let first = k.first as usize;
            if k.count == 0 {
                // 明るい方を先に調べると、もう一方を除きやすい
                let mut kids = [first, first + 1].map(|n| (self.limit(n, a, b), n));
                kids.sort_by(|a, b| a.0.total_cmp(&b.0));
                stack.extend(kids);
                continue;
            }
            for i in &self.order[first..first + k.count as usize] {
                let s = shine(&self.lights[*i as usize], a, b);
                let at = best.partition_point(|l| l.0 >= s);
                if at < NEAR {
                    best.insert(at, (s, *i));
                    best.truncate(NEAR);
                }
            }
        }
        best.into_iter().map(|l| l.1).collect()
    }
}

/// 空間を格子に分け、区画ごとに、そこを明るく照らす照明を NEAR 個まで選んだ表。
/// 街や高層ビルのように照明が多いとき、遠い照明や別の階の照明ばかりが選ばれて、画像が粗くなるのを防ぐ。
/// 並びは、横、縦、高さの区画の数、原点の x、y、z、区画の幅、区画の高さ（ここまで8つ）の後に、区画ごとの個数と照明の番号。
fn nearby(lights: &[Light]) -> Vec<u32> {
    if lights.len() <= FEW {
        return vec![0; 8];
    }
    let (lo, hi) = lights.iter().fold((Vec3::MAX, Vec3::MIN), |(l, h), i| (l.min(i.at.into()), h.max(i.at.into())));
    let (lo, hi) = (lo - Vec3::new(40.0, 40.0, 10.0), hi + Vec3::new(40.0, 40.0, 1.0));
    let tall = STEP.max((hi.z - lo.z) / 80.0);
    let high = ((hi.z - lo.z) / tall).ceil();
    // 照明が少なければ、表も小さくする
    let most = (lights.len() as f32 * 16.0).clamp(1024.0, CELLS);
    let size = (((hi - lo).x * (hi - lo).y * high / most).sqrt()).max(6.0);
    let n = ((hi - lo) / Vec3::new(size, size, tall)).ceil().as_uvec3();
    let mut out = vec![n.x, n.y, n.z, lo.x.to_bits(), lo.y.to_bits(), lo.z.to_bits(), size.to_bits(), tall.to_bits()];
    // 照明を大きな区画に分けておき、近い所だけを調べる
    let block = |p: Vec3| ((p - lo) / Vec3::new(BLOCK, BLOCK, BLOCK * 0.6)).floor().as_ivec3();
    let mut blocks: HashMap<glam::IVec3, Vec<u32>> = HashMap::new();
    for (i, l) in lights.iter().enumerate() {
        blocks.entry(block(l.at.into())).or_default().push(i as u32);
    }
    let lamps = Lamps::new(lights);
    let cells: Vec<Vec<u32>> = (0..n.x * n.y * n.z).into_par_iter().map(|k| {
        let a = lo + Vec3::new((k % n.x) as f32, (k / n.x % n.y) as f32, (k / (n.x * n.y)) as f32) * Vec3::new(size, size, tall);
        let b = a + Vec3::new(size, size, tall);
        let mid = block((a + b) / 2.0);
        let pool: Vec<u32> = (-1..=1).flat_map(|x| (-1..=1).flat_map(move |y| (-1..=1).map(move |z| glam::IVec3::new(x, y, z)))).filter_map(|d| blocks.get(&(mid + d))).flatten().copied().collect();
        let mut cell = vec![NEAR as u32];
        if pool.len() < NEAR {
            // 近くだけでは足りないので、全体から選ぶ
            cell.extend(lamps.brightest(a, b));
        } else {
            let mut list: Vec<(f32, u32)> = pool.into_iter().map(|i| (shine(&lights[i as usize], a, b), i)).collect();
            list.select_nth_unstable_by(NEAR - 1, |a, b| b.0.total_cmp(&a.0));
            cell.extend(list[..NEAR].iter().map(|l| l.1));
        }
        cell
    }).collect();
    out.extend(cells.into_iter().flatten());
    out
}

/// 部品の下の面のすぐ下
fn below_(center: Vec3, half: Vec3) -> Vec3 {
    center - Vec3::Z * (half.z + 0.01)
}

/// 照明器具の光源。glow は、日の当たる面の明るさ（約10万ルクス）を基準にした値。
fn light(p: Part, center: Vec3, half: Vec3) -> Light {
    let rgb = LOOKS[crate::palette::of_material(if p.cool() { LAMP_WHITE } else { LAMP }) as usize].linear();
    // 範囲に並べた照明は、合計の光束が同じ、1枚の円い光源で表す
    let sheet = |lux: f32| {
        // lux は、器具から出る光束を、照らす床の面積で割った値
        let r = half.x.min(half.y) * 0.8;
        (below_(center, half), r, Vec3::NEG_Z, 2.34e-5 * lux * half.x * half.y * 4.0 / (r * r))
    };
    let below = below_(center, half);
    let (at, r, normal, glow) = match p {
        // 光束 800 / 4000 / 1000 ルーメンの器具に相当
        Part::Downlight | Part::CoolDownlight => (below, half.x * 0.8, Vec3::NEG_Z, 5.2),
        Part::CeilingLight => (below, half.x * 0.8, Vec3::NEG_Z, 1.2),
        // 壁付けの灯具と庭園灯：光る部分の中心から、全方向を照らす
        Part::Panel => (below, half.x.min(half.y) * 0.9, Vec3::NEG_Z, 2.6),
        // 5200 ルーメンのライン照明、スポットライト3灯、高天井用。光る面から下を照らす。
        Part::LineLight => (below, half.y.max(half.x * 0.32), Vec3::NEG_Z, 4.4),
        Part::Spots => (below, half.y * 0.8, Vec3::NEG_Z, 26.0),
        Part::HighBay => (below, half.x * 0.9, Vec3::NEG_Z, 12.0),
        Part::Chandelier => (center - Vec3::Z * half.z * 0.25, half.x * 0.5, Vec3::ZERO, 0.55),
        Part::LightRows => sheet(1500.0),
        Part::LightGrid => sheet(900.0),
        // 足元灯と投光器は、正面の向きが部材ごとに違うので、全方向を照らす小さな光源で表す
        Part::FootLight => (center, half.x * 0.6, Vec3::ZERO, 0.12),
        Part::Floodlight => (center + Vec3::Z * (half.z + half.x * 0.5), half.x * 0.4, Vec3::ZERO, 3.0),
        // 街路灯：腕の先から下を照らす
        Part::StreetLamp => (center + Vec3::Z * (half.z - 0.12), 0.14, Vec3::NEG_Z, 9.0),
        Part::Bracket => (center - Vec3::Z * 0.0, half.x * 0.9, Vec3::ZERO, 0.7),
        Part::Bollard | Part::CoolBollard => (center + Vec3::Z * half.z * 0.75, half.x * 0.6, Vec3::ZERO, 0.6),
        // 光る部分を包む球より少し大きい所から照らし、自分の形で影を作らないようにする
        Part::Lantern => (center + Vec3::Z * half.z * 0.1, half.x * 1.5, Vec3::ZERO, 0.09),
        Part::FloorLamp => (center + Vec3::Z * half.z * 0.80, half.x * 1.15, Vec3::ZERO, 0.16),
        Part::Globe => (center - Vec3::Z * (half.z - half.x.min(half.z * 0.8)), half.x * 1.03, Vec3::ZERO, 0.42),
        Part::Candles => (center + Vec3::Z * half.z * 0.96, 0.05, Vec3::ZERO, 0.45),
        Part::FirePit => (center + Vec3::Z * half.z * 0.85, half.x * 0.45, Vec3::ZERO, 0.5),
        Part::DeskLamp => (center + Vec3::Z * half.z * 0.42, half.x * 0.32, Vec3::ZERO, 1.3),
        _ => {
            let shade = (half.x * 1.1).min(half.z);
            (center - Vec3::Z * (half.z - shade * 0.42), half.x * 0.28, Vec3::ZERO, 1.7)
        }
    };
    Light { at: at.into(), r, normal: normal.into(), glow, rgb, pad: 0.0 }
}

/// GPU に渡す計算の条件。trace.wgsl と finish.wgsl の Setup と、項目の順と大きさをそろえる。
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Setup {
    eye: [f32; 3],
    frame: u32,
    front: [f32; 3],
    bounces: u32,
    right: [f32; 3],
    lights: u32,
    up: [f32; 3],
    white: u32,
    sun: [f32; 3],
    sun_size: f32,
    sunlight: [f32; 3],
    ground: f32,
    clip: [f32; 2],
    size: [u32; 2],
    row: u32,
    rows: u32,
    ground_look: u32,
    lamp_gain: f32,
    exposure: f32,
    denoise: u32,
    passes: u32,
    clouds: f32,
    lawn: u32,
    /// レンズの開口の半径と、ピントの距離（m）
    lens: f32,
    focus: f32,
    glow: f32,
    mapped: u32,
    vivid: f32,
    dusk: f32,
    pad: u32,
    core: [f32; 4],
}

/// 進行中のレンダリング
pub struct Render {
    pub settings: Settings,
    /// 今の画像に使う明るさ。計算を始めた後に変えられるので、settings とは別に持つ。
    tone: Tone,
    setup: Setup,
    #[cfg(test)]
    total: wgpu::Buffer,
    #[cfg(test)]
    guide: wgpu::Buffer,
    uniform: wgpu::Buffer,
    trace: wgpu::ComputePipeline,
    trace_bind: wgpu::BindGroup,
    finish: [wgpu::ComputePipeline; 7],
    /// 準備・平滑化・測光・現像に使う組。平滑化は往復で2つ。
    finish_bind: Vec<wgpu::BindGroup>,
    steps: Vec<wgpu::Buffer>,
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    /// 終わった標本の数と、次の標本で計算する行
    pub done: u32,
    row: u32,
    /// 1回に計算する行数。かかった時間に合わせて変える。
    rows: u32,
    pub started: Instant,
    pub seconds: f32,
}

const SMOOTH: usize = 5;

/// GPUで動かす計算の手順。用意に時間がかかるので、1度だけ作り、視点を変えても使い回す。
pub struct Programs {
    first: wgpu::BindGroupLayout,
    /// 画像を貼った形の有無（1の位）と、街の外側の建物の有無（2の位）ごとの計算。使わない処理を含まない分だけ速い。
    trace: [std::sync::OnceLock<wgpu::ComputePipeline>; 4],
    second: wgpu::BindGroupLayout,
    finish: [wgpu::ComputePipeline; 7],
}

/// 計算の手順を1つ作る
fn pipeline(device: &wgpu::Device, module: &wgpu::ShaderModule, layout: &wgpu::BindGroupLayout, entry: &str) -> wgpu::ComputePipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(layout)], immediate_size: 0 });
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(entry),
        layout: Some(&layout),
        module,
        entry_point: Some(entry),
        compilation_options: Default::default(),
        cache: None,
    })
}

fn module(device: &wgpu::Device, label: &str, source: String) -> wgpu::ShaderModule {
    device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(label), source: wgpu::ShaderSource::Wgsl(source.into()) })
}

impl Programs {
    /// 光を追う計算と、画像に仕上げる計算の、バッファの割り当てを決める。writes は、計算が書き込むバッファの番号。
    fn new(gpu: &Gpu) -> Programs {
        let device = &gpu.device;
        let layout = |n: u32, writes: &[u32], image: bool| {
            let mut entries: Vec<_> = (0..n)
                .map(|binding| wgpu::BindGroupLayoutEntry {
                    binding,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: if image && binding == 6 {
                        wgpu::BindingType::StorageTexture {
                            access: wgpu::StorageTextureAccess::WriteOnly,
                            format: wgpu::TextureFormat::Rgba8Unorm,
                            view_dimension: wgpu::TextureViewDimension::D2,
                        }
                    } else {
                        wgpu::BindingType::Buffer {
                            ty: if binding == 0 || image && binding == 7 {
                                wgpu::BufferBindingType::Uniform
                            } else {
                                wgpu::BufferBindingType::Storage { read_only: !writes.contains(&binding) }
                            },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        }
                    },
                    count: None,
                })
                .collect();
            if !image && gpu.rays {
                entries.push(wgpu::BindGroupLayoutEntry { binding: n, visibility: wgpu::ShaderStages::COMPUTE, ty: wgpu::BindingType::AccelerationStructure { vertex_return: false }, count: None });
            }
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &entries })
        };
        let first = layout(13, &[7, 8], false);
        let second = layout(8, &[4, 5], true);
        let finish_module = module(device, "finish", format!("{}{}", crate::palette::TONE, include_str!("finish.wgsl")));
        let finish = ["prepare", "smooth_", "measure", "develop", "bright", "spread_x", "spread_y"].map(|e| pipeline(device, &finish_module, &second, e));
        Programs { first, trace: Default::default(), second, finish }
    }

    /// 光を追う手順。初めて使うときに作る。
    fn trace(&self, gpu: &Gpu, mapped: bool, town: bool) -> wgpu::ComputePipeline {
        let make = || {
            let device = &gpu.device;
            let (head, search) = if gpu.rays { ("enable wgpu_ray_query;\n", include_str!("rays.wgsl")) } else { ("", include_str!("search.wgsl")) };
            let source = head.to_string() + &crate::palette::shared() + &format!("const MAPPED = {mapped};\nconst TOWN = {town};\n") + crate::palette::SURFACE + crate::palette::SKY + include_str!("trace.wgsl") + search;
            pipeline(device, &module(device, "trace", source), &self.first, "main")
        };
        self.trace[mapped as usize + 2 * town as usize].get_or_init(make).clone()
    }
}

/// 使い終えたメモリを、すぐにmacOSへ返す。大きな作業領域を捨てた後に呼ぶ。
pub fn give_back() {
    #[cfg(target_os = "macos")]
    unsafe {
        unsafe extern "C" {
            fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize;
        }
        // 引数を空にすると、すべての領域から返せるだけ返す
        malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
    }
}

/// 形ごとの階層や三角形を、1本につないだもの。
///
/// GPU へ送るときは、PART の分がたまるたびに送る。街並みでは全部で約1GBになり、手元でつないでから送ると、同じ大きさのメモリがもう1つ要る。
struct Joined<'a, T> {
    /// まだ送っていない分。GPU へ送らないときは全部。
    list: Vec<T>,
    to: Option<(&'a Gpu, wgpu::Buffer)>,
    /// 送り終えた数
    sent: usize,
}

impl<'a, T: bytemuck::Pod> Joined<'a, T> {
    /// len は、つなぐものの合計の数
    fn new(gpu: Option<&'a Gpu>, label: &str, len: usize) -> Self {
        let room = if gpu.is_some() { len.min(PART / size_of::<T>()) } else { len };
        Joined { list: Vec::with_capacity(room), to: gpu.map(|g| (g, storage(g, label, len * size_of::<T>()))), sent: 0 }
    }

    fn len(&self) -> usize {
        self.sent + self.list.len()
    }

    fn extend(&mut self, items: impl IntoIterator<Item = T>) {
        for v in items {
            if self.to.is_some() && self.list.len() == PART / size_of::<T>() {
                self.send();
            }
            self.list.push(v);
        }
    }

    fn send(&mut self) {
        let Some((gpu, buffer)) = self.to.as_ref().filter(|_| !self.list.is_empty()) else { return };
        put(gpu, buffer, self.sent * size_of::<T>(), bytemuck::cast_slice(&self.list));
        self.sent += self.list.len();
        self.list.clear();
    }

    /// 手元に残したものと、GPU へ送ったもの。どちらか片方だけに内容がある。
    fn finish(mut self) -> (Vec<T>, Option<wgpu::Buffer>) {
        self.send();
        (self.list, self.to.map(|t| t.1))
    }
}

/// 一度に GPU へ送る量（バイト）。まとめて送ると、転送用に同じ大きさのメモリをもう1つ使うので、大きなデータは分けて送る。
const PART: usize = 32 << 20;

/// 計算で読むバッファ
fn storage(gpu: &Gpu, label: &str, bytes: usize) -> wgpu::Buffer {
    use wgpu::BufferUsages as U;
    let direct = if gpu.shared() { U::MAP_WRITE } else { U::empty() };
    gpu.buffer(label, bytes.max(64) as u64, U::STORAGE | U::UNIFORM | U::COPY_SRC | direct)
}

/// storage で作ったバッファの、先頭から at バイトの所に書く
fn put(gpu: &Gpu, buffer: &wgpu::Buffer, at: usize, data: &[u8]) {
    if buffer.usage().contains(wgpu::BufferUsages::MAP_WRITE) {
        let range = at as u64..(at + data.len()) as u64;
        buffer.map_async(wgpu::MapMode::Write, range.clone(), |_| ());
        // まだ計算に使っていないバッファなので、ふつうは待たずに書き込める
        let _ = gpu.device.poll(wgpu::PollType::Poll);
        let view = buffer.get_mapped_range_mut(range.clone()).or_else(|_| {
            let _ = gpu.wait();
            buffer.get_mapped_range_mut(range)
        });
        // GPU が使えなくなったときだけ、書き込む場所を得られない
        if let Ok(mut view) = view {
            view.copy_from_slice(data);
        }
        return buffer.unmap();
    }
    gpu.queue.write_buffer(buffer, at as u64, data);
    // 転送用のメモリを、次を送る前に空ける
    if data.len() > PART / 2 {
        gpu.flush();
    }
}

/// 内容を入れた、計算で読むバッファ
fn filled(gpu: &Gpu, label: &str, data: &[u8]) -> wgpu::Buffer {
    let b = storage(gpu, label, data.len());
    for (k, part) in data.chunks(PART).enumerate() {
        put(gpu, &b, k * PART, part);
    }
    b
}

impl Render {
    /// 視点と設定から、計算に使うバッファと手順を用意する
    pub fn new(gpu: &Gpu, world: &World, cam: &Camera, settings: &Settings) -> Self {
        use wgpu::BufferUsages as U;
        let device = &gpu.device;
        let s = settings;
        let (altitude, azimuth) = s.sun();
        let (table, sunlight) = sun::sky(altitude, s.haze);
        let cam = if s.upright { cam.upright() } else { *cam };
        let (dir, right, up) = cam.axes();
        let t = 12.0 / s.lens.max(5.0);
        let aspect = s.width as f32 / s.height as f32;
        let Sent { buffers: [nodes, items, triangles, places, maps, texels], tlas, lawn } = world.buffers(gpu);
        let setup = Setup {
            eye: cam.eye.into(),
            frame: 0,
            front: (dir + up * cam.shift).into(),
            bounces: s.bounces,
            right: (right * t * aspect).into(),
            lights: if s.lamps { world.lights.len() as u32 } else { 0 },
            up: (up * t).into(),
            white: s.white as u32,
            sun: sun::direction(altitude, azimuth, s.north).into(),
            sun_size: 0.0047 * (1.0 + s.haze as f32),
            sunlight,
            ground: world.ground,
            clip: world.clip.into(),
            size: [s.width, s.height],
            row: 0,
            rows: 0,
            ground_look: world.ground_look,
            lamp_gain: if s.lamps { 1.0 } else { 0.0 },
            exposure: 2f32.powf(s.exposure),
            denoise: s.denoise as u32,
            passes: SMOOTH as u32,
            clouds: s.clouds,
            lawn,
            lens: s.blur * 0.08,
            focus: if s.focus > 0.0 { s.focus } else { 8.0 },
            glow: s.glow,
            mapped: world.base.mapped,
            vivid: s.vivid,
            dusk: s.tone().dusk,
            pad: 0,
            core: world.core,
        };
        let lights = if world.lights.is_empty() { vec![bytemuck::Zeroable::zeroed()] } else { world.lights.clone() };
        let pixels = s.width as u64 * s.height as u64;
        let uniform = gpu.buffer("setup", size_of::<Setup>() as u64, U::UNIFORM);
        let inputs = [
            nodes, items, triangles,
            filled(gpu, "looks", bytemuck::cast_slice(&world.looks)),
            filled(gpu, "sky", bytemuck::cast_slice(&table)),
            filled(gpu, "lights", bytemuck::cast_slice(&lights)),
        ];
        let near = filled(gpu, "near", bytemuck::cast_slice(&world.near));
        let total = gpu.buffer("total", pixels * 16, U::STORAGE | U::COPY_SRC);
        let guide = gpu.buffer("guide", pixels * 16, U::STORAGE | U::COPY_SRC);
        // ノイズ除去をしないときは、作業用の領域を最小にする
        let work = [0, 1].map(|_| gpu.buffer("work", if s.denoise { pixels * 8 } else { (s.width.div_ceil(8) * s.height.div_ceil(8)) as u64 * 16 }, U::STORAGE));
        let meter = gpu.buffer("meter", 16, U::STORAGE);
        let programs = gpu.programs.get_or_init(|| Programs::new(gpu));
        let (first, second) = (&programs.first, &programs.second);
        let group = |layout: &wgpu::BindGroupLayout, list: Vec<wgpu::BindingResource>| {
            let entries: Vec<_> = list.into_iter().enumerate().map(|(i, resource)| wgpu::BindGroupEntry { binding: i as u32, resource }).collect();
            device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout, entries: &entries })
        };
        let mut list = vec![uniform.as_entire_binding()];
        list.extend(inputs.iter().map(|b| b.as_entire_binding()));
        list.extend([&total, &guide, &places, &maps, &texels, &near].map(|b| b.as_entire_binding()));
        list.extend(tlas.as_ref().map(|t| t.as_binding()));
        let trace_bind = group(first, list);

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render"),
            size: wgpu::Extent3d { width: s.width, height: s.height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let steps: Vec<_> = (0..SMOOTH).map(|i| filled(gpu, "step", bytemuck::cast_slice(&[1u32 << i, 0, 0, 0]))).collect();
        // 組 k は work[1-k%2] を読み、work[k%2] に書く
        let finish_bind = (0..=SMOOTH)
            .map(|k| {
                group(second, vec![
                    uniform.as_entire_binding(), total.as_entire_binding(), guide.as_entire_binding(),
                    work[1 - k % 2].as_entire_binding(), work[k % 2].as_entire_binding(), meter.as_entire_binding(),
                    wgpu::BindingResource::TextureView(&view), steps[k.saturating_sub(1)].as_entire_binding(),
                ])
            })
            .collect();
        let final_bind = group(second, vec![
            uniform.as_entire_binding(), total.as_entire_binding(), guide.as_entire_binding(),
            work[SMOOTH % 2].as_entire_binding(), work[1 - SMOOTH % 2].as_entire_binding(), meter.as_entire_binding(),
            wgpu::BindingResource::TextureView(&view), steps[0].as_entire_binding(),
        ]);
        let mut finish_bind: Vec<_> = finish_bind;
        finish_bind.push(final_bind);
        Render {
            #[cfg(test)]
            total,
            #[cfg(test)]
            guide,
            settings: s.clone(), tone: s.tone(), setup, uniform, trace: programs.trace(gpu, world.base.mapped > 0, world.town), trace_bind, finish: programs.finish.clone(), finish_bind, steps, texture, view,
            done: 0, row: 0, rows: 32.min(s.height), started: Instant::now(), seconds: 0.0,
        }
    }

    /// 終わった標本の数。計算の途中の標本は、終わった行の割合で数える。
    pub fn progress(&self) -> f32 {
        self.done as f32 + self.row as f32 / self.settings.height as f32
    }

    pub fn finished(&self) -> bool {
        self.done >= self.settings.samples
    }

    /// 次の行を計算に送る。標本が1つ増えたら true。
    fn send(&mut self, gpu: &Gpu) -> bool {
        let rows = self.rows.min(self.settings.height - self.row);
        (self.setup.frame, self.setup.row, self.setup.rows) = (self.done, self.row, rows);
        gpu.queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&self.setup));
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.trace);
            pass.set_bind_group(0, &self.trace_bind, &[]);
            pass.dispatch_workgroups(self.settings.width.div_ceil(8), rows.div_ceil(4), 1);
        }
        gpu.submit(encoder.finish());
        self.row += rows;
        if self.row < self.settings.height {
            return false;
        }
        self.row = 0;
        self.done += 1;
        true
    }

    /// 1回に計算する行数を、かかった時間 ms が目安の budget に近づくように変える
    fn adapt(&mut self, ms: f32, budget: f32) {
        let next = self.rows as f32 * (budget / ms.max(0.1)).clamp(0.5, 2.0);
        self.rows = (next as u32).clamp(4, self.settings.height);
    }

    /// 画像にするときの明るさだけを変える（計算し直さない）
    pub fn adjust(&mut self, t: Tone) {
        self.tone = t;
        self.settings.glow = t.glow;
        (self.setup.exposure, self.setup.glow, self.setup.vivid, self.setup.dusk) = (2f32.powf(t.exposure), t.glow, t.vivid, t.dusk);
    }

    /// これまでの標本から画像を作る
    pub fn develop(&mut self, gpu: &Gpu) {
        if self.done == 0 {
            return;
        }
        self.setup.frame = self.done;
        gpu.queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&self.setup));
        let (x, y) = (self.settings.width.div_ceil(8), self.settings.height.div_ceil(8));
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            if self.settings.denoise {
                pass.set_pipeline(&self.finish[0]);
                pass.set_bind_group(0, &self.finish_bind[0], &[]);
                pass.dispatch_workgroups(x, y, 1);
                pass.set_pipeline(&self.finish[1]);
                for k in 1..=self.steps.len() {
                    pass.set_bind_group(0, &self.finish_bind[k], &[]);
                    pass.dispatch_workgroups(x, y, 1);
                }
            }
            pass.set_bind_group(0, &self.finish_bind[SMOOTH + 1], &[]);
            pass.set_pipeline(&self.finish[2]);
            pass.dispatch_workgroups(1, 1, 1);
            if self.settings.glow > 0.0 {
                // にじみは、縦横8分の1の大きさで求める
                for p in &self.finish[4..] {
                    pass.set_pipeline(p);
                    pass.dispatch_workgroups(x.div_ceil(8), y.div_ceil(8), 1);
                }
            }
            pass.set_pipeline(&self.finish[3]);
            pass.dispatch_workgroups(x, y, 1);
        }
        gpu.submit(encoder.finish());
    }

    /// 最後まで計算する（画面を使わないとき）
    pub fn run(&mut self, gpu: &Gpu) -> Result<()> {
        while !self.finished() {
            let t = Instant::now();
            self.send(gpu);
            gpu.wait()?;
            self.adapt(t.elapsed().as_secs_f32() * 1e3, 60.0);
        }
        self.develop(gpu);
        gpu.wait()?;
        self.seconds = self.started.elapsed().as_secs_f32();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::{Template, create};
    use crate::doc::Doc;
    use crate::engine::NO_CLIP;
    use crate::scene::{BOX as BOXED, Instance};

    /// 画素ごとの、明るさ（標本の平均）と最初の面までの距離
    fn read(gpu: &Gpu, r: &Render, total: bool) -> Vec<[f32; 4]> {
        let source = if total { &r.total } else { &r.guide };
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: None, size: source.size(), usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false,
        });
        let mut e = gpu.device.create_command_encoder(&Default::default());
        e.copy_buffer_to_buffer(source, 0, &buffer, 0, source.size());
        gpu.submit(e.finish());
        buffer.map_async(wgpu::MapMode::Read, .., |_| {});
        gpu.wait().unwrap();
        let data = buffer.get_mapped_range(..).unwrap();
        bytemuck::cast_slice(&data).to_vec()
    }

    fn settings() -> Settings {
        Settings { width: 160, height: 120, samples: 400, bounces: 2, denoise: false, upright: false, lamps: false, hour: 11.7, ..Default::default() }
    }

    /// 面積のない面だけの部材があっても、光線を追う処理が終わる
    #[test]
    fn members_without_triangles_are_left_out() {
        use crate::asset::{Asset, Content, Shape3};
        use crate::doc::{Body, Element, Item, Point};
        let mut d = Doc::open(&crate::doc::tests::temp("render-empty")).unwrap();
        create(&mut d, Template::House);
        let (level, ty) = (*d.data.levels.keys().next().unwrap(), *d.data.types.keys().next().unwrap());
        let build = |d: &Doc| {
            let (mut m, mut s) = (Model::default(), Scene::default());
            m.rebuild(&d.data, &mut s);
            World::new(&s, &m, 0, NO_CLIP, 0.0).unwrap()
        };
        let before = build(&d);
        let (shape, id) = (d.new_id(), d.new_id());
        let flat = Shape3 { pos: vec![[0.0; 3], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]], idx: vec![0, 1, 2], ..Default::default() };
        let body = Body::Mesh { at: Point { x: 3000.0, y: 3000.0, level, dz: 1000.0 }, angle: 0.0, flip: false, shape, cuts: vec![] };
        d.commit("つぶれた形", vec![(shape, Some(Item::Asset(Asset { name: "x".into(), content: Content::Shape(flat.into()) }))), (id, Some(Item::Element(Element { ty, body })))]);
        let after = build(&d);
        assert_eq!(after.items.len(), before.items.len());
        for k in 0..64 {
            let a = k as f32 * 0.1;
            let (o, dir) = (Vec3::new(3.0 - 20.0 * a.cos(), 3.0 - 20.0 * a.sin(), 1.0), Vec3::new(a.cos(), a.sin(), 0.0));
            assert_eq!(after.reach(o, dir, f32::MAX), before.reach(o, dir, f32::MAX));
        }
    }

    /// 部材を隠した後や、また出した後に、前の形状を使い回しても、すべて作り直した場合と同じ画像になる
    #[test]
    fn reused_shapes_make_the_same_image() {
        let mut d = Doc::open(&crate::doc::tests::temp("render-reuse")).unwrap();
        create(&mut d, Template::Home);
        let (mut m, mut s) = (Model::default(), Scene::default());
        m.rebuild(&d.data, &mut s);
        let gpu = Gpu::headless().unwrap();
        let set = Settings { samples: 4, lamps: true, ..settings() };
        let cam = Camera::look(Vec3::new(-9.0, -12.0, 7.0), Vec3::new(5.0, 3.6, 2.0));
        let shot = |w: &World, set: &Settings| {
            let mut r = Render::new(&gpu, w, &cam, set);
            r.run(&gpu).unwrap();
            read(&gpu, &r, true)
        };
        let clip = Vec2::new(f32::MIN, 3.0);
        let mut last: Option<Arc<World>> = None;
        for (hidden, clip, reused) in [(0, NO_CLIP, false), (1 << crate::doc::Role::Wall as u32, NO_CLIP, true), (0, NO_CLIP, true), (0, clip, true)] {
            let before = last.as_ref().map(|w| w.base.clone());
            let made = Arc::new(Stock::new(&s, &m, hidden, clip, 0.0, town::NONE).send(&gpu, last.take()).unwrap());
            assert_eq!(before.is_some_and(|b| Arc::ptr_eq(&b, &made.base)), reused, "形状を使い回したか");
            // 芝の葉の色は、三角形の番号で少しずつ変えている。隠した形の分だけ番号がずれるので、そのときは白い模型で比べる。
            let set = Settings { white: hidden != 0, ..set.clone() };
            assert!(shot(&made, &set) == shot(&World::new(&s, &m, hidden, clip, 0.0).unwrap(), &set), "画像が違う：{hidden} {clip}");
            last = Some(made);
        }
        // 形を変えた後は、作り直す
        let (id, e) = d.data.elements.iter().find(|e| matches!(e.1.body, crate::doc::Body::Wall { .. })).map(|e| (*e.0, e.1.clone())).unwrap();
        let mut e = e;
        e.map_xy(|p| p * 1.1);
        let changes = d.commit("壁を伸ばす", vec![(id, Some(crate::doc::Item::Element(e)))]);
        m.update(&d.data, &mut s, &changes);
        let made = Stock::new(&s, &m, 0, NO_CLIP, 0.0, town::NONE).send(&gpu, last).unwrap();
        assert!(shot(&made, &set) == shot(&World::new(&s, &m, 0, NO_CLIP, 0.0).unwrap(), &set), "編集した後の画像が違う");
    }

    /// 専用の回路で当たり判定をしても、自前の階層と同じ明るさになる。ガラス、切断、街の外側の建物、葉、芝のそれぞれで確かめる。
    #[test]
    fn hardware_rays_match_the_own_search() {
        let mut d = Doc::open(&crate::doc::tests::temp("render-rays")).unwrap();
        create(&mut d, Template::Home);
        let (mut m, mut s) = (Model::default(), Scene::default());
        m.rebuild(&d.data, &mut s);
        let hard = Gpu::headless().unwrap();
        if !hard.rays {
            return println!("専用の回路がない機種なので省く");
        }
        // 計算の手順は当たり判定ごとに違うので、別に用意する
        let mut soft = Gpu::headless().unwrap();
        soft.rays = false;
        let out = Camera::look(Vec3::new(-9.0, -12.0, 7.0), Vec3::new(5.0, 3.6, 2.0));
        let room = Camera::look(Vec3::new(2.5, 1.5, 1.5), Vec3::new(6.0, 5.0, 1.2));
        let cases = [("外", NO_CLIP, town::NONE, out), ("室内", NO_CLIP, town::NONE, room), ("切断", Vec2::new(f32::MIN, 2.0), town::NONE, out), ("街", NO_CLIP, town::HIGH, out)];
        for (name, clip, town, cam) in cases {
            let set = Settings { samples: 24, bounces: 4, lamps: true, ..settings() };
            let [a, b] = [&soft, &hard].map(|gpu| {
                let world = Stock::new(&s, &m, 0, clip, 0.0, town).send(gpu, None).unwrap();
                let mut r = Render::new(gpu, &world, &cam, &set);
                r.run(gpu).unwrap();
                (read(gpu, &r, true), bytemuck::cast_vec::<_, [u32; 4]>(read(gpu, &r, false)))
            });
            // guide の後ろ2つに、向きの x、y、z と標本の数が半精度で入っている
            let half = |v: u32| {
                let (e, m) = ((v >> 10 & 31) as i32, (v & 1023) as f32);
                let k = if e == 0 { m * 2f32.powi(-24) } else { (1.0 + m / 1024.0) * 2f32.powi(e - 15) };
                if v >> 15 & 1 == 1 { -k } else { k }
            };
            let facing = |g: &[u32; 4]| Vec3::new(half(g[2] & 0xffff), half(g[2] >> 16), half(g[3] & 0xffff));
            let mean = |v: &[[f32; 4]]| v.iter().map(|p| (p[0] + p[1] + p[2]).min(300.0) as f64).sum::<f64>();
            let ratio = mean(&b.0) / mean(&a.0);
            // 乱数の列が同じなので、当たる面が同じ画素は、ほとんど同じ明るさになる
            let near = a.0.iter().zip(&b.0).filter(|(a, b)| (a[1] - b[1]).abs() <= 0.02 * a[1].max(b[1]) + 1e-3).count() as f32 / a.0.len() as f32;
            let face = a.1.iter().zip(&b.1).filter(|(a, b)| facing(a).distance(facing(b)) < 0.01).count() as f32 / a.1.len() as f32;
            println!("{name}  明るさの比 {ratio:.4}  明るさが同じ画素 {near:.3}  最初の面の向きが同じ画素 {face:.3}");
            assert!((ratio - 1.0).abs() < 0.01 && near > 0.5 && face > 0.85, "{name}：{ratio} {near} {face}");
        }
    }

    /// 形状を作るスレッドと、画面を描くスレッドが、同時に GPU を使っても止まらない
    #[test]
    fn building_shapes_and_drawing_do_not_block_each_other() {
        let mut d = Doc::open(&crate::doc::tests::temp("render-gate")).unwrap();
        create(&mut d, Template::Home);
        let (mut m, mut s) = (Model::default(), Scene::default());
        m.rebuild(&d.data, &mut s);
        let gpu = Gpu::headless().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn({
            let gpu = gpu.clone();
            move || {
                for _ in 0..25 {
                    Stock::new(&s, &m, 0, NO_CLIP, 0.0, town::NONE).send(&gpu, None).unwrap();
                }
                tx.send(()).unwrap();
            }
        });
        // 止まったときに、試験も終わらなくなるのを防ぐため、送る側も別のスレッドにする
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        std::thread::spawn({
            let stop = stop.clone();
            move || while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                gpu.send([gpu.device.create_command_encoder(&Default::default()).finish()]);
            }
        });
        let ended = rx.recv_timeout(std::time::Duration::from_secs(60));
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        ended.expect("GPU の処理が互いに待って止まった");
    }

    /// 前のバージョンで保存した視点は、選んでいない設定（鮮やかさ、縦の線の補正など）を今の値に保つ
    #[test]
    fn old_views_keep_the_current_settings() {
        let now = Settings { vivid: 1.25, dusk: Some(true), upright: false, town: town::HIGH, samples: 512, ..Default::default() };
        let noon = now.recall(Settings { hour: 12.0, vivid: 1.0, upright: true, dusk: None, samples: 32, lens: 35.0, ..Default::default() });
        assert_eq!((noon.vivid, noon.upright, noon.dusk, noon.town, noon.samples, noon.lens), (1.25, false, Some(true), town::HIGH, 512, 35.0));
        // 夜の視点は、明るさを手で下げてあるので、さらに暗くしない
        let night = now.recall(Settings { hour: 21.0, dusk: None, exposure: -1.0, ..Default::default() });
        assert_eq!((night.dusk, night.exposure), (Some(false), -1.0));
        // 今のバージョンで保存した視点は、保存したとおりに呼び出す
        let saved = Settings { vivid: 0.6, upright: true, dusk: Some(false), town: town::LOW, ..Default::default() };
        let s = now.recall(saved.clone());
        assert_eq!((s.vivid, s.upright, s.dusk, s.town), (0.6, true, Some(false), town::LOW));
    }

    /// 太陽が高い間は 0、沈みきると 1 になり、途中で戻らない
    #[test]
    fn night_grows_as_the_sun_sets() {
        let at = |hour: f64| Settings { month: 3, day: 21, hour, ..Default::default() }.night();
        assert_eq!((at(12.0), at(16.0), at(20.0)), (0.0, 0.0, 1.0));
        let v: Vec<f32> = (64..80).map(|q| at(q as f64 / 4.0)).collect();
        assert!(v.windows(2).all(|w| w[0] <= w[1]) && v.iter().any(|n| (0.1..0.9).contains(n)), "{v:?}");
    }

    /// 街の外側の建物は、部材を減らさず、部材から出る光線の結果も変えない
    #[test]
    fn town_is_added_behind_the_model() {
        let mut scene = Scene::default();
        let tower = |x: f32| Instance { center: [x, 0.0, 40.0], shape: 0, half: [15.0, 15.0, 40.0], style: BOXED, rot: [0.0, 0.0, 0.0, 1.0] };
        scene.set_chunk(0, vec![(tower(-200.0), 1), (tower(200.0), 2)]);
        let model = Model::default();
        let make = |clip, kind| World::with_town(&scene, &model, 0, clip, 0.0, kind).unwrap();
        let (plain, town) = (make(NO_CLIP, town::NONE), make(NO_CLIP, town::HIGH));
        assert!(!plain.town && town.town && town.items.len() > plain.items.len() + 4_000);
        let real = |w: &World| w.items.iter().filter(|i| i.look >> 8 & 255 != TOWN).count();
        assert_eq!(real(&town), plain.items.len());
        // 切断して見せるときは並べない
        assert!(!make(Vec2::new(0.0, 10.0), town::HIGH).town);
    }

    #[test]
    fn sunlit_plane_matches_calculated_brightness() {
        // 広い拡散面を真上から見る。明るさは、反射率 ÷ π × 照度（太陽 + 空）になるはず。
        let mut scene = Scene::default();
        let i = Instance { center: [0.0, 0.0, -0.5], shape: 0, half: [500.0, 500.0, 0.5], style: BOXED, rot: [0.0, 0.0, 0.0, 1.0] };
        scene.set_chunk(0, vec![(i, 1)]);
        let world = World::new(&scene, &Model::default(), 0, NO_CLIP, -5.0).unwrap();
        let set = settings();
        let cam = Camera { eye: Vec3::new(0.0, 0.0, 3.0), yaw: 0.0, pitch: -1.5, ortho: 0.0, shift: 0.0 };
        let gpu = Gpu::headless().unwrap();
        let mut r = Render::new(&gpu, &world, &cam, &set);
        r.run(&gpu).unwrap();
        let px = read(&gpu, &r, true);
        let y = |c: &[f32]| 0.2126 * c[0] as f64 + 0.7152 * c[1] as f64 + 0.0722 * c[2] as f64;
        let got = px.iter().map(|p| y(p)).sum::<f64>() / px.len() as f64 / set.samples as f64;
        let (alt, _) = set.sun();
        let (sky, sun) = sun::horizontal(alt, set.haze);
        let albedo = y(&LOOKS[0].linear());
        // 誘電体の表面で反射する分（約4%）だけ拡散は減り、その反射が少し加わる
        let want = albedo / std::f64::consts::PI * (sky + sun);
        println!("計算値 {want:.3}  画像 {got:.3}  比 {:.3}", got / want);
        assert!((got / want - 1.0).abs() < 0.06, "{got} と {want} が合わない");
    }

    #[test]
    fn background_thread_makes_the_same_image() {
        use std::time::Duration;
        let mut scene = Scene::default();
        let i = Instance { center: [0.0, 0.0, -0.5], shape: 0, half: [500.0, 500.0, 0.5], style: BOXED, rot: [0.0, 0.0, 0.0, 1.0] };
        scene.set_chunk(0, vec![(i, 1)]);
        let world = World::new(&scene, &Model::default(), 0, NO_CLIP, -5.0).unwrap();
        let set = Settings { samples: 40, ..settings() };
        let cam = Camera { eye: Vec3::new(0.0, 0.0, 3.0), yaw: 0.0, pitch: -0.8, ortho: 0.0, shift: 0.0 };
        let gpu = Gpu::headless().unwrap();
        let mut a = Render::new(&gpu, &world, &cam, &set);
        let b = Render::new(&gpu, &world, &cam, &set);
        let total = b.total.clone();
        let w = Worker::new(&gpu, b).unwrap();
        // 休む、短く区切る、明るさを変える、のどれをしても、光の計算の結果は変わらない
        // GPU が遅い機種では全体に時間がかかるので、かかった時間ではなく、20秒間まったく進まないことで止まったと判断する
        let wait = |f: &dyn Fn() -> bool| {
            let mut last = (w.progress(), Instant::now());
            while !f() {
                if w.progress() != last.0 {
                    last = (w.progress(), Instant::now());
                }
                assert!(last.1.elapsed() < Duration::from_secs(20), "計算が進まない（{}標本のうち {:.2} で停止）", w.samples(), last.0);
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        let tone = |exposure: f32| Tone { exposure, glow: 0.3, vivid: 1.0, dusk: 0.4 };
        wait(&|| w.done() > 3);
        w.order(tone(0.0), true, true);
        // 送り終えた1回分が終わるのを待ってから、進まないことを確かめる
        std::thread::sleep(Duration::from_millis(500));
        let rest = w.progress();
        std::thread::sleep(Duration::from_millis(60));
        assert!(w.progress() == rest && !w.finished(), "休んでいる間に進んだ（{rest} → {}）", w.progress());
        w.yield_for(Duration::from_millis(20), false);
        w.yield_for(Duration::from_millis(20), true);
        w.away(true);
        w.order(tone(1.0), false, false);
        wait(&|| w.finished());
        wait(&|| !w.order(tone(1.0), false, false));
        // 終わった後でも、明るさを変えられる
        assert!(w.order(tone(-1.0), false, true));
        wait(&|| !w.order(tone(-1.0), false, true));
        drop(w);
        a.total = total.clone();
        let got = read(&gpu, &a, true);
        let mut c = Render::new(&gpu, &world, &cam, &set);
        c.run(&gpu).unwrap();
        assert!(got == read(&gpu, &c, true), "画面とは別に進めると結果が変わる");
    }

    /// 照明の選び方を変えても、明るさの平均が変わらないこと。夜の床を、数を変えた照明で照らして手計算と比べる。
    #[test]
    fn many_lamps_add_up_to_the_calculated_brightness() {
        let mut scene = Scene::default();
        let i = Instance { center: [0.0, 0.0, -0.5], shape: 0, half: [500.0, 500.0, 0.5], style: BOXED, rot: [0.0, 0.0, 0.0, 1.0] };
        scene.set_chunk(0, vec![(i, 1)]);
        let mut world = World::new(&scene, &Model::default(), 0, NO_CLIP, -5.0).unwrap();
        let set = Settings { samples: 600, bounces: 1, lamps: true, hour: 0.0, ..settings() };
        let cam = Camera { eye: Vec3::new(0.0, 0.0, 3.0), yaw: 0.0, pitch: -1.5, ortho: 0.0, shift: 0.0 };
        let gpu = Gpu::headless().unwrap();
        let y = |c: &[f32]| 0.2126 * c[0] as f64 + 0.7152 * c[1] as f64 + 0.0722 * c[2] as f64;
        let mut mean = |lights: Vec<Light>| {
            world.near = nearby(&lights);
            world.lights = lights;
            let mut r = Render::new(&gpu, &world, &cam, &set);
            r.run(&gpu).unwrap();
            let px = read(&gpu, &r, true);
            px.iter().map(|p| y(p)).sum::<f64>() / px.len() as f64 / set.samples as f64
        };
        let lamp = |x: f32, y: f32, glow: f32| Light { at: [x, y, 2.6], r: 0.15, normal: [0.0, 0.0, -1.0], glow, rgb: [1.0; 3], pad: 0.0 };
        let list: Vec<Light> = (0..40).map(|i| lamp((i % 8) as f32 * 2.0 - 7.0, (i / 8) as f32 * 2.5 - 5.0, 1.0 + (i % 3) as f32)).collect();
        let dark = mean(vec![Light { glow: 0.0, ..list[0] }]);
        let whole = mean(list.clone()) - dark;
        let parts: f64 = list.iter().map(|l| mean(vec![*l]) - dark).sum();
        assert!(nearby(&list).len() > 8, "区画に分ける計算を試していない");
        println!("まとめて {whole:.4}  1つずつの合計 {parts:.4}");
        assert!((whole / parts - 1.0).abs() < 0.02, "{whole} と {parts}");
        // 上の階にも照明があるとき。床までの距離が違う照明が混ざっても、合計は変わらない。
        let stack: Vec<Light> = (0..60).map(|i| { let l = list[i % 40]; Light { at: [l.at[0], l.at[1], 2.6 + (i / 20) as f32 * 4.0], ..l } }).collect();
        let whole = mean(stack.clone()) - dark;
        let parts: f64 = stack.iter().map(|l| mean(vec![*l]) - dark).sum();
        assert!((whole / parts - 1.0).abs() < 0.02, "階の重なる照明：{whole} と {parts}");
    }

    #[test]
    fn lamps_chosen_through_the_groups_match_checking_every_lamp() {
        let mut x = 7u32;
        let mut r = |k: f32| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 8) as f32 / 16_777_216.0 * k
        };
        // 下を向いた照明と、全方向を照らす照明を混ぜ、強さも変える
        let lights: Vec<Light> = (0..3000).map(|i| Light { at: [r(900.0), r(700.0), r(120.0)], r: 0.05 + r(0.3), normal: [0.0, 0.0, if i % 5 == 0 { 0.0 } else { -1.0 }], glow: 0.1 + r(12.0), rgb: [1.0; 3], pad: 0.0 }).collect();
        let lamps = Lamps::new(&lights);
        for _ in 0..400 {
            let a = Vec3::new(r(1200.0) - 150.0, r(1000.0) - 150.0, r(200.0) - 20.0);
            let b = a + Vec3::new(40.0, 40.0, 4.0);
            let score = |i: &u32| shine(&lights[*i as usize], a, b);
            let mut all: Vec<f32> = (0..3000).map(|i| score(&i)).collect();
            all.sort_by(|a, b| b.total_cmp(a));
            let chosen = lamps.brightest(a, b);
            assert_eq!(chosen.iter().collect::<std::collections::HashSet<_>>().len(), NEAR, "同じ照明を2回選んでいる");
            assert_eq!(chosen.iter().map(score).collect::<Vec<_>>(), all[..NEAR], "{a}");
        }
    }

    #[test]
    fn rays_hit_the_same_surfaces_as_picking() {
        let path = std::env::temp_dir().join(format!("light-bim-render-{}.lbim", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut d = Doc::open(&path).unwrap();
        create(&mut d, Template::House);
        let (mut model, mut scene) = (Model::default(), Scene::default());
        model.rebuild(&d.data, &mut scene);
        let world = World::new(&scene, &model, 0, NO_CLIP, -50.0).unwrap();
        let set = Settings { samples: 1, ..settings() };
        let cam = Camera::look(Vec3::new(-9.0, -12.0, 7.0), Vec3::new(5.0, 3.6, 3.0));
        let gpu = Gpu::headless().unwrap();
        let mut r = Render::new(&gpu, &world, &cam, &set);
        r.run(&gpu).unwrap();
        let guide: Vec<[u32; 4]> = bytemuck::cast_vec(read(&gpu, &r, false));
        let half = |v: u32| {
            // 半精度の上位16bitを取り出す
            let h = v >> 16;
            let (e, m) = ((h >> 10 & 31) as i32, (h & 1023) as f32);
            if e == 0 { m * 2f32.powi(-24) } else { (1.0 + m / 1024.0) * 2f32.powi(e - 15) }
        };
        let look = crate::engine::Look::new(cam);
        let (t, aspect) = (12.0 / set.lens, set.width as f32 / set.height as f32);
        let (dir, right, up) = cam.axes();
        let (mut same, mut all) = (0, 0);
        for y in (4..set.height).step_by(7) {
            for x in (4..set.width).step_by(7) {
                let q = Vec2::new((x as f32 + 0.5) / set.width as f32 * 2.0 - 1.0, 1.0 - (y as f32 + 0.5) / set.height as f32 * 2.0);
                let v = (dir + right * (q.x * t * aspect) + up * (q.y * t)).normalize();
                let cpu = crate::pick::pick(&scene, &model, &look, cam.eye, v).map_or(1e4, |h| h.1.distance(cam.eye));
                let gpu = half(guide[(y * set.width + x) as usize][1]);
                all += 1;
                // 画素の中で位置がずれる分と、斜めの面の分の差を許す
                same += ((cpu - gpu).abs() < 0.25 || cpu > 9e3 && gpu > 40.0) as u32;
            }
        }
        println!("一致 {same} / {all}");
        assert!(same as f32 / all as f32 > 0.93, "{same} / {all}");
        drop(d);
        let _ = std::fs::remove_file(path);
    }
}
