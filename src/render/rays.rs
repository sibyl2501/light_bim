//! 光線と形状の当たり判定を、GPU の専用の回路に任せるための準備。Mac では、Metal の光線追跡を使う。
//!
//! 形ごとの探索の構造（BLAS）を1つずつ作り、部材を並べた構造（TLAS）から、向きと位置を変えて使い回す。
//! 光線を追う側は rays.wgsl。専用の回路がない機種では、bvh.rs と search.wgsl を使う。

use super::{BOX, Item, TOWN, Triangle};
use crate::engine::Gpu;
use crate::geometry::{BASE, GLASS_MATS};
use crate::palette::{Pattern, Row};
use anyhow::{Context, Result};
use glam::{Mat3, Quat, Vec3};
use std::collections::HashMap;
use std::time::Duration;
use wgpu::{AccelerationStructureFlags as Flags, AccelerationStructureGeometryFlags as Kind};

/// 1つの形の、三角形の範囲と、使っている素材（番号ごとのビット）
#[derive(Clone, Copy)]
pub struct Mark {
    pub first: u32,
    mats: [u64; 4],
}

impl Mark {
    pub fn new(first: u32, tris: &[Triangle]) -> Mark {
        let mut mats = [0u64; 4];
        tris.iter().map(|t| t.mat & 255).for_each(|m| mats[m as usize / 64] |= 1 << (m % 64));
        Mark { first, mats }
    }

    /// 素材 mat の面があるか
    fn has(&self, mat: u32) -> bool {
        self.mats[mat as usize / 64] >> (mat % 64) & 1 == 1
    }

    /// 光を通す面か、画像で縁を抜く面があるか。あれば、当たるたびに素材を調べる。
    fn sifted(&self, looks: &[Row]) -> bool {
        (0..256).filter(|m| self.has(*m)).any(|m| {
            GLASS_MATS.contains(&(m as u8)) || m >= 128 && looks.get(m as usize).is_some_and(|l| glassy(l) || l.cut != 0.0)
        })
    }
}

/// 光を通す素材か
fn glassy(l: &Row) -> bool {
    l.pattern == Pattern::Glass as u32 || l.pattern == Pattern::Frost as u32
}

/// 部材の素材そのものがガラスか
fn pane(i: &Item, looks: &[Row]) -> bool {
    looks.get((i.look & 255) as usize).is_some_and(glassy)
}

/// 形ごとの構造。鍵は、形の階層の先頭（Item の root）。
pub struct Shapes {
    /// 1辺が2の立方体。面がすべて不透明なものと、当たるたびに素材を調べるもの。
    cubes: [wgpu::Blas; 2],
    /// 形の構造と、当たるたびに素材を調べるか
    list: HashMap<u32, (wgpu::Blas, bool)>,
}

/// 一度に作る量の目安（頂点の数）
const PART: usize = 1_500_000;

/// 形の構造を、いくつかまとめて GPU で作る
struct Builder<'a> {
    gpu: &'a Gpu,
    points: Vec<[f32; 3]>,
    /// 形の番号、頂点の範囲の先頭と数、素材を調べるか
    wait: Vec<(u32, u32, u32, bool)>,
    done: Vec<(u32, wgpu::Blas, bool)>,
}

impl Builder<'_> {
    /// 形を1つ加える。頂点は3つずつで三角形になる。PART を超えたら、たまった分を作る。
    fn add(&mut self, id: u32, points: impl Iterator<Item = Vec3>, sifted: bool) -> Result<()> {
        let first = self.points.len();
        self.points.extend(points.map(|p| p.to_array()));
        self.wait.push((id, first as u32, (self.points.len() - first) as u32, sifted));
        if self.points.len() > PART { self.flush() } else { Ok(()) }
    }

    /// たまっている形の構造を、まとめて作る。
    ///
    /// 1. 頂点を GPU へ送り、形ごとに、頂点の範囲を指した空の構造を用意する
    /// 2. GPU で構造を作る
    /// 3. 余分な領域を除いて詰め直す（compaction）。必要な大きさは、作り終えるまで分からない
    fn flush(&mut self) -> Result<()> {
        if self.wait.is_empty() {
            return Ok(());
        }
        let device = &self.gpu.device;
        let buffer = self.gpu.buffer("points", self.points.len() as u64 * 12, wgpu::BufferUsages::BLAS_INPUT);
        self.gpu.queue.write_buffer(&buffer, 0, bytemuck::cast_slice(&self.points));
        self.points = vec![];
        let made: Vec<_> = self.wait.iter().map(|w| {
            let size = wgpu::BlasTriangleGeometrySizeDescriptor {
                vertex_format: wgpu::VertexFormat::Float32x3,
                vertex_count: w.2,
                index_format: None,
                index_count: None,
                // 同じ三角形を2回調べると、ガラスを通る光を2回弱めてしまう
                flags: if w.3 { Kind::NO_DUPLICATE_ANY_HIT_INVOCATION } else { Kind::OPAQUE },
            };
            let desc = wgpu::CreateBlasDescriptor { label: Some("shape"), flags: Flags::PREFER_FAST_TRACE | Flags::ALLOW_COMPACTION, update_mode: wgpu::AccelerationStructureUpdateMode::Build };
            (device.create_blas(&desc, wgpu::BlasGeometrySizeDescriptors::Triangles { descriptors: vec![size.clone()] }), size)
        }).collect();
        let entries: Vec<_> = made.iter().zip(&self.wait).map(|((blas, size), w)| wgpu::BlasBuildEntry {
            blas,
            geometry: wgpu::BlasGeometries::TriangleGeometries(vec![wgpu::BlasTriangleGeometry {
                size, vertex_buffer: &buffer, first_vertex: w.1, vertex_stride: 12, index_buffer: None, first_index: None, transform_buffer: None, transform_buffer_offset: None,
            }]),
        }).collect();
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.build_acceleration_structures(entries.iter(), []);
        self.gpu.submit(encoder.finish());
        // 作り終えた構造は、詰め直すと小さくなる
        let (tell, told) = std::sync::mpsc::channel();
        for (blas, _) in &made {
            let tell = tell.clone();
            blas.prepare_compaction_async(move |r| { let _ = tell.send(r.is_ok()); });
        }
        drop(tell);
        self.gpu.wait()?;
        // 終わりの知らせは、同時に送信した別のスレッドが受け取ることがある。そのときは、少し遅れて届く。
        for _ in &made {
            anyhow::ensure!(told.recv_timeout(Duration::from_secs(10)).context("光線追跡の構造ができない")?, "光線追跡の構造を作れない");
        }
        self.done.extend(made.iter().zip(self.wait.drain(..)).map(|((blas, _), w)| (w.0, self.gpu.compact(blas), w.3)));
        self.gpu.flush();
        Ok(())
    }
}

/// 立方体の面。順に、-x、+x、-y、+y、-z、+z を向く三角形が2つずつ並ぶ（rays.wgsl の side と同じ順）。
fn cube() -> impl Iterator<Item = Vec3> {
    (0..6).flat_map(|f| {
        let (axis, way) = (f / 2, if f % 2 == 1 { 1.0 } else { -1.0 });
        [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(u, v)| {
            let mut p = Vec3::ZERO;
            (p[axis], p[(axis + 1) % 3], p[(axis + 2) % 3]) = (way, u, v);
            p
        })
    })
}

impl Shapes {
    /// marks の形ごとに、triangles（すべての形の三角形）から構造を作る。items は、素材がガラスの部材を見分けるために使う。
    pub fn new<'a>(gpu: &Gpu, marks: &HashMap<u32, Mark>, items: &[Item], looks: &[Row], tris: impl Iterator<Item = (u32, &'a [Triangle])>) -> Result<Shapes> {
        let panes: std::collections::HashSet<u32> = items.iter().filter(|i| i.root != BOX && pane(i, looks)).map(|i| i.root).collect();
        let mut b = Builder { gpu, points: vec![], wait: vec![], done: vec![] };
        for (root, list) in tris {
            let m = &marks[&root];
            let sifted = m.sifted(looks) || panes.contains(&root) && m.has(BASE as u32);
            b.add(root, list.iter().flat_map(|t| {
                let v = Vec3::from(t.v);
                [v, v + Vec3::from(t.e1), v + Vec3::from(t.e2)]
            }), sifted)?;
        }
        b.add(BOX, cube(), false)?;
        b.add(BOX, cube(), true)?;
        b.flush()?;
        let (cubes, list): (Vec<_>, Vec<_>) = b.done.into_iter().partition(|d| d.0 == BOX);
        let cubes: Vec<_> = cubes.into_iter().map(|c| c.1).collect();
        Ok(Shapes { cubes: cubes.try_into().ok().context("立方体は2つ")?, list: list.into_iter().map(|d| (d.0, (d.1, d.2))).collect() })
    }

    /// 部材を並べた構造を作る。items の root は、階層の先頭から、三角形の先頭に書き換える。
    /// 素材が変わり、不透明として作った形を調べ直す必要があるときは None。
    pub fn place(&self, gpu: &Gpu, marks: &HashMap<u32, Mark>, items: &mut [Item], looks: &[Row]) -> Option<wgpu::Tlas> {
        let mut tlas = gpu.device.create_tlas(&wgpu::CreateTlasDescriptor { label: Some("items"), max_instances: items.len() as u32, flags: Flags::PREFER_FAST_TRACE, update_mode: wgpu::AccelerationStructureUpdateMode::Build });
        for (k, i) in items.iter_mut().enumerate() {
            let turn = Mat3::from_quat(Quat::from_array(i.rot));
            let (blas, m) = if i.root == BOX {
                // 厚さのない板でも、逆行列を求められるようにする
                (&self.cubes[pane(i, looks) as usize], turn * Mat3::from_diagonal(Vec3::from(i.half).max(Vec3::splat(1e-5))))
            } else {
                let mark = marks.get(&i.root)?;
                let (blas, sifted) = self.list.get(&i.root)?;
                if !sifted && (mark.sifted(looks) || pane(i, looks) && mark.has(BASE as u32)) {
                    return None;
                }
                i.root = mark.first;
                (blas, turn)
            };
            let (r, c) = (m.transpose(), i.center);
            let rows = [r.x_axis, r.y_axis, r.z_axis];
            let transform = std::array::from_fn(|n| if n % 4 == 3 { c[n / 4] } else { rows[n / 4][n % 4] });
            let mask = if i.look >> 8 & 255 == TOWN { 2 } else { 1 };
            tlas[k] = Some(wgpu::TlasInstance::new(blas, transform, k as u32, mask));
        }
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.build_acceleration_structures([], [&tlas]);
        gpu.submit(encoder.finish());
        Some(tlas)
    }
}
