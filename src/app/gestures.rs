//! トラックパッドの指の操作：2本指の視点操作、選んだ部材をつかんで動かす処理、距離の打ち直し。
//! macOS の「3本指のドラッグ」は、アプリには左ドラッグとして伝わる。

use super::{App, Layout, Pace, Tool};
use super::tools::{Screen, parse_input};
use super::viewport::{Drag, tag};
use crate::camera::{Camera, FOV_Y};
use crate::doc::*;
use crate::edit::moved;
use crate::ids::Selection;
use crate::pick;
use crate::text::number;
use egui::{Color32, Event, MouseWheelSource, MouseWheelUnit, Pos2, Stroke, TouchPhase, Ui, vec2};
use glam::{DVec2, DVec3, Vec3};
use std::path::PathBuf;

/// 視点と部材を動かす操作の割り当て
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Hand {
    #[default]
    Trackpad,
    /// 左ドラッグで3Dを回し、2本指のスクロールで拡大する
    Mouse,
}

/// 拡大と移動の速さ。視点の回転は、角度で決まるので変えない。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Speed {
    /// 指を置いた所が、指の動きとちょうど同じだけ動く
    #[default]
    Even,
    Fast,
    Faster,
}

impl Speed {
    /// (値, 設定ファイルでの名前, 画面での名前)
    pub const ALL: [(Speed, &str, &str); 3] = [(Speed::Even, "even", "標準"), (Speed::Fast, "fast", "速い"), (Speed::Faster, "faster", "とても速い")];

    /// 標準の何倍で動かすか
    pub fn gain(self) -> f32 {
        match self {
            Speed::Even => 1.0,
            Speed::Fast => 1.7,
            Speed::Faster => 2.8,
        }
    }
}

/// 1フレーム分の2本指の動き
pub(super) struct Swipe {
    /// 画面の点
    pub by: egui::Vec2,
    /// 指を置き直した
    pub fresh: bool,
    /// 指を離した後の惰性
    pub inertia: bool,
}

/// つかんで動かしている部材
#[derive(Clone, Copy)]
pub struct Carry {
    /// 基準点（mm）。部材の端、軸線の上、または床の角。
    base: DVec3,
    /// つかんだ位置から基準点までのずれ
    shift: DVec3,
    /// 基準点が軸線の途中にあるときの、軸線の向き
    along: Option<DVec2>,
    /// 今の移動量
    by: DVec2,
}

/// 直前にドラッグで動かした内容。距離を打ち直すときに使う。
pub struct Nudge {
    by: DVec2,
    copy: bool,
    /// 動かす前の選択
    from: Selection,
    /// 動かした後の基準点
    at: DVec3,
    /// 動かした直後の、編集の回数と選択の番号。変わっていたら打ち直せない。
    key: (u64, u64),
    /// 数字を打ち始めたか
    typing: bool,
}

/// 打ち込んだ数値を移動量にする。1つなら by の向きの距離、2つなら横と縦。
fn typed_shift(text: &str, by: DVec2) -> Option<DVec2> {
    match parse_input(text)?[..] {
        [len] => (by.length() > 0.0).then(|| by.normalize() * len),
        [x, y] => Some(DVec2::new(x, y)),
        _ => None,
    }
}

/// 移動量の説明
fn describe(by: DVec2) -> String {
    let mut text = number(by.length());
    if by.x.abs() > 0.5 && by.y.abs() > 0.5 {
        text += &format!("（横 {}　縦 {}）", number(by.x), number(by.y));
    }
    text
}

/// pivot を中心に視点を回す。delta は画面の点。
pub(super) fn orbit(cam: &mut Camera, pivot: Vec3, delta: egui::Vec2) {
    let (dir, right, up) = cam.axes();
    let v = cam.eye - pivot;
    let local = Vec3::new(v.dot(dir), v.dot(right), v.dot(up));
    cam.yaw -= delta.x * 0.006;
    cam.pitch = (cam.pitch - delta.y * 0.006).clamp(-1.55, 1.55);
    let (d, r, u) = cam.axes();
    cam.eye = pivot + d * local.x + r * local.y + u * local.z;
}

/// 立ち位置を変えずに見回す。つかんだ所がカーソルと一緒に動く向きに回す。
pub(super) fn look_around(cam: &mut Camera, delta: egui::Vec2, height: f32) {
    let k = 2.0 * cam.open.atan() / height;
    cam.yaw += delta.x * k;
    cam.pitch = (cam.pitch + delta.y * k).clamp(-1.55, 1.55);
}

/// 設定を保存するファイル
pub(super) fn settings_file() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support/LightBIM/settings.txt"))
}

impl App {
    /// 保存してある割り当てを読み込み、以後の変更も保存する
    pub fn remember(&mut self, file: Option<PathBuf>) {
        let text = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
        self.control.hand = if text.lines().any(|l| l.trim() == "hand=mouse") { Hand::Mouse } else { Hand::Trackpad };
        let pace = text.lines().find_map(|l| l.trim().strip_prefix("pace="));
        self.control.pace = Pace::ALL.iter().find(|p| Some(p.1) == pace).map_or(Pace::Auto, |p| p.0);
        // まだ選んでいなければ、広い敷地でも動きやすい「速い」にする
        let speed = text.lines().find_map(|l| l.trim().strip_prefix("speed="));
        self.control.speed = Speed::ALL.iter().find(|s| Some(s.1) == speed).map_or(Speed::Fast, |s| s.0);
        let on = |key: &str| text.lines().any(|l| l.trim() == format!("{key}=on"));
        (self.viewer.shade, self.viewer.fine) = (on("shade"), on("fine"));
        self.control.settings = file;
    }

    /// 3Dの影の表示を切り替える
    pub fn toggle_shade(&mut self) {
        self.viewer.shade ^= true;
        self.keep("shade", if self.viewer.shade { "on" } else { "off" });
    }

    /// 3Dのリアルな表示を切り替える
    pub fn toggle_fine(&mut self) {
        self.viewer.fine ^= true;
        self.keep("fine", if self.viewer.fine { "on" } else { "off" });
    }

    pub fn set_speed(&mut self, speed: Speed) {
        self.control.speed = speed;
        let (_, key, name) = Speed::ALL.iter().find(|s| s.0 == speed).copied().unwrap_or(Speed::ALL[0]);
        self.say(format!("拡大と移動の速さを「{name}」にしました"));
        self.keep("speed", key);
    }

    /// 指の操作の割り当てを切り替え、設定に保存する
    pub fn set_hand(&mut self, hand: Hand) {
        self.control.hand = hand;
        self.say(match hand {
            Hand::Trackpad => "トラックパッド用の操作にしました（2本指で画面移動と3Dの回転、3本指で部材の移動）",
            Hand::Mouse => "マウス用の操作にしました（左ドラッグで3Dの回転、スクロールで拡大）",
        });
        self.keep("hand", if hand == Hand::Mouse { "mouse" } else { "trackpad" });
    }

    /// 描き直す頻度を切り替え、設定に保存する
    pub fn set_pace(&mut self, pace: Pace) {
        self.control.pace = pace;
        self.say(match pace {
            Pace::Auto => "レンダリングの計算中と、省電力や発熱のときだけ、画面の動きを1秒30コマに抑えます",
            Pace::Full => "画面の動きを常に滑らかにします",
            Pace::Half => "画面の動きを常に1秒30コマに抑えます",
        });
        self.keep("pace", Pace::ALL.iter().find(|p| p.0 == pace).map_or("auto", |p| p.1));
    }

    /// 設定を1つ保存する。ほかの設定の行はそのまま残す。
    fn keep(&mut self, key: &str, value: &str) {
        let Some(f) = &self.control.settings else { return };
        let old = std::fs::read_to_string(f).unwrap_or_default();
        let head = format!("{key}=");
        let mut text: String = old.lines().filter(|l| !l.trim().starts_with(&head)).map(|l| format!("{l}\n")).collect();
        text += &format!("{head}{value}\n");
        let done = f.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(f, text));
        if let Err(e) = done {
            self.say(format!("操作の設定を保存できません：{e}"));
        }
    }

    /// このフレームの2本指の動き。マウスのホイールでは None。
    pub(super) fn swipe(&mut self, ui: &Ui) -> Option<Swipe> {
        let mut out: Option<Swipe> = None;
        ui.input(|i| {
            for e in &i.events {
                let Event::MouseWheel { unit, delta, phase, source, .. } = e else { continue };
                self.control.fingers = matches!(source, MouseWheelSource::Trackpad | MouseWheelSource::Momentum) && *unit == MouseWheelUnit::Point;
                if !self.control.fingers {
                    continue;
                }
                let s = out.get_or_insert(Swipe { by: egui::Vec2::ZERO, fresh: false, inertia: false });
                s.inertia = *source == MouseWheelSource::Momentum;
                s.fresh |= *phase == TouchPhase::Start && !s.inertia;
                s.by += *delta;
            }
        });
        out
    }

    /// 番号が ids に当てはまる部材の範囲（m）
    fn extent(&self, ids: impl Fn(&Id) -> bool) -> Option<(Vec3, Vec3)> {
        let s = &self.engine.scene;
        let list = (0..s.chunks.len()).flat_map(|c| s.chunk_range(c)).filter(|k| ids(&s.ids[*k]));
        let (lo, hi) = list.fold((Vec3::MAX, Vec3::MIN), |(lo, hi), k| {
            let i = &s.instances[k];
            let (c, h) = (Vec3::from(i.center), i.world_half());
            (lo.min(c - h), hi.max(c + h))
        });
        (lo.x <= hi.x).then_some((lo, hi))
    }

    /// 指している先に何もないとき（空など）に、そこまでの距離とみなす値（m）。
    /// 建物の外にいれば建物までの距離、高い所にいれば地面までの距離にして、遠くからでもすぐ近づけるようにする。
    pub(super) fn open_distance(&self, eye: Vec3) -> f32 {
        let (lo, hi) = self.engine.scene.chunks.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), c| (a.min(c.min), b.max(c.max)));
        let away = if lo.x <= hi.x { eye.distance(eye.clamp(lo, hi)) } else { 0.0 };
        away.max((eye.z - self.floor()).abs()).clamp(20.0, 3000.0)
    }

    /// 2本指で3Dを回すときの中心。選んだ部材が画面に見えていればその中央、なければカーソルの下の点。
    pub(super) fn pivot(&self, screen: &Screen, cursor: Pos2) -> Vec3 {
        let chosen = (!self.selected.is_empty()).then(|| self.extent(|i| self.selected.contains(i))).flatten().map(|(lo, hi)| (lo + hi) / 2.0);
        chosen
            .filter(|c| screen.at(c.as_dvec3() * 1000.0).is_some_and(|p| screen.rect.contains(p.0)))
            .unwrap_or_else(|| self.focus(screen, 1, cursor))
    }

    /// 2本指のダブルタップ：カーソルの下の部材に寄る。寄った直後にもう一度行うと、元の視点に戻る。
    pub(super) fn smart_zoom(&mut self, screen: &Screen, pane: usize, cursor: Pos2) {
        let now = self.panes[pane].cam;
        if let Some((_, back)) = self.panes[pane].before.take().filter(|b| b.0 == now) {
            self.panes[pane].cam = back;
            return;
        }
        let (o, d) = screen.ray(cursor);
        let hit = pick::pick(&self.engine.scene, &self.model, &self.look(pane), o, d).map(|h| h.0);
        // 選んだ部材の1つを指していれば、選択の全体に合わせる
        let target = hit.and_then(|id| if self.selected.contains(&id) { self.extent(|i| self.selected.contains(i)) } else { self.extent(|i| *i == id) });
        let Some((lo, hi)) = target else {
            self.fit_pane(pane, self.covered(pane));
            self.panes[pane].before = Some((self.panes[pane].cam, now));
            return;
        };
        let (mid, size) = ((lo + hi) / 2.0, hi - lo);
        let mut cam = now;
        if pane == 0 {
            cam.ortho = (size.y / 2.0).max(size.x / 2.0 / screen.aspect()).max(1.0) / 0.6;
            cam.eye = mid.truncate().extend(now.eye.z);
        } else {
            let away = size.length() / 2.0 / (FOV_Y / 2.0).sin() / 0.8;
            cam.eye = mid - cam.axes().0 * away.max(1.5);
        }
        self.panes[pane].cam = cam;
        self.panes[pane].before = Some((cam, now));
    }

    // ---- つかんで動かす ----

    /// 平面の点 from にある、選択中の部材をつかむ。端点だけを動かす位置なら None。
    pub(super) fn carry(&self, s: &Screen, from: Pos2) -> Option<Carry> {
        if self.control.hand != Hand::Trackpad || self.tool != Tool::Select || self.selected.is_empty() {
            return None;
        }
        let z = self.work_z();
        let press = s.on_plane(from, z)?;
        // base は動かす基準の点、along は部材の途中をつかんだときの線の向き
        let take = |base: DVec3, along| Some(Carry { base, shift: base - press, along, by: DVec2::ZERO });
        let grips = self.grips();
        if let Some(g) = grips.iter().find(|g| s.at(**g).is_some_and(|p| p.0.distance(from) < 10.0)) {
            // 柱や部品のように点が1か所なら、端点の移動ではなく全体の移動とする
            return if grips.iter().all(|h| h.distance(*g) < 1.0) { take(*g, None) } else { None };
        }
        let data = &self.doc.data;
        let at = press.truncate();
        let look = self.look(0);
        let clip = look.clip.as_dvec2() * 1000.0;
        let shown = |e: &Element| {
            let zs = e.points().into_iter().map(|p| data.z(p));
            let (lo, hi) = zs.fold((f64::MAX, f64::MIN), |(l, h), z| (l.min(z), h.max(z)));
            lo <= clip.y && hi >= clip.x && !self.hides(e.ty) && data.types.get(&e.ty).is_none_or(|t| look.hidden >> t.role as u32 & 1 == 0)
        };
        let (o, d) = s.ray(from);
        // カーソルの下にある、選択中の線か、最も手前の部材
        let hit = self.line_at(s, from).filter(|h| self.selected.contains(&h.0)).map(|h| h.0).or_else(|| pick::pick(&self.engine.scene, &self.model, &look, o, d).map(|h| h.0));
        // 縮小すると壁や梁は数点の幅になるので、軸線の近くでもつかめるようにする
        let reach = self.reach(s, from, 6.0);
        let id = hit.filter(|i| self.selected.contains(i)).or_else(|| {
            let near = self.model.near(at, reach)?;
            let far = |i: &Id| {
                let e = data.elements.get(i).filter(|e| self.selected.contains(i) && shown(e))?;
                Some(e.path().map_or_else(|| e.points()[0].xy().distance(at), |p| p.nearest(at).0)).filter(|d| *d <= reach)
            };
            near.into_iter().filter_map(|i| Some((far(&i)?, i))).min_by(|a, b| a.0.total_cmp(&b.0)).map(|n| n.1)
        });
        if let Some(e) = id.and_then(|i| data.elements.get(&i)) {
            let Some(path) = e.path().filter(|p| p.chord() > 1.0) else {
                return take(e.points()[0].xy().extend(z), None);
            };
            let t = path.nearest(at).1;
            let close = self.reach(s, from, 14.0);
            let end = if t < close { Some(0.0) } else if path.len() - t < close { Some(path.len()) } else { None };
            return take(path.point(end.unwrap_or(t)).extend(z), if end.is_none() { Some(path.tangent(t)) } else { None });
        }
        // 床は透かして見せるので、部材のない所で内側を押したときだけ、床をつかむ
        if hit.is_some() || self.selected.len() > 200 {
            return None;
        }
        let floor = self.selected.iter().filter_map(|i| data.elements.get(i)).find_map(|e| match &e.body {
            Body::Slab { at: p, outline, holes, .. } if data.z(p) <= clip.y && data.z(p) >= clip.x => {
                (crate::region::inside(at, outline) && !holes.iter().any(|h| crate::region::inside(at, h))).then_some(outline)
            }
            _ => None,
        })?;
        let corner = floor.iter().map(|p| DVec2::from(*p)).min_by(|a, b| a.distance(at).total_cmp(&b.distance(at)))?;
        take(corner.extend(z), None)
    }

    /// つかんでいる部材の行き先を、カーソルの位置から決める。離したら確定する。
    pub(super) fn carrying(&mut self, ui: &Ui, screen: &Screen, released: bool) {
        let Some(Drag::Carry(mut c)) = self.panes[0].drag else { return };
        let mods = ui.input(|i| i.modifiers);
        let z = self.work_z();
        let at = ui.input(|i| i.pointer.latest_pos()).and_then(|p| screen.on_plane(p, z)).and_then(|p| screen.at(p + c.shift));
        if let Some((at, _)) = at {
            self.input.snap = self.snap_from(0, screen, at, mods.command, mods.shift, Some(c.base), true);
            if let Some(s) = &self.input.snap {
                c.by = (s.p - c.base).truncate();
            }
            // 軸線の途中をつかんで横へ動かすときは、交点などに吸着して軸方向へずれないようにする
            if let Some(u) = c.along.filter(|_| !mods.command) {
                let slide = c.by.dot(u);
                let near = self.reach(screen, at, 14.0);
                if slide.abs() < near && c.by.perp_dot(u).abs() > near {
                    c.by -= u * slide;
                }
            }
        }
        self.panes[0].drag = Some(Drag::Carry(c));
        if released {
            self.drop_carry(mods.alt);
        }
    }

    /// つかんでいるか
    pub(super) fn carries(&self) -> bool {
        matches!(self.panes[0].drag, Some(Drag::Carry(_)))
    }

    /// つかんでいる部材を置く。数値を打ってあれば、その距離にする。
    pub(super) fn drop_carry(&mut self, copy: bool) {
        let Some(Drag::Carry(c)) = self.panes[0].drag.take() else { return };
        let by = typed_shift(&self.input.typed, c.by).unwrap_or(c.by);
        self.input.typed.clear();
        self.input.snap = None;
        self.shift_selected(c.base, by, copy);
    }

    /// 選んだ部材を by だけ動かす（copy なら複写する）。続けて距離を数字で打ち直せるように、動かした内容を残す。
    fn shift_selected(&mut self, base: DVec3, by: DVec2, copy: bool) {
        if by.length() < 0.5 {
            return;
        }
        let items = self.transfer(vec![(Box::new(move |p| p + by), 0.0)], copy);
        let new: Vec<Id> = items.iter().filter(|i| matches!(i.1, Some(Item::Element(_)))).map(|i| i.0).collect();
        let edits = self.cache.edits;
        let from: Selection = self.selected.iter().copied().collect();
        self.commit(if copy { "複写" } else { "移動" }, items);
        if self.cache.edits == edits {
            return;
        }
        if copy {
            self.selected = new.into_iter().collect();
        }
        self.input.nudge = Some(Nudge { by, copy, from, at: base + by.extend(0.0), key: (self.cache.edits, self.selected.stamp()), typing: false });
    }

    /// 直前に動かした距離を打ち直せる状態か。ほかの操作をしていたら、打ちかけの数値ごと捨てる。
    pub(super) fn nudging(&mut self) -> bool {
        let now = (self.cache.edits, self.selected.stamp());
        let ok = |n: &Nudge| n.key == now && self.tool == Tool::Select && matches!(self.layout, Layout::Plan | Layout::Split);
        if self.input.nudge.as_ref().is_some_and(|n| !ok(n)) {
            self.forget_nudge();
        }
        self.input.nudge.is_some()
    }

    /// 打ち直しをやめる。数値を打ちかけていたら true。
    pub(super) fn forget_nudge(&mut self) -> bool {
        let typing = self.input.nudge.take().is_some_and(|n| n.typing);
        if typing {
            self.input.typed.clear();
        }
        typing
    }

    /// 数字を打ち始めたことを記録する。以後は、消し過ぎても部材を削除しない。
    pub(super) fn note_typing(&mut self) {
        if let Some(n) = &mut self.input.nudge {
            n.typing |= !self.input.typed.is_empty();
        }
    }

    pub(super) fn nudge_typing(&self) -> bool {
        self.input.nudge.as_ref().is_some_and(|n| n.typing)
    }

    /// 打った距離で動かし直す。取り消しの記録は1回分のままにする。
    pub(super) fn redo_nudge(&mut self) {
        let Some(by) = self.input.nudge.as_ref().and_then(|n| typed_shift(&self.input.typed, n.by)) else { return };
        let Some(n) = self.input.nudge.take() else { return };
        self.input.typed.clear();
        match self.doc.travel(false) {
            Ok(changes) => self.applied(&changes),
            Err(e) => return self.say(format!("{e:#}")),
        }
        self.selected = n.from;
        self.shift_selected(n.at - n.by.extend(0.0), by, n.copy);
    }

    /// つかんでいる部材の行き先と、動かした距離を描く
    pub(super) fn overlay_carry(&mut self, p: &egui::Painter, s: &Screen, copy: bool) {
        use super::theme::{accent, gray, guide, veil};
        let mark = |p: &egui::Painter, a: DVec3, b: DVec3, color: Color32| {
            if let Some(l) = s.line(a, b) {
                p.line_segment(l, Stroke::new(1.4, color));
            }
        };
        if let Some(Drag::Carry(c)) = self.panes[0].drag {
            let typed = typed_shift(&self.input.typed, c.by);
            let by = typed.unwrap_or(c.by);
            if by.length() >= 0.5 {
                let list = self.selected.iter().filter_map(|i| self.doc.data.elements.get(i)).take(400);
                let fine = self.selected.len() <= 60;
                list.for_each(|e| self.ghost(p, s, &moved(e, |q| q + by), fine));
            }
            for (a, b) in self.input.snap.iter().flat_map(|s| &s.guides) {
                if let Some(l) = s.line(*a, *b) {
                    p.extend(egui::Shape::dashed_line(&l, Stroke::new(1.0, guide()), 5.0, 4.0));
                }
            }
            let to = c.base + by.extend(0.0);
            mark(p, c.base, to, accent());
            if let Some((q, _)) = s.at(to) {
                p.circle(q, 4.0, veil(255), Stroke::new(1.8, guide()));
                let name = if copy { "複写" } else { "移動" };
                let text = if self.input.typed.is_empty() { format!("{name} {}", describe(by)) } else { format!("{name} {}▏", self.input.typed) };
                tag(p, q + vec2(0.0, -24.0), &text, accent());
                if let Some(snap) = self.input.snap.as_ref().filter(|_| self.input.typed.is_empty()) {
                    tag(p, q + vec2(0.0, 24.0), &snap.label, guide());
                }
            }
            return;
        }
        if !self.nudging() {
            return;
        }
        let Some(n) = &self.input.nudge else { return };
        let Some((q, _)) = s.at(n.at) else { return };
        let name = if n.copy { "複写" } else { "移動" };
        if self.input.typed.is_empty() {
            tag(p, q + vec2(0.0, -24.0), &format!("{name} {}　数字を打つと直せます", describe(n.by)), gray(110));
        } else {
            let to = typed_shift(&self.input.typed, n.by);
            if let Some(by) = to {
                let base = n.at - n.by.extend(0.0);
                mark(p, base, base + by.extend(0.0), accent());
                // 今の位置からの差だけずらして、直した後の位置を先に見せる
                let list = self.selected.iter().filter_map(|i| self.doc.data.elements.get(i)).take(400);
                list.for_each(|e| self.ghost(p, s, &moved(e, |q| q + by - n.by), self.selected.len() <= 60));
            }
            let text = format!("{name} {}▏{}", self.input.typed, if to.is_some() { "  Enter で決定" } else { "" });
            tag(p, q + vec2(0.0, -24.0), &text, if to.is_some() { accent() } else { gray(110) });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_numbers_keep_the_direction() {
        let by = DVec2::new(0.0, -920.0);
        assert_eq!(typed_shift("910", by), Some(DVec2::new(0.0, -910.0)));
        assert_eq!(typed_shift("-910", by), Some(DVec2::new(0.0, 910.0)));
        assert_eq!(typed_shift("100,200", by), Some(DVec2::new(100.0, 200.0)));
        assert_eq!(typed_shift("", by), None);
        assert_eq!(typed_shift("910", DVec2::ZERO), None);
    }

    #[test]
    fn orbit_keeps_the_distance_to_the_pivot() {
        let mut cam = Camera::look(Vec3::new(-20.0, -30.0, 20.0), Vec3::ZERO);
        let pivot = Vec3::new(3.0, 2.0, 1.0);
        let before = cam.eye.distance(pivot);
        orbit(&mut cam, pivot, vec2(120.0, -40.0));
        assert!((cam.eye.distance(pivot) - before).abs() < 1e-3);
    }
}
