//! 検証用の建物群を自動生成する。1棟は最大40階、1階あたり約520部材。
//!
//! 後半は、作った建物群を保存するファイル（SQLite）の読み書き。部材の属性と形状のパラメータはファイルにだけ置き、
//! メモリには索引（Instance）と階ごとの範囲（Chunk）だけを読み込む。

use crate::geometry::Kind;
use crate::scene::{BOX, Instance, Scene};
use anyhow::{Context, Result, ensure};
use glam::{Quat, Vec3};
use rusqlite::{Connection, OpenFlags, params};
use std::collections::HashMap;
use std::path::Path;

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

    /// 部材を1つ加える。同じ寸法の形状があれば共有し、なければ新しい番号を付ける。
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
        f.elements.push(Instance { center: at.into(), half, shape: id, style: kind as u32 | if kind.is_box() { BOX } else { 0 }, rot: Quat::from_rotation_z(yaw).to_array() });
    }
}

impl Iterator for Generator {
    type Item = Floor;

    /// 1階分の部材を作る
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
        f.elements.sort_by_key(crate::scene::group_key);
        self.left -= f.elements.len();
        Some(f)
    }
}

pub fn building_origin(b: u32) -> Vec3 {
    PITCH * Vec3::new((b % COLUMNS) as f32, (b / COLUMNS) as f32, 0.0)
}

// ---- ファイルの読み書き ----

/// elements 部材の建物群を作って保存する。unique_percent は、ほかと形を共有しない部材の割合（%）。
pub fn create(path: &Path, elements: usize, unique_percent: u32) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // 途中で中断しても壊れたファイルを残さないよう、別名で作ってから置き換える
    let tmp = path.with_extension("tmp");
    let _ = std::fs::remove_file(&tmp);
    let mut db = Connection::open(&tmp)?;
    db.execute_batch(
        "PRAGMA journal_mode = OFF;
         PRAGMA synchronous = OFF;
         CREATE TABLE elements (
           id INTEGER PRIMARY KEY, chunk INTEGER NOT NULL, kind INTEGER NOT NULL,
           shape INTEGER NOT NULL, x REAL, y REAL, z REAL, yaw REAL,
           name TEXT NOT NULL, props TEXT NOT NULL);
         CREATE TABLE shapes (id INTEGER PRIMARY KEY, kind INTEGER NOT NULL, params BLOB NOT NULL);
         -- instances は elements と shapes から作り直せるキャッシュ。起動を速くするために持つ。
         CREATE TABLE chunks (
           id INTEGER PRIMARY KEY, building INTEGER NOT NULL, level INTEGER NOT NULL,
           instances BLOB NOT NULL);",
    )?;
    let tx = db.transaction()?;
    {
        let mut el = tx.prepare("INSERT INTO elements VALUES (?,?,?,?,?,?,?,?,?,?)")?;
        let mut sh = tx.prepare("INSERT INTO shapes VALUES (?,?,?)")?;
        let mut ch = tx.prepare("INSERT INTO chunks VALUES (?,?,?,?)")?;
        let (mut id, mut shape) = (0i64, 0i64);
        for (c, Floor { building, level, elements, new_shapes }) in
            Generator::new(elements, unique_percent).enumerate()
        {
            for s in &new_shapes {
                sh.execute(params![shape, s.kind as u8, bytemuck::cast_slice::<f32, u8>(&s.params)])?;
                shape += 1;
            }
            for e in &elements {
                let k = Kind::from_u8(e.style as u8).unwrap_or(Kind::Column);
                let name = format!("{}-{id:07}", k.label());
                let props = format!(
                    r#"{{"棟":{building},"階":{level},"仕様":"{}標準仕様","耐火":"1時間","製造":"見本製作所","単価":{},"備考":"自動生成した検証用データ"}}"#,
                    k.label(), 1000 + id % 9000
                );
                let [x, y, z] = e.center;
                el.execute(params![id, c as i64, k as u8, e.shape, x, y, z, e.rot[2].atan2(e.rot[3]) * 2.0, name, props])?;
                id += 1;
            }
            ch.execute(params![c as i64, building, level, bytemuck::cast_slice::<Instance, u8>(&elements)])?;
        }
    }
    tx.commit()?;
    db.close().map_err(|e| e.1)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// 読み取り専用で開く。SQLiteのページキャッシュは1接続あたり cache_mb まで。
pub fn open(path: &Path, cache_mb: u32) -> Result<Connection> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .with_context(|| format!("{} を開けない（先に generate を実行する）", path.display()))?;
    db.pragma_update(None, "cache_size", -(cache_mb as i64 * 1024))?;
    Ok(db)
}

pub fn load_index(db: &Connection) -> Result<Scene> {
    let bytes: i64 = db.query_row("SELECT SUM(LENGTH(instances)) FROM chunks", [], |r| r.get(0))?;
    let mut scene = Scene::with_capacity(bytes as usize / size_of::<Instance>());
    let mut q = db.prepare("SELECT instances FROM chunks ORDER BY id")?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        let blob = r.get_ref(0)?.as_blob()?;
        ensure!(blob.len() % size_of::<Instance>() == 0, "chunks.instances の長さが不正");
        scene.push_chunk(blob.chunks_exact(size_of::<Instance>()).map(bytemuck::pod_read_unaligned::<Instance>));
    }
    Ok(scene)
}

pub fn count_shapes(db: &Connection) -> Result<u32> {
    Ok(db.query_row("SELECT COUNT(*) FROM shapes", [], |r| r.get(0))?)
}

/// 形状を作るスレッドに渡す読み込み関数
pub fn shape_source(path: &Path) -> Result<crate::pool::Source> {
    let db = open(path, 8)?;
    Ok(Box::new(move |id| load_shape(&db, id)))
}

pub fn load_shape(db: &Connection, id: u32) -> Result<Shape> {
    let mut q = db.prepare_cached("SELECT kind, params FROM shapes WHERE id = ?")?;
    Ok(q.query_row([id], |r| {
        let kind = Kind::from_u8(r.get(0)?).unwrap_or(Kind::Column);
        let params = r.get_ref(1)?.as_blob()?.chunks_exact(4).map(bytemuck::pod_read_unaligned).collect();
        Ok(Shape { kind, params })
    })?)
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

    #[test]
    fn saved_model_matches_generated_model() {
        let path = std::env::temp_dir().join(format!("light-bim-test-{}.db", std::process::id()));
        create(&path, 3000, 20).unwrap();
        let db = open(&path, 1).unwrap();
        let index = load_index(&db).unwrap();
        let floors: Vec<_> = Generator::new(3000, 20).collect();
        let expect: Vec<_> = floors.iter().flat_map(|f| f.elements.clone()).collect();
        assert_eq!(index.instances, expect);
        index.check();

        // 索引のキャッシュが、元データの elements 表と一致すること
        let mut q = db.prepare("SELECT kind, shape, x, y, z FROM elements ORDER BY id").unwrap();
        let rows = q.query_map([], |r| {
            Ok((r.get::<_, u8>(0)?, r.get::<_, u32>(1)?, [r.get::<_, f32>(2)?, r.get(3)?, r.get(4)?]))
        });
        for (row, i) in rows.unwrap().zip(&index.instances) {
            assert_eq!(row.unwrap(), (i.style as u8, i.shape, i.center));
        }

        // 形状IDから、索引に書いた寸法と同じパラメータを引けること
        for i in index.instances.iter().step_by(37) {
            let s = load_shape(&db, i.shape).unwrap();
            assert_eq!(s.kind as u8, i.style as u8);
            assert_eq!([s.params[0] / 2.0, s.params[1] / 2.0, s.params[2] / 2.0], i.half);
        }
        drop(q);
        drop(db);
        std::fs::remove_file(path).unwrap();
    }
}
