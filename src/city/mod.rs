//! 実在する街並みを、公開されている3D都市モデル、標高、地図のデータから組み立てる。
//!
//! - gml.rs：CityGML（PLATEAU）の建物と道路
//! - osm.rs：OpenStreetMap の建物と樹木
//! - land.rs：標高データと、地面、道路
//! - shell.rs：建物の外形と窓割り
//! - soup.rs：面から三角形の立体を作る
//! - street.rs：街路樹、街灯、白線、人、車
//! - kasumigaseki.rs：霞が関の範囲、建物ごとの外観、視点
//!
//! 元のデータはリポジトリに入れない。入手元と使い方は docs/verification-22.md にある。

mod gml;
mod kasumigaseki;
mod land;
mod osm;
mod shell;
mod soup;
mod street;
mod urban_demo;

pub use kasumigaseki::command;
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
