//! 新しい建物の種類と、符号・階・通り芯・見本の部材を入れる処理。見本ごとの部材の置き方は samples/ にある。

use super::build::{Builder, Items, set_grids, type_ids};
use super::presets::{later_parts, part_type, presets};
use crate::doc::*;

/// 新しい建物の種類
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Template {
    Empty,
    House,
    Concrete,
    Tower,
    Twisted,
    Home,
    /// 仕上げと内装、周りの環境まで入った見本（samples）
    Villa,
    Office,
    HighRise,
    Spiral,
    Museum,
    Chapel,
    Library,
    /// 符号だけのファイル。IFC を読み込むときに使う。
    Blank,
}

impl Template {
    pub const ALL: [(Template, &str, &str); 9] = [
        (Template::Empty, "空の建物", "3階建て、6m間隔の通り芯だけを用意"),
        (Template::Home, "平屋の住宅", "木造の平屋。家具、建具、砂利と植栽の庭"),
        (Template::Villa, "2階建ての住宅", "木造の軸組に、瓦屋根、塗り壁、バルコニー。間取り13室と家具、道路"),
        (Template::Office, "事務所ビル 5階建て", "RC造。1階は店、上は事務室。ガラスとタイルの外装、屋上の設備、街並み"),
        (Template::Museum, "美術館", "打放しの壁、薄い大屋根と天窓、水盤のある庭"),
        (Template::Chapel, "光の礼拝堂", "厚い壁を彫り込んだ窓、上から光の落ちる祭壇、鐘塔、水面と松の庭"),
        (Template::Library, "ヴォールトの図書館", "天窓を切り開いた打放しのヴォールト6連。書架と読書机、柱廊、水盤と桜並木"),
        (Template::HighRise, "高層ビル 高さ100m", "鉄骨造25階。段状のガラスの外装、各階の内装、ロビー、広場と街並み"),
        (Template::Spiral, "ねじれた高層ビル 高さ100m", "階ごとに回転する曲面のガラス、円形のコア、水のある広場"),
    ];
    /// 躯体だけの見本
    pub const FRAMES: [(Template, &str); 4] = [(Template::House, "木造2階建て"), (Template::Concrete, "RC造5階建て"), (Template::Tower, "高層ビル"), (Template::Twisted, "ねじれた高層ビル")];

    /// ファイルの名前に使う呼び方
    pub fn title(self) -> String {
        let full = Self::ALL.iter().find(|x| x.0 == self).map(|x| x.1.to_owned());
        full.or_else(|| Self::FRAMES.iter().find(|x| x.0 == self).map(|x| format!("{} 躯体", x.1))).unwrap_or("建物".into())
    }

    /// 仕上げまで入った見本か
    fn finished(self) -> bool {
        matches!(self, Template::Home | Template::Villa | Template::Office | Template::HighRise | Template::Spiral | Template::Museum | Template::Chapel | Template::Library)
    }
}

/// 空のファイルに、符号・階・通り芯と見本の部材を入れる
pub fn create(doc: &mut Doc, template: Template) {
    // 1. 見本ごとの、階（名前と高さ）と、x・y 方向の通り芯の間隔
    let (levels, xs, ys): (Vec<(String, f64)>, Vec<f64>, Vec<f64>) = match template {
        Template::Museum => (vec![("GL".into(), 0.0), ("1F".into(), 450.0), ("RF".into(), 5870.0)], vec![8000.0; 5], vec![8000.0; 2]),
        Template::Chapel => (vec![("GL".into(), 0.0), ("1F".into(), 300.0), ("RF".into(), 8600.0)], vec![5000.0; 4], vec![4500.0; 2]),
        Template::Library => (vec![("GL".into(), 0.0), ("1F".into(), 300.0), ("RF".into(), 6600.0)], vec![7200.0; 6], vec![10_000.0; 3]),
        Template::House | Template::Villa => {
            let l = [("GL", 0.0), ("1F", 550.0), ("2F", 3500.0), ("軒高", 6300.0)];
            (l.map(|(n, z)| (n.into(), z)).to_vec(), vec![2730.0, 1820.0, 2730.0, 2730.0], vec![2730.0, 1820.0, 2730.0])
        }
        Template::Home => {
            let l = [("GL", 0.0), ("1F", 500.0), ("軒高", 3300.0)];
            (l.map(|(n, z)| (n.into(), z)).to_vec(), vec![3640.0, 2730.0, 3640.0], vec![3640.0, 910.0, 2730.0])
        }
        Template::Tower | Template::HighRise => {
            let mut l = vec![("1F".to_string(), 0.0)];
            l.extend((1..25).map(|i| (format!("{}F", i + 1), 5200.0 + (i - 1) as f64 * 3950.0)));
            l.push(("RF".into(), 100_000.0));
            (l, vec![7200.0; 6], vec![9000.0, 7200.0, 9000.0])
        }
        Template::Twisted | Template::Spiral => {
            let mut l: Vec<_> = (0..25).map(|i| (format!("{}F", i + 1), i as f64 * 4000.0)).collect();
            l.push(("RF".into(), 100_000.0));
            (l, vec![10_000.0; 4], vec![10_000.0; 4])
        }
        Template::Concrete | Template::Office => {
            let mut l: Vec<_> = (0..5).map(|i| (format!("{}F", i + 1), i as f64 * 3500.0)).collect();
            l.push(("RF".into(), 17_500.0));
            (l, vec![6500.0; 4], vec![7500.0, 6000.0])
        }
        Template::Blank => (vec![], vec![], vec![]),
        Template::Empty => {
            let mut l: Vec<_> = (0..3).map(|i| (format!("{}F", i + 1), i as f64 * 3500.0)).collect();
            l.push(("RF".into(), 10_500.0));
            (l, vec![6000.0; 3], vec![6000.0; 2])
        }
    };
    let mut items: Items = vec![];
    // 2. 符号と階を作る
    let mut types = presets();
    // 既存の見本では部材番号（IFC の GlobalId の元）を保つため、部材の後に登録する。
    if matches!(template, Template::Empty | Template::Blank) {
        types.extend(later_parts().map(part_type));
    }
    if template.finished() {
        types.extend(crate::samples::types());
        crate::samples::dress(template, &mut types);
    }
    for t in types {
        items.push((doc.new_id(), Some(Item::Type(t))));
    }
    for (name, z) in levels {
        items.push((doc.new_id(), Some(Item::Level(Level { name, z }))));
    }
    doc.commit("建物を作成", items);
    if template == Template::Blank {
        return;
    }
    // 3. 通り芯を引く
    let grids = set_grids(doc, &xs, &ys, false);
    doc.commit("通り芯を作成", grids);
    // 4. 見本ごとの関数で部材を置く
    let ty = type_ids(&doc.data);
    let zs: Vec<f64> = doc.data.sorted_levels().iter().map(|l| l.1.z).collect();
    let mut b = Builder::new(doc);
    match template {
        Template::Empty | Template::Blank => return,
        Template::House => crate::samples::frames::house(&mut b, &ty, &zs),
        Template::Concrete => crate::samples::frames::concrete(&mut b, &ty, &zs),
        Template::Tower => crate::samples::frames::tower(&mut b, &ty, &zs),
        Template::Twisted => crate::samples::frames::twisted(&mut b, &ty, &zs),
        Template::Home => {
            crate::samples::frames::home(&mut b, &ty, &zs);
            crate::samples::raise(template, &mut b, &ty, &zs);
        }
        t => crate::samples::raise(t, &mut b, &ty, &zs),
    }
    let mut items = b.items;
    let trim = matches!(template, Template::Home | Template::Villa);
    if trim {
        doc.commit("見本の部材を配置", items);
        // 壁と部屋ができてから、幅木と廻り縁を付ける
        items = vec![];
        for (level, _) in doc.data.sorted_levels().iter().map(|l| (l.0, ())).collect::<Vec<_>>() {
            items.extend(crate::trim::room_edges(doc, level));
        }
    }
    items.extend(later_parts().map(|p| (doc.new_id(), Some(Item::Type(part_type(p))))));
    doc.commit("見本の部材を配置", items);
}
