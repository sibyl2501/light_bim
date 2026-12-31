//! 形状の用意。
//!
//! - Streamer：形状を別スレッドで作る。描画側は毎フレーム、必要な形状を優先度順に渡すだけで、
//!   完成を待たない。視点が変わって不要になった要求は、次のフレームで自然になくなる。
//! - Pool：作った形状を置くGPUメモリを管理する。GPUバッファをクラスタ単位の固定長の区画に分け、
//!   足りなくなったら、長く使っていない形状から破棄する。

use crate::doc::Role;
use crate::geometry::{Bounds, CLUSTER_TRIS, Cluster, build, clusters, half_size, is_clear, is_open};
use crate::reduce::{reduce, simplify};
use crate::model::Shape;
use crate::scene::Instance;
use anyhow::Result;
use crossbeam_channel::{Receiver, bounded};
use std::collections::HashSet;
use std::sync::{Arc, Condvar, Mutex};

/// 区画番号に付ける、クラスタの種類の印：ガラス、裏も描くもの（葉と枝）、三角形の少ないもの
pub const GLASS_SLOT: u32 = 1 << 31;
pub const OPEN_SLOT: u32 = 1 << 30;
pub const SMALL_SLOT: u32 = 1 << 29;
/// 印を除いた区画番号
pub const SLOT: u32 = SMALL_SLOT - 1;
/// 描くクラスタの一覧では、SLOT より上の3ビットに段を入れる
pub const LEVEL_SHIFT: u32 = 29;

/// 形状の細かさの段。0 は元の形で、数字が大きいほど三角形が少ない。
/// PLAIN を足した段は作図用で、葉を1枚ずつ描く代わりに、塊で表した木などを使う。
pub const PLAIN: u32 = 6;
pub const LEVELS: usize = PLAIN as usize * 2;
/// 段ごとに許す、元の形とのずれ。部材の半径を 1 とした割合。
const LOOSE: [f32; PLAIN as usize] = [0.0, 1.0 / 96.0, 1.0 / 32.0, 1.0 / 11.0, 1.0 / 8.0, 1.0 / 4.0];

/// shader.wgsl で使う、段ごとに許すずれの表
pub fn shared() -> String {
    let list: Vec<String> = (0..8).map(|k| format!("{:?}", LOOSE.get(k).copied().unwrap_or(0.0))).collect();
    format!("const LOOSE = array<f32, 8>({});\n", list.join(", "))
}

/// 画面での半径が px 画素の部材に使う段。元の形とのずれが、画面上で ease 画素ほどに収まるように選ぶ。
fn level(px: f32, ease: f32) -> u32 {
    (1..PLAIN).rev().find(|k| px * LOOSE[*k as usize] <= ease).unwrap_or(0)
}

/// 粗い段でもこれより三角形が多ければ、離れた部品もまとめる
const MANY: usize = 256;
/// いちばん粗い段では、これより多ければまとめる
const LAST_MANY: usize = 40;

/// 葉の多い形に許すずれの倍率。葉は、面積を保って大きくまとめれば、数画素の大きさになっても木の輪郭と茂り方が変わらない。
const LEAFY: f32 = 3.0;

/// 形状の番号と段をまとめた、置き場での番号
pub fn key(shape: u32, level: u32) -> u32 {
    shape * LEVELS as u32 + level
}

#[derive(Clone)]
struct Entry {
    slots: Box<[u32]>,
    /// slots と同じ並びの、クラスタの範囲
    bounds: Box<[Bounds]>,
    last_used: u32,
    /// 三角形を減らさないときのクラスタの数
    whole: u32,
    /// 三角形を減らせなかった段で、代わりに使う段。自分自身なら代わりはない。
    link: u8,
    /// 作っても三角形が1つもなかった。もう一度作ろうとしないための印。
    void: bool,
}

/// GPU に置いた形状の管理
pub struct Pool {
    /// 形状ごとの、entries での位置（段の数を1組とする）。まだ使っていなければ NONE。
    first: Vec<u32>,
    entries: Vec<[Entry; LEVELS]>,
    /// entries と同じ並びの、葉の多い形か。まだ1つも作っていなければ None。
    leafy: Vec<Option<bool>>,
    resident: Vec<u32>,
    free: Vec<u32>,
    capacity: u32,
    /// これまでに用意した段の数
    pub made: usize,
    pub evicted: u64,
}

const NONE: u32 = u32::MAX;
/// まだ何も描けない部材に、先に作る段。形が崩れて見えない範囲で、粗いものを選ぶ。
const QUICK: u32 = 2;

impl Pool {
    pub fn new(shapes: u32, capacity: u32) -> Self {
        Pool {
            first: vec![NONE; shapes as usize],
            entries: vec![],
            leafy: vec![],
            resident: vec![],
            free: (0..capacity).rev().collect(),
            capacity,
            made: 0,
            evicted: 0,
        }
    }

    pub fn capacity(&self) -> u32 {
        self.capacity
    }

    /// 空いている区画の数
    pub fn room(&self) -> usize {
        self.free.len()
    }

    /// 区画の数を capacity まで増やす。今ある形状の位置は変わらない。
    pub fn widen(&mut self, capacity: u32) {
        self.free.extend((self.capacity..capacity).rev());
        self.capacity = capacity;
    }

    pub fn grow(&mut self, shapes: usize) {
        if shapes > self.first.len() {
            self.first.resize(shapes, NONE);
        }
    }

    fn entry(&self, key: u32) -> Option<&Entry> {
        let k = self.first[key as usize / LEVELS];
        (k != NONE).then(|| &self.entries[k as usize][key as usize % LEVELS])
    }

    fn entry_mut(&mut self, key: u32) -> &mut Entry {
        let first = &mut self.first[key as usize / LEVELS];
        if *first == NONE {
            *first = self.entries.len() as u32;
            self.leafy.push(None);
            self.entries.push(std::array::from_fn(|k| Entry { slots: [].into(), bounds: [].into(), last_used: 0, whole: 0, link: k as u8, void: false }));
        }
        &mut self.entries[*first as usize][key as usize % LEVELS]
    }

    /// 画面での半径が px 画素の部材 i に使う段。元の形とのずれを、画面で ease 画素ほどまで許す。
    /// chain は、使う段の初めの番号（0 か PLAIN）。
    pub fn level(&self, i: &Instance, px: f32, ease: f32, chain: u32) -> u32 {
        let site = i.category() == Role::Site as u32;
        // 地面や舗装は数cm の差で重なっているので、三角形を減らすと上下が入れ替わる
        if site && i.is_flat() {
            return chain;
        }
        let own = level(px, ease);
        if chain > 0 {
            return chain + own;
        }
        // まだ分からなければ、外構の物は木や草とみなす。粗い形から先にそろうので、早く表示できる。
        let known = self.first.get(i.shape as usize).filter(|k| **k != NONE).and_then(|k| self.leafy[*k as usize]);
        // いちばん粗い段では葉が大きくなりすぎるので、葉の多い形でも、ずれが見えない大きさになってから使う
        if known.unwrap_or(site) { level(px, ease * LEAFY).min(PLAIN - 2).max(own) } else { own }
    }

    /// 段の代わりをたどった番号
    pub fn follow(&self, key: u32) -> u32 {
        let mut key = key;
        // 作図用の段から元の段へ、さらに減らす前の段へと、多くても2回たどる
        for _ in 0..2 {
            key = self.entry(key).map_or(key, |e| key - key % LEVELS as u32 + e.link as u32);
        }
        key
    }

    /// 形状 shape を描くのに使う番号と、欲しい段がまだなければその番号。
    /// 欲しい段がなければ、できている中で近い段を使う。1つもなければ None。
    pub fn choose(&self, shape: u32, level: u32) -> (Option<u32>, Option<u32>) {
        let want = self.follow(key(shape, level));
        let Some(e) = self.entry(want) else { return (None, Some(want)) };
        if !e.slots.is_empty() {
            return (Some(want), None);
        }
        if e.void {
            return (None, None);
        }
        let base = level / PLAIN * PLAIN;
        let near = (level % PLAIN + 1..PLAIN).chain((0..level % PLAIN).rev()).map(|k| self.follow(key(shape, base + k)));
        (near.into_iter().find(|k| !self.slots(*k).is_empty()), Some(want))
    }

    /// 形状 shape のうち、急いで見せるときに先に作る、粗い段の番号。すでに何かの段があるか、欲しい段と同じなら None。
    /// level は欲しい段。作図用の段かどうかを、これに合わせる。
    pub fn quick(&self, shape: u32, level: u32) -> Option<u32> {
        let last = self.follow(key(shape, level / PLAIN * PLAIN + QUICK.max(level % PLAIN)));
        (!self.has(shape) && last != self.follow(key(shape, level))).then_some(last)
    }

    /// 形状 shape を描ける段が、1つでも用意できているか
    pub fn has(&self, shape: u32) -> bool {
        self.first.get(shape as usize).is_some_and(|k| *k != NONE && self.entries[*k as usize].iter().any(|e| e.void || !e.slots.is_empty()))
    }

    /// 番号 key の段か、その代わりの段が、用意できているか
    pub fn ready(&self, key: u32) -> bool {
        self.entry(self.follow(key)).is_some_and(|e| e.void || !e.slots.is_empty())
    }

    /// 三角形を減らさないときのクラスタの数
    pub fn whole(&self, key: u32) -> usize {
        self.entry(key).map_or(0, |e| e.whole as usize)
    }

    pub fn slots(&self, key: u32) -> &[u32] {
        self.entry(key).map_or(&[], |e| &e.slots)
    }

    /// クラスタの範囲。slots と同じ並び。
    pub fn bounds(&self, key: u32) -> &[Bounds] {
        self.entry(key).map_or(&[], |e| &e.bounds)
    }

    /// 割り当てた区画に、クラスタの種類の印と、範囲を付ける
    pub fn mark(&mut self, key: u32, kinds: impl Iterator<Item = u32>, bounds: Vec<Bounds>, whole: usize) {
        let e = self.entry_mut(key);
        e.whole = whole as u32;
        for (s, k) in e.slots.iter_mut().zip(kinds) {
            *s |= k;
        }
        e.bounds = bounds.into();
        // 葉を塊で表した段からは、葉の多い形かどうかは分からない
        if key % LEVELS as u32 >= PLAIN {
            return;
        }
        let open = e.slots.iter().filter(|s| *s & OPEN_SLOT != 0).count();
        let leafy = open * 2 > e.slots.len();
        let first = self.first[key as usize / LEVELS];
        self.leafy[first as usize] = Some(leafy);
    }

    /// 段 key の代わりに、段 link を使うことにする
    pub fn relink(&mut self, key: u32, link: u32) {
        self.entry_mut(key).link = (link % LEVELS as u32) as u8;
    }

    /// 三角形のない形状だと分かった
    pub fn empty(&mut self, key: u32) {
        self.entry_mut(key).void = true;
    }

    pub fn touch(&mut self, key: u32, frame: u32) {
        self.entry_mut(key).last_used = frame;
    }

    pub fn used(&self) -> u32 {
        self.capacity - self.free.len() as u32
    }

    /// n 区画を割り当てる。frame より前に使われた形状だけを破棄の対象とし、
    /// それでも足りなければ None を返す（上限は超えない）。
    pub fn allocate(&mut self, key: u32, n: usize, frame: u32) -> Option<&[u32]> {
        assert!(self.slots(key).is_empty(), "形状 {key} は割り当て済み");
        if self.free.len() < n {
            // 毎回並べ替えずに済むように、全体の1/16をまとめて空ける
            self.evict(n.max(self.capacity as usize / 16), frame);
        }
        if n == 0 || self.free.len() < n {
            return None;
        }
        let slots = self.free.split_off(self.free.len() - n);
        let e = self.entry_mut(key);
        (e.slots, e.last_used) = (slots.into(), frame);
        self.resident.push(key);
        self.made += 1;
        Some(self.slots(key))
    }

    /// 空きが target 個になるまで、長く使っていない形状から捨てる。frame 以降に使った形状は残す。
    fn evict(&mut self, target: usize, frame: u32) {
        let mut resident = std::mem::take(&mut self.resident);
        resident.sort_unstable_by_key(|s| std::cmp::Reverse(self.entry(*s).map_or(0, |e| e.last_used)));
        while self.free.len() < target {
            match resident.last() {
                Some(s) if self.entry(*s).is_some_and(|e| e.last_used < frame) => {
                    let e = self.entry_mut(*s);
                    e.bounds = [].into();
                    let slots = std::mem::take(&mut e.slots);
                    self.free.extend(slots.iter().map(|s| s & SLOT));
                    resident.pop();
                    self.evicted += 1;
                }
                _ => break,
            }
        }
        self.resident = resident;
    }
}

// ---- 形状を別スレッドで作る ----

/// 形状IDからパラメータを引く関数。スレッドごとに1つ渡す。
// Rust の文法：Box<dyn FnMut(u32) -> …> は、種類の違うクロージャを同じ型として扱うための箱。
// + Send は、別のスレッドへ渡してよいという条件。渡せないもの（スレッドの中だけで使える参照など）が入っていると、コンパイルエラーになる。
pub type Source = Box<dyn FnMut(u32) -> Result<Shape> + Send>;

/// 形状を作るスレッドから受け取る、1つの段
pub struct Made {
    /// 頼まれた段
    pub asked: u32,
    /// 作った段。三角形を減らせなかったときは、asked の代わりに使う段になる。
    pub key: u32,
    pub list: Vec<Cluster>,
    pub bounds: Vec<Bounds>,
    /// 三角形を減らさないときのクラスタの数
    pub whole: usize,
}

/// 番号 asked の段の形状を作る。三角形を減らしてもほとんど軽くならなければ、減らす前の段を代わりに作る。
fn make(shape: &Shape, asked: u32) -> Made {
    let (mut key, mut level) = (asked, asked % LEVELS as u32);
    let half = half_size(&shape.params);
    let built = build(shape.kind, &shape.params);
    if level >= PLAIN && !crate::render::has_detail(shape, &built) {
        // 作図用の別の形がなければ、元の形の段を使う
        (key, level) = (key - PLAIN, level - PLAIN);
    }
    // 細かい形は、使う段のときだけ作る
    let base = if level < PLAIN { crate::render::detailed(shape, &built).unwrap_or(built) } else { built };
    let made = |key: u32, list: Vec<Cluster>| {
        let bounds = list.iter().map(|c| c.bounds(half, !base.tone.is_empty())).collect();
        Made { asked, key, list, bounds, whole: base.triangles().div_ceil(CLUSTER_TRIS) }
    };
    let step = level % PLAIN;
    if step == 0 {
        return made(key, clusters(&base, half));
    }
    // 頂点の処理の量で比べる。三角形の少ないクラスタは、4分の1で済む。
    let weight = |list: &[Cluster]| list.iter().map(|c| if c.is_small() { 1 } else { 4 }).sum::<usize>();
    // 減らしても1つのクラスタのままなら、比べるまでもない
    let loose = half.length() * LOOSE[step as usize];
    let mut less = if base.triangles() > 16 { reduce(&base, loose) } else { return made(key - step, clusters(&base, half)) };
    if step >= 2 && less.triangles() > if step + 1 == PLAIN { LAST_MANY } else { MANY } {
        // 離れた部品もまとめる。小さく見えるときだけ使う段では、割合が変わっても減らす方を選ぶ。
        less = simplify(&less, loose * 1.15, step < 4, |m| is_open(m) || is_clear(m)).unwrap_or(less);
    }
    let (list, whole) = (clusters(&less, half), base.triangles().div_ceil(CLUSTER_TRIS) * 4);
    if list.is_empty() || weight(&list) * 4 > whole * 3 { made(key - step, clusters(&base, half)) } else { made(key, list) }
}

#[derive(Default)]
struct Queue {
    /// 末尾ほど優先度が高い
    wanted: Vec<u32>,
    in_flight: HashSet<u32>,
    stop: bool,
}

pub struct Streamer {
    // Rust の文法：Arc は、複数のスレッドで1つの値を共有する参照。使う側がすべてなくなると、中身も捨てられる。
    // Mutex は、中身を使えるスレッドを1度に1つに限る。Condvar は、「中身が変わった」という通知があるまで、スレッドを待たせる。
    shared: Arc<(Mutex<Queue>, Condvar)>,
    results: Option<Receiver<Made>>,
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
                // 画面を描くスレッドを待たせないように、優先度を下げる
                // Rust の文法：#[cfg(…)] の付いた部分は、条件に合う環境（ここでは macOS）でだけコンパイルする。
                // unsafe は、コンパイラーが安全を確かめられない処理（ここでは C の関数の呼び出し）を、書いた人の責任で行う印。
                #[cfg(target_os = "macos")]
                unsafe {
                    libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_UTILITY, 0);
                }
                loop {
                    let id = {
                        // { } で囲んだ部分の最後の値が id になる。q（ロック）は } で捨てられて外れるので、形を作る間は、ほかのスレッドも要求を読める。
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
                    let made = match source(id / LEVELS as u32) {
                        Ok(s) => make(&s, id),
                        Err(e) => {
                            eprintln!("形状 {} を読めない: {e}", id / LEVELS as u32);
                            Made { asked: id, key: id, list: vec![], bounds: vec![], whole: 0 }
                        }
                    };
                    if tx.send(made).is_err() {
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

    pub fn receive(&self) -> Option<Made> {
        let r = self.results.as_ref()?.try_recv().ok()?;
        self.shared.0.lock().unwrap().in_flight.remove(&r.asked);
        Some(r)
    }
}

// Rust の文法：Drop の drop は、値が捨てられる時に自動で呼ばれる。終了の処理を、呼び出す側で毎回書かなくて済む。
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
    fn a_near_level_is_drawn_until_the_wanted_one_is_ready() {
        let mut p = Pool::new(2, 64);
        assert_eq!(p.choose(1, 2), (None, Some(key(1, 2))));
        p.allocate(key(1, 0), 4, 1).unwrap();
        assert_eq!(p.choose(1, 2), (Some(key(1, 0)), Some(key(1, 2))), "できるまでは元の形で描く");
        p.allocate(key(1, 2), 1, 1).unwrap();
        assert_eq!(p.choose(1, 2), (Some(key(1, 2)), None));
        // 減らせなかった段と、作図用の別の形を持たない段は、元の段で描く
        p.relink(key(1, 3), 0);
        p.relink(key(1, PLAIN + 3), 3);
        assert_eq!(p.choose(1, PLAIN + 3), (Some(key(1, 0)), None));
        // 三角形のない形状は、何度も作ろうとしない
        p.empty(key(0, 0));
        assert_eq!(p.choose(0, 0), (None, None));
    }

    #[test]
    fn a_coarse_level_comes_first_when_nothing_can_be_drawn() {
        let mut p = Pool::new(2, 64);
        assert_eq!(p.quick(1, 0), Some(key(1, QUICK)));
        assert_eq!(p.quick(1, PLAIN), Some(key(1, PLAIN + QUICK)), "作図用の段では、作図用の粗い段を使う");
        assert_eq!(p.quick(1, 4), None, "欲しい段の方が粗ければ、それを先に作る");
        p.allocate(key(1, QUICK), 1, 1).unwrap();
        assert_eq!((p.quick(1, 0), p.choose(1, 0)), (None, (Some(key(1, QUICK)), Some(key(1, 0)))), "粗い形を見せながら、細かい形を待つ");
    }

    #[test]
    fn smaller_parts_use_coarser_levels() {
        let list: Vec<u32> = [300.0, 90.0, 30.0, 10.0, 6.0, 3.0].iter().map(|px| level(*px, 1.0)).collect();
        assert_eq!(list, [0, 1, 2, 3, 4, 5]);
        assert_eq!(level(60.0, 2.0), 2);
    }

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
        p.widen(8);
        p.allocate(1, 2, 4).unwrap();
        assert!(p.allocate(2, 5, 4).is_some(), "広げれば入る");
        assert_eq!((p.used(), p.slots(1).len()), (7, 2), "広げても、前からある形状は残る");
    }

    #[test]
    fn slots_are_never_shared() {
        let mut p = Pool::new(1000, 64);
        for i in 0..5000u32 {
            let s = i * 7 % 1000;
            if p.slots(s).is_empty() {
                if p.allocate(s, 1 + (i % 9) as usize, i).is_some() {
                    p.mark(s, (0..9).map(|k| if k % 2 == 0 { GLASS_SLOT } else { SMALL_SLOT }), vec![], 9);
                }
            } else {
                p.touch(s, i);
            }
            let mut all: Vec<u32> = p.free.clone();
            all.extend((0..1000).flat_map(|s| p.slots(s).iter().map(|v| v & SLOT).collect::<Vec<_>>()));
            all.sort();
            assert_eq!(all, (0..64).collect::<Vec<_>>());
        }
    }
}
