//! 道具（Tool）と操作（Action）の一覧と、道具ごとの作図の設定（Options）。
//! メニュー、キー、検索、Swift の画面は、どれもここの名前とキーを使う。

use super::gestures::{self, Hand, Speed};
use super::pace::{self, Pace};
use crate::build::{RoofKind, StairShape};
use crate::doc::*;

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

impl Tool {
    /// (ツール, 名前, キー, 別名, 点ごとの案内)
    pub(super) const ALL: [(Tool, &str, egui::Key, &str, &[&str]); 26] = {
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

    pub(super) fn info(self) -> &'static (Tool, &'static str, egui::Key, &'static str, &'static [&'static str]) {
        &Self::ALL[self as usize]
    }

    /// 選んだ部材を動かすか写す道具か。部材を選んでからこの道具に替え、替えても選択を残す。
    pub(super) fn moves(self) -> bool {
        matches!(self, Tool::Move | Tool::Copy | Tool::Turn | Tool::Mirror)
    }

    /// このツールで置ける符号か
    pub(super) fn fits(self, t: &Type) -> bool {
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
    pub(super) fn default_type(self) -> &'static str {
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

/// 道具ごとの作図の設定。次に描く部材に使い、描いた後の部材には影響しない。長さは、書いていなければ mm。
///
/// 値が画面に表れるまでの流れ：設定の欄（pages.rs の `tool_options`）で変える → tools.rs の `draft` がカーソルの位置と合わせて仮の部材を作る
/// → `overlay_draft` が作図中の線として描く → クリックすると `commit` で建物に加わり、derive.rs が立体にして、平面と3Dに表れる。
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
    /// 階段の幅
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
    /// 手すりの種類（choices.rs の `RAILS` の番号）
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
    /// 開口に入れる建具の種類と、開く向き、枠の色、ガラスの種類（doc.rs の `set_fitting_look` でまとめた値）
    pub fill: Fill,
    pub flip: u8,
    /// 割付で、部材を並べる間隔と、両端にも置くか
    pub pitch: f64,
    pub ends: bool,
    /// 複写の回数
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
    /// ヴォールトの矢高（軒から頂部までの高さ）と、梁の間隔
    pub vault_rise: f64,
    pub rib_pitch: f64,
    /// 棟を東西（平面の横）に通すか。false なら南北に通す。
    pub ridge_x: bool,
    /// 屋根の勾配（寸。10進んで何上がるか）、軒の出、けらばの出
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
    Hand(gestures::Hand),
    Pace(pace::Pace),
    Speed(gestures::Speed),
}

impl Action {
    /// (操作, 名前, 別名, キーの表示)
    pub const ALL: [(Action, &str, &str, &str); 56] = [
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
