//! 編集の状態と操作。標準の画面は native/ の Swift で、native.rs がつなぐ。
//!
//! - Swift の画面に出す項目：page.rs、pages.rs、asks.rs と、render.rs・drawings.rs・viewer.rs などの末尾
//! - 作図面の中（両方の画面で使う）：viewport.rs、tools.rs、gestures.rs、lines.rs
//! - egui の画面（操作の自動確認と、コマンドで直接開いたときに使う）：shell.rs、panels.rs、editor.rs、options.rs
//!
//! 操作が画面に反映されるまで
//! 1. メニューやキーは Action になり、App::run に入る。作図面のクリックは tools.rs の App::click に入る
//! 2. 建物を変える操作は、変更する項目の一覧（Items）を作り、App::commit に渡す
//! 3. App::commit は、Doc::commit でデータと保存を進め、App::applied で立体（Model::update）と選択を直す
//! 4. 次に画面を描くとき、Engine が変わった部材だけを GPU へ送る

mod asks;
mod choices;
mod drawings;
mod editor;
mod page;
mod pages;
mod gestures;
mod groups;
mod later;
mod lines;
mod models;
mod motion;
mod native;
mod options;
mod pace;
mod panels;
mod render;
mod shell;
mod tables;
mod theme;
mod tools;
mod underlay;
mod viewer;
mod viewport;

pub use shell::{Headless, run};

use crate::build::{self, Builder, Items, RoofKind, StairShape, Template, Twist};
use crate::camera::Camera;
use crate::derive::Model;
use crate::doc::*;
use crate::edit;
use crate::engine::{Config, Engine, Gpu, Look, NO_CLIP, View};
use crate::ids::Selection;
use crate::ifc_read::How;
use crate::path::Path as Curve;
use crate::region::Region;
use crate::render::World;
use crate::scene::Scene;
use anyhow::Result;
use glam::{DVec2, DVec3, Vec2, Vec3};
use later::{Got, Later};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Weak;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
pub use gestures::{Hand, Speed};
pub use models::{guess, standing};
pub use pace::Pace;
use tools::{FLOORS, Snap, UPSIDE_DOWN, set_ends};

pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// 道具。名前、キー、手順の案内は Tool::ALL にある。
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Tool {
    Select,
    Column,
    Beam,
    Slant,
    Wall,
    Slab,
    Footing,
    Stair,
    Opening,
    Spread,
    Roof,
    Move,
    Copy,
    Curtain,
    Dim,
    Object,
    Railing,
    Room,
    Void,
    Trim,
    Parallel,
    Split,
    Underlay,
    Turn,
    Mirror,
    Line,
}

/// 道具の並べ方
const GROUPS: [(&str, &[Tool]); 4] = [
    ("編集", &[Tool::Select, Tool::Move, Tool::Copy, Tool::Turn, Tool::Mirror, Tool::Parallel, Tool::Trim, Tool::Split]),
    ("躯体", &[Tool::Column, Tool::Beam, Tool::Wall, Tool::Slab, Tool::Slant, Tool::Footing, Tool::Stair, Tool::Roof, Tool::Spread, Tool::Void]),
    ("建具と部品", &[Tool::Opening, Tool::Curtain, Tool::Railing, Tool::Object]),
    ("記入", &[Tool::Room, Tool::Dim, Tool::Line, Tool::Underlay]),
];

impl Tool {
    /// (ツール, 名前, キー, 別名, 点ごとの案内)
    const ALL: [(Tool, &str, egui::Key, &str, &[&str]); 26] = {
        use egui::Key::*;
        [
            (Tool::Select, "選択", V, "select せんたく", &["クリックで選択、ドラッグで範囲選択（左から右：完全に入るもの／右から左：掛かるもの）"]),
            (Tool::Column, "柱", C, "column post はしら 間柱", &["柱の位置をクリック（上の階まで立ちます）"]),
            (Tool::Beam, "梁", B, "beam girder はり 大梁 小梁 土台 桁 母屋 基礎梁", &["始点をクリック", "終点をクリック、または長さを入力して Enter"]),
            (Tool::Slant, "斜材", X, "brace slant しゃざい 筋かい すじかい ブレース 垂木 斜め柱", &["下の端をクリック", "上の端をクリック（平面では上の階の高さになります）"]),
            (Tool::Wall, "壁", K, "wall かべ 耐震壁 基礎立上り", &["始点をクリック", "終点をクリック、または長さを入力して Enter"]),
            (Tool::Slab, "床", F, "slab floor ゆか スラブ べた基礎 屋根面", &["最初の角をクリック", "次の角をクリック（多角形は Enter で閉じます）"]),
            (Tool::Footing, "独立基礎", J, "footing きそ フーチング", &["基礎の位置をクリック"]),
            (Tool::Stair, "階段", T, "stair かいだん", &["上り始めをクリック", "上り終わりをクリック"]),
            (Tool::Opening, "開口", O, "opening window door かいこう 窓 ドア", &["壁の上をクリック"]),
            (Tool::Spread, "割付", R, "array spread わりつけ 根太 垂木 間柱 小梁", &["1本目の線の始点", "1本目の線の終点", "2本目の線の始点（1本目の始点と結ばれる側）", "2本目の線の終点"]),
            (Tool::Roof, "小屋組", Y, "roof やね 屋根 切妻 片流れ 寄棟 ヴォールト", &["軸組の外周の角をクリック", "反対側の角をクリック（多角形では順に角をクリックし、Enter で閉じます）"]),
            (Tool::Move, "移動", G, "move いどう", &["基準点をクリック", "移動先をクリック、または距離を入力して Enter"]),
            (Tool::Copy, "複写", P, "copy ふくしゃ コピー", &["基準点をクリック", "複写先をクリック、または距離を入力して Enter"]),
            (Tool::Curtain, "CW", L, "curtain wall カーテンウォール ガラス がらす", &["カーテンウォールの始点をクリック", "終点をクリック、または長さを入力して Enter"]),
            (Tool::Dim, "寸法", M, "dimension すんぽう", &["測る点をクリック", "もう1つの点をクリック", "寸法線を置く位置をクリック（図面のPDFにも載ります）"]),
            (Tool::Object, "部品", N, "object furniture かぐ 家具 設備 照明 植栽 車 人物 キッチン トイレ", &["置く位置をクリック（スペースキーで90度回転、壁の近くでは壁に沿います）"]),
            (Tool::Railing, "手すり", H, "railing てすり 柵", &["始点をクリック", "終点をクリック、または長さを入力して Enter"]),
            (Tool::Room, "部屋", Z, "room へや 面積 部屋名", &["部屋の角をクリック（壁の芯で測ります）", "反対側の角をクリック（多角形では順にクリックし、Enter で閉じます）"]),
            (Tool::Void, "床の穴", U, "void hole ふきぬけ 吹き抜け 床の開口 ゆかのあな", &["穴の角をクリック（この階の床と天井にあきます）", "反対側の角をクリック（多角形では順にクリックし、Enter で閉じます）"]),
            (Tool::Trim, "トリム", I, "trim extend えんちょう せつだん 延長切断 延長 切断 角", &["境界にする部材か通り芯をクリック", "延ばすか切る部材の、残す側をクリック"]),
            (Tool::Parallel, "平行", Num1, "offset parallel へいこう オフセット 平行複写", &["部材の、写したい側をクリック"]),
            (Tool::Split, "分割", Num2, "split ぶんかつ 分ける", &["部材を分ける位置をクリック"]),
            (Tool::Underlay, "下図", Num3, "underlay したず 画像 PDF DXF なぞる 縮尺", &["下図の上で、長さの分かる線の端をクリック", "反対側の端をクリックし、実際の長さを入力して Enter"]),
            (Tool::Turn, "回転", Num4, "rotate turn かいてん 角度 円形 配列 回す", &["回転の中心をクリック"]),
            (Tool::Mirror, "反転", Num5, "mirror flip はんてん 鏡 対称", &["対称の軸の1点目をクリック", "軸の2点目をクリック"]),
            (Tool::Line, "線", E, "line せん 作図線 補助線 破線 一点鎖線", &["始点をクリック", "終点をクリック、または長さを入力して Enter（続けて描けます。Esc で終わります）"]),
        ]
    };

    fn info(self) -> &'static (Tool, &'static str, egui::Key, &'static str, &'static [&'static str]) {
        &Self::ALL[self as usize]
    }

    /// このツールで置ける符号か
    fn fits(self, t: &Type) -> bool {
        use Role::*;
        let plate = matches!(t.section, Section::Plate { .. });
        match self {
            Tool::Column => matches!(t.role, Column | Stud | Pipe) && !plate,
            Tool::Beam => matches!(t.role, Girder | Beam | Sill | Purlin | Footing | Trim | Pipe) && !plate,
            Tool::Slant => matches!(t.role, Brace | Rafter | Column | Girder | Beam | Purlin | Trim | Pipe) && !plate,
            Tool::Object => t.part.is_some() || t.model.is_some(),
            Tool::Railing => t.role == Railing,
            Tool::Spread => matches!(t.role, Column | Girder | Beam | Sill | Stud | Brace | Purlin | Rafter | Trim | Pipe) && !plate,
            Tool::Wall => matches!(t.role, Wall | Footing) && plate,
            Tool::Slab => matches!(t.role, Floor | Roof | Footing | Ceiling | Site) && plate,
            Tool::Footing => t.role == Footing && matches!(t.section, Section::Rect { .. } | Section::Round { .. }),
            Tool::Stair => t.role == Stair && plate,
            Tool::Curtain => t.role == Curtain,
            Tool::Line => t.role == Line,
            _ => true,
        }
    }

    /// ツールを最初に使うときの符号
    fn default_type(self) -> &'static str {
        match self {
            Tool::Column => "C1",
            Tool::Beam => "G1",
            Tool::Slant => "筋かい",
            Tool::Wall => "W18",
            Tool::Slab => "S18",
            Tool::Footing => "F1 独立基礎",
            Tool::Stair => "ST15",
            Tool::Spread => "B1",
            Tool::Curtain => "CW1 アルミ",
            Tool::Object => "机",
            Tool::Railing => "手すり",
            _ => "",
        }
    }
}

/// 道具ごとの作図の設定。次に描く部材に使い、描いた後の部材には影響しない。
#[derive(Clone, Debug)]
pub struct Options {
    /// スナップの刻み（mm）
    pub step: f64,
    /// 梁を上の階の高さに架ける
    pub upper: bool,
    /// 柱、壁、カーテンウォールの下端と上端を、作業中の階と次の階の高さからずらす量
    pub post: [f64; 2],
    pub wall: [f64; 2],
    pub glass: [f64; 2],
    /// 床の描き方
    pub shape: Shape,
    /// 梁・壁・カーテンウォール・多角形の床の辺を、円弧で描く
    pub arc: bool,
    /// 梁と斜材を上に反らせる高さ（矢高）
    pub rise: f64,
    /// 方立と無目の間隔
    pub curtain: (f64, f64),
    /// 独立基礎のせい
    pub depth: f64,
    /// 壁の芯からのずれ
    pub offset: f64,
    pub stair: f64,
    /// 階段の段数。0 なら自動で決める。
    pub stair_steps: u32,
    pub stair_shape: StairShape,
    /// L字・折り返しで左へ曲がる。らせんでは左回り。
    pub stair_left: bool,
    /// 階段に手すりを付ける
    pub stair_rail: bool,
    /// らせん階段が上るまでに回る角度（度）
    pub turn: f64,
    pub rail_style: u8,
    /// 平面に描く線の種類と、紙の上での太さ（mm）
    pub line: (u8, f64),
    /// 部品の向き（度）、左右反転、床からの高さ、壁に沿わせるか
    pub angle: f64,
    pub mirror: bool,
    pub lift: f64,
    pub hug: bool,
    /// 床を階の高さからずらす量
    pub slab_dz: f64,
    /// 開口の幅、高さ、下端の高さ
    pub opening: (f64, f64, f64),
    pub fill: Fill,
    pub flip: u8,
    pub pitch: f64,
    pub ends: bool,
    pub copies: usize,
    /// 複写で、クリックした距離を回数で等分する
    pub divide: bool,
    /// 複写で並べる列の数と、列の間隔
    pub rows: usize,
    pub row_gap: f64,
    /// 回転の角度（度）。turn_points なら、2点を指して決める。
    pub turn_angle: f64,
    pub turn_points: bool,
    /// 回転と反転で、元を残して複写する
    pub keep: bool,
    /// 回転の複写で、1周を等分する
    pub circle: bool,
    pub roof: RoofKind,
    /// 寄棟の輪郭を多角形で描く
    pub roof_polygon: bool,
    pub vault_rise: f64,
    pub rib_pitch: f64,
    pub ridge_x: bool,
    pub slope: f64,
    pub eaves: f64,
    pub verge: f64,
    /// 妻壁の上端を屋根に合わせる
    pub gable: bool,
    /// 片流れの高い側を反対にする
    pub shed_flip: bool,
    /// 描く壁の上端を屋根に合わせる
    pub attach: bool,
    /// 階段の上の床に穴をあける
    pub stair_void: bool,
    /// 延長切断で、2本を角にそろえる
    pub corner: bool,
    /// 平行複写の間隔
    pub distance: f64,
    /// 壁に囲まれた範囲から部屋を作る
    pub room_auto: bool,
    /// 穴を屋根にあけて、天窓を入れる
    pub skylight: bool,
    /// 小屋組に付ける破風板・鼻隠し、雨樋、軒天
    pub edges: [bool; 3],
}

impl Options {
    /// 道具 tool で置く部材の、下端と上端のずれ。階から階までの高さで作る道具だけが持つ。
    pub(super) fn ends(&mut self, tool: Tool) -> Option<&mut [f64; 2]> {
        match tool {
            Tool::Column => Some(&mut self.post),
            Tool::Wall => Some(&mut self.wall),
            Tool::Curtain => Some(&mut self.glass),
            _ => None,
        }
    }
}

impl Default for Options {
    fn default() -> Self {
        Options {
            step: 10.0, upper: false, post: [0.0; 2], wall: [0.0; 2], glass: [0.0; 2], shape: Shape::Rect, arc: false, rise: 0.0, curtain: (1500.0, 1500.0), depth: 800.0, offset: 0.0, stair: 1200.0, stair_steps: 0, stair_shape: StairShape::Straight, stair_left: true, stair_rail: true, turn: 300.0,
            rail_style: 0, line: (0, 0.25), angle: 0.0, mirror: false, lift: 0.0, hug: true, slab_dz: 0.0,
            opening: (1600.0, 1200.0, 900.0), fill: Fill::Sliding, flip: 0, pitch: 455.0, ends: true, copies: 1, divide: false, rows: 1, row_gap: 5000.0, turn_angle: 90.0, turn_points: false, keep: false, circle: false,
            roof: RoofKind::Gable, roof_polygon: false, vault_rise: 2000.0, rib_pitch: 1820.0, ridge_x: true, slope: 4.0, eaves: 600.0, verge: 455.0,
            gable: true, shed_flip: false, attach: false, stair_void: true, corner: false, distance: 910.0, room_auto: true, skylight: false, edges: [true; 3],
        }
    }
}

/// 床の描き方
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shape {
    Rect,
    Polygon,
    Circle,
}

/// 中央に表示するもの。Split は平面と3Dを左右に並べる。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Layout {
    Split,
    Plan,
    Space,
    Sheets,
    Tables,
    Render,
}

impl Layout {
    /// 作図する画面か（平面か3Dが出ているか）
    pub fn modeling(self) -> bool {
        matches!(self, Layout::Split | Layout::Plan | Layout::Space)
    }
}

/// 3Dで表示する高さの範囲
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Range {
    All,
    /// 作業中の階の床上で水平に切る
    Cut,
    /// 作業中の階だけ
    Only,
}

/// メニュー、キー、検索から選べる操作。名前とキーは Action::ALL、処理は App::run にある。
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    Tool(Tool),
    Undo,
    Redo,
    Delete,
    SelectAll,
    SelectSame,
    Invert,
    Rotate,
    MirrorX,
    MirrorY,
    CopyUp,
    Group,
    Ungroup,
    SaveView,
    Attach,
    Reverse,
    AutoRooms,
    RoomTrims,
    FloorPosts,
    GridColumns,
    GridBeams,
    GridSlabs,
    Layout(Layout),
    Range(Range),
    ShowAll,
    Fit,
    LevelUp,
    LevelDown,
    Grids,
    Quantities,
    Tables,
    Drawings,
    Render,
    Ifc,
    ViewIfc,
    OpenIfc,
    Viewer,
    SuggestViews,
    Play,
    Motions,
    LoadUnderlay,
    LoadModel,
    Check,
    New,
    Open,
    SaveCopy,
    Palette,
    Hand(gestures::Hand),
    Pace(pace::Pace),
    Speed(gestures::Speed),
}

impl Action {
    /// (操作, 名前, 別名, キーの表示)
    const ALL: [(Action, &str, &str, &str); 56] = [
        (Action::Undo, "元に戻す", "undo もどす", "⌘Z"),
        (Action::Redo, "やり直す", "redo やりなおす", "⇧⌘Z"),
        (Action::Delete, "削除", "delete さくじょ けす", "⌫"),
        (Action::SelectAll, "表示中の部材をすべて選択", "select all ぜんぶ", "⌘A"),
        (Action::SelectSame, "同じ符号の部材を選択", "same type おなじ", ""),
        (Action::Invert, "選択を反転", "invert はんてん", ""),
        (Action::Rotate, "選択を90度回転", "rotate かいてん", ""),
        (Action::MirrorX, "選択を左右反転", "mirror はんてん 鏡", ""),
        (Action::MirrorY, "選択を上下反転", "mirror はんてん 鏡", ""),
        (Action::CopyUp, "選択を上の階へ複写…", "copy level かい ふくしゃ", ""),
        (Action::Group, "選択をグループにする", "group ぐるーぷ まとめる 連動 部品化", "⌘G"),
        (Action::Ungroup, "グループを解除", "ungroup かいじょ ばらす", "⇧⌘G"),
        (Action::SaveView, "今の3Dの視点を保存", "view camera してん カメラ 構図", ""),
        (Action::Attach, "選択した壁の上端を屋根に合わせる／戻す", "attach roof つまかべ 妻壁 やね", ""),
        (Action::Reverse, "選択した壁の内と外を入れ替える", "reverse flip うちそと 反転 層", ""),
        (Action::AutoRooms, "この階の部屋をまとめて作る", "room へや 自動", ""),
        (Action::RoomTrims, "この階の幅木と廻り縁を作る", "trim baseboard はばき まわりぶち 造作", ""),
        (Action::FloorPosts, "選択した床の下に束と大引を並べる", "deck post つか おおびき デッキ", ""),
        (Action::GridColumns, "通り芯の交点すべてに柱を配置", "grid column はしら いっかつ", ""),
        (Action::GridBeams, "通り芯すべてに梁を配置", "grid beam はり いっかつ", ""),
        (Action::GridSlabs, "通り芯の区画すべてに床を配置", "grid slab ゆか いっかつ", ""),
        (Action::Layout(Layout::Split), "平面と3Dを並べる", "split ならべる", "F1"),
        (Action::Layout(Layout::Plan), "平面を表示", "plan へいめん", "⌘1"),
        (Action::Layout(Layout::Space), "3Dを表示", "3d りったい", "⌘2"),
        (Action::Range(Range::All), "3D：全体を表示", "all ぜんたい", ""),
        (Action::Range(Range::Cut), "3D：作業中の階で切断", "section cut せつだん", ""),
        (Action::Range(Range::Only), "3D：作業中の階だけを表示", "isolate かい", ""),
        (Action::ShowAll, "隠した部材をすべて表示", "show ひょうじ", ""),
        (Action::Fit, "全体が入るように表示", "fit zoom ぜんたい", "⌘0"),
        (Action::LevelUp, "1つ上の階へ", "level up うえ", "PgUp"),
        (Action::LevelDown, "1つ下の階へ", "level down した", "PgDn"),
        (Action::Grids, "通り芯を編集…", "grid とおりしん", ""),
        (Action::Quantities, "数量表", "quantity すうりょう 体積", ""),
        (Action::Drawings, "図面（PDF・DXFの書き出し）", "drawing pdf dxf cad ずめん 平面図 断面図 立面図 伏図 印刷", "⌘3"),
        (Action::Render, "レンダリング", "render パース がぞう 写真 日影 太陽", "⌘5"),
        (Action::Ifc, "IFCを書き出す…", "ifc export かきだし", ""),
        (Action::ViewIfc, "IFCを開いて見る…", "ifc open view ひらく revit archicad びゅーあ", ""),
        (Action::LoadModel, "3Dモデル（glTF）を加える…", "gltf glb model もでる 人 家具 素材 import", ""),
        (Action::Viewer, "見る画面と編集の画面を切り替える", "viewer びゅーあ みる 高画質 鑑賞", ""),
        (Action::SuggestViews, "視点の候補を作る", "view camera してん 自動 外観 室内", ""),
        (Action::Play, "動きを再生／停止", "play animation さいせい アニメーション うごき", ""),
        (Action::Motions, "部材の動き…", "motion animation うごき アニメーション 昇降 開閉", ""),
        (Action::OpenIfc, "IFCを編集用に読み込む…", "ifc import よみこみ revit archicad", ""),
        (Action::LoadUnderlay, "下図を読み込む（PDF・画像・DXF）…", "underlay pdf dxf png したず よみこみ cad", ""),
        (Action::Tables, "面積表・建具表・仕上表・層構成表", "table めんせき たてぐ しあげ ひょう 断熱", "⌘4"),
        (Action::Check, "躯体を点検…", "check てんけん 警告", ""),
        (Action::New, "新しい建物…", "new しんき", "⌘N"),
        (Action::SaveCopy, "写しを保存…", "save copy ほぞん", "⇧⌘S"),
        (Action::Hand(Hand::Trackpad), "操作をトラックパッド用にする", "trackpad gesture とらっくぱっど ゆび 指 設定", ""),
        (Action::Hand(Hand::Mouse), "操作をマウス用にする", "mouse まうす ホイール 設定", ""),
        (Action::Speed(Speed::Even), "拡大と移動の速さを標準にする", "speed はやさ ズーム 感度 設定", ""),
        (Action::Speed(Speed::Fast), "拡大と移動を速くする", "speed はやさ ズーム 感度 設定", ""),
        (Action::Speed(Speed::Faster), "拡大と移動をとても速くする", "speed はやさ ズーム 感度 設定", ""),
        (Action::Pace(Pace::Auto), "画面の動きを自動で調整する", "fps frame rate リフレッシュレート コマ数 設定", ""),
        (Action::Pace(Pace::Full), "画面の動きを常に滑らかにする", "fps frame rate リフレッシュレート コマ数 設定 60", ""),
        (Action::Pace(Pace::Half), "画面の動きを常に省電力にする", "fps frame rate リフレッシュレート コマ数 設定 30 電池 バッテリー", ""),
    ];
}

/// 開いている補助画面
#[derive(Default)]
pub struct Windows {
    palette: Option<(String, usize)>,
    grids: Option<(String, String, bool)>,
    copy_up: Option<(i32, i32, Twist)>,
    checks: Option<Vec<(Id, String)>>,
    new: bool,
    drawings: Option<drawings::Drawings>,
    pub studio: Option<render::Studio>,
    /// 階の一覧で、階高と名前を編集しているか
    levels: bool,
    /// 部材の動きの設定
    motions: bool,
    /// IFC を読み込んだ結果の説明
    pub report: Option<Vec<String>>,
    /// 加える前の3Dモデル
    pub model: Option<models::Ask>,
}

/// コピーした部材
#[derive(Clone)]
struct Clipboard {
    /// 元の建物と階
    doc: u64,
    level: Id,
    list: Vec<(Id, Element)>,
}

/// 選択した部材の集計
#[derive(Clone, Default)]
pub struct Summary {
    /// 符号ごとの数
    counts: BTreeMap<Id, usize>,
    volume: f64,
    /// 1つだけ選んだ床の、柱や梁と重なる部分の体積
    overlap: f64,
    /// 選択した部材が属する小屋組
    roof: Option<Id>,
}

/// 作図面の上に重なった欄で隠れる幅（ポイント）
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Cover {
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
}

/// 作図面の1つ。panes の 0 が平面、1 が3D。
pub struct Pane {
    view: View,
    pub cam: Camera,
    target: Option<(wgpu::TextureView, egui::TextureId, [u32; 2])>,
    /// 最後に描いた条件。同じなら描き直さない。
    drawn: Option<(Look, u32, u64)>,
    /// 最後に視点が動いた時刻
    moved: Option<Instant>,
    pending: bool,
    /// 建物の全体が入る視点に合わせてあるか。表示する大きさが分かる、次の描画で合わせる。
    fitted: bool,
    /// 全体が入る視点に合わせた直後の視点。ここから動かしていなければ、表示の大きさが変わったときに合わせ直す。
    home: Option<Camera>,
    pub stats: crate::engine::Stats,
    drag: Option<viewport::Drag>,
    /// 2本指で回している間の中心と、最後に指が動いた時刻（秒）
    pivot: Option<(Vec3, f64)>,
    /// 2本指のダブルタップで寄った後の視点と、寄る前の視点
    before: Option<(Camera, Camera)>,
    /// 画面上の位置
    rect: egui::Rect,
}

impl Pane {
    /// まだ描き直すか。形状の読み込みの途中と、視点が止まるのを待っている間。
    pub fn busy(&self) -> bool {
        // 表示していない間は描かれず、moving が残るので、時刻でも確かめる
        self.pending || self.view.moving() && self.moved.is_some_and(|t| t.elapsed() < 2 * viewport::SETTLE)
    }
}

/// 3Dで何をどこから見るか：視点、隠す分類、表示する高さの範囲
#[derive(Clone, Copy)]
pub struct Sight {
    cam: Camera,
    fitted: bool,
    home: Option<Camera>,
    hidden: u32,
    range: Range,
    level: Id,
}

impl Sight {
    /// 同じ画像になるか。階は、高さの範囲を限るときだけ関わる。
    fn same(&self, o: &Sight) -> bool {
        (self.cam, self.hidden, self.range) == (o.cam, o.hidden, o.range) && (self.range == Range::All || self.level == o.level)
    }
}

/// 入力の途中のもの。道具を変えるか、取り消すと消える。
pub struct Input {
    /// 置いた点（mm）
    pub points: Vec<DVec3>,
    /// 多角形の辺を円弧で描くときの、入力済みの終点
    pub arc_end: Option<DVec3>,
    /// 今の吸着先
    pub snap: Option<Snap>,
    /// 吸着先を、平面で求めたか
    pub snap_plan: bool,
    /// 延長切断で最初に選んだ部材（通り芯なら番号なし）と、クリックした位置、その線
    pub picked: Option<(Option<Id>, DVec2, Curve)>,
    /// カーソルの下の、部材の表面の点
    pub pointed: Option<DVec3>,
    /// 打ちかけの数字
    pub typed: String,
    /// 直前に動かした部材。距離を打ち直すときに使う。
    pub nudge: Option<gestures::Nudge>,
}

/// 前に求めた結果。編集の回数などの番号が変わるまで、使い回す。
pub struct Cache {
    /// 壁に囲まれた範囲。panels_changed と階が変わったら求め直す。
    pub regions: Option<(u64, Id, Vec<Region>)>,
    /// 編集した回数。前に求めた結果を使い回せるかの判定に使う。
    pub edits: u64,
    /// edits のうち、床や壁、階、符号が変わった回数
    pub panels_changed: u64,
    /// 平面に描いた線の番号と、それを調べたときの編集の回数
    pub strokes: Option<(u64, Vec<Id>)>,
    /// 平面に重ねる床の輪郭と建具の記号、それを求めたときの条件
    pub     lines: Option<((u64, Id, (u32, u32), [u32; 2]), Vec<Vec<DVec3>>, Vec<Vec<DVec2>>)>,
    /// 符号ごとの使用数と、それを数えたときの編集の回数
    pub uses: Option<(u64, HashMap<Id, usize>)>,
    /// 表示中の表と、それを求めたときの編集の回数
    pub table: Option<(tables::Key, tables::Made)>,
    /// 選択した部材の集計と、それを求めたときの編集の回数・選択の番号
    pub summary: Option<((u64, u64), Summary)>,
}

/// 操作の割り当てと、画面を描き直す頻度
pub struct Control {
    /// 視点と部材を動かす操作の割り当て
    pub hand: Hand,
    /// 拡大と移動の速さ
    pub speed: Speed,
    /// 設定を保存するファイル
    pub settings: Option<PathBuf>,
    /// 画面を描き直す頻度の決め方
    pub pace: Pace,
    /// 今、1秒30コマに抑えているか
    pub slow: bool,
    /// 最後のスクロールが、トラックパッドの指によるものか
    pub fingers: bool,
    /// 2本指でダブルタップされた。次のコマで処理する。
    pub smart: bool,
    /// 最後にキーや指の操作があった時刻
    pub touched: Instant,
}

/// 画面の下に出す知らせ
pub struct Notice {
    /// 保存できていない理由
    pub trouble: Option<String>,
    /// 保存できたかを最後に確かめたときの編集の回数
    pub checked: u64,
    /// 知らせの文と、出した時刻
    pub message: Option<(String, Instant)>,
}

/// 別のスレッドで進めている計算（later.rs）のうち、画面をまたいで続けるもの
#[derive(Default)]
pub struct Work {
    /// 終わったときに描き直しを求める画面
    pub ctx: egui::Context,
    /// 一覧表と、その条件
    table: Option<(tables::Key, Later<tables::Made>)>,
    /// IFC の書き出しと、書き出す先
    ifc: Option<(PathBuf, Later<Result<()>>)>,
    /// 高画質の表示とレンダリングで使う形状と、最後に作ったもの
    stage: Option<(render::WorldKey, Later<Result<World>>)>,
    world: Option<(render::WorldKey, Weak<World>)>,
    /// 視点の候補
    views: Option<viewer::Choosing>,
}

impl Drop for Work {
    /// 書き出しの途中でアプリを終えても、ファイルを最後まで書く
    fn drop(&mut self) {
        if let Some((_, l)) = self.ifc.take() {
            l.finish();
        }
    }
}

/// 編集中の建物と、画面の状態のすべて
pub struct App {
    pub doc: Doc,
    pub model: Model,
    pub engine: Engine,
    pub panes: [Pane; 2],
    pub layout: Layout,
    /// 作図の画面のうち、最後に開いていたもの
    model_layout: Layout,
    /// 「表」のタブで表示する表。None は数量表。
    pub kind: Option<crate::tables::Kind>,
    pub level: Id,
    pub tool: Tool,
    types: HashMap<Tool, Id>,
    pub opt: Options,
    pub under: underlay::Underlays,
    clipboard: Option<Clipboard>,
    /// 中を編集しているグループと、その何番目の写しか
    pub inside: Option<(Id, usize)>,
    /// 部品の一覧を絞り込む言葉
    filter: String,
    pub selected: Selection,
    hovered: Option<Id>,
    range: Range,
    /// 隠している分類（ビットごと）
    pub hidden: u32,
    xray: bool,
    pub windows: Windows,
    /// 選択表示が変わるたびに増える番号
    marks: u64,
    /// 直近の編集にかかった時間（ms）
    pub edit_ms: f32,
    /// レンダリングのタブを開いている間だけ保存しておく、3Dのタブの視点と表示の条件。
    /// 2つのタブの視点を分け、3Dを動かしても計算をやり直さないようにする。
    parked: Option<Sight>,
    /// ほかのアプリを使っているか
    away: bool,
    pub input: Input,
    pub cache: Cache,
    pub control: Control,
    notice: Notice,
    pub viewer: viewer::Viewer,
    pub play: motion::Play,
    pub work: Work,
    /// Swift の画面から使っているか。メニューや道具は Swift が表示し、ここでは作図面だけを描く。
    native: bool,
    /// Swift の画面で、作図面の上に浮かせた道具や一覧
    cover: Cover,
    /// 道具を選んだときに外れた選択と、その時刻。道具のダブルクリックで設定を開くときに戻す。
    dropped: Option<(Selection, Instant)>,
}

/// 形状を作るスレッドが、番号からパラメータを調べるための関数。スレッドの数だけ用意する。
fn sources(model: &Model) -> Vec<crate::pool::Source> {
    // 画面を描くスレッドと、macOS の処理のために、2つは空けておく
    let n = std::thread::available_parallelism().map_or(2, |n| n.get().saturating_sub(2).clamp(2, 4));
    (0..n).map(|_| model.source()).collect()
}

impl App {
    /// ファイルを開き、立体を求めて、画面の状態を用意する。階のない新しいファイルなら、空の建物を作る。
    pub fn new(gpu: Gpu, path: &Path) -> Result<App> {
        let mut doc = Doc::open(path)?;
        let fresh = doc.data.levels.is_empty();
        if !fresh {
            add_presets(&mut doc);
        }
        let (mut model, mut scene) = (Model::default(), Scene::default());
        // 全部材の立体を求める。形状（三角形）は、表示に必要になったものから、別のスレッドで作る。
        model.rebuild(&doc.data, &mut scene);
        let sources = sources(&model);
        let cfg = Config { geometry_mb: 64, geometry_most: 192, ..Default::default() };
        let mut engine = Engine::new(gpu, FORMAT, scene, model.shape_count() as u32, sources, cfg);
        let cams = [Camera::plan(Vec2::ZERO, 0.0, 10.0), Camera::look(Vec3::new(-20.0, -30.0, 20.0), Vec3::ZERO)];
        let panes = cams.map(|cam| Pane {
            view: engine.view(),
            cam,
            target: None,
            drawn: None,
            moved: None,
            pending: false,
            fitted: false,
            home: None,
            stats: Default::default(),
            drag: None,
            pivot: None,
            before: None,
            rect: egui::Rect::NOTHING,
        });
        let mut app = App {
            doc, model, engine, panes, layout: Layout::Plan, model_layout: Layout::Plan, kind: Some(crate::tables::Kind::Area), level: 0, tool: Tool::Select, types: HashMap::new(),
            opt: Options::default(), under: Default::default(), clipboard: None, inside: None, filter: String::new(),
            selected: Selection::default(), hovered: None, range: Range::All, hidden: 0, xray: true,
            windows: Windows { new: fresh, ..Default::default() }, marks: 0, edit_ms: 0.0,
            parked: None, away: false,
            input: Input { points: vec![], arc_end: None, snap: None, snap_plan: true, picked: None, pointed: None, typed: String::new(), nudge: None },
            cache: Cache { regions: None, edits: 0, panels_changed: 0, strokes: None, lines: None, uses: None, table: None, summary: None },
            control: Control { hand: Hand::default(), speed: Speed::default(), settings: None, pace: Pace::default(), slow: false, fingers: false, smart: false, touched: Instant::now() },
            notice: Notice { trouble: None, checked: 0, message: None },
            viewer: Default::default(),
            play: Default::default(),
            work: Default::default(),
            native: false,
            cover: Cover::default(),
            dropped: None,
        };
        if fresh {
            app.create(Template::Empty);
        }
        app.enter();
        Ok(app)
    }

    /// 建物を開いた直後の状態にそろえる
    fn enter(&mut self) {
        self.level = self.doc.data.sorted_levels().iter().find(|l| l.1.name == "1F").or(self.doc.data.sorted_levels().first()).map_or(0, |l| l.0);
        self.tool = Tool::Select;
        self.types.clear();
        self.selected.clear();
        self.inside = None;
        self.input.points.clear();
        self.hovered = None;
        self.hidden = 0;
        self.model.veiled.clear();
        self.range = Range::All;
        self.notice.message = None;
        (self.windows.drawings, self.windows.checks, self.windows.studio, self.windows.model) = (None, None, None, None);
        self.parked = None;
        self.play = Default::default();
        (self.work.table, self.work.stage, self.work.views) = (None, None, None);
        // 素材の番号はファイルごとに違うので、前の建物の画像は捨てる
        self.under = Default::default();
        self.input.picked = None;
        self.enter_viewer();
        if !self.layout.modeling() {
            self.go(self.model_layout);
        }
        self.fit();
        self.restore_layers();
    }

    pub fn create(&mut self, t: Template) {
        build::create(&mut self.doc, t);
        self.reload();
    }

    fn reload(&mut self) {
        (self.cache.edits, self.cache.panels_changed) = (self.cache.edits + 1, self.cache.panels_changed + 1);
        self.renumber();
    }

    /// 前の建物や編集で使わなくなった形状を捨て、今の部材の形状だけを用意し直す
    fn renumber(&mut self) {
        self.model.renumber(&self.doc.data, &mut self.engine.scene);
        self.engine.renew(self.model.shape_count(), sources(&self.model));
    }

    /// 別のファイルに切り替える
    pub fn open(&mut self, path: &Path, template: Option<Template>) -> Result<()> {
        let real = |p: &Path| p.canonicalize().ok();
        if real(path).is_some() && real(path) == real(&self.doc.path) {
            self.say("この建物は、すでに開いています");
            return Ok(());
        }
        let mut doc = Doc::open(path)?;
        if doc.data.levels.is_empty() {
            build::create(&mut doc, template.unwrap_or(Template::Empty));
        } else {
            add_presets(&mut doc);
        }
        self.doc = doc;
        // 前の建物で隠していた符号の番号が、新しい建物の部材に当てはまらないようにする
        self.model.veiled.clear();
        self.reload();
        self.enter();
        Ok(())
    }

    /// 符号を使っている部材の数
    fn used(&mut self, ty: Id) -> usize {
        if self.cache.uses.as_ref().is_none_or(|u| u.0 != self.cache.edits) {
            let mut n = HashMap::new();
            for e in self.doc.data.elements.values() {
                *n.entry(e.ty).or_default() += 1;
            }
            self.cache.uses = Some((self.cache.edits, n));
        }
        self.cache.uses.as_ref().and_then(|u| u.1.get(&ty)).copied().unwrap_or(0)
    }

    /// 符号 ty の部材を、分類か符号のどちらかで隠しているか
    pub(crate) fn hides(&self, ty: Id) -> bool {
        self.model.veiled.contains(&ty) || self.doc.data.types.get(&ty).is_some_and(|t| self.hidden >> t.role as u32 & 1 == 1)
    }

    /// 隠す分類と符号を替える。見えなくなった部材は、気づかずに消したり動かしたりしないように、選択から外す。
    pub(crate) fn set_layers(&mut self, hidden: u32, types: HashSet<Id>) {
        self.hidden = hidden;
        self.model.veil(&self.doc.data, &mut self.engine.scene, types);
        let gone: Vec<Id> = self.selected.iter().copied().filter(|i| self.doc.data.elements.get(i).is_some_and(|e| self.hides(e.ty))).collect();
        for i in gone {
            self.selected.remove(&i);
        }
        self.doc.keep_hidden(self.hidden, self.model.veiled.iter().copied().collect());
    }

    /// すべての分類をまとめて、表示するか隠す
    pub(crate) fn every_layer(&mut self, on: bool) {
        self.set_layers(if on { 0 } else { Role::ALL.iter().map(|r| 1 << *r as u32).sum() }, HashSet::new());
    }

    /// 前に開いていたときのレイヤーの表示に戻す
    fn restore_layers(&mut self) {
        let (roles, types) = std::mem::take(&mut self.doc.veil);
        let types: HashSet<Id> = types.into_iter().filter(|t| self.doc.data.types.contains_key(t)).collect();
        if roles == 0 && types.is_empty() {
            return;
        }
        let n = roles.count_ones() as usize + types.len();
        self.hidden = roles;
        self.model.veil(&self.doc.data, &mut self.engine.scene, types);
        self.say(format!("前に開いていたときと同じく、{n}つのレイヤーを隠しています。右のレイヤーの「すべて表示」で戻せます"));
    }

    /// 隠している部材と同じ種類を新しく描いたら、描いたものが見えるように表示する
    fn reveal(&mut self, items: &Items) {
        // 初めて描く線では、符号も同時に作る
        let made = items.iter().filter_map(|i| if let Some(Item::Type(t)) = &i.1 { Some(1u32 << t.role as u32) } else { None }).fold(0, |m, b| m | b);
        if self.hidden & made != 0 {
            self.set_layers(self.hidden & !made, self.model.veiled.clone());
        }
        let types: HashSet<Id> = items.iter().filter_map(|i| if let Some(Item::Element(e)) = &i.1 { Some(e.ty) } else { None }).filter(|t| self.hides(*t)).collect();
        if types.is_empty() {
            return;
        }
        let roles = types.iter().filter_map(|t| self.doc.data.types.get(t)).fold(0, |m, t| m | 1 << t.role as u32);
        let left = self.model.veiled.difference(&types).copied().collect();
        self.set_layers(self.hidden & !roles, left);
        self.say("隠していた種類の部材を描いたので、表示に戻しました");
    }

    fn say(&mut self, text: impl Into<String>) {
        self.notice.message = Some((text.into(), Instant::now()));
    }

    /// 変更を適用し、影響する部材だけを描き直す
    pub fn commit(&mut self, label: &str, items: Items) {
        let t = Instant::now();
        let items = self.grouped(items);
        let changes = self.doc.commit(label, items);
        self.applied(&changes);
        self.edit_ms = t.elapsed().as_secs_f32() * 1e3;
    }

    /// 変更をデータに書いた後の処理：立体を求め直し、消えた部材や階を、選択や作業中の階から外す。
    fn applied(&mut self, changes: &[Change]) {
        if changes.is_empty() {
            return;
        }
        self.cache.edits += 1;
        // 床、壁、階、符号のどれかが変わったか。柱や家具だけの変更では、床の輪郭や部屋の範囲は変わらない。
        let panel = |i: &Option<Item>| match i {
            Some(Item::Element(e)) => matches!(e.body, Body::Slab { .. } | Body::Wall { .. } | Body::Curtain { .. } | Body::Mesh { .. }),
            Some(Item::Level(_) | Item::Type(_) | Item::Asset(_)) => true,
            _ => false,
        };
        self.cache.panels_changed += changes.iter().any(|c| panel(&c.before) || panel(&c.after)) as u64;
        self.model.update(&self.doc.data, &mut self.engine.scene, changes);
        if self.model.bloated(&self.engine.scene) {
            self.renumber();
        }
        // 新しくできた形状の番号の分だけ、形状の置き場の表を広げる
        self.engine.pool.grow(self.model.shape_count());
        self.selected.retain(|i| self.doc.data.elements.contains_key(i));
        if !self.doc.data.levels.contains_key(&self.level) {
            self.level = self.doc.data.sorted_levels().first().map_or(0, |l| l.0);
        }
        self.types.retain(|_, t| self.doc.data.types.contains_key(t));
        self.inside = self.inside.filter(|(g, n)| self.doc.data.groups.get(g).is_some_and(|g| *n < g.copies.len()));
    }

    /// 元に戻す（forward ならやり直す）
    fn travel(&mut self, forward: bool) {
        let label = if forward { self.doc.redo_label() } else { self.doc.undo_label() }.map(str::to_owned);
        // 建物を作った直後の状態より前には戻さない
        if !forward && matches!(label.as_deref(), None | Some("建物を作成" | "通り芯を作成" | "見本の部材を配置" | "新しい符号を追加")) {
            return self.say("これ以上は元に戻せません");
        }
        match self.doc.travel(forward) {
            Ok(changes) => {
                self.applied(&changes);
                if let Some(l) = label {
                    self.say(format!("{}：{l}", if forward { "やり直しました" } else { "元に戻しました" }));
                }
            }
            Err(e) => self.say(format!("{e:#}")),
        }
        self.input.points.clear();
    }

    /// ツールで使う符号
    pub fn current_type(&mut self, tool: Tool) -> Option<Id> {
        if let Some(t) = self.types.get(&tool) {
            return Some(*t);
        }
        let types = &self.doc.data.types;
        // 木造の建物では木の符号を選んでおく
        let timber = {
            let n = self.doc.data.elements.values().take(200).filter(|e| types.get(&e.ty).is_some_and(|t| t.material == Material::Timber)).count();
            n > 40
        };
        let fit = |f: &dyn Fn(&Type) -> bool| types.iter().find(|(_, t)| tool.fits(t) && f(t)).map(|t| *t.0);
        let id = timber
            .then(|| fit(&|t| matches!(t.material, Material::Timber | Material::Panel) && t.name != "通し柱"))
            .flatten()
            .or_else(|| fit(&|t| t.name == tool.default_type()))
            .or_else(|| fit(&|_| true))?;
        self.types.insert(tool, id);
        Some(id)
    }

    pub fn set_type(&mut self, tool: Tool, id: Id) {
        if let Some(p) = self.doc.data.types.get(&id).and_then(|t| t.part) {
            self.opt.lift = p.info().lift;
        }
        // 杭を選んだら、独立基礎のせいではなく杭の長さにする
        if let Some(t) = self.doc.data.types.get(&id).filter(|t| t.role == Role::Footing && !matches!(t.section, Section::Plate { .. })) {
            let pile = matches!(t.section, Section::Round { .. });
            if pile != (self.opt.depth > 3000.0) {
                self.opt.depth = if pile { 15_000.0 } else { 800.0 };
            }
        }
        self.types.insert(tool, id);
    }

    fn set_tool(&mut self, tool: Tool) {
        if matches!(tool, Tool::Move | Tool::Copy | Tool::Turn | Tool::Mirror) && self.selected.is_empty() {
            return self.say("先に部材を選択してください");
        }
        self.tool = tool;
        (self.input.arc_end, self.input.picked) = (None, None);
        self.input.points.clear();
        self.input.typed.clear();
        self.hovered = None;
        if !matches!(tool, Tool::Move | Tool::Copy | Tool::Turn | Tool::Mirror | Tool::Select) {
            if !self.selected.is_empty() {
                self.dropped = Some((std::mem::take(&mut self.selected), Instant::now()));
            }
        }
    }

    /// 選択した部材をコピーする
    pub fn copy(&mut self) {
        let list: Vec<(Id, Element)> = self.selected.iter().filter_map(|i| Some((*i, self.doc.data.elements.get(i)?.clone()))).collect();
        if list.is_empty() {
            return self.say("先に部材を選択してください");
        }
        self.say(format!("{}個をコピーしました（別の階で貼り付けると、同じ位置に入ります）", list.len()));
        self.clipboard = Some(Clipboard { doc: self.doc.uid, level: self.level, list });
    }

    /// コピーした部材を作業中の階に貼り付ける。同じ階なら、複写先を選ぶ状態にする。
    pub fn paste(&mut self) {
        let Some(Clipboard { doc, level: from, list }) = self.clipboard.clone() else { return self.say("コピーした部材がありません") };
        if from == self.level {
            return self.set_tool(Tool::Copy);
        }
        let order: Vec<Id> = self.doc.data.sorted_levels().iter().map(|l| l.0).collect();
        let at = |l: Id| order.iter().position(|o| *o == l).unwrap_or(0) as i32;
        let n = at(self.level) - at(from);
        let total = list.len();
        let mut items: Items = vec![];
        let mut new = HashMap::new();
        for (old, mut e) in list {
            if !self.doc.data.types.contains_key(&e.ty) {
                continue;
            }
            // 上に階が足りなければ、いちばん上の階からの高さで表す
            for p in e.points_mut() {
                let rise = self.doc.data.levels.get(&self.level).map_or(0.0, |l| l.z) - self.doc.data.levels.get(&from).map_or(0.0, |l| l.z);
                crate::group::shift(&self.doc.data, p, n, rise);
            }
            let id = self.doc.new_id();
            new.insert(old, id);
            items.push((id, Some(Item::Element(e))));
        }
        let ids: Vec<Id> = items.iter().map(|i| i.0).collect();
        if doc == self.doc.uid {
            let mut links = crate::group::Links::default();
            links.add(&self.doc.data, &new, |p| p, n, 0.0);
            items.extend(links.items());
        }
        self.commit("貼り付け", items);
        self.tool = Tool::Select;
        self.say(format!("{} / {total}個を貼り付けました", ids.len()));
        self.selected = ids.into_iter().collect();
    }

    /// 画面ごとの表示条件
    pub fn look(&self, pane: usize) -> Look {
        let mut l = Look::new(self.panes[pane].cam);
        l.edges = true;
        l.dark = theme::dark();
        l.hidden = self.hidden | 1 << crate::scene::VEILED;
        if self.hidden >> Role::Site as u32 & 1 == 1 {
            l.hidden |= 1 << crate::derive::GROUND;
        }
        let z = self.doc.data.levels.get(&self.level).map_or(0.0, |l| l.z);
        let (m, top) = ((z / 1000.0) as f32, (self.next_z(z) / 1000.0) as f32);
        // 平面は、作業中の階の少し下から少し上までを表示する。3Dは、表示の範囲（Range）に従う。
        if pane == 0 {
            l.background = if l.dark { [0.105, 0.11, 0.12] } else { [0.985, 0.985, 0.985] };
            l.clip = Vec2::new(m - 1.3, m + 1.2);
            if self.tool == Tool::Beam && self.opt.upper {
                l.clip += top - m;
            }
            if self.xray {
                l.hidden |= FLOORS | 1 << crate::derive::GROUND;
            }
        } else {
            l.background = if l.dark { [0.17, 0.18, 0.19] } else { [0.89, 0.90, 0.91] };
            l.clip = match self.range {
                Range::All => NO_CLIP,
                Range::Cut => Vec2::new(f32::MIN, m + 1.5),
                Range::Only => Vec2::new(m - 1.3, top + 0.05),
            };
            l.shadow = self.viewer.shade.then(|| self.viewer.sun());
            // 見る画面では、模型のように面の色だけで見せる。作図の道具を使う間は、輪郭線のある表示に戻す。
            if self.tool == Tool::Select && l.cam.ortho == 0.0 {
                l.edges = !(self.viewer.on || self.viewer.fine);
                l.light = self.viewer.fine.then(|| crate::daylight::Daylight::new(&self.viewer.light, self.floor()));
            }
        }
        l
    }

    /// 建物全体の範囲（m）。道路や周りの建物、家具は、柱や壁があれば数えない。
    fn bounds(&self) -> (Vec3, Vec3) {
        let mut lo = Vec3::MAX;
        let mut hi = Vec3::MIN;
        let s = &self.engine.scene;
        let around = |c: u32| c == crate::derive::GROUND || [Role::Site, Role::Object, Role::Trim].iter().any(|r| *r as u32 == c);
        for site in [false, true] {
            for i in (0..s.chunks.len()).flat_map(|c| &s.instances[s.chunk_range(c)]).filter(|i| around(i.category()) == site) {
                lo = lo.min(Vec3::from(i.center) - i.world_half());
                hi = hi.max(Vec3::from(i.center) + i.world_half());
            }
            if lo.x < hi.x {
                break;
            }
        }
        for g in self.doc.data.grids.values() {
            let p = (g.pos / 1000.0) as f32;
            let k = if g.along_y { 0 } else { 1 };
            lo[k] = lo[k].min(p);
            hi[k] = hi[k].max(p);
        }
        for l in self.doc.data.levels.values() {
            lo.z = lo.z.min((l.z / 1000.0) as f32);
            hi.z = hi.z.max((l.z / 1000.0) as f32);
        }
        if lo.x > hi.x || lo.y > hi.y { (Vec3::splat(-5.0), Vec3::splat(5.0)) } else { (lo, hi) }
    }

    /// 次に表示するとき、全体が入る視点にする
    fn fit(&mut self) {
        self.panes.iter_mut().for_each(|p| p.fitted = false);
    }

    /// 全体が入る視点のまま動かしていなければ、次に描くときに合わせ直す。表示する大きさが変わったときに呼ぶ。
    fn refit(&mut self, pane: usize) {
        let p = &mut self.panes[pane];
        // 平面の視点の高さは作業中の階で変わるので、比べない
        p.fitted &= !p.home.is_some_and(|h| Camera { eye: h.eye.truncate().extend(if pane == 0 { p.cam.eye.z } else { h.eye.z }), ..h } == p.cam);
    }

    /// 作図面の上に重なる欄の大きさが変わった
    pub(super) fn set_cover(&mut self, c: Cover) {
        if self.cover != c {
            self.cover = c;
            (0..2).for_each(|p| self.refit(p));
        }
    }

    /// 表示する大きさに合わせて、全体が入る視点にする。欄で隠れる c を除いた範囲の中央に置く。
    fn fit_pane(&mut self, pane: usize, c: Cover) {
        let (lo, hi) = self.bounds();
        let (mid, size) = ((lo + hi) / 2.0, hi - lo);
        let rect = self.panes[pane].rect;
        let tall = rect.height().max(1.0);
        // 隠れていない範囲の大きさを、作図面の高さとの比で表す。狭いウィンドウでも半分は使う。
        let wide = (rect.width() - c.left - c.right).max(rect.width() * 0.5) / tall;
        let high = ((tall - c.top - c.bottom) / tall).max(0.5);
        // 隠れていない範囲の中央が、作図面の中央から右と下へずれる量。これも高さとの比。
        let gap = rect.width() / tall - wide;
        let across = if c.left + c.right > 0.0 { gap / 2.0 * (c.left - c.right) / (c.left + c.right) } else { 0.0 };
        let down = if c.top + c.bottom > 0.0 { (1.0 - high) / 2.0 * (c.top - c.bottom) / (c.top + c.bottom) } else { 0.0 };
        self.panes[pane].cam = if pane == 0 {
            // 通り芯の記号と寸法が入る余白をとる
            let half = (size.y / 2.0 / 0.76 / high).max(size.x / 2.0 / (wide - 0.26).max(0.3)) + 0.6;
            Camera::plan(mid.truncate() + Vec2::new(-across, down) * 2.0 * half, 0.0, half)
        } else {
            let dir = Vec3::new(-0.55, -0.75, 0.38).normalize();
            let (front, right, up) = Camera::look(mid + dir, mid).axes();
            // 建物を囲む箱の8つの角が、端に1割の余白を残して入る距離
            let open = (crate::camera::FOV_Y / 2.0).tan();
            let t = open * 0.9;
            let r = (0..8).map(|n| {
                let v = Vec3::new((n & 1) as f32, (n >> 1 & 1) as f32, (n >> 2) as f32) * size - size / 2.0;
                (v.dot(up).abs() / (t * high)).max(v.dot(right).abs() / (t * wide)) - v.dot(front)
            });
            let far = r.fold(5.0, f32::max);
            let mut cam = Camera::look(mid + dir * far, mid);
            cam.eye += (up * down - right * across) * 2.0 * far * open;
            cam
        };
        self.panes[pane].fitted = true;
        self.panes[pane].home = Some(self.panes[pane].cam);
    }

    fn sight(&self) -> Sight {
        let p = &self.panes[1];
        Sight { cam: p.cam, fitted: p.fitted, home: p.home, hidden: self.hidden, range: self.range, level: self.level }
    }

    fn see(&mut self, v: Sight) {
        let p = &mut self.panes[1];
        (p.cam, p.fitted, p.home, p.pivot, p.before) = (v.cam, v.fitted, v.home, None, None);
        (self.hidden, self.range) = (v.hidden, v.range);
        // コピーした後に、階が消されていることがある
        if self.doc.data.levels.contains_key(&v.level) {
            self.level = v.level;
        }
    }

    /// 中央の画面を切り替える
    fn go(&mut self, to: Layout) {
        let from = std::mem::replace(&mut self.layout, to);
        if to.modeling() {
            self.model_layout = to;
        }
        match to {
            Layout::Sheets if self.windows.drawings.is_none() => self.windows.drawings = Some(drawings::Drawings::new()),
            Layout::Render if self.windows.studio.is_none() => self.windows.studio = Some(render::Studio::new(self.doc.data.sites.values().next(), crate::render::town::suggest(&self.engine.scene.instances))),
            _ => {}
        }
        if from != Layout::Render && to == Layout::Render {
            // いつも3Dの今の視点で始める。計算が続いているか、終わった画像をまだ見ていなければ、その画像の視点にする。
            let own = self.windows.studio.as_mut().and_then(|s| s.sight.take().filter(|_| s.unseen()));
            // 画面の大きさが変わって描き直すので、動かしているときの軽い描き方で先に見せ、その後に細かく描く
            self.panes[1].moved = Some(std::time::Instant::now());
            self.parked = Some(self.sight());
            if let Some(v) = own {
                self.see(v);
            } else if !self.panes[1].fitted {
                self.first_view();
            }
        } else if from == Layout::Render && to != Layout::Render {
            if let Some(v) = self.parked.take() {
                let own = self.sight();
                if let Some(s) = &mut self.windows.studio {
                    s.sight = Some(own);
                }
                self.see(v);
            }
        }
        // 下見は開いたときに作り直せるので、見ていない間は持たない
        if let Some(d) = self.windows.drawings.as_mut().filter(|_| to != Layout::Sheets) {
            d.rest();
        }
    }

    /// メニュー、キー、検索から選ばれた操作を実行する。画面の操作は、すべてこの関数で処理する。
    pub fn run(&mut self, a: Action) {
        // 図面や表を見ているときに作図の操作を選んだら、作図の画面に戻る
        if !self.layout.modeling() && matches!(a, Action::Tool(_) | Action::Fit | Action::Range(_) | Action::Grids | Action::Check | Action::CopyUp) {
            self.go(self.model_layout);
        }
        let z = self.work_z();
        let top = self.next_z(z);
        match a {
            // ---- 道具と履歴 ----
            Action::Tool(t) => self.set_tool(t),
            Action::Undo => self.travel(false),
            Action::Redo => self.travel(true),
            // ---- 選択した部材 ----
            Action::Delete => {
                let items = self.selected.iter().map(|i| (*i, None)).collect();
                self.commit("削除", items);
                self.selected.clear();
            }
            Action::SelectAll => {
                let look = self.look(if self.layout == Layout::Plan { 0 } else { 1 });
                let s = &self.engine.scene;
                self.selected = (0..s.chunks.len()).flat_map(|c| s.chunk_range(c)).filter(|k| {
                    let i = &s.instances[*k];
                    {
                        // 中央か下端が範囲に入っていれば選ぶ。平面では、下の階の柱や壁を除き、この階に立つものを選ぶ。
                        let inside = |z: f32| z >= look.clip.x && z <= look.clip.y;
                        look.hidden >> i.category() & 1 == 0 && (inside(i.center[2]) || inside(i.center[2] - i.world_half().z))
                    }
                }).map(|k| s.ids[k]).collect();
            }
            Action::SelectSame => {
                let e = &self.doc.data.elements;
                let types: HashSet<Id> = self.selected.iter().filter_map(|i| Some(e.get(i)?.ty)).collect();
                self.selected = e.iter().filter(|(_, e)| types.contains(&e.ty)).map(|e| *e.0).collect();
            }
            Action::Invert => {
                self.selected = self.doc.data.elements.keys().filter(|i| !self.selected.contains(i)).copied().collect();
            }
            Action::Rotate => self.transform("90度回転", |c| (Box::new(groups::turn(c, 90.0)), 0.0)),
            Action::MirrorX => self.transform("左右反転", |c| (Box::new(groups::mirror(c, c + DVec2::Y)), 0.0)),
            Action::MirrorY => self.transform("上下反転", |c| (Box::new(groups::mirror(c, c + DVec2::X)), 0.0)),
            Action::Group => self.make_group(),
            Action::Ungroup => self.ungroup(true),
            Action::SaveView => self.save_view(None),
            Action::CopyUp if self.selected.is_empty() => self.say("先に部材を選択してください"),
            Action::CopyUp => {
                // ねじりの中心は、床や通り芯の中央を初めの値にする
                let c = |along| {
                    let p = build::grid_positions(&self.doc.data, along);
                    p.first().zip(p.last()).map_or(0.0, |(a, b)| (a + b) / 2.0)
                };
                self.windows.copy_up = Some((1, 1, Twist { center: DVec2::new(c(true), c(false)), ..Twist::NONE }));
            }
            Action::Attach | Action::Reverse => {
                let walls: Vec<(Id, Element)> = self.selected.iter().filter_map(|i| Some((*i, self.doc.data.elements.get(i)?.clone()))).filter(|e| matches!(e.1.body, Body::Wall { .. })).collect();
                if walls.is_empty() {
                    return self.say("先に壁を選択してください");
                }
                if a == Action::Reverse {
                    let items = walls.iter().map(|(i, e)| (*i, Some(Item::Element(edit::reverse(e))))).collect();
                    return self.commit("壁の内と外を入れ替え", items);
                }
                let on = walls.iter().any(|(_, e)| matches!(e.body, Body::Wall { attach: false, .. }));
                let items = walls.into_iter().map(|(i, mut e)| {
                    if let Body::Wall { attach, .. } = &mut e.body {
                        *attach = on;
                    }
                    (i, Some(Item::Element(e)))
                }).collect();
                self.commit(if on { "壁の上端を屋根に合わせる" } else { "壁の上端を階の高さに戻す" }, items);
                self.say(if on { "壁の上端を屋根に合わせました" } else { "壁の上端を階の高さに戻しました" });
            }
            // ---- 複数の部材や部屋をまとめて作る ----
            Action::AutoRooms => {
                let made = crate::region::missing_rooms(&self.doc.data, self.level);
                let n = made.len();
                let items = made.into_iter().map(|r| (self.doc.new_id(), Some(Item::Room(r)))).collect();
                self.commit("部屋をまとめて作成", items);
                self.say(if n == 0 { "壁に囲まれていて、まだ部屋のない範囲はありません".into() } else { format!("{n}室を作りました") });
            }
            Action::RoomTrims => {
                let items = crate::trim::room_edges(&mut self.doc, self.level);
                let made = items.iter().filter(|i| i.1.is_some()).count();
                if made == 0 {
                    return self.say("この階に、壁に囲まれた部屋がありません。先に部屋ツール（Z）で部屋を作ってください");
                }
                self.commit("幅木と廻り縁を作成", items);
                self.say(format!("幅木と廻り縁を{made}本作りました。壁を動かした後は、もう一度実行すると作り直します"));
            }
            Action::FloorPosts => {
                let ids: Vec<Id> = self.selected.iter().copied().collect();
                let items = crate::trim::floor_posts(&mut self.doc, &ids);
                if items.is_empty() {
                    return self.say("先に、水平な床を選択してください");
                }
                let n = items.len();
                self.commit("束と大引を配置", items);
                self.say(format!("束と大引を{n}本置きました"));
            }
            Action::GridColumns | Action::GridBeams | Action::GridSlabs => {
                let tool = match a { Action::GridColumns => Tool::Column, Action::GridBeams => Tool::Beam, _ => Tool::Slab };
                let Some(ty) = self.current_type(tool) else { return };
                // すでに同じ位置にある部材とは重ねない
                let exists: Vec<Body> = self.doc_bodies(tool);
                let mut items = on_grid(&mut self.doc, ty, z, top, tool);
                if tool == Tool::Column {
                    let Some(ends) = self.ends(self.opt.post, DVec3::new(0.0, 0.0, z)) else { return self.say(UPSIDE_DOWN) };
                    set_ends(&mut items, ends);
                }
                let all = items.len();
                items.retain(|(_, i)| !matches!(i, Some(Item::Element(e)) if exists.iter().any(|b| same_place(b, &e.body))));
                let (n, skipped) = (items.len(), all - items.len());
                self.commit(["通り芯に柱を配置", "通り芯に梁を配置", "通り芯に床を配置"][(tool != Tool::Column) as usize + (tool == Tool::Slab) as usize], items);
                self.say(if skipped > 0 { format!("{n}個を配置しました（{skipped}か所はすでに部材があります）") } else { format!("{n}個を配置しました") });
            }
            // ---- 画面の切り替えと表示の範囲 ----
            Action::Layout(l) => self.go(l),
            Action::Range(r) => self.range = r,
            Action::ShowAll => {
                self.range = Range::All;
                self.set_layers(0, HashSet::new());
            }
            Action::Fit => self.fit(),
            Action::LevelUp | Action::LevelDown => {
                if let Some(l) = self.doc.data.level_above(self.level, if a == Action::LevelUp { 1 } else { -1 }) {
                    self.level = l;
                    self.input.points.clear();
                }
            }
            Action::Grids => {
                let spans = |along| {
                    let p = build::grid_positions(&self.doc.data, along);
                    build::format_spans(&p.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>())
                };
                self.windows.grids = Some((spans(true), spans(false), true));
            }
            Action::Quantities => {
                self.kind = None;
                self.go(Layout::Tables);
            }
            Action::Tables => {
                self.kind = self.kind.or(Some(crate::tables::Kind::Area));
                self.go(Layout::Tables);
            }
            // ---- 読み込みと書き出し、別の画面を開くもの ----
            Action::ViewIfc => self.pick_ifc(How::View),
            Action::OpenIfc => self.pick_ifc(How::Edit),
            Action::Viewer => self.toggle_viewer(),
            Action::SuggestViews => self.suggest_views(),
            Action::Play => self.play(),
            Action::Motions => self.windows.motions = true,
            Action::LoadUnderlay => self.pick_underlay(),
            Action::LoadModel => self.pick_model(),
            Action::Drawings => self.go(Layout::Sheets),
            Action::Render => self.go(Layout::Render),
            Action::Ifc => {
                let name = crate::export::name(&self.doc.path);
                if let Some(p) = rfd::FileDialog::new().add_filter("IFC", &["ifc"]).set_file_name(format!("{name}.ifc")).save_file() {
                    self.export_ifc(p);
                }
            }
            Action::Check => self.windows.checks = Some(self.model.check(&self.doc.data)),
            // ---- ファイル ----
            Action::New => self.windows.new = true,
            Action::Open => {
                if let Some(p) = rfd::FileDialog::new().add_filter("light-bim", &["lbim"]).pick_file() {
                    if let Err(e) = self.open(&p, None) {
                        self.say(format!("{e:#}"));
                    }
                }
            }
            Action::SaveCopy => {
                if let Some(p) = rfd::FileDialog::new().add_filter("light-bim", &["lbim"]).set_file_name("写し.lbim").save_file() {
                    // 開いているファイル自身を上書きすると、保存の処理と競合する
                    let same = p.canonicalize().ok().is_some_and(|a| self.doc.path.canonicalize().ok() == Some(a));
                    let result = if same { Err(anyhow::anyhow!("開いているファイルとは別の名前にしてください")) } else { self.doc.copy_to(&p) };
                    self.say(match result {
                        Ok(()) => format!("写しを保存しました：{}", p.display()),
                        Err(e) => format!("{e:#}"),
                    });
                }
            }
            // ---- 設定 ----
            Action::Palette => self.windows.palette = Some(Default::default()),
            Action::Hand(h) => self.set_hand(h),
            Action::Pace(p) => self.set_pace(p),
            Action::Speed(s) => self.set_speed(s),
        }
    }

    /// IFC を別のスレッドで書き出す。その間も編集を続けられ、始めたときの内容が書かれる。
    pub fn export_ifc(&mut self, path: PathBuf) {
        if self.work.ifc.is_some() {
            return self.say("前の IFC を書き出しています。終わってから、もう一度選んでください");
        }
        let (to, data, model, name, uid) = (path.clone(), self.doc.data.clone(), self.model.share(), crate::export::name(&self.doc.path), self.doc.uid);
        let l = Later::start(&self.work.ctx, move || crate::export::write_ifc(&to, &data, &model, &name, uid));
        self.work.ifc = Some((path, l));
    }

    /// IFC の書き出しが終わっていたら知らせる
    fn finish_ifc(&mut self) {
        let Some((path, l)) = &self.work.ifc else { return };
        let text = match l.get(Duration::ZERO) {
            Got::Yet => return,
            Got::Done(Ok(())) => format!("書き出しました：{}", path.display()),
            Got::Done(Err(e)) => format!("{e:#}"),
            Got::Lost => "IFC の書き出しの途中で問題が起きました".into(),
        };
        self.work.ifc = None;
        self.say(text);
    }

    /// 別のスレッドで進めている読み込みか書き出しの説明
    fn doing(&self) -> Option<&str> {
        self.under.busy().or(self.work.ifc.as_ref().map(|_| "IFC を書き出しています…"))
    }

    /// 画面に出す表や図面、視点の候補を、別のスレッドで計算しているか（操作の自動確認用）
    pub fn working(&self) -> bool {
        // 表と図面の結果は、そのタブを見ている間だけ受け取る
        self.work.views.is_some()
            || self.layout == Layout::Tables && self.work.table.is_some()
            || self.layout == Layout::Sheets && self.windows.drawings.as_ref().is_some_and(drawings::Drawings::working)
    }

    pub fn exporting_ifc(&self) -> bool {
        self.work.ifc.is_some()
    }

    fn doc_bodies(&self, tool: Tool) -> Vec<Body> {
        let types = &self.doc.data.types;
        self.doc.data.elements.values().filter(|e| types.get(&e.ty).is_some_and(|t| tool.fits(t))).map(|e| e.body.clone()).collect()
    }

    /// 建物を新しいファイルに作る
    fn new_file(&mut self, t: Template) {
        let dir = documents();
        let name = t.title().replace(' ', "_");
        let path = (1..).map(|i| dir.join(if i == 1 { format!("{name}.lbim") } else { format!("{name} {i}.lbim") })).find(|p| !p.exists());
        if let Some(Err(e)) = path.map(|p| self.open(&p, Some(t))) {
            self.say(format!("{e:#}"));
        }
        self.windows.new = false;
    }
}

/// 以前のバージョンで作った建物に、新しい符号を加える
fn add_presets(doc: &mut Doc) {
    let items = build::missing_presets(&doc.data).into_iter().map(|t| (doc.new_id(), Some(Item::Type(t)))).collect();
    doc.commit("新しい符号を追加", items);
}

fn on_grid(doc: &mut Doc, ty: Id, z: f64, top: f64, tool: Tool) -> Items {
    let mut b = Builder::new(doc);
    match tool {
        Tool::Column => b.columns_on_grid(ty, z, top),
        Tool::Beam => b.beams_on_grid(ty, z),
        _ => b.slabs_on_grid(ty, z),
    }
    b.items
}

fn same_place(a: &Body, b: &Body) -> bool {
    match (a, b) {
        // 同じ階の間に立つ柱は、上下端のずれが違っても重なる
        (Body::Member { a, b, .. }, Body::Member { a: c, b: d, .. }) if a.xy() == b.xy() && c.xy() == d.xy() => a.xy() == c.xy() && (a.level, b.level) == (c.level, d.level),
        (Body::Member { a, b, .. }, Body::Member { a: c, b: d, .. }) => a == c && b == d || a == d && b == c,
        (Body::Slab { at, outline, .. }, Body::Slab { at: p, outline: o, .. }) => at.level == p.level && at.dz == p.dz && outline == o,
        _ => false,
    }
}

/// 建物のファイルを置く場所
pub fn documents() -> PathBuf {
    let home = std::env::var_os("HOME").or(std::env::var_os("USERPROFILE")).unwrap_or_default();
    PathBuf::from(home).join("Documents/LightBIM")
}
