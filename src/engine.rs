//! 1フレームの処理：視野判定 → 詳細度の選択 → 足りない形状の要求 → 描画。

use crate::camera::{Camera, FOV_Y};
use crate::geometry::{CLUSTER_BYTES, Cluster};
use crate::model::Instance;
use crate::occlusion::{DepthMap, Readback};
use crate::pool::Pool;
use crate::store::{self, Index};
use crate::streamer::Streamer;
use anyhow::{Context, Result};
use glam::{Mat4, Vec3};
use rayon::prelude::*;
use std::path::Path;
use std::time::Instant;

/// これより小さく見える部材（半径、画素）は描かない
const MIN_PX: f32 = 0.75;
/// これより大きく見える部材（半径、画素）は、外接直方体ではなく正確な形状で描く
const DETAIL_PX: f32 = 16.0;
const MAX_CLUSTERS: usize = 160_000;
/// 1フレームにGPUへ送るクラスタ数の上限（4MB）
const UPLOAD_CLUSTERS: usize = 4096;
const MAX_REQUESTS: usize = 4096;

pub struct Config {
    pub geometry_mb: u32,
    pub samples: u32,
    pub workers: usize,
    pub occlusion: bool,
    /// 1フレームに描くクラスタ数の目標。超えたら、詳細に描く範囲を一時的に狭める。
    pub target_clusters: usize,
}

impl Default for Config {
    fn default() -> Self {
        Config { geometry_mb: 256, samples: 4, workers: 2, occlusion: true, target_clusters: 40_000 }
    }
}

#[derive(Default, Clone, Copy)]
pub struct Stats {
    pub boxes: usize,
    pub clusters: usize,
    pub detailed: usize,
    /// 隠れた部材の判定に使った深度が、今と違う視点のもの
    pub stale: bool,
    /// 正確な形状で描くべきだが、まだ届いていない形状の数
    pub missing: usize,
    pub detail_px: f32,
    pub cull_ms: f32,
    pub cpu_ms: f32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CameraUniform {
    view_proj: Mat4,
    eye: Vec3,
    pad: f32,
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

pub struct Engine {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub index: Index,
    pub pool: Pool,
    pub gpu_buffer_bytes: u64,
    streamer: Streamer,
    pipelines: [wgpu::RenderPipeline; 2],
    bind: wgpu::BindGroup,
    camera: wgpu::Buffer,
    boxes: wgpu::Buffer,
    entries: wgpu::Buffer,
    geometry: wgpu::Buffer,
    attachments: Option<Attachments>,
    depth_map: Option<DepthMap>,
    occlusion: bool,
    target_clusters: usize,
    format: wgpu::TextureFormat,
    samples: u32,
    frame: u32,
    detail_px: f32,
}

impl Engine {
    pub fn new(
        gpu: &wgpu::Instance,
        surface: Option<&wgpu::Surface>,
        format: wgpu::TextureFormat,
        db: &Path,
        cfg: &Config,
    ) -> Result<Self> {
        let index = store::load_index(&store::open(db, 8)?)?;
        let adapter = pollster::block_on(gpu.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: surface,
            ..Default::default()
        }))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: adapter.limits(),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        }))?;

        use wgpu::BufferUsages as U;
        let mut total = 0;
        let mut buffer = |label, size: u64, usage| {
            total += size;
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: usage | U::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let n = index.instances.len().max(1) as u64;
        let capacity = cfg.geometry_mb * (1 << 20) / CLUSTER_BYTES as u32;
        let camera = buffer("camera", size_of::<CameraUniform>() as u64, U::UNIFORM);
        let instances = buffer("instances", n * size_of::<Instance>() as u64, U::STORAGE);
        let boxes = buffer("boxes", n * 4, U::STORAGE);
        let entries = buffer("entries", MAX_CLUSTERS as u64 * 8, U::STORAGE);
        let geometry = buffer("geometry", capacity as u64 * CLUSTER_BYTES as u64, U::STORAGE);
        for (i, part) in index.instances.chunks(1 << 17).enumerate() {
            // 一度に送ると転送用の一時バッファが大きくなるので、4MBずつ送る
            queue.write_buffer(&instances, (i * (1 << 22)) as u64, bytemuck::cast_slice(part));
            queue.submit([]);
            device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None })?;
        }

        let module = device.create_shader_module(wgpu::include_wgsl!("shader.wgsl"));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[0, 1, 2, 3, 4].map(|binding| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::VERTEX,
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
        let all = [&camera, &instances, &boxes, &entries, &geometry];
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &layout,
            entries: &[0, 1, 2, 3, 4].map(|i| wgpu::BindGroupEntry {
                binding: i as u32,
                resource: all[i].as_entire_binding(),
            }),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipelines = [
            ("vs_box", wgpu::PrimitiveTopology::TriangleStrip),
            ("vs_cluster", wgpu::PrimitiveTopology::TriangleList),
        ]
        .map(|(entry, topology)| {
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
                    cull_mode: Some(wgpu::Face::Back),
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
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(format.into())],
                }),
                multiview_mask: None,
                cache: None,
            })
        });
        Ok(Engine {
            pool: Pool::new(index.shapes, capacity),
            streamer: Streamer::new(db, cfg.workers)?,
            gpu_buffer_bytes: total,
            index,
            pipelines,
            bind,
            camera,
            boxes,
            entries,
            geometry,
            attachments: None,
            depth_map: None,
            occlusion: cfg.occlusion,
            target_clusters: cfg.target_clusters,
            format,
            samples: cfg.samples,
            frame: 1,
            detail_px: DETAIL_PX,
            device,
            queue,
        })
    }

    fn cull(&self, cam: &Camera, aspect: f32, height: f32) -> Vec<Visible> {
        let planes = cam.frustum(aspect);
        let scale = height / 2.0 / (FOV_Y / 2.0).tan();
        let detail_px = self.detail_px;
        let map = self.depth_map.as_ref();
        let hides = |center, half| map.is_some_and(|m| m.hides(center, half));
        self.index
            .chunks
            .par_iter()
            .with_min_len(16)
            .filter_map(|c| {
                let outside = |min: Vec3, max: Vec3| {
                    let (mid, half) = ((min + max) / 2.0, (max - min) / 2.0);
                    planes.iter().any(|n| n.dot(mid - cam.eye) + n.abs().dot(half) < 0.0) || hides(mid, half)
                };
                if outside(c.min, c.max) {
                    return None;
                }
                let mut v = Visible::default();
                for g in &self.index.groups[c.first as usize..(c.first + c.count) as usize] {
                    let nearest = (cam.eye.clamp(g.min, g.max) - cam.eye).length();
                    if g.radius * scale < MIN_PX * nearest || outside(g.min, g.max) {
                        continue;
                    }
                    let range = g.first as usize..(g.first + g.count) as usize;
                    for (k, i) in self.index.instances[range].iter().enumerate() {
                        let p = Vec3::from(i.center) - cam.eye;
                        let r = Vec3::from(i.half).length();
                        // 部材の表面までの距離で大きさを測る。長い部材の近くでも簡略化しない。
                        let px = r * scale / (p.length() - r).max(0.05);
                        if px < MIN_PX || planes.iter().any(|n| n.dot(p) < -r) {
                            continue;
                        }
                        if hides(Vec3::from(i.center), store::world_half(i)) {
                            continue;
                        }
                        let id = g.first + k as u32;
                        if px > detail_px && !i.kind().is_box() {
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

    pub fn render(&mut self, cam: &Camera, target: &wgpu::TextureView, w: u32, h: u32) -> Stats {
        let start = Instant::now();
        self.frame += 1;
        self.receive();
        if self.occlusion {
            let _ = self.device.poll(wgpu::PollType::Poll);
            if let Some(m) = self.attachments.as_mut().and_then(|a| a.readback.take()) {
                self.depth_map = Some(m);
            }
        }

        let visible = self.cull(cam, w as f32 / h as f32, h as f32);
        let cull_ms = start.elapsed().as_secs_f32() * 1e3;

        let mut stats = Stats { cull_ms, detail_px: self.detail_px, ..Default::default() };
        stats.stale = self.occlusion && self.depth_map.as_ref().is_none_or(|m| m.cam != *cam);
        let mut entries: Vec<[u32; 2]> = Vec::with_capacity(self.target_clusters);
        let mut missing: Vec<(f32, u32)> = vec![];
        let mut late = vec![];
        for (px, id) in visible.iter().flat_map(|v| &v.detail) {
            let shape = self.index.instances[*id as usize].shape();
            let slots = self.pool.slots(shape);
            if slots.is_empty() {
                missing.push((*px, shape));
            }
            if slots.is_empty() || entries.len() + slots.len() > MAX_CLUSTERS {
                late.push(*id);
            } else {
                entries.extend(slots.iter().map(|s| [*id, *s]));
                stats.detailed += 1;
                self.pool.touch(shape, self.frame);
            }
        }
        missing.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
        let mut seen = std::collections::HashSet::new();
        missing.retain(|m| seen.insert(m.1));
        stats.missing = missing.len();
        missing.truncate(MAX_REQUESTS);
        self.streamer.request(missing.iter().rev().map(|m| m.1).collect());

        // 階ごとに分けて送ると転送の呼び出しだけで数msかかるので、1回にまとめる
        let boxes: Vec<u32> = visible.iter().map(|v| &v.boxes).chain([&late]).flatten().copied().collect();
        self.queue.write_buffer(&self.boxes, 0, bytemuck::cast_slice(&boxes));
        stats.boxes = boxes.len();
        stats.clusters = entries.len();
        self.queue.write_buffer(&self.entries, 0, bytemuck::cast_slice(&entries));
        let uniform = CameraUniform { view_proj: cam.view_proj(w as f32 / h as f32), eye: cam.eye, pad: 0.0 };
        self.queue.write_buffer(&self.camera, 0, bytemuck::bytes_of(&uniform));

        // 描画量が目標を超えたら詳細に描く範囲を狭め、余裕ができたら戻す
        if entries.len() > self.target_clusters {
            self.detail_px *= (entries.len() as f32 / self.target_clusters as f32).sqrt().clamp(1.02, 1.5);
        } else if entries.len() < self.target_clusters * 7 / 10 {
            self.detail_px = (self.detail_px * 0.95).max(DETAIL_PX);
        }

        self.draw(cam, target, w, h, stats.boxes as u32, stats.clusters as u32);
        stats.cpu_ms = start.elapsed().as_secs_f32() * 1e3;
        stats
    }

    /// 完成した形状をGPUへ送る
    fn receive(&mut self) {
        let mut sent = 0;
        while sent < UPLOAD_CLUSTERS {
            let Some((shape, data)) = self.streamer.receive() else { break };
            if !self.pool.slots(shape).is_empty() {
                continue;
            }
            // 直前のフレームで使った形状は残す
            if let Some(slots) = self.pool.allocate(shape, data.len(), self.frame - 1) {
                for (s, Cluster(bytes)) in slots.iter().zip(&data) {
                    self.queue.write_buffer(&self.geometry, *s as u64 * CLUSTER_BYTES as u64, bytes);
                }
                sent += data.len();
            } else {
                // 使用中の形状だけで上限に達した。詳細に描く範囲を狭める。
                self.detail_px *= 1.1;
                break;
            }
        }
    }

    fn draw(&mut self, cam: &Camera, target: &wgpu::TextureView, w: u32, h: u32, boxes: u32, clusters: u32) {
        if self.attachments.as_ref().is_none_or(|a| a.size != (w, h)) {
            self.depth_map = None;
            let make = |format, extra| {
                self.device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: None,
                        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                        mip_level_count: 1,
                        sample_count: self.samples,
                        dimension: wgpu::TextureDimension::D2,
                        format,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | extra,
                        texture_binding_view_dimension: None,
                        view_formats: &[],
                    })
                    .create_view(&Default::default())
            };
            // 色は描画後に縮小して捨てるので、Appleシリコンでは主記憶を使わずに済む
            let color = (self.samples > 1).then(|| make(self.format, wgpu::TextureUsages::TRANSIENT_ATTACHMENT));
            let depth = make(wgpu::TextureFormat::Depth32Float, wgpu::TextureUsages::TEXTURE_BINDING);
            let readback = Readback::new(&self.device, &depth, w, h, self.samples);
            self.attachments = Some(Attachments { size: (w, h), color, depth, readback });
        }
        let Some(Attachments { color, depth, readback, .. }) = &mut self.attachments else { return };
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color.as_ref().unwrap_or(target),
                    depth_slice: None,
                    resolve_target: color.is_some().then_some(target),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.78, g: 0.84, b: 0.90, a: 1.0 }),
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
            pass.set_bind_group(0, &self.bind, &[]);
            pass.set_pipeline(&self.pipelines[1]);
            pass.draw(0..192, 0..clusters);
            pass.set_pipeline(&self.pipelines[0]);
            pass.draw(0..14, 0..boxes);
        }
        let slot = if self.occlusion { readback.encode(&mut encoder, cam) } else { None };
        self.queue.submit([encoder.finish()]);
        if let Some(i) = slot {
            readback.map(i);
        }
    }

    pub fn wait(&self) -> Result<()> {
        self.device
            .poll(wgpu::PollType::Wait { submission_index: None, timeout: None })
            .context("GPUの完了待ちに失敗")?;
        Ok(())
    }
}
