//! 建物ごとの、階の用途と階の高さ。
//!
//! 名前の分かる主要な建物は、公式サイトのフロア案内と Wikipedia で調べた階ごとの用途を使う。
//! 階の高さと、1つの階の中での位置は推定。そのほかの建物は、名前と大きさから用途を決める。

use crate::city::frame::Zone;
use crate::city::plan::Use::{self, *};
use crate::city::street::pick;
use glam::DVec2;

/// 建物1棟の、階ごとの用途
pub struct Program {
    /// 建物の名前に含まれる言葉
    pub name: &'static str,
    /// 図面とファイルに付ける名前
    pub title: &'static str,
    /// 下から順に、この用途の最後の階（1階は 1）、階の高さ（m）、用途。階の高さの合計は、建物の高さに合わせて伸縮する。
    pub runs: &'static [(usize, f64, Use)],
    /// 階の一部だけ用途が違う所：始まりと終わりの階（1階は 1）、中心（m）、半径（m）、用途
    pub zones: &'static [(usize, usize, [f64; 2], f64, Use)],
}

/// 名前の一部が共通する建物は、詳しい名前を先に置く
pub const PROGRAMS: &[Program] = &[
    Program { name: "ノースゲート", title: "ノースゲートビルディング", runs: &[(1, 6.8, Shop), (9, 5.6, Shop), (10, 5.6, Food), (11, 6.5, Theater), (13, 5.2, Gym), (27, 4.5, Office), (28, 6.0, Hall)], zones: &[] },
    Program { name: "サウスゲート", title: "サウスゲートビルディング", runs: &[(1, 7.0, Depart), (9, 5.0, Depart), (14, 4.6, Shop), (16, 4.6, Food), (17, 4.0, Office), (18, 4.5, Plant), (19, 4.4, Food), (27, 3.5, Hotel)], zones: &[] },
    Program { name: "ツインタワーズ・ノース", title: "大阪梅田ツインタワーズ・ノース", runs: &[(1, 6.5, Depart), (11, 5.2, Depart), (13, 4.6, Food), (14, 5.0, Plant), (15, 7.0, Lobby), (16, 5.0, Plant), (41, 4.2, Office)], zones: &[(9, 9, [225.0, -110.0], 17.0, Hall)] },
    Program { name: "ツインタワーズ・サウス", title: "大阪梅田ツインタワーズ・サウス", runs: &[(1, 7.0, Depart), (8, 5.2, Depart), (9, 5.2, Food), (10, 5.5, Plant), (11, 6.0, Lobby), (12, 5.0, Gym), (38, 4.5, Office)], zones: &[(11, 11, [135.0, -230.0], 20.0, Hall)] },
    Program { name: "南館 ゲートタワー", title: "グラングリーン大阪 南館 ゲートタワー", runs: &[(2, 6.0, Shop), (3, 5.5, Gym), (4, 5.5, Meeting), (24, 4.4, Office), (25, 5.0, Plant), (27, 5.0, Lobby), (38, 3.9, Hotel), (39, 5.0, Plant)], zones: &[] },
    Program { name: "南館 サウスタワー", title: "グラングリーン大阪 南館 サウスタワー", runs: &[(1, 6.0, Lobby), (2, 5.5, Food), (4, 5.5, Gym), (27, 3.7, Hotel), (28, 5.0, Plant), (39, 4.4, Office)], zones: &[] },
    Program { name: "グラングリーン大阪 北館", title: "グラングリーン大阪 北館", runs: &[(1, 6.0, Shop), (4, 4.8, Office), (5, 4.8, Meeting), (9, 4.8, Office), (25, 3.8, Hotel), (26, 6.0, Plant)], zones: &[] },
    Program { name: "南館", title: "グランフロント大阪 南館", runs: &[(1, 6.5, Shop), (6, 5.0, Shop), (8, 5.0, Food), (9, 6.0, Lobby), (38, 4.3, Office)], zones: &[] },
    Program { name: "北館", title: "グランフロント大阪 北館", runs: &[(1, 6.5, Shop), (5, 5.0, Shop), (6, 5.0, Food), (8, 5.0, Meeting), (9, 6.0, Lobby), (38, 4.3, Office)], zones: &[(4, 4, [-180.0, 350.0], 16.0, Theater), (10, 33, [-185.0, 368.0], 42.0, Hotel)] },
    Program { name: "JPタワー大阪", title: "JPタワー大阪", runs: &[(1, 6.2, Shop), (3, 5.2, Shop), (5, 5.2, Food), (6, 5.2, Arcade), (7, 7.0, Hall), (8, 5.8, Meeting), (9, 7.5, Lobby), (10, 8.0, Plant), (16, 4.3, Office), (17, 4.3, Meeting), (27, 4.3, Office), (28, 5.5, Plant), (29, 5.0, Food), (38, 3.7, Hotel), (39, 7.0, Plant)], zones: &[(5, 8, [-190.0, -285.0], 22.0, Theater)] },
    Program { name: "イノゲート", title: "イノゲート大阪", runs: &[(1, 6.8, Station), (5, 5.3, Food), (6, 5.2, Shop), (8, 5.2, Meeting), (22, 4.6, Office), (23, 6.0, Plant)], zones: &[] },
    Program { name: "ヨドバシ梅田", title: "ヨドバシ梅田タワー", runs: &[(1, 7.0, Store), (5, 5.4, Store), (7, 5.4, Shop), (8, 5.4, Food), (9, 6.5, Lobby), (11, 6.0, Plant), (35, 3.8, Hotel)], zones: &[] },
    Program { name: "阪急グランドビル", title: "阪急グランドビル", runs: &[(2, 5.0, Shop), (13, 3.4, Parking), (25, 3.9, Office), (26, 4.2, Meeting), (31, 4.2, Food), (32, 5.0, Plant)], zones: &[] },
    Program { name: "HEP FIVE", title: "HEP FIVE", runs: &[(1, 6.0, Shop), (6, 5.0, Shop), (7, 5.5, Food), (9, 6.0, Arcade)], zones: &[] },
    Program { name: "HEP NAVIO", title: "HEP NAVIO", runs: &[(1, 6.0, Depart), (5, 5.0, Depart), (7, 5.0, Food), (9, 8.0, Theater)], zones: &[] },
    Program { name: "大阪富国生命", title: "大阪富国生命ビル", runs: &[(2, 6.0, Shop), (5, 4.8, School), (28, 4.4, Office)], zones: &[] },
    Program { name: "ハービスENT", title: "ハービスENT", runs: &[(1, 7.0, Station), (7, 5.0, Shop), (27, 4.6, Office), (28, 5.0, Plant)], zones: &[(8, 12, [-160.0, -350.0], 24.0, Theater)] },
    Program { name: "ヒルトンプラザ イースト", title: "ヒルトンプラザ イースト", runs: &[(1, 6.5, Lobby), (2, 5.0, Food), (3, 6.0, Hall), (6, 4.5, Shop), (7, 4.5, Gym), (34, 3.6, Hotel), (35, 5.5, Hall)], zones: &[] },
    Program { name: "E-MA", title: "E-MA", runs: &[(1, 5.5, Shop), (4, 4.3, Shop), (6, 4.3, Food), (13, 4.6, Theater)], zones: &[] },
    Program { name: "大阪梅田駅", title: "大阪梅田駅", runs: &[(1, 6.0, Shop), (3, 6.0, Station), (17, 4.2, Office)], zones: &[] },
    Program { name: "ヒルトンプラザ ウエスト", title: "ヒルトンプラザ ウエスト", runs: &[(1, 6.0, Shop), (6, 4.8, Shop), (20, 4.4, Office)], zones: &[] },
];

pub fn find(name: &str) -> Option<&'static Program> {
    PROGRAMS.iter().find(|p| name.contains(p.name))
}

impl Program {
    /// 足元 foot から屋上 top（m）までの、2階から上の床の高さと、1階からの用途
    pub fn stack(&self, foot: f64, top: f64) -> (Vec<f64>, Vec<Use>) {
        let list: Vec<(f64, Use)> = (1..=self.runs.last().map_or(0, |r| r.0)).filter_map(|k| self.runs.iter().find(|r| k <= r.0).map(|r| (r.1, r.2))).collect();
        let rate = (top - foot) / list.iter().map(|l| l.0).sum::<f64>();
        let mut z = foot;
        let levels = list[..list.len() - 1].iter().map(|l| { z += l.0 * rate; z }).collect();
        (levels, list.into_iter().map(|l| l.1).collect())
    }

    pub fn zones(&self) -> Vec<Zone> {
        self.zones.iter().map(|z| Zone { floors: (z.0 - 1, z.1 - 1), at: DVec2::from(z.2) * 1000.0, r: z.3 * 1000.0, of: z.4 }).collect()
    }
}

/// 名前だけで用途の分かる建物：名前に含まれる言葉、1階の用途、2階から上の用途
const NAMES: &[(&str, Use, Use)] = &[
    ("ホテル", Lobby, Hotel), ("大学", Lobby, School), ("学校", Lobby, School), ("教室", Shop, School), ("駐車場", Parking, Parking), ("カーシェアリング", Parking, Parking), ("駐輪", Parking, Parking),
    ("警察", Lobby, Office), ("教会", Hall, Office), ("ABC-MART", Shop, Shop), ("EST", Shop, Shop), ("グリーンプレイス", Shop, Food), ("ウインズ", Lobby, Lobby), ("ミュンヘン", Food, Food),
    ("楽天地", Arcade, Arcade), ("シップホール", Hall, Hall), ("コミュニティ", Lobby, Meeting), ("ケンタッキー", Food, Food), ("ドクターマーチン", Shop, Shop), ("K's", Shop, Shop), ("茶屋町", Shop, Shop),
];

/// 用途を調べていない建物の、階ごとの用途。1階は店か飲食店、小さなビルの2、3階は飲食店、そこから上は事務室とする。
pub fn usual(name: &str, size: f64, count: usize, seed: usize) -> Vec<Use> {
    if let Some(n) = NAMES.iter().find(|n| name.contains(n.0)) {
        return (0..count).map(|k| if k == 0 { n.1 } else { n.2 }).collect();
    }
    // 繁華街の小さなビルには、上の階まで飲食店の入るものがある
    let bars = size < 420.0 && count < 9 && pick(seed, 231) < 0.55;
    let low = if size < 1200.0 { 1 + (pick(seed, 232) * 2.5) as usize } else { 1 };
    (0..count).map(|k| match k {
        0 if size > 1500.0 && count > 14 => Lobby,
        0 if pick(seed, 233) < 0.5 => Shop,
        _ if bars || k <= low => Food,
        _ => Office,
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floors_fill_the_height_of_the_building() {
        for p in PROGRAMS {
            assert!(p.runs.windows(2).all(|w| w[0].0 < w[1].0), "{}", p.title);
            let (z, u) = p.stack(3.0, 150.0);
            assert_eq!(z.len() + 1, u.len(), "{}", p.title);
            assert!(z.windows(2).all(|w| w[1] > w[0]) && z[0] > 3.0 && *z.last().unwrap() < 150.0, "{}", p.title);
            assert!(p.zones.iter().all(|z| z.0 <= z.1 && z.1 <= u.len()), "{}", p.title);
        }
    }

    #[test]
    fn detailed_names_come_before_short_ones() {
        for p in PROGRAMS {
            assert_eq!(find(p.title).map(|q| q.title), Some(p.title));
        }
        assert_eq!(find("北館").unwrap().title, "グランフロント大阪 北館");
        assert_eq!(find("南館 ゲートタワー").unwrap().title, "グラングリーン大阪 南館 ゲートタワー");
        assert!(find("梅田セントラルビル").is_none());
    }

    #[test]
    fn other_buildings_get_their_use_from_the_name() {
        assert_eq!(usual("ハートンホテル西梅田", 780.0, 3, 1), [Lobby, Hotel, Hotel]);
        let u = usual("", 900.0, 10, 5);
        assert!(matches!(u[0], Shop | Food) && u[9] == Office);
    }
}
