//! Swift の画面とのつなぎ。関数の一覧と入力の構造は native/light_bim.h にある。
//! 1コマごとの入力と描画は構造体で、操作と状態は JSON で受け渡す。

use super::pace::{Clock, Power};
use super::shell::Shell;
use super::{Action, App, Layout, Pace, Range, Tool};
use crate::bench::{footprint, mb};
use crate::doc::*;
use crate::engine::Gpu;
use crate::sheet::Sheet;
use crate::tables::KINDS;
use crate::text::number;
use anyhow::{Context as _, Result, anyhow};
use egui::{Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, RawInput, TouchPhase, ViewportId, pos2, vec2};
use serde_json::{Value, json};
use std::ffi::{CStr, CString, c_char, c_void};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Swift から渡される入力1つ。native/light_bim.h の LightBimInput と、項目の順と大きさをそろえる。
/// kind で種類を表し、使う項目は種類ごとに違う。番号の意味は light_bim.h にある。
// Rust の文法：#[repr(C)] で、項目の並びを C と同じ決まりにする。Swift は、この並びを light_bim.h を通して読み書きする。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Input {
    kind: u32,
    mods: u32,
    x: f32,
    y: f32,
    dx: f32,
    dy: f32,
    button: u32,
    code: u32,
    character: u32,
    repeats: u32,
}

/// 1コマを描いた結果。light_bim.h の LightBimFrame と、項目の順と大きさをそろえる。
#[repr(C)]
pub struct Frame {
    wait: f64,
    cursor: u32,
    snapped: u32,
    /// 作図面の中の文字の欄を編集しているか
    editing: u32,
}

/// Swift の作図面1つ分
pub struct Native {
    shell: Shell,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    size: egui::Vec2,
    scale: f32,
    events: Vec<Event>,
    mods: Modifiers,
    pointer: egui::Pos2,
    start: Instant,
    clock: Clock,
    power: Power,
    /// 前に渡した状態。変わっていなければ渡さない。
    sent: String,
    /// 変わりやすい数値（メモリ、描画時間）と、測った時刻
    meter: (Instant, String),
    /// 選択の説明と、それを求めたときの条件
    chosen: ((u64, u64), String),
    /// ナビゲータの内容と、それを求めたときの編集の回数
    nav: Option<((u64, usize), Value)>,
    /// 吸着している点とその名前、吸着した回数
    snap: (Option<(glam::DVec3, String)>, u32),
}

/// 開けなかった理由
static ERROR: Mutex<String> = Mutex::new(String::new());

fn modifiers(m: u32) -> Modifiers {
    let on = |n: u32| m >> n & 1 == 1;
    Modifiers { shift: on(0), ctrl: on(1), alt: on(2), mac_cmd: on(3), command: on(3) }
}

/// 文字のキーの、英語配列での並び。日本語入力の状態に関係なく、同じキーを同じ操作に割り当てる。
const LETTERS: [(u32, char); 50] = [
    (0, 'a'), (1, 's'), (2, 'd'), (3, 'f'), (4, 'h'), (5, 'g'), (6, 'z'), (7, 'x'), (8, 'c'), (9, 'v'), (11, 'b'), (12, 'q'), (13, 'w'), (14, 'e'), (15, 'r'), (16, 'y'), (17, 't'),
    (18, '1'), (19, '2'), (20, '3'), (21, '4'), (22, '6'), (23, '5'), (25, '9'), (26, '7'), (27, '-'), (28, '8'), (29, '0'), (31, 'o'), (32, 'u'), (34, 'i'), (35, 'p'), (37, 'l'), (38, 'j'), (40, 'k'),
    (43, ','), (44, '/'), (45, 'n'), (46, 'm'), (47, '.'), (65, '.'), (67, '*'), (69, '+'), (75, '/'), (78, '-'), (82, '0'), (83, '1'), (84, '2'), (85, '3'), (86, '4'),
];

/// 文字を入力しないキー（Enter、矢印など）。code は macOS のキーの番号。
fn special(code: u32) -> Option<Key> {
    Some(match code {
        36 | 76 => Key::Enter,
        48 => Key::Tab,
        49 => Key::Space,
        51 => Key::Backspace,
        53 => Key::Escape,
        115 => Key::Home,
        116 => Key::PageUp,
        117 => Key::Delete,
        119 => Key::End,
        121 => Key::PageDown,
        99 => Key::F3,
        120 => Key::F2,
        122 => Key::F1,
        123 => Key::ArrowLeft,
        124 => Key::ArrowRight,
        125 => Key::ArrowDown,
        126 => Key::ArrowUp,
        _ => return None,
    })
}

/// キーの文字。日本語入力がかな入力などで英数字以外を返したときは、キーの位置から決める。
fn typed(i: &Input) -> Option<char> {
    char::from_u32(i.character).filter(|c| c.is_ascii_graphic()).or_else(|| LETTERS.iter().find(|l| l.0 == i.code).map(|l| l.1))
}

impl Native {
    /// 建物を開き、作図面の描画を始める。layer は CAMetalLayer で、閉じるまで解放してはいけない。
    /// wake は、別のスレッドの処理が終わり、描き直しが必要になったときに呼ぶ関数。
    unsafe fn open(path: &Path, layer: *mut c_void, size: egui::Vec2, scale: f32, wake: extern "C" fn()) -> Result<Self> {
        let mut d = wgpu::InstanceDescriptor::new_without_display_handle();
        d.backends = wgpu::Backends::METAL;
        let instance = wgpu::Instance::new(d);
        let surface = unsafe { instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(layer)) }?;
        let gpu = Gpu::open(&instance, Some(&surface))?;
        let px = |v: f32| ((v * scale).round() as u32).max(1);
        let mut config = surface.get_default_config(&gpu.adapter, px(size.x), px(size.y)).context("この画面には描画できない")?;
        config.format = wgpu::TextureFormat::Bgra8Unorm;
        // 1にすると、GPUの処理が1コマの時間を少し超えただけで次の更新まで待ち、毎秒30コマに落ちる
        config.desired_maximum_frame_latency = 2;
        surface.configure(&gpu.device, &config);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut shell = Shell::new(gpu, config.format, path)?;
        shell.app.native = true;
        shell.app.remember(super::gestures::settings_file());
        let main = std::thread::current().id();
        // 別のスレッドからの描き直しの要求だけを伝える。画面の処理からの要求は、描いた後にまとめて返す。
        shell.ctx.set_request_repaint_callback(move |_| {
            if std::thread::current().id() != main {
                wake();
            }
        });
        let now = Instant::now();
        Ok(Native {
            shell, surface, config, size, scale, events: vec![], mods: Modifiers::NONE, pointer: pos2(-1.0, -1.0), start: now, clock: Clock::new(now), power: Power::default(),
            sent: String::new(), meter: (now - Duration::from_secs(1), String::new()), chosen: ((u64::MAX, 0), String::new()), nav: None, snap: (None, 0),
        })
    }

    /// 操作があったことを伝え、設定と電力の状態に応じて画面を描き直す頻度を決める
    fn touch(&mut self) {
        let now = Instant::now();
        let slow = match self.shell.app.control.pace {
            Pace::Auto => self.shell.app.rendering().is_some() || self.power.tight(now),
            Pace::Full => false,
            Pace::Half => true,
        };
        self.clock.touch(now, slow);
    }

    /// Swift から渡された指、カーソル、キーの入力を、egui の入力に直してためる。kind の番号は light_bim.h にある。
    fn input(&mut self, i: &Input) {
        let mods = modifiers(i.mods);
        if mods != self.mods {
            self.mods = mods;
            self.events.push(Event::ModifiersChanged(mods));
        }
        if i.kind < 6 {
            self.pointer = pos2(i.x, i.y);
        }
        // カーソルが作図面に戻ってから一度も動いていなくても、指の操作を受け付ける
        if matches!(i.kind, 3..=5) {
            self.events.push(Event::PointerMoved(self.pointer));
        }
        let pressed = matches!(i.kind, 1 | 7);
        match i.kind {
            0 => self.events.push(Event::PointerMoved(self.pointer)),
            1 | 2 => {
                let button = if i.button == 1 { egui::PointerButton::Secondary } else { egui::PointerButton::Primary };
                self.events.extend([Event::PointerMoved(self.pointer), Event::PointerButton { pos: self.pointer, button, pressed, modifiers: mods }]);
            }
            3 => {
                let phase = [TouchPhase::Start, TouchPhase::Move, TouchPhase::End, TouchPhase::Move, TouchPhase::Move][(i.button as usize).min(4)];
                let (unit, source) = match i.button {
                    3 => (MouseWheelUnit::Point, MouseWheelSource::Momentum),
                    4 => (MouseWheelUnit::Line, MouseWheelSource::Wheel),
                    _ => (MouseWheelUnit::Point, MouseWheelSource::Trackpad),
                };
                self.events.push(Event::MouseWheel { unit, delta: vec2(i.dx, i.dy), phase, source, modifiers: mods });
            }
            4 => self.events.push(Event::Zoom(i.dx.exp())),
            5 => self.shell.app.control.smart = true,
            6 => self.events.push(Event::PointerGone),
            7 | 8 => {
                let c = typed(i);
                if let Some(key) = special(i.code).or_else(|| Key::from_name(&c?.to_ascii_uppercase().to_string())) {
                    self.events.push(Event::Key { key, physical_key: None, pressed, repeat: i.repeats != 0, modifiers: mods });
                }
                // 日本語入力を通さず、打った数字と記号をそのまま渡す
                if let Some(c) = c.filter(|_| pressed && !mods.command && !mods.ctrl && special(i.code).is_none()) {
                    self.events.push(Event::Text(c.to_string()));
                }
            }
            _ => {}
        }
        self.touch();
    }

    /// 作図面を1コマ描く。戻り値の wait は、次に描くまでの秒数（0 はすぐ、負なら入力があるまで描かない）。
    fn draw(&mut self) -> Frame {
        let now = Instant::now();
        // 抑えている間は、次のコマの時刻まで待つ
        let at = self.clock.at(now);
        let editing = self.shell.ctx.egui_wants_keyboard_input() as u32;
        let idle = |wait| Frame { wait, cursor: 0, snapped: self.snap.1, editing };
        if at > now {
            return idle((at - now).as_secs_f64());
        }
        let device = self.shell.app.engine.gpu.device.clone();
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Occluded => return idle(-1.0),
            _ => {
                self.shell.app.engine.gpu.configure(&self.surface, &self.config);
                return idle(0.02);
            }
        };
        self.shell.app.control.slow = self.clock.slow;
        self.clock.drew(now);
        let mut input = RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Default::default(), self.size)),
            time: Some(self.start.elapsed().as_secs_f64()),
            events: std::mem::take(&mut self.events),
            focused: true,
            max_texture_side: Some(device.limits().max_texture_dimension_2d as usize),
            ..Default::default()
        };
        input.viewports.entry(ViewportId::ROOT).or_default().native_pixels_per_point = Some(self.scale);
        let view = frame.texture.create_view(&Default::default());
        let (out, delay) = self.shell.frame(input, &view, [self.config.width, self.config.height]);
        self.shell.app.engine.gpu.queue.present(frame);
        self.note_snap();
        if delay.is_zero() {
            self.clock.moving(Instant::now());
        }
        use egui::CursorIcon as C;
        Frame {
            // 1日より先の予約は、描き直しの要求がないことを表す
            wait: if delay.as_secs() > 86_400 { -1.0 } else { delay.as_secs_f64() },
            cursor: match out.cursor_icon {
                C::Grab => 1,
                C::Grabbing => 2,
                C::Copy => 3,
                C::ResizeHorizontal | C::ResizeColumn => 4,
                C::Text => 5,
                C::PointingHand => 6,
                _ => 0,
            },
            snapped: self.snap.1,
            editing: self.shell.ctx.egui_wants_keyboard_input() as u32,
        }
    }

    /// 端点や交点などに新しく吸着したら数える。刻みへの吸着は、動かすたびに起きるので数えない。
    fn note_snap(&mut self) {
        let snap = self.shell.app.input.snap.as_ref().filter(|s| !s.label.ends_with("刻み") && s.label != "スナップなし");
        let same = match (snap, &self.snap.0) {
            // 線への吸着では点が動き続けるので、線の名前だけを比べる
            (Some(s), Some(old)) => s.label == old.1 && (s.p == old.0 || !s.guides.is_empty()),
            _ => false,
        };
        self.snap.1 += (snap.is_some() && !same) as u32;
        self.snap.0 = snap.map(|s| (s.p, s.label.clone()));
    }

    /// 画面の状態。前に渡したときから変わっていなければ None。
    fn state(&mut self) -> Option<String> {
        let now = Instant::now();
        let a = &mut self.shell.app;
        if now.duration_since(self.meter.0) > Duration::from_millis(500) {
            let frame: f32 = a.panes.iter().map(|p| p.stats.cpu_ms).sum();
            self.meter = (now, format!("メモリ {:.0}MB　描画 {frame:.1}ms　編集 {:.1}ms", mb(footprint().0), a.edit_ms));
        }
        let key = (a.cache.edits, a.selected.stamp());
        if self.chosen.0 != key {
            self.chosen = (key, a.describe());
        }
        let own = a.views().len();
        if self.nav.as_ref().is_none_or(|n| n.0 != (a.cache.edits, own)) {
            self.nav = Some(((a.cache.edits, own), a.navigator()));
        }
        let nav = &self.nav.as_ref()?.1;
        let sheet = a.shown_sheet().filter(|_| a.layout == Layout::Sheets);
        let hint = a.hint();
        let s = json!({
            "tool": format!("{:?}", a.tool),
            "layout": format!("{:?}", a.layout),
            "level": a.level,
            "range": format!("{:?}", a.range),
            "nav": nav,
            "view": sheet.and_then(|s| a.views().iter().position(|v| *v == s)),
            // 数量表は、ほかの表の次の番号で表す
            "table": (a.layout == Layout::Tables).then(|| a.kind.map_or(KINDS.len(), |k| k as usize)),
            "asks": a.asking(),
            "viewer": a.viewer.on,
            "work": a.render_state(),
            "hint": hint.0,
            "notice": hint.1,
            "trouble": a.notice.trouble,
            "building": a.doc.path.file_stem().map(|s| s.to_string_lossy()),
            "path": a.doc.path,
            "parts": format!("{} 部材", number(a.doc.data.elements.len() as f64)),
            "chosen": self.chosen.1,
            "selected": a.selected.len(),
            "meter": self.meter.1,
            // 別のスレッドで進めている読み込み：説明と、終わった割合（1%刻み）
            "job": a.under.progress().map(|(t, k)| json!({ "text": t, "part": k.map(|k| (k * 100.0).floor() / 100.0) })),
            "rendering": a.rendering().map(|(d, t)| format!("レンダリング {}%", d * 100 / t.max(1))),
            "left": a.rendering().map(|_| a.windows.studio.as_ref().map_or(String::new(), |s| s.left_text())),
            "undo": a.doc.undo_label(),
            "redo": a.doc.redo_label(),
            "hidden": a.hidden,
            // レイヤーの一覧を作り直す目印と、符号ごとに隠しているもの
            "edits": a.cache.edits,
            "veiled": a.model.veiled.iter().collect::<std::collections::BTreeSet<_>>(),
            "xray": a.xray,
            "shade": a.viewer.shade,
            "fine": a.viewer.fine,
            // 部材の動き：表示している時刻と終わりの時刻（0.1秒刻み）、再生中か
            "motion": a.span().map(|end| json!([(a.play.time * 10.0).round() / 10.0, end, a.play.running])),
            "hand": format!("{:?}", a.control.hand),
            "speed": format!("{:?}", a.control.speed),
            "pace": format!("{:?}", a.control.pace),
            "form": a.page_stamp(),
        })
        .to_string();
        if s == self.sent {
            return None;
        }
        self.sent.clone_from(&s);
        Some(s)
    }

    /// Swift からの操作を1つ実行し、結果を返す。text は、操作の名前を do に入れた JSON。
    fn command(&mut self, text: &str) -> Result<Value> {
        let v: Value = serde_json::from_str(text)?;
        let word = |k: &str| v[k].as_str().unwrap_or("");
        let tool = || Tool::ALL.iter().find(|t| format!("{:?}", t.0) == word("tool")).map(|t| t.0);
        let id = |k: &str| v[k].as_u64().unwrap_or(0) as Id;
        self.touch();
        let wants = self.shell.ctx.egui_wants_keyboard_input();
        let a = &mut self.shell.app;
        match word("do") {
            // 道具、操作、分類の一覧。起動したときに1回だけ使う。
            "catalog" => return Ok(catalog()),
            "run" => {
                let name = word("name");
                // 作図面の中の文字の欄を使っている間は、コピーと貼り付けを文字に対して行う
                match (name, wants) {
                    ("Copy", true) => self.events.push(Event::Copy),
                    ("Paste", true) => self.events.push(Event::Paste(word("text").into())),
                    ("Copy", _) => a.copy(),
                    ("Paste", _) => a.paste(),
                    _ => {
                        let action = actions().find(|x| format!("{x:?}") == name).with_context(|| format!("操作 {name} がない"))?;
                        a.run(action);
                    }
                }
            }
            "level" => {
                a.level = id("id");
                a.input.points.clear();
                if !matches!(a.layout, Layout::Plan | Layout::Split) {
                    a.run(Action::Layout(Layout::Plan));
                }
            }
            "levels" => a.windows.levels = true,
            "view" => {
                if let Some(s) = a.views().get(id("n") as usize).copied() {
                    a.show_sheet(s);
                }
            }
            "scene" => {
                // 先に3Dのタブへ移る。レンダリングのタブから移ると、保存しておいた3Dの視点に戻るため。
                a.go(Layout::Space);
                a.go_view(id("id"), None);
            }
            "table" => {
                a.kind = KINDS.get(id("n") as usize).map(|k| k.0);
                a.go(Layout::Tables);
            }
            "role" => a.set_layers(a.hidden ^ 1 << id("n").min(20), a.model.veiled.clone()),
            "layers" => return Ok(a.layers()),
            "layer" => a.set_layer(v["role"].as_u64(), v["type"].as_u64().map(|t| t as Id), v["on"].as_bool().unwrap_or(true), v["solo"].as_bool().unwrap_or(false)),
            "layers.all" => a.every_layer(true),
            "layers.none" => a.every_layer(false),
            // レイヤーの部材をすべて選ぶ
            "pick" => {
                let (role, ty) = (v["role"].as_u64(), v["type"].as_u64());
                let d = &a.doc.data;
                let fits = |t: Id| Some(t as u64) == ty || ty.is_none() && d.types.get(&t).is_some_and(|t| Some(t.role as u64) == role);
                let ids: Vec<Id> = d.elements.iter().filter(|e| fits(e.1.ty)).map(|e| *e.0).collect();
                a.select(ids, false);
            }
            "xray" => a.xray = !a.xray,
            "shade" => a.toggle_shade(),
            "fine" => a.toggle_fine(),
            "seek" => a.seek(v["to"].as_f64().unwrap_or(0.0)),
            // 設定を開く。道具を選んだときに外れた選択があれば戻す。
            "settings" => {
                if let Some(t) = tool() {
                    a.restore_selection(t);
                }
                let t = tool().unwrap_or_else(|| a.tool_to_set());
                return Ok(json!({ "tool": format!("{t:?}") }));
            }
            // 画面の項目。event があれば、[項目の名前, 値] の変更を先に済ませる。
            "page" => {
                let e = v["event"].as_array().and_then(|e| Some((e.first()?.as_str()?.to_owned(), e.get(1)?.clone())));
                return a.page(word("name"), tool(), e);
            }
            "dismiss" => a.dismiss(word("name")),
            "types" => return Ok(a.type_menu(tool().context("道具がない")?)),
            "type" => a.pick_type(tool().context("道具がない")?, id("id")),
            "finishes" => return Ok(a.finishes()),
            "finish" => a.set_finish(id("id"), &v),
            "rows" => return Ok(a.table_rows()),
            "csv" => a.save_table(a.kind),
            // 画像の保存。path があれば、場所を聞かずにそこへ書く（コピーで使う）。
            "picture" => return Ok(json!(a.save_picture(v["path"].as_str().map(PathBuf::from)))),
            "unsaved" => {
                let (any, busy) = a.unsaved();
                return Ok(json!({ "any": any, "busy": busy }));
            }
            "cancel" => a.cancel_job(),
            "start" => a.start_render(),
            "stop" => a.stop_render(),
            "open" => a.open(&PathBuf::from(word("path")), None)?,
            // 種類に応じてファイルを読み込む。Finder から作図面へドラッグしたときに使う。
            "load" => {
                let p = PathBuf::from(word("path"));
                match p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).as_deref() {
                    Some("lbim") => a.open(&p, None)?,
                    Some("ifc") => a.load_ifc(p, crate::ifc_read::How::View),
                    Some("glb" | "gltf") => a.load_model(p),
                    _ => a.ask_underlay(&p),
                }
            }
            "dark" => a.darken(v["on"].as_bool().unwrap_or(false)),
            // 作図面の上に浮かせた欄で隠れる幅：左、右、上、下
            "cover" => {
                let n = |k: usize| v["by"][k].as_f64().unwrap_or(0.0) as f32;
                a.set_cover(super::Cover { left: n(0), right: n(1), top: n(2), bottom: n(3) });
            }
            "front" => a.front(v["on"].as_bool().unwrap_or(true)),
            // 部材の位置を画面の座標で返す（動作の確認用）
            "where" => {
                let s = a.screen(0);
                let p = |k: &str| v[k].as_f64().unwrap_or(0.0);
                let z = a.work_z();
                let at = s.at(glam::DVec3::new(p("x"), p("y"), z)).context("画面の外")?.0;
                return Ok(json!([at.x, at.y]));
            }
            // 動作の確認に使う：平面の表示範囲（m）、3Dの視点の位置と向き
            "camera" => {
                let c = a.panes[1].cam;
                return Ok(json!([a.panes[0].cam.ortho, c.eye.x, c.eye.y, c.eye.z, c.yaw, c.pitch]));
            }
            other => return Err(anyhow!("知らない指示：{other}")),
        }
        Ok(Value::Null)
    }
}

/// 名前で呼べる操作
fn actions() -> impl Iterator<Item = Action> {
    let more = [Action::Range(Range::All), Action::Range(Range::Cut), Action::Range(Range::Only)];
    let hands = [super::Hand::Trackpad, super::Hand::Mouse].map(Action::Hand);
    let tools = Tool::ALL.iter().map(|t| Action::Tool(t.0));
    Action::ALL.iter().map(|a| a.0).chain(more).chain(hands).chain(Pace::ALL.map(|p| Action::Pace(p.0))).chain(super::Speed::ALL.map(|s| Action::Speed(s.0))).chain(tools)
}

/// 起動したときに1度だけ Swift へ渡す一覧：道具、機能、分類、表、速さの選択肢
fn catalog() -> Value {
    let tools: Vec<Value> = Tool::ALL.iter().map(|t| json!({ "id": format!("{:?}", t.0), "name": t.1, "alias": t.3, "key": t.2.name() })).collect();
    let actions: Vec<Value> = Action::ALL.iter().map(|a| json!({ "id": format!("{:?}", a.0), "name": a.1, "alias": a.2, "key": a.3 })).collect();
    let choices = |list: Vec<(String, &str)>| list.into_iter().map(|(i, n)| json!({ "id": i, "name": n })).collect::<Vec<_>>();
    json!({
        "tools": tools,
        "actions": actions,
        "roles": Role::ALL.iter().map(|r| json!({ "n": *r as u32, "name": r.label() })).collect::<Vec<_>>(),
        "tables": KINDS.iter().map(|k| k.1).chain(["数量表"]).collect::<Vec<_>>(),
        "speeds": choices(super::Speed::ALL.iter().map(|s| (format!("{:?}", s.0), s.2)).collect()),
        "paces": choices(Pace::ALL.iter().map(|p| (format!("{:?}", p.0), p.2)).collect()),
    })
}

impl App {
    /// 設定の画面を作り直すかどうかを決める文字列。視点は、視点の一覧を出す画面でだけ含める。
    fn page_stamp(&self) -> String {
        let cam = self.panes[1].cam;
        let eye = if self.viewer.on || self.layout == Layout::Render { format!("{:?}", (cam.eye, cam.yaw, cam.pitch, self.windows.studio.as_ref().is_some_and(|s| s.busy()))) } else { String::new() };
        let job = self.windows.drawings.as_ref().filter(|_| self.exporting()).map(|_| (self.cache.edits, Instant::now().duration_since(self.control.touched).as_millis() / 300));
        // 別のスレッドで計算した表と、図面の一覧の枚数
        let made = (self.cache.table.as_ref().map(|t| t.0), self.windows.drawings.as_ref().map(|d| d.count()));
        format!("{} {} {} {job:?} {made:?} {eye}", self.cache.edits, self.selected.stamp(), self.level)
    }

    /// レイヤーの一覧：部材のある分類と、その中の符号
    fn layers(&mut self) -> Value {
        self.used(0);
        let Some((_, uses)) = &self.cache.uses else { return json!([]) };
        let types = &self.doc.data.types;
        let list: Vec<Value> = Role::ALL.iter().filter_map(|r| {
            let mut rows: Vec<(&str, Id, usize)> = uses.iter().filter_map(|(i, n)| types.get(i).filter(|t| t.role == *r).map(|t| (t.name.as_str(), *i, *n))).collect();
            if rows.is_empty() {
                return None;
            }
            rows.sort_unstable();
            let inner: Vec<Value> = rows.iter().map(|(name, i, n)| json!({ "id": i, "name": name, "count": n, "on": !self.model.veiled.contains(i) })).collect();
            let total: usize = rows.iter().map(|r| r.2).sum();
            Some(json!({ "role": *r as u32, "name": r.label(), "count": total, "on": self.hidden >> *r as u32 & 1 == 0, "types": inner }))
        }).collect();
        json!(list)
    }

    /// レイヤーの表示を切り替える。solo なら、それだけを表示する。
    fn set_layer(&mut self, role: Option<u64>, ty: Option<Id>, on: bool, solo: bool) {
        let types = &self.doc.data.types;
        let of = |i: Id| types.get(&i).map(|t| t.role as u64);
        let Some(role) = role.or_else(|| of(ty?)).filter(|r| *r < Role::ALL.len() as u64) else { return };
        let bit = 1u32 << role;
        let (mut hidden, mut veiled) = (self.hidden, self.model.veiled.clone());
        // 同じ分類の、ほかの符号
        let rest = |t: Id| types.iter().filter(move |x| x.1.role as u64 == role && *x.0 != t).map(|x| *x.0);
        match (ty, solo) {
            (None, true) => {
                hidden = (1 << Role::ALL.len()) - 1 & !bit;
                veiled.retain(|i| of(*i) != Some(role));
            }
            (Some(t), true) => {
                hidden = (1 << Role::ALL.len()) - 1 & !bit;
                veiled.extend(rest(t));
                veiled.remove(&t);
            }
            (None, false) => hidden = if on { hidden & !bit } else { hidden | bit },
            (Some(t), false) if on => {
                // 分類ごと隠しているときは、この符号だけが表示されるようにする
                if hidden & bit != 0 {
                    veiled.extend(rest(t));
                    hidden &= !bit;
                }
                veiled.remove(&t);
            }
            (Some(t), false) => drop(veiled.insert(t)),
        }
        self.set_layers(hidden, veiled);
    }

    /// 「一覧表」の中身。計算の途中なら空の表と説明を渡す。計算が終わると page_stamp が変わるので、Swift がもう一度この関数を呼ぶ。
    fn table_rows(&mut self) -> Value {
        match self.table(Duration::ZERO) {
            Some((t, _)) => json!({ "head": t.head, "widths": t.widths, "rows": t.rows, "note": t.note }),
            None => json!({ "wait": super::tables::COUNTING }),
        }
    }

    /// 階、断面図、立面図の一覧
    fn navigator(&self) -> Value {
        let d = &self.doc.data;
        let sorted = d.sorted_levels();
        // key は、上の階までの高さ（階高）
        let tall = |n: usize| sorted.get(n + 1).map_or(String::new(), |u| number((u.1.z - sorted[n].1.z).round()));
        let levels: Vec<Value> = sorted.iter().enumerate().rev().map(|(n, (i, l))| json!({ "id": i, "name": l.name, "key": tall(n) })).collect();
        let (mut sections, mut elevations) = (vec![], vec![]);
        for (n, s) in self.views().iter().enumerate() {
            let to = if matches!(s, Sheet::Elevation(_)) { &mut elevations } else { &mut sections };
            to.push(json!({ "id": n, "name": s.title(d) }));
        }
        let scenes: Vec<Value> = d.scenes.iter().map(|(i, s)| json!({ "id": i, "name": s.name })).collect();
        json!({ "levels": levels, "sections": sections, "elevations": elevations, "scenes": scenes })
    }

    /// 選んだ部材の符号、長さ、体積
    fn describe(&self) -> String {
        let d = &self.doc.data;
        let Some(first) = self.selected.iter().next() else { return String::new() };
        // 線だけを選んでいるときは、体積の代わりに長さを示す
        let lines: Vec<f64> = self.selected.iter().filter_map(|i| d.elements.get(i)).filter(|e| e.is_line()).filter_map(|e| Some(e.path()?.len())).collect();
        if lines.len() == self.selected.len() {
            let head = if lines.len() > 1 { format!("線を {} 本選択", lines.len()) } else { "作図線".into() };
            return format!("{head}　長さ {} mm", number(lines.iter().sum::<f64>().round()));
        }
        let volume: f64 = self.selected.iter().filter_map(|i| self.model.net.get(i)).map(|n| n.volume).sum::<f64>().max(0.0);
        if self.selected.len() > 1 {
            return format!("{} 個を選択　体積 {volume:.3} m³", number(self.selected.len() as f64));
        }
        let name = d.elements.get(first).and_then(|e| d.types.get(&e.ty)).map_or("", |t| t.name.as_str());
        let length = self.model.net.get(first).map_or(0.0, |n| n.length) * 1000.0;
        let length = if length > 0.0 { format!("長さ {} mm　", number(length.round())) } else { String::new() };
        format!("{name}　{length}体積 {volume:.3} m³")
    }

    /// 次の操作の案内と、直前の操作の結果の知らせ
    fn hint(&self) -> (String, Option<String>) {
        let recent = self.notice.message.as_ref().filter(|m| m.1.elapsed().as_secs_f32() < 6.0).map(|m| m.0.clone());
        let text = if let Some(b) = self.doing() {
            b.to_owned()
        } else if !self.layout.modeling() {
            "Esc で作図の画面に戻ります".into()
        } else if self.arc_ends().is_some() {
            super::choices::ARC_HINT.into()
        } else {
            let hints = self.hints();
            format!("{}：{}", self.tool.info().1, hints[(self.input.points.len() + self.input.picked.is_some() as usize).min(hints.len() - 1)])
        };
        (text, recent)
    }
}

// ---- Swift から呼ぶ関数 ----

fn give(s: impl Into<Vec<u8>>) -> *mut c_char {
    CString::new(s).unwrap_or_default().into_raw()
}

/// 終端のある文字列を読む。空のポインタなら空の文字列。
unsafe fn read<'a>(p: *const c_char) -> &'a str {
    if p.is_null() { "" } else { unsafe { CStr::from_ptr(p) }.to_str().unwrap_or("") }
}

/// # Safety
/// path は終端のある文字列、layer は CAMetalLayer で、lb_close を呼ぶまで解放してはいけない。
// Rust の文法：no_mangle は、関数の名前を変えずに書き出す指定。付けないと、コンパイラーが名前に型などの情報を足すので、Swift から見つけられない。
// extern "C" は、引数と戻り値の渡し方を C にそろえる指定。
// Box::into_raw は、値の解放を Rust に任せるのをやめて、メモリのアドレスだけを返す。lb_close で Box に戻して捨てるまで、メモリに残る。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lb_open(path: *const c_char, layer: *mut c_void, w: f32, h: f32, scale: f32, wake: extern "C" fn()) -> *mut Native {
    match unsafe { Native::open(Path::new(read(path)), layer, vec2(w, h), scale, wake) } {
        Ok(n) => Box::into_raw(Box::new(n)),
        Err(e) => {
            *ERROR.lock().unwrap_or_else(|e| e.into_inner()) = format!("{e:#}");
            std::ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn lb_error() -> *mut c_char {
    give(ERROR.lock().unwrap_or_else(|e| e.into_inner()).clone())
}

/// # Safety
/// n は lb_open が返したもの。以後は使えない。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lb_close(n: *mut Native) {
    if !n.is_null() {
        drop(unsafe { Box::from_raw(n) });
    }
}

/// # Safety
/// n は lb_open が返したもの。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lb_resize(n: *mut Native, w: f32, h: f32, scale: f32) {
    let n = unsafe { &mut *n };
    (n.size, n.scale) = (vec2(w, h), scale);
    let px = |v: f32| ((v * scale).round() as u32).max(1);
    (n.config.width, n.config.height) = (px(w), px(h));
    n.shell.app.engine.gpu.configure(&n.surface, &n.config);
}

/// # Safety
/// n は lb_open が返したもの。i は読める Input。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lb_input(n: *mut Native, i: *const Input) {
    unsafe { (*n).input(&*i) }
}

/// # Safety
/// n は lb_open が返したもの、text は終端のある文字列。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lb_text(n: *mut Native, text: *const c_char, kind: u32) {
    let (n, text) = unsafe { (&mut *n, read(text).to_owned()) };
    n.events.push(match kind {
        1 => Event::Ime(egui::ImeEvent::Preedit { text, active_range_chars: None }),
        2 => Event::Ime(egui::ImeEvent::Commit(text)),
        _ => Event::Text(text),
    });
    n.touch();
}

/// # Safety
/// n は lb_open が返したもの。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lb_draw(n: *mut Native) -> Frame {
    unsafe { (*n).draw() }
}

/// # Safety
/// n は lb_open が返したもの。変わっていなければ空のポインタを返す。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lb_state(n: *mut Native) -> *mut c_char {
    unsafe { (*n).state() }.map_or(std::ptr::null_mut(), give)
}

/// # Safety
/// n は lb_open が返したもの、json は終端のある文字列。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lb_command(n: *mut Native, json: *const c_char) -> *mut c_char {
    let n = unsafe { &mut *n };
    let out = n.command(unsafe { read(json) }).unwrap_or_else(|e| {
        n.shell.app.say(format!("{e:#}"));
        json!({ "error": format!("{e:#}") })
    });
    give(out.to_string())
}

/// # Safety
/// p はこのファイルの関数が返した文字列か、空のポインタ。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lb_free(p: *mut c_char) {
    if !p.is_null() {
        drop(unsafe { CString::from_raw(p) });
    }
}
