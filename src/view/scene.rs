//! 描画と選択に使う部材の索引。階や区画ごとの「まとまり（Chunk）」に分け、
//! 編集したときは、関係するまとまりだけを作り直す。

use glam::{Mat3, Quat, Vec3};
use std::collections::VecDeque;
use std::ops::Range;

/// 常にメモリへ置く部材の索引。1つ48バイトで、GPUにも同じ並びで送る。
/// shader.wgsl と real.wgsl は、直方体やクラスタの頂点に half を掛け、rot で回し、center へ動かして部材を置く。
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
// Rust の文法：#[repr(C)] は、項目を書いた順に並べる指定。付けないと、コンパイラーが並びを変えることがある。
// Pod と Zeroable（bytemuck）は「どのビット列でも正しい値になる型」という印で、付けると構造体の列を、そのままバイトの列として GPU へ送れる。
#[repr(C)]
pub struct Instance {
    pub center: [f32; 3],
    /// 形状の番号。同じ断面と長さの部材は同じ番号になり、三角形を1組だけ作って使い回す。
    pub shape: u32,
    /// 寸法の半分（m）
    pub half: [f32; 3],
    /// 下位8bitが色の番号。それより上は下の定数の印。
    pub style: u32,
    /// 向き（四元数）
    pub rot: [f32; 4],
}

/// 選んでいる部材と、カーソルの下の部材の印。derive.rs の `highlight` が `Instance::style` に付け、シェーダーが、選んだ部材を濃い赤、カーソルの下の部材を淡い赤に塗る。
pub const SELECTED: u32 = 1 << 8;
pub const HOVERED: u32 = 1 << 9;
/// 外接直方体がそのまま正確な形状になる部材
pub const BOX: u32 = 1 << 10;
/// 壁の内側の面。シェーダーの中だけで使う。
#[allow(dead_code)]
const INNER: u32 = 1 << 11;
/// 頂点が色を持つ形。クラスタの頂点の並びが変わる。
pub const TONED: u32 = 1 << 12;
/// 外接直方体が、元の形と大きく違う部材。離れた照明や、街区ごとにまとめた建物など。
pub const LOOSE: u32 = 1 << 13;
/// 16bit目から5bitは、表示を切り替えるための分類
pub const CATEGORY_SHIFT: u32 = 16;
/// 符号ごとに隠した部材の分類番号。作図の画面では、いつもこの分類を隠す。
pub const VEILED: u32 = 31;

impl Instance {
    pub fn is_box(&self) -> bool {
        self.style & BOX != 0
    }
    /// 形ができるまでの間も、外接直方体で代用しない部材か
    pub fn is_loose(&self) -> bool {
        self.style & LOOSE != 0
    }
    pub fn category(&self) -> u32 {
        self.style >> CATEGORY_SHIFT & 31
    }
    /// 地面や舗装のように、広さに比べて薄いか
    pub fn is_flat(&self) -> bool {
        self.half[2] * 20.0 < self.half[0].max(self.half[1])
    }
    pub fn quat(&self) -> Quat {
        Quat::from_array(self.rot)
    }
    /// 軸に平行な直方体で囲んだときの、寸法の半分
    pub fn world_half(&self) -> Vec3 {
        let h = Vec3::from(self.half);
        if self.rot == [0.0, 0.0, 0.0, 1.0] {
            return h;
        }
        let m = Mat3::from_quat(self.quat());
        m.x_axis.abs() * h.x + m.y_axis.abs() * h.y + m.z_axis.abs() * h.z
    }
}

/// 視野判定で同じ組にまとめる条件。大きさ（半径1m未満か）と、一辺6mの区画で分ける。
/// 大きい部材と小さい部材を混ぜると、組の範囲が広がって隠れにくくなる。
pub fn group_key(i: &Instance) -> (bool, i32, i32, i32) {
    let cell = |v: f32| (v / 6.0).floor() as i32;
    let [x, y, z] = i.center;
    (Vec3::from(i.half).length() < 1.0, cell(z), cell(y), cell(x))
}

/// 近くにある、同じくらいの大きさの部材を最大32個まとめたもの。視野判定をまとめて行う。
#[derive(Clone, Copy, Debug)]
pub struct Group {
    pub min: Vec3,
    pub max: Vec3,
    /// 含まれる部材の半径の最大値
    pub radius: f32,
    pub first: u32,
    pub count: u32,
}

/// 1組にまとめる部材の数の上限。大きくすると判定の回数は減るが、組の範囲が広がって、画面の外や壁の裏にある部材を省きにくくなる。
const GROUP_MAX: usize = 32;

#[derive(Clone, Debug)]
pub struct Chunk {
    pub min: Vec3,
    pub max: Vec3,
    pub groups: Vec<Group>,
    first: u32,
    count: u32,
    capacity: u32,
}

/// 描画と選択に使う全部材の索引と、素材の表
pub struct Scene {
    pub instances: Vec<Instance>,
    /// instances と同じ並びの部材ID。検証用モデルでは空。
    pub ids: Vec<u32>,
    pub chunks: Vec<Chunk>,
    /// GPUへまだ送っていない範囲
    pub dirty: Vec<Range<u32>>,
    /// 内容が変わるたびに増える番号
    pub version: u32,
    /// version のうち、部材を隠すか出しただけの回数
    pub veils: u32,
    /// version のうち、時刻に合わせて部材を動かしただけの回数
    pub shifts: u32,
    /// 今の部材の位置が、何秒の時刻のものか（f32 のビット列）
    pub moment: u32,
    /// 動かしたか消した部材が、前にあった範囲：(そのときの version, 最小, 最大)
    pub vacated: VecDeque<(u32, Vec3, Vec3)>,
    /// これより前の version については、vacated が残っていない
    pub forgotten: u32,
    /// 素材の表と、それが変わるたびに増える番号
    pub looks: Vec<crate::palette::Row>,
    pub looks_version: u32,
    /// 素材に貼る画像。Row::base などの番号の順。
    pub images: Vec<std::sync::Arc<crate::asset::Texture>>,
}

impl Default for Scene {
    fn default() -> Self {
        let looks = crate::palette::Skins::default().rows;
        Scene { instances: vec![], ids: vec![], chunks: vec![], dirty: vec![], version: 0, veils: 0, shifts: 0, moment: 0, vacated: VecDeque::new(), forgotten: 0, looks, looks_version: 1, images: vec![] }
    }
}

/// vacated に残しておく範囲の数の上限
const VACATED: usize = 512;

impl Scene {
    pub fn with_capacity(n: usize) -> Self {
        Scene { instances: Vec::with_capacity(n), ..Default::default() }
    }

    /// 部材が前にあった範囲を記録する。多すぎるときは記録をやめ、隠れた部材の判定を初めからやり直させる。
    pub fn vacate(&mut self, old: Vec<(Vec3, Vec3)>) {
        self.version += 1;
        if old.len() > VACATED {
            self.vacated.clear();
            self.forgotten = self.version;
            return;
        }
        self.vacated.extend(old.into_iter().map(|(a, b)| (self.version, a, b)));
        while self.vacated.len() > VACATED {
            if let Some(v) = self.vacated.pop_front() {
                self.forgotten = v.0;
            }
        }
    }

    /// 並び順を保ったまま末尾に加える（読み込み専用のモデル用）
    pub fn push_chunk(&mut self, items: impl Iterator<Item = Instance>) {
        let first = self.instances.len();
        self.instances.extend(items);
        let count = (self.instances.len() - first) as u32;
        let (min, max, groups) = group(&self.instances[first..], first as u32);
        self.chunks.push(Chunk { min, max, groups, first: first as u32, count, capacity: count });
    }

    /// まとまり c の中身を入れ替える。c が末尾の次なら新しく作る。items は group_key の順に並べておく。
    pub fn set_chunk(&mut self, c: usize, items: Vec<(Instance, u32)>) {
        debug_assert!(items.is_sorted_by_key(|i| group_key(&i.0)));
        let count = items.len() as u32;
        if c == self.chunks.len() {
            self.chunks.push(Chunk { min: Vec3::MAX, max: Vec3::MIN, groups: vec![], first: 0, count: 0, capacity: 0 });
        }
        if self.chunks[c].capacity < count {
            // 末尾に余裕を持たせて移す。元の場所は空きになる。
            let capacity = (count * 3 / 2).max(16);
            self.chunks[c].first = self.instances.len() as u32;
            self.chunks[c].capacity = capacity;
            self.instances.resize(self.instances.len() + capacity as usize, bytemuck::Zeroable::zeroed());
            self.ids.resize(self.instances.len(), u32::MAX);
        }
        let first = self.chunks[c].first as usize;
        for (k, (i, id)) in items.into_iter().enumerate() {
            self.instances[first + k] = i;
            self.ids[first + k] = id;
        }
        let range = first..first + count as usize;
        let (min, max, groups) = group(&self.instances[range.clone()], first as u32);
        let chunk = &mut self.chunks[c];
        (chunk.min, chunk.max, chunk.groups, chunk.count) = (min, max, groups, count);
        self.dirty.push(range.start as u32..range.end as u32);
        self.version += 1;
        let used: usize = self.chunks.iter().map(|c| c.capacity as usize).sum();
        if self.instances.len() > 4096 && used * 2 < self.instances.len() {
            self.compact();
        }
    }

    /// 建物の内容が変わった回数。隠したり、時刻に合わせて動かしたりしただけなら増えない。
    pub fn edits(&self) -> u32 {
        self.version - self.veils - self.shifts
    }

    /// 部材の並びと位置の状態。動かした後に元の時刻へ戻せば、前と同じ値になる。
    pub fn state(&self) -> (u32, u32) {
        (self.version - self.shifts, self.moment)
    }

    /// まとまり c の部材を、動く前の中心 base から shift だけずらした位置に置く。並びは変えない。戻り値は、前にあった範囲。
    pub fn carry(&mut self, c: usize, base: &[Vec3], shift: Vec3) -> (Vec3, Vec3) {
        let range = self.chunk_range(c);
        debug_assert_eq!(range.len(), base.len());
        for (i, b) in self.instances[range.clone()].iter_mut().zip(base) {
            i.center = (*b + shift).into();
        }
        let chunk = &mut self.chunks[c];
        let old = (chunk.min, chunk.max);
        (chunk.min, chunk.max) = (Vec3::MAX, Vec3::MIN);
        for g in &mut chunk.groups {
            (g.min, g.max) = extent(&self.instances[g.first as usize..(g.first + g.count) as usize]);
            (chunk.min, chunk.max) = (chunk.min.min(g.min), chunk.max.max(g.max));
        }
        self.dirty.push(range.start as u32..range.end as u32);
        old
    }

    /// 空きが半分を超えたら詰め直す
    fn compact(&mut self) {
        // Rust の文法：&mut self の中の値は、そのままでは取り出せない。std::mem::take は、代わりに空の値を入れて、元の中身を受け取る。
        let (instances, ids) = (std::mem::take(&mut self.instances), std::mem::take(&mut self.ids));
        for c in &mut self.chunks {
            let old = c.first as usize;
            let shift = self.instances.len() as i64 - old as i64;
            c.first = self.instances.len() as u32;
            for g in &mut c.groups {
                g.first = (g.first as i64 + shift) as u32;
            }
            let range = old..old + c.capacity as usize;
            self.instances.extend_from_slice(&instances[range.clone()]);
            self.ids.extend_from_slice(&ids[range]);
        }
        self.dirty = vec![0..self.instances.len() as u32];
    }

    pub fn chunk_range(&self, c: usize) -> Range<usize> {
        let c = &self.chunks[c];
        c.first as usize..(c.first + c.count) as usize
    }

    /// 索引の整合性を確かめる
    #[cfg(test)]
    pub fn check(&self) {
        for (n, c) in self.chunks.iter().enumerate() {
            let mut next = c.first;
            for g in &c.groups {
                assert_eq!(g.first, next);
                assert!((1..=GROUP_MAX as u32).contains(&g.count));
                next += g.count;
                for i in &self.instances[g.first as usize..next as usize] {
                    let (p, h) = (Vec3::from(i.center), i.world_half());
                    assert!(g.min.cmple(p - h).all() && g.max.cmpge(p + h).all());
                    assert!(c.min.cmple(g.min).all() && c.max.cmpge(g.max).all());
                }
            }
            assert_eq!(next, c.first + c.count, "まとまり {n} に、どの組にも入らない部材がある");
        }
    }
}

/// 部材を囲む範囲
fn extent(items: &[Instance]) -> (Vec3, Vec3) {
    items.iter().fold((Vec3::MAX, Vec3::MIN), |(lo, hi), i| {
        let (c, h) = (Vec3::from(i.center), i.world_half());
        (lo.min(c - h), hi.max(c + h))
    })
}

/// 並べ替えた部材を、同じ区画で最大32個の組に分ける。戻り値は (全体の範囲, 組)。
fn group(items: &[Instance], first: u32) -> (Vec3, Vec3, Vec<Group>) {
    let (mut min, mut max, mut at) = (Vec3::MAX, Vec3::MIN, first);
    let mut groups = vec![];
    // Rust の文法：chunk_by は、隣り合う値が条件を満たす間を1つの組にする。離れた所にある同じ値はまとまらないので、先に並べ替えておく必要がある。
    for same in items.chunk_by(|a, b| group_key(a) == group_key(b)) {
        for part in same.chunks(GROUP_MAX) {
            let (lo, hi) = extent(part);
            let radius = part.iter().map(|i| i.world_half().length()).fold(0.0, f32::max);
            let g = Group { min: lo, max: hi, radius, first: at, count: part.len() as u32 };
            min = min.min(g.min);
            max = max.max(g.max);
            at += part.len() as u32;
            groups.push(g);
        }
    }
    groups.shrink_to_fit();
    (min, max, groups)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(n: u32) -> (Instance, u32) {
        let f = n as f32;
        let i = Instance {
            center: [f * 1.7 % 40.0, f * 3.1 % 30.0, f % 9.0],
            shape: n,
            half: [0.2 + f % 3.0, 0.2, 0.3],
            style: BOX,
            rot: Quat::from_rotation_z(f).to_array(),
        };
        (i, n)
    }

    #[test]
    fn chunks_survive_repeated_edits_and_compaction() {
        let mut s = Scene::default();
        let mut expect: Vec<Vec<u32>> = vec![vec![]; 12];
        for step in 0..600u32 {
            let c = (step * 7 % 12) as usize;
            let n = step * 13 % 400;
            expect[c.min(s.chunks.len())] = (0..n).map(|k| step * 1000 + k).collect();
            let c = c.min(s.chunks.len());
            let mut items: Vec<_> = expect[c].iter().map(|n| item(*n)).collect();
            items.sort_by_key(|i| group_key(&i.0));
            s.set_chunk(c, items);
        }
        s.check();
        for c in 0..s.chunks.len() {
            let mut got = s.ids[s.chunk_range(c)].to_vec();
            got.sort();
            assert_eq!(got, expect[c]);
            for k in s.chunk_range(c) {
                assert_eq!(s.instances[k].shape, s.ids[k], "部材とIDの対応がずれた");
            }
        }
        assert!(s.instances.len() < 20_000, "空きが増え続けている: {}", s.instances.len());
    }
}
