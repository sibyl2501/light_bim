//! 街並みを、公開されている3D都市モデル、標高、地図のデータから組み立てる。架空の都市は、地形だけに標高データを使う。
//!
//! ファイルは役割ごとのフォルダに分けてある。
//! - load/：元のデータの読み込み。gml.rs 3D都市モデル、osm.rs OpenStreetMap、land.rs 標高と道路、source.rs 読み込みの手順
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

// どのフォルダにあっても、crate::city::soup のように短く書けるようにする
use load::{gml, land, osm, source};
use road::{bridge, deck, overpass, river, roads, street, train, viaduct};
use building::{canopy, classic, frame, landmark, shell, small, station, tower, wheel, window};
use roof::{garden, gear, photo, rooftop};
use inside::{interior, plan, plaza, program};
use fiction::{blocks, geofront, hills, lift, mono, spire, suburb, terrain, wires};
use town::{common, far, nakanoshima, tokyo3, umeda};

pub use town::kasumigaseki::command as kasumigaseki;
pub use town::nakanoshima::command as nakanoshima;
pub use town::osaka::command as osaka;
pub use town::tokyo3::command as tokyo3;
pub use town::umeda::command as umeda;
pub use town::urban_demo::create as urban_demo;

use glam::DVec2;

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
