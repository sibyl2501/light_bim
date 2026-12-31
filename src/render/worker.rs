//! レンダリングを、画面の描画とは別のスレッドで進める。
//! ほかのタブを見ている間や、ウィンドウが隠れている間も計算が続く。

use super::{Render, Tone};
use crate::engine::Gpu;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::{Acquire, Relaxed, Release}};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// 1回に送る計算の時間の目安（ms）。GPUは送った分を途中で止められないので、短いほど、ほかの描画が待たされない。
const IDLE: f32 = 8.0;
/// ほかのアプリを使っている間
const AWAY: f32 = 6.0;
/// ほかのタブで操作している間
const BUSY: f32 = 3.0;
/// ほかのタブで操作していて、画面を1秒30コマに抑えている間。コマの間が空くので、長めに計算できる。
const SLOW: f32 = 8.0;

/// 画面の側からの指示
struct Order {
    tone: Tone,
    /// 計算を休む
    pause: bool,
    /// 途中経過を見せる。見せない間は、画像にする処理を省く。
    watched: bool,
    stop: bool,
}

/// 画面の側と、計算のスレッドが共有する値
struct Share {
    order: Mutex<Order>,
    changed: Condvar,
    // Rust の文法：Atomic の付く型は、&（共有の参照）からでも値を変えられる。1つの数だけなら、ロックを使わずに受け渡せる。
    done: AtomicU32,
    /// 標本の数。これだけ計算したら終わる。
    limit: AtomicU32,
    /// 終わった標本の数（途中の分を含む）と、かかった時間（秒）
    progress: AtomicU32,
    seconds: AtomicU32,
    away: AtomicBool,
    /// 操作中とみなす時刻の終わり（始めてからのマイクロ秒）
    busy: AtomicU64,
    /// 操作中に、画面を1秒30コマに抑えているか
    slow: AtomicBool,
    /// 画像にし終えた明るさ
    shown: Mutex<Tone>,
}

/// 別のスレッドで進めているレンダリング
pub struct Worker {
    share: Arc<Share>,
    thread: Option<JoinHandle<()>>,
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub started: Instant,
}

impl Worker {
    /// 計算を始める。スレッドは、Worker を捨てると止まる。
    pub fn new(gpu: &Gpu, render: Render) -> std::io::Result<Self> {
        let share = Arc::new(Share {
            order: Mutex::new(Order { tone: render.settings.tone(), pause: false, watched: true, stop: false }),
            changed: Condvar::new(),
            done: AtomicU32::new(0),
            limit: AtomicU32::new(render.settings.samples),
            progress: AtomicU32::new(0),
            seconds: AtomicU32::new(0),
            away: AtomicBool::new(false),
            busy: AtomicU64::new(0),
            slow: AtomicBool::new(false),
            shown: Mutex::new(render.settings.tone()),
        });
        let (texture, view, started) = (render.texture.clone(), render.view.clone(), render.started);
        let (gpu, inner) = (gpu.clone(), share.clone());
        let thread = std::thread::Builder::new().name("render".into()).spawn(move || work(&gpu, render, &inner))?;
        Ok(Worker { share, thread: Some(thread), texture, view, started })
    }

    pub fn done(&self) -> u32 {
        self.share.done.load(Relaxed)
    }

    pub fn samples(&self) -> u32 {
        self.share.limit.load(Relaxed)
    }

    pub fn finished(&self) -> bool {
        self.done() >= self.samples()
    }

    /// 終わった標本の数。計算の途中の標本は、終わった行の割合で数える。
    pub fn progress(&self) -> f32 {
        f32::from_bits(self.share.progress.load(Relaxed))
    }

    pub fn seconds(&self) -> f32 {
        f32::from_bits(self.share.seconds.load(Relaxed))
    }

    /// 計算する標本の数を変える
    pub fn limit(&self, samples: u32) {
        self.share.limit.store(samples, Relaxed);
        self.share.changed.notify_all();
    }

    /// ほかのアプリを使っているか
    pub fn away(&self, on: bool) {
        self.share.away.store(on, Relaxed);
    }

    /// 今から for_ の間は、画面の動きを優先する。slow は、画面を1秒30コマに抑えているか。
    pub fn yield_for(&self, for_: Duration, slow: bool) {
        self.share.slow.store(slow, Relaxed);
        self.share.busy.store((self.started.elapsed() + for_).as_micros() as u64, Relaxed);
    }

    /// 明るさ、休むか、途中経過を見せるかを伝える。まだ画像に反映されていなければ true。
    pub fn order(&self, tone: Tone, pause: bool, watched: bool) -> bool {
        let mut o = self.share.order.lock().unwrap();
        if (o.tone, o.pause, o.watched) != (tone, pause, watched) {
            (o.tone, o.pause, o.watched) = (tone, pause, watched);
            self.share.changed.notify_all();
        }
        *self.share.shown.lock().unwrap() != tone
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.share.order.lock().unwrap().stop = true;
        self.share.changed.notify_all();
        // 送り終えた計算が終わるまで待つ（長くても1回分）
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// GPUに送った、まだ終わっていない計算
struct Sent {
    ended: Arc<AtomicBool>,
    at: Instant,
    /// 終わったときの、標本の数（途中の分を含む）
    progress: f32,
    /// かかった時間から、次の計算量を決めてよいか
    plain: bool,
}

/// 計算のスレッドの本体。区切りの計算を1つ先まで積み、終わった時刻から次の区切りの長さを決める。
fn work(gpu: &Gpu, mut r: Render, s: &Share) {
    let mut awake = Some(Awake::new());
    let mut shown = Instant::now();
    // 今の標本と明るさが、まだ画像になっていない
    let (mut stale, mut watched) = (false, true);
    let mut queue: VecDeque<Sent> = VecDeque::new();
    // 前の計算が終わった時刻と、その長さ（ms）
    let (mut ended, mut last) = (Instant::now(), 0.0f32);
    let mut plain = true;
    loop {
        r.settings.samples = s.limit.load(Relaxed);
        {
            let mut o = s.order.lock().unwrap();
            while !o.stop && (o.pause || r.finished() && !stale && o.tone == r.tone) {
                // 休んでいる間は、Macがこのアプリの動作を抑えてもよい
                awake = None;
                o = s.changed.wait(o).unwrap();
                r.settings.samples = s.limit.load(Relaxed);
            }
            if o.stop {
                return;
            }
            if o.tone != r.tone {
                r.adjust(o.tone);
                stale = true;
            }
            stale |= o.watched && !watched;
            watched = o.watched;
        }
        awake.get_or_insert_with(Awake::new);
        let more = !r.finished() && r.send(gpu);
        if more {
            r.seconds = r.started.elapsed().as_secs_f32();
            s.seconds.store(r.seconds.to_bits(), Relaxed);
            // 途中経過は、はじめのうちは標本ごとに、その後は0.4秒ごとに見せる
            stale |= r.finished() || watched && (r.done <= 2 || shown.elapsed().as_millis() > 400);
        }
        // 画像にする処理が混ざると、計算だけの時間が分からない
        let mixed = stale && r.done > 0 && (r.row == 0 || r.done >= 16);
        queue.push_back(sent(gpu, &r, plain && !mixed));
        plain = true;
        // 標本の途中では、終わった行だけが少し明るくなる。差の小さくなる16標本までは、きりのよい所を待つ。
        if mixed {
            r.develop(gpu);
            (stale, shown, plain) = (false, Instant::now(), false);
            *s.shown.lock().unwrap() = r.tone;
        }
        // 次の分を1つ先に積み、GPUが空く時間をなくす。操作中は積まずに、画面の描画を優先する。
        let busy = r.started.elapsed().as_micros() < s.busy.load(Relaxed) as u128;
        let keep = (!r.finished() && !busy) as usize;
        while queue.len() > keep {
            let Some(q) = queue.pop_front() else { break };
            let from = q.at.max(ended);
            if !finish(gpu, &q.ended, from, last) {
                return;
            }
            ended = Instant::now();
            last = (ended - from).as_secs_f32() * 1e3;
            if q.plain {
                r.adapt(last, if busy { if s.slow.load(Relaxed) { SLOW } else { BUSY } } else if s.away.load(Relaxed) { AWAY } else { IDLE });
            }
            s.progress.store(q.progress.to_bits(), Relaxed);
            s.done.store(q.progress as u32, Relaxed);
        }
    }
}

/// 直前までに送った計算の、終わりの印
fn sent(gpu: &Gpu, r: &Render, plain: bool) -> Sent {
    let ended = Arc::new(AtomicBool::new(false));
    let flag = ended.clone();
    gpu.queue.on_submitted_work_done(move || flag.store(true, Release));
    Sent { ended, at: Instant::now(), progress: r.progress(), plain }
}

/// 送った計算が終わるまで待つ。GPUが使えなくなったら false。
/// 待つ関数を使うと、その間は画面の側が計算を送れなくなるので、短い休止をはさみながら確かめる。
fn finish(gpu: &Gpu, ended: &AtomicBool, from: Instant, guess: f32) -> bool {
    let guess = Duration::from_secs_f32(guess.min(20.0) * 0.7e-3);
    std::thread::sleep(guess.saturating_sub(from.elapsed()));
    loop {
        if gpu.device.poll(wgpu::PollType::Poll).is_err() {
            return false;
        }
        if ended.load(Acquire) {
            return true;
        }
        std::thread::sleep(Duration::from_micros(400));
    }
}

/// これがある間は、ウィンドウが隠れていても、macOS がこのアプリの動作を抑えない（App Nap を止める）。
/// 画面を閉じたり放置したりしたときのスリープは妨げない。
#[cfg(target_os = "macos")]
struct Awake(objc2::rc::Retained<objc2::runtime::ProtocolObject<dyn objc2::runtime::NSObjectProtocol>>);

#[cfg(target_os = "macos")]
impl Awake {
    fn new() -> Self {
        use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};
        let why = NSString::from_str("レンダリング");
        Awake(NSProcessInfo::processInfo().beginActivityWithOptions_reason(NSActivityOptions::UserInitiatedAllowingIdleSystemSleep, &why))
    }
}

#[cfg(target_os = "macos")]
impl Drop for Awake {
    fn drop(&mut self) {
        // 渡しているのは、始めたときに受け取ったもの
        unsafe { objc2_foundation::NSProcessInfo::processInfo().endActivity(&self.0) }
    }
}

#[cfg(not(target_os = "macos"))]
struct Awake;

#[cfg(not(target_os = "macos"))]
impl Awake {
    fn new() -> Self {
        Awake
    }
}
