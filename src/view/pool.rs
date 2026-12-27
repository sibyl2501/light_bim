//! 形状の用意。
//!
//! - Streamer：形状を別スレッドで作る。描画側は毎フレーム、必要な形状を優先度順に渡すだけで、
//!   完成を待たない。視点が変わって不要になった要求は、次のフレームで自然になくなる。
//! - Pool：作った形状を置くGPUメモリを管理する。GPUバッファをクラスタ単位の固定長の区画に分け、
//!   足りなくなったら、長く使っていない形状から破棄する。

use crate::geometry::{Cluster, build, clusters, half_size};
use crate::model::Shape;
use anyhow::Result;
use crossbeam_channel::{Receiver, bounded};
use std::collections::HashSet;
use std::sync::{Arc, Condvar, Mutex};

/// 区画番号に付ける、ガラスのクラスタの印
pub const GLASS_SLOT: u32 = 1 << 31;

#[derive(Default, Clone)]
struct Entry {
    slots: Box<[u32]>,
    last_used: u32,
}

pub struct Pool {
    entries: Vec<Entry>,
    resident: Vec<u32>,
    free: Vec<u32>,
    capacity: u32,
    pub evicted: u64,
}

impl Pool {
    pub fn new(shapes: u32, capacity: u32) -> Self {
        Pool {
            entries: vec![Entry::default(); shapes as usize],
            resident: vec![],
            free: (0..capacity).rev().collect(),
            capacity,
            evicted: 0,
        }
    }

    pub fn capacity(&self) -> u32 {
        self.capacity
    }

    pub fn grow(&mut self, shapes: usize) {
        if shapes > self.entries.len() {
            self.entries.resize(shapes, Entry::default());
        }
    }

    pub fn slots(&self, shape: u32) -> &[u32] {
        &self.entries[shape as usize].slots
    }

    /// 割り当てた区画のうち、ガラスのものに印を付ける
    pub fn mark_glass(&mut self, shape: u32, glass: impl Iterator<Item = bool>) {
        for (s, g) in self.entries[shape as usize].slots.iter_mut().zip(glass) {
            *s |= if g { GLASS_SLOT } else { 0 };
        }
    }

    pub fn touch(&mut self, shape: u32, frame: u32) {
        self.entries[shape as usize].last_used = frame;
    }

    pub fn used(&self) -> u32 {
        self.capacity - self.free.len() as u32
    }

    /// n 区画を割り当てる。frame より前に使われた形状だけを破棄の対象とし、
    /// それでも足りなければ None を返す（上限は超えない）。
    pub fn allocate(&mut self, shape: u32, n: usize, frame: u32) -> Option<&[u32]> {
        assert!(self.slots(shape).is_empty(), "形状 {shape} は割り当て済み");
        if self.free.len() < n {
            // 毎回並べ替えずに済むように、全体の1/16をまとめて空ける
            self.evict(n.max(self.capacity as usize / 16), frame);
        }
        if n == 0 || self.free.len() < n {
            return None;
        }
        let slots = self.free.split_off(self.free.len() - n);
        self.entries[shape as usize] = Entry { slots: slots.into(), last_used: frame };
        self.resident.push(shape);
        Some(self.slots(shape))
    }

    /// 空きが target 個になるまで、長く使っていない形状から捨てる。frame 以降に使った形状は残す。
    fn evict(&mut self, target: usize, frame: u32) {
        let entries = &mut self.entries;
        self.resident.sort_unstable_by_key(|s| std::cmp::Reverse(entries[*s as usize].last_used));
        while self.free.len() < target {
            match self.resident.last() {
                Some(s) if entries[*s as usize].last_used < frame => {
                    let e = std::mem::take(&mut entries[*s as usize]);
                    self.free.extend(e.slots.iter().map(|s| s & !GLASS_SLOT));
                    self.resident.pop();
                    self.evicted += 1;
                }
                _ => break,
            }
        }
    }
}

// ---- 形状を別スレッドで作る ----

/// 形状IDからパラメータを引く関数。スレッドごとに1つ渡す。
pub type Source = Box<dyn FnMut(u32) -> Result<Shape> + Send>;

#[derive(Default)]
struct Queue {
    /// 末尾ほど優先度が高い
    wanted: Vec<u32>,
    in_flight: HashSet<u32>,
    stop: bool,
}

pub struct Streamer {
    shared: Arc<(Mutex<Queue>, Condvar)>,
    results: Option<Receiver<(u32, Vec<Cluster>)>>,
    threads: Vec<std::thread::JoinHandle<()>>,
}

impl Streamer {
    /// sources の数だけスレッドを作る
    pub fn new(sources: Vec<Source>) -> Self {
        let shared = Arc::new((Mutex::new(Queue::default()), Condvar::new()));
        // 作り終えた形状が溜まってメモリを使いすぎないように、受け渡しの個数にも上限を設ける
        let (tx, rx) = bounded(256);
        let mut threads = vec![];
        for mut source in sources {
            let (shared, tx) = (shared.clone(), tx.clone());
            threads.push(std::thread::spawn(move || {
                loop {
                    let id = {
                        let (lock, cv) = &*shared;
                        let mut q = lock.lock().unwrap();
                        loop {
                            if q.stop {
                                return;
                            }
                            if let Some(id) = q.wanted.pop() {
                                q.in_flight.insert(id);
                                break id;
                            }
                            q = cv.wait(q).unwrap();
                        }
                    };
                    let made = match source(id) {
                        Ok(s) => {
                            clusters(&build(s.kind, &s.params), half_size(&s.params))
                        }
                        Err(e) => {
                            eprintln!("形状 {id} を読めない: {e}");
                            vec![]
                        }
                    };
                    if tx.send((id, made)).is_err() {
                        return;
                    }
                }
            }));
        }
        Streamer { shared, results: Some(rx), threads }
    }

    /// 要求を丸ごと置き換える。wanted は優先度の低い順。
    pub fn request(&self, mut wanted: Vec<u32>) {
        let (lock, cv) = &*self.shared;
        let mut q = lock.lock().unwrap();
        wanted.retain(|s| !q.in_flight.contains(s));
        q.wanted = wanted;
        if !q.wanted.is_empty() {
            cv.notify_all();
        }
    }

    pub fn receive(&self) -> Option<(u32, Vec<Cluster>)> {
        let r = self.results.as_ref()?.try_recv().ok()?;
        self.shared.0.lock().unwrap().in_flight.remove(&r.0);
        Some(r)
    }
}

impl Drop for Streamer {
    fn drop(&mut self) {
        self.shared.0.lock().unwrap().stop = true;
        self.shared.1.notify_all();
        self.results = None; // 送信待ちのスレッドを解放する
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evicts_least_recently_used_first() {
        let mut p = Pool::new(10, 4);
        for s in 0..4 {
            p.allocate(s, 1, s).unwrap();
        }
        p.touch(0, 9);
        p.allocate(5, 1, 10).unwrap();
        assert!(p.slots(1).is_empty(), "最も古い形状1が破棄される");
        assert!(!p.slots(0).is_empty(), "直前に使った形状0は残る");
    }

    #[test]
    fn never_exceeds_capacity_nor_evicts_shapes_in_use() {
        let mut p = Pool::new(10, 4);
        p.allocate(0, 3, 1).unwrap();
        assert!(p.allocate(1, 2, 1).is_none(), "同じフレームで使用中の形状は破棄しない");
        assert!(p.allocate(1, 2, 2).is_some());
        assert_eq!(p.used(), 2);
        assert!(p.allocate(2, 5, 3).is_none(), "容量より大きい形状は入らない");
    }

    #[test]
    fn slots_are_never_shared() {
        let mut p = Pool::new(1000, 64);
        for i in 0..5000u32 {
            let s = i * 7 % 1000;
            if p.slots(s).is_empty() {
                if p.allocate(s, 1 + (i % 9) as usize, i).is_some() {
                    p.mark_glass(s, (0..9).map(|k| k % 2 == 0));
                }
            } else {
                p.touch(s, i);
            }
            let mut all: Vec<u32> = p.free.clone();
            all.extend((0..1000).flat_map(|s| p.slots(s).iter().map(|v| v & !GLASS_SLOT).collect::<Vec<_>>()));
            all.sort();
            assert_eq!(all, (0..64).collect::<Vec<_>>());
        }
    }
}
