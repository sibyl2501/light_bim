//! 動かしている間の3Dを、レンダリングに近い見た目で描く。
//!
//! 光線を追わずに、次の近似で1コマずつ描き切る。
//! - 太陽の影：太陽から見た深度の画像を使う（shadow.rs）。
//! - 空と地面からの光：全方向の平均を少数の係数にまとめる（probe.wgsl）。屋根や壁にさえぎられる分は、空の12方向から見た粗い深度の画像で求め、
//!   隅は画面の深度から求めた分だけさらに暗くする（develop.wgsl）。
//! - 露出と階調：レンダリングと同じ式を使う（look/tone.wgsl）。

use crate::clock::Clock;
use crate::derive::Model;
use crate::engine::{ALL, Engine, FEW, Gpu, Look, NO_CLIP, Stats, View};
use crate::render::{self, Settings, Tone, sun, town};
use crate::scene::Instance;
use crate::shadow::{self, Cast, Caster, MAPS, NO_CAST, Sun, sides};
use glam::{Vec3, Vec4};

/// 光の強さを持つ画像の形式
const LIGHT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// 隅の暗がり、奥行き、空の見える割合を持つ画像の形式
const CORNER: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// 空がどれだけ見えるかを調べる向きの数。この割合が、日陰や軒下の明るさになる。少ないと明るさに段が付き、多いと深度の画像を描く手間が増える。
const WAYS: usize = 12;
/// 空の向きごとの深度の画像の、1辺の画素数
const WAY_MAP: u32 = 512;

/// 日時と天気、敷地の周りの条件。レンダリングの設定（render::Settings）から、3Dの表示に使う項目だけを取り出す。
/// 毎フレーム Setup に直し、real.wgsl、develop.wgsl、probe.wgsl へ渡す。値を変えると、次のフレームの光と色に反映される。
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Daylight {
    /// 太陽の (高度, 方位)（度）
    sun: (f64, f64),
    north: f64,
    haze: f64,
    clouds: f32,
    tone: Tone,
    lamps: bool,
    white: bool,
    /// 敷地がないときの、地面の高さ（m）
    ground: f32,
    town: u32,
}

impl Daylight {
    pub fn new(s: &Settings, ground: f32) -> Self {
        Daylight { sun: s.sun(), north: s.north, haze: s.haze, clouds: s.clouds, tone: s.tone(), lamps: s.lamps, white: s.white, ground, town: s.town }
    }
}

/// real.wgsl、develop.wgsl、probe.wgsl の Setup と、項目の順と大きさをそろえる
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Setup {
    sun: [f32; 3],
    sun_size: f32,
    sunlight: [f32; 3],
    ground: f32,
    white: u32,
    clouds: f32,
    lamp_gain: f32,
    ground_look: u32,
    size: [u32; 2],
    exposure: f32,
    vivid: f32,
    dusk: f32,
    blend: f32,
    town: u32,
    pad: u32,
    core: [f32; 4],
    front: Vec4,
    right: Vec4,
    up: Vec4,
    across: Vec4,
    along: Vec4,
    maps: [Vec4; MAPS],
    /// 画面の大きさ。size は、そのうち描いた大きさ。
    full: [u32; 4],
    /// 空の向きと、その深度の画像が写した範囲。並びは maps と同じ。
    ways: [Vec4; WAYS],
    open: [Vec4; WAYS],
}

/// 敷地の周り：地面と、想像の街並み。モデルか表示する分類が変わったときに作り直す。
struct Stage {
    key: (u32, u32, u32, f32),
    ground: f32,
    ground_look: u32,
    core: [f32; 4],
    town: Option<(wgpu::Buffer, u32)>,
    /// 想像の建物の番号が、tags の何番目から始まるか
    first: u32,
    /// 部材全体の範囲
    min: Vec3,
    max: Vec3,
}

/// 画面の大きさに合わせて作る画像
struct Screen {
    size: (u32, u32),
    /// 描画に使う4標本の画像と、それをならした画像
    many: Option<wgpu::TextureView>,
    light: wgpu::TextureView,
    corners: [wgpu::TextureView; 2],
}

/// 動かしている間の3Dの描画に使うもの。初めて使うときに作り、使わなくなったら破棄する。
pub struct Real {
    /// 光の条件と影の画像をまとめる組
    scene: wgpu::BindGroupLayout,
    /// 仕上げで読むものをまとめる組：測光、隅の計算、画面へ書き出し
    finish: [wgpu::BindGroupLayout; 2],
    /// 三角形を頂点番号の並びに書き出す手順と、その並び
    weld: wgpu::ComputePipeline,
    welded: wgpu::Buffer,
    /// 通常用と、高さで切断するとき用。それぞれ直方体、クラスタ、裏も描くクラスタ、ガラスの直方体、ガラスのクラスタ、遠くの葉。
    parts: [[wgpu::RenderPipeline; 6]; 2],
    /// 想像の街並み、地面、空
    outer: [wgpu::RenderPipeline; 3],
    probe: wgpu::ComputePipeline,
    /// 明るさを数える、露出を決める
    measure: [wgpu::ComputePipeline; 2],
    /// 隅の暗がり、そのむらをならす、仕上げ
    screens: [wgpu::RenderPipeline; 3],
    setup: wgpu::Buffer,
    table: wgpu::Buffer,
    gathered: wgpu::Buffer,
    meter: wgpu::Buffer,
    tags: wgpu::Buffer,
    looks: (wgpu::Buffer, u32),
    /// 小さく描いた画像を広げるときに使う
    smooth: wgpu::Sampler,
    caster: Caster,
    sun: Sun,
    /// 空の向きごとの深度の画像
    way_maps: wgpu::Texture,
    opens: [Cast; WAYS],
    screen: Option<Screen>,
    /// 空の表を作った条件と、そのときの太陽の明るさ
    sky: Option<((f64, f64), [f32; 3])>,
    /// 空からの光の係数を作った条件
    probed: Option<((f64, f64), f32, u32, u32)>,
    stage: Option<Stage>,
    /// 露出を測ったことがあるか
    metered: bool,
}

/// Real の用意。シェーダーの変換に時間がかかるので、別のスレッドで行い、その間はふだんの表示のままにする。
#[derive(Default)]
pub enum Light {
    #[default]
    Off,
    Making(crossbeam_channel::Receiver<Real>),
    On(Box<Real>),
    /// 用意できなかった。ふだんの表示のまま使い続ける。
    Failed,
}

impl Light {
    pub fn real(&self) -> Option<&Real> {
        if let Light::On(r) = self { Some(r) } else { None }
    }
}

/// 描画の手順を作るときに変わる所
struct Plan<'a> {
    vertex: &'a str,
    fragment: Option<&'a str>,
    strip: bool,
    cull: bool,
    target: Option<(wgpu::TextureFormat, Option<wgpu::BlendState>)>,
    depth: Option<(wgpu::TextureFormat, bool, wgpu::CompareFunction)>,
    bias: (i32, f32),
    samples: u32,
}

/// Plan から描画の手順を作る。wgpu の設定のうち、どの手順でも同じものはここで決める。
fn pipeline(device: &wgpu::Device, module: &wgpu::ShaderModule, layout: &wgpu::PipelineLayout, p: Plan) -> wgpu::RenderPipeline {
    let targets = [p.target.map(|(format, blend)| wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(p.fragment.unwrap_or(p.vertex)),
        layout: Some(layout),
        vertex: wgpu::VertexState { module, entry_point: Some(p.vertex), compilation_options: Default::default(), buffers: &[] },
        primitive: wgpu::PrimitiveState {
            topology: if p.strip { wgpu::PrimitiveTopology::TriangleStrip } else { wgpu::PrimitiveTopology::TriangleList },
            cull_mode: p.cull.then_some(wgpu::Face::Back),
            ..Default::default()
        },
        depth_stencil: p.depth.map(|(format, write, compare)| wgpu::DepthStencilState {
            format,
            depth_write_enabled: Some(write),
            depth_compare: Some(compare),
            stencil: Default::default(),
            bias: wgpu::DepthBiasState { constant: p.bias.0, slope_scale: p.bias.1, clamp: 0.0 },
        }),
        multisample: wgpu::MultisampleState { count: p.samples, ..Default::default() },
        fragment: p.fragment.map(|entry| wgpu::FragmentState {
            module,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            targets: if targets[0].is_some() { &targets } else { &[] },
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// シェーダーに渡すバッファの宣言
fn buffer_entry(binding: u32, visibility: wgpu::ShaderStages, ty: wgpu::BufferBindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry { binding, visibility, ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None }, count: None }
}

/// シェーダーに渡す画像の宣言。depth は深度か、many は1画素に標本が複数あるか、array は何枚も重ねた画像か。
fn texture_entry(binding: u32, visibility: wgpu::ShaderStages, depth: bool, many: bool, array: bool) -> wgpu::BindGroupLayoutEntry {
    let sample_type = if depth { wgpu::TextureSampleType::Depth } else { wgpu::TextureSampleType::Float { filterable: true } };
    let view_dimension = if array { wgpu::TextureViewDimension::D2Array } else { wgpu::TextureViewDimension::D2 };
    wgpu::BindGroupLayoutEntry { binding, visibility, ty: wgpu::BindingType::Texture { sample_type, view_dimension, multisampled: many }, count: None }
}

/// 描画、空からの光の係数、仕上げのシェーダー。many は、深度の画像が複数の標本を持つか。
fn sources(many: bool) -> [String; 3] {
    use crate::palette::{SKY, SURFACE, TONE, shared};
    let source = include_str!("real.wgsl");
    // 光の条件の並びは real.wgsl に1つだけ書き、ほかの計算にも同じものを渡す
    let from = source.find("struct Setup {").unwrap_or(0);
    let setup = &source[from..from + source[from..].find("\n}\n").map_or(0, |n| n + 3)];
    let gathered = include_str!("gathered.wgsl");
    let kind = if many { "texture_depth_multisampled_2d" } else { "texture_depth_2d" };
    let develop = include_str!("develop.wgsl").replace("texture_depth_multisampled_2d", kind);
    [
        shared() + SURFACE + SKY + gathered + &crate::pool::shared() + include_str!("shader.wgsl") + include_str!("sunlit.wgsl") + source,
        shared() + SKY + setup + include_str!("probe.wgsl"),
        [TONE, setup, gathered, &develop].concat(),
    ]
}

impl Real {
    fn new(gpu: &Gpu, instances: &wgpu::BindGroupLayout, format: wgpu::TextureFormat, samples: u32) -> Self {
        use wgpu::{BufferBindingType as B, BufferUsages as U, ShaderStages as S};
        let device = &gpu.device;
        let read = B::Storage { read_only: true };
        let layout = |entries: &[wgpu::BindGroupLayoutEntry]| device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries });
        // 1. シェーダーに渡すものの並び。scene は部材を描くとき、finish は明るさを測る計算と、画面に仕上げるときに使う。
        let scene = layout(&[
            buffer_entry(0, S::VERTEX_FRAGMENT, B::Uniform),
            buffer_entry(1, S::VERTEX_FRAGMENT, read),
            buffer_entry(2, S::VERTEX_FRAGMENT, read),
            buffer_entry(3, S::VERTEX_FRAGMENT, read),
            texture_entry(4, S::VERTEX_FRAGMENT, true, false, true),
            wgpu::BindGroupLayoutEntry { binding: 5, visibility: S::VERTEX_FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison), count: None },
        ]);
        let many = samples > 1;
        let finish = [(S::COMPUTE, B::Storage { read_only: false }), (S::FRAGMENT, read)].map(|(stage, meter)| {
            layout(&[
                buffer_entry(0, stage, B::Uniform),
                texture_entry(1, stage, false, false, false),
                texture_entry(2, stage, true, many, false),
                texture_entry(3, stage, false, false, false),
                buffer_entry(4, stage, meter),
                buffer_entry(5, stage, read),
                texture_entry(6, stage, true, false, true),
                wgpu::BindGroupLayoutEntry { binding: 7, visibility: stage, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison), count: None },
                wgpu::BindGroupLayoutEntry { binding: 8, visibility: stage, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ])
        });
        let pipeline_layout = |groups: &[Option<&wgpu::BindGroupLayout>]| device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: groups, immediate_size: 0 });
        // 2. シェーダー
        let module = |label, source: String| device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(label), source: wgpu::ShaderSource::Wgsl(source.into()) });
        let [real, probe, develop] = sources(many);
        let (real, probe, develop) = (module("real", real), module("probe", probe), module("develop", develop));

        use wgpu::CompareFunction as C;
        let depth = wgpu::TextureFormat::Depth32Float;
        // 3. 部材を描く手順。切断の有無ごとに6つずつ。深度は手前ほど大きいので、大きい方を残す（Greater）。
        let main = pipeline_layout(&[Some(instances), Some(&scene)]);
        // 奥の絵に透過の割合を掛け、映った空を足す。映った空は暗くしないので、空と地面からの光の割合（w）も同じだけ減らす。
        let over = |src, dst| wgpu::BlendComponent { src_factor: src, dst_factor: dst, operation: wgpu::BlendOperation::Add };
        let glass = wgpu::BlendState { color: over(wgpu::BlendFactor::One, wgpu::BlendFactor::SrcAlpha), alpha: over(wgpu::BlendFactor::Zero, wgpu::BlendFactor::SrcAlpha) };
        let parts = [false, true].map(|clip| {
            let make = |vertex, strip, clear: bool, cull: bool| {
                let fragment = match (vertex == "vs_leaf", clear, clip) {
                    (true, _, false) => "fs_leaf",
                    (true, _, true) => "fs_leaf_clip",
                    (_, false, false) => "fs_real",
                    (_, false, true) => "fs_real_clip",
                    (_, true, false) => "fs_real_glass",
                    (_, true, true) => "fs_real_glass_clip",
                };
                let p = Plan { vertex, fragment: Some(fragment), strip, cull: cull && !clip, target: Some((LIGHT, clear.then_some(glass))), depth: Some((depth, !clear, C::Greater)), bias: (0, 0.0), samples };
                pipeline(device, &real, &main, p)
            };
            // 葉は1枚の面で、枝は両端の開いた筒なので、裏も描く
            [make("vs_box", true, false, true), make("vs_welded", false, false, true), make("vs_solid", false, false, false), make("vs_box", true, true, true), make("vs_solid", false, true, true), make("vs_leaf", false, false, false)]
        });
        // 4. 部材の外側：想像の街並み、地面、空。空は、何も描かれていない画素だけに塗る（Equal）。
        let outer = [("vs_town", "fs_town", true, true, C::Greater), ("vs_ground", "fs_ground", true, false, C::Greater), ("vs_sky", "fs_sky", false, false, C::Equal)].map(|(vertex, fragment, strip, cull, compare)| {
            let write = compare == C::Greater;
            pipeline(device, &real, &main, Plan { vertex, fragment: Some(fragment), strip, cull, target: Some((LIGHT, None)), depth: Some((depth, write, compare)), bias: (0, 0.0), samples })
        });
        // 5. 画像を描かない計算（空の光、明るさの測定、頂点の並べ直し）と、画面全体に掛ける仕上げ
        let compute = |module: &wgpu::ShaderModule, entry, layout: Option<&wgpu::BindGroupLayout>| {
            let layout = layout.map(|l| pipeline_layout(&[Some(l)]));
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(entry), layout: layout.as_ref(), module, entry_point: Some(entry), compilation_options: Default::default(), cache: None })
        };
        let weld = {
            let source = super::engine::source() + include_str!("weld.wgsl");
            let own = layout(&[buffer_entry(0, S::COMPUTE, B::Storage { read_only: false })]);
            let layout = pipeline_layout(&[Some(instances), Some(&own)]);
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some("weld"), layout: Some(&layout), module: &module("weld", source), entry_point: Some("weld"), compilation_options: Default::default(), cache: None })
        };
        let last = pipeline_layout(&[Some(&finish[1])]);
        let screens = [("corner", CORNER), ("smoothed", CORNER), ("develop", format)].map(|(fragment, format)| {
            pipeline(device, &develop, &last, Plan { vertex: "vs", fragment: Some(fragment), strip: false, cull: false, target: Some((format, None)), depth: None, bias: (0, 0.0), samples: 1 })
        });
        Real {
            probe: compute(&probe, "main", None),
            measure: ["gauge", "measure"].map(|entry| compute(&develop, entry, Some(&finish[0]))),
            scene, finish, weld, parts, outer, screens,
            welded: gpu.buffer("welded", 32, U::STORAGE | U::INDEX),
            caster: Caster::new(gpu, instances),
            sun: Sun::new(gpu),
            way_maps: shadow::maps(gpu, "way maps", WAY_MAP, WAYS),
            setup: gpu.buffer("setup", size_of::<Setup>() as u64, U::UNIFORM),
            table: gpu.buffer("sky", (sun::SKY_W * sun::SKY_H * 16) as u64, U::STORAGE),
            gathered: gpu.buffer("probe", 18 * 16, U::STORAGE),
            meter: gpu.buffer("meter", 132 * 4, U::STORAGE),
            tags: gpu.buffer("tags", 4, U::STORAGE),
            looks: (gpu.buffer("looks", (size_of::<crate::palette::Row>() * crate::palette::SLOTS) as u64, U::STORAGE), 0),
            smooth: device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() }),
            opens: [NO_CAST; WAYS],
            screen: None,
            sky: None,
            probed: None,
            stage: None,
            metered: false,
        }
    }

    /// 影の画像のために足りない形状。画面に見えている形状より後に作る。
    pub fn wanted(&self) -> &[u32] {
        &self.caster.wanted
    }
}

/// 空の k 番目の向き。地平線の近くを除いた空を、ほぼ均等に分ける。
fn way(k: usize) -> Vec3 {
    let z = 0.1 + 0.9 * (k as f32 + 0.5) / WAYS as f32;
    // 黄金角（約137.5度、ラジアン）ずつ回すと、向きの数によらず偏りの少ない並びになる
    let a = k as f32 * 2.399_963;
    Vec3::new(a.cos() * (1.0 - z * z).sqrt(), a.sin() * (1.0 - z * z).sqrt(), z)
}

impl Engine {
    /// 敷地の周りの地面と、想像の街並みを用意する。前と同じ条件なら何もしない。
    pub fn surround(&mut self, look: &Look, model: &Model) {
        let Some(light) = look.light else { return self.dim() };
        let key = (self.scene.version, look.hidden, if look.clip == NO_CLIP { light.town } else { town::NONE }, light.ground);
        let gpu = self.gpu.clone();
        match &self.real {
            Light::Off => {
                let (send, get) = crossbeam_channel::bounded(1);
                let (gpu, layout, format, samples) = (gpu.clone(), self.layout.clone(), self.format, self.cfg.samples);
                std::thread::spawn(move || send.send(Real::new(&gpu, &layout, format, samples)));
                self.real = Light::Making(get);
            }
            Light::Making(get) => match get.try_recv() {
                Ok(r) => self.real = Light::On(Box::new(r)),
                Err(crossbeam_channel::TryRecvError::Disconnected) => self.real = Light::Failed,
                Err(_) => {}
            },
            Light::On(_) | Light::Failed => {}
        }
        let Light::On(real) = &mut self.real else { return };
        if real.stage.as_ref().is_some_and(|s| s.key == key) {
            return;
        }
        let scene = &self.scene;
        let shown: Vec<usize> = (0..scene.chunks.len()).flat_map(|c| scene.chunk_range(c)).filter(|k| look.hidden >> scene.instances[*k].category() & 1 == 0).collect();
        let list: Vec<Instance> = shown.iter().map(|k| scene.instances[*k]).collect();
        let (min, max) = list.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), i| (a.min(Vec3::from(i.center) - i.world_half()), b.max(Vec3::from(i.center) + i.world_half())));
        let (ground, ground_look) = render::ground(&list, model, light.ground);
        let town = if key.2 == town::NONE || list.is_empty() { vec![] } else { town::beyond(key.2, &list, model, light.ground) };
        // 部材の番号は、レンダリングと同じ値にする。想像の建物の番号は、その後ろに続ける。
        let mut tags: Vec<u32> = (0..scene.instances.len()).map(|k| render::tag(scene.ids.get(k).copied().unwrap_or(k as u32))).collect();
        let first = tags.len() as u32;
        tags.extend((0..town.len()).map(|k| render::tag((list.len() + k) as u32)));
        let usage = wgpu::BufferUsages::STORAGE;
        if real.tags.size() < tags.len() as u64 * 4 {
            real.tags = gpu.buffer("tags", (tags.len() as u64 * 4).max(4), usage);
        }
        gpu.queue.write_buffer(&real.tags, 0, bytemuck::cast_slice(&tags));
        let town = (!town.is_empty()).then(|| {
            let b = gpu.buffer("town", size_of_val(&town[..]) as u64, usage);
            gpu.queue.write_buffer(&b, 0, bytemuck::cast_slice(&town));
            (b, town.len() as u32)
        });
        let core = if list.is_empty() { [0.0; 4] } else { town::core(&list) };
        real.stage = Some(Stage { key, ground, ground_look, core, town, first, min, max });
    }

    /// 影の画像などを破棄する。使わない間は、メモリを空ける。
    pub fn dim(&mut self) {
        if !matches!(self.real, Light::Failed) {
            self.real = Light::Off;
        }
    }

    /// 光の条件があるのに、まだふだんの表示で描いているか
    pub fn dawning(&self) -> bool {
        matches!(self.real, Light::Making(_))
    }

    /// shader.wgsl が読む組を作る
    pub fn gather(&self, buffers: [&wgpu::Buffer; 6]) -> wgpu::BindGroup {
        let entries: Vec<_> = buffers.iter().enumerate().map(|(i, b)| wgpu::BindGroupEntry { binding: i as u32, resource: b.as_entire_binding() }).collect();
        self.gpu.device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &self.layout, entries: &entries })
    }

    /// 太陽の影の画像と、空の向きごとの深度の画像を、必要な分だけ描き直す。戻り値は、まだ仕上がっていないものがあるか。
    fn cast_all(&mut self, real: &mut Real, look: &Look, sun: Vec3, moving: bool) -> bool {
        let Some(stage) = real.stage.as_ref().filter(|s| s.min.x <= s.max.x) else { return false };
        let mut r = self.round(&mut real.caster, look, (stage.min, stage.max), stage.ground, moving);
        self.cast_sun(&mut real.caster, &mut r, &mut real.sun, sun, look);
        // 空の向きは、コマごとに違うものから始めて、順に描き直す
        for j in 0..WAYS {
            let k = (self.frame as usize + j) % WAYS;
            let half = r.nearest * 1.5;
            real.opens[k] = self.recast(&mut real.caster, &mut r, &real.way_maps, k, real.opens[k], way(k), half, look);
        }
        real.caster.tidy();
        r.late
    }

    /// レンダリングに近い見た目で描く。full は画面の大きさ、size は描く大きさで、小さければ最後に広げる。
    /// 戻り値は、影の画像がまだ仕上がっていないか。
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_real(&mut self, real: &mut Real, view: &View, look: &Look, light: &Daylight, depth: &wgpu::TextureView, target: &wgpu::TextureView, full: (u32, u32), size: (u32, u32), stats: &Stats) -> bool {
        let gpu = self.gpu.clone();
        let (device, queue) = (&gpu.device, &gpu.queue);
        let sun = sun::direction(light.sun.0, light.sun.1, light.north);
        // 1. 素材の表と空の色の表を、変わったときだけ送り直す
        self.send_tables(real, light);
        // 2. 太陽の影の画像と、空の向きごとの深度の画像を、必要な分だけ描き直す
        let late = self.cast_all(real, look, sun, view.moving());
        let (Some(stage), Some((sky, sunlight))) = (&real.stage, real.sky) else { return false };

        // 3. 視点と光の条件をまとめて送る。どのシェーダーも、同じ Setup を読む。
        let setup = setup(real, stage, look, light, view.moving(), sunlight, full, size);
        queue.write_buffer(&real.setup, 0, bytemuck::bytes_of(&setup));
        real.metered = true;

        // 4. 途中の結果を描く画像を、画面の大きさが変わったときだけ作り直す
        if real.screen.as_ref().is_none_or(|s| s.size != full) {
            real.screen = Some(screens(device, self.cfg.samples, full));
        }

        let mut encoder = device.create_command_encoder(&Default::default());
        // 5. 空と地面から来る光を、向きごとの係数にまとめる。空か素材が変わったときだけ計算する。
        let probed = (sky, light.clouds, stage.ground_look, self.scene.looks_version);
        if real.probed != Some(probed) {
            let bind = group(device, &real.probe.get_bind_group_layout(0), &[&real.setup, &real.table, &real.looks.0, &real.gathered].map(|b| b.as_entire_binding()));
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&real.probe);
            pass.set_bind_group(0, &bind, &[]);
            pass.dispatch_workgroups(1, 1, 1);
            real.probed = Some(probed);
        }

        let [maps, ways] = [&real.sun.maps, &real.way_maps].map(|t| t.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() }));
        let parts = self.gather([&view.camera, &self.instances, &view.boxes, &view.entries, &self.geometry, &real.looks.0]);
        let scene = group(device, &real.scene, &[
            real.setup.as_entire_binding(), real.table.as_entire_binding(), real.tags.as_entire_binding(), real.gathered.as_entire_binding(),
            wgpu::BindingResource::TextureView(&maps), wgpu::BindingResource::Sampler(&real.caster.sampler),
        ]);
        // 6. 描くクラスタの三角形を、頂点の番号の並びに書き出す（weld.wgsl）。
        // 先頭の16バイトは三角形の数などで、その後ろに三角形1つにつき12バイトが続く。
        let spans = stats.spans();
        let triangles = self.weld(real, view, look, &spans, &parts, &mut encoder);
        // 7. 形状を描く。手前ほど深度の値が大きい（reversed-Z）ので、最も遠い 0 で消してから始める。
        self.draw_shapes(real, view, look, stats, (spans, triangles), (&parts, &scene), depth, size, &mut encoder);
        // 8. 描いた画像を仕上げる。k は、0 が計算シェーダー用、1 が描画用の組。
        self.develop(real, view, depth, target, &ways, full, size, &mut encoder);
        let timed = view.clock.as_ref().and_then(|c| c.encode(&mut encoder));
        gpu.submit(encoder.finish());
        if let (Some(c), Some(k)) = (&view.clock, timed) {
            c.map(k);
        }
        late
    }

    /// 素材の表（real.looks）と空の色の表（real.table）を、変わったときだけ GPU へ送り直す。
    ///
    /// 値の行き先：`Scene::looks`（palette.rs の色、粗さ、模様）は real.wgsl の `looks` になり、部材の色とつやを決める。
    /// `Daylight` の太陽の向きとかすみは、sun.rs の `sky` で空の色の表と日差しの強さ（`real.sky`）に変わり、空の色と、日なたの明るさに表れる。
    fn send_tables(&self, real: &mut Real, light: &Daylight) {
        let queue = &self.gpu.queue;
        if real.looks.1 != self.scene.looks_version {
            let rows: Vec<_> = self.scene.looks.iter().map(|r| r.linear()).collect();
            queue.write_buffer(&real.looks.0, 0, bytemuck::cast_slice(&rows));
            real.looks.1 = self.scene.looks_version;
        }
        let sky = (light.sun.0, light.haze);
        if real.sky.is_none_or(|s| s.0 != sky) {
            let (table, sunlight) = sun::sky(sky.0, sky.1);
            queue.write_buffer(&real.table, 0, bytemuck::cast_slice(&table));
            real.sky = Some((sky, sunlight));
        }
    }

    /// 描くクラスタの三角形を、頂点の番号の並び（real.welded）に書き出す計算を encoder に加える。戻り値は三角形の数。
    ///
    /// spans は、描く手順ごとの「何番目から何番目までのクラスタか」（`Stats::spans`）。0番目がふつうのクラスタ、1番目が三角形の少ないクラスタ。
    /// 並びにしておくと、隣り合う三角形で同じ頂点の計算を1回で済ませられる。画面に出る形は変わらず、1コマの時間だけが短くなる。
    fn weld(&self, real: &mut Real, view: &View, look: &Look, spans: &[std::ops::Range<u32>; 7], parts: &wgpu::BindGroup, encoder: &mut wgpu::CommandEncoder) -> usize {
        let gpu = &self.gpu;
        let triangles = spans[0].len() * crate::geometry::CLUSTER_TRIS + spans[1].len() * crate::geometry::SMALL_TRIS;
        let need = 16 + triangles as u64 * 12;
        if real.welded.size() < need {
            real.welded = gpu.buffer("welded", need * 5 / 4 / 4 * 4, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::INDEX);
        }
        gpu.queue.write_buffer(&real.welded, 0, bytemuck::cast_slice(&[spans[0].len() as u32, (look.clip != NO_CLIP) as u32, triangles as u32, 0]));
        {
            let bind = group(&gpu.device, &real.weld.get_bind_group_layout(1), &[real.welded.as_entire_binding()]);
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("weld"), timestamp_writes: view.clock.as_ref().map(Clock::start) });
            pass.set_pipeline(&real.weld);
            pass.set_bind_group(0, parts, &[]);
            pass.set_bind_group(1, &bind, &[]);
            let groups = triangles.div_ceil(64) as u32;
            pass.dispatch_workgroups(groups.min(256), groups.div_ceil(256), 1);
        }
        triangles
    }

    /// 形状を、光の強さの画像（screen.light）に描く。色はまだ画面用に直していない。
    ///
    /// 描く順は、不透明な形状、葉、直方体、想像の街並み、地面、空、ガラス。手前にある物の深度と比べて、隠れた画素の計算を省くために、この順にしている。
    /// - `look.clip`（3Dを切断する高さの範囲）：切断しているときは、裏を向いた面も描く手順（real.parts[1]）を使い、切り口の中が見えるようにする
    /// - `size`：描く大きさ。画面より小さければ、画像の左上だけを使う
    /// - `stats.panes`：直方体のうちガラスの数。並びの後ろに集めてあり、奥の色と混ぜるので最後に描く
    fn draw_shapes(&self, real: &Real, view: &View, look: &Look, stats: &Stats, (spans, triangles): ([std::ops::Range<u32>; 7], usize), (parts, scene): (&wgpu::BindGroup, &wgpu::BindGroup), depth: &wgpu::TextureView, size: (u32, u32), encoder: &mut wgpu::CommandEncoder) {
        let (Some(stage), Some(screen)) = (&real.stage, &real.screen) else { return };
        let shown = |z: f32| z >= look.clip.x && z <= look.clip.y;
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("real"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: screen.many.as_ref().unwrap_or(&screen.light),
                depth_slice: None,
                resolve_target: screen.many.is_some().then_some(&screen.light),
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: if screen.many.is_some() { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store } },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        let [boxes, clusters, leaves, glass_boxes, glass, distant] = &real.parts[(look.clip != NO_CLIP) as usize];
        let [town, ground, sky] = &real.outer;
        pass.set_viewport(0.0, 0.0, size.0 as f32, size.1 as f32, 0.0, 1.0);
        pass.set_scissor_rect(0, 0, size.0, size.1);
        pass.set_bind_group(1, scene, &[]);
        pass.set_bind_group(0, parts, &[]);
        let [_, _, leaf, few, clear, far, far_few] = spans;
        let panes = (stats.boxes - stats.panes) as u32;
        // 不透明な形状：ふつうのクラスタ、葉と枝、遠くの葉、直方体の順
        pass.set_pipeline(clusters);
        pass.set_index_buffer(real.welded.slice(16..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..triangles as u32 * 3, 0, 0..1);
        pass.set_pipeline(leaves);
        pass.draw(ALL, leaf);
        pass.draw(FEW, few);
        pass.set_pipeline(distant);
        pass.draw(ALL, far);
        pass.draw(FEW, far_few);
        pass.set_pipeline(boxes);
        pass.draw(0..14, 0..panes);
        // 敷地の周りの想像の建物。部材の並びの代わりに、建物の並びを渡して同じように描く。
        if let Some((b, n)) = &stage.town {
            pass.set_bind_group(0, &self.gather([&view.camera, b, &view.boxes, &view.entries, &self.geometry, &real.looks.0]), &[]);
            pass.set_pipeline(town);
            pass.draw(0..14, 0..*n);
            pass.set_bind_group(0, parts, &[]);
        }
        if shown(stage.ground) && look.cam.eye.z > stage.ground {
            pass.set_pipeline(ground);
            pass.draw(0..4, 0..1);
        }
        // 空は、まだ何も描かれていない画素だけに描く
        pass.set_pipeline(sky);
        pass.draw(0..3, 0..1);
        // ガラスは、奥の色を透かして見せるので最後に描く
        pass.set_pipeline(glass_boxes);
        pass.draw(0..14, panes..stats.boxes as u32);
        pass.set_pipeline(glass);
        pass.draw(ALL, clear);
    }

    /// 光の強さの画像を仕上げて、画面（target）に書き出す。
    ///
    /// 半分の大きさの画像 corners で隅の暗がりを求め（1枚目）、むらをならし（2枚目）、露出を測ってから、階調を整えて画面の大きさ full に広げる（3枚目）。
    /// 露出は real.meter に残り、次のコマとの間でなめらかに変わる。計算の中身は develop.wgsl にある。
    fn develop(&self, real: &Real, view: &View, depth: &wgpu::TextureView, target: &wgpu::TextureView, ways: &wgpu::TextureView, full: (u32, u32), size: (u32, u32), encoder: &mut wgpu::CommandEncoder) {
        let Some(screen) = &real.screen else { return };
        let finish = |k: usize, corners: &wgpu::TextureView| {
            group(&self.gpu.device, &real.finish[k], &[
                real.setup.as_entire_binding(), wgpu::BindingResource::TextureView(&screen.light), wgpu::BindingResource::TextureView(depth),
                wgpu::BindingResource::TextureView(corners), real.meter.as_entire_binding(),
                real.gathered.as_entire_binding(), wgpu::BindingResource::TextureView(ways), wgpu::BindingResource::Sampler(&real.caster.sampler), wgpu::BindingResource::Sampler(&real.smooth),
            ])
        };
        // 隅の暗がりを求め、むらをならし、露出を測ってから、画面へ書き出す
        let [a, b] = &screen.corners;
        let half = (size.0.div_ceil(2), size.1.div_ceil(2));
        for (pipeline, from, to, size) in [(&real.screens[0], b, a, half), (&real.screens[1], a, b, half), (&real.screens[2], b, target, full)] {
            if std::ptr::eq(to, target) {
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_bind_group(0, &finish(0, from), &[]);
                pass.set_pipeline(&real.measure[0]);
                pass.dispatch_workgroups(9, 6, 1);
                pass.set_pipeline(&real.measure[1]);
                pass.dispatch_workgroups(1, 1, 1);
            }
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("finish"),
                timestamp_writes: view.clock.as_ref().filter(|_| std::ptr::eq(to, target)).map(Clock::stop),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: to,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
            pass.set_viewport(0.0, 0.0, size.0 as f32, size.1 as f32, 0.0, 1.0);
            pass.set_scissor_rect(0, 0, size.0, size.1);
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &finish(1, from), &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

/// 視点と光の条件を、シェーダーが読む `Setup` にまとめる。
///
/// 設定の欄の値（render::Settings）は `Daylight` を通ってここへ来る。画面で変わるものは次のとおり。
/// - `exposure`（明るさ）、`vivid`（鮮やかさ）、`dusk`（夜は暗く写す）：develop.wgsl が最後に色を直すときの、画面全体の明るさと色の濃さ
/// - `clouds`（雲）、`sunlight`（日差しの強さ）、`sun_size`（太陽の見かけの大きさ）：real.wgsl での空の模様、日なたの明るさ、影の輪郭のぼけ
/// - `lamp_gain`（照明を点けるか）：発光する素材と照明の明るさ。0 なら光らない
/// - `white`（白い模型にする）：素材の色を使わずに、どの部材も白く塗る
/// - `front`、`right`、`up`（`look.cam` から求める）：画素ごとの視線の向き。空と地面をどこに描くかが決まる
fn setup(real: &Real, stage: &Stage, look: &Look, light: &Daylight, moving: bool, sunlight: [f32; 3], full: (u32, u32), size: (u32, u32)) -> Setup {
    let sun = sun::direction(light.sun.0, light.sun.1, light.north);
    let aspect = full.0 as f32 / full.1 as f32;
    let (dir, right, up) = look.cam.axes();
    let t = look.cam.open;
    let (across, along) = sides(sun);
    Setup {
        sun: sun.into(),
        // 太陽の見かけの半径（ラジアン、約0.27度）。もやが濃いほど、輪郭をぼかして広げる。
        sun_size: 0.0047 * (1.0 + light.haze as f32),
        sunlight,
        ground: stage.ground,
        white: light.white as u32,
        clouds: light.clouds,
        lamp_gain: if light.lamps { 1.0 } else { 0.0 },
        ground_look: stage.ground_look,
        size: [size.0, size.1],
        exposure: 2f32.powf(light.tone.exposure),
        vivid: light.tone.vivid,
        dusk: light.tone.dusk,
        // 視点を動かしている間は、露出を少しずつ合わせ、明るさが急に変わらないようにする
        blend: if moving && real.metered { 0.25 } else { 1.0 },
        town: stage.first,
        pad: 0,
        core: stage.core,
        front: (dir + up * look.cam.shift).extend(0.0),
        right: (right * t * aspect).extend(0.0),
        up: (up * t).extend(0.0),
        across: across.extend(0.0),
        along: along.extend(0.0),
        maps: real.sun.casts.map(|c| c.from(look.cam.eye)),
        full: [full.0, full.1, 0, 0],
        ways: std::array::from_fn(|k| way(k).extend(0.0)),
        open: real.opens.map(|c| c.from(look.cam.eye)),
    }
}

/// 途中の結果を描く画像を、画面の大きさ full に合わせて作る。
/// samples（1画素あたりの標本の数）が2以上なら、輪郭のぎざぎざをならすための画像 `many` も作る。`corners` は、隅の暗がりを求める半分の大きさの画像。
fn screens(device: &wgpu::Device, samples: u32, full: (u32, u32)) -> Screen {
    let make = |w, h, format, sample_count, usage| {
        let size = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | usage;
        device.create_texture(&wgpu::TextureDescriptor { label: None, size, mip_level_count: 1, sample_count, dimension: wgpu::TextureDimension::D2, format, usage, view_formats: &[] }).create_view(&Default::default())
    };
    let read = wgpu::TextureUsages::TEXTURE_BINDING;
    let (w, h) = full;
    Screen {
        size: full,
        many: (samples > 1).then(|| make(w, h, LIGHT, samples, wgpu::TextureUsages::TRANSIENT_ATTACHMENT)),
        light: make(w, h, LIGHT, 1, read),
        corners: [0, 1].map(|_| make(w.div_ceil(2), h.div_ceil(2), CORNER, 1, read)),
    }
}

/// シェーダーに渡すもの（バッファや画像）を、list の順に 0 番から番号を付けて1組にまとめる。番号は、WGSL の `@binding(番号)` と対応する。
fn group(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, list: &[wgpu::BindingResource]) -> wgpu::BindGroup {
    let entries: Vec<_> = list.iter().enumerate().map(|(i, r)| wgpu::BindGroupEntry { binding: i as u32, resource: r.clone() }).collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout, entries: &entries })
}

/// ガラスとして、奥が透けるように描く直方体か
pub(super) fn pane(i: &Instance, looks: &[crate::palette::Row]) -> bool {
    use crate::palette::Pattern;
    i.is_box() && looks.get((i.style & 255) as usize).is_some_and(|l| l.pattern == Pattern::Glass as u32 || l.pattern == Pattern::Frost as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shaders_are_valid() {
        use wgpu::naga::{front::wgsl::parse_str, valid};
        for source in [sources(true), sources(false)].concat() {
            let module = parse_str(&source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
            valid::Validator::new(valid::ValidationFlags::all(), valid::Capabilities::all()).validate(&module).unwrap();
        }
    }

    #[test]
    fn ways_cover_the_sky_evenly() {
        let sum = (0..WAYS).map(way).fold(Vec3::ZERO, |a, d| a + d) / WAYS as f32;
        assert!((0..WAYS).all(|k| (way(k).length() - 1.0).abs() < 1e-5 && way(k).z > 0.1));
        assert!(sum.truncate().length() < 0.1, "どの方位にも偏らない：{sum}");
    }
}
