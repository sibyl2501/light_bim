//! 検証用の建物群を自動生成する。1棟は最大40階、1階あたり約520部材。

use crate::geometry::Kind;
use glam::Vec3;
use std::collections::HashMap;

/// 常にメモリへ置く部材の索引。1部材32バイトで、GPUにも同じ並びで送る。
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct Instance {
    pub center: [f32; 3],
    pub yaw: f32,
    pub half: [f32; 3],
    /// 上位4bitが部材の種類、下位28bitが形状ID
    pub tag: u32,
}

impl Instance {
    pub fn kind(&self) -> Kind {
        Kind::from_u8((self.tag >> 28) as u8).unwrap_or(Kind::Column)
    }
    pub fn shape(&self) -> u32 {
        self.tag & 0x0fff_ffff
    }
    /// 視野判定で同じ組にまとめる条件。大きさ（半径1m未満か）と、一辺6mの区画で分ける。
    /// 大きい部材と小さい部材を混ぜると、組の範囲が広がって隠れにくくなる。
    pub fn group_key(&self) -> (bool, i32, i32, i32) {
        let cell = |v: f32| (v / 6.0).floor() as i32;
        let [x, y, z] = self.center;
        (Vec3::from(self.half).length() < 1.0, cell(z), cell(y), cell(x))
    }
}

pub struct Shape {
    pub kind: Kind,
    pub params: Vec<f32>,
}

pub struct Floor {
    pub building: u32,
    pub level: u32,
    pub elements: Vec<Instance>,
    /// この階で初めて使う形状。IDは生成順の連番。
    pub new_shapes: Vec<Shape>,
}

pub const LEVELS: u32 = 40;
pub const LEVEL_HEIGHT: f32 = 3.6;
pub const BAYS: u32 = 8;
pub const BAY: f32 = 6.0;
pub const DEPTH: f32 = 14.4;
pub const PITCH: Vec3 = Vec3::new(70.0, 40.0, 0.0);
/// 敷地の東西方向に並べる棟数
pub const COLUMNS: u32 = 7;

pub struct Generator {
    rng: u64,
    unique_percent: u32,
    left: usize,
    floor: u32,
    ids: HashMap<(Kind, Vec<u32>), u32>,
}

impl Generator {
    pub fn new(elements: usize, unique_percent: u32) -> Self {
        Generator { rng: 0x9E37_79B9_7F4A_7C15, unique_percent, left: elements, floor: 0, ids: HashMap::new() }
    }

    fn rand(&mut self) -> u64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        self.rng
    }

    fn put(&mut self, f: &mut Floor, kind: Kind, at: Vec3, yaw: f32, mut params: Vec<f32>) {
        if !kind.is_box() && self.rand() % 100 < self.unique_percent as u64 {
            // 長さと高さを最大4%縮め、他と共有できない固有の形状にする
            let r = self.rand();
            params[0] *= 1.0 - (r % 4096) as f32 * 1e-5;
            params[2] *= 1.0 - (r >> 12 & 4095) as f32 * 1e-5;
        }
        let key = (kind, params.iter().map(|v| v.to_bits()).collect());
        let next = self.ids.len() as u32;
        let half = [params[0] / 2.0, params[1] / 2.0, params[2] / 2.0];
        let id = *self.ids.entry(key).or_insert_with(|| {
            f.new_shapes.push(Shape { kind, params });
            next
        });
        f.elements.push(Instance { center: at.into(), yaw, half, tag: (kind as u32) << 28 | id });
    }
}

impl Iterator for Generator {
    type Item = Floor;

    fn next(&mut self) -> Option<Floor> {
        if self.left == 0 {
            return None;
        }
        let (building, level) = (self.floor / LEVELS, self.floor % LEVELS);
        self.floor += 1;
        let mut f = Floor { building, level, elements: Vec::with_capacity(560), new_shapes: vec![] };
        let o = building_origin(building) + Vec3::Z * (level as f32 * LEVEL_HEIGHT);
        let width = BAY * BAYS as f32;
        let quarter = std::f32::consts::FRAC_PI_2;
        let at = |x: f32, y: f32, z: f32| o + Vec3::new(x, y, z);

        let shaft = vec![width, DEPTH, 0.2, 1.0, 6.2, 4.0, 2.0];
        self.put(&mut f, Kind::Slab, at(width / 2.0, DEPTH / 2.0, 0.1), 0.0, shaft);
        for i in 0..=BAYS {
            let x = i as f32 * BAY;
            for y in [0.3, 6.0, DEPTH - 0.3] {
                self.put(&mut f, Kind::Column, at(x, y, 1.9), 0.0, vec![0.5, 0.5, 3.4]);
            }
            self.put(&mut f, Kind::Beam, at(x, 3.0, 3.4), quarter, vec![5.4, 0.2, 0.4, 0.008, 0.013]);
            self.put(&mut f, Kind::Beam, at(x, 11.4, 3.4), quarter, vec![5.4, 0.2, 0.4, 0.008, 0.013]);
        }
        for y in [6.05, 8.35] {
            self.put(&mut f, Kind::Railing, at(3.0, y, 0.75), 0.0, vec![4.0, 0.05, 1.1]);
        }
        for i in 0..BAYS {
            let x = i as f32 * BAY;
            // 廊下（y = 6.0〜8.4）を挟んで南北に部屋を置く
            for (facade, corridor, dir) in [(0.1, 6.0, 1.0f32), (DEPTH - 0.1, 8.4, -1.0)] {
                let mid = x + BAY / 2.0;
                self.put(&mut f, Kind::Wall, at(mid, facade, 1.9), 0.0,
                    vec![BAY, 0.2, 3.4, 1.0, 0.9, 4.0, 1.6]);
                self.put(&mut f, Kind::Window, at(mid, facade, 1.9), 0.0, vec![4.0, 0.1, 1.6, 4.0]);
                self.put(&mut f, Kind::Wall, at(mid, corridor, 1.7), 0.0,
                    vec![BAY, 0.12, 3.0, 4.6, 0.0, 0.9, 2.1]);
                self.put(&mut f, Kind::Door, at(x + 5.05, corridor, 1.25), 0.0, vec![0.9, 0.2, 2.1]);
                let room = (facade + corridor) / 2.0;
                self.put(&mut f, Kind::Wall, at(x + 0.05, room, 1.7), quarter, vec![5.6, 0.1, 3.0]);
                for (dx, dy) in [(1.2, 1.4), (3.0, 1.4), (1.2, 3.4), (3.0, 3.4)] {
                    let y = facade + dir * dy;
                    self.put(&mut f, Kind::Desk, at(x + dx, y, 0.56), 0.0, vec![1.4, 0.7, 0.72]);
                    self.put(&mut f, Kind::Chair, at(x + dx, y + 0.6, 0.65), 0.0, vec![0.5, 0.5, 0.9]);
                }
                for k in 0..6 {
                    let (dx, dy) = (1.0 + (k % 3) as f32 * 1.8, 1.6 + (k / 3) as f32 * 2.2);
                    let y = facade + dir * dy;
                    self.put(&mut f, Kind::Light, at(x + dx, y, 3.1), 0.0, vec![1.2, 0.3, 0.08]);
                }
                for k in 0..4 {
                    let (dx, dy) = (1.5 + (k % 2) as f32 * 3.0, 1.2 + (k / 2) as f32 * 2.6);
                    let y = facade + dir * dy;
                    self.put(&mut f, Kind::Sprinkler, at(x + dx, y, 3.05), 0.0, vec![0.06, 0.06, 0.08]);
                }
                self.put(&mut f, Kind::Basin, at(x + 5.4, facade + dir * 0.6, 0.6), 0.0, vec![0.5, 0.5, 0.8]);
                for k in 0..3 {
                    let px = x + 5.85 - k as f32 * 0.15;
                    self.put(&mut f, Kind::Pipe, at(px, facade + dir * 0.2, 1.9), 0.0, vec![0.1, 0.1, 3.4]);
                }
            }
        }
        f.elements.truncate(self.left);
        f.elements.sort_by_key(Instance::group_key);
        self.left -= f.elements.len();
        Some(f)
    }
}

pub fn building_origin(b: u32) -> Vec3 {
    PITCH * Vec3::new((b % COLUMNS) as f32, (b / COLUMNS) as f32, 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_exact_count_and_is_reproducible() {
        let run = || Generator::new(5000, 5).flat_map(|f| f.elements).collect::<Vec<_>>();
        let a = run();
        assert_eq!(a.len(), 5000);
        assert_eq!(a, run());
    }

    #[test]
    fn unique_percent_controls_number_of_shapes() {
        let shapes = |u| Generator::new(50_000, u).map(|f| f.new_shapes.len()).sum::<usize>();
        assert!(shapes(0) < 20);
        // 直方体の部材（約25%）を除いた残りに対して割合が掛かる
        let n = shapes(30);
        assert!((9_000..13_000).contains(&n), "{n}");
    }
}
