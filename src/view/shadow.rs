//! 影の画像：太陽から見た深度の画像。視点の周りは細かく、遠くは粗く、最大4枚作る。
//! 太陽と建物が変わらず、視点も大きく動かなければ、作り直さずに使い回す。
//! ふだんの3Dに影を付けるとき（Shade）と、リアルな3D（daylight.rs）で使う。

use super::engine::{ALL, CameraUniform, Engine, FEW, Gpu, Look, MAX_CLUSTERS, NO_CLIP};
use super::pool::{GLASS_SLOT, SLOT, SMALL_SLOT};
use crate::doc::Role;
use glam::{Mat4, Vec2, Vec3, Vec4};
use rayon::prelude::*;

/// 影の画像の形式。深度だけを16ビットで持つ。
pub(super) const SHADOW: wgpu::TextureFormat = wgpu::TextureFormat::Depth16Unorm;
/// 太陽の影の画像の1辺の画素数と枚数。視点に近い範囲から順に写す。画素数を増やすと影の輪郭が細かくなり、描く手間とメモリが増える。
const MAP: u32 = 2048;
pub(super) const MAPS: usize = 4;
/// 1枚ごとに、写す範囲の幅を何倍にするか
const STEP: f32 = 3.2;
/// いちばん細かい影の画像が写す範囲の、幅の半分（m）の下限
const NEAREST: f32 = 24.0;
/// 影の画像でこれより大きく写る部材（半径、画素）は、正確な形状で描く
const CAST_PX: f32 = 3.0;
/// 影の画像1枚に描くクラスタ数の上限
const CAST_CLUSTERS: usize = 60_000;

/// 影の画像を作った条件：光の向き、モデルのバージョン、隠した分類、表示する高さの範囲
type CastKey = (Vec3, u32, u32, Vec2);

/// 影の画像1枚
#[derive(Clone, Copy)]
pub(super) struct Cast {
    center: Vec3,
    /// 写した範囲の、幅の半分（m）。0 なら、まだない。
    half: f32,
    key: CastKey,
    /// 正確な形状がまだ用意できず、直方体で代用したか省いた部材の数
    missing: usize,
    /// 形状がそろうのを待って描き直した回数
    tries: u32,
    /// 描いたときまでに作った形状の数と、描いたコマ
    made: usize,
    frame: u32,
}

/// まだ描いていない影の画像
pub(super) const NO_CAST: Cast = Cast { center: Vec3::ZERO, half: 0.0, key: (Vec3::ZERO, 0, 0, NO_CLIP), missing: 0, tries: 0, made: 0, frame: 0 };

impl Cast {
    /// 視点からの、写した範囲の中心と、幅の半分
    pub(super) fn from(&self, eye: Vec3) -> Vec4 {
        (self.center - eye).extend(self.half)
    }

    /// 描いた後にできた形状を加えて、描き直すか。形状がそろう（done）までは、何度も描き直すほど間を空ける。
    fn stale(&self, made: usize, frame: u32, done: bool) -> bool {
        self.missing > 0 && self.made != made && self.tries < 40 && (done || frame.wrapping_sub(self.frame) >= 1 << self.tries.min(5))
    }
}

/// 影の画像を写す範囲。sun は光の来る向きで、空の向きのこともある。
struct Frame {
    center: Vec3,
    half: f32,
    across: Vec3,
    along: Vec3,
    sun: Vec3,
    /// 画像の1辺の画素数
    side: u32,
}

impl Frame {
    /// 範囲の中心からの差を、影の画像の位置と深度へ直す変換。深度は、太陽の側が 0、反対側が 1。
    fn matrix(&self) -> Mat4 {
        let (r, u, d) = (self.across / self.half, self.along / self.half, -self.sun / (self.half * 6.0));
        Mat4::from_cols(Vec4::new(r.x, u.x, d.x, 0.0), Vec4::new(r.y, u.y, d.y, 0.0), Vec4::new(r.z, u.z, d.z, 0.0), Vec4::new(0.0, 0.0, 0.5, 1.0))
    }
}

/// 太陽の向きに垂直な、影の画像の横と縦の向き
pub(super) fn sides(sun: Vec3) -> (Vec3, Vec3) {
    let across = Vec3::Z.cross(sun).try_normalize().unwrap_or(Vec3::X);
    (across, sun.cross(across))
}

/// 影の画像を描く手順と、作業用のバッファ
pub(super) struct Caster {
    /// 通常用と、高さで切断するとき用。それぞれ直方体、クラスタ。
    pipelines: [[wgpu::RenderPipeline; 2]; 2],
    camera: wgpu::Buffer,
    boxes: wgpu::Buffer,
    entries: wgpu::Buffer,
    /// 影の画像のために足りない形状。画面に見えている形状より後に作る。
    pub wanted: Vec<u32>,
    /// いちばん細かい影の画像の、写す範囲の段
    scale: Option<i32>,
    pub sampler: wgpu::Sampler,
}

impl Caster {
    pub fn new(gpu: &Gpu, instances: &wgpu::BindGroupLayout) -> Self {
        use wgpu::{BufferUsages as U, CompareFunction as C};
        let device = &gpu.device;
        let source = super::engine::source() + include_str!("cast.wgsl");
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("cast"), source: wgpu::ShaderSource::Wgsl(source.into()) });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(instances)], immediate_size: 0 });
        let pipelines = [None, Some("cast_clip")].map(|fragment| {
            [("cast_box", wgpu::PrimitiveTopology::TriangleStrip), ("cast_cluster", wgpu::PrimitiveTopology::TriangleList)].map(|(vertex, topology)| {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(vertex),
                    layout: Some(&layout),
                    vertex: wgpu::VertexState { module: &module, entry_point: Some(vertex), compilation_options: Default::default(), buffers: &[] },
                    primitive: wgpu::PrimitiveState { topology, ..Default::default() },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: SHADOW,
                        depth_write_enabled: Some(true),
                        depth_compare: Some(C::Less),
                        stencil: Default::default(),
                        bias: wgpu::DepthBiasState { constant: 1, slope_scale: 1.5, clamp: 0.0 },
                    }),
                    multisample: Default::default(),
                    fragment: fragment.map(|entry| wgpu::FragmentState { module: &module, entry_point: Some(entry), compilation_options: Default::default(), targets: &[] }),
                    multiview_mask: None,
                    cache: None,
                })
            })
        });
        Caster {
            pipelines,
            camera: gpu.buffer("cast camera", size_of::<CameraUniform>() as u64, U::UNIFORM),
            boxes: gpu.buffer("cast boxes", 4, U::STORAGE),
            entries: gpu.buffer("cast entries", MAX_CLUSTERS as u64 * 8, U::STORAGE),
            wanted: vec![],
            scale: None,
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                compare: Some(C::LessEqual),
                ..Default::default()
            }),
        }
    }

    /// 足りない形状の重複を除く
    pub fn tidy(&mut self) {
        let mut once = std::collections::HashSet::new();
        self.wanted.retain(|k| once.insert(*k));
    }
}

/// 1辺が side 画素の深度の画像を count 枚
pub(super) fn maps(gpu: &Gpu, label: &str, side: u32, count: usize) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: side, height: side, depth_or_array_layers: count as u32 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: SHADOW,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

/// 太陽の影の画像
pub(super) struct Sun {
    pub maps: wgpu::Texture,
    pub casts: [Cast; MAPS],
}

impl Sun {
    pub fn new(gpu: &Gpu) -> Self {
        Sun { maps: maps(gpu, "sun maps", MAP, MAPS), casts: [NO_CAST; MAPS] }
    }
}

/// 1コマの間に描き直す影の画像の、写す範囲と残りの枚数
pub(super) struct Round {
    /// 建物全体の中心と、半径
    whole: (Vec3, f32),
    /// 見ている所
    focus: Vec3,
    /// いちばん細かい画像が写す範囲の、幅の半分（m）
    pub nearest: f32,
    moving: bool,
    left: u32,
    /// まだ仕上がっていないものがあるか
    pub late: bool,
}

/// ふだんの3Dに影を付けるときに使うもの
pub struct Shade {
    pub(super) caster: Caster,
    sun: Sun,
    setup: wgpu::Buffer,
    layout: wgpu::BindGroupLayout,
    pub(super) pipelines: [[wgpu::RenderPipeline; 3]; 2],
}

/// shade.wgsl の Setup と、項目の順と大きさをそろえる
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Setup {
    sun: Vec4,
    across: Vec4,
    along: Vec4,
    maps: [Vec4; MAPS],
}

/// 影を付けて描くシェーダー
fn source() -> String {
    super::engine::source() + include_str!("shade.wgsl") + include_str!("sunlit.wgsl")
}

impl Shade {
    fn new(gpu: &Gpu, instances: &wgpu::BindGroupLayout, format: wgpu::TextureFormat, samples: u32) -> Self {
        let device = &gpu.device;
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shade"),
            entries: &[
                entry(0, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
                entry(1, wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false }),
                entry(2, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison)),
            ],
        });
        let both = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(instances), Some(&layout)], immediate_size: 0 });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("shade"), source: wgpu::ShaderSource::Wgsl(source().into()) });
        Shade {
            caster: Caster::new(gpu, instances),
            sun: Sun::new(gpu),
            setup: gpu.buffer("shade", size_of::<Setup>() as u64, wgpu::BufferUsages::UNIFORM),
            pipelines: super::engine::pipelines(device, &module, &both, format, samples, ["fs_shade", "fs_shade_clip", "fs_shade_glass", "fs_shade_glass_clip"]),
            layout,
        }
    }
}

impl Engine {
    /// 影の画像に写る部材：直方体で描くものと、(影の画像での半径, 正確な形状で描くもの)
    fn casters(&self, f: &Frame, look: &Look) -> (Vec<u32>, Vec<(f32, u32)>) {
        // 影の画像の1画素が、実際の長さで何 m に当たるか。これより小さい部材は写さない。
        let texel = f.half * 2.0 / f.side as f32;
        // 太陽の向きには範囲を区切らない。遠くの高い建物も、影を落とすことがある。
        let outside = |center: Vec3, reach: &dyn Fn(Vec3) -> f32| [f.across, f.along].iter().any(|a| (center - f.center).dot(*a).abs() > f.half + reach(*a));
        let parts: Vec<_> = self
            .scene
            .chunks
            .par_iter()
            .filter_map(|c| {
                let gone = |min: Vec3, max: Vec3| {
                    let half = (max - min) / 2.0;
                    max.z < look.clip.x || min.z > look.clip.y || outside((min + max) / 2.0, &|a| a.abs().dot(half))
                };
                if c.groups.is_empty() || gone(c.min, c.max) {
                    return None;
                }
                let (mut boxes, mut detail) = (vec![], vec![]);
                for g in c.groups.iter().filter(|g| g.radius >= texel && !gone(g.min, g.max)) {
                    for k in g.first..g.first + g.count {
                        let i = &self.scene.instances[k as usize];
                        let r = Vec3::from(i.half).length();
                        if r < texel || look.hidden >> i.category() & 1 == 1 || outside(Vec3::from(i.center), &|_| r) {
                            continue;
                        }
                        if r > CAST_PX * texel && !i.is_box() { detail.push((r / texel, k)) } else { boxes.push(k) }
                    }
                }
                Some((boxes, detail))
            })
            .collect();
        let boxes = parts.iter().flat_map(|p| &p.0).copied().collect();
        (boxes, parts.into_iter().flat_map(|p| p.1).collect())
    }

    /// 影の画像を1枚、maps の k 番目に描く。old は、そこにある前の画像の条件。
    fn cast(&mut self, c: &mut Caster, maps: &wgpu::Texture, k: usize, f: &Frame, look: &Look, key: CastKey, old: Cast) -> Cast {
        // 1. 大きく写る部材から順に、使う形状の段を選び、描くクラスタを集める
        let (mut boxes, mut detail) = self.casters(f, look);
        let chain = look.chain();
        detail.par_sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
        let (mut entries, mut few): (Vec<[u32; 2]>, Vec<[u32; 2]>) = (vec![], vec![]);
        let mut missing = 0;
        for (px, id) in detail {
            let i = &self.scene.instances[id as usize];
            // 影の縁はぼかすので、ずれは2画素まで許す。簡単な陰影では、さらに粗い形で済ませる。
            let ease = if chain == 0 { 2.0 } else { 5.0 };
            let (ready, want) = self.pool.choose(i.shape, self.pool.level(i, px, ease, chain));
            // 簡単な陰影の影は、細かさが違っても見分けにくいので、画面用にできている段で済ませる
            if let Some(k) = want.filter(|_| ready.is_none() || chain == 0) {
                missing += 1;
                c.wanted.push(k);
            }
            // 形状ができるまでは写さない。大きな部材を直方体で代用すると、中にある物がすべて陰になる。
            let Some(key) = ready else { continue };
            let slots = self.pool.slots(key);
            if entries.len() + few.len() / 4 + slots.len() > CAST_CLUSTERS {
                boxes.push(id);
                continue;
            }
            for s in slots.iter().filter(|s| *s & GLASS_SLOT == 0) {
                if s & SMALL_SLOT != 0 { few.push([id, s & SLOT]) } else { entries.push([id, s & SLOT]) }
            }
            self.pool.touch(key, self.frame);
        }
        // 2. 三角形の多いクラスタ、少ないクラスタの順に並べ、描画命令を1回ずつで済ませる
        let full = entries.len() as u32;
        entries.append(&mut few);
        entries.truncate(MAX_CLUSTERS);
        // 同じ条件での描き直しなら回数を数え、回数に応じて間隔を空ける（Cast::stale）
        let tries = if old.key == key && old.center == f.center && old.half == f.half { old.tries + 1 } else { 0 };
        let gpu = &self.gpu;
        if c.boxes.size() < boxes.len() as u64 * 4 {
            c.boxes = gpu.buffer("cast boxes", boxes.len() as u64 * 8, wgpu::BufferUsages::STORAGE);
        }
        // 3. 光の側から見る変換と、描く部材とクラスタの番号を送る
        let uniform = CameraUniform { view_proj: f.matrix(), eye: f.center, ortho: f.half, dir: -f.sun, edges: 0.0, clip: look.clip, pad: Vec2::ZERO };
        gpu.queue.write_buffer(&c.camera, 0, bytemuck::bytes_of(&uniform));
        gpu.queue.write_buffer(&c.boxes, 0, bytemuck::cast_slice(&boxes));
        gpu.queue.write_buffer(&c.entries, 0, bytemuck::cast_slice(&entries));
        let bind = self.gather([&c.camera, &self.instances, &c.boxes, &c.entries, &self.geometry, &self.looks.0]);
        // 4. 深度だけを描く。画面の深度とは逆に、光に近いほど値が小さい。
        let view = maps.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2), base_array_layer: k as u32, array_layer_count: Some(1), ..Default::default() });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cast"),
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &view,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            let [solid, clusters] = &c.pipelines[(look.clip != NO_CLIP) as usize];
            pass.set_bind_group(0, &bind, &[]);
            pass.set_pipeline(clusters);
            pass.draw(ALL, 0..full);
            pass.draw(FEW, full..entries.len() as u32);
            pass.set_pipeline(solid);
            pass.draw(0..14, 0..boxes.len() as u32);
        }
        gpu.send([encoder.finish()]);
        Cast { center: f.center, half: f.half, key, missing, tries, made: self.pool.made, frame: self.frame }
    }

    /// 視点の真下にある、敷地の面のうち、いちばん高いものの高さ。なければ low。
    /// 深い地下のある建物では、建物全体のいちばん低い所を地面とみなすと、地上から見たときの影が粗くなるため。
    fn footing(&self, eye: Vec3, low: f32) -> f32 {
        let over = |lo: Vec3, hi: Vec3| lo.x <= eye.x && eye.x <= hi.x && lo.y <= eye.y && eye.y <= hi.y && lo.z < eye.z;
        let list = self.scene.chunks.iter().filter(|c| over(c.min, c.max)).flat_map(|c| &c.groups).filter(|g| over(g.min, g.max));
        list.flat_map(|g| &self.scene.instances[g.first as usize..(g.first + g.count) as usize]).filter(|i| i.category() == crate::derive::GROUND || i.category() == Role::Site as u32).fold(low, |z, i| {
            let (mid, half) = (Vec3::from(i.center), i.world_half());
            // 起伏のある地形は、囲む箱の上端が視点より高ければ、中ほどの高さで代える
            let top = if mid.z + half.z < eye.z { mid.z + half.z } else { mid.z };
            if over(mid - half, mid + half) && top < eye.z { z.max(top) } else { z }
        })
    }

    /// 影の画像を描き直す準備。視点を動かしている間は1コマに1枚だけにして、1コマの時間を延ばさない。
    /// range は部材全体の範囲、ground は地面の高さ。
    pub(super) fn round(&self, c: &mut Caster, look: &Look, range: (Vec3, Vec3), ground: f32, moving: bool) -> Round {
        c.wanted.iter_mut().for_each(|k| *k = self.pool.follow(*k));
        c.wanted.retain(|k| !self.pool.ready(*k));
        // 見ている所までの距離。水平に近い向きでは、目の前とみなす。
        let cam = &look.cam;
        let dir = cam.axes().0;
        let high = (cam.eye.z - self.footing(cam.eye, ground)).max(1.5);
        let away = (high / (-dir.z).max(0.15)).min(high * 6.0).max(8.0);
        // 範囲は1.5倍ずつの段にする。境目で行き来しないように、少し超えただけでは変えない。
        let want = (away * 1.25 / NEAREST).max(1.0).log(1.5);
        let scale = c.scale.filter(|s| (*s as f32 - want).abs() < 0.8).unwrap_or(want.round() as i32);
        c.scale = Some(scale);
        Round {
            whole: ((range.0 + range.1) / 2.0, (range.1 - range.0).length() / 2.0),
            focus: cam.eye + dir * away,
            nearest: NEAREST * 1.5f32.powi(scale),
            moving,
            left: if moving { 1 } else { 4 },
            late: false,
        }
    }

    /// 影の画像のうち maps の k 番目を、必要なら描き直す。light は光の来る向き、half は写す範囲の、幅の半分。
    #[allow(clippy::too_many_arguments)]
    pub(super) fn recast(&mut self, c: &mut Caster, r: &mut Round, maps: &wgpu::Texture, k: usize, old: Cast, light: Vec3, half: f32, look: &Look) -> Cast {
        let key = (light, self.scene.version, look.hidden, look.clip);
        let (across, along) = sides(light);
        let side = maps.width();
        // 建物全体が入る大きさになったら、全体を1枚に写す
        let (center, half) = if half >= r.whole.1 { r.whole } else { (r.focus, half) };
        // 中心は、写す範囲の3割ずれるまで動かさない。画素の境目にそろえて、影の縁が揺れるのを防ぐ。
        let current = old.key == key && old.half == half && [across, along].iter().all(|a| (center - old.center).dot(*a).abs() < half * 0.3);
        // 形状がそろっていないときは、できた分を加えて描き直す
        // 動かしている間は形状が増え続けるので、間を空ける方の扱いにする
        let done = !r.moving && c.wanted.is_empty() && self.ahead.is_empty();
        if current && !old.stale(self.pool.made, self.frame, done) {
            return old;
        }
        if r.left == 0 || current && !r.moving && self.frame % 4 != k as u32 % 4 {
            r.late = true;
            return old;
        }
        r.left -= 1;
        let center = if current { old.center } else {
            let step = half * 2.0 / side as f32 * 8.0;
            let snap = |a: Vec3| (center.dot(a) / step).round() * step;
            across * snap(across) + along * snap(along) + light * center.dot(light)
        };
        self.cast(c, maps, k, &Frame { center, half, across, along, sun: light, side }, look, key, old)
    }

    /// 太陽の影の画像を、止まっているときは細かいものから順に描き直す。建物全体が入る画像より粗いものは作らない。
    pub(super) fn cast_sun(&mut self, c: &mut Caster, r: &mut Round, s: &mut Sun, sun: Vec3, look: &Look) {
        let mut order: [usize; MAPS] = std::array::from_fn(|k| k);
        if r.moving {
            // 部材が動いている間は毎コマどれも古くなるので、描いてから時間のたったものを先にする
            order.sort_by_key(|k| s.casts[*k].frame);
        }
        for k in order {
            let half = r.nearest * STEP.powi(k as i32);
            s.casts[k] = if sun.z <= 0.0 || k > 0 && half / STEP >= r.whole.1 { NO_CAST } else { self.recast(c, r, &s.maps, k, s.casts[k], sun, half, look) };
        }
    }

    /// ふだんの3Dに影を付ける用意をする。sun は光の来る向き。戻り値は、影を読むための組と、影がまだ仕上がっていないか。
    pub(super) fn shade(&mut self, look: &Look, sun: Vec3, moving: bool) -> (Shade, wgpu::BindGroup, bool) {
        let mut s = self.shade.take().unwrap_or_else(|| Shade::new(&self.gpu, &self.layout, self.format, self.cfg.samples));
        let range = self.scene.chunks.iter().filter(|c| !c.groups.is_empty()).fold((Vec3::MAX, Vec3::MIN), |r, c| (r.0.min(c.min), r.1.max(c.max)));
        let range = if range.0.x <= range.1.x { range } else { (Vec3::ZERO, Vec3::ONE) };
        let mut r = self.round(&mut s.caster, look, range, range.0.z, moving);
        self.cast_sun(&mut s.caster, &mut r, &mut s.sun, sun, look);
        s.caster.tidy();
        if self.pool.used() as usize > self.roomy() {
            // 画面に見える形状の置き場を残すため、影だけに使う形状はあきらめる
            s.caster.wanted.clear();
        }
        let (across, along) = sides(sun);
        let setup = Setup { sun: sun.extend(0.0), across: across.extend(0.0), along: along.extend(0.0), maps: s.sun.casts.map(|c| c.from(look.cam.eye)) };
        self.gpu.queue.write_buffer(&s.setup, 0, bytemuck::bytes_of(&setup));
        let view = s.sun.maps.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        let bind = self.gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shade"),
            layout: &s.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: s.setup.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&s.caster.sampler) },
            ],
        });
        (s, bind, r.late)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shaders_are_valid() {
        use wgpu::naga::{front::wgsl::parse_str, valid};
        for source in [source(), crate::engine::source() + include_str!("cast.wgsl")] {
            let module = parse_str(&source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
            valid::Validator::new(valid::ValidationFlags::all(), valid::Capabilities::all()).validate(&module).unwrap();
        }
    }
}
