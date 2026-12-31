//! GPU が1コマを描くのにかかった時間を測る。動かしている間の解像度を決めるために使う。

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

/// 受け取る場所の状態：空き、GPU からの転送を待っている、読み出せる
const IDLE: u8 = 0;
const WAITING: u8 = 1;
const READY: u8 = 2;
/// 記録する場所の数。描画の終わりを待たずに時刻を読み出すと前のコマの値になるので、2コマ前に記録した分を読む。
const TURNS: usize = 3;

/// GPU の時間の記録
pub struct Clock {
    sets: Vec<wgpu::QuerySet>,
    resolved: wgpu::Buffer,
    /// 前の結果を待たずに次を測れるように、受け取る場所を3つ持つ
    slots: Vec<(wgpu::Buffer, Arc<AtomicU8>)>,
    /// これまでに記録したコマの数
    frames: AtomicUsize,
    /// 1目盛りの長さ（ナノ秒）
    period: f32,
}

impl Clock {
    /// 時刻を測れない GPU では None
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Clock> {
        if !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return None;
        }
        let buffer = |usage| device.create_buffer(&wgpu::BufferDescriptor { label: Some("clock"), size: 256, usage, mapped_at_creation: false });
        let set = |_| device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("clock"), ty: wgpu::QueryType::Timestamp, count: 2 });
        Some(Clock {
            sets: (0..TURNS).map(set).collect(),
            resolved: buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC),
            slots: (0..3).map(|_| (buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST), Arc::new(AtomicU8::new(IDLE)))).collect(),
            frames: AtomicUsize::new(0),
            period: queue.get_timestamp_period(),
        })
    }

    fn set(&self) -> &wgpu::QuerySet {
        &self.sets[self.frames.load(Ordering::Relaxed) % TURNS]
    }

    /// 最初の計算の始まりを記録する
    pub fn start(&self) -> wgpu::ComputePassTimestampWrites<'_> {
        wgpu::ComputePassTimestampWrites { query_set: self.set(), beginning_of_pass_write_index: Some(0), end_of_pass_write_index: None }
    }

    /// 最後の描画の終わりを記録する
    pub fn stop(&self) -> wgpu::RenderPassTimestampWrites<'_> {
        wgpu::RenderPassTimestampWrites { query_set: self.set(), beginning_of_pass_write_index: None, end_of_pass_write_index: Some(1) }
    }

    /// 1回の描画で終わるときに、始まりと終わりを記録する
    pub fn both(&self) -> wgpu::RenderPassTimestampWrites<'_> {
        wgpu::RenderPassTimestampWrites { query_set: self.set(), beginning_of_pass_write_index: Some(0), end_of_pass_write_index: Some(1) }
    }

    /// 1コマの命令を積み終えたら呼ぶ。2コマ前の時刻を読み戻す命令を加える。戻り値は、送信した後に map へ渡す。
    pub fn encode(&self, encoder: &mut wgpu::CommandEncoder) -> Option<usize> {
        let n = self.frames.fetch_add(1, Ordering::Relaxed) + 1;
        if n < TURNS {
            return None;
        }
        let k = self.slots.iter().position(|s| s.1.load(Ordering::Acquire) == IDLE)?;
        encoder.resolve_query_set(&self.sets[n % TURNS], 0..2, &self.resolved, 0);
        encoder.copy_buffer_to_buffer(&self.resolved, 0, &self.slots[k].0, 0, 16);
        Some(k)
    }

    pub fn map(&self, k: usize) {
        let state = self.slots[k].1.clone();
        state.store(WAITING, Ordering::Release);
        self.slots[k].0.map_async(wgpu::MapMode::Read, ..16, move |r| state.store(if r.is_ok() { READY } else { IDLE }, Ordering::Release));
    }

    /// 測り終えた時間（ミリ秒）
    pub fn take(&self) -> Option<f32> {
        let mut out = None;
        for (buffer, state) in self.slots.iter().filter(|s| s.1.load(Ordering::Acquire) == READY) {
            if let Ok(data) = buffer.get_mapped_range(..16) {
                let t: Vec<u64> = data.chunks_exact(8).map(|b| u64::from_le_bytes(b.try_into().unwrap_or_default())).collect();
                // 記録に失敗したコマは、時刻の前後が逆になるので除く
                out = Some(t[1].saturating_sub(t[0]) as f32 * self.period / 1e6).filter(|ms| *ms > 0.0).or(out);
            }
            buffer.unmap();
            state.store(IDLE, Ordering::Release);
        }
        out
    }
}
