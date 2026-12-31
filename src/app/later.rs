//! 時間のかかる計算を別のスレッドで行う仕組み。計算している間も、画面の操作を止めない。
//!
//! 計算には、建物のデータの複製と、立体の写し（Model::share）を渡す。途中で編集しても、計算の結果は変わらない。

use egui::Context;
use rayon::ThreadPool;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::LazyLock;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::thread::JoinHandle;
use std::time::Duration;

/// 始めた直後だけ、この時間は待つ。小さな建物ではその間に終わるので、「作成中」の表示を挟まずに結果を出せる。
pub const SOON: Duration = Duration::from_millis(30);

/// 並列の計算に使うスレッド。画面の描画も並列に計算するので、別に用意し、CPU を2つ分空けておく。
static POOL: LazyLock<ThreadPool> = LazyLock::new(|| {
    let n = std::thread::available_parallelism().map_or(4, |n| n.get());
    rayon::ThreadPoolBuilder::new().num_threads((n - n.min(2)).max(2)).thread_name(|i| format!("later {i}")).build().expect("スレッドを作れない")
});

/// 別のスレッドで進めている計算
pub struct Later<T> {
    result: Receiver<T>,
    thread: JoinHandle<()>,
}

/// 計算の状態
pub enum Got<T> {
    Done(T),
    Yet,
    /// 計算が途中で異常終了した
    Lost,
}

// Rust の文法：T: Send + 'static は、T に付ける条件。Send は別のスレッドへ渡せること、'static は、先に消えるかもしれない値を借りていないこと。
impl<T: Send + 'static> Later<T> {
    /// 計算を始める。終わると、ctx の画面を描き直す。
    pub fn start(ctx: &Context, work: impl FnOnce() -> T + Send + 'static) -> Later<T> {
        let ((tx, result), ctx) = (channel(), ctx.clone());
        let thread = std::thread::spawn(move || {
            // Rust の文法：catch_unwind は、中で異常終了（パニック）が起きても、このスレッドで受け止めて Err を返す。画面の側は、結果が届かないことで失敗を知る。
            if let Ok(r) = catch_unwind(AssertUnwindSafe(|| POOL.install(work))) {
                let _ = tx.send(r);
            }
            drop(tx);
            ctx.request_repaint();
        });
        Later { result, thread }
    }

    /// 結果を受け取る。まだ終わっていなければ、wait の間だけ待つ。
    pub fn get(&self, wait: Duration) -> Got<T> {
        match self.result.recv_timeout(wait) {
            Ok(r) => Got::Done(r),
            Err(RecvTimeoutError::Timeout) => Got::Yet,
            Err(RecvTimeoutError::Disconnected) => Got::Lost,
        }
    }

    /// 終わるまで待つ
    pub fn finish(self) {
        let _ = self.thread.join();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_arrive_and_failures_are_noticed() {
        let ctx = Context::default();
        let l = Later::start(&ctx, || (0..1000u64).sum::<u64>());
        assert!(matches!(l.get(Duration::from_secs(20)), Got::Done(499_500)));
        let slow = Later::start(&ctx, || std::thread::sleep(Duration::from_millis(200)));
        assert!(matches!(slow.get(Duration::ZERO), Got::Yet));
        slow.finish();
        let bad = Later::<u32>::start(&ctx, || panic!("試験のための異常終了"));
        assert!(matches!(bad.get(Duration::from_secs(20)), Got::Lost));
    }
}
