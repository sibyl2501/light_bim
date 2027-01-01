//! 街並みを組み立てるコマンド（light-bim-city）。light-bim の建物ファイルを作るだけで、画面は持たない。
//!
//! 街並みを、公開されている3D都市モデル、標高、地図のデータから組み立てる。架空の都市は、地形だけに標高データを使う。
//!
//! ファイルは役割ごとのフォルダに分けてある。
//! - load/：元のデータの読み込み。gml.rs 3D都市モデル、osm.rs OpenStreetMap、land.rs 標高と道路、aerial.rs 空中写真の屋上の色、source.rs 読み込みの手順
//! - road/：道路、川、鉄道。roads.rs 車道と歩道、street.rs 街路樹、白線、人、車、deck.rs 歩行者デッキと高架、overpass.rs 歩道橋、
//!   viaduct.rs 高速道路、bridge.rs 川を渡る橋、river.rs 水面と護岸、train.rs 電車
//! - building/：建物の外観と躯体。shell.rs 外形と窓割り、frame.rs 躯体、landmark.rs 図面と写真を参照した建物、small.rs 小さいビル、
//!   window.rs 小さいビルの窓、classic.rs 歴史的建築、station.rs 大阪駅、canopy.rs 公園の大屋根、wheel.rs 観覧車、
//!   tower.rs 主要な建物の、1棟ずつのファイルと図面
//! - roof/：屋上。rooftop.rs 主な建物の塔屋と設備、gear.rs どの建物の屋上にも置く物、garden.rs 屋上の広場、
//!   photo.rs 空中写真から読み取った配置
//! - inside/：建物の内部。program.rs 階ごとの用途、plan.rs 1区画の設計、interior.rs 割り付けと内装の部材、
//!   plaza.rs ガラス屋根の吹き抜け（ナレッジプラザ）
//! - town/：街ごとの組み立てと視点。common.rs どの街でも同じ処理、far.rs 細かく作る範囲の外の街、kasumigaseki.rs、umeda.rs、
//!   nakanoshima.rs、osaka.rs 梅田、中之島、その間をつないだ街並み、tokyo3.rs 架空の都市、urban_demo.rs 部品を並べた街区
//! - fiction/：架空の都市だけで使う物。terrain.rs と hills.rs 地形、suburb.rs 低層の街、blocks.rs 動かない建物、spire.rs 塔、
//!   lift.rs 昇降する建物の縦穴、geofront.rs 地下の空洞、mono.rs モノレール、wires.rs 電柱と鉄塔
//!
//! どのフォルダからも使う処理は、ここに置いた3つのファイルにある。
//! - site.rs：仕上げの指定、部材の配置、視点の共通の処理
//! - soup.rs：面から三角形の立体を作る
//! - night.rs：夜の照明
//!
//! 元のデータはリポジトリに入れない。大阪と箱根の分は scripts/sources.sh で取得する。入手元と利用条件は docs/verification/22.md と docs/verification/36.md にある。

mod building;
mod fiction;
mod inside;
mod load;
mod night;
mod road;
mod roof;
mod site;
mod soup;
mod town;

// どのフォルダにあっても、crate::soup のように短く書けるようにする
use load::{aerial, gml, land, osm, source};
use road::{bridge, deck, overpass, river, roads, street, train, viaduct};
use building::{canopy, classic, frame, landmark, shell, small, station, tower, wheel, window};
use roof::{garden, gear, photo, rooftop};
use inside::{interior, plan, plaza, program};
use fiction::{blocks, geofront, hills, lift, mono, spire, suburb, terrain, wires};
use town::{common, far, nakanoshima, tokyo3, umeda};

use anyhow::{Context, Result, bail};
use glam::DVec2;
use light_bim::Args;
use std::path::{Path, PathBuf};

const USAGE: &str = "使い方: light-bim-city コマンド [設定]
  kasumigaseki  公開データから霞が関の街並みを組み立てる  --dir <元のデータのフォルダ>  --out target/kasumigaseki.lbim
  umeda         公開データから梅田の街並みを組み立てる  --dir <元のデータのフォルダ>  --out target/umeda.lbim
  nakanoshima   公開データから淀屋橋と中之島の街並みを組み立てる  --dir <元のデータのフォルダ>  --out target/nakanoshima.lbim
  osaka         公開データから梅田、中之島、その間のつながった街並みを組み立てる  --umeda <梅田のデータのフォルダ>  --nakanoshima <中之島のデータのフォルダ>  --roads <範囲の外の道路のデータのフォルダ（なくてもよい）>  --photo <空中写真のフォルダ（なければ、屋上は1色）>  --out target/osaka.lbim
  tokyo3        箱根の地形の上に、ビルが地下へ下がる架空の街（第3新東京市）を作る  --dir <標高タイルのフォルダ>  --out target/tokyo3.lbim
  urban-demo    道路と水辺の部品を並べた架空の街区を作る  --out target/urban.lbim";

/// コマンドの入り口。1つ目の引数で街を選ぶ。
fn main() -> Result<()> {
    let args = Args(std::env::args().skip(1).collect());
    let out = |default: &str| PathBuf::from(args.text("--out").unwrap_or(default));
    let folder = |name: &str| args.text(name).map(PathBuf::from).with_context(|| format!("{name} で、元のデータを入れたフォルダを指定する"));
    match args.0.first().map(String::as_str) {
        Some("urban-demo") => town::urban_demo::create(&out("target/urban.lbim")),
        // Rust の文法：名前 @ パターン は、パターンに合ったときに、その値を名前でも使えるようにする
        Some(name @ ("kasumigaseki" | "umeda" | "nakanoshima" | "tokyo3")) => {
            let (dir, out) = (folder("--dir")?, out(&format!("target/{name}.lbim")));
            match name {
                "umeda" => umeda::command(&dir, &out, args.text("--towers"), args.0.iter().any(|a| a == "--dxf")),
                "nakanoshima" => nakanoshima::command(&dir, &out),
                "tokyo3" => tokyo3::command(&dir, &out),
                _ => town::kasumigaseki::command(&dir, &out),
            }
        }
        // 梅田と中之島は、元のデータのフォルダが別なので、2つとも指定する
        Some("osaka") => town::osaka::command(&folder("--umeda")?, &folder("--nakanoshima")?, args.text("--roads").map(Path::new), args.text("--photo").map(Path::new), &out("target/osaka.lbim")),
        _ => bail!("{USAGE}"),
    }
}

/// 試験で使う、まだないファイルの場所
#[cfg(test)]
fn temp(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("light-bim-city-{name}-{}.lbim", std::process::id()));
    for s in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{s}", p.display()));
    }
    p
}

/// 緯度と経度を、中心からの平面の位置（東が x、北が y、m）に直す。
/// 中心から1km以内なら、誤差は1cmほど。
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub lat: f64,
    pub lon: f64,
}

/// 地球の形（GRS80）の長半径と、離心率の2乗
const RADIUS: f64 = 6_378_137.0;
const E2: f64 = 0.006_694_380_022_9;

impl Frame {
    /// 南北と東西の、1ラジアンあたりの長さ
    fn scale(&self, lat: f64) -> (f64, f64) {
        let w = 1.0 - E2 * lat.to_radians().sin().powi(2);
        (RADIUS * (1.0 - E2) / w.powf(1.5), RADIUS / w.sqrt() * lat.to_radians().cos())
    }
    pub fn plane(&self, lat: f64, lon: f64) -> DVec2 {
        let d = (lon - self.lon).to_radians();
        let x = self.scale(lat).1 * d;
        // 緯線は、平面の上では少し曲がる
        let bend = x * d * lat.to_radians().sin() / 2.0;
        DVec2::new(x, self.scale((lat + self.lat) / 2.0).0 * (lat - self.lat).to_radians() + bend)
    }
    /// (緯度, 経度)
    pub fn globe(&self, p: DVec2) -> (f64, f64) {
        let lat = self.lat + (p.y / self.scale(self.lat).0).to_degrees();
        (lat, self.lon + (p.x / self.scale(lat).1).to_degrees())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plane_and_globe_are_inverse() {
        let f = Frame { lat: 35.6742, lon: 139.7512 };
        for p in [DVec2::ZERO, DVec2::new(450.0, -480.0), DVec2::new(-900.0, 700.0)] {
            let (lat, lon) = f.globe(p);
            assert!(f.plane(lat, lon).distance(p) < 0.1, "{p}");
        }
        // 緯度1分は、この緯度で約1849m
        assert!((f.plane(f.lat + 1.0 / 60.0, f.lon).y - 1849.2).abs() < 1.0);
    }
}
