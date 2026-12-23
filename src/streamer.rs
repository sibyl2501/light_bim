//! 形状の生成を別スレッドで行う。描画側は毎フレーム、必要な形状を優先度順に渡すだけで、
//! 完成を待たない。視点が変わって不要になった要求は、次のフレームで自然に消える。

use crate::geometry::{Cluster, build, clusters, half_size};
use crate::model::Shape;
use anyhow::Result;
use crossbeam_channel::{Receiver, bounded};
use std::collections::HashSet;
use std::sync::{Arc, Condvar, Mutex};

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
    pub fn new(sources: Vec<Source>) -> Self {
        let shared = Arc::new((Mutex::new(Queue::default()), Condvar::new()));
        // 完成品が溜まりすぎてメモリを使わないよう、受け渡しの個数にも上限を設ける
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
