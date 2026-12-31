//! 計算で読むデータを、GPU のバッファへ送る。大きなデータは、メモリを余分に使わないように分けて送る。

use crate::engine::Gpu;

/// 形ごとの階層や三角形を、1本につないだもの。
///
/// GPU へ送るときは、PART の分がたまるたびに送る。街並みでは全部で約1GBになり、手元でつないでから送ると、同じ大きさのメモリがもう1つ要る。
pub(super) struct Joined<'a, T> {
    /// まだ送っていない分。GPU へ送らないときは全部。
    list: Vec<T>,
    to: Option<(&'a Gpu, wgpu::Buffer)>,
    /// 送り終えた数
    sent: usize,
}

impl<'a, T: bytemuck::Pod> Joined<'a, T> {
    /// len は、つなぐものの合計の数
    pub(super) fn new(gpu: Option<&'a Gpu>, label: &str, len: usize) -> Self {
        let room = if gpu.is_some() { len.min(PART / size_of::<T>()) } else { len };
        Joined { list: Vec::with_capacity(room), to: gpu.map(|g| (g, storage(g, label, len * size_of::<T>()))), sent: 0 }
    }

    pub(super) fn len(&self) -> usize {
        self.sent + self.list.len()
    }

    /// 並びの後ろに加える。たまった分は、途中で GPU へ送る。
    pub(super) fn extend(&mut self, items: impl IntoIterator<Item = T>) {
        for v in items {
            if self.to.is_some() && self.list.len() == PART / size_of::<T>() {
                self.send();
            }
            self.list.push(v);
        }
    }

    /// たまっている分を GPU へ送り、手元の並びを空にする
    fn send(&mut self) {
        let Some((gpu, buffer)) = self.to.as_ref().filter(|_| !self.list.is_empty()) else { return };
        put(gpu, buffer, self.sent * size_of::<T>(), bytemuck::cast_slice(&self.list));
        self.sent += self.list.len();
        self.list.clear();
    }

    /// 手元に残したものと、GPU へ送ったもの。どちらか片方だけに内容がある。
    pub(super) fn finish(mut self) -> (Vec<T>, Option<wgpu::Buffer>) {
        self.send();
        (self.list, self.to.map(|t| t.1))
    }
}

/// 一度に GPU へ送る量（バイト）。まとめて送ると、転送用に同じ大きさのメモリをもう1つ使うので、大きなデータは分けて送る。
pub(super) const PART: usize = 32 << 20;

/// 計算で読むバッファ
pub(super) fn storage(gpu: &Gpu, label: &str, bytes: usize) -> wgpu::Buffer {
    use wgpu::BufferUsages as U;
    let direct = if gpu.shared() { U::MAP_WRITE } else { U::empty() };
    gpu.buffer(label, bytes.max(64) as u64, U::STORAGE | U::UNIFORM | U::COPY_SRC | direct)
}

/// storage で作ったバッファの、先頭から at バイトの所に書く
pub(super) fn put(gpu: &Gpu, buffer: &wgpu::Buffer, at: usize, data: &[u8]) {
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
pub(super) fn filled(gpu: &Gpu, label: &str, data: &[u8]) -> wgpu::Buffer {
    let b = storage(gpu, label, data.len());
    for (k, part) in data.chunks(PART).enumerate() {
        put(gpu, &b, k * PART, part);
    }
    b
}
