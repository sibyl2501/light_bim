//! 1つの街並みの元のデータ（3D都市モデル、標高、地図）を、フォルダからまとめて読む。

use crate::aerial::Roofs;
use crate::land::{self, Dem};
use crate::{Frame, gml, osm};
use anyhow::{Context, Result, ensure};
use rayon::prelude::*;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

/// 街を作る元のデータ：3D都市モデル、地図、空中写真、標高タイルの場所
pub struct Source {
    pub frame: Frame,
    pub city: gml::Model,
    pub map: osm::Map,
    /// 建物ごとの屋上の色
    pub roofs: Roofs,
    tiles: Vec<(u32, u32, PathBuf)>,
}

impl Source {
    /// dirs のフォルダにあるデータを合わせて読む。同じ名前のファイルと、地図の同じ要素は、1回だけ使う。
    pub fn load(dirs: &[&Path], frame: Frame) -> Result<Source> {
        let time = std::time::Instant::now();
        let mut files: Vec<PathBuf> = vec![];
        let mut tiles = BTreeMap::new();
        for dir in dirs {
            let mut list = std::fs::read_dir(dir).with_context(|| format!("{} を開けない", dir.display()))?.collect::<std::io::Result<Vec<_>>>()?.into_iter().map(|f| f.path()).collect::<Vec<_>>();
            list.sort();
            for p in list {
                if files.iter().all(|f| f.file_name() != p.file_name()) {
                    files.push(p);
                }
            }
            tiles.extend(land::tiles(dir, land::FINE)?.into_iter().map(|(x, y, p)| ((x, y), p)));
        }
        let named = |p: &Path, end: &str| p.to_string_lossy().ends_with(end);
        let models = files.par_iter().filter(|p| named(p, ".gml") || named(p, ".gml.gz")).map(|p| gml::load(p, &frame).with_context(|| format!("{} を読めない", p.display()))).collect::<Result<Vec<_>>>()?;
        let mut city = gml::Model::default();
        for m in models {
            city.buildings.extend(m.buildings);
            city.lots.extend(m.lots);
        }
        let (mut map, mut seen) = (osm::Map::default(), HashSet::new());
        for p in files.iter().filter(|p| named(p, ".json")) {
            let m = osm::parse_new(&std::fs::read_to_string(p)?, &frame, &mut seen).with_context(|| format!("{} を読めない", p.display()))?;
            map.buildings.extend(m.buildings);
            map.trees.extend(m.trees);
            map.ways.extend(m.ways);
        }
        let place = dirs.iter().map(|d| d.display().to_string()).collect::<Vec<_>>().join("、");
        ensure!(!city.buildings.is_empty() && !map.ways.is_empty(), "{place} に、建物の CityGML か OpenStreetMap の JSON がない");
        println!("読み込み {:.1}秒  建物 {}（PLATEAU）{}（OpenStreetMap）  道路の輪郭 {}  樹木 {}", time.elapsed().as_secs_f32(), city.buildings.len(), map.buildings.len(), city.lots.len(), map.trees.len());
        let photos: Vec<PathBuf> = files.iter().filter(|p| named(p, ".jpg")).cloned().collect();
        let roofs = Roofs::load(frame, &photos, &city.buildings)?;
        Ok(Source { frame, city, map, roofs, tiles: tiles.into_iter().map(|((x, y), p)| (x, y, p)).collect() })
    }

    pub fn dem(&self) -> Result<Dem> {
        Dem::load(self.frame, land::FINE, &self.tiles)
    }
}
