//! 設定の画面で選べるものの一覧と、その操作。Swift の画面と egui の画面のどちらからも使う。

use super::gestures::Hand;
use super::{App, Layout, Tool};
use crate::build::{self, Items, RoofKind, Twist};
use crate::doc::*;

pub(super) const ARC_HINT: &str = "円弧の通過点をクリック、または矢高を入力して Enter";
/// 小屋組の種類と、画面での呼び方
pub(super) const ROOFS: [(RoofKind, &str); 4] = [(RoofKind::Gable, "切妻"), (RoofKind::Shed, "片流れ"), (RoofKind::Hip, "寄棟"), (RoofKind::Vault, "ヴォールト")];
/// よく使う建具：名前、種類、（幅、高さ、下端の高さ）
pub(super) const FITTINGS: [(&str, Fill, (f64, f64, f64)); 15] = [
    ("腰窓", Fill::Sliding, (1650.0, 1100.0, 900.0)),
    ("掃き出し窓", Fill::Sliding, (1650.0, 2100.0, 0.0)),
    ("開き窓", Fill::Casement, (600.0, 900.0, 1100.0)),
    ("FIX窓", Fill::Window, (1600.0, 1200.0, 900.0)),
    ("片開きドア", Fill::Door, (800.0, 2000.0, 0.0)),
    ("玄関ドア", Fill::Door, (950.0, 2300.0, 0.0)),
    ("両開きドア", Fill::DoubleDoor, (1600.0, 2100.0, 0.0)),
    ("引き戸", Fill::SlideDoor, (800.0, 2000.0, 0.0)),
    ("ガラスドア", Fill::GlassDoor, (900.0, 2100.0, 0.0)),
    ("シャッター", Fill::Shutter, (2700.0, 2400.0, 0.0)),
    ("すべり出し窓", Fill::Awning, (800.0, 700.0, 1300.0)),
    ("上げ下げ窓", Fill::Hung, (700.0, 1300.0, 800.0)),
    ("折れ戸", Fill::Folding, (3000.0, 2200.0, 0.0)),
    ("ガラリ", Fill::Louver, (600.0, 600.0, 1700.0)),
    ("開口だけ", Fill::Open, (900.0, 2100.0, 0.0)),
];
/// 手すりの種類
pub(super) const RAILS: [(u8, &str); 3] = [(0, "縦格子"), (1, "ガラス"), (2, "横桟")];

/// 全角の数字や記号を半角にする。日本語入力のままでも、寸法を入れられるようにするため。
pub(super) fn half_width(c: char) -> char {
    match c {
        '！'..='～' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
        '、' => ',',
        '。' => '.',
        'ー' | '−' => '-',
        '×' => '*',
        _ => c,
    }
}

/// 選べる断面の形。寸法は、今の断面の幅とせいに合わせる。
pub(super) fn shapes(now: &Section) -> [(&'static str, Section); 9] {
    let (b, h) = now.size();
    [
        ("矩形", Section::Rect { b, h }),
        ("H形", Section::H { h, b, tw: (b * 0.04).round().max(3.0), tf: (h * 0.035).round().max(4.0) }),
        ("角形鋼管", Section::Tube { b, h, t: (b * 0.045).round().max(2.0) }),
        ("円形", Section::Round { d: b, t: 0.0 }),
        ("山形鋼", Section::Angle { h, b, t: (b * 0.08).round().max(3.0) }),
        ("溝形鋼", Section::Channel { h, b, tw: (b * 0.09).round().max(4.0), tf: (h * 0.05).round().max(5.0) }),
        ("リップ溝形鋼", Section::Lip { h, b, c: (h * 0.2).round().max(8.0), t: 2.3 }),
        ("T形鋼", Section::Tee { h, b, tw: (b * 0.04).round().max(5.0), tf: (h * 0.1).round().max(6.0) }),
        ("半円の樋", Section::Gutter { d: b, t: 2.0 }),
    ]
}

/// 断面の寸法の名前と値
pub(super) fn sizes(s: &mut Section) -> Vec<(&'static str, &mut f64)> {
    match s {
        Section::Rect { b, h } => vec![("幅", b), ("せい", h)],
        Section::H { h, b, tw, tf } | Section::Channel { h, b, tw, tf } | Section::Tee { h, b, tw, tf } => vec![("せい", h), ("幅", b), ("ウェブ厚", tw), ("フランジ厚", tf)],
        Section::Tube { b, h, t } => vec![("幅", b), ("せい", h), ("板厚", t)],
        Section::Round { d, t } => vec![("直径", d), ("肉厚（0は中実）", t)],
        Section::Plate { t } => vec![("厚さ", t)],
        Section::Block { w, d, h } => vec![("幅", w), ("奥行き", d), ("高さ", h)],
        Section::Angle { h, b, t } => vec![("縦の辺", h), ("横の辺", b), ("板厚", t)],
        Section::Lip { h, b, c, t } => vec![("せい", h), ("幅", b), ("リップ", c), ("板厚", t)],
        Section::Gutter { d, t } => vec![("直径", d), ("板厚", t)],
    }
}

/// よく使う材種
pub(super) fn grades(m: Material) -> &'static [&'static str] {
    match m {
        Material::Timber | Material::Panel => &["すぎ 無等級", "ひのき 無等級", "べいまつ 無等級", "すぎ E70", "べいまつ E110", "集成材 E95-F270", "集成材 E105-F300", "LVL 80E", "CLT Mx60-3-3", "CLT Mx60-5-5", "CLT Mx60-5-7", "構造用合板 特類"],
        Material::Concrete => &["Fc18", "Fc21", "Fc24", "Fc27", "Fc30", "Fc36", "Fc42", "Fc60"],
        Material::Steel => &["SS400", "SN400B", "SN490B", "SM490A", "STKR400", "STKN490B", "BCR295", "BCP325", "SSC400", "SUS304"],
        Material::Glass => &["フロート", "強化", "合わせ", "Low-E 複層"],
    }
}

/// SRC にするときに、初めに入れる鉄骨
pub(super) fn core(outer: &Section) -> Section {
    let (b, h) = outer.size();
    Section::H { h: (h * 0.6).round(), b: (b * 0.4).round(), tw: 9.0, tf: 16.0 }
}

impl App {
    /// 今の設定での、点ごとの案内
    pub(super) fn hints(&self) -> &'static [&'static str] {
        match self.tool {
            Tool::Room if self.opt.room_auto => &["部屋にする範囲の内側をクリック（壁の芯で測ります）"],
            Tool::Trim if self.opt.corner => &["1本目の、残す側をクリック", "2本目の、残す側をクリック"],
            Tool::Turn if self.opt.turn_points => &["回転の中心をクリック", "回す前の向きの点をクリック", "回した後の向きの点をクリック"],
            Tool::Underlay if self.under.moving => &["下図の上の点をクリック", "その点を動かす先をクリック"],
            Tool::Select if self.control.hand == Hand::Trackpad => match self.layout {
                Layout::Space => &["クリックで選択。2本指で回転、3本指で平行移動、ピンチで拡大（Shift＋3本指で範囲選択）"],
                _ => &["クリックで選択。選んだ部材は3本指で移動（Option で複写）、それ以外の所からは範囲選択。2本指で画面移動"],
            },
            t => t.info().4,
        }
    }

    /// 符号を複製する。部材を選んでいれば、その部材だけを新しい符号に付け替える。
    pub(super) fn split_type(&mut self, id: Id, ids: &[Id], tool: Tool) {
        let Some(t) = self.doc.data.types.get(&id).cloned() else { return };
        let name = (2..).map(|n| format!("{}-{n}", t.name)).find(|n| self.doc.data.types.values().all(|t| t.name != *n)).unwrap_or_default();
        let new = self.doc.new_id();
        let mut items: Items = vec![(new, Some(Item::Type(Type { name, ..t })))];
        items.extend(ids.iter().filter_map(|i| {
            let e = self.doc.data.elements.get(i).filter(|e| e.ty == id)?;
            Some((*i, Some(Item::Element(Element { ty: new, body: e.body.clone() }))))
        }));
        self.commit("符号を複製", items);
        if ids.is_empty() {
            self.set_type(tool, new);
        }
    }

    /// 道路や店舗などの部品のうち、この建物にまだないものがあるか
    pub(super) fn lacks_parts(&self) -> bool {
        build::later_parts().any(|p| self.doc.data.types.values().all(|t| t.part != Some(p.part)))
    }

    /// 道路や店舗などの部品のうち、まだないものを加える
    pub(super) fn add_parts(&mut self) {
        let items = build::missing_parts(&self.doc.data).into_iter().map(|t| (self.doc.new_id(), Some(Item::Type(t)))).collect();
        self.commit("道路、橋、店舗などの部品を追加", items);
    }

    /// 最上階の上に、同じ階高で加える階
    pub(super) fn level_above(&mut self) -> Items {
        let list = self.doc.data.sorted_levels();
        let top = list.last().map_or(0.0, |l| l.1.z);
        let h = if list.len() > 1 { top - list[list.len() - 2].1.z } else { 3500.0 };
        let name = format!("{}F", (list.len()..).find(|n| list.iter().all(|l| l.1.name != format!("{n}F"))).unwrap_or(1));
        vec![(self.doc.new_id(), Some(Item::Level(Level { name, z: top + h })))]
    }

    /// 選んだ部材を、上の階（from 階上から to 階上まで）へ複写する
    pub(super) fn copy_up(&mut self, from: i32, to: i32, twist: Twist) {
        let ids: Vec<Id> = self.selected.iter().copied().collect();
        let items = build::copy_levels(&mut self.doc, &ids, from, to, self.level, twist);
        let n = items.iter().filter(|i| matches!(i.1, Some(Item::Element(_)))).count();
        self.commit("上の階へ複写", items);
        self.say(if n == 0 { "複写先の階がありません。先に階を追加してください".into() } else { format!("{n}個を複写しました") });
    }
}

/// 階段の段数と、1段の寸法
pub(super) fn step_note(n: u32, rise: f64, run: Option<f64>) -> String {
    let each = |v: f64| format!("{:.1}", v / n as f64).trim_end_matches(".0").to_owned();
    let tread = run.map_or(String::new(), |r| format!("　踏面 {}", each(r)));
    format!("{n}段　蹴上げ {}{tread}", each(rise))
}
