//! 編集の状態と操作。画面は native/ の Swift で、native.rs がつなぐ。
//!
//! - 道具と操作の一覧（名前、キー、作図の設定）：actions.rs
//! - Swift の画面に出す項目：page.rs、pages.rs、asks.rs と、render.rs・drawings.rs・viewer.rs などの末尾
//! - 作図面：shell.rs（1コマの描画）、keys.rs（処理の流れとキー）、viewport.rs、tools.rs、gestures.rs、lines.rs
//!
//! 操作が画面に反映されるまで
//! 1. メニューやキーは Action になり、App::run に入る。作図面のクリックは tools.rs の App::click に入る
//! 2. 建物を変える操作は、変更する項目の一覧（Items）を作り、App::commit に渡す
//! 3. App::commit は、Doc::commit でデータと保存を進め、App::applied で立体（Model::update）と選択を直す
//! 4. 次に画面を描くとき、Engine が変わった部材だけを GPU へ送る

mod actions;
mod asks;
mod choices;
mod drawings;
mod gestures;
mod groups;
mod keys;
mod later;
mod lines;
mod models;
mod motion;
mod native;
mod pace;
mod page;
mod pages;
mod render;
mod shell;
mod tables;
mod theme;
mod tools;
mod underlay;
mod viewer;
mod viewport;

pub use shell::Headless;

use crate::build::{self, Builder, Items, Template, Twist};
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
use std::collections::{HashMap, HashSet};
use std::sync::Weak;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
pub use actions::{Action, Layout, Options, Range, Shape, Tool};
pub use gestures::{Hand, Speed};
pub use models::{guess, standing};
pub use pace::Pace;
use tools::{FLOORS, Snap, UPSIDE_DOWN, set_ends};

/// 平面と3Dの画像の形式。描いた光の強さを、画面の色（sRGB）に直して保存する。
pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// 開いている補助画面
#[derive(Default)]
pub struct Windows {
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

/// 作図面の上に重なった欄で隠れる幅（ポイント）
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Cover {
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
    /// 欄を開いたときの、左と右の幅。見出しだけに縮めている間も変わらない。
    pub sides: [f32; 2],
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
    pub lines: Option<((u64, Id, (u32, u32), [u32; 2]), Vec<Vec<DVec3>>, Vec<Vec<DVec2>>)>,
    /// 符号ごとの使用数と、それを数えたときの編集の回数
    pub uses: Option<(u64, HashMap<Id, usize>)>,
    /// 表示中の表と、それを求めたときの編集の回数
    pub table: Option<(tables::Key, tables::Made)>,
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
    /// カーソルの下の部材。画面では淡い赤になる。
    hovered: Option<Id>,
    /// 3Dで見せる高さの範囲。`look` が `Look::clip` に直す。
    range: Range,
    /// 隠している分類（ビットごと）
    pub hidden: u32,
    /// 平面で、床と屋根の面を隠し、輪郭だけを破線で描くか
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
            cache: Cache { regions: None, edits: 0, panels_changed: 0, strokes: None, lines: None, uses: None, table: None },
            control: Control { hand: Hand::default(), speed: Speed::default(), settings: None, pace: Pace::default(), slow: false, fingers: false, smart: false, touched: Instant::now() },
            notice: Notice { trouble: None, checked: 0, message: None },
            viewer: Default::default(),
            play: Default::default(),
            work: Default::default(),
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

    /// 次に置く部材の符号を決める。部品の高さや、基礎のせいなど、符号によって変わる設定の初めの値も合わせる。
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
        if tool.moves() && self.selected.is_empty() {
            return self.say("先に部材を選択してください");
        }
        self.tool = tool;
        (self.input.arc_end, self.input.picked) = (None, None);
        self.input.points.clear();
        self.input.typed.clear();
        self.hovered = None;
        if !tool.moves() && tool != Tool::Select {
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
        let old = std::mem::replace(&mut self.cover, c);
        // 欄を見出しだけに縮めたか、開いただけなら、建物の位置を動かさない。空いた幅は、次に全体を表示するときに使う。
        if (old.sides, old.top, old.bottom) != (c.sides, c.top, c.bottom) {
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
            let open = self.panes[pane].cam.open;
            let t = open * 0.9;
            let r = (0..8).map(|n| {
                let v = Vec3::new((n & 1) as f32, (n >> 1 & 1) as f32, (n >> 2) as f32) * size - size / 2.0;
                (v.dot(up).abs() / (t * high)).max(v.dot(right).abs() / (t * wide)) - v.dot(front)
            });
            let far = r.fold(5.0, f32::max);
            let mut cam = Camera::look(mid + dir * far, mid);
            cam.eye += (up * down - right * across) * 2.0 * far * open;
            cam.open = open;
            cam
        };
        self.panes[pane].fitted = true;
        self.panes[pane].home = Some(self.panes[pane].cam);
    }

    /// 今の3Dの視点と、表示の条件
    fn sight(&self) -> Sight {
        let p = &self.panes[1];
        Sight { cam: p.cam, fitted: p.fitted, home: p.home, hidden: self.hidden, range: self.range, level: self.level }
    }

    /// 控えておいた3Dの視点と、表示の条件に戻す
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
            Action::Delete => self.delete_selected(),
            Action::SelectAll => self.select_all(),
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
            Action::CopyUp => self.ask_copy_up(),
            Action::Attach | Action::Reverse => self.change_walls(a == Action::Reverse),
            // ---- 複数の部材や部屋をまとめて作る ----
            Action::AutoRooms => self.fill_rooms(),
            Action::RoomTrims => self.trim_rooms(),
            Action::FloorPosts => self.support_floors(),
            Action::GridColumns | Action::GridBeams | Action::GridSlabs => self.fill_grid(match a { Action::GridColumns => Tool::Column, Action::GridBeams => Tool::Beam, _ => Tool::Slab }, z, top),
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
            Action::Grids => self.ask_grids(),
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
            Action::Ifc => self.ask_ifc(),
            Action::Check => self.windows.checks = Some(self.model.check(&self.doc.data)),
            // ---- ファイル ----
            Action::New => self.windows.new = true,
            Action::Open => self.ask_open(),
            Action::SaveCopy => self.ask_copy(),
            // ---- 設定 ----
            Action::Hand(h) => self.set_hand(h),
            Action::Pace(p) => self.set_pace(p),
            Action::Speed(s) => self.set_speed(s),
        }
    }

    /// 選んだ部材を削除する。内容を None にした項目を `commit` に渡すと、部材が画面、図面、ファイルから消え、元に戻す履歴に1件加わる。
    fn delete_selected(&mut self) {
        let items = self.selected.iter().map(|i| (*i, None)).collect();
        self.commit("削除", items);
        self.selected.clear();
    }

    /// いま見えている階と分類の部材を、すべて選ぶ。
    /// `look.clip`（表示する高さの範囲）と `look.hidden`（レイヤーで隠した分類）で絞るので、画面に出ていない部材は選ばれない。
    /// 選んだ番号は `selected` に入り、画面では選択の色になって、設定の欄（⌘T）と移動や複写の対象になる。
    fn select_all(&mut self) {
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

    /// 「上の階へ」の小さなウィンドウを開く。値は `windows.copy_up` に入り、asks.rs が階数、回数、ねじりの入力欄として表示する。
    fn ask_copy_up(&mut self) {
        // ねじりの中心は、床や通り芯の中央を初めの値にする
        let c = |along| {
            let p = build::grid_positions(&self.doc.data, along);
            p.first().zip(p.last()).map_or(0.0, |(a, b)| (a + b) / 2.0)
        };
        self.windows.copy_up = Some((1, 1, Twist { center: DVec2::new(c(true), c(false)), ..Twist::NONE }));
    }

    /// 選んだ壁をまとめて変える。reverse なら、壁の内と外（塗り分けた仕上げの表と裏）を入れ替える。
    /// そうでなければ、`attach`（上端を屋根に合わせるか）を切り替える。この値は joint.rs が読み、壁の上端の形が、屋根の勾配に沿うか、水平になるかが決まる。
    fn change_walls(&mut self, reverse: bool) {
        let walls: Vec<(Id, Element)> = self.selected.iter().filter_map(|i| Some((*i, self.doc.data.elements.get(i)?.clone()))).filter(|e| matches!(e.1.body, Body::Wall { .. })).collect();
        if walls.is_empty() {
            return self.say("先に壁を選択してください");
        }
        if reverse {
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

    /// この階で壁に囲まれていて、まだ部屋のない範囲を、すべて部屋にする。部屋は平面の塗りと室名、面積表と仕上表に表れる。
    fn fill_rooms(&mut self) {
        let made = crate::region::missing_rooms(&self.doc.data, self.level);
        let n = made.len();
        let items = made.into_iter().map(|r| (self.doc.new_id(), Some(Item::Room(r)))).collect();
        self.commit("部屋をまとめて作成", items);
        self.say(if n == 0 { "壁に囲まれていて、まだ部屋のない範囲はありません".into() } else { format!("{n}室を作りました") });
    }

    /// この階の部屋の壁に沿って、幅木と廻り縁を作る。前に作ったものは消して作り直すので、知らせに出す数は、新しく作った分だけを数える。
    fn trim_rooms(&mut self) {
        let items = crate::trim::room_edges(&mut self.doc, self.level);
        let made = items.iter().filter(|i| i.1.is_some()).count();
        if made == 0 {
            return self.say("この階に、壁に囲まれた部屋がありません。先に部屋ツール（Z）で部屋を作ってください");
        }
        self.commit("幅木と廻り縁を作成", items);
        self.say(format!("幅木と廻り縁を{made}本作りました。壁を動かした後は、もう一度実行すると作り直します"));
    }

    /// 選んだ水平な床の下に、束と大引を並べる。
    fn support_floors(&mut self) {
        let ids: Vec<Id> = self.selected.iter().copied().collect();
        let items = crate::trim::floor_posts(&mut self.doc, &ids);
        if items.is_empty() {
            return self.say("先に、水平な床を選択してください");
        }
        let n = items.len();
        self.commit("束と大引を配置", items);
        self.say(format!("束と大引を{n}本置きました"));
    }

    /// 通り芯の交点や区画に、柱、梁、床をまとめて置く。
    ///
    /// - `z`、`top`：いまの階の床の高さと、上の階の高さ（mm）。柱の下端と上端、梁と床の高さになる
    /// - `ty`：道具で選んでいる符号。断面と材料はこの符号から決まり、画面での太さと色になる
    fn fill_grid(&mut self, tool: Tool, z: f64, top: f64) {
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

    /// 通り芯の間隔を決めるウィンドウを開く。今の間隔を `910*4` のような文字に直し、入力欄の初めの値にする。
    fn ask_grids(&mut self) {
        let spans = |along| {
            let p = build::grid_positions(&self.doc.data, along);
            build::format_spans(&p.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>())
        };
        self.windows.grids = Some((spans(true), spans(false), true));
    }

    /// 保存する場所を尋ねて、IFC を書き出す。取り消したときは何もしない。
    fn ask_ifc(&mut self) {
        let name = crate::export::name(&self.doc.path);
        if let Some(p) = rfd::FileDialog::new().add_filter("IFC", &["ifc"]).set_file_name(format!("{name}.ifc")).save_file() {
            self.export_ifc(p);
        }
    }

    /// 建物のファイルを選んで開く。開けなかった理由は、画面の下の知らせに出す。
    fn ask_open(&mut self) {
        if let Some(p) = rfd::FileDialog::new().add_filter("light-bim", &["lbim"]).pick_file() {
            if let Err(e) = self.open(&p, None) {
                self.say(format!("{e:#}"));
            }
        }
    }

    /// 建物のファイルの写しを、選んだ場所に保存する。
    fn ask_copy(&mut self) {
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

/// 通り芯に合わせて、柱（交点）、梁（通り芯の上）、床（区画）を作る。z は床の高さ、top は柱の上端。
fn on_grid(doc: &mut Doc, ty: Id, z: f64, top: f64, tool: Tool) -> Items {
    let mut b = Builder::new(doc);
    match tool {
        Tool::Column => b.columns_on_grid(ty, z, top),
        Tool::Beam => b.beams_on_grid(ty, z),
        _ => b.slabs_on_grid(ty, z),
    }
    b.items
}

/// 同じ所に重ねて置かれた部材か。梁は、始点と終点が逆でも同じとみなす。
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
