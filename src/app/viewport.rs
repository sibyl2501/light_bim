//! 平面と3Dの表示、視点の操作、クリックとドラッグの処理。

use super::{App, Cover, Layout, Range, Tool};
use super::gestures::{Hand, look_around, orbit};
use super::theme::{accent, gray, guide, pick, veil};
use super::tools::Screen;
use crate::doc::*;
use crate::geometry;
use crate::joint::Solid;
use crate::pick;
use crate::text::number;
use egui::{Align2, Color32, FontId, PointerButton, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use glam::{DVec3, Vec3};
use std::time::{Duration, Instant};

/// 視点がこの時間だけ動かなければ、止まったとみなして細かく描き直す
pub(super) const SETTLE: Duration = Duration::from_millis(150);

/// ボタンや指を押したまま動かしている間の操作
pub enum Drag {
    Orbit(Vec3),
    /// 立ち位置を変えずに向きだけを変える
    Look,
    /// 中身は、つかんだ所までの奥行き（m）。平面では使わない。
    Pan(f32),
    Box(Pos2),
    /// 選択した部材の点を動かす。中身は点の番号と、今の移動先。
    Grip(usize, Option<glam::DVec2>),
    /// 選択した部材をつかんで動かす
    Carry(super::gestures::Carry),
}

impl App {
    /// 表示領域の位置と視点（操作の自動確認用）
    pub fn screen(&self, pane: usize) -> Screen {
        Screen { rect: self.panes[pane].rect, cam: self.panes[pane].cam }
    }

    /// 表示領域のうち、Swift が上に重ねる欄で隠れる幅
    pub(super) fn covered(&self, pane: usize) -> Cover {
        // 平面と3Dを並べているときは、左の欄は平面だけに、右の欄は3Dだけに重なる
        let split = self.layout == Layout::Split;
        let c = self.cover;
        Cover { left: if split && pane == 1 { 0.0 } else { c.left }, right: if split && pane == 0 { 0.0 } else { c.right }, ..c }
    }

    /// 表示領域1つ分。pane は 0 が平面、1 が3D。
    pub fn viewport(&mut self, ui: &mut Ui, renderer: &mut egui_wgpu::Renderer, pane: usize, rect: Rect) {
        if rect.width() < 8.0 || rect.height() < 8.0 {
            return;
        }
        let r = ui.interact(rect, ui.scope_id().with(("pane", pane)), Sense::click_and_drag());
        if self.panes[pane].rect.size() != rect.size() {
            self.refit(pane);
        }
        self.panes[pane].rect = rect;
        if !self.panes[pane].fitted {
            self.fit_pane(pane, self.covered(pane));
        }
        self.navigate(ui, &r, pane);
        let screen = Screen { rect, cam: self.panes[pane].cam };
        let cursor = r.hover_pos();
        let mods = ui.input(|i| i.modifiers);

        // カーソルの下の点と部材
        if let Some(c) = cursor.filter(|_| self.panes[pane].drag.is_none()) {
            self.point(ui, &r, pane, &screen, c, mods);
        }
        if pane == 0 && self.carries() {
            ui.ctx().set_cursor_icon(if mods.alt { egui::CursorIcon::Copy } else { egui::CursorIcon::Grabbing });
            self.carrying(ui, &screen, r.drag_stopped());
        }

        self.end_drag(ui, &r, pane, &screen, mods);

        // 建物を描き、その上に下絵、通り芯、寸法、作図中の線を順に重ねる
        self.paint(ui, renderer, pane, rect);
        if pane == 1 {
            self.live(ui, renderer, rect);
        }
        let screen = Screen { rect, cam: self.panes[pane].cam };
        let p = ui.painter_at(rect);
        self.overlay(ui, &p, pane, &screen, cursor, mods);
        self.caption(&p, rect, pane);
        let busy = self.panes[pane].pending;
        if busy || (pane == 1 && r.hovered() && self.walking(ui)) {
            ui.ctx().request_repaint();
        }
    }

    /// カーソル c の下にある部材か点を調べ、クリックされていれば道具に応じて処理する。
    ///
    /// - `hovered`：カーソルの下の部材。`Model::highlight` が `HOVERED` の印を付け、shader.wgsl と real.wgsl が淡い赤に塗る
    /// - `input.pointed`：カーソルが部材の面に当たった位置（mm）。開口を置く位置などに使う
    /// - `input.snap`：作図の道具で、次にクリックしたときに使う点。スナップの印と案内の線として表れる
    fn point(&mut self, ui: &Ui, r: &egui::Response, pane: usize, screen: &Screen, c: Pos2, mods: egui::Modifiers) {
        let lines = matches!(self.tool, Tool::Trim | Tool::Parallel | Tool::Split);
        if lines || matches!(self.tool, Tool::Select | Tool::Opening) {
            self.input.snap = None;
            let (o, d) = screen.ray(c);
            let look = self.look(pane);
            // 平面では、手前に描いている線を先に選ぶ
            let line = if pane == 0 && self.tool != Tool::Opening { self.line_at(screen, c) } else { None };
            let hit = line.map(|(i, p)| (i, (p / 1000.0).as_vec3())).or_else(|| pick::pick(&self.engine.scene, &self.model, &look, o, d));
            self.hovered = hit.map(|h| h.0);
            self.input.pointed = hit.map(|h| h.1.as_dvec3() * 1000.0);
            if r.clicked() && lines {
                let at = screen.on_plane(c, self.work_z()).map_or(glam::DVec2::ZERO, |p| p.truncate());
                // 画面で8点分の長さまでを、通り芯の近くとみなす
                let reach = self.reach(screen, c, 8.0);
                self.click_line(hit.map(|h| (h.0, h.1.as_dvec3() * 1000.0)), at, reach);
            } else if r.clicked() {
                match (self.tool, hit) {
                    (Tool::Opening, Some((id, p))) => self.open_wall(id, p.as_dvec3() * 1000.0),
                    (Tool::Opening, None) => self.say("開口は壁の上でクリックしてください"),
                    (_, hit) => self.click_select(hit.map(|h| h.0), mods.shift || mods.command),
                }
            }
            if r.double_clicked() && self.tool == Tool::Select {
                self.double_click();
            }
        } else {
            self.hovered = None;
            self.input.snap = self.snap(pane, screen, c, mods.alt, mods.shift);
            self.input.snap_plan = pane == 0;
            if r.clicked() {
                if let Some(s) = self.input.snap.clone() {
                    self.click(s.p, pane == 0);
                }
            }
        }
        if r.secondary_clicked() {
            self.cancel();
        }
        if pane == 0 && self.carry(screen, c).is_some() {
            ui.ctx().set_cursor_icon(if mods.alt { egui::CursorIcon::Copy } else { egui::CursorIcon::Grab });
        }
    }

    /// 端点の移動と範囲選択の、ドラッグの途中と終わりの処理。
    ///
    /// 途中の状態は `panes[pane].drag` にあり、画面には動かしている途中の線や、選択の枠として表れる。指かボタンを離したときに、建物の変更か選択として確定する。
    /// 範囲選択は、左から右へ囲むと枠に収まる部材だけ、右から左へ囲むと枠に触れる部材も選ぶ（`to.x < from.x`）。
    fn end_drag(&mut self, ui: &Ui, r: &egui::Response, pane: usize, screen: &Screen, mods: egui::Modifiers) {
        // 端点の移動
        if let Some(Drag::Grip(n, to)) = self.panes[pane].drag {
            let at = ui.input(|i| i.pointer.latest_pos());
            let to = at.and_then(|c| self.snap(pane, screen, c, mods.alt, false)).map(|s| s.p.truncate()).or(to);
            self.panes[pane].drag = Some(Drag::Grip(n, to));
            if r.drag_stopped() {
                self.panes[pane].drag = None;
                if let Some((id, e)) = to.and_then(|t| self.with_grip(n, t)) {
                    self.commit("端点を移動", vec![(id, Some(Item::Element(e)))]);
                }
            }
        }
        // 範囲選択の確定
        if let Some(Drag::Box(from)) = self.panes[pane].drag {
            if r.drag_stopped() {
                self.panes[pane].drag = None;
                let to = ui.input(|i| i.pointer.latest_pos()).unwrap_or(from);
                let mut ids = pick::pick_rect(&self.engine.scene, &self.look(pane), screen.aspect(), screen.ndc(from), screen.ndc(to), to.x < from.x);
                if pane == 0 {
                    ids.extend(self.lines_in(screen, Rect::from_two_pos(from, to), to.x < from.x));
                }
                let ids = crate::group::expand(&self.doc.data, ids, self.inside);
                self.select(ids, mods.shift || mods.command);
            }
        } else if r.drag_stopped() {
            self.panes[pane].drag = None;
        }
    }

    /// 描いた建物の上に、下図、通り芯、線、寸法、作図中の部材、選択の枠を、この順に重ねる。後に描いたものほど手前に見える。
    ///
    /// - `xray`：床と屋根の面を隠し、輪郭だけを破線で描くか。オンなら `look` が床と屋根の面を `hidden` に加えるので、下にある柱や壁が見える
    /// - `cache.lines`：床の輪郭と、建具の記号。`plan_lines` が、部材、階、表示の条件のどれかが変わったときだけ求め直す
    fn overlay(&mut self, ui: &Ui, p: &egui::Painter, pane: usize, screen: &Screen, cursor: Option<Pos2>, mods: egui::Modifiers) {
        if pane == 0 {
            self.paint_underlays(p, screen);
            self.overlay_grid(p, screen);
        }
        if pane == 0 {
            let line = Stroke::new(1.0, pick(Color32::from_rgb(150, 130, 95), Color32::from_rgb(196, 174, 134)));
            self.plan_lines();
            for ring in self.cache.lines.iter().flat_map(|l| &l.1).filter(|_| self.xray) {
                for i in 0..ring.len() {
                    if let Some(s) = screen.line(ring[i], ring[(i + 1) % ring.len()]) {
                        p.extend(egui::Shape::dashed_line(&s, line, 6.0, 3.0));
                    }
                }
            }
        }
        if pane == 0 {
            self.overlay_strokes(p, screen);
            let mut list: Vec<(Dim, Color32)> =
                self.doc.data.dims.values().filter(|d| d.level == self.level).map(|d| (*d, gray(70))).collect();
            if let (Tool::Dim, [a, b], Some(s)) = (self.tool, &self.input.points[..], &self.input.snap) {
                list.push((self.dimension(a.truncate(), b.truncate(), s.p.truncate()), accent()));
            }
            for (d, color) in list {
                draw_dimension(p, screen, &d, color);
            }
        }
        if pane == 0 {
            self.overlay_plan(p, screen);
            self.overlay_carry(p, screen, mods.alt);
        }
        if !self.carries() {
            self.overlay_draft(p, screen, cursor);
        }
        if let (Some(Drag::Box(from)), Some(to)) = (&self.panes[pane].drag, ui.input(|i| i.pointer.latest_pos())) {
            let c = if to.x < from.x { guide() } else { accent() };
            p.rect(Rect::from_two_pos(*from, to), 0.0, c.gamma_multiply(0.12), Stroke::new(1.0, c), StrokeKind::Inside);
        }
    }

    /// 部材を選ぶ。add なら今の選択に加え、すでに選んでいる部材を1つだけ指したときは選択から外す。
    pub(super) fn select(&mut self, ids: Vec<Id>, add: bool) {
        if !add {
            self.selected = ids.into_iter().collect();
        } else if ids.len() == 1 && self.selected.contains(&ids[0]) {
            self.selected.remove(&ids[0]);
        } else {
            self.selected.extend(ids);
        }
    }

    /// Esc や右クリック：入力中の点 → ツール → 選択 の順に取り消す
    pub fn cancel(&mut self) {
        if self.panes[0].drag.take_if(|d| matches!(d, Drag::Carry(_) | Drag::Grip(..))).is_some() {
            // 動かしている部材を、元の位置に戻す
            self.input.typed.clear();
            self.input.snap = None;
            return;
        }
        if self.forget_nudge() {
            return;
        }
        self.input.typed.clear();
        if self.input.picked.take().is_some() {
            // 延長切断の境界だけを取り消す
        } else if self.input.arc_end.take().is_some() {
            // 円弧の終点だけを取り消す
        } else if self.polygon() && !self.input.points.is_empty() {
            self.input.points.pop();
        } else if !self.input.points.is_empty() {
            self.input.points.clear();
        } else if self.tool != Tool::Select {
            self.tool = Tool::Select;
        } else if !self.selected.is_empty() {
            self.selected.clear();
        } else {
            self.inside = None;
        }
    }

    pub(super) fn walking(&self, ui: &Ui) -> bool {
        use egui::Key::*;
        ui.input(|i| !i.modifiers.command && [W, A, S, D, Q, E].iter().any(|k| i.key_down(*k)))
    }

    /// カーソルの下にある点（m）。視点の回転と拡大の中心にする。
    pub(super) fn focus(&self, screen: &Screen, pane: usize, cursor: Pos2) -> Vec3 {
        let (o, d) = screen.ray(cursor);
        let hit = pick::pick(&self.engine.scene, &self.model, &self.look(pane), o, d);
        let open = self.open_distance(o);
        // 地平線の近くを指すと、地面との交点が何kmも先になるので、立っている高さに見合う距離までにする
        let limit = (open * 12.0).clamp(400.0, 3000.0);
        hit.map(|h| h.1)
            .or_else(|| screen.on_plane(cursor, self.work_z()).map(|p| (p / 1000.0).as_vec3()).filter(|p| p.distance(o) < limit))
            .unwrap_or(o + d * open)
    }

    /// カーソルの下にある点までの、視線の向きの奥行き（m）
    pub(super) fn depth(&self, screen: &Screen, cursor: Pos2) -> f32 {
        (self.focus(screen, 1, cursor) - screen.cam.eye).dot(screen.cam.axes().0).clamp(1.0, 3000.0)
    }

    /// ドラッグ、指の操作、拡大、キーでの移動から、視点を求める
    pub(super) fn navigate(&mut self, ui: &Ui, r: &egui::Response, pane: usize) {
        let rect = r.rect;
        let screen = Screen { rect, cam: self.panes[pane].cam };
        let z = self.work_z();
        let cursor = ui.input(|i| i.pointer.latest_pos()).unwrap_or(rect.center());
        if r.drag_started() {
            self.panes[pane].drag = Some(self.start_drag(ui, pane, &screen, cursor));
        }
        let delta = r.drag_delta();
        let mut cam = self.panes[pane].cam;
        let (_, right, up) = cam.axes();
        let gain = self.control.speed.gain();
        if delta != egui::Vec2::ZERO {
            match self.panes[pane].drag {
                Some(Drag::Orbit(pivot)) => orbit(&mut cam, pivot, delta),
                Some(Drag::Look) => look_around(&mut cam, delta, rect.height()),
                Some(Drag::Pan(_)) if pane == 0 => {
                    let k = 2.0 * cam.ortho / rect.height();
                    cam.eye += (up * delta.y - right * delta.x) * k;
                }
                // 「標準」では、つかんだ所がカーソルと一緒に動く速さで動かす
                Some(Drag::Pan(depth)) => cam.eye += (up * delta.y - right * delta.x) * gain * depth * 2.0 * cam.open / rect.height(),
                _ => {}
            }
        }
        let swipe = self.swipe(ui).filter(|_| self.control.hand == Hand::Trackpad);
        if r.contains_pointer() {
            if std::mem::take(&mut self.control.smart) && self.panes[pane].drag.is_none() {
                self.smart_zoom(&screen, pane, cursor);
                cam = self.panes[pane].cam;
            }
            let (mut scroll, zoom, mods, time) = ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta(), i.modifiers, i.time));
            if self.control.hand == Hand::Trackpad && self.control.fingers {
                // 指のスクロールは拡大に使わない（⌘ を押していれば、egui が zoom に入れる）
                scroll = egui::Vec2::ZERO;
            }
            match swipe.filter(|_| !mods.command && self.panes[pane].drag.is_none()) {
                Some(s) if pane == 0 => cam.eye += (up * s.by.y - right * s.by.x) * gain * 2.0 * cam.ortho / rect.height(),
                // 回転には惰性を付けず、指を止めた向きで止める
                Some(s) if !s.inertia => {
                    if mods.alt || self.walking(ui) {
                        look_around(&mut cam, s.by, rect.height());
                    } else {
                        let kept = self.panes[pane].pivot.filter(|p| !s.fresh && time - p.1 < 0.5).map(|p| p.0);
                        let pivot = kept.unwrap_or_else(|| self.pivot(&screen, cursor));
                        self.panes[pane].pivot = Some((pivot, time));
                        orbit(&mut cam, pivot, s.by);
                    }
                }
                _ => {}
            }
            self.zoom(&mut cam, &screen, pane, cursor, scroll, zoom);
            if pane == 1 && self.input.typed.is_empty() && self.walking(ui) {
                self.walk(ui, &mut cam);
            }
        }
        if pane == 0 {
            // 作業中の階が変わっても、切断面より上から見下ろす
            cam.eye.z = (z / 1000.0) as f32 + 100.0;
        }
        self.panes[pane].cam = cam;
    }

    /// ドラッグを始めた位置と、押しているボタンやキーから、何を動かすドラッグかを決める。
    /// 選んだ部材の上なら移動（Carry）、端点の四角の上なら端点（Grip）、選択の道具なら範囲選択（Box）、それ以外は視点の移動や回転になる。
    fn start_drag(&self, ui: &Ui, pane: usize, screen: &Screen, cursor: Pos2) -> Drag {
        let primary = ui.input(|i| i.pointer.button_down(PointerButton::Primary));
        let from = ui.input(|i| i.pointer.press_origin()).unwrap_or(cursor);
        let shift = ui.input(|i| i.modifiers.shift);
        let near = |g: &DVec3| screen.at(*g).is_some_and(|s| s.0.distance(from) < 10.0);
        let grip = self.grips().iter().position(near).filter(|_| pane == 0 && primary);
        let carry = if pane == 0 && primary { self.carry(screen, from) } else { None };
        match (primary, pane, self.tool) {
            _ if carry.is_some() => carry.map_or(Drag::Pan(0.0), Drag::Carry),
            _ if grip.is_some() => Drag::Grip(grip.unwrap_or(0), None),
            (true, 0, Tool::Select) => Drag::Box(from),
            (true, 1, Tool::Select) if shift => Drag::Box(from),
            (true, 1, _) if ui.input(|i| i.modifiers.alt) => Drag::Look,
            (true, 1, _) if self.control.hand == Hand::Mouse => Drag::Orbit(self.focus(screen, pane, cursor)),
            (_, 0, _) => Drag::Pan(0.0),
            _ => Drag::Pan(self.depth(screen, from)),
        }
    }

    /// ピンチとホイールでの拡大。カーソルの下の点が画面の上で動かないように、視点を寄せる。
    ///
    /// - `k`：拡大の倍率。1 より大きいと近づく。「拡大と移動の速さ」（gain）を大きくすると、同じ指の動きでも倍率が大きくなる
    /// - 平面では `cam.ortho`（画面の高さの半分にあたる長さ、m）を変え、3Dでは視点 `cam.eye` そのものを前後に動かす
    fn zoom(&self, cam: &mut crate::camera::Camera, screen: &Screen, pane: usize, cursor: Pos2, scroll: egui::Vec2, zoom: f32) {
        let (right, gain, z) = (cam.axes().1, self.control.speed.gain(), self.work_z());
        let k = ((scroll.y * 0.0045).exp() * zoom).powf(gain);
        if pane == 0 {
            if (k - 1.0).abs() > 1e-4 {
                if let Some(at) = screen.on_plane(cursor, z) {
                    let at = (at / 1000.0).as_vec3().truncate();
                    let next = (cam.ortho / k).clamp(0.3, 800.0);
                    let c = at + (cam.eye.truncate() - at) * (next / cam.ortho);
                    cam.ortho = next;
                    cam.eye = c.extend(cam.eye.z);
                }
            }
            cam.eye -= right * scroll.x * 2.0 * cam.ortho / screen.rect.height();
        } else if (k - 1.0).abs() > 1e-4 {
            let away = self.focus(screen, pane, cursor).distance(cam.eye);
            // 遠くでは距離に比例して進み、面の近くでは一定の速さにする。面の手前で止まらず、ガラスや壁を通り抜けて中に入れる。
            let step = (away.max(1.5) * (1.0 - 1.0 / k)).max(-1000.0);
            cam.eye += screen.ray(cursor).1.normalize() * step;
        }
    }

    /// 3Dで、W A S D と Q / E を押している間、視点を動かす。
    /// 進む長さは、1コマの時間 `dt` × 速さ（Shift を押せば5倍）× 高さに応じた倍率 `high`。1コマが長くても、1秒に進む長さは変わらない。
    fn walk(&self, ui: &Ui, cam: &mut crate::camera::Camera) {
        let ((dir, right, _), gain) = (cam.axes(), self.control.speed.gain());
        use egui::Key::*;
        let (dt, fast, on) = ui.input(|i| {
            let on = |k| i.key_down(k) as i32 as f32;
            (i.stable_dt.min(0.05), i.modifiers.shift, [on(W) - on(S), on(D) - on(A), on(E) - on(Q)])
        });
        let v = dir * on[0] + right * on[1] + Vec3::Z * on[2];
        // 高い所にいるほど速くする。街を上から見ているときも、画面の動きが同じくらいになる。
        let high = ((cam.eye.z - self.floor()).abs() / 12.0).clamp(1.0, 20.0);
        cam.eye += v * dt * gain * high * if fast { 40.0 } else { 8.0 };
    }

    /// 条件が変わったときだけ rect の大きさで描き直し、画像として貼る
    pub(super) fn paint(&mut self, ui: &Ui, renderer: &mut egui_wgpu::Renderer, pane: usize, rect: Rect) {
        let ppp = ui.ctx().pixels_per_point();
        let size = [(rect.width() * ppp).round().max(1.0) as u32, (rect.height() * ppp).round().max(1.0) as u32];
        let look = self.look(pane);
        if pane == 1 {
            self.engine.surround(&look, &self.model);
        }
        let device = self.engine.gpu.device.clone();
        if self.panes[pane].target.as_ref().is_none_or(|t| t.2 != size) {
            let view = self.engine.gpu.target(size[0], size[1], super::FORMAT).create_view(&Default::default());
            let filter = wgpu::FilterMode::Linear;
            let id = match self.panes[pane].target.take() {
                Some((_, id, _)) => {
                    renderer.update_egui_texture_from_wgpu_texture(&device, &view, filter, id);
                    id
                }
                None => renderer.register_native_texture(&device, &view, filter),
            };
            self.panes[pane].target = Some((view, id, size));
            self.panes[pane].drawn = None;
        }
        let key = (look, self.engine.scene.version, self.marks);
        let p = &mut self.panes[pane];
        if p.drawn.is_some_and(|d| d.0.cam != look.cam) {
            p.moved = Some(Instant::now());
        }
        // 視点を動かしている間は描く量を減らして、1コマの時間を短くする。止まったら元の細かさで描き直す。
        let left = p.moved.map_or(Duration::ZERO, |t| SETTLE.saturating_sub(t.elapsed()));
        let stopped = p.view.moving() && left.is_zero() && !self.play.running;
        // 部材が動いている間も、視点を動かしている間と同じように描く
        let playing = pane == 1 && self.play.running;
        p.view.set_moving(playing || !left.is_zero());
        let Some((view, id, _)) = &p.target else { return };
        if p.pending || stopped || p.drawn != Some(key) {
            p.stats = self.engine.render(&mut p.view, &look, view, size[0], size[1]);
            p.pending = p.stats.missing > 0 || p.stats.stale || pane == 1 && self.engine.dawning();
            p.drawn = Some(key);
        } else if p.stats.ahead > 0 {
            // 手が空いているうちに、振り向いたときに見える部材の形状を用意しておく
            p.stats.ahead = self.engine.fetch(&mut p.view);
            // そろったら、影と隅の暗がりに反映するために描き直す
            p.pending = p.stats.ahead == 0;
            ui.ctx().request_repaint_after(Duration::from_millis(if p.pending { 0 } else { 60 }));
        }
        if p.view.moving() {
            ui.ctx().request_repaint_after(left);
        }
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        ui.painter_at(rect).image(*id, rect, uv, Color32::WHITE);
    }

    /// 平面に描く通り芯と、その名前、間隔の寸法。3Dでは建物が見やすいように、描かない。
    fn overlay_grid(&self, p: &egui::Painter, s: &Screen) {
        let z = self.work_z();
        let data = &self.doc.data;
        let range = |along: bool| {
            let v: Vec<f64> = data.grids.values().filter(|g| g.along_y == along).map(|g| g.pos).collect();
            (v.iter().copied().fold(f64::MAX, f64::min), v.iter().copied().fold(f64::MIN, f64::max))
        };
        let (x, y) = (range(true), range(false));
        let out = (s.cam.ortho as f64 * 140.0).clamp(800.0, 60_000.0);
        for along in [true, false] {
            let mut list: Vec<_> = data.grids.values().filter(|g| g.along_y == along).collect();
            list.sort_by(|a, b| a.pos.total_cmp(&b.pos));
            let other = if along { y } else { x };
            if other.0 > other.1 {
                continue;
            }
            let at = |v: f64, t: f64| if along { DVec3::new(v, t, z) } else { DVec3::new(t, v, z) };
            for (i, g) in list.iter().enumerate() {
                let (a, b) = (at(g.pos, other.0 - out), at(g.pos, other.1 + out * 0.5));
                if let Some(l) = s.line(a, b) {
                    chain(p, l, Stroke::new(1.0, gray(176)));
                }
                if let Some((c, _)) = s.at(a) {
                    p.circle(c, 12.0, veil(240), Stroke::new(1.0, gray(120)));
                    p.text(c, Align2::CENTER_CENTER, &g.name, FontId::proportional(10.2), gray(26));
                }
                // 通り芯の間隔を寸法として示す
                if let Some(n) = list.get(i + 1) {
                    let m = s.at(at((g.pos + n.pos) / 2.0, other.0 - out * 0.72));
                    let wide = s.at(at(g.pos, 0.0)).zip(s.at(at(n.pos, 0.0))).is_some_and(|(a, b)| a.0.distance(b.0) > 44.0);
                    if let (Some((m, _)), true) = (m, wide) {
                        p.text(m, Align2::CENTER_CENTER, number(n.pos - g.pos), FontId::proportional(11.0), gray(90));
                    }
                }
            }
        }
    }

    /// 床の輪郭と建具の記号を用意する。編集や表示の条件が変わるまでは、前に求めたものを使う。
    fn plan_lines(&mut self) {
        let clip = self.look(0).clip;
        let key = (self.cache.panels_changed, self.level, (self.hidden, self.engine.scene.veils), clip.to_array().map(f32::to_bits));
        if self.cache.lines.as_ref().is_none_or(|l| l.0 != key) {
            self.cache.lines = Some((key, self.floor_outlines(), crate::symbols::openings(&self.doc.data, self.level, |t| !self.hides(t))));
        }
    }

    /// 平面だけに描くもの：建具の記号、部屋の名前、動かせる点
    fn overlay_plan(&mut self, p: &egui::Painter, s: &Screen) {
        let z = self.work_z();
        let ink = Stroke::new(1.0, pick(Color32::from_rgb(120, 85, 55), Color32::from_rgb(222, 180, 138)));
        for path in self.cache.lines.iter().flat_map(|l| &l.2) {
            p.add(egui::Shape::line(path.iter().filter_map(|q| Some(s.at(q.extend(z))?.0)).collect(), ink));
        }
        let edge = Stroke::new(1.0, pick(Color32::from_rgb(70, 130, 100), Color32::from_rgb(120, 196, 152)));
        for room in self.doc.data.rooms.values().filter(|r| r.level == self.level) {
            if self.tool == Tool::Room {
                p.add(egui::Shape::closed_line(room.outline.iter().filter_map(|q| Some(s.at(DVec3::new(q[0], q[1], z))?.0)).collect(), edge));
            }
            let Some((c, _)) = s.at(room.center().extend(z)) else { continue };
            // 小さく見えるときは、名前が重なるので省く
            let wide = room.outline.iter().filter_map(|q| Some(s.at(DVec3::new(q[0], q[1], z))?.0.x)).fold((f32::MAX, f32::MIN), |(l, h), x| (l.min(x), h.max(x)));
            if wide.1 - wide.0 < 40.0 {
                continue;
            }
            for (dy, size, text) in [(-7.0, 12.0, room.name.clone()), (7.0, 10.0, format!("{:.2} m²", room.area()))] {
                let g = p.layout_no_wrap(text, FontId::proportional(size), gray(26));
                let r = Rect::from_center_size(c + vec2(0.0, dy), g.size());
                p.rect_filled(r.expand(1.0), 0.0, veil(200));
                p.galley(r.min, g, gray(26));
            }
        }
        let moving = match self.panes[0].drag {
            Some(Drag::Grip(n, Some(to))) => self.with_grip(n, to),
            _ => None,
        };
        if let Some((_, e)) = moving {
            self.ghost(p, s, &e, true);
        }
        for g in self.grips() {
            if let Some((c, _)) = s.at(g) {
                p.rect(Rect::from_center_size(c, vec2(8.0, 8.0)), 0.0, veil(255), Stroke::new(1.8, accent()), StrokeKind::Middle);
            }
        }
    }

    /// 延長切断・平行・分割で、クリックしたときの結果を先に見せる
    fn overlay_lines(&self, painter: &egui::Painter, s: &Screen) {
        if !matches!(self.tool, Tool::Trim | Tool::Parallel | Tool::Split) {
            return;
        }
        let z = self.work_z();
        if let Some((_, _, line)) = &self.input.picked {
            let ends: Vec<Pos2> = line.points().iter().filter_map(|p| Some(s.at(p.extend(z))?.0)).collect();
            painter.add(egui::Shape::line(ends, Stroke::new(3.0, guide())));
        }
        let (Some(id), Some(p)) = (self.hovered, self.input.pointed) else { return };
        let p = p.truncate();
        let made: Vec<Element> = match self.tool {
            Tool::Trim => match self.trim_at(id, p) {
                Some(Ok(items)) => items.into_iter().filter_map(|i| if let Some(Item::Element(e)) = i.1 { Some(e) } else { None }).collect(),
                _ => vec![],
            },
            Tool::Parallel => self.parallel_at(id, p).into_iter().collect(),
            _ => {
                if let Some(path) = self.doc.data.elements.get(&id).and_then(Element::path) {
                    let step = self.opt.step.max(1.0);
                    let at = (path.nearest(p).1 / step).round() * step;
                    if let Some((c, _)) = s.at(path.point(at).extend(z)) {
                        painter.circle(c, 5.0, veil(255), Stroke::new(2.0, guide()));
                        tag(painter, c + vec2(0.0, -18.0), &format!("始点から {}　終点から {}", number(at), number(path.len() - at)), guide());
                    }
                }
                return;
            }
        };
        made.iter().for_each(|e| self.ghost(painter, s, e, true));
    }

    /// 入力中のもの：吸着した点、描きかけの部材、案内の文字
    fn overlay_draft(&mut self, painter: &egui::Painter, s: &Screen, cursor: Option<Pos2>) {
        let dot = |q: DVec3, c: Color32| {
            if let Some((o, _)) = s.at(q) {
                painter.rect(Rect::from_center_size(o, vec2(8.0, 8.0)), 0.0, veil(255), Stroke::new(1.8, c), StrokeKind::Middle);
            }
        };
        // 次の点：数値を入力していればその位置、なければカーソルの吸着した位置
        let typed = self.typed_point();
        let next = typed.or(self.input.snap.as_ref().map(|s| s.p));
        self.overlay_lines(painter, s);
        if let (Tool::Void, Some(q)) = (self.tool, next) {
            if let Some(ring) = self.outline(q) {
                let ring: Vec<Pos2> = ring.iter().filter_map(|p| Some(s.at(p.extend(q.z))?.0)).collect();
                painter.add(egui::Shape::closed_line(ring, Stroke::new(1.5, accent())));
            }
        }
        // 確定したらできる部材を、仮に作って示す。建物のデータは変えない（Doc::dry）。
        if let Some(q) = next.filter(|_| self.tool != Tool::Select) {
            let mut elements: Vec<Element> = vec![];
            let mut rooms: Vec<Room> = vec![];
            let plan = self.input.snap_plan;
            Doc::dry(self, |a| &mut a.doc, |a| {
                if a.tool == Tool::Void {
                    return;
                }
                if let Some((_, items)) = a.draft(q, plan) {
                    for (_, i) in items {
                        match i {
                            Some(Item::Element(e)) => elements.push(e),
                            Some(Item::Room(r)) => rooms.push(r),
                            _ => {}
                        }
                    }
                }
            });
            for r in &rooms {
                let ring: Vec<Pos2> = r.outline.iter().filter_map(|p| Some(s.at(DVec3::new(p[0], p[1], q.z))?.0)).collect();
                painter.add(egui::Shape::closed_line(ring, Stroke::new(1.5, accent())));
            }
            // 数が多いときは、表示が重くならないように、形を省いて数も限る
            let fine = elements.len() <= 60;
            for e in elements.iter().take(400) {
                self.ghost(painter, s, e, fine);
            }
            // 入力した点を結ぶ線と長さ
            // 円弧の通過点を決めている間は、両端を結ぶ弦を示す
            let arc = self.arc_ends();
            let chain: Vec<DVec3> = match arc {
                Some((a, b)) => vec![a, b],
                None => self.input.points.iter().copied().chain([q]).collect(),
            };
            for (i, w) in chain.windows(2).enumerate() {
                if let Some(l) = s.line(w[0], w[1]) {
                    painter.line_segment(l, Stroke::new(1.4, accent()));
                    if i + 2 == chain.len() {
                        let (len, d) = (w[0].distance(w[1]), w[1] - w[0]);
                        let angle = d.truncate().to_angle().to_degrees().rem_euclid(360.0);
                        let mut text = number(len);
                        if let Some((a, b)) = arc {
                            let (a, b, p) = (a.truncate(), b.truncate(), q.truncate());
                            let bulge = crate::path::bulge_through(a, b, p);
                            let rise = number(bulge.abs() * len / 2.0);
                            let r = len / 4.0 * (bulge.abs() + 1.0 / bulge.abs().max(1e-6));
                            text = format!("弦 {text}  矢高 {rise}  半径 {}", if bulge == 0.0 { "-".into() } else { number(r) });
                            tag(painter, l[0] + (l[1] - l[0]) / 2.0 + vec2(0.0, -14.0), &text, accent());
                            continue;
                        }
                        if d.truncate().length() > 1.0 { text += &format!("  {}°", (angle * 10.0).round() / 10.0); }
                        if d.z.abs() > 1.0 { text += &format!("  高低差 {}", number(d.z)); }
                        tag(painter, l[0] + (l[1] - l[0]) / 2.0 + vec2(0.0, -14.0), &text, accent());
                    }
                }
            }
        }
        // 入力した点、吸着の補助線、カーソルの横の説明と、入力の途中の数値
        for q in self.input.points.iter().chain(&self.input.arc_end) {
            dot(*q, accent());
        }
        let Some(snap) = &self.input.snap else { return };
        for (a, b) in &snap.guides {
            if let Some(l) = s.line(*a, *b) {
                painter.extend(egui::Shape::dashed_line(&l, Stroke::new(1.0, guide()), 5.0, 4.0));
            }
        }
        dot(typed.unwrap_or(snap.p), guide());
        if let Some(c) = cursor {
            tag(painter, c + vec2(0.0, 26.0), &snap.label, guide());
            if !self.input.typed.is_empty() {
                let ok = typed.is_some();
                let text = format!("{}▏{}", self.input.typed, if ok { "  Enter で確定" } else { "" });
                tag(painter, c + vec2(0.0, 48.0), &text, if ok { accent() } else { gray(110) });
            }
        }
    }

    /// ふつうと違う条件で表示しているときだけ、左下に書く
    fn caption(&self, p: &egui::Painter, rect: Rect, pane: usize) {
        let level = self.doc.data.levels.get(&self.level).map_or("", |l| l.name.as_str());
        let mut text = vec![];
        if pane == 0 && self.tool == Tool::Beam && self.opt.upper {
            text.push("上の階の梁を表示中".to_owned());
        }
        if let Some(name) = self.inside_name() {
            text.push(format!("「{name}」の中を編集中（ほかの写しにも反映）　Esc で終わる"));
        }
        match self.range {
            Range::Cut if pane == 1 => text.push(format!("{level} の床上1.5mで切断中")),
            Range::Only if pane == 1 => text.push(format!("{level} だけを表示中")),
            _ => {}
        }
        let mut hidden: Vec<&str> = Role::ALL.iter().filter(|r| self.hidden >> **r as u32 & 1 == 1).map(|r| r.label()).collect();
        let types = &self.doc.data.types;
        hidden.extend(self.model.veiled.iter().filter_map(|i| types.get(i)).filter(|t| self.hidden >> t.role as u32 & 1 == 0).map(|t| t.name.as_str()));
        let more = hidden.len().saturating_sub(6);
        hidden.truncate(6);
        if !hidden.is_empty() {
            text.push(format!("非表示：{}{}", hidden.join("、"), if more > 0 { format!(" ほか{more}") } else { String::new() }));
        }
        if text.is_empty() {
            return;
        }
        let g = p.layout_no_wrap(text.join("　　"), FontId::proportional(11.5), gray(26));
        let c = self.covered(pane);
        let r = Rect::from_min_size(rect.left_bottom() + vec2(c.left, -c.bottom - g.size().y - 10.0), g.size() + vec2(20.0, 10.0));
        p.rect_filled(r, 0.0, veil(236));
        p.galley(r.min + vec2(10.0, 5.0), g, gray(26));
    }

    /// 2つの表示領域を並べる
    pub fn viewports(&mut self, ui: &mut Ui, renderer: &mut egui_wgpu::Renderer) {
        let rect = ui.available_rect_before_wrap();
        match self.layout {
            Layout::Space => self.viewport(ui, renderer, 1, rect),
            Layout::Split => {
                let id = ui.scope_id().with("split");
                let mut k: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(0.46);
                // 欄で隠れていない範囲を、k の割合で分ける。欄を縮めても境目が動かないように、開いたときの幅で計算する。
                let free = Rect::from_min_max(pos2(rect.left() + self.cover.sides[0], rect.top()), pos2(rect.right() - self.cover.sides[1], rect.bottom()));
                let x = free.left() + free.width() * k;
                let bar = Rect::from_min_max(pos2(x - 3.0, rect.top()), pos2(x + 3.0, rect.bottom()));
                self.viewport(ui, renderer, 0, Rect::from_min_max(rect.min, pos2(x - 1.0, rect.bottom())));
                self.viewport(ui, renderer, 1, Rect::from_min_max(pos2(x + 1.0, rect.top()), rect.max));
                let r = ui.interact(bar, id, Sense::drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
                if r.dragged() {
                    k = (k + r.drag_delta().x / free.width().max(1.0)).clamp(0.15, 0.85);
                    ui.data_mut(|d| d.insert_temp(id, k));
                }
                let c = if r.hovered() || r.dragged() { gray(26) } else { gray(214) };
                ui.painter().vline(x, rect.y_range(), Stroke::new(if r.hovered() || r.dragged() { 2.0 } else { 1.0 }, c));
            }
            _ => self.viewport(ui, renderer, 0, rect),
        }
        // 見えていない方の画像は、表示するときに作り直せるので破棄する
        for (pane, hidden) in [(0, Layout::Space), (1, Layout::Plan)] {
            if self.layout == hidden {
                let p = &mut self.panes[pane];
                p.pending = false;
                p.drawn = None;
                if let Some((_, id, _)) = p.target.take() {
                    renderer.free_texture(&id);
                }
            }
        }
        if self.layout == Layout::Plan {
            self.drop_live(renderer);
        }
    }
}

/// 一点鎖線
fn chain(p: &egui::Painter, l: [Pos2; 2], pen: Stroke) {
    p.extend(egui::Shape::dashed_line_with_offset(&l, pen, &[14.0, 2.0], &[3.0, 3.0], 0.0));
}

pub(super) fn tag(p: &egui::Painter, at: Pos2, text: &str, color: Color32) {
    // 暗い背景では地の色を明るくするので、文字は暗くする
    let ink = pick(Color32::WHITE, Color32::from_gray(20));
    let g = p.layout_no_wrap(text.into(), FontId::proportional(12.0), ink);
    let r = Rect::from_center_size(at, g.size() + vec2(10.0, 4.0));
    p.rect_filled(r, 0.0, color);
    p.galley(r.min + vec2(5.0, 2.0), g, ink);
}

/// 寸法線1本
fn draw_dimension(p: &egui::Painter, s: &Screen, d: &Dim, color: Color32) {
    let v = |q: [f64; 2]| glam::DVec2::from(q);
    let (on, dir) = (v(d.on), v(d.dir));
    let foot = |q: glam::DVec2| on + dir * (q - on).dot(dir);
    let (a, b) = (v(d.a), v(d.b));
    let at = |q: glam::DVec2| s.at(q.extend(0.0)).map(|p| p.0);
    let (Some(a0), Some(b0), Some(a1), Some(b1)) = (at(a), at(b), at(foot(a)), at(foot(b))) else { return };
    let thin = Stroke::new(1.0, color.gamma_multiply(0.6));
    p.line_segment([a0, a1], thin);
    p.line_segment([b0, b1], thin);
    p.line_segment([a1, b1], Stroke::new(1.0, color));
    for q in [a1, b1] {
        p.circle_filled(q, 2.5, color);
    }
    tag(p, a1 + (b1 - a1) / 2.0, &number((b - a).dot(dir).abs()), color);
}

/// 立体の稜線を描く。fine なら断面の形まで、そうでなければ外接する直方体だけを描く。
pub(super) fn draw_solid(p: &egui::Painter, s: &Screen, solid: &Solid, fine: bool) {
    let stroke = Stroke::new(1.0, accent().gamma_multiply(0.85));
    let at = |v: Vec3| (solid.center + solid.rot * v.as_dvec3()) * 1000.0;
    let line = |a: Vec3, b: Vec3| {
        if let Some(l) = s.line(at(a), at(b)) {
            p.line_segment(l, stroke);
        }
    };
    if let (Some((kind, params)), true) = (&solid.params, fine) {
        let m = geometry::build(*kind, params);
        for (a, b) in geometry::sharp_edges(&m) {
            line(m.pos[a as usize].into(), m.pos[b as usize].into());
        }
        return;
    }
    for n in 0..8 {
        for bit in [1, 2, 4] {
            if n & bit == 0 {
                let c = |n: i32| Vec3::new((n & 1) as f32, (n >> 1 & 1) as f32, (n >> 2) as f32) * 2.0 - 1.0;
                line(c(n) * solid.half, c(n | bit) * solid.half);
            }
        }
    }
}

