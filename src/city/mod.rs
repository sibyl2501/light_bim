//! 実在する街並みを、公開されている3D都市モデル、標高、地図のデータから組み立てる。
//!
//! - deck.rs：歩行者デッキ、高架、階段、柱だけの屋根
//! - gml.rs：CityGML（PLATEAU）の建物と道路
//! - osm.rs：OpenStreetMap の建物、樹木、道路、線路
//! - roads.rs：道路の中心線と車線の数から作る、車道、歩道、路面の線、車
//! - frame.rs：建物の躯体（柱、梁、床、コア、吹き抜け、エスカレーターの位置）
//! - plan.rs：階の用途と、1区画の中の家具、間仕切り、照明の設計
//! - interior.rs：区画への割り付けと、内装の部材
//! - plaza.rs：ガラス屋根の吹き抜け（ナレッジプラザ）
//! - program.rs：建物ごとの階の用途
//! - tower.rs：主要な建物の、1棟ずつのファイルと図面
//! - night.rs：夜の照明
//! - land.rs：標高データと、地面、道路
//! - landmark.rs：図面と写真を参照した建物の、部分ごとの外観と、箱では表せない形
//! - shell.rs：建物の外形と窓割り
//! - site.rs：仕上げの指定、部材の配置、視点の共通の処理
//! - soup.rs：面から三角形の立体を作る
//! - station.rs：大阪駅の大屋根、時空の広場、ホームの上屋、大屋根に面した壁
//! - street.rs：街路樹、街灯、白線、人、車
//! - kasumigaseki.rs：霞が関の範囲、建物ごとの外観、視点
//! - classic.rs：中之島の歴史的建築（中央公会堂、図書館、日本銀行旧館）
//! - river.rs：川の水面、護岸、橋、川の上の高速道路
//! - nakanoshima.rs：淀屋橋と中之島の範囲、建物ごとの外観、公園、船、視点
//! - osaka.rs：梅田、中之島、その間の街をつないだ街並み
//! - far.rs：細かく作る範囲の外の街
//! - source.rs：元のデータの読み込み
//! - umeda.rs：梅田の範囲、建物ごとの外観、デッキと高架、視点
//! - canopy.rs、train.rs、wheel.rs：梅田の、公園の大屋根、電車、観覧車
//! - common.rs：どの街並みでも同じ処理（建物の照合と組分け、地面、歩道の人と照明）
//!
//! 元のデータはリポジトリに入れない。入手元と使い方は docs/verification-22.md にある。

mod blocks;
mod bridge;
mod canopy;
mod classic;
mod common;
mod deck;
mod far;
mod frame;
mod geofront;
mod gml;
mod hills;
mod interior;
mod kasumigaseki;
mod land;
mod landmark;
mod lift;
mod mono;
mod nakanoshima;
mod night;
mod osaka;
mod osm;
mod overpass;
mod plan;
mod plaza;
mod program;
mod river;
mod roads;
mod shell;
mod site;
mod soup;
mod source;
mod spire;
mod station;
mod street;
mod suburb;
mod terrain;
mod tokyo3;
mod tower;
mod train;
mod umeda;
mod urban_demo;
mod viaduct;
mod wheel;
mod wires;

pub use kasumigaseki::command as kasumigaseki;
pub use nakanoshima::command as nakanoshima;
pub use osaka::command as osaka;
pub use tokyo3::command as tokyo3;
pub use umeda::command as umeda;
pub use urban_demo::create as urban_demo;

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
