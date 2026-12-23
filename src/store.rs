//! 元データの保存先（SQLite）。部材の属性と形状のパラメータはここにだけ置き、
//! メモリには索引（Instance）と階ごとの範囲（Chunk）だけを読み込む。

use crate::geometry::Kind;
use crate::model::{Floor, Generator, Instance, Shape};
use anyhow::{Context, Result, ensure};
use glam::Vec3;
use rusqlite::{Connection, OpenFlags, params};
use std::path::Path;

/// 建物1階分。視野判定と読み込みの単位。
#[derive(Clone, Copy, Debug)]
pub struct Chunk {
    pub min: Vec3,
    pub max: Vec3,
    pub first: u32,
    pub count: u32,
}

pub struct Index {
    pub instances: Vec<Instance>,
    pub chunks: Vec<Chunk>,
    pub shapes: u32,
}

/// yaw だけ回転した外接直方体を、さらに軸に平行な直方体で囲む
pub fn world_half(i: &Instance) -> Vec3 {
    let (s, c) = (i.yaw.sin().abs(), i.yaw.cos().abs());
    let [x, y, z] = i.half;
    Vec3::new(c * x + s * y, s * x + c * y, z)
}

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
                let k = e.kind();
                let name = format!("{}-{id:07}", k.label());
                let props = format!(
                    r#"{{"棟":{building},"階":{level},"仕様":"{}標準仕様","耐火":"1時間","製造":"見本製作所","単価":{},"備考":"自動生成した検証用データ"}}"#,
                    k.label(), 1000 + id % 9000
                );
                let [x, y, z] = e.center;
                el.execute(params![id, c as i64, k as u8, e.shape(), x, y, z, e.yaw, name, props])?;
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

pub fn load_index(db: &Connection) -> Result<Index> {
    let bytes: i64 = db.query_row("SELECT SUM(LENGTH(instances)) FROM chunks", [], |r| r.get(0))?;
    let shapes = db.query_row("SELECT COUNT(*) FROM shapes", [], |r| r.get(0))?;
    let mut instances = Vec::with_capacity(bytes as usize / size_of::<Instance>());
    let mut chunks = vec![];
    let mut q = db.prepare("SELECT instances FROM chunks ORDER BY id")?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        let blob = r.get_ref(0)?.as_blob()?;
        ensure!(blob.len() % size_of::<Instance>() == 0, "chunks.instances の長さが不正");
        let first = instances.len();
        instances.extend(blob.chunks_exact(size_of::<Instance>()).map(bytemuck::pod_read_unaligned::<Instance>));
        let (mut min, mut max) = (Vec3::MAX, Vec3::MIN);
        for i in &instances[first..] {
            let (c, h) = (Vec3::from(i.center), world_half(i));
            min = min.min(c - h);
            max = max.max(c + h);
        }
        chunks.push(Chunk { min, max, first: first as u32, count: (instances.len() - first) as u32 });
    }
    Ok(Index { instances, chunks, shapes })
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
    fn saved_model_matches_generated_model() {
        let path = std::env::temp_dir().join(format!("light-bim-test-{}.db", std::process::id()));
        create(&path, 3000, 20).unwrap();
        let db = open(&path, 1).unwrap();
        let index = load_index(&db).unwrap();
        let floors: Vec<_> = Generator::new(3000, 20).collect();
        let expect: Vec<_> = floors.iter().flat_map(|f| f.elements.clone()).collect();
        assert_eq!(index.instances, expect);
        assert_eq!(index.chunks.iter().map(|c| c.count).sum::<u32>(), 3000);

        // 索引のキャッシュが、元データの elements 表と一致すること
        let mut q = db.prepare("SELECT kind, shape, x, y, z FROM elements ORDER BY id").unwrap();
        let rows = q.query_map([], |r| {
            Ok((r.get::<_, u8>(0)?, r.get::<_, u32>(1)?, [r.get::<_, f32>(2)?, r.get(3)?, r.get(4)?]))
        });
        for (row, i) in rows.unwrap().zip(&index.instances) {
            assert_eq!(row.unwrap(), (i.kind() as u8, i.shape(), i.center));
        }

        // 形状IDから、索引に書いた寸法と同じパラメータを引けること
        for i in index.instances.iter().step_by(37) {
            let s = load_shape(&db, i.shape()).unwrap();
            assert_eq!(s.kind, i.kind());
            assert_eq!([s.params[0] / 2.0, s.params[1] / 2.0, s.params[2] / 2.0], i.half);
        }
        drop(q);
        drop(db);
        std::fs::remove_file(path).unwrap();
    }
}
