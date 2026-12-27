//! 1フレームの処理：視野判定 → 詳細度の選択 → 足りない形状の要求 → 描画。
//! モデルと形状キャッシュは Engine が1つだけ持ち、画面ごとの状態は View が持つ。

use crate::camera::{Camera, FOV_Y};
use crate::geometry::{CLUSTER_BYTES, Cluster};
use crate::occlusion::{DepthMap, Readback};
use crate::pool::{GLASS_SLOT, Pool, Source, Streamer};
use crate::scene::{Instance, Scene};
use anyhow::{Context, Result};
use glam::{Mat4, Vec2, Vec3};
use rayon::prelude::*;
use std::time::Instant;

/// これより小さく見える部材（半径、画素）は描かない
const MIN_PX: f32 = 0.75;
/// これより大きく見える部材（半径、画素）は、外接直方体ではなく正確な形状で描く
const DETAIL_PX: f32 = 16.0;
const MAX_CLUSTERS: usize = 160_000;
/// 1フレームにGPUへ送るクラスタ数の上限（4MB）
const UPLOAD_CLUSTERS: usize = 4096;
const MAX_REQUESTS: usize = 4096;
pub const NO_CLIP: Vec2 = Vec2::new(f32::MIN, f32::MAX);

pub struct Config {
    pub geometry_mb: u32,
    pub samples: u32,
    pub occlusion: bool,
    /// 1フレームに描くクラスタ数の目標。超えたら、詳細に描く範囲を一時的に狭める。
    pub target_clusters: usize,
    /// 視点を動かしている間の目標。止まったら target_clusters に戻し、細かく描き直す。
    pub moving_clusters: usize,
}

impl Default for Config {
    fn default() -> Self {
        Config { geometry_mb: 256, samples: 4, occlusion: true, target_clusters: 40_000, moving_clusters: 28_000 }
    }
}

/// 視点と表示条件
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    pub cam: Camera,
    /// 表示する高さの範囲（m）
    pub clip: Vec2,
    /// 隠す分類（ビットごと）
    pub hidden: u32,
    pub edges: bool,
    pub background: [f32; 3],
    /// 暗い背景に合わせ、切り口と平面の輪郭線を明るくする
    pub dark: bool,
}

impl Look {
    pub fn new(cam: Camera) -> Self {
        Look { cam, clip: NO_CLIP, hidden: 0, edges: false, background: [0.78, 0.84, 0.90], dark: false }
    }
}

#[derive(Default, Clone, Copy, Debug)]
pub struct Stats {
    pub boxes: usize,
    pub clusters: usize,
    /// clusters のうち、ガラスの数
    pub glass: usize,
    /// 正確な形状で描く必要があるのに、まだ用意できていない形状の数
    pub missing: usize,
    /// 隠れた部材の判定に使った深度が、今と違う視点のもの
    pub stale: bool,
    pub detail_px: f32,
    pub cull_ms: f32,
    pub cpu_ms: f32,
}

#[derive(Clone)]
pub struct Gpu {
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// レンダリングの計算の手順。初めて使うときに作る。
    pub programs: std::sync::Arc<std::sync::OnceLock<crate::render::Programs>>,
    /// 計算を送る間と、描画面を設定し直す間に取るロック
    gate: std::sync::Arc<std::sync::Mutex<()>>,
}

impl Gpu {
    pub fn open(instance: &wgpu::Instance, surface: Option<&wgpu::Surface>) -> Result<Self> {
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: surface,
            ..Default::default()
        }))?;
        // CPU と GPU が同じメモリを使う機種では、GPU が読むバッファに直接書き込む
        let shared = adapter.get_info().device_type == wgpu::DeviceType::IntegratedGpu;
        let direct = if shared { wgpu::Features::MAPPABLE_PRIMARY_BUFFERS } else { wgpu::Features::empty() };
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_features: adapter.features() & direct,
            required_limits: adapter.limits(),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        }))?;
        Ok(Gpu { adapter, device, queue, programs: Default::default(), gate: Default::default() })
    }

    /// GPU が読むバッファに、転送用のメモリを使わず直接書き込めるか
    pub fn shared(&self) -> bool {
        self.device.features().contains(wgpu::Features::MAPPABLE_PRIMARY_BUFFERS)
    }

    /// 計算を送る。別のスレッドから送るときに使う。
    pub fn submit(&self, commands: wgpu::CommandBuffer) {
        let _gate = self.gate.lock().unwrap();
        self.queue.submit([commands]);
    }

    /// たまっている転送を GPU に送り、終わるまで待つ。転送用のメモリを空けるために使う。
    pub fn flush(&self) {
        {
            let _gate = self.gate.lock().unwrap();
            self.queue.submit([]);
        }
        let _ = self.wait();
    }

    /// 描画面の大きさなどを設定し直す。GPUの処理がすべて終わるのを待つので、
    /// その間に別のスレッドが計算を送ると wgpu が失敗と判断し、アプリが終了してしまう。
    pub fn configure(&self, surface: &wgpu::Surface, config: &wgpu::SurfaceConfiguration) {
        let _gate = self.gate.lock().unwrap();
        surface.configure(&self.device, config);
    }

    pub fn headless() -> Result<Self> {
        Self::open(&wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle()), None)
    }

    pub fn wait(&self) -> Result<()> {
        self.device
            .poll(wgpu::PollType::Wait { submission_index: None, timeout: None })
            .context("GPUの完了待ちに失敗")?;
        Ok(())
    }

    pub fn buffer(&self, label: &str, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
        self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size,
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// 描画先にも画像の読み込み元にも使える画面用テクスチャ
    pub fn target(&self, w: u32, h: u32, format: wgpu::TextureFormat) -> wgpu::Texture {
        self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("target"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CameraUniform {
    view_proj: Mat4,
    eye: Vec3,
    ortho: f32,
    dir: Vec3,
    edges: f32,
    clip: Vec2,
    pad: Vec2,
}

#[derive(Default)]
struct Visible {
    boxes: Vec<u32>,
    /// (画面上の半径, 部材)
    detail: Vec<(f32, u32)>,
}

struct Attachments {
    size: (u32, u32),
    color: Option<wgpu::TextureView>,
    depth: wgpu::TextureView,
    readback: Readback,
}

/// 画面1つ分の状態
pub struct View {
    id: usize,
    camera: wgpu::Buffer,
    boxes: wgpu::Buffer,
    entries: wgpu::Buffer,
    bind: Option<(u32, wgpu::BindGroup)>,
    attachments: Option<Attachments>,
    depth_map: Option<DepthMap>,
    /// 部材を変えた後に手直しした深度か。描き直して、新しい深度に置き換える。
    patched: bool,
    detail_px: f32,
    /// 視点を動かしているか
    moving: bool,
    /// 前に動かしていたときの detail_px。次に動かし始めるとき、最初のコマから軽く描くために使う。
    moving_px: f32,
}

impl View {
    pub fn moving(&self) -> bool {
        self.moving
    }

    /// 視点を動かし始めたか、止まったことを伝える。止まったら、いちばん細かい設定に戻す。
    pub fn set_moving(&mut self, on: bool) {
        if self.moving != on {
            (self.detail_px, self.moving_px) = if on { (self.detail_px.max(self.moving_px), self.moving_px) } else { (DETAIL_PX, self.detail_px) };
            self.moving = on;
        }
    }
}

/// 3Dと平面の描画。部材の索引、GPU の形状キャッシュ、描画の手順を持つ。
pub struct Engine {
    pub gpu: Gpu,
    pub scene: Scene,
    pub pool: Pool,
    streamer: Streamer,
    /// 通常用と、高さで切断するとき用。それぞれ直方体、クラスタ、ガラス。
    pipelines: [[wgpu::RenderPipeline; 3]; 2],
    layout: wgpu::BindGroupLayout,
    instances: wgpu::Buffer,
    /// instances を作り直すたびに増える番号
    generation: u32,
    geometry: wgpu::Buffer,
    /// 素材の表と、送った内容の番号
    looks: (wgpu::Buffer, u32),
    /// 画面ごとの、足りない形状（優先度の低い順）
    wanted: Vec<Vec<u32>>,
    format: wgpu::TextureFormat,
    cfg: Config,
    frame: u32,
    views: usize,
}

impl Engine {
    /// GPUのバッファと描画の手順を用意する。画面が複数あっても、1つだけ作って共有する。
    pub fn new(gpu: Gpu, format: wgpu::TextureFormat, scene: Scene, shapes: u32, sources: Vec<Source>, cfg: Config) -> Self {
        use wgpu::BufferUsages as U;
        let device = &gpu.device;
        let capacity = cfg.geometry_mb * (1 << 20) / CLUSTER_BYTES as u32;
        let geometry = gpu.buffer("geometry", capacity as u64 * CLUSTER_BYTES as u64, U::STORAGE);
        let instances = gpu.buffer("instances", size_of::<Instance>() as u64, U::STORAGE);
        let looks = (gpu.buffer("looks", (size_of::<crate::palette::Row>() * crate::palette::SLOTS) as u64, U::STORAGE), 0);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("shader"),
            source: wgpu::ShaderSource::Wgsl((crate::palette::shared() + include_str!("shader.wgsl")).into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[0, 1, 2, 3, 4, 5].map(|binding| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: match binding {
                        0 => wgpu::BufferBindingType::Uniform,
                        _ => wgpu::BufferBindingType::Storage { read_only: true },
                    },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |entry, topology, clip: bool, glass: bool| {
            let fragment = match (glass && cfg.samples == 4, clip) {
                (true, false) => "fs_glass",
                (true, true) => "fs_glass_clip",
                (false, false) => "fs",
                (false, true) => "fs_clip",
            };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState {
                    topology,
                    cull_mode: (!clip).then_some(wgpu::Face::Back),
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Greater),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState { count: cfg.samples, ..Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(format.into())],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let pipelines = [false, true].map(|clip| {
            [
                pipeline("vs_box", wgpu::PrimitiveTopology::TriangleStrip, clip, false),
                pipeline("vs_cluster", wgpu::PrimitiveTopology::TriangleList, clip, false),
                pipeline("vs_cluster", wgpu::PrimitiveTopology::TriangleList, clip, true),
            ]
        });
        let mut engine = Engine {
            pool: Pool::new(shapes, capacity),
            streamer: Streamer::new(sources),
            pipelines,
            layout,
            instances,
            generation: 0,
            geometry,
            looks,
            wanted: vec![],
            format,
            cfg,
            frame: 4,
            views: 0,
            scene,
            gpu,
        };
        engine.upload();
        engine
    }

    /// 形状の番号が付け直されたとき、前の番号で用意した形状をすべて捨てる
    pub fn renew(&mut self, shapes: usize, sources: Vec<Source>) {
        self.pool = Pool::new(shapes as u32, self.pool.capacity());
        self.streamer = Streamer::new(sources);
        self.wanted.iter_mut().for_each(Vec::clear);
    }

    /// 画面1つ分の状態を作る
    pub fn view(&mut self) -> View {
        use wgpu::BufferUsages as U;
        self.views += 1;
        self.wanted.push(vec![]);
        View {
            id: self.views - 1,
            camera: self.gpu.buffer("camera", size_of::<CameraUniform>() as u64, U::UNIFORM),
            boxes: self.gpu.buffer("boxes", 4, U::STORAGE),
            entries: self.gpu.buffer("entries", MAX_CLUSTERS as u64 * 8, U::STORAGE),
            bind: None,
            attachments: None,
            depth_map: None,
            patched: false,
            detail_px: DETAIL_PX,
            moving: false,
            moving_px: DETAIL_PX,
        }
    }

    /// 変更した部材をGPUへ送る
    pub fn upload(&mut self) {
        if self.looks.1 != self.scene.looks_version {
            self.looks.1 = self.scene.looks_version;
            self.gpu.queue.write_buffer(&self.looks.0, 0, bytemuck::cast_slice(&self.scene.looks));
        }
        let size = size_of::<Instance>() as u64;
        let n = self.scene.instances.len() as u64;
        if self.instances.size() < n * size || self.generation == 0 {
            // 編集のたびに作り直さずに済むように、編集用モデルでは余裕を持たせる
            let room = if self.scene.ids.is_empty() { n.max(1) } else { (n * 3 / 2).max(4096) };
            self.instances = self.gpu.buffer("instances", room * size, wgpu::BufferUsages::STORAGE);
            self.generation += 1;
            self.scene.dirty = vec![0..n as u32];
        }
        for r in std::mem::take(&mut self.scene.dirty) {
            // 一度に送ると転送用の一時バッファが大きくなるので、約6MBずつ送る
            for start in (r.start..r.end).step_by(1 << 17) {
                let part = start as usize..r.end.min(start + (1 << 17)) as usize;
                let last = part.end as u32 == r.end;
                self.gpu.queue.write_buffer(&self.instances, start as u64 * size, bytemuck::cast_slice(&self.scene.instances[part]));
                if !last {
                    self.gpu.queue.submit([]);
                    let _ = self.gpu.wait();
                }
            }
        }
    }

    pub fn gpu_buffer_bytes(&self) -> u64 {
        self.instances.size() + self.geometry.size()
    }

    /// 視野に入り、隠れておらず、小さすぎない部材を選ぶ。
    /// まとまり → 組（最大32個）→ 部材の順に絞るので、見えない所は中身を調べずに済む。
    fn cull(&self, view: &View, look: &Look, aspect: f32, height: f32) -> Vec<Visible> {
        let cam = &look.cam;
        let planes = cam.frustum(aspect);
        let detail_px = view.detail_px;
        // 画面上の半径 = 半径 × scale ÷ 距離。平行投影では距離によらない。
        let ortho = cam.ortho > 0.0;
        let scale = if ortho { height / 2.0 / cam.ortho } else { height / 2.0 / (FOV_Y / 2.0).tan() };
        let map = view.depth_map.as_ref().filter(|m| {
            let (l, v) = &m.key;
            !ortho && *v == self.scene.version && l.clip == look.clip && l.hidden == look.hidden
        });
        let hides = |center, half| map.is_some_and(|m| m.hides(center, half));
        self.scene
            .chunks
            .par_iter()
            .with_min_len(16)
            .filter_map(|c| {
                let outside = |min: Vec3, max: Vec3| {
                    let (mid, half) = ((min + max) / 2.0, (max - min) / 2.0);
                    max.z < look.clip.x
                        || min.z > look.clip.y
                        || planes.iter().any(|(n, d)| n.dot(mid - cam.eye) + n.abs().dot(half) + d < 0.0)
                        || hides(mid, half)
                };
                if c.groups.is_empty() || outside(c.min, c.max) {
                    return None;
                }
                let mut v = Visible::default();
                for g in &c.groups {
                    let nearest = if ortho { 1.0 } else { (cam.eye.clamp(g.min, g.max) - cam.eye).length() };
                    if g.radius * scale < MIN_PX * nearest || outside(g.min, g.max) {
                        continue;
                    }
                    let range = g.first as usize..(g.first + g.count) as usize;
                    for (k, i) in self.scene.instances[range].iter().enumerate() {
                        if look.hidden >> i.category() & 1 == 1 {
                            continue;
                        }
                        let p = Vec3::from(i.center) - cam.eye;
                        let r = Vec3::from(i.half).length();
                        // 部材の表面までの距離で大きさを測る。長い部材の近くでも簡略化しない。
                        let px = r * scale / if ortho { 1.0 } else { (p.length() - r).max(0.05) };
                        if px < MIN_PX || planes.iter().any(|(n, d)| n.dot(p) + d < -r) {
                            continue;
                        }
                        if hides(Vec3::from(i.center), i.world_half()) {
                            continue;
                        }
                        let id = g.first + k as u32;
                        if px > detail_px && !i.is_box() {
                            v.detail.push((px, id));
                        } else {
                            v.boxes.push(id);
                        }
                    }
                }
                Some(v)
            })
            .collect()
    }

    /// 1コマ描く。変わった部材を GPU へ送り、見える部材を選び、足りない形状の作成を別のスレッドに依頼してから、描画する。
    pub fn render(&mut self, view: &mut View, look: &Look, target: &wgpu::TextureView, w: u32, h: u32) -> Stats {
        let start = Instant::now();
        let aspect = w as f32 / h as f32;
        self.frame += 1;
        self.upload();
        self.receive(view);
        let key = (*look, self.scene.version);
        let occlusion = self.cfg.occlusion && look.cam.ortho == 0.0;
        if occlusion {
            let _ = self.gpu.device.poll(wgpu::PollType::Poll);
            if let Some(m) = view.attachments.as_mut().and_then(|a| a.readback.take()) {
                (view.depth_map, view.patched) = (Some(m), false);
            }
            // 深度を描いた後に部材を変えていたら、変わった部材の前の範囲だけを判定から外して使い続ける
            if let Some(m) = view.depth_map.as_mut().filter(|m| m.key.1 != self.scene.version) {
                let from = m.key.1;
                let known = from >= self.scene.forgotten;
                if known && self.scene.vacated.iter().filter(|v| v.0 > from).all(|(_, a, b)| m.open(*a, *b)) {
                    m.key.1 = self.scene.version;
                    view.patched = true;
                } else {
                    view.depth_map = None;
                }
            }
        }

        let visible = self.cull(view, look, aspect, h as f32);
        let mut stats = Stats {
            cull_ms: start.elapsed().as_secs_f32() * 1e3,
            detail_px: view.detail_px,
            stale: occlusion && (view.patched || view.depth_map.as_ref().is_none_or(|m| m.key != key)),
            ..Default::default()
        };
        let mut entries: Vec<[u32; 2]> = Vec::with_capacity(self.cfg.target_clusters);
        let mut glass: Vec<[u32; 2]> = vec![];
        let mut missing: Vec<(f32, u32)> = vec![];
        let mut late = vec![];
        for (px, id) in visible.iter().flat_map(|v| &v.detail) {
            let shape = self.scene.instances[*id as usize].shape;
            let slots = self.pool.slots(shape);
            if slots.is_empty() {
                missing.push((*px, shape));
            }
            if slots.is_empty() || entries.len() + glass.len() + slots.len() > MAX_CLUSTERS {
                late.push(*id);
            } else {
                for s in slots {
                    let list = if s & GLASS_SLOT != 0 { &mut glass } else { &mut entries };
                    list.push([*id, s & !GLASS_SLOT]);
                }
                self.pool.touch(shape, self.frame);
            }
        }
        stats.glass = glass.len();
        entries.append(&mut glass);
        missing.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
        let mut seen = std::collections::HashSet::new();
        missing.retain(|m| seen.insert(m.1));
        stats.missing = missing.len();
        missing.truncate(MAX_REQUESTS);
        self.wanted[view.id] = missing.iter().rev().map(|m| m.1).collect();
        self.streamer.request(self.wanted.concat());

        // 階ごとに分けて送ると転送の呼び出しだけで数msかかるので、1回にまとめる
        let boxes: Vec<u32> = visible.iter().map(|v| &v.boxes).chain([&late]).flatten().copied().collect();
        if view.boxes.size() < boxes.len() as u64 * 4 {
            let room = (boxes.len() as u64 * 2).min(self.scene.instances.len() as u64);
            view.boxes = self.gpu.buffer("boxes", room * 4, wgpu::BufferUsages::STORAGE);
            view.bind = None;
        }
        let queue = &self.gpu.queue;
        queue.write_buffer(&view.boxes, 0, bytemuck::cast_slice(&boxes));
        queue.write_buffer(&view.entries, 0, bytemuck::cast_slice(&entries));
        let uniform = CameraUniform {
            view_proj: look.cam.view_proj(aspect),
            eye: look.cam.eye,
            ortho: look.cam.ortho,
            dir: look.cam.axes().0,
            edges: look.edges as u32 as f32,
            clip: look.clip,
            pad: Vec2::new(look.dark as u8 as f32, 0.0),
        };
        queue.write_buffer(&view.camera, 0, bytemuck::bytes_of(&uniform));
        (stats.boxes, stats.clusters) = (boxes.len(), entries.len());

        // 描画量が目標を超えたら詳細に描く範囲を狭め、余裕ができたら戻す
        let goal = if view.moving { self.cfg.moving_clusters.min(self.cfg.target_clusters) } else { self.cfg.target_clusters };
        if entries.len() > goal {
            view.detail_px *= (entries.len() as f32 / goal as f32).sqrt().clamp(1.02, 1.5);
        } else if entries.len() < goal * 7 / 10 {
            view.detail_px = (view.detail_px * 0.95).max(DETAIL_PX);
        }

        self.draw(view, look, target, w, h, &stats, occlusion.then_some(key));
        stats.cpu_ms = start.elapsed().as_secs_f32() * 1e3;
        stats
    }

    /// 完成した形状をGPUへ送る
    fn receive(&mut self, view: &mut View) {
        let mut sent = 0;
        // 直前に各画面で使った形状は残す
        let keep = self.frame - self.views as u32;
        while sent < UPLOAD_CLUSTERS {
            let Some((shape, data)) = self.streamer.receive() else { break };
            if !self.pool.slots(shape).is_empty() {
                continue;
            }
            if let Some(slots) = self.pool.allocate(shape, data.len(), keep) {
                for (s, Cluster(bytes)) in slots.iter().zip(&data) {
                    self.gpu.queue.write_buffer(&self.geometry, *s as u64 * CLUSTER_BYTES as u64, bytes);
                }
                self.pool.mark_glass(shape, data.iter().map(Cluster::is_glass));
                sent += data.len();
            } else {
                // 使用中の形状だけで上限に達した。詳細に描く範囲を狭める。
                view.detail_px *= 1.1;
                break;
            }
        }
    }

    /// 選んだ部材をGPUに描かせる。不透明な形状、直方体、ガラスの順。key があれば、隠れた部材の判定に使う深度も読み戻す。
    fn draw(&mut self, view: &mut View, look: &Look, target: &wgpu::TextureView, w: u32, h: u32, stats: &Stats, key: Option<crate::occlusion::Key>) {
        let device = &self.gpu.device;
        if view.attachments.as_ref().is_none_or(|a| a.size != (w, h)) {
            view.depth_map = None;
            let make = |format, extra| {
                device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: None,
                        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                        mip_level_count: 1,
                        sample_count: self.cfg.samples,
                        dimension: wgpu::TextureDimension::D2,
                        format,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | extra,
                        view_formats: &[],
                    })
                    .create_view(&Default::default())
            };
            // 色は描画後に縮小して捨てるので、Appleシリコンではメインメモリを使わずに済む
            let color = (self.cfg.samples > 1).then(|| make(self.format, wgpu::TextureUsages::TRANSIENT_ATTACHMENT));
            let depth = make(wgpu::TextureFormat::Depth32Float, wgpu::TextureUsages::TEXTURE_BINDING);
            let readback = Readback::new(device, &depth, w, h, self.cfg.samples);
            view.attachments = Some(Attachments { size: (w, h), color, depth, readback });
        }
        if view.bind.as_ref().is_none_or(|b| b.0 != self.generation) {
            let all = [&view.camera, &self.instances, &view.boxes, &view.entries, &self.geometry, &self.looks.0];
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.layout,
                entries: &[0, 1, 2, 3, 4, 5].map(|i| wgpu::BindGroupEntry {
                    binding: i as u32,
                    resource: all[i].as_entire_binding(),
                }),
            });
            view.bind = Some((self.generation, bind));
        }
        let (Some(Attachments { color, depth, readback, .. }), Some((_, bind))) = (&mut view.attachments, &view.bind)
        else {
            return;
        };
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let [r, g, b] = look.background.map(f64::from);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color.as_ref().unwrap_or(target),
                    depth_slice: None,
                    resolve_target: color.is_some().then_some(target),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a: 1.0 }),
                        store: if color.is_some() { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store },
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            let [boxes, clusters, glass] = &self.pipelines[(look.clip != NO_CLIP) as usize];
            pass.set_bind_group(0, bind, &[]);
            pass.set_pipeline(clusters);
            let solid = (stats.clusters - stats.glass) as u32;
            pass.draw(0..192, 0..solid);
            pass.set_pipeline(boxes);
            pass.draw(0..14, 0..stats.boxes as u32);
            pass.set_pipeline(glass);
            pass.draw(0..192, solid..stats.clusters as u32);
        }
        let slot = key.and_then(|k| readback.encode(&mut encoder, k));
        self.gpu.queue.submit([encoder.finish()]);
        if let Some(i) = slot {
            readback.map(i);
        }
    }
}
