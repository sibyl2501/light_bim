//! 画面に出さずに決まった視点移動を描画し、フレーム時間とメモリを測る。
//! CPUの処理とGPUの完了を1フレームずつ順に待つので、実際の表示より厳しい条件になる。

use crate::camera::Camera;
use crate::engine::{Config, Engine, Gpu, Look};
use crate::geometry::{build, clusters};
use crate::model::{self, BAY, BAYS, DEPTH, LEVELS, LEVEL_HEIGHT, PITCH, building_origin};
use anyhow::{Context, Result};
use glam::Vec3;
use std::path::Path;
use std::time::{Duration, Instant};

const W: u32 = 2408;
const H: u32 = 1506;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

struct Scene {
    name: &'static str,
    file: &'static str,
    frames: u32,
    camera: Box<dyn Fn(u32) -> Camera>,
}

/// 測るときの視点の動き。敷地全体、通り、廊下など。
fn scenes(buildings: u32) -> Vec<Scene> {
    let b = buildings / 2;
    let corridor = building_origin(b) + Vec3::new(0.0, 7.2, 20.0 * LEVEL_HEIGHT + 1.8);
    let cols = buildings.min(crate::model::COLUMNS) as f32;
    let rows = buildings.div_ceil(crate::model::COLUMNS) as f32;
    let site = Vec3::new(cols * PITCH.x, rows * PITCH.y, 0.0);
    let mid = site / 2.0 + Vec3::Z * 50.0;
    let radius = site.length() * 0.5 + 80.0;
    let street = building_origin(b).y - (PITCH.y - DEPTH) / 2.0;
    vec![
        Scene {
            name: "敷地全体を1周",
            file: "overview",
            frames: 180,
            camera: Box::new(move |f| {
                let a = f as f32 / 180.0 * std::f32::consts::TAU - 1.0;
                Camera::look(mid + Vec3::new(a.cos() * radius, a.sin() * radius, 170.0), mid)
            }),
        },
        Scene {
            name: "街路を歩く",
            file: "street",
            frames: 180,
            camera: Box::new(move |f| {
                let eye = Vec3::new(f as f32 * 0.5, street, 1.6);
                Camera::look(eye, eye + Vec3::new(1.0, 0.35, 0.25))
            }),
        },
        Scene {
            name: "廊下を歩く",
            file: "corridor",
            frames: 180,
            camera: Box::new(move |f| {
                let eye = corridor + Vec3::X * (1.0 + f as f32 * 0.25);
                Camera::look(eye, eye + Vec3::new(1.0, 0.1, -0.05))
            }),
        },
        Scene {
            name: "別の棟の室内へ瞬間移動",
            file: "jump",
            frames: 240,
            camera: Box::new(move |f| {
                let k = f / 30;
                let room = Vec3::new(0.6 + BAY * (k * 3 % BAYS) as f32, 5.4, (k * 7 % LEVELS) as f32 * LEVEL_HEIGHT + 1.8);
                let eye = building_origin(k * 11 % buildings) + room;
                Camera::look(eye, eye + Vec3::new(1.0, -0.8, -0.15))
            }),
        },
    ]
}

fn percentile(v: &mut [f32], p: f32) -> f32 {
    v.sort_by(f32::total_cmp);
    v[((v.len() - 1) as f32 * p) as usize]
}

/// 検証用モデルを決まった視点の動きで描き、フレーム時間とメモリを表示する
pub fn run(db: &Path, cfg: Config, out: &Path) -> Result<()> {
    std::fs::create_dir_all(out)?;
    let start = Instant::now();
    let source = model::open(db, 8)?;
    let (scene, shapes) = (model::load_index(&source)?, model::count_shapes(&source)?);
    let settings = format!("画面 {W}×{H}  MSAA {}x  形状キャッシュの上限 {}MiB  隠れた部材の除去 {}", cfg.samples, cfg.geometry_mb, cfg.occlusion);
    let sources = vec![model::shape_source(db)?, model::shape_source(db)?];
    let mut e = Engine::new(Gpu::headless()?, FORMAT, scene, shapes, sources, cfg);
    let mut v = e.view();
    let target = e.gpu.target(W, H, FORMAT);
    let view = target.create_view(&Default::default());
    println!("部材 {}  形状 {}  階 {}", e.scene.instances.len(), shapes, e.scene.chunks.len());
    println!("起動 {:.0}ms  起動直後のメモリ {:.0}MB  GPUバッファ {:.0}MB",
        start.elapsed().as_secs_f32() * 1e3, mb(footprint().0), mb(e.gpu_buffer_bytes()));
    println!("{settings}
");
    println!("| 場面 | 中央値 ms | 95% ms | 最大 ms | うちCPU ms | 視野判定 ms | 直方体（中央値） | クラスタ（中央値） | 読込完了 ms | 破棄 | メモリ MB |");
    println!("|---|---|---|---|---|---|---|---|---|---|---|");

    let buildings = (e.scene.chunks.len() as u32).div_ceil(LEVELS);
    for s in scenes(buildings) {
        let (mut total, mut cpu, mut cull) = (vec![], vec![], vec![]);
        let (mut boxes, mut drawn) = (vec![], vec![]);
        let evicted = e.pool.evicted;
        let mut settle = vec![];
        let mut jumped: Option<Instant> = None;
        let mut memory = 0;
        let mut last = None;
        for f in 0..s.frames {
            let cam = (s.camera)(f);
            if s.file == "jump" && last != Some(cam) {
                jumped = Some(Instant::now());
            }
            last = Some(cam);
            let t = Instant::now();
            let st = e.render(&mut v, &Look::new(cam), &view, W, H);
            e.gpu.wait()?;
            total.push(t.elapsed().as_secs_f32() * 1e3);
            cpu.push(st.cpu_ms);
            cull.push(st.cull_ms);
            boxes.push(st.boxes as f32);
            drawn.push(st.clusters as f32);
            memory = memory.max(footprint().0);
            if st.missing == 0 {
                if let Some(j) = jumped.take() {
                    settle.push(j.elapsed().as_secs_f32() * 1e3);
                }
            }
        }
        let max = total.iter().copied().fold(0.0, f32::max);
        let settle = match settle.iter().copied().reduce(f32::max) {
            Some(_) if jumped.is_some() => "未完了".into(),
            Some(m) => format!("{m:.0}"),
            None => "-".into(),
        };
        println!("| {} | {:.1} | {:.1} | {:.1} | {:.1} | {:.1} | {} | {} | {} | {} | {:.0} |",
            s.name, percentile(&mut total, 0.5), percentile(&mut total, 0.95), max,
            percentile(&mut cpu, 0.5), percentile(&mut cull, 0.5), percentile(&mut boxes, 0.5), percentile(&mut drawn, 0.5),
            settle, e.pool.evicted - evicted, mb(memory));

        // 最後の視点で読み込みが終わるまで描き、確認用の画像を残す（計測には含めない）
        let cam = (s.camera)(s.frames - 1);
        let limit = Instant::now() + Duration::from_secs(5);
        while Instant::now() < limit {
            let st = e.render(&mut v, &Look::new(cam), &view, W, H);
            e.gpu.wait()?;
            let next = e.render(&mut v, &Look::new(cam), &view, W, H);
            e.gpu.wait()?;
            if next.missing == 0 && !next.stale && st.detail_px == next.detail_px {
                break;
            }
        }
        save(&e.gpu, &target, &out.join(format!("{}.png", s.file)))?;
    }
    println!("\n最大メモリ {:.0}MB（画像保存を含む）  形状キャッシュ使用 {:.0}MB  破棄した形状 {}",
        mb(footprint().1), e.pool.used() as f64 * 1024.0 / 1e6, e.pool.evicted);
    Ok(())
}

/// 画像を RGBA で読み出す
pub fn read(gpu: &Gpu, texture: &wgpu::Texture) -> Result<Vec<u8>> {
    let (width, height) = (texture.width(), texture.height());
    let row = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (row * height) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None },
        },
        texture.size(),
    );
    gpu.queue.submit([encoder.finish()]);
    buffer.map_async(wgpu::MapMode::Read, .., |_| {});
    gpu.wait()?;
    let data = buffer.get_mapped_range(..).context("画像を読み出せない")?;
    Ok(data.chunks(row as usize).flat_map(|r| &r[..width as usize * 4]).copied().collect())
}

pub fn save(gpu: &Gpu, texture: &wgpu::Texture, path: &Path) -> Result<()> {
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut png = png::Encoder::new(file, texture.width(), texture.height());
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    png.write_header()?.write_image_data(&read(gpu, texture)?)?;
    Ok(())
}

/// 比較用：部材ごとに形状を持つ単純な方式のメモリを、一部の部材で実測する。
/// 頂点は位置と法線（f32×6）、頂点番号は u32。
pub fn naive(db: &Path, sample: usize) -> Result<()> {
    let db = model::open(db, 8)?;
    let index = model::load_index(&db)?;
    let all = index.instances.len();
    let step = (all / sample).max(1);
    let before = footprint().0;
    let (mut held, mut tris, mut packed) = (vec![], 0, 0);
    for i in index.instances.iter().step_by(step) {
        let s = model::load_shape(&db, i.shape)?;
        let m = build(s.kind, &s.params);
        tris += m.triangles();
        packed += clusters(&m, Vec3::from(i.half)).len();
        let vertices: Vec<[f32; 6]> = m.pos.iter().map(|p| [p[0], p[1], p[2], 0.1, 0.2, 0.3]).collect();
        held.push((vertices, m.idx.into_boxed_slice()));
    }
    let n = held.len();
    let used = footprint().0 - before;
    let exact: usize = held.iter().map(|(v, i)| v.len() * 24 + i.len() * 4).sum();
    println!("標本 {n} 部材  平均 {:.0} 三角形", tris as f64 / n as f64);
    println!("単純な方式：標本の実測 {:.0}MB（データ量 {:.0}MB）→ {all} 部材に換算 {:.2}GB",
        mb(used), exact as f64 / 1e6, used as f64 / n as f64 * all as f64 / 1e9);
    println!("クラスタ化だけして共有しない場合の換算 {:.2}GB", packed as f64 * 1024.0 / n as f64 * all as f64 / 1e9);
    std::hint::black_box(&held);
    Ok(())
}

// ---- メモリ使用量 ----
// アクティビティモニタの「メモリ」と同じ値で、GPUバッファも含む。

/// (現在, 起動後の最大) をバイトで返す
pub fn footprint() -> (u64, u64) {
    let mut info: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
    let status = unsafe {
        libc::proc_pid_rusage(libc::getpid(), libc::RUSAGE_INFO_V4, (&raw mut info).cast())
    };
    assert_eq!(status, 0, "メモリ使用量を取得できない");
    (info.ri_phys_footprint, info.ri_lifetime_max_phys_footprint)
}

pub fn mb(bytes: u64) -> f64 {
    bytes as f64 / 1e6
}
