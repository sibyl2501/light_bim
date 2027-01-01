//! 隠れた部材の判定。直前に描いた画面の深度を8×8画素ごとに縮小してCPUへ戻し、
//! 部材がその奥に完全に隠れていれば描画を省く。
//! 前の画面で判定するので、物陰から現れた部材の表示は1〜2フレーム遅れる。

use crate::camera::{Camera, NEAR};
use crate::engine::Look;
use glam::Vec3;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

/// 縮小する前の、1区画の1辺の画素数
const BLOCK: u32 = 8;

/// どの視点・表示条件・モデルのバージョンで描いた深度か
pub type Key = (Look, u32);

/// 縮小した深度。値は「その範囲で最も遠い面までの奥行き（m）」。
pub struct DepthMap {
    pub key: Key,
    cam: Camera,
    axes: (Vec3, Vec3, Vec3),
    /// 奥行き1mの位置で、1mが何区画に当たるか
    scale: f32,
    center: (f32, f32),
    /// levels[0] が最も細かく、1段ごとに縦横を半分にする
    levels: Vec<(usize, usize, Vec<f32>)>,
}

impl DepthMap {
    /// 読み戻した深度から、縦横を半分にした粗い段を順に作る。w、h は深度の画像の大きさ、seen は、そのうち左上から実際に描いた大きさ。
    pub fn new(key: Key, (w, h): (u32, u32), seen: (u32, u32), depth: Vec<f32>) -> Self {
        let mut levels = vec![(w.div_ceil(BLOCK) as usize, h.div_ceil(BLOCK) as usize, depth)];
        while let Some((w, h, d)) = levels.last().filter(|l| l.0 > 1 || l.1 > 1) {
            let (nw, nh) = (w.div_ceil(2), h.div_ceil(2));
            let mut next = vec![0f32; nw * nh];
            for y in 0..*h {
                for x in 0..*w {
                    let n = &mut next[y / 2 * nw + x / 2];
                    *n = n.max(d[y * w + x]);
                }
            }
            levels.push((nw, nh, next));
        }
        let block = BLOCK as f32;
        let cam = key.0.cam;
        let (sw, sh) = (seen.0 as f32, seen.1 as f32);
        let scale = sh / 2.0 / cam.open / block;
        DepthMap {
            key,
            cam,
            axes: cam.axes(),
            scale,
            center: (sw / 2.0 / block, sh / 2.0 / block + cam.shift * scale),
            levels,
        }
    }

    /// min〜max にあった部材が動いたので、その範囲では何も隠れていないことにする。
    /// 判定できない位置なら false を返す。そのときは、この深度全体を使えない。
    pub fn open(&mut self, min: Vec3, max: Vec3) -> bool {
        let (center, half) = ((min + max) / 2.0, (max - min) / 2.0);
        let Some((x0, x1, y0, y1, _)) = self.project(center, half) else { return false };
        for (level, (w, h, d)) in self.levels.iter_mut().enumerate() {
            let size = (1u32 << level) as f32;
            // 境目の誤差を見込んで、1区画ずつ広げる
            let range = |a: f32, b: f32, n: usize| {
                let (a, b) = ((a / size).floor() - 1.0, (b / size).floor() + 1.0);
                (b >= 0.0 && a < n as f32).then(|| (a.max(0.0) as usize, (b as usize).min(n - 1)))
            };
            let (Some((x0, x1)), Some((y0, y1))) = (range(x0, x1, *w), range(y0, y1, *h)) else { continue };
            for y in y0..=y1 {
                d[y * *w + x0..=y * *w + x1].fill(f32::MAX);
            }
        }
        true
    }

    /// 直方体の、画面上の範囲（区画の単位）と、最も近い奥行き。視点に近すぎるものは None。
    fn project(&self, center: Vec3, half: Vec3) -> Option<(f32, f32, f32, f32, f32)> {
        let (dir, right, up) = self.axes;
        let c = center - self.cam.eye;
        let near = c.dot(dir) - half.dot(dir.abs());
        if near < 0.5 {
            return None;
        }
        // 画面上の範囲を広めに見積もる。奥行きの両端で投影し、外側を採る。
        let far = c.dot(dir) + half.dot(dir.abs());
        let span = |axis: Vec3, mid: f32| {
            let (m, e) = (c.dot(axis), half.dot(axis.abs()));
            let lo = ((m - e) / near).min((m - e) / far);
            let hi = ((m + e) / near).max((m + e) / far);
            (mid + lo * self.scale, mid + hi * self.scale)
        };
        let (x0, x1) = span(right, self.center.0);
        let (y0, y1) = span(-up, self.center.1);
        Some((x0, x1, y0, y1, near))
    }

    /// 中心 center、半分の寸法 half の直方体が完全に隠れているか
    pub fn hides(&self, center: Vec3, half: Vec3) -> bool {
        let Some((x0, x1, y0, y1, near)) = self.project(center, half) else { return false };
        let (w, h, _) = self.levels[0];
        if x0 < 0.0 || y0 < 0.0 || x1 >= w as f32 || y1 >= h as f32 {
            return false; // 前の画面の外は判定できない
        }
        // 直方体の範囲が縦横とも3区画以内に収まる段を選び、調べる区画の数を少なくする
        let size = (x1 - x0).max(y1 - y0).max(1.0);
        let level = (size.log2().ceil() as usize).saturating_sub(1).min(self.levels.len() - 1);
        let (w, h, d) = &self.levels[level];
        let cell = |v: f32, n: usize| (v as usize >> level).min(n - 1);
        // どの区画でも、最も遠い面が直方体の最も近い所より手前にあれば、完全に隠れている
        (cell(y0, *h)..=cell(y1, *h))
            .all(|y| (cell(x0, *w)..=cell(x1, *w)).all(|x| d[y * w + x] < near * 0.999))
    }
}

/// 受け取る場所の状態：空き、GPU からの転送を待っている、読み出せる
const IDLE: u8 = 0;
const WAITING: u8 = 1;
const READY: u8 = 2;

/// 縮小した深度を CPU で受け取る場所。order は送った順番で、大きいほど新しい。
struct Slot {
    buffer: wgpu::Buffer,
    state: Arc<AtomicU8>,
    /// 視点などと、描いた大きさ
    key: Option<(Key, (u32, u32))>,
    order: u32,
}

/// 深度の縮小と、CPUへの読み戻し
pub struct Readback {
    pipeline: wgpu::ComputePipeline,
    bind: wgpu::BindGroup,
    reduced: wgpu::Buffer,
    slots: Vec<Slot>,
    size: (u32, u32),
    order: u32,
}

impl Readback {
    /// 深度を8×8画素ごとに縮小する計算と、結果を受け取るバッファを用意する。
    /// 前の結果を待たずに次を送れるように、受け取る場所を3つ持つ。
    pub fn new(device: &wgpu::Device, depth: &wgpu::TextureView, w: u32, h: u32, samples: u32) -> Self {
        let kind = if samples > 1 { "texture_depth_multisampled_2d" } else { "texture_depth_2d" };
        // 深度の値は「NEAR ÷ 奥行き」なので、小さいほど遠い。8×8画素の最小値を選び、奥行き（m）に直す。
        let source = format!(
            "@group(0) @binding(0) var depth: {kind};
             @group(0) @binding(1) var<storage, read_write> reduced: array<f32>;
             @compute @workgroup_size(8, 8)
             fn main(@builtin(global_invocation_id) id: vec3u) {{
                 let size = textureDimensions(depth);
                 let w = (size.x + {BLOCK}u - 1u) / {BLOCK}u;
                 let h = (size.y + {BLOCK}u - 1u) / {BLOCK}u;
                 if id.x >= w || id.y >= h {{ return; }}
                 var d = 1.0;
                 for (var i = 0u; i < {BLOCK}u * {BLOCK}u; i++) {{
                     let p = min(id.xy * {BLOCK}u + vec2u(i % {BLOCK}u, i / {BLOCK}u), size - 1u);
                     d = min(d, textureLoad(depth, p, 0));
                 }}
                 reduced[id.y * w + id.x] = {NEAR:?} / max(d, 1e-9);
             }}"
        );
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("depth reduce"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("depth reduce"),
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let bytes = (w.div_ceil(BLOCK) * h.div_ceil(BLOCK)) as u64 * 4;
        let buffer = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("reduced depth"),
                size: bytes,
                usage,
                mapped_at_creation: false,
            })
        };
        let reduced = buffer(wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(depth) },
                wgpu::BindGroupEntry { binding: 1, resource: reduced.as_entire_binding() },
            ],
        });
        let slots = (0..3)
            .map(|_| Slot {
                buffer: buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST),
                state: Arc::new(AtomicU8::new(IDLE)),
                key: None,
                order: 0,
            })
            .collect();
        Readback { pipeline, bind, reduced, slots, size: (w, h), order: 0 }
    }

    /// 縮小と複写の命令を積む。空きがなければ何もしない。
    pub fn encode(&mut self, encoder: &mut wgpu::CommandEncoder, key: Key, seen: (u32, u32)) -> Option<usize> {
        let i = self.slots.iter().position(|s| s.state.load(Ordering::Acquire) == IDLE)?;
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind, &[]);
            let groups = |v: u32| v.div_ceil(BLOCK).div_ceil(8);
            pass.dispatch_workgroups(groups(self.size.0), groups(self.size.1), 1);
        }
        self.order += 1;
        let s = &mut self.slots[i];
        (s.key, s.order) = (Some((key, seen)), self.order);
        encoder.copy_buffer_to_buffer(&self.reduced, 0, &s.buffer, 0, s.buffer.size());
        Some(i)
    }

    /// 命令の送信後に呼ぶ
    pub fn map(&self, i: usize) {
        let state = self.slots[i].state.clone();
        state.store(WAITING, Ordering::Release);
        self.slots[i].buffer.map_async(wgpu::MapMode::Read, .., move |r| {
            state.store(if r.is_ok() { READY } else { IDLE }, Ordering::Release);
        });
    }

    /// GPU から戻ってきたうち、最も新しい深度を取り出す
    pub fn take(&mut self) -> Option<DepthMap> {
        let mut newest: Option<(u32, DepthMap)> = None;
        for s in &self.slots {
            if s.state.load(Ordering::Acquire) != READY {
                continue;
            }
            if newest.as_ref().is_none_or(|n| n.0 < s.order) {
                if let (Ok(data), Some((key, seen))) = (s.buffer.get_mapped_range(..), s.key) {
                    let depth = bytemuck::cast_slice(&data).to_vec();
                    newest = Some((s.order, DepthMap::new(key, self.size, seen, depth)));
                }
            }
            s.buffer.unmap();
            s.state.store(IDLE, Ordering::Release);
        }
        newest.map(|n| n.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 画面の左半分だけ、奥行き10mに壁がある
    fn map() -> DepthMap {
        let cam = Camera { eye: Vec3::ZERO, yaw: 0.0, pitch: 0.0, ortho: 0.0, shift: 0.0, open: crate::camera::OPEN };
        let (w, h) = (100usize, 60usize);
        let depth = (0..w * h).map(|i| if i % w < w / 2 { 10.0 } else { 1e6 }).collect();
        DepthMap::new((Look::new(cam), 0), (800, 480), (800, 480), depth)
    }

    #[test]
    fn hides_only_objects_fully_behind_the_wall() {
        let (m, half) = (map(), Vec3::splat(0.5));
        // 視線は +x、右は -y なので、画面の左は +y
        assert!(m.hides(Vec3::new(20.0, 5.0, 0.0), half), "壁の奥");
        assert!(!m.hides(Vec3::new(8.0, 2.0, 0.0), half), "壁の手前");
        assert!(!m.hides(Vec3::new(20.0, -5.0, 0.0), half), "壁のない側");
        assert!(!m.hides(Vec3::new(20.0, 0.2, 0.0), half), "壁の端からはみ出す");
        assert!(!m.hides(Vec3::new(10.4, 3.0, 0.0), half), "壁に食い込む");
        assert!(!m.hides(Vec3::new(20.0, 40.0, 0.0), half), "画面の外");
    }

    #[test]
    fn opened_area_no_longer_hides_anything() {
        let (mut m, half) = (map(), Vec3::splat(0.5));
        let (behind, beside) = (Vec3::new(20.0, 5.0, 0.0), Vec3::new(20.0, 12.0, 0.0));
        assert!(m.hides(behind, half) && m.hides(beside, half));
        // 壁の一部（視線の途中、奥行き10m）にあった部材が動いた
        assert!(m.open(Vec3::new(9.8, 2.0, -0.4), Vec3::new(10.2, 3.0, 0.4)));
        assert!(!m.hides(behind, half), "動いた部材の奥は、隠れていないことにする");
        assert!(m.hides(beside, half), "離れた所の判定は残る");
        // 粗い段でも同じ
        assert!(!m.hides(Vec3::new(30.0, 9.0, 0.0), Vec3::new(1.0, 5.0, 6.0)));
        assert!(!m.open(Vec3::splat(-1.0), Vec3::splat(1.0)), "視点を含む範囲は判定できない");
    }

    #[test]
    fn large_objects_use_coarse_levels_safely() {
        let m = map();
        assert!(m.hides(Vec3::new(30.0, 9.0, 0.0), Vec3::new(1.0, 5.0, 6.0)));
        assert!(!m.hides(Vec3::new(30.0, 3.0, 0.0), Vec3::new(1.0, 5.0, 6.0)));
    }
}
