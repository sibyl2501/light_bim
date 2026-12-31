//! 編集中の建物のデータ。長さはすべて mm。
//!
//! 部材は断面を直接持たず「符号（Type）」を参照し、高さは「階（Level）」からの差で持つ。
//! そのため、符号や階高を変えると、参照している部材すべてに反映される。
//! 変更は Change（変更前と変更後の組）として記録し、保存とUndoの両方に使う。
//!
//! 前から順に、次のように並んでいる。
//! 1. 符号（Type）と断面（Section）
//! 2. 部材（Element）と、種類ごとの位置と寸法（Body）
//! 3. 部屋、グループ、視点、動きなど、部材以外の項目
//! 4. 全項目をまとめる Data
//! 5. 変更の適用、履歴、保存を受け持つ Doc。変更はすべて Doc::commit を通る

use crate::asset::Asset;
use crate::build::Roof;
use crate::ids::IdMap;
use crate::layers::Layer;
use crate::paint::Paint;
use crate::parts::Part;
use crate::path::Path as Curve;
use crate::save::{self, Lock, Message, Record, Status};
use anyhow::{Context, Result, anyhow};
use glam::{DVec2, DVec3};
use rayon::prelude::*;
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};

/// 階、符号、部材などに付ける通し番号。種類をまたいで重ならず、使い回さない。ほかの項目を指す番号では、0 が「なし」を表すことがある。
pub type Id = u32;

/// 構造材料の大きな分類。細かい種類（強度など）は Type::grade に、見た目は仕上げに書く。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Material {
    Timber,
    Concrete,
    Steel,
    Panel,
    Glass,
}

impl Material {
    pub fn label(self) -> &'static str {
        ["木", "RC", "鉄骨", "面材", "ガラス"][self as usize]
    }
}

/// 部材の役割。番号は表示を切り替えるときの分類にも使う。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Role {
    Column,
    Girder,
    Beam,
    Sill,
    Stud,
    Brace,
    Purlin,
    Rafter,
    Wall,
    Floor,
    Roof,
    Footing,
    Stair,
    Curtain,
    Railing,
    Ceiling,
    /// 家具や設備
    Object,
    /// 外構、植栽、人や車
    Site,
    /// 造作：破風、雨樋、幅木など
    Trim,
    /// 配管とダクト
    Pipe,
    /// 平面に描く線
    Line,
}

impl Role {
    pub const ALL: [Role; 21] = [
        Self::Column, Self::Girder, Self::Beam, Self::Sill, Self::Stud, Self::Brace, Self::Purlin,
        Self::Rafter, Self::Wall, Self::Floor, Self::Roof, Self::Footing, Self::Stair, Self::Curtain,
        Self::Railing, Self::Ceiling, Self::Object, Self::Site, Self::Trim, Self::Pipe,
        Self::Line,
    ];
    pub fn label(self) -> &'static str {
        ["柱", "大梁・桁", "小梁", "土台", "間柱", "筋かい・ブレース", "母屋・棟木", "垂木", "壁", "床", "屋根面", "基礎", "階段", "カーテンウォール", "手すり", "天井", "家具・設備", "外構・人", "造作", "配管・ダクト", "作図線"]
            [self as usize]
    }
    /// 線を描いて置く部材での、基準線と断面の位置関係
    pub fn align(self) -> Align {
        match self {
            Role::Girder | Role::Beam | Role::Sill | Role::Purlin | Role::Footing | Role::Trim => Align::Top,
            Role::Rafter => Align::Bottom,
            _ => Align::Center,
        }
    }
}

/// 断面の寸法（mm）
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Section {
    /// 矩形：幅 × せい
    Rect { b: f64, h: f64 },
    /// H形鋼：せい × 幅 × ウェブ厚 × フランジ厚
    H { h: f64, b: f64, tw: f64, tf: f64 },
    /// 角形鋼管
    Tube { b: f64, h: f64, t: f64 },
    /// 丸太・円形断面（t が 0）または円形鋼管
    Round { d: f64, t: f64 },
    /// 壁・床・屋根・階段の厚さ
    Plate { t: f64 },
    /// 部品の幅・奥行き・高さ
    Block { w: f64, d: f64, h: f64 },
    /// 山形鋼：縦の辺 × 横の辺 × 厚さ。角は左下。
    Angle { h: f64, b: f64, t: f64 },
    /// 溝形鋼：せい × 幅 × ウェブ厚 × フランジ厚。ウェブは左。
    Channel { h: f64, b: f64, tw: f64, tf: f64 },
    /// リップ溝形鋼：せい × 幅 × リップ × 厚さ
    Lip { h: f64, b: f64, c: f64, t: f64 },
    /// T形鋼：せい × 幅 × ウェブ厚 × フランジ厚。フランジは上。
    Tee { h: f64, b: f64, tw: f64, tf: f64 },
    /// 上が開いた半円の樋：直径 × 厚さ
    Gutter { d: f64, t: f64 },
}

impl Section {
    /// 外形の幅とせい
    pub fn size(&self) -> (f64, f64) {
        match *self {
            Section::Rect { b, h } | Section::H { h, b, .. } | Section::Tube { b, h, .. } => (b, h),
            Section::Angle { h, b, .. } | Section::Channel { h, b, .. } | Section::Lip { h, b, .. } | Section::Tee { h, b, .. } => (b, h),
            Section::Gutter { d, .. } => (d, d / 2.0),
            Section::Round { d, .. } => (d, d),
            Section::Plate { t } => (t, t),
            Section::Block { w, d, .. } => (w, d),
        }
    }
    /// 断面積 mm²
    pub fn area(&self) -> f64 {
        match *self {
            Section::Rect { b, h } => b * h,
            Section::H { h, b, tw, tf } => 2.0 * b * tf + (h - 2.0 * tf) * tw,
            Section::Tube { b, h, t } => b * h - (b - 2.0 * t) * (h - 2.0 * t),
            Section::Round { d, t } => {
                let inner = if t > 0.0 { d - 2.0 * t } else { 0.0 };
                std::f64::consts::FRAC_PI_4 * (d * d - inner * inner)
            }
            Section::Plate { t } => t * t,
            Section::Angle { h, b, t } => t * (h + b - t),
            Section::Channel { h, b, tw, tf } => 2.0 * b * tf + (h - 2.0 * tf) * tw,
            Section::Lip { h, b, c, t } => t * (h + 2.0 * (b - t) + 2.0 * (c - t)),
            Section::Tee { h, b, tw, tf } => b * tf + (h - tf) * tw,
            Section::Gutter { d, t } => std::f64::consts::FRAC_PI_8 * (d * d - (d - 2.0 * t).powi(2)),
            Section::Block { w, d, .. } => w * d,
        }
    }
    /// 断面の寸法の表記
    pub fn label(&self) -> String {
        match *self {
            Section::Rect { b, h } => format!("{b}×{h}"),
            Section::H { h, b, tw, tf } => format!("H-{h}×{b}×{tw}×{tf}"),
            Section::Tube { b, h, t } => format!("□-{b}×{h}×{t}"),
            Section::Round { d, t: 0.0 } => format!("φ{d}"),
            Section::Round { d, t } => format!("φ{d}×{t}"),
            Section::Plate { t } => format!("厚{t}"),
            Section::Angle { h, b, t } => format!("L-{h}×{b}×{t}"),
            Section::Channel { h, b, tw, tf } => format!("[-{h}×{b}×{tw}×{tf}"),
            Section::Lip { h, b, c, t } => format!("C-{h}×{b}×{c}×{t}"),
            Section::Tee { h, b, tw, tf } => format!("T-{h}×{b}×{tw}×{tf}"),
            Section::Gutter { d, t } => format!("半円 {d}×{t}"),
            Section::Block { w, d, h } => format!("{w}×{d}×{h}"),
        }
    }
    /// 形にならない寸法をエラーにする
    pub fn valid(&self) -> bool {
        match *self {
            Section::Rect { b, h } => b > 0.0 && h > 0.0,
            Section::H { h, b, tw, tf } => tw > 0.0 && tf > 0.0 && b > tw && h > 2.0 * tf,
            Section::Tube { b, h, t } => t > 0.0 && b > 2.0 * t && h > 2.0 * t,
            Section::Round { d, t } => d > 0.0 && t >= 0.0 && d > 2.0 * t,
            Section::Plate { t } => t > 0.0,
            Section::Angle { h, b, t } => t > 0.0 && h > t && b > t,
            Section::Channel { h, b, tw, tf } => tw > 0.0 && tf > 0.0 && b > tw && h > 2.0 * tf,
            Section::Lip { h, b, c, t } => t > 0.0 && b > 2.0 * t && c > t && h > 2.0 * c,
            Section::Tee { h, b, tw, tf } => tw > 0.0 && tf > 0.0 && b > tw && h > tf,
            Section::Gutter { d, t } => t > 0.0 && d > 2.0 * t,
            Section::Block { w, d, h } => w >= 10.0 && d >= 10.0 && h >= 10.0,
        }
    }
}

/// 符号。同じ符号の部材は、断面、材料、仕上げを共有する。
/// 断面は立体と数量、材料は図面の切り口の塗りと数量表、仕上げは画面とレンダリングの色に使う。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Type {
    pub name: String,
    pub role: Role,
    pub material: Material,
    pub section: Section,
    /// 仕上げの色。0 なら材料の色、1以降は FINISHES の番号。
    /// カーテンウォールでは枠の色（FRAMES の番号）で、inner はガラスの種類（GLASSES の番号）。
    #[serde(default)]
    pub finish: u8,
    /// 家具や設備などの部品なら、その種類
    #[serde(default)]
    pub part: Option<Part>,
    /// 壁・床・屋根の層。空なら1つの材料でできている。断面の厚さは、いつも層の合計に合わせる。
    #[serde(default)]
    pub layers: Vec<Layer>,
    /// 壁の内側、床や屋根の下面の仕上げ。0 なら、層があれば最後の層、なければ外側と同じ。
    #[serde(default, skip_serializing_if = "is_default")]
    pub inner: u8,
    /// 仕上げの色を変えるときの色
    #[serde(default, skip_serializing_if = "is_default")]
    pub tint: Option<[u8; 3]>,
    /// 目地の間隔（mm）：横、縦。0 なら仕上げごとの標準。
    #[serde(default, skip_serializing_if = "is_default")]
    pub joint: [f64; 2],
    /// 材種。コンクリートの設計基準強度、鋼材や木材の種類など
    #[serde(default, skip_serializing_if = "is_default")]
    pub grade: String,
    /// 配筋の書き込み
    #[serde(default, skip_serializing_if = "is_default")]
    pub rebar: String,
    /// RCの中に入れる鉄骨（SRC）
    #[serde(default, skip_serializing_if = "is_default")]
    pub core: Option<Section>,
    /// 鋼管の中にコンクリートを詰める（CFT）
    #[serde(default, skip_serializing_if = "is_default")]
    pub filled: bool,
    /// 取り込んだ材料（Paint）の番号。あれば、仕上げの代わりに使う。inner_paint は壁の内側、床や屋根の下面。
    #[serde(default, skip_serializing_if = "is_default")]
    pub paint: Option<Id>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub inner_paint: Option<Id>,
    /// 取り込んだ3Dモデルの部品なら、その立体（Asset）の番号
    #[serde(default, skip_serializing_if = "is_default")]
    pub model: Option<Id>,
}

/// 初めの値のままなら保存しない。以前のバージョンと同じ大きさ、同じ内容のファイルになる。
fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

impl Default for Type {
    fn default() -> Self {
        Type {
            name: String::new(), role: Role::Object, material: Material::Panel, section: Section::Plate { t: 100.0 }, finish: 0, part: None, layers: vec![],
            inner: 0, tint: None, joint: [0.0; 2], grade: String::new(), rebar: String::new(), core: None, filled: false, paint: None, inner_paint: None, model: None,
        }
    }
}

/// 仕上げの名前。palette.rs の表と同じ順にする。途中に加えると保存した建物の仕上げが変わるので、最後に加える。
pub const FINISHES: [&str; 41] = [
    "白塗装", "打放し", "れんが", "木板", "黒塗装", "アルミ", "石灰岩", "濃灰タイル", "コルテン鋼", "緑青", "緑化", "紺塗装",
    "しっくい", "吹付け塗装", "壁紙 白", "壁紙 灰", "畳", "カーペット", "板張り 明", "焼杉", "サイディング", "金属サイディング",
    "立平葺き 濃灰", "立平葺き 銀", "折板", "和瓦", "洋瓦", "スレート屋根", "石積み", "大理石", "御影石", "砂利", "アスファルト", "ブロック舗装",
    "水面", "石こうボード", "合板", "断熱材", "ステンレス", "亜鉛めっき", "発光面",
];

/// 階。z は床の高さ（mm）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Level {
    pub name: String,
    pub z: f64,
}

/// 通り芯
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Grid {
    pub name: String,
    /// true なら x = pos の縦の線、false なら y = pos の横の線
    pub along_y: bool,
    pub pos: f64,
}

/// 平面に書き込む寸法。a と b を、on を通り dir に平行な寸法線に投影して測る。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Dim {
    pub level: Id,
    pub a: [f64; 2],
    pub b: [f64; 2],
    pub on: [f64; 2],
    pub dir: [f64; 2],
}

/// 階からの差で高さを決める点
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
    pub level: Id,
    pub dz: f64,
}

impl Point {
    pub fn xy(&self) -> DVec2 {
        DVec2::new(self.x, self.y)
    }
    pub fn set_xy(&mut self, p: DVec2) {
        (self.x, self.y) = (p.x, p.y);
    }
}

/// 基準線が、断面のどこを通るか
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Align {
    Top,
    Center,
    Bottom,
}

/// 壁にあける開口。長さは mm。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Opening {
    /// 壁の始点から開口の左端まで
    pub at: f64,
    pub sill: f64,
    pub w: f64,
    pub h: f64,
    #[serde(default)]
    pub fill: Fill,
    /// 開き方と、枠・ガラスの種類。下から順に、吊元が終点側（1ビット）、壁の右側へ開く（1ビット）、
    /// 枠の色（3ビット、FRAMES の番号）、ガラスの種類（2ビット、GLASSES の番号）。
    #[serde(default)]
    pub flip: u8,
}

/// 取り込んだ立体にあける、鉛直な面の開口。長さは mm。
/// 立体の中心を原点とする座標で持つので、部材を動かす、回す、反転すると一緒に動く。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cut {
    /// 開口の中心
    pub at: [f64; 3],
    /// 幅の向き（度）。外の面から見て左から右。
    pub angle: f64,
    pub w: f64,
    pub h: f64,
    /// 奥行き
    pub d: f64,
    #[serde(default)]
    pub fill: Fill,
    /// Opening::flip と同じ
    #[serde(default)]
    pub flip: u8,
}

impl Cut {
    /// 幅の向き
    pub fn dir(&self) -> DVec2 {
        DVec2::from_angle(self.angle.to_radians())
    }
}

/// 建具の枠の色とガラスの種類。並びは geometry.rs と合わせる。
pub const FRAMES: [&str; 5] = ["黒", "白", "シルバー", "ブロンズ", "木"];
pub const GLASSES: [&str; 4] = ["透明", "型板・すり", "熱線反射", "Low-E"];

/// flip から、枠の色とガラスの種類を読む
pub fn fitting_look(flip: u8) -> (usize, usize) {
    // 下の2ビットは開き方なので、2つずらして枠の色（3ビット）、5つずらしてガラスの種類（2ビット）を取り出す
    ((flip as usize >> 2 & 7).min(FRAMES.len() - 1), (flip as usize >> 5 & 3).min(GLASSES.len() - 1))
}

/// 枠の色とガラスの種類を flip に書き込む
pub fn set_fitting_look(flip: u8, frame: usize, glass: usize) -> u8 {
    flip & 3 | (frame as u8) << 2 | (glass as u8) << 5
}

/// 開口に入れる建具
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Fill {
    #[default]
    Open,
    Window,
    Door,
    Sliding,
    Casement,
    DoubleDoor,
    SlideDoor,
    GlassDoor,
    Shutter,
    Awning,
    Hung,
    Folding,
    Louver,
}

impl Fill {
    pub const ALL: [(Fill, &str); 13] = [
        (Fill::Open, "なし"), (Fill::Window, "FIX窓"), (Fill::Sliding, "引違い窓"), (Fill::Casement, "開き窓"),
        (Fill::Door, "片開きドア"), (Fill::DoubleDoor, "両開きドア"), (Fill::SlideDoor, "引き戸"),
        (Fill::GlassDoor, "ガラスドア"), (Fill::Shutter, "シャッター"),
        (Fill::Awning, "すべり出し窓"), (Fill::Hung, "上げ下げ窓"), (Fill::Folding, "折れ戸"), (Fill::Louver, "ガラリ"),
    ];
    pub fn label(self) -> &'static str {
        Self::ALL.iter().find(|f| f.0 == self).map_or("", |f| f.1)
    }
    pub fn is_window(self) -> bool {
        matches!(self, Fill::Window | Fill::Sliding | Fill::Casement | Fill::Awning | Fill::Hung | Fill::Louver)
    }
}

/// 部材の種類ごとの、位置と寸法。立体は、ここから必要なときに計算する。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Body {
    /// 2点を結ぶ線材。roll は軸まわりの回転（度）。
    /// bulge は平面での円弧（Path を参照）、arch は鉛直面での円弧で、正なら上に反る。
    Member {
        a: Point,
        b: Point,
        roll: f64,
        align: Align,
        #[serde(default)]
        bulge: f64,
        #[serde(default)]
        arch: f64,
    },
    /// a から b へ伸びる壁。下端は a の高さ、上端は top の高さ（x, y は使わない）。
    /// offset は進行方向の左へのずれ。
    Wall {
        a: Point,
        b: Point,
        top: Point,
        offset: f64,
        openings: Vec<Opening>,
        #[serde(default)]
        bulge: f64,
        /// 上端を屋根の下面に合わせる。屋根のない所は top の高さになる。
        #[serde(default)]
        attach: bool,
        /// 鉛直からの傾き（度）。正なら、上へ行くほど進行方向の左へずれる。
        /// 円弧の壁と、上端を屋根に合わせる壁では使わない（Element::lean を参照）。
        #[serde(default, skip_serializing_if = "upright")]
        lean: f64,
    },
    /// カーテンウォール。u は方立の間隔、v は無目の間隔。ほかは壁と同じ。
    Curtain { a: Point, b: Point, top: Point, offset: f64, bulge: f64, u: f64, v: f64 },
    /// 手すり。高さは符号の断面のせい。style は 0 縦格子、1 ガラス、2 横桟。
    Railing { a: Point, b: Point, bulge: f64, style: u8 },
    /// 部品。at は底面の中心、angle は度、flip なら左右を反転する。
    Object { at: Point, angle: f64, flip: bool },
    /// らせん階段。at は芯の下端、top は上の階（高さだけを使う）。turn は上るまでに回る角度（度）。steps は Stair と同じ。
    Spiral {
        at: Point,
        top: Point,
        radius: f64,
        start: f64,
        turn: f64,
        #[serde(default, skip_serializing_if = "automatic")]
        steps: u32,
    },
    /// a から b へ架かる、幅 width の板。arch が正なら上に反るヴォールトになる。
    Shell { a: Point, b: Point, width: f64, arch: f64 },
    /// 多角形の板。at は上面の高さと勾配の基準点、slope は x, y 方向の勾配。
    Slab { at: Point, outline: Vec<[f64; 2]>, holes: Vec<Vec<[f64; 2]>>, slope: [f64; 2] },
    /// a（下）から b（上）へ上る直線の階段。steps は段数で、0 なら高さから自動で決める（risers を参照）。
    Stair {
        a: Point,
        b: Point,
        width: f64,
        #[serde(default, skip_serializing_if = "automatic")]
        steps: u32,
    },
    /// 取り込んだ立体。shape は素材の番号、at は立体の中心、angle は度。
    /// cuts はあけた開口で、切った後の形は保存せず、使うときに計算する（carve.rs）。
    Mesh {
        at: Point,
        angle: f64,
        flip: bool,
        shape: Id,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        cuts: Vec<Cut>,
    },
    /// 平面に描く線。立体も数量もなく、a の階の平面図にだけ表れる。
    /// style は 0 実線、1 破線、2 一点鎖線、width は紙の上の太さ（mm）。
    Line { a: Point, b: Point, bulge: f64, style: u8, width: f64 },
}

/// 部材1つ。ty は符号の番号で、断面や材料は符号の側にある。
/// 立体は保存しない。body の寸法と符号の断面から、joint.rs の Joiner が隣の部材との取り合いを含めて求める。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Element {
    pub ty: Id,
    pub body: Body,
}

/// 傾きが0なら、前のバージョンと同じ書き方で保存する
fn upright(lean: &f64) -> bool {
    *lean == 0.0
}

/// 段数を自動で決めるなら、前のバージョンと同じ書き方で保存する
fn automatic(steps: &u32) -> bool {
    *steps == 0
}

/// 指定できる段数の上限
pub const STEPS: u32 = 200;

/// 高さ rise（mm）を上る階段の段数。steps が 0 なら、蹴上げが200mm以下になる最も少ない段数にする。
pub fn risers(rise: f64, steps: u32) -> u32 {
    if steps > 0 { steps.min(STEPS) } else { (rise / 200.0).ceil().max(1.0) as u32 }
}

/// 壁の傾きの上限（度）
pub const LEAN: f64 = 60.0;

impl Element {
    /// 壁の、高さあたりの左へのずれ。傾きを使わない壁では 0。
    pub fn lean(&self) -> f64 {
        match self.body {
            Body::Wall { lean, bulge: 0.0, attach: false, .. } => lean.clamp(-LEAN, LEAN).to_radians().tan(),
            _ => 0.0,
        }
    }
    /// 高さを決めている点（階を参照する点）
    pub fn points(&self) -> Vec<&Point> {
        match &self.body {
            Body::Member { a, b, .. } | Body::Stair { a, b, .. } | Body::Shell { a, b, .. } | Body::Railing { a, b, .. } | Body::Line { a, b, .. } => vec![a, b],
            Body::Wall { a, b, top, .. } | Body::Curtain { a, b, top, .. } => vec![a, b, top],
            Body::Slab { at, .. } | Body::Object { at, .. } | Body::Mesh { at, .. } => vec![at],
            Body::Spiral { at, top, .. } => vec![at, top],
        }
    }
    /// points と同じ点を、書き換えるための参照で返す
    pub fn points_mut(&mut self) -> Vec<&mut Point> {
        match &mut self.body {
            Body::Member { a, b, .. } | Body::Stair { a, b, .. } | Body::Shell { a, b, .. } | Body::Railing { a, b, .. } | Body::Line { a, b, .. } => vec![a, b],
            Body::Wall { a, b, top, .. } | Body::Curtain { a, b, top, .. } => vec![a, b, top],
            Body::Slab { at, .. } | Body::Object { at, .. } | Body::Mesh { at, .. } => vec![at],
            Body::Spiral { at, top, .. } => vec![at, top],
        }
    }
    /// 平面に描いた線か
    pub fn is_line(&self) -> bool {
        matches!(self.body, Body::Line { .. })
    }
    /// 平面で見た芯の線。板には線がない。
    pub fn path(&self) -> Option<Curve> {
        let (a, b, bulge) = match &self.body {
            Body::Member { a, b, bulge, .. } | Body::Wall { a, b, bulge, .. } | Body::Curtain { a, b, bulge, .. } | Body::Railing { a, b, bulge, .. } | Body::Line { a, b, bulge, .. } => (a, b, *bulge),
            Body::Stair { a, b, .. } | Body::Shell { a, b, .. } => (a, b, 0.0),
            Body::Slab { .. } | Body::Object { .. } | Body::Spiral { .. } | Body::Mesh { .. } => return None,
        };
        Some(Curve::new(a.xy(), b.xy(), bulge))
    }
    /// 平面上の位置をまとめて変換する（移動・回転・鏡映・拡大）
    pub fn map_xy(&mut self, f: impl Fn(DVec2) -> DVec2) {
        // 向きが裏返る変換では、壁の寄りと勾配の向きも変わる
        // 原点、(1, 0)、(0, 1) の移る先を調べると、変換 f の中身が分かる。
        // o が平行移動、i と j が、x 軸と y 軸の向きのベクトルの移る先になる。
        // i と j の外積（perp_dot）が負なら、左右が裏返る変換（鏡映）である。
        let (o, i, j) = (f(DVec2::ZERO), f(DVec2::X), f(DVec2::Y));
        let (i, j) = (i - o, j - o);
        for p in self.points_mut() {
            p.set_xy(f(p.xy()));
        }
        if i.perp_dot(j) < 0.0 {
            if let Body::Member { bulge, .. } | Body::Wall { bulge, .. } | Body::Curtain { bulge, .. } | Body::Railing { bulge, .. } | Body::Line { bulge, .. } = &mut self.body {
                *bulge = -*bulge;
            }
        }
        match &mut self.body {
            // 平面で点に見える部材（柱）は、向きを roll だけで表しているので、回した分を roll に足す
            Body::Member { roll, a, b, .. } if a.xy().distance(b.xy()) < 1.0 => {
                *roll += i.y.atan2(i.x).to_degrees();
                *roll = (*roll * 1e6).round() / 1e6 % 360.0;
            }
            Body::Wall { offset, lean, .. } if i.perp_dot(j) < 0.0 => (*offset, *lean) = (-*offset, -*lean),
            Body::Curtain { offset, .. } if i.perp_dot(j) < 0.0 => *offset = -*offset,
            Body::Object { angle, flip, .. } | Body::Mesh { angle, flip, .. } => {
                // 変換後の「背面の向き」から、新しい角度を求める
                let back = DVec2::from_angle((*angle + 90.0).to_radians());
                *angle = tidy((i * back.x + j * back.y).to_angle().to_degrees() - 90.0);
                *flip ^= i.perp_dot(j) < 0.0;
            }
            Body::Spiral { start, turn, .. } => {
                let d = DVec2::from_angle(start.to_radians());
                *start = tidy((i * d.x + j * d.y).to_angle().to_degrees());
                if i.perp_dot(j) < 0.0 {
                    *turn = -*turn;
                }
            }
            Body::Slab { outline, holes, slope, .. } => {
                for p in outline.iter_mut().chain(holes.iter_mut().flatten()) {
                    *p = f(DVec2::from(*p)).into();
                }
                // 勾配 g は「x、y 方向に1進んだときの上がり」。板と一緒に回すので、i と j の向きに組み直す。
                let g = DVec2::from(*slope);
                // 拡大すると、同じ高さの差が長い距離に広がる
                let k = i.length_squared().max(1e-12);
                *slope = [(g.x * i.x + g.y * j.x) / k, (g.x * i.y + g.y * j.y) / k];
            }
            _ => {}
        }
    }
}

/// 後から決まった変更をまとめる。同じ項目が2回変わったら、1つの変更にする。
fn merge(changes: &mut Vec<Change>, extra: Vec<Change>) {
    let mut at: HashMap<Id, usize> = changes.iter().enumerate().map(|(n, c)| (c.id, n)).collect();
    for c in extra {
        match at.get(&c.id) {
            Some(n) => changes[*n].after = c.after,
            None => {
                at.insert(c.id, changes.len());
                changes.push(c);
            }
        }
    }
    changes.retain(|c| c.before != c.after);
}

/// 角度の計算誤差を丸め、0〜360度にそろえる
fn tidy(a: f64) -> f64 {
    ((a * 1e6).round() / 1e6).rem_euclid(360.0)
}

/// 部屋
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Room {
    pub level: Id,
    pub name: String,
    /// 壁の芯で測った輪郭
    pub outline: Vec<[f64; 2]>,
    /// 壁に囲まれた範囲から輪郭を求める部屋では、その内側の1点。壁を動かすと輪郭も変わる。
    #[serde(default)]
    pub seed: Option<[f64; 2]>,
    /// 仕上表に書く内容：床、幅木、壁、天井
    #[serde(default)]
    pub finish: [String; 4],
    /// 天井の高さ（mm）。0 なら書かない。
    #[serde(default)]
    pub ceiling: f64,
    /// 輪郭の内側の、部屋に含まない部分
    #[serde(default)]
    pub holes: Vec<Vec<[f64; 2]>>,
    /// 輪郭を求めたときの状態（region.rs の OPEN、CLOSED、SHARED）
    #[serde(default)]
    pub note: u8,
}

/// まとめて作り直せる小屋組
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Assembly {
    pub roof: Roof,
    /// 軸組の外周。長方形に架ける屋根では4点で、最初の辺が屋根の横方向になる。
    pub ring: Vec<[f64; 2]>,
    /// 桁の上端の高さ（x, y は使わない）
    pub at: Point,
    pub members: Vec<Id>,
}

/// 平面に敷く図面や画像
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Underlay {
    pub level: Id,
    /// 素材の番号
    pub asset: Id,
    /// 素材の原点（画像では左下）を置く位置
    pub at: [f64; 2],
    /// 度
    pub angle: f64,
    /// 素材の長さ1（画像では1画素、線では1mm）あたりの mm
    pub scale: f64,
    /// 濃さ 0〜1
    pub alpha: f64,
    pub shown: bool,
    /// 隠すレイヤーの番号
    #[serde(default)]
    pub off: Vec<u16>,
}

impl Underlay {
    /// 素材の座標を平面の位置に直す
    pub fn place(&self, p: DVec2) -> DVec2 {
        DVec2::from(self.at) + DVec2::from_angle(self.angle.to_radians()).rotate(p * self.scale)
    }
    pub fn local(&self, p: DVec2) -> DVec2 {
        DVec2::from_angle(-self.angle.to_radians()).rotate(p - DVec2::from(self.at)) / self.scale
    }
}

impl Room {
    /// 面積（m²）
    pub fn area(&self) -> f64 {
        (crate::region::size(&self.outline) - self.holes.iter().map(|h| crate::region::size(h)).sum::<f64>()) / 1e6
    }
    /// 名前を書く位置。へこんだ形や穴のある形でも部屋の内側になるように、最も広い横幅の中央にする。
    pub fn center(&self) -> DVec2 {
        let r: Vec<DVec2> = self.outline.iter().map(|p| DVec2::from(*p)).collect();
        let (lo, hi) = r.iter().fold((DVec2::MAX, DVec2::MIN), |(l, h), p| (l.min(*p), h.max(*p)));
        let mid = (lo + hi) / 2.0;
        let mut best = (0.0, mid);
        for k in [0.5, 0.42, 0.58, 0.33, 0.67, 0.25, 0.75] {
            let y = lo.y + (hi.y - lo.y) * k;
            // 高さ y の水平線を部屋の輪郭で切り、部屋の内側にある区間（左端, 右端）を集める
            let mut spans = crate::roof::clip_line(&r, DVec2::new(0.0, y), DVec2::X);
            for h in &self.holes {
                let h: Vec<DVec2> = h.iter().map(|p| DVec2::from(*p)).collect();
                for (c, d) in crate::roof::clip_line(&h, DVec2::new(0.0, y), DVec2::X) {
                    // 穴に掛かる部分 (c, d) を抜き、左に残る区間と右に残る区間に分ける
                    spans = spans.into_iter().flat_map(|(a, b)| [(a, b.min(c)), (a.max(d), b)]).filter(|s| s.1 > s.0).collect();
                }
            }
            for (a, b) in spans {
                // ほぼ同じ幅なら、中央に近い高さを優先する
                if b - a > best.0 * 1.15 {
                    best = (b - a, DVec2::new((a + b) / 2.0, y));
                }
            }
        }
        best.1
    }
}

/// 同じ部材の組を、複数の場所に置いたもの（group.rs）
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub name: String,
    pub copies: Vec<Place>,
}

/// グループの写しの1つ。members の並びは、どの写しでも対応する。
/// 平面では、組の座標を flip なら左右反転し、angle 度回してから at へ移した位置にある。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub level: Id,
    pub at: [f64; 2],
    pub angle: f64,
    pub flip: bool,
    /// 階からの高さのずれ
    pub dz: f64,
    pub members: Vec<Id>,
}

/// 保存した視点
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Scenery {
    pub name: String,
    pub eye: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    /// 隠している分類、3Dの範囲（0 全体、1 切断、2 この階だけ）と、その階
    pub hidden: u32,
    pub range: u8,
    pub level: Id,
    /// レンズや日時など。3Dの画面で保存した視点では None。
    #[serde(default)]
    pub shot: Option<crate::render::Settings>,
}

/// 部材の動き。members の部材を、時刻ごとに決めた距離だけ、まとめて平行移動する。
/// ファイルには動く前の位置を保存し、図面、数量表、IFC もその位置で作る。動いた位置は、3Dとレンダリングだけに使う。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Motion {
    pub name: String,
    pub members: Vec<Id>,
    /// 時刻の順
    pub poses: Vec<Pose>,
}

/// ある時刻での、動く前の位置からのずれ（mm）
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Pose {
    /// 動きの始まりからの時間（秒）
    pub at: f64,
    pub shift: [f64; 3],
}

impl Motion {
    /// 時刻 t でのずれ（mm）。決めた時刻の間は、動き始めと止まる前がゆっくりになるようにつなぐ。
    pub fn shift(&self, t: f64) -> DVec3 {
        // n は、t より後にある最初の時刻。なければ動き終わっているので、最後の位置を返す。
        let Some(n) = self.poses.iter().position(|p| p.at > t) else { return self.poses.last().map_or(DVec3::ZERO, |p| p.shift.into()) };
        let (a, b) = (&self.poses[n.saturating_sub(1)], &self.poses[n]);
        let k = if b.at > a.at { ((t - a.at) / (b.at - a.at)).clamp(0.0, 1.0) } else { 0.0 };
        // k は a から b までの進み具合（0〜1）。k²(3−2k) に直すと、0 と 1 の近くで変化が緩やかになる。
        DVec3::from(a.shift).lerp(b.shift.into(), k * k * (3.0 - 2.0 * k))
    }

    /// 動き終わる時刻（秒）
    pub fn end(&self) -> f64 {
        self.poses.last().map_or(0.0, |p| p.at)
    }
}

/// 敷地の位置と向き、取り込んだ IFC の情報
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Site {
    /// 度
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    /// 建物の +y が、真北から東へ傾いている角度（度）
    pub north: f64,
    /// 元にしたデータの出典。書き出す IFC にも入れる。
    pub source: String,
    /// 取り込んだ IFC にあった、敷地の説明の原文。出典とは限らない。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// 取り込んだファイルの名前
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub file: String,
    /// 取り込んだ IFC のプロジェクトの GlobalId。設計を変えて書き出し直しても、普通は変わらない。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub project: String,
}

impl Site {
    /// 形式9までは、取り込んだファイルの名前を出典の欄に入れていた。今の欄に移す。
    fn updated(mut self) -> Site {
        if self.file.is_empty() && self.source.to_lowercase().ends_with(".ifc") {
            self.file = std::mem::take(&mut self.source);
        }
        self
    }
}

/// 建物のファイルに保存する項目。Data の表と1対1に対応する。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Item {
    Level(Level),
    Grid(Grid),
    Type(Type),
    Element(Element),
    Dim(Dim),
    Room(Room),
    Roof(Assembly),
    Asset(Asset),
    Underlay(Underlay),
    Group(Group),
    Scenery(Scenery),
    Paint(Paint),
    Site(Site),
    Motion(Motion),
}

impl Item {
    pub fn element(&self) -> Option<&Element> {
        if let Item::Element(e) = self { Some(e) } else { None }
    }
}

/// 項目1つの変更。before が None なら追加、after が None なら削除を表す。
/// 前後の両方を持つので、入れ替えるだけで元に戻す変更になる。
/// 同じ変更を、保存（save.rs）、履歴、立体の更新（derive.rs の Model::update）に使う。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Change {
    pub id: Id,
    pub before: Option<Item>,
    pub after: Option<Item>,
}

/// 建物の全データ。種類ごとの表で、キーは番号。編集するときは直接書き換えず、履歴と保存に残るように Doc::commit を通す。
#[derive(Default, Clone)]
pub struct Data {
    pub levels: BTreeMap<Id, Level>,
    pub grids: BTreeMap<Id, Grid>,
    pub types: BTreeMap<Id, Type>,
    pub elements: IdMap<Element>,
    pub dims: BTreeMap<Id, Dim>,
    pub rooms: BTreeMap<Id, Room>,
    pub roofs: BTreeMap<Id, Assembly>,
    pub assets: BTreeMap<Id, Asset>,
    pub underlays: BTreeMap<Id, Underlay>,
    pub groups: BTreeMap<Id, Group>,
    pub scenes: BTreeMap<Id, Scenery>,
    pub paints: BTreeMap<Id, Paint>,
    pub sites: BTreeMap<Id, Site>,
    pub motions: BTreeMap<Id, Motion>,
}

impl Data {
    /// 番号 id の項目を探す。番号は階、符号、部材などをまたいだ通し番号で、同じ番号が2つの表に入ることはない。
    /// そのため、表を順に調べて、最初に見つかったものを返せばよい。
    fn get(&self, id: Id) -> Option<Item> {
        (self.levels.get(&id).cloned().map(Item::Level))
            .or_else(|| self.grids.get(&id).cloned().map(Item::Grid))
            .or_else(|| self.types.get(&id).cloned().map(Item::Type))
            .or_else(|| self.elements.get(&id).cloned().map(Item::Element))
            .or_else(|| self.dims.get(&id).copied().map(Item::Dim))
            .or_else(|| self.rooms.get(&id).cloned().map(Item::Room))
            .or_else(|| self.roofs.get(&id).cloned().map(Item::Roof))
            .or_else(|| self.assets.get(&id).cloned().map(Item::Asset))
            .or_else(|| self.underlays.get(&id).cloned().map(Item::Underlay))
            .or_else(|| self.groups.get(&id).cloned().map(Item::Group))
            .or_else(|| self.scenes.get(&id).cloned().map(Item::Scenery))
            .or_else(|| self.paints.get(&id).cloned().map(Item::Paint))
            .or_else(|| self.sites.get(&id).cloned().map(Item::Site))
            .or_else(|| self.motions.get(&id).cloned().map(Item::Motion))
    }

    /// 番号 id の項目を書き換える。item が None なら消す。
    fn set(&mut self, id: Id, item: Option<Item>) {
        match item {
            Some(Item::Level(v)) => drop(self.levels.insert(id, v)),
            Some(Item::Grid(v)) => drop(self.grids.insert(id, v)),
            Some(Item::Type(v)) => drop(self.types.insert(id, v)),
            Some(Item::Element(v)) => drop(self.elements.insert(id, v)),
            Some(Item::Dim(v)) => drop(self.dims.insert(id, v)),
            Some(Item::Room(v)) => drop(self.rooms.insert(id, v)),
            Some(Item::Roof(v)) => drop(self.roofs.insert(id, v)),
            Some(Item::Asset(v)) => {
                v.register();
                self.assets.insert(id, v);
            }
            Some(Item::Underlay(v)) => drop(self.underlays.insert(id, v)),
            Some(Item::Group(v)) => drop(self.groups.insert(id, v)),
            Some(Item::Scenery(v)) => drop(self.scenes.insert(id, v)),
            Some(Item::Paint(v)) => drop(self.paints.insert(id, v)),
            Some(Item::Site(v)) => drop(self.sites.insert(id, v.updated())),
            Some(Item::Motion(v)) => drop(self.motions.insert(id, v)),
            None => {
                self.levels.remove(&id);
                self.grids.remove(&id);
                self.types.remove(&id);
                self.elements.remove(&id);
                self.dims.remove(&id);
                self.rooms.remove(&id);
                self.roofs.remove(&id);
                self.assets.remove(&id);
                self.underlays.remove(&id);
                self.groups.remove(&id);
                self.scenes.remove(&id);
                self.paints.remove(&id);
                self.sites.remove(&id);
                self.motions.remove(&id);
            }
        }
    }

    /// 点の高さ（mm）：階の高さと、そこからの差の合計
    pub fn z(&self, p: &Point) -> f64 {
        self.levels.get(&p.level).map_or(0.0, |l| l.z) + p.dz
    }
    /// 点の位置（mm）。高さは、階からの差ではなく、建物の原点から測った値に直す。
    pub fn at(&self, p: &Point) -> DVec3 {
        DVec3::new(p.x, p.y, self.z(p))
    }
    /// 低い順の階
    pub fn sorted_levels(&self) -> Vec<(Id, &Level)> {
        let mut v: Vec<_> = self.levels.iter().map(|(i, l)| (*i, l)).collect();
        v.sort_by(|a, b| a.1.z.total_cmp(&b.1.z));
        v
    }
    /// n 階上（負なら下）の階
    pub fn level_above(&self, id: Id, n: i32) -> Option<Id> {
        let v = self.sorted_levels();
        let i = v.iter().position(|l| l.0 == id)? as i32 + n;
        v.get(usize::try_from(i).ok()?).map(|l| l.0)
    }
    /// 高さ z に最も近い、z 以下の階を基準にした点。z より下に階がなければ最下階。
    pub fn point_at(&self, p: DVec3) -> Point {
        let v = self.sorted_levels();
        let l = v.iter().rev().find(|l| l.1.z <= p.z + 0.5).or(v.first());
        let (level, z) = l.map_or((0, 0.0), |l| (l.0, l.1.z));
        Point { x: p.x, y: p.y, level, dz: p.z - z }
    }
}

// ---- 保存 ----

/// ファイルの全項目を読む。JSON を値に変換するのに時間がかかるので、数MBずつためて、並列に変換する。
fn items(db: &Connection) -> Result<Data> {
    const PART: usize = 4 << 20;
    let mut data = Data::default();
    let mut q = db.prepare("SELECT id, json FROM items")?;
    let mut rows = q.query([])?;
    // ためた JSON と、項目ごとの番号、終わりの位置
    let (mut text, mut ends): (String, Vec<(Id, usize)>) = Default::default();
    loop {
        let row = rows.next()?;
        if let Some(r) = row {
            text.push_str(r.get_ref(1)?.as_str()?);
            ends.push((r.get(0)?, text.len()));
            if text.len() < PART {
                continue;
            }
        }
        let last = row.is_none();
        let made: Vec<Item> = (0..ends.len())
            .into_par_iter()
            .map(|k| {
                let ((id, end), from) = (ends[k], if k == 0 { 0 } else { ends[k - 1].1 });
                // k 番目の項目は、前の項目の終わりから自分の終わりまでの部分
                serde_json::from_str(&text[from..end]).with_context(|| format!("このバージョンでは読めない内容がある（番号 {id}）"))
            })
            .collect::<Result<_>>()?;
        ends.drain(..).zip(made).for_each(|((id, _), item)| data.set(id, Some(item)));
        text.clear();
        if last {
            return Ok(data);
        }
    }
}

/// 開いている建物。変更は commit を通し、データの書き換え、履歴、保存を一緒に進める。
pub struct Doc {
    pub data: Data,
    pub path: PathBuf,
    next: Id,
    /// ファイルごとに決まる値。IFC の GlobalId の元にする。
    pub uid: u64,
    /// 操作の名前。先頭から cursor 個が適用済み。
    labels: Vec<String>,
    cursor: usize,
    /// labels の先頭より前にある履歴の数
    base: usize,
    /// 開いたときに隠れていた、分類（ビットごと）と符号
    pub veil: (u32, Vec<Id>),
    /// 保存するスレッドへの送信側。読むだけで開いたときは None。
    writer: Option<Sender<Message>>,
    thread: Option<std::thread::JoinHandle<()>>,
    status: Status,
    /// 書き込みを終えた後に外れるように、thread より後に置く
    _lock: Option<Lock>,
}

impl Doc {
    /// ファイルを開く。なければ作る。開いている間は、ほかの画面から開けない。
    pub fn open(path: &Path) -> Result<Doc> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let lock = Lock::take(path)?;
        let db = save::open(path)?;
        let mut doc = Self::load(path, &db)?;
        let (tx, rx) = channel();
        let (status, file) = (doc.status.clone(), path.to_owned());
        doc.thread = Some(std::thread::spawn(move || save::write_loop(db, file, rx, &status)));
        (doc.writer, doc._lock) = (Some(tx), Some(lock));
        Ok(doc)
    }

    /// 内容を読むだけで開く。編集中のファイルでもよい。変更しても、ファイルには書かない。
    pub fn view(path: &Path) -> Result<Doc> {
        anyhow::ensure!(path.exists(), "{} がない", path.display());
        Self::load(path, &save::connect(path)?)
    }

    /// ファイルの全項目と、元に戻すための履歴を読む
    fn load(path: &Path, db: &Connection) -> Result<Doc> {
        let data = items(db)?;
        let meta = |key: &str| -> Result<Option<i64>> {
            Ok(db.query_row("SELECT value FROM meta WHERE key = ?", [key], |r| r.get(0)).optional()?)
        };
        let (next, cursor) = (meta("next")?.unwrap_or(1) as Id, meta("cursor")?.unwrap_or(0).max(0) as usize);
        let uid = match meta("uid")? {
            Some(v) => v as u64,
            None => {
                use std::hash::{BuildHasher, Hasher};
                let v = std::collections::hash_map::RandomState::new().build_hasher().finish();
                db.execute("INSERT INTO meta VALUES ('uid', ?)", [v as i64])?;
                v
            }
        };
        let rows = db
            .prepare("SELECT seq, label FROM history ORDER BY seq")?
            .query_map([], |r| Ok((r.get::<_, i64>(0)? as usize, r.get(1)?)))?
            .collect::<rusqlite::Result<Vec<(usize, String)>>>()?;
        // 履歴の途中が抜けていたら、今の位置を含む、続いている部分だけを使う
        let mut from = 0;
        let mut to = rows.len();
        for i in 1..rows.len() {
            if rows[i].0 != rows[i - 1].0 + 1 {
                if rows[i].0 <= cursor {
                    from = i;
                } else {
                    to = to.min(i);
                }
            }
        }
        // ファイルの中の番号（seq）は1から始まる通し番号。使わない前の部分の数を base とし、
        // メモリでは、残した部分だけを 1、2、3… と数える。
        // 例：seq の 101〜150 を使うなら base は 100。ファイルの cursor が 130 なら、ここでは 30 になる。
        let base = rows.get(from).map_or(cursor, |r| r.0 - 1);
        let labels: Vec<String> = rows.into_iter().take(to).skip(from).map(|r| r.1).collect();
        let cursor = cursor.saturating_sub(base).min(labels.len());
        Ok(Doc { data, path: path.into(), next, uid, cursor, labels, base, veil: save::hidden(db)?, writer: None, thread: None, status: Status::default(), _lock: None })
    }

    /// 保存できていないときの理由
    pub fn trouble(&self) -> Option<String> {
        self.status.lock().unwrap().clone()
    }

    /// ここまでの変更を書き終えるまで待つ
    #[cfg(test)]
    pub fn sync(&self) {
        let (tx, rx) = channel();
        self.send(Message::Load { seq: 0, reply: tx });
        let _ = rx.recv();
    }

    pub fn new_id(&mut self) -> Id {
        self.next += 1;
        self.next - 1
    }

    /// 確定前の表示のために仮の部材を作る。使ったIDは元に戻す。
    pub fn dry<T>(this: &mut T, doc: impl Fn(&mut T) -> &mut Doc, f: impl FnOnce(&mut T)) {
        let next = doc(this).next;
        f(this);
        doc(this).next = next;
    }

    /// 隠している分類と符号を、次に開いたときのために書く
    pub fn keep_hidden(&self, roles: u32, types: Vec<Id>) {
        self.send(Message::Hide(roles, types));
    }

    /// 保存するスレッドに渡す。書き終わるのを待たないので、操作は止まらない。
    /// 読むだけで開いたときは、そのスレッドがないので何もしない。
    fn send(&self, m: Message) {
        if self.writer.as_ref().is_some_and(|w| w.send(m).is_err()) {
            *self.status.lock().unwrap() = Some("保存処理が止まっています。写しを保存できないため、アプリを開き直してください".into());
        }
    }

    /// 変更を適用して記録する。実際に変わった分だけを返す。
    /// 変更に伴って決まる内容（部屋の輪郭など）も求め、1回の操作として一緒に記録する。
    ///
    /// 1. データを書き換え、前と後の値を changes に残す
    /// 2. その変更によって決まる内容も書き換え、同じ changes にまとめる
    /// 3. 履歴に加える。元に戻した後なら、やり直せる分は消える
    /// 4. 保存するスレッドに渡す
    ///
    /// 返した changes は、立体の更新（Model::update）などにそのまま渡す。
    pub fn commit(&mut self, label: &str, items: Vec<(Id, Option<Item>)>) -> Arc<Vec<Change>> {
        let mut changes: Vec<Change> = Vec::with_capacity(items.len());
        self.apply(items, &mut changes);
        // グループの写しをそろえてから、その壁で部屋の輪郭などを求める
        for step in [crate::group::follow, crate::region::follow] {
            let more = step(&self.data, &changes);
            if !more.is_empty() {
                let mut extra = vec![];
                self.apply(more, &mut extra);
                merge(&mut changes, extra);
            }
        }
        let changes = Arc::new(changes);
        if changes.is_empty() {
            return changes;
        }
        // 元に戻した後に新しい操作をしたら、その先の「やり直し」は成り立たないので消す
        self.labels.truncate(self.cursor);
        self.labels.push(label.into());
        self.cursor += 1;
        self.send(Message::Apply(Record { changes: changes.clone(), label: Some(label.into()), cursor: (self.base + self.cursor) as i64, next: self.next }));
        changes
    }

    /// 項目を書き換え、値が変わったものだけを changes に加える
    fn apply(&mut self, items: Vec<(Id, Option<Item>)>, changes: &mut Vec<Change>) {
        for (id, after) in items {
            let before = self.data.get(id);
            if before == after {
                continue;
            }
            self.data.set(id, after.clone());
            changes.push(Change { id, before, after });
        }
    }

    pub fn undo_label(&self) -> Option<&str> {
        self.cursor.checked_sub(1).map(|i| self.labels[i].as_str())
    }
    pub fn redo_label(&self) -> Option<&str> {
        self.labels.get(self.cursor).map(String::as_str)
    }

    /// 元に戻す（forward が false）、またはやり直す。変更内容をディスクから読む。
    pub fn travel(&mut self, forward: bool) -> Result<Arc<Vec<Change>>> {
        // cursor は「適用済みの操作の数」。やり直すのは次の操作、元に戻すのは最後に適用した操作。
        let seq = if forward { self.cursor + 1 } else { self.cursor };
        if seq == 0 || seq > self.labels.len() {
            return Ok(Default::default());
        }
        if self.trouble().is_some() {
            return Err(save::refused());
        }
        let (tx, rx) = channel();
        self.send(Message::Load { seq: (self.base + seq) as i64, reply: tx });
        let mut changes = rx.recv().map_err(|_| anyhow!("履歴を読めない"))??;
        // 元に戻すときは、変更前と変更後を入れ替え、記録と逆の順に適用する。
        // 入れ替えた後は、やり直すときと同じ処理で済む。
        if !forward {
            changes.reverse();
            for c in &mut changes {
                std::mem::swap(&mut c.before, &mut c.after);
            }
        }
        let changes = Arc::new(changes);
        for c in changes.iter() {
            self.data.set(c.id, c.after.clone());
        }
        // 書き換えた内容と新しい位置を保存する。label がないので、履歴には加わらない。
        self.cursor = if forward { seq } else { seq - 1 };
        self.send(Message::Apply(Record { changes: changes.clone(), label: None, cursor: (self.base + self.cursor) as i64, next: self.next }));
        Ok(changes)
    }

    /// 別の場所へ写しを保存する
    pub fn copy_to(&self, to: &Path) -> Result<()> {
        if self.trouble().is_some() {
            return Err(save::refused());
        }
        let (tx, rx) = channel();
        self.send(Message::Copy { to: to.into(), reply: tx });
        rx.recv().map_err(|_| anyhow!("保存処理が止まっている"))?
    }
}

impl Drop for Doc {
    /// 残りの書き込みを終えてから閉じる
    fn drop(&mut self) {
        self.writer = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn temp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("light-bim-{name}-{}.lbim", std::process::id()));
        for s in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{s}", p.display()));
        }
        p
    }

    fn level(z: f64) -> Option<Item> {
        Some(Item::Level(Level { name: "L".into(), z }))
    }

    /// 何回かに分けて並列に読んでも、内容は変わらず、読めない項目があれば、その番号を知らせる
    #[test]
    fn large_files_are_read_in_parallel() {
        let p = temp("parallel");
        let mut d = Doc::open(&p).unwrap();
        // 1回にまとめて読む量（4MB）を超える長さにする
        let name = |i: u64| format!("{i} {}", "あ".repeat(2000));
        let items = (0..1500u64).map(|i| (d.new_id(), Some(Item::Level(Level { name: name(i), z: i as f64 })))).collect();
        d.commit("階", items);
        let want = d.data.levels.clone();
        drop(d);
        assert!(Doc::open(&p).unwrap().data.levels == want);
        let id = *want.keys().nth(1200).unwrap();
        Connection::open(&p).unwrap().execute("UPDATE items SET json = '{\"未知\":1}' WHERE id = ?", [id]).unwrap();
        let e = Doc::open(&p).err().map(|e| format!("{e:#}")).unwrap();
        assert!(e.contains(&format!("番号 {id}")), "{e}");
    }

    #[test]
    fn undo_works_after_reopening_and_new_edit_discards_redo() {
        let path = temp("undo");
        let id;
        {
            let mut d = Doc::open(&path).unwrap();
            id = d.new_id();
            d.commit("階を追加", vec![(id, level(0.0))]);
            d.commit("階高を変更", vec![(id, level(3000.0))]);
            assert!(d.commit("変化なし", vec![(id, level(3000.0))]).is_empty());
        }
        let mut d = Doc::open(&path).unwrap();
        assert_eq!(d.data.levels[&id].z, 3000.0);
        assert_eq!(d.undo_label(), Some("階高を変更"));
        d.travel(false).unwrap();
        assert_eq!(d.data.levels[&id].z, 0.0);
        d.travel(false).unwrap();
        assert!(d.data.levels.is_empty());
        assert!(d.travel(false).unwrap().is_empty(), "これ以上は戻らない");
        d.travel(true).unwrap();
        assert_eq!(d.redo_label(), Some("階高を変更"));
        d.commit("別の変更", vec![(id, level(500.0))]);
        assert_eq!(d.redo_label(), None);
        drop(d);
        let d = Doc::open(&path).unwrap();
        assert_eq!((d.data.levels[&id].z, d.undo_label()), (500.0, Some("別の変更")));
        assert!(d.trouble().is_none());
        let copy = temp("copy");
        d.copy_to(&copy).unwrap();
        assert_eq!(Doc::open(&copy).unwrap().data.levels[&id].z, 500.0);
    }

    #[test]
    fn mirror_and_rotation_transform_slope_offset_and_roll() {
        let p = |x, y| Point { x, y, level: 0, dz: 0.0 };
        let mut slab = Element {
            ty: 0,
            body: Body::Slab { at: p(1.0, 0.0), outline: vec![[0.0, 0.0], [2.0, 0.0], [2.0, 1.0]], holes: vec![], slope: [0.4, 0.0] },
        };
        slab.map_xy(|p| DVec2::new(-p.y, p.x)); // 90度回転
        let Body::Slab { slope, outline, .. } = &slab.body else { unreachable!() };
        assert!((slope[1] - 0.4).abs() < 1e-9 && slope[0].abs() < 1e-9);
        assert_eq!(outline[1], [0.0, 2.0]);
        let mut wall = Element {
            ty: 0,
            body: Body::Wall { a: p(0.0, 0.0), b: p(5.0, 0.0), top: p(0.0, 0.0), offset: 50.0, openings: vec![], bulge: 0.5, attach: false, lean: 0.0 },
        };
        wall.map_xy(|p| DVec2::new(-p.x, p.y)); // 左右反転
        let Body::Wall { offset, bulge, .. } = wall.body else { unreachable!() };
        assert_eq!((offset, bulge), (-50.0, -0.5));
    }
}
