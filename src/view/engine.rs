//! 1フレームの処理：視野判定 → 詳細度の選択 → 足りない形状の要求 → 描画。
//! モデルと形状キャッシュは Engine が1つだけ持ち、画面ごとの状態は View が持つ。
//!
//! 部材の描き方は、画面での大きさで決まる。
//! - 数画素より小さい部材：描かないか、外接直方体で描く。形状は要らない
//! - それより大きい部材：形状を、三角形64個以下のクラスタに分けて描く。遠いほど、三角形を減らした段（pool.rs）を使う
//! - 形状がまだない部材：別のスレッド（Streamer）に作成を依頼し、できるまでは外接直方体で描く（木や人、直方体では形が大きく違うものは描かない）
//!
//! 読む順は、render（1フレームの全体）、cull（見える部材を選ぶ）、draw（GPU に描かせる）。

use crate::camera::Camera;
use crate::daylight::{self, Daylight, Light};
use crate::doc::Role;
use crate::geometry::{Bounds, CLUSTER_BYTES};
use crate::ids::IdMap;
use crate::occlusion::{DepthMap, Readback};
use crate::clock::Clock;
use crate::pool::{GLASS_SLOT, LEVEL_SHIFT, OPEN_SLOT, PLAIN, Pool, SLOT, SMALL_SLOT, Source, Streamer};
use crate::scene::{Instance, Scene};
use crate::shadow::Shade;
use anyhow::{Context, Result};
use glam::{Mat4, Vec2, Vec3};
use rayon::prelude::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

/// 3Dで、直方体に替える大きさ（半径、画素）。これより小さいと、形の違いはほとんど写らない。
const BOX_PX: f32 = 2.0;
/// これより小さく見える部材（半径、画素）は描かない
const MIN_PX: f32 = 0.75;
/// 平面でこれより大きく見える部材（半径、画素）は、外接直方体ではなく、形状を描く。
/// 3Dでは、描く量に合わせて形状の細かさを決めるときの基準にする（pool::level）。
const DETAIL_PX: f32 = 4.0;
/// 1コマに描けるクラスタの数の上限。一覧を置くバッファの大きさになる。
/// 超えそうなときは `fit` が小さく見える部材から省き、`sort` がそれを直方体で描くか、描かずに残す。
pub(super) const MAX_CLUSTERS: usize = 160_000;
/// 3Dの1フレームに描くクラスタ数の目安。超えたら、三角形を減らした段を増やす。
/// GPU は1回に描く三角形の量に応じて作業用のメモリを確保するので、多すぎると数百MBになる。
const SOLID_CLUSTERS: usize = 64_000;
/// 段の境目を動かす刻みの比
const FINER: f32 = 1.25;
/// 1フレームにGPUへ送るクラスタ数の上限（4MB）。大きくすると、形が早くそろう代わりに、送っているコマの時間が延びる。
const UPLOAD_CLUSTERS: usize = 4096;
/// 1コマに作成を依頼する形状の数の上限。残りは次のコマで依頼するので、大きく見えるものから順に形がそろう。
const MAX_REQUESTS: usize = 4096;
/// まだ何も描けない部材を、画面での大きさがこの倍数だけ大きいものとして、先に作る
const URGENT: f32 = 8.0;
/// 高さで切らないときの `Look::clip`。どの高さの面も残るので、建物全体が見える。
pub const NO_CLIP: Vec2 = Vec2::new(f32::MIN, f32::MAX);

pub struct Config {
    /// 形状の置き場の、初めの大きさ
    pub geometry_mb: u32,
    /// 3Dで足りなくなったときに、置き場を広げる上限
    pub geometry_most: u32,
    pub samples: u32,
    pub occlusion: bool,
    /// 平面の1フレームに描くクラスタ数の目標。超えたら、詳細に描く範囲を一時的に狭める。
    pub target_clusters: usize,
    /// 視点を動かしている間の目標。止まったら target_clusters に戻し、細かく描き直す。
    pub moving_clusters: usize,
}

impl Default for Config {
    fn default() -> Self {
        Config { geometry_mb: 256, geometry_most: 256, samples: 4, occlusion: true, target_clusters: 40_000, moving_clusters: 28_000 }
    }
}

/// mb に入るクラスタの数
fn slots_in(mb: u32) -> u32 {
    mb * (1 << 20) / CLUSTER_BYTES as u32
}

/// 足りない形状 (画面での半径, 番号) を、大きく見える順に並べる。
/// 同じ形状を多くの部材が使うので、先に番号ごとに最も大きい値へまとめ、並べ替える数を減らす。
fn largest_first(list: impl Iterator<Item = (f32, u32)>) -> Vec<(f32, u32)> {
    let mut best: IdMap<f32> = IdMap::default();
    for (px, key) in list {
        // Rust の文法：entry は、キーの場所を1度だけ探す。値があれば and_modify で直し、なければ or_insert で入れるので、探す処理が2回にならない。
        best.entry(key).and_modify(|b| *b = b.max(px)).or_insert(px);
    }
    let mut out: Vec<(f32, u32)> = best.into_iter().map(|(key, px)| (px, key)).collect();
    out.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    out
}

/// 視点と表示条件。
/// 前のフレームと比べ、値も建物も変わっていなければ、描き直しを省ける。
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    pub cam: Camera,
    /// 表示する高さの範囲（m）。`cull` が範囲の外の部材を外し、シェーダーが範囲の外の画素を捨てるので、切り口の見える平面や、上の階を外した3Dになる。
    pub clip: Vec2,
    /// 隠す分類（ビットごと）
    pub hidden: u32,
    /// 輪郭線を描くか。作図の画面では描き、仕上がりを見る表示では描かない。
    pub edges: bool,
    pub background: [f32; 3],
    /// 暗い背景に合わせ、切り口と平面の輪郭線を明るくする
    pub dark: bool,
    /// 影を付けるときの、光の来る向き
    pub shadow: Option<Vec3>,
    /// レンダリングに近い見た目で描くときの、光の条件。None なら、簡単な陰影で描く。
    pub light: Option<Daylight>,
}

impl Look {
    pub fn new(cam: Camera) -> Self {
        Look { cam, clip: NO_CLIP, hidden: 0, edges: false, background: [0.78, 0.84, 0.90], dark: false, shadow: None, light: None }
    }

    /// 3Dか。3Dでは、小さく見える部材も直方体に替えずに、三角形を減らした形で描く。
    fn solid(&self) -> bool {
        self.cam.ortho == 0.0
    }

    /// 使う形状の段の、初めの番号。リアルな表示のほかは、木を葉の塊で表すなどの、簡単な形を使う。
    pub(super) fn chain(&self) -> u32 {
        if self.light.is_some() { 0 } else { PLAIN }
    }
}

#[derive(Default, Clone, Copy, Debug)]
pub struct Stats {
    pub boxes: usize,
    /// boxes のうち、奥が透けるガラスの数。光の条件があるときだけ数える。
    pub panes: usize,
    pub clusters: usize,
    /// clusters の内訳。描く順に、不透明、不透明で三角形の少ないもの、裏も描くもの、裏も描いて三角形の少ないもの、ガラス、
    /// 遠くの葉、遠くの葉で三角形の少ないもの。
    pub kinds: [u32; 7],
    /// 正確な形状で描く必要があるのに、まだ用意できていない形状の数
    pub missing: usize,
    /// 隠れた部材の判定に使った深度が、今と違う視点のもの
    pub stale: bool,
    pub detail_px: f32,
    /// 画面の外にあって、先に用意しておく形状の残りの数
    pub ahead: usize,
    /// 形状がまだなく、直方体で代用した部材の数
    pub boxed: usize,
    /// 代用した直方体のうち、いちばん大きいものの、画面での半径（画素）
    pub boxed_px: f32,
    /// 形状がまだなく、直方体では形が大きく違うので、描かなかった部材の数
    pub absent: usize,
    /// 描かなかった部材のうち、いちばん大きいものの、画面での半径（画素）
    pub absent_px: f32,
    /// 描いた画像の大きさ。画面の大きさを 1 とした割合。
    pub scale: f32,
    /// GPU が前のコマにかけた時間。光の条件があるときだけ測る。
    pub gpu_ms: f32,
    pub cull_ms: f32,
    pub cpu_ms: f32,
}

impl Stats {
    /// 種類ごとの、描く順での範囲
    pub fn spans(&self) -> [std::ops::Range<u32>; 7] {
        let mut from = 0;
        self.kinds.map(|n| {
            from += n;
            from - n..from
        })
    }
}

/// クラスタ1つに使う頂点の数。三角形の少ないクラスタでは、後ろの空の三角形を飛ばす。
pub(super) const ALL: std::ops::Range<u32> = 0..crate::geometry::CLUSTER_TRIS as u32 * 3;
pub(super) const FEW: std::ops::Range<u32> = 0..crate::geometry::SMALL_TRIS as u32 * 3;

/// 部材を描くシェーダー。共通の定義を前につなげたもの。
pub(super) fn source() -> String {
    crate::palette::shared() + &crate::pool::shared() + include_str!("shader.wgsl")
}

#[derive(Clone)]
pub struct Gpu {
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// レンダリングの計算の手順。初めて使うときに作る。
    pub programs: std::sync::Arc<std::sync::OnceLock<crate::render::Programs>>,
    /// レンダリングの当たり判定に、GPU の専用の回路（Metal の光線追跡）を使うか
    pub rays: bool,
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
        let direct = if shared { wgpu::Features::MAPPABLE_PRIMARY_BUFFERS } else { wgpu::Features::empty() } | wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::EXPERIMENTAL_RAY_QUERY;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_features: adapter.features() & direct,
            required_limits: adapter.limits(),
            // 光線追跡は、wgpu ではまだ試験段階の機能として扱われている
            experimental_features: unsafe { wgpu::ExperimentalFeatures::enabled() },
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        }))?;
        let rays = device.features().contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY);
        Ok(Gpu { rays, adapter, device, queue, programs: Default::default(), gate: Default::default() })
    }

    /// GPU が読むバッファに、転送用のメモリを使わず直接書き込めるか
    pub fn shared(&self) -> bool {
        self.device.features().contains(wgpu::Features::MAPPABLE_PRIMARY_BUFFERS)
    }

    /// 計算を送る。別のスレッドから送るときに使う。
    pub fn submit(&self, commands: wgpu::CommandBuffer) {
        self.send([commands]);
    }

    /// いくつかの計算をまとめて送る。queue.submit は、ロックを取らないので直接使わない。
    pub fn send(&self, commands: impl IntoIterator<Item = wgpu::CommandBuffer>) -> wgpu::SubmissionIndex {
        let _gate = self.gate.lock().unwrap();
        self.queue.submit(commands)
    }

    /// 光線追跡の構造を、詰め直して小さくする。
    /// wgpu 30 では、詰め直しと送信が、中の2つのロックを逆の順に取る。別のスレッドの送信と重なると互いに待ち続けるので、ここで分ける。
    pub fn compact(&self, blas: &wgpu::Blas) -> wgpu::Blas {
        let _gate = self.gate.lock().unwrap();
        self.queue.compact_blas(blas)
    }

    /// たまっている転送を GPU に送り、終わるまで待つ。転送用のメモリを空けるために使う。
    pub fn flush(&self) {
        self.send([]);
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

/// 視点と表示条件のうち、シェーダーが読む分。`send_lists` が毎コマ `Look` から作る。shader.wgsl の `Camera` と、項目の順と大きさをそろえる。
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct CameraUniform {
    /// 視点からの差で表した頂点の位置を、画面の位置と奥行きに直す行列
    pub view_proj: Mat4,
    pub eye: Vec3,
    /// 0 なら透視投影。正なら平行投影で、どの画素でも視線の向きを dir とみなす。
    pub ortho: f32,
    pub dir: Vec3,
    /// 輪郭線の濃さ（0 か 1）
    pub edges: f32,
    pub clip: Vec2,
    /// 1つ目は `Look::dark`。シェーダーでは `dark` という名前になる。2つ目は、大きさをそろえるための空き。
    pub pad: Vec2,
}

/// (残す順の重み, 描く量) の組を、重い順に合わせて most 以下になるように選ぶときの、いちばん小さい重み
fn least_that_fits(mut list: Vec<(f32, usize)>, most: usize) -> f32 {
    list.par_sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
    let mut left = most;
    let mut least = f32::INFINITY;
    for same in list.chunk_by(|a, b| a.0 == b.0) {
        let n: usize = same.iter().map(|l| l.1).sum();
        if n > left {
            break;
        }
        (left, least) = (left - n, same[0].0);
    }
    least
}

#[derive(Default)]
struct Visible {
    boxes: Vec<u32>,
    /// (画面上の半径, 部材)
    detail: Vec<(f32, u32)>,
}

/// 1つの範囲の部材のうち、形状で描くもの
#[derive(Default)]
struct Sorted {
    /// 描く手順ごとの、部材とクラスタの組
    lists: [Vec<[u32; 2]>; 7],
    /// まだない段と、その部材の画面上の半径
    missing: Vec<(f32, u32)>,
    /// 形がまだないので、直方体で描く部材
    late: Vec<u32>,
    /// late のうち、いちばん大きいものの、画面での半径
    late_px: f32,
    /// 形がまだないので、描かなかった部材の数
    absent: usize,
    /// absent のうち、いちばん大きいものの、画面での半径
    absent_px: f32,
    /// 描くのに使った段
    used: Vec<u32>,
    count: usize,
    /// 三角形を減らさないときのクラスタの数
    whole: usize,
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
    pub(super) camera: wgpu::Buffer,
    pub(super) boxes: wgpu::Buffer,
    pub(super) entries: wgpu::Buffer,
    bind: Option<(u32, wgpu::BindGroup)>,
    attachments: Option<Attachments>,
    depth_map: Option<DepthMap>,
    /// 部材を変えた後に手直しした深度か。描き直して、新しい深度に置き換える。
    patched: bool,
    /// 形状の段の境目（半径、画素）。大きいほど粗い段を使うので、遠くの物から簡単な形になる。`fit` が読み、`balance` と `pace` が次のコマのために直す。
    detail_px: f32,
    /// 視点を動かしているか
    moving: bool,
    /// 前に動かしていたときの detail_px。次に動かし始めるとき、最初のコマから軽く描くために使う。
    moving_px: f32,
    /// 前のコマで、描く数に合わせて決めた段の境目
    eased: f32,
    /// 動かしている間に描く画像の大きさ。画面の大きさを 1 とした割合。
    scale: f32,
    gpu_ms: f32,
    /// GPU の時間を測る。測れない GPU では None。
    pub(super) clock: Option<Clock>,
}

/// 動かしている間、GPU が1コマにかけてよい時間（ミリ秒）。`pace` が、測った時間との比から、描く解像度（`View::scale`）を決める。
/// 60分の1秒のうち、画面の部品を描く分などを残す。
const BUDGET: f32 = 12.5;
/// 止まっているときの、1コマの時間の目安（ミリ秒）。高画質の画像に替わるまでの間に使う。
const STILL: f32 = 40.0;
/// 画面の外の形状を、一度に先に用意しておく数
const AHEAD: usize = 40_000;
/// 解像度を下げる限度（画面の大きさを 1 とした割合）。重い建物で視点を動かすと、この値までぼやけ、止めると元の細かさに戻る。
const COARSEST: f32 = 0.42;
/// 木や草が画面でこれより小さく見えるとき（半径、画素）は、葉1枚の中の光の違いは見えないとみなす
const FAR_PX: f32 = 160.0;

/// 部材のクラスタのうち、画面の外にあるものと、裏を向いた面だけのものを見つけるための条件。部材の座標で表す。
/// クラスタごとに座標を変換しなくて済むように、視野の面と視点の方を、部材の座標に直しておく。
struct Cut {
    planes: [(Vec3, f32); 5],
    count: usize,
    /// 部材の中心から見た視点と、部材の寸法の半分。裏を向いた面も描く表示では None。
    eye: Option<(Vec3, Vec3)>,
}

impl Cut {
    fn new(planes: &[(Vec3, f32); 5], i: &Instance, look: &Look) -> Self {
        let (at, half) = (Vec3::from(i.center) - look.cam.eye, Vec3::from(i.half));
        let turn = glam::Quat::from_array(i.rot).conjugate();
        let eye = (look.clip == NO_CLIP && look.cam.ortho == 0.0).then(|| (turn * -at, half / 127.0));
        let mut cut = Cut { planes: [(Vec3::ZERO, 0.0); 5], count: 0, eye };
        for (n, d) in planes {
            // 部材全体が内側にある面は、調べなくてよい
            let away = n.dot(at) + d;
            if away < half.length() {
                cut.planes[cut.count] = (turn * *n * half / 127.0, away);
                cut.count += 1;
            }
        }
        cut
    }

    fn hides(&self, b: &Bounds) -> bool {
        let [center, half, axis] = [b.center, b.half, b.axis].map(|v| Vec3::from(v.map(f32::from)));
        // 面から視点への向きと、面の向き（axis から spread まで開く）の内積が、範囲の中のどこでも負なら、すべて裏を向いている
        let behind = b.spread < 127 && self.eye.is_some_and(|(eye, size)| {
            let (v, half) = (eye - center * size, half * size);
            axis.dot(v) + axis.abs().dot(half) + b.spread as f32 * (v.length() + half.length()) < 0.0
        });
        behind || self.planes[..self.count].iter().any(|(n, d)| n.dot(center) + n.abs().dot(half) + d < 0.0)
    }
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

    /// リアルな表示で、1コマの時間 ms に合わせて、動かしている間の描き方を変える。形を保つために、まず解像度を下げる。
    /// 解像度を限度まで下げても間に合わないときだけ、三角形を減らす。
    fn pace(&mut self, ms: f32) {
        if !self.moving {
            // 次に動かし始めたときに、最初のコマから間に合う解像度にしておく
            self.scale = (BUDGET / ms).sqrt().clamp(COARSEST, 1.0);
            if BUDGET / ms < COARSEST * COARSEST {
                self.moving_px = DETAIL_PX * 2.0;
            }
            self.detail_px = (self.detail_px * if ms > STILL { 1.15 } else if ms < STILL * 0.6 { 0.95 } else { 1.0 }).clamp(DETAIL_PX, DETAIL_PX * 2.0);
            return;
        }
        let k = (BUDGET / ms).sqrt();
        if ms > BUDGET * 1.12 {
            if self.scale > COARSEST {
                self.scale = (self.scale * k.max(0.7)).max(COARSEST);
            } else {
                self.detail_px = (self.detail_px * 1.08).min(DETAIL_PX * 2.0);
            }
        } else if ms < BUDGET * 0.75 {
            if self.detail_px > DETAIL_PX {
                self.detail_px = (self.detail_px * 0.95).max(DETAIL_PX);
            } else {
                self.scale = (self.scale * k.min(1.05)).min(1.0);
            }
        }
    }
}

/// 簡単な陰影で描く手順。通常用と、高さで切断するとき用。それぞれ直方体、クラスタ、ガラス。
/// names は、面を塗る関数の名前：通常、切断、ガラス、切断するガラス。
pub(super) fn pipelines(device: &wgpu::Device, module: &wgpu::ShaderModule, layout: &wgpu::PipelineLayout, format: wgpu::TextureFormat, samples: u32, names: [&str; 4]) -> [[wgpu::RenderPipeline; 3]; 2] {
    let pipeline = |entry, topology, clip: bool, glass: bool| {
        let fragment = names[(glass && samples == 4) as usize * 2 + clip as usize];
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(entry),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState {
                // 切断するときは、切り口から部材の内側が見えるので、裏の面も描く
                topology,
                cull_mode: (!clip).then_some(wgpu::Face::Back),
                ..Default::default()
            },
            // 深度は、近いほど大きい値にする（reversed-Z）。遠くの面どうしでも、前後を区別する精度が落ちにくい。
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Greater),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState { count: samples, ..Default::default() },
            fragment: Some(wgpu::FragmentState {
                module,
                entry_point: Some(fragment),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            multiview_mask: None,
            cache: None,
        })
    };
    [false, true].map(|clip| {
        [
            pipeline("vs_box", wgpu::PrimitiveTopology::TriangleStrip, clip, false),
            pipeline("vs_cluster", wgpu::PrimitiveTopology::TriangleList, clip, false),
            pipeline("vs_cluster", wgpu::PrimitiveTopology::TriangleList, clip, true),
        ]
    })
}

/// 3Dと平面の描画。部材の索引、GPU の形状キャッシュ、描画の手順を持つ。
pub struct Engine {
    pub gpu: Gpu,
    pub scene: Scene,
    pub pool: Pool,
    streamer: Streamer,
    /// 通常用と、高さで切断するとき用。それぞれ直方体、クラスタ、ガラス。
    pipelines: [[wgpu::RenderPipeline; 3]; 2],
    pub(super) layout: wgpu::BindGroupLayout,
    pub(super) instances: wgpu::Buffer,
    /// instances を作り直すたびに増える番号
    generation: u32,
    pub(super) geometry: wgpu::Buffer,
    /// 影を付けるときに使うもの
    pub(super) shade: Option<Shade>,
    /// レンダリングに近い見た目で描くときに使うもの
    pub(super) real: Light,
    /// 3Dを描いているか。形状の置き場を広げてよいかの判断に使う。
    solid: bool,
    /// 素材の表と、送った内容の番号
    pub(super) looks: (wgpu::Buffer, u32),
    /// 画面ごとの、足りない形状（優先度の低い順）
    wanted: Vec<Vec<u32>>,
    /// 画面の外にあって、先に用意しておく形状。優先度の低い順。
    pub(super) ahead: Vec<u32>,
    pub(super) format: wgpu::TextureFormat,
    pub(super) cfg: Config,
    pub(super) frame: u32,
    views: usize,
}

impl Engine {
    /// GPUのバッファと描画の手順を用意する。画面が複数あっても、1つだけ作って共有する。
    pub fn new(gpu: Gpu, format: wgpu::TextureFormat, scene: Scene, shapes: u32, sources: Vec<Source>, cfg: Config) -> Self {
        use wgpu::BufferUsages as U;
        let device = &gpu.device;
        let capacity = slots_in(cfg.geometry_mb);
        let geometry = gpu.buffer("geometry", capacity as u64 * CLUSTER_BYTES as u64, U::STORAGE | U::COPY_SRC);
        let instances = gpu.buffer("instances", size_of::<Instance>() as u64, U::STORAGE);
        let looks = (gpu.buffer("looks", (size_of::<crate::palette::Row>() * crate::palette::SLOTS) as u64, U::STORAGE), 0);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("shader"),
            source: wgpu::ShaderSource::Wgsl(source().into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[0, 1, 2, 3, 4, 5].map(|binding| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::all(),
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
        let pipelines = pipelines(device, &module, &pipeline_layout, format, cfg.samples, ["fs", "fs_clip", "fs_glass", "fs_glass_clip"]);
        let mut engine = Engine {
            pool: Pool::new(shapes, capacity),
            streamer: Streamer::new(sources),
            pipelines,
            layout,
            instances,
            generation: 0,
            geometry,
            shade: None,
            real: Light::Off,
            solid: false,
            looks,
            wanted: vec![],
            ahead: vec![],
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
            eased: DETAIL_PX,
            scale: 1.0,
            gpu_ms: 0.0,
            clock: Clock::new(&self.gpu.device, &self.gpu.queue),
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
                    self.gpu.send([]);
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
        // 3Dでは、描く量が多くても、直方体に替えるのは数画素の部材だけにする
        let solid = look.solid();
        let detail_px = if solid { BOX_PX } else { view.detail_px };
        // 画面上の半径 = 半径 × scale ÷ 距離。平行投影では距離によらない。
        let ortho = cam.ortho > 0.0;
        let scale = if ortho { height / 2.0 / cam.ortho } else { height / 2.0 / cam.open };
        // 前のコマの深度は、部材と表示の条件が、描いたときと同じ場合だけ使える
        let map = view.depth_map.as_ref().filter(|m| {
            let (l, v) = &m.key;
            !ortho && *v == self.scene.version && l.clip == look.clip && l.hidden == look.hidden
        });
        let hides = |center, half| map.is_some_and(|m| m.hides(center, half));
        self.scene
            // Rust の文法：par_iter（rayon）は、列を分けて複数のコアで同時に処理する。結果は元の順番に並ぶ。
            // with_min_len は、細かく分けすぎて受け渡しの手間が増えないように、1つの分担の最小の数を決める。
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
                        // 木や人や車は、小さくなっても直方体に替えない
                        let shaped = px > detail_px || solid && i.category() == Role::Site as u32;
                        if shaped && !i.is_box() {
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

    /// 1コマ描く。
    ///
    /// 1. 変わった部材（`upload`）と、別のスレッドで作り終えた形状（`receive`）を、GPU へ送る
    /// 2. 前のコマの深度を読み、隠れた部材の判定に使えるようにする（`read_depth`）
    /// 3. 見える部材を選ぶ（`cull`）
    /// 4. 描くクラスタの数が上限に収まるように、形状の段の境目（detail_px）を決める（`fit`）
    /// 5. 部材ごとに段を選び、画面に写るクラスタだけを、描く手順ごとの一覧に入れる（`sort`）
    /// 6. 足りない形状の作成を、大きく見えるものから順に依頼する（`request`）
    /// 7. 一覧を GPU へ送って描く（`send_lists`、`draw`）。描いた量に合わせて、次のコマの境目を直す（`balance`）
    pub fn render(&mut self, view: &mut View, look: &Look, target: &wgpu::TextureView, w: u32, h: u32) -> Stats {
        // 描画の手順ができるまでは、作図用の表示で描く
        let look = &if self.real.real().is_some() { *look } else { Look { light: None, ..*look } };
        let start = Instant::now();
        let aspect = w as f32 / h as f32;
        self.frame += 1;
        self.upload();
        self.receive(view);
        let key = (*look, self.scene.version);
        let occlusion = self.cfg.occlusion && look.cam.ortho == 0.0;
        if occlusion {
            self.read_depth(view);
        }

        self.solid = look.solid();
        if let Some(ms) = view.clock.as_ref().and_then(Clock::take) {
            view.gpu_ms = ms;
            if look.light.is_some() {
                view.pace(ms);
            }
        }
        // 動かしている間は、小さく描いてから画面の大きさに広げることがある
        let scale = if look.light.is_some() && view.moving { view.scale } else { 1.0 };
        let seen = if scale < 1.0 { ((w as f32 * scale).ceil() as u32, (h as f32 * scale).ceil() as u32) } else { (w, h) };

        let visible = self.cull(view, look, aspect, seen.1 as f32);
        let mut stats = Stats {
            cull_ms: start.elapsed().as_secs_f32() * 1e3,
            detail_px: view.detail_px,
            scale,
            gpu_ms: view.gpu_ms,
            stale: occlusion && (view.patched || view.depth_map.as_ref().is_none_or(|m| m.key != key)),
            ..Default::default()
        };
        let planes = look.cam.frustum(aspect);
        let (detail_px, least) = self.fit(view, look, &visible);
        view.eased = detail_px;
        // Rust の文法：AtomicUsize は、複数のスレッドから同時に足しても、正しく数えられる整数。fetch_add は、足す前の値を返す。
        // Relaxed は、この数だけが正しければよく、ほかの変数を読み書きする順番までは保証しなくてよいという指定。
        let count = AtomicUsize::new(0);
        // 描くものを、範囲ごとに分けて同時に選ぶ
        let sorted: Vec<Sorted> = visible.par_iter().with_min_len(8).map(|v| self.sort(v, view.moving, look, &planes, (detail_px, least), &count)).collect();
        for k in sorted.iter().flat_map(|s| &s.used) {
            self.pool.touch(*k, self.frame);
        }
        let (count, whole) = sorted.iter().fold((0, 0), |n, s| (n.0 + s.count, n.1 + s.whole));
        // Rust の文法：array::from_fn は、番号 k を渡して呼び、返った値で決まった長さの配列を作る
        let lists: [Vec<[u32; 2]>; 7] = std::array::from_fn(|k| sorted.iter().flat_map(|s| &s.lists[k]).copied().collect());
        let late: Vec<u32> = sorted.iter().flat_map(|s| &s.late).copied().collect();
        let mut missing = largest_first(sorted.iter().flat_map(|s| &s.missing).copied());
        stats.kinds = std::array::from_fn(|k| lists[k].len() as u32);
        // 描画量の目標と比べる量。三角形を減らさないときの数との平均にして、段が切り替わっても境目が大きく動かないようにする。
        let load = (count + whole) / 2;
        let entries = lists.concat();
        stats.missing = missing.len();
        missing.truncate(MAX_REQUESTS);
        self.wanted[view.id] = missing.iter().rev().map(|m| m.1).collect();
        stats.ahead = self.request(view, look, missing.len(), detail_px, seen.1 as f32, h as f32);

        (stats.boxes, stats.panes) = self.send_lists(view, look, aspect, &visible, &late, &entries);
        (stats.clusters, stats.boxed) = (entries.len(), late.len());
        stats.absent = sorted.iter().map(|s| s.absent).sum();
        stats.absent_px = sorted.iter().map(|s| s.absent_px).fold(0.0, f32::max);
        stats.boxed_px = sorted.iter().map(|s| s.late_px).fold(0.0, f32::max);

        // 描画量が目標を超えたら詳細に描く範囲を狭め、余裕ができたら戻す
        self.balance(view, look, load);

        stats.stale |= self.draw(view, look, target, (w, h), seen, &stats, occlusion.then_some(key));
        stats.cpu_ms = start.elapsed().as_secs_f32() * 1e3;
        stats
    }

    /// 部材 id を、画面上の半径 px で描くときの形状の段。戻り値は、いま描ける段と、本来使いたいのにまだない段（pool.rs の `choose`）。
    fn pick(&self, look: &Look, px: f32, id: u32, detail_px: f32) -> (Option<u32>, Option<u32>) {
        let i = &self.scene.instances[id as usize];
        self.pool.choose(i.shape, self.pool.level(i, px, if look.solid() { detail_px / DETAIL_PX } else { 1.0 }, look.chain()))
    }

    /// 前のコマの深度（画素ごとの、いちばん手前の物までの距離）を受け取り、`view.depth_map` に置く。
    /// `cull` がこれを読み、壁などの後ろに隠れた部材を描く一覧から外す。画面の見た目は変わらず、描く量だけが減る。
    fn read_depth(&self, view: &mut View) {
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

    /// 描くクラスタの数が上限に収まるように、形状の段の境目と、描く部材の下限を決める。戻り値は (detail_px, least)。
    ///
    /// - `detail_px`：大きいほど、粗い段を選ぶ部材が増える。初めの値は `DETAIL_PX` で、合計が `SOLID_CLUSTERS` を超える間、`FINER` 倍ずつ大きくする。
    ///   画面では、遠くの物の丸みや細かい凹凸から先に簡単になる
    /// - `least`：`rank` がこれより小さい部材は、形状で描かない。合計が `MAX_CLUSTERS` に収まっていれば 0 で、何も省かない
    fn fit(&self, view: &View, look: &Look, visible: &[Visible]) -> (f32, f32) {
        let solid = look.solid();
        // 一度に描ける数を超えそうなら、はみ出した部材を直方体にする代わりに、全体で粗い段を選び直す。
        // 段が切り替わる回数を減らすため、境目は決まった刻みで動かす
        let mut detail_px = if solid { DETAIL_PX * (((view.detail_px / DETAIL_PX).log2() * 2.0).round() / 2.0).exp2() } else { view.detail_px };
        if solid && view.moving {
            // 動かしている間は、前のコマの1つ細かい刻みから探し始めて、数え直す回数を減らす
            detail_px = detail_px.max(view.eased / FINER);
        }
        let cost = |px: f32, id: u32, detail_px: f32| self.pick(look, px, id, detail_px).0.map_or(0, |k| self.pool.slots(k).len());
        let sum = |detail_px: f32| visible.par_iter().flat_map_iter(|v| &v.detail).map(|(px, id)| cost(*px, *id, detail_px)).sum::<usize>();
        let mut total = sum(detail_px);
        while solid && detail_px < DETAIL_PX * 16.0 && total > SOLID_CLUSTERS {
            detail_px *= FINER;
            total = sum(detail_px);
        }
        // それでも多すぎるときは、画面で小さく見えるものから省く。急に遠ざかったときに、近くで使った細かい形しかないと起こる。
        let least = if total <= MAX_CLUSTERS { 0.0 } else {
            let list = visible.par_iter().flat_map_iter(|v| &v.detail).map(|(px, id)| (self.rank(*px, *id), cost(*px, *id, detail_px))).collect();
            least_that_fits(list, MAX_CLUSTERS)
        };
        (detail_px, least)
    }

    /// 1つの範囲の部材 v について、使う段を選び、画面に写るクラスタを描く手順ごとの一覧に入れる。複数のスレッドから同時に呼ばれる。
    ///
    /// 一覧 `lists` は GPU へ送られ、shader.wgsl か real.wgsl で描かれる。ここで入れなかったクラスタは、画面に出ない。
    /// - `px`：部材の画面上の半径（画素）。段の細かさと、形状を作る順を決める
    /// - `detail_px`、`least`：`fit` で決めた、段の境目と描く下限
    /// - `count`：全部のスレッドで選んだクラスタの合計。`MAX_CLUSTERS` を超えた部材は、直方体にするか（late）、描かない（absent）
    fn sort(&self, v: &Visible, moving: bool, look: &Look, planes: &[(Vec3, f32); 5], (detail_px, least): (f32, f32), count: &AtomicUsize) -> Sorted {
        let (solid, chain) = (look.solid(), look.chain());
        let mut out = Sorted::default();
        for (px, id) in &v.detail {
            let (ready, want) = self.pick(look, *px, *id, detail_px);
            let i = &self.scene.instances[*id as usize];
            // まだ何も描けないものを先に作る。粗い形で見せておき、細かい形ができたら替える。
            // 地面や舗装は、三角形を減らすと上下が入れ替わるので、初めから細かい形を作る。
            let ground = i.category() == Role::Site as u32 && i.is_flat();
            let quick = (ready.is_none() && !ground).then(|| self.pool.quick(i.shape, self.pool.level(i, *px, if solid { detail_px / DETAIL_PX } else { 1.0 }, chain))).flatten();
            out.missing.extend(quick.map(|k| (*px * URGENT, k)));
            out.missing.extend(want.map(|k| (if ready.is_none() && quick.is_none() { *px * URGENT } else { *px }, k)));
            let slots = ready.map_or(&[][..], |k| self.pool.slots(k));
            if slots.is_empty() || self.rank(*px, *id) < least || count.fetch_add(slots.len(), Ordering::Relaxed) + slots.len() > MAX_CLUSTERS {
                // 木や人や車は、直方体にすると何か分からなくなるので、形ができるまで描かない。
                // 離れた照明をまとめた部材などは、街区ほどの大きな箱が一瞬だけ見えることになるので、同じように描かない。
                if (!solid || i.category() != Role::Site as u32 || i.is_flat()) && !i.is_loose() {
                    out.late.push(*id);
                    out.late_px = out.late_px.max(*px);
                } else {
                    out.absent += 1;
                    out.absent_px = out.absent_px.max(*px);
                }
                continue;
            }
            out.count += slots.len();
            out.whole += ready.map_or(0, |k| self.pool.whole(k));
            let cut = (slots.len() > 1).then(|| Cut::new(planes, i, look));
            let bounds = ready.map_or(&[][..], |k| self.pool.bounds(k));
            // 動かしている間の木や草と、小さく見える木や草は、三角形ごとに1回だけ光を計算する
            let far = look.light.is_some() && (moving || *px < FAR_PX);
            let mark = ready.map_or(0, |k| k % PLAIN) << LEVEL_SHIFT;
            for (s, b) in slots.iter().zip(bounds) {
                if cut.as_ref().is_some_and(|c| c.hides(b)) {
                    continue;
                }
                // 描く手順の番号。並びは Stats::kinds の説明と同じ。
                let k = if far && s & (OPEN_SLOT | GLASS_SLOT) == OPEN_SLOT { 5 + (s & SMALL_SLOT != 0) as usize } else if s & GLASS_SLOT != 0 { 4 } else { (s & OPEN_SLOT != 0) as usize * 2 + (s & SMALL_SLOT != 0) as usize };
                out.lists[k].push([*id, s & SLOT | mark]);
            }
            out.used.extend(ready);
        }
        out
    }

    /// 足りない形状の作成を、別のスレッド（pool.rs の Streamer）に依頼する。戻り値は、画面の外の分と影の分の残りの数。
    ///
    /// 依頼の並びは後ろほど先に作るので、影の形状、画面の外の形状、いま画面に写る形状の順に並べる。作り終えた形状は、後のコマの `receive` で受け取って画面に出る。
    /// - `missing`：いま画面に写るのに、まだない形状の数。多い間は、画面の外の分を用意しない
    /// - `seen`、`height`：描いた画像の高さと、画面の高さ（画素）
    fn request(&mut self, view: &View, look: &Look, missing: usize, detail_px: f32, seen: f32, height: f32) -> usize {
        let solid = look.solid();
        if solid && missing < 100 && (!view.moving || self.frame.is_multiple_of(16)) {
            // 止まっている間は、次に動かし始めたときに使う段を用意する
            let (tall, px) = if view.moving { (seen, detail_px) } else { (height * view.scale, view.moving_px) };
            self.ahead = self.ahead(look, tall, px / DETAIL_PX);
        }
        // 影のための形状は、画面に見えている形状より後に作る
        let shadows = if solid { self.shadows() } else { vec![] };
        let left = self.still_ahead() + shadows.len();
        self.streamer.request([self.later(shadows), self.wanted.concat()].concat());
        left
    }

    /// 描く部材の一覧と視点を GPU へ送る。戻り値は、直方体で描く部材の数と、そのうちガラスの数。
    ///
    /// - `view.boxes`：直方体で描く部材の番号。遠くて小さい部材と、形がまだない部材（late）
    /// - `view.entries`：部材とクラスタの組（entries）
    /// - `view.camera`：視点（`CameraUniform`）。shader.wgsl が、`view_proj` で部材の座標を画面の位置に直し、`clip` の範囲の外を描かず、`edges` と `dark` で輪郭線と背景の明暗を決める
    fn send_lists(&self, view: &mut View, look: &Look, aspect: f32, visible: &[Visible], late: &Vec<u32>, entries: &[[u32; 2]]) -> (usize, usize) {
        let mut glass = 0;
        // 階ごとに分けて送ると転送の呼び出しだけで数msかかるので、1回にまとめる
        let mut boxes: Vec<u32> = visible.iter().map(|v| &v.boxes).chain([late]).flatten().copied().collect();
        if look.light.is_some() {
            // ガラスは最後に、奥の絵と混ぜて描く
            let (panes, solid): (Vec<u32>, Vec<u32>) = boxes.iter().partition(|k| daylight::pane(&self.scene.instances[**k as usize], &self.scene.looks));
            glass = panes.len();
            boxes = [solid, panes].concat();
        }
        if view.boxes.size() < boxes.len() as u64 * 4 {
            let room = (boxes.len() as u64 * 2).min(self.scene.instances.len() as u64);
            view.boxes = self.gpu.buffer("boxes", room * 4, wgpu::BufferUsages::STORAGE);
            view.bind = None;
        }
        let queue = &self.gpu.queue;
        queue.write_buffer(&view.boxes, 0, bytemuck::cast_slice(&boxes));
        queue.write_buffer(&view.entries, 0, bytemuck::cast_slice(entries));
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
        (boxes.len(), glass)
    }

    /// 描いた量 load に合わせて、次のコマで使う段の境目（view.detail_px）を直す。
    /// 平面では、目標（`target_clusters`、動かしている間は `moving_clusters`）を超えると境目を広げ、直方体で描く部材を増やす。7割を下回ると、`DETAIL_PX` まで少しずつ戻す。
    fn balance(&self, view: &mut View, look: &Look, load: usize) {
        let solid = look.solid();
        let goal = if view.moving { self.cfg.moving_clusters.min(self.cfg.target_clusters) } else { self.cfg.target_clusters };
        if solid {
            // 選んだ数の上限と、リアルな表示では1コマの時間（pace）で決めている。置き場が足りずに広げた境目は、少しずつ戻す。
            if look.light.is_none() {
                view.detail_px = (view.detail_px * 0.98).max(DETAIL_PX);
            }
        } else if load > goal {
            view.detail_px *= (load as f32 / goal as f32).sqrt().clamp(1.02, 1.5);
        } else if load < goal * 7 / 10 {
            view.detail_px = (view.detail_px * 0.95).max(DETAIL_PX);
        }
    }

    /// 描く量が多すぎるときに、残す順の重み。直方体で代用できないものは、欠けると目立つので必ず先にする。
    fn rank(&self, px: f32, id: u32) -> f32 {
        if self.scene.instances[id as usize].is_loose() { f32::MAX } else { px }
    }

    /// 画面に見えていない形状も用意してよい、置き場の使用量の上限
    pub(super) fn roomy(&self) -> usize {
        self.pool.capacity().max(slots_in(self.cfg.geometry_most)) as usize * 3 / 4
    }

    /// 画面の外にあって、振り向いたときに要る形状。近くて大きいものほど後ろに並べる。
    fn ahead(&self, look: &Look, height: f32, ease: f32) -> Vec<u32> {
        let scale = height / 2.0 / look.cam.open;
        if look.cam.ortho > 0.0 || self.pool.used() as usize > self.roomy() {
            return vec![];
        }
        // (用意する順の重み, 番号)
        let mut list: Vec<(f32, u32)> = self.scene.chunks.par_iter().flat_map_iter(|c| &c.groups).flat_map_iter(|g| {
            let away = (look.cam.eye.clamp(g.min, g.max) - look.cam.eye).length();
            let range = if g.radius * scale < BOX_PX * away { 0..0 } else { g.first as usize..(g.first + g.count) as usize };
            self.scene.instances[range].iter().filter_map(|i| {
                let r = Vec3::from(i.half).length();
                let px = r * scale / ((Vec3::from(i.center) - look.cam.eye).length() - r).max(0.05);
                if px <= BOX_PX || i.is_box() || look.hidden >> i.category() & 1 == 1 {
                    return None;
                }
                let key = self.pool.follow(crate::pool::key(i.shape, self.pool.level(i, px, ease, look.chain())));
                // 大きく見えるものを先にする。形が1つもないものは、箱で描くことになるので、同じ大きさなら先にする。
                (!self.pool.ready(key)).then(|| (if self.pool.has(i.shape) { px } else { px * 2.0 }, key))
            })
        }).collect();
        list.par_sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
        let mut once = std::collections::HashSet::new();
        list.retain(|l| once.insert(l.1));
        list.truncate(AHEAD);
        list.iter().rev().map(|l| l.1).collect()
    }

    /// 描き直さずに、先に用意しておく形状だけを受け取る。戻り値は、残りの数。
    pub fn fetch(&mut self, view: &mut View) -> usize {
        self.receive(view);
        let shadows: Vec<u32> = self.shadows().iter().map(|k| self.pool.follow(*k)).filter(|k| !self.pool.ready(*k)).collect();
        let left = self.still_ahead() + shadows.len();
        self.streamer.request(self.later(shadows));
        left
    }

    /// 画面に見えていない形状を、作る順の逆に並べる。
    /// リアルな表示では影を先にし、簡単な陰影では、動かしたときに見えてくる形状を先にする。
    fn later(&self, shadows: Vec<u32>) -> Vec<u32> {
        let ahead = self.ahead.clone();
        if self.real.real().is_some() { [ahead, shadows].concat() } else { [shadows, ahead].concat() }
    }

    /// 影の画像のために足りない形状
    fn shadows(&self) -> Vec<u32> {
        match (self.real.real(), &self.shade) {
            (Some(r), _) => r.wanted().to_vec(),
            // 簡単な陰影の影は、画面に見える形状の置き場を減らさない範囲でだけ作る
            (None, Some(s)) if (self.pool.used() as usize) < self.roomy() => s.caster.wanted.clone(),
            _ => vec![],
        }
    }

    /// 先に用意しておく形状から、できたものを除く。戻り値は、残りの数。
    fn still_ahead(&mut self) -> usize {
        // 三角形を減らせなかった段は、代わりの段を用意する
        self.ahead.iter_mut().for_each(|k| *k = self.pool.follow(*k));
        self.ahead.retain(|k| !self.pool.ready(*k));
        self.ahead.len()
    }

    /// 形状の置き場を2倍に広げる。上限に達していれば何もしない。
    fn widen(&mut self) {
        let (old, most) = (self.pool.capacity(), slots_in(self.cfg.geometry_most));
        if old >= most {
            return;
        }
        let new = (old * 2).min(most);
        let to = self.gpu.buffer("geometry", new as u64 * CLUSTER_BYTES as u64, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&self.geometry, 0, &to, 0, self.geometry.size());
        self.gpu.send([encoder.finish()]);
        self.geometry = to;
        self.generation += 1;
        self.pool.widen(new);
    }

    /// 完成した形状をGPUへ送る
    fn receive(&mut self, view: &mut View) {
        // 送る先の区画と、その中身
        let (mut places, mut bytes) = (vec![], Vec::new());
        // 直前に各画面で使った形状は残す
        let keep = self.frame - self.views as u32;
        while places.len() < UPLOAD_CLUSTERS {
            let Some(crate::pool::Made { asked, key, list: data, bounds, whole }) = self.streamer.receive() else { break };
            if asked != key {
                self.pool.relink(asked, key);
            }
            if !self.pool.slots(key).is_empty() {
                continue;
            }
            if data.is_empty() {
                self.pool.empty(key);
                continue;
            }
            if self.pool.room() < data.len() && self.solid {
                self.send(&mut places, &mut bytes);
                self.widen();
            }
            if let Some(slots) = self.pool.allocate(key, data.len(), keep) {
                places.extend_from_slice(slots);
                data.iter().for_each(|c| bytes.extend_from_slice(&c.0));
                self.pool.mark(key, data.iter().map(|c| {
                    let small = if c.is_small() { SMALL_SLOT } else { 0 };
                    if c.is_glass() { GLASS_SLOT } else if c.is_open() { OPEN_SLOT | small } else { small }
                }), bounds, whole);
            } else {
                // 使用中の形状だけで上限に達した。詳細に描く範囲を狭める。
                view.detail_px *= 1.1;
                break;
            }
        }
        self.send(&mut places, &mut bytes);
    }

    /// クラスタの中身 bytes を、置き場の places の区画へ送る。
    /// 区画ごとに write_buffer を呼ぶと、そのたびに転送用のバッファが作られてメモリを使うので、1つにまとめて送る。
    fn send(&self, places: &mut Vec<u32>, bytes: &mut Vec<u8>) {
        const SIZE: u64 = CLUSTER_BYTES as u64;
        if places.is_empty() {
            return;
        }
        let from = self.gpu.device.create_buffer(&wgpu::BufferDescriptor { label: Some("upload"), size: bytes.len() as u64, usage: wgpu::BufferUsages::COPY_SRC, mapped_at_creation: true });
        from.get_mapped_range_mut(..).expect("作ったばかりのバッファには書き込める").copy_from_slice(bytes);
        from.unmap();
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        for (k, s) in places.iter().enumerate() {
            encoder.copy_buffer_to_buffer(&from, k as u64 * SIZE, &self.geometry, *s as u64 * SIZE, SIZE);
        }
        self.gpu.send([encoder.finish()]);
        places.clear();
        bytes.clear();
    }

    /// 選んだ部材をGPUに描かせる。不透明な形状、直方体、ガラスの順。key があれば、隠れた部材の判定に使う深度も読み戻す。
    /// 戻り値は、影がまだ仕上がっておらず、もう一度描く必要があるか。
    #[allow(clippy::too_many_arguments)]
    fn draw(&mut self, view: &mut View, look: &Look, target: &wgpu::TextureView, (w, h): (u32, u32), seen: (u32, u32), stats: &Stats, key: Option<crate::occlusion::Key>) -> bool {
        let device = &self.gpu.device.clone();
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
            let bind = self.gather([&view.camera, &self.instances, &view.boxes, &view.entries, &self.geometry, &self.looks.0]);
            view.bind = Some((self.generation, bind));
        }
        let mut late = false;
        let mut encoder = device.create_command_encoder(&Default::default());
        if let Some(light) = look.light {
            // 影の画像を描くときに Engine も変えるので、いったん取り出す
            if let (Light::On(mut real), Some(depth)) = (std::mem::take(&mut self.real), view.attachments.as_ref().map(|a| a.depth.clone())) {
                late = self.draw_real(&mut real, view, look, &light, &depth, target, (w, h), seen, stats);
                self.real = Light::On(real);
            }
        } else {
            let shade = look.shadow.filter(|_| look.solid()).map(|sun| self.shade(look, sun, view.moving));
            self.draw_plain(&mut encoder, view, look, target, stats, shade.as_ref().map(|s| (&s.0, &s.1)));
            if let Some((shade, _, l)) = shade {
                (self.shade, late) = (Some(shade), l);
            } else if look.solid() {
                self.shade = None;
            }
        }
        let Some(Attachments { readback, .. }) = &mut view.attachments else { return late };
        let slot = key.and_then(|k| readback.encode(&mut encoder, k, seen));
        let timed = view.clock.as_ref().filter(|_| look.solid() && look.light.is_none()).and_then(|c| c.encode(&mut encoder));
        self.gpu.send([encoder.finish()]);
        if let Some(i) = slot {
            readback.map(i);
        }
        if let (Some(c), Some(k)) = (&view.clock, timed) {
            c.map(k);
        }
        late
    }

    /// 簡単な陰影で描く。shade があれば、影を付ける。
    fn draw_plain(&self, encoder: &mut wgpu::CommandEncoder, view: &View, look: &Look, target: &wgpu::TextureView, stats: &Stats, shade: Option<(&Shade, &wgpu::BindGroup)>) {
        let (Some(Attachments { color, depth, .. }), Some((_, bind))) = (&view.attachments, &view.bind) else { return };
        let [r, g, b] = look.background.map(f64::from);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            timestamp_writes: view.clock.as_ref().filter(|_| look.solid()).map(Clock::both),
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
        let [boxes, clusters, glass] = &shade.map_or(&self.pipelines, |s| &s.0.pipelines)[(look.clip != NO_CLIP) as usize];
        pass.set_bind_group(0, bind, &[]);
        if let Some((_, shade)) = shade {
            pass.set_bind_group(1, shade, &[]);
        }
        let [solid, small, leaf, few, panes, ..] = stats.spans();
        pass.set_pipeline(clusters);
        for (vertices, span) in [(ALL, solid), (FEW, small), (ALL, leaf), (FEW, few)] {
            pass.draw(vertices, span);
        }
        pass.set_pipeline(boxes);
        // 直方体は、頂点14個のつながった三角形（12枚）で描ける
        pass.draw(0..14, 0..stats.boxes as u32);
        pass.set_pipeline(glass);
        pass.draw(ALL, panes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_smallest_parts_are_left_out_first() {
        let list = vec![(3.0, 40), (f32::MAX, 30), (20.0, 50), (8.0, 10), (f32::MAX, 5)];
        assert_eq!(least_that_fits(list.clone(), 200), 3.0);
        assert_eq!(least_that_fits(list.clone(), 100), 8.0, "直方体で代用できないものと、大きく見えるものを残す");
        assert_eq!(least_that_fits(list.clone(), 60), f32::MAX);
        assert_eq!(least_that_fits(list, 10), f32::INFINITY);
    }

    #[test]
    fn missing_shapes_are_listed_once_from_the_largest() {
        let list = [(3.0, 7), (9.0, 2), (5.0, 7), (5.0, 1), (1.0, 2)];
        assert_eq!(largest_first(list.into_iter()), [(9.0, 2), (5.0, 1), (5.0, 7)]);
        assert!(largest_first(std::iter::empty()).is_empty());
    }
}
