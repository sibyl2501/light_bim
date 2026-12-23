//! 編集中の建物のデータ。長さはすべて mm。
//!
//! 部材は断面を直接持たず「符号（Type）」を参照し、高さは「階（Level）」からの差で持つ。
//! そのため、符号や階高を変えると、参照している部材すべてに反映される。
//! 変更は Edit（変更前と変更後の組）として記録し、保存とUndoの両方に使う。

use crate::asset::Asset;
use crate::build::Roof;
use crate::layers::Layer;
use crate::parts::Part;
use crate::path::Path as Curve;
use anyhow::{Context, Result, anyhow};
use glam::{DVec2, DVec3};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

pub type Id = u32;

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
}

impl Role {
    pub const ALL: [Role; 18] = [
        Self::Column, Self::Girder, Self::Beam, Self::Sill, Self::Stud, Self::Brace, Self::Purlin,
        Self::Rafter, Self::Wall, Self::Floor, Self::Roof, Self::Footing, Self::Stair, Self::Curtain,
        Self::Railing, Self::Ceiling, Self::Object, Self::Site,
    ];
    pub fn label(self) -> &'static str {
        ["柱", "大梁・桁", "小梁", "土台", "間柱", "筋かい・ブレース", "母屋・棟木", "垂木", "壁", "床", "屋根面", "基礎", "階段", "カーテンウォール", "手すり", "天井", "家具・設備", "外構・人"]
            [self as usize]
    }
    /// 線を描いて置く部材での、基準線と断面の位置関係
    pub fn align(self) -> Align {
        match self {
            Role::Girder | Role::Beam | Role::Sill | Role::Purlin | Role::Footing => Align::Top,
            Role::Rafter => Align::Bottom,
            _ => Align::Center,
        }
    }
}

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
}

impl Section {
    /// 外形の幅とせい
    pub fn size(&self) -> (f64, f64) {
        match *self {
            Section::Rect { b, h } | Section::H { h, b, .. } | Section::Tube { b, h, .. } => (b, h),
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
            Section::Block { w, d, .. } => w * d,
        }
    }
    pub fn label(&self) -> String {
        match *self {
            Section::Rect { b, h } => format!("{b}×{h}"),
            Section::H { h, b, tw, tf } => format!("H-{h}×{b}×{tw}×{tf}"),
            Section::Tube { b, h, t } => format!("□-{b}×{h}×{t}"),
            Section::Round { d, t: 0.0 } => format!("φ{d}"),
            Section::Round { d, t } => format!("φ{d}×{t}"),
            Section::Plate { t } => format!("厚{t}"),
            Section::Block { w, d, h } => format!("{w}×{d}×{h}"),
        }
    }
    /// 形にならない寸法を弾く
    pub fn valid(&self) -> bool {
        match *self {
            Section::Rect { b, h } => b > 0.0 && h > 0.0,
            Section::H { h, b, tw, tf } => tw > 0.0 && tf > 0.0 && b > tw && h > 2.0 * tf,
            Section::Tube { b, h, t } => t > 0.0 && b > 2.0 * t && h > 2.0 * t,
            Section::Round { d, t } => d > 0.0 && t >= 0.0 && d > 2.0 * t,
            Section::Plate { t } => t > 0.0,
            Section::Block { w, d, h } => w >= 10.0 && d >= 10.0 && h >= 10.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Type {
    pub name: String,
    pub role: Role,
    pub material: Material,
    pub section: Section,
    /// 仕上げの色。0 なら材料の色、1以降は FINISHES の番号。
    #[serde(default)]
    pub finish: u8,
    /// 家具や設備などの部品なら、その種類
    #[serde(default)]
    pub part: Option<Part>,
    /// 壁・床・屋根の層。空なら1つの材料でできている。断面の厚さは、いつも層の合計に合わせる。
    #[serde(default)]
    pub layers: Vec<Layer>,
}

/// 仕上げの色の名前。shader.wgsl の COLORS（24番以降）と同じ順にする。
pub const FINISHES: [&str; 12] = [
    "白塗装", "打放し", "れんが", "木板", "黒塗装", "アルミ", "石灰岩", "濃灰タイル", "コルテン鋼", "緑青", "緑化", "紺塗装",
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Level {
    pub name: String,
    pub z: f64,
}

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Align {
    Top,
    Center,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Opening {
    /// 壁の始点から開口の左端まで
    pub at: f64,
    pub sill: f64,
    pub w: f64,
    pub h: f64,
    #[serde(default)]
    pub fill: Fill,
    /// 開き方。1の位のビットは吊元が終点側、2の位のビットは壁の右側へ開く。
    #[serde(default)]
    pub flip: u8,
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
}

impl Fill {
    pub const ALL: [(Fill, &str); 9] = [
        (Fill::Open, "なし"), (Fill::Window, "FIX窓"), (Fill::Sliding, "引違い窓"), (Fill::Casement, "開き窓"),
        (Fill::Door, "片開きドア"), (Fill::DoubleDoor, "両開きドア"), (Fill::SlideDoor, "引き戸"),
        (Fill::GlassDoor, "ガラスドア"), (Fill::Shutter, "シャッター"),
    ];
    pub fn label(self) -> &'static str {
        Self::ALL.iter().find(|f| f.0 == self).map_or("", |f| f.1)
    }
    pub fn is_window(self) -> bool {
        matches!(self, Fill::Window | Fill::Sliding | Fill::Casement)
    }
}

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
    },
    /// カーテンウォール。u は方立の間隔、v は無目の間隔。ほかは壁と同じ。
    Curtain { a: Point, b: Point, top: Point, offset: f64, bulge: f64, u: f64, v: f64 },
    /// 手すり。高さは符号の断面のせい。style は 0 縦格子、1 ガラス、2 横桟。
    Railing { a: Point, b: Point, bulge: f64, style: u8 },
    /// 部品。at は底面の中心、angle は度、flip なら左右を反転する。
    Object { at: Point, angle: f64, flip: bool },
    /// らせん階段。at は芯の下端、top は上の階（高さだけを使う）。turn は上るまでに回る角度（度）。
    Spiral { at: Point, top: Point, radius: f64, start: f64, turn: f64 },
    /// a から b へ架かる、幅 width の板。arch が正なら上に反るヴォールトになる。
    Shell { a: Point, b: Point, width: f64, arch: f64 },
    /// 多角形の板。at は上面の高さと勾配の基準点、slope は x, y 方向の勾配。
    Slab { at: Point, outline: Vec<[f64; 2]>, holes: Vec<Vec<[f64; 2]>>, slope: [f64; 2] },
    /// a（下）から b（上）へ上る直線の階段
    Stair { a: Point, b: Point, width: f64 },
    /// 取り込んだ立体。shape は素材の番号、at は立体の中心、angle は度。
    Mesh { at: Point, angle: f64, flip: bool, shape: Id },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Element {
    pub ty: Id,
    pub body: Body,
}

impl Element {
    /// 高さを決めている点（階を参照する点）
    pub fn points(&self) -> Vec<&Point> {
        match &self.body {
            Body::Member { a, b, .. } | Body::Stair { a, b, .. } | Body::Shell { a, b, .. } | Body::Railing { a, b, .. } => vec![a, b],
            Body::Wall { a, b, top, .. } | Body::Curtain { a, b, top, .. } => vec![a, b, top],
            Body::Slab { at, .. } | Body::Object { at, .. } | Body::Mesh { at, .. } => vec![at],
            Body::Spiral { at, top, .. } => vec![at, top],
        }
    }
    pub fn points_mut(&mut self) -> Vec<&mut Point> {
        match &mut self.body {
            Body::Member { a, b, .. } | Body::Stair { a, b, .. } | Body::Shell { a, b, .. } | Body::Railing { a, b, .. } => vec![a, b],
            Body::Wall { a, b, top, .. } | Body::Curtain { a, b, top, .. } => vec![a, b, top],
            Body::Slab { at, .. } | Body::Object { at, .. } | Body::Mesh { at, .. } => vec![at],
            Body::Spiral { at, top, .. } => vec![at, top],
        }
    }
    /// 平面で見た芯の線。板には線がない。
    pub fn path(&self) -> Option<Curve> {
        let (a, b, bulge) = match &self.body {
            Body::Member { a, b, bulge, .. } | Body::Wall { a, b, bulge, .. } | Body::Curtain { a, b, bulge, .. } | Body::Railing { a, b, bulge, .. } => (a, b, *bulge),
            Body::Stair { a, b, .. } | Body::Shell { a, b, .. } => (a, b, 0.0),
            Body::Slab { .. } | Body::Object { .. } | Body::Spiral { .. } | Body::Mesh { .. } => return None,
        };
        Some(Curve::new(a.xy(), b.xy(), bulge))
    }
    /// 平面上の位置をまとめて変換する（移動・回転・鏡映・拡大）
    pub fn map_xy(&mut self, f: impl Fn(DVec2) -> DVec2) {
        // 向きが裏返る変換では、壁の寄りと勾配の向きも変わる
        let (o, i, j) = (f(DVec2::ZERO), f(DVec2::X), f(DVec2::Y));
        let (i, j) = (i - o, j - o);
        for p in self.points_mut() {
            p.set_xy(f(p.xy()));
        }
        if i.perp_dot(j) < 0.0 {
            if let Body::Member { bulge, .. } | Body::Wall { bulge, .. } | Body::Curtain { bulge, .. } | Body::Railing { bulge, .. } = &mut self.body {
                *bulge = -*bulge;
            }
        }
        match &mut self.body {
            Body::Member { roll, a, b, .. } if a.xy().distance(b.xy()) < 1.0 => {
                *roll += i.y.atan2(i.x).to_degrees();
                *roll = (*roll * 1e6).round() / 1e6 % 360.0;
            }
            Body::Wall { offset, .. } | Body::Curtain { offset, .. } if i.perp_dot(j) < 0.0 => *offset = -*offset,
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
                let g = DVec2::from(*slope);
                // 拡大すると、同じ高さの差が長い距離に広がる
                let k = i.length_squared().max(1e-12);
                *slope = [(g.x * i.x + g.y * j.x) / k, (g.x * i.y + g.y * j.y) / k];
            }
            _ => {}
        }
    }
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
    /// 輪郭を求めたときの状態（follow.rs）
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
    /// 名前を書く位置。へこんだ形でも部屋の内側になるよう、最も広い横幅の中央を採る。
    pub fn center(&self) -> DVec2 {
        let r: Vec<DVec2> = self.outline.iter().map(|p| DVec2::from(*p)).collect();
        let (lo, hi) = r.iter().fold((DVec2::MAX, DVec2::MIN), |(l, h), p| (l.min(*p), h.max(*p)));
        let mid = (lo + hi) / 2.0;
        let mut best = (0.0, mid);
        for k in [0.5, 0.42, 0.58, 0.33, 0.67, 0.25, 0.75] {
            let y = lo.y + (hi.y - lo.y) * k;
            for (a, b) in crate::roof::clip_line(&r, DVec2::new(0.0, y), DVec2::X) {
                // ほぼ同じ幅なら、中央に近い高さを優先する
                if b - a > best.0 * 1.15 {
                    best = (b - a, DVec2::new((a + b) / 2.0, y));
                }
            }
        }
        best.1
    }
}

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
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Change {
    pub id: Id,
    pub before: Option<Item>,
    pub after: Option<Item>,
}

#[derive(Default, Clone)]
pub struct Data {
    pub levels: BTreeMap<Id, Level>,
    pub grids: BTreeMap<Id, Grid>,
    pub types: BTreeMap<Id, Type>,
    pub elements: HashMap<Id, Element>,
    pub dims: BTreeMap<Id, Dim>,
    pub rooms: BTreeMap<Id, Room>,
    pub roofs: BTreeMap<Id, Assembly>,
    pub assets: BTreeMap<Id, Asset>,
    pub underlays: BTreeMap<Id, Underlay>,
}

impl Data {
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
    }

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
            }
        }
    }

    pub fn z(&self, p: &Point) -> f64 {
        self.levels.get(&p.level).map_or(0.0, |l| l.z) + p.dz
    }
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

enum Message {
    /// 変更を記録し、history の位置を cursor にする。record が None なら Undo/Redo。
    Apply { changes: Vec<Change>, record: Option<String>, cursor: i64, next: Id },
    Load { seq: i64, reply: Sender<Result<Vec<Change>>> },
    Copy { to: PathBuf, reply: Sender<Result<()>> },
}

pub struct Doc {
    pub data: Data,
    pub path: PathBuf,
    next: Id,
    /// ファイルごとに決まる値。IFC の GlobalId の元にする。
    pub uid: u64,
    /// 操作の名前。先頭から cursor 個が適用済み。
    labels: Vec<String>,
    cursor: usize,
    writer: Option<Sender<Message>>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// 保存に失敗したときの内容
    pub error: Arc<Mutex<Option<String>>>,
}

impl Doc {
    /// ファイルを開く。なければ作る。
    pub fn open(path: &Path) -> Result<Doc> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let db = Connection::open(path).with_context(|| format!("{} を開けない", path.display()))?;
        db.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA cache_size = -8192;
             CREATE TABLE IF NOT EXISTS items (id INTEGER PRIMARY KEY, json TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS history (seq INTEGER PRIMARY KEY, label TEXT NOT NULL, changes TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value INTEGER NOT NULL);",
        )
        .with_context(|| format!("{} は light-bim のファイルではない", path.display()))?;
        let mut data = Data::default();
        {
            let mut q = db.prepare("SELECT id, json FROM items")?;
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                let item = serde_json::from_str(r.get_ref(1)?.as_str()?)?;
                data.set(r.get(0)?, Some(item));
            }
        }
        let meta = |key: &str| -> Result<Option<i64>> {
            Ok(db.query_row("SELECT value FROM meta WHERE key = ?", [key], |r| r.get(0)).optional()?)
        };
        let (next, cursor) = (meta("next")?.unwrap_or(1) as Id, meta("cursor")?.unwrap_or(0) as usize);
        let uid = match meta("uid")? {
            Some(v) => v as u64,
            None => {
                use std::hash::{BuildHasher, Hasher};
                let v = std::collections::hash_map::RandomState::new().build_hasher().finish();
                db.execute("INSERT INTO meta VALUES ('uid', ?)", [v as i64])?;
                v
            }
        };
        let labels = db
            .prepare("SELECT label FROM history ORDER BY seq")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        let error = Arc::new(Mutex::new(None));
        let (tx, rx) = channel();
        let failed = error.clone();
        let thread = std::thread::spawn(move || write_loop(db, rx, &failed));
        Ok(Doc {
            data,
            path: path.into(),
            next,
            uid,
            cursor: cursor.min(labels.len()),
            labels,
            writer: Some(tx),
            thread: Some(thread),
            error,
        })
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

    fn send(&self, m: Message) {
        if self.writer.as_ref().is_none_or(|w| w.send(m).is_err()) {
            *self.error.lock().unwrap() = Some("保存処理が止まっている".into());
        }
    }

    /// 変更を適用して記録する。実際に変わった分だけを返す。
    /// 変更に伴って決まる内容（部屋の輪郭など）も求め、1回の操作として一緒に記録する。
    pub fn commit(&mut self, label: &str, items: Vec<(Id, Option<Item>)>) -> Vec<Change> {
        let mut changes: Vec<Change> = vec![];
        self.apply(items, &mut changes);
        let more = crate::follow::follow(&self.data, &changes);
        self.apply(more, &mut changes);
        if changes.is_empty() {
            return changes;
        }
        self.labels.truncate(self.cursor);
        self.labels.push(label.into());
        self.cursor += 1;
        self.send(Message::Apply {
            changes: changes.clone(),
            record: Some(label.into()),
            cursor: self.cursor as i64,
            next: self.next,
        });
        changes
    }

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
    pub fn travel(&mut self, forward: bool) -> Result<Vec<Change>> {
        let seq = if forward { self.cursor + 1 } else { self.cursor };
        if seq == 0 || seq > self.labels.len() {
            return Ok(vec![]);
        }
        let (tx, rx) = channel();
        self.send(Message::Load { seq: seq as i64, reply: tx });
        let mut changes = rx.recv().map_err(|_| anyhow!("履歴を読めない"))??;
        if !forward {
            changes.reverse();
            for c in &mut changes {
                std::mem::swap(&mut c.before, &mut c.after);
            }
        }
        for c in &changes {
            self.data.set(c.id, c.after.clone());
        }
        self.cursor = if forward { seq } else { seq - 1 };
        self.send(Message::Apply {
            changes: changes.clone(),
            record: None,
            cursor: self.cursor as i64,
            next: self.next,
        });
        Ok(changes)
    }

    /// 別の場所へ写しを保存する
    pub fn copy_to(&self, to: &Path) -> Result<()> {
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

fn write_loop(mut db: Connection, rx: Receiver<Message>, failed: &Mutex<Option<String>>) {
    while let Ok(m) = rx.recv() {
        match m {
            Message::Apply { changes, record, cursor, next } => {
                if let Err(e) = write(&mut db, &changes, record, cursor, next) {
                    *failed.lock().unwrap() = Some(format!("保存できない: {e}"));
                }
            }
            Message::Load { seq, reply } => {
                let read = || -> Result<Vec<Change>> {
                    let json: String =
                        db.query_row("SELECT changes FROM history WHERE seq = ?", [seq], |r| r.get(0))?;
                    Ok(serde_json::from_str(&json)?)
                };
                let _ = reply.send(read());
            }
            Message::Copy { to, reply } => {
                let copy = || -> Result<()> {
                    // 途中で失敗しても元のファイルを壊さないよう、別名で作ってから置き換える
                    let tmp = to.with_extension("lbim-tmp");
                    let _ = std::fs::remove_file(&tmp);
                    db.execute("VACUUM INTO ?", [tmp.to_string_lossy()])?;
                    std::fs::rename(&tmp, &to)?;
                    Ok(())
                };
                let _ = reply.send(copy());
            }
        }
    }
}

fn write(db: &mut Connection, changes: &[Change], record: Option<String>, cursor: i64, next: Id) -> Result<()> {
    let tx = db.transaction()?;
    {
        let mut put = tx.prepare_cached("INSERT OR REPLACE INTO items VALUES (?, ?)")?;
        let mut del = tx.prepare_cached("DELETE FROM items WHERE id = ?")?;
        for c in changes {
            match &c.after {
                Some(i) => put.execute(params![c.id, serde_json::to_string(i)?])?,
                None => del.execute([c.id])?,
            };
        }
        if let Some(label) = record {
            tx.execute("DELETE FROM history WHERE seq >= ?", [cursor])?;
            tx.execute("INSERT INTO history VALUES (?, ?, ?)", params![cursor, label, serde_json::to_string(changes)?])?;
        }
        tx.execute("INSERT OR REPLACE INTO meta VALUES ('cursor', ?), ('next', ?)", params![cursor, next])?;
    }
    tx.commit()?;
    Ok(())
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
        assert!(d.error.lock().unwrap().is_none());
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
            body: Body::Wall { a: p(0.0, 0.0), b: p(5.0, 0.0), top: p(0.0, 0.0), offset: 50.0, openings: vec![], bulge: 0.5, attach: false },
        };
        wall.map_xy(|p| DVec2::new(-p.x, p.y)); // 左右反転
        let Body::Wall { offset, bulge, .. } = wall.body else { unreachable!() };
        assert_eq!((offset, bulge), (-50.0, -0.5));
    }
}
