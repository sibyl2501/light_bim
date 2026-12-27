//! 部材の番号をキーにする表。番号は連番なので、掛け算1回の軽いハッシュで十分に散らばる。

use crate::doc::Id;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

/// 番号を、表の中の位置に散らばる値に変える計算
#[derive(Default, Clone, Copy)]
pub struct IdHasher(u64);

impl Hasher for IdHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes.chunks(8) {
            let mut v = [0; 8];
            v[..b.len()].copy_from_slice(b);
            self.write_u64(u64::from_le_bytes(v));
        }
    }
    fn write_u64(&mut self, v: u64) {
        // 表は値の上位と下位の両方の桁を使うので、上位の桁を下位にも混ぜる
        let h = (self.0.rotate_left(5) ^ v).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.0 = h ^ h >> 32;
    }
    fn write_u32(&mut self, v: u32) {
        self.write_u64(v as u64);
    }
    fn write_i32(&mut self, v: i32) {
        self.write_u32(v as u32);
    }
}

pub type Build = BuildHasherDefault<IdHasher>;
pub type IdMap<V> = HashMap<Id, V, Build>;
pub type IdSet = HashSet<Id, Build>;
pub type CellMap<V> = HashMap<(i32, i32), V, Build>;

/// 選択中の部材。中身を変えるたびに番号が変わるので、変わっていなければ計算を省ける。
#[derive(Default)]
pub struct Selection {
    set: IdSet,
    stamp: u64,
}

fn stamp() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl Selection {
    pub fn stamp(&self) -> u64 {
        self.stamp
    }
}

impl std::ops::Deref for Selection {
    type Target = IdSet;
    fn deref(&self) -> &IdSet {
        &self.set
    }
}

impl std::ops::DerefMut for Selection {
    fn deref_mut(&mut self) -> &mut IdSet {
        self.stamp = stamp();
        &mut self.set
    }
}

impl FromIterator<Id> for Selection {
    fn from_iter<T: IntoIterator<Item = Id>>(i: T) -> Self {
        Selection { set: i.into_iter().collect(), stamp: stamp() }
    }
}

impl<const N: usize> From<[Id; N]> for Selection {
    fn from(v: [Id; N]) -> Self {
        v.into_iter().collect()
    }
}
