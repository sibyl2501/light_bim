//! 形状キャッシュの管理。GPUバッファをクラスタ単位の固定長の区画に分け、
//! 足りなくなったら、長く使っていない形状から破棄する。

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
            // 毎回並べ替えずに済むよう、全体の1/16をまとめて空ける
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
