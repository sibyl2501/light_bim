//! 1コマの処理の流れと、キーボードの操作。設定、メニュー、一覧は Swift の画面（native/）が表示する。

use super::{Action, App, Layout, Tool};
use super::choices::half_width;
use crate::doc::*;
use egui::{Frame, Key, Modifiers, Ui};

impl App {
    /// 作図面を組み立てる。1コマごとに1回呼ばれる。
    pub fn ui(&mut self, ui: &mut Ui, renderer: &mut egui_wgpu::Renderer) {
        // 修飾キーだけの入力は、操作とみなさない
        if ui.input(|i| i.pointer.any_down() || i.events.iter().any(|e| !matches!(e, egui::Event::ModifiersChanged(_)))) {
            self.control.touched = std::time::Instant::now();
        }
        self.keys(ui);
        self.nudging();
        self.animate(ui.ctx());
        match self.layout {
            // 一覧表は Swift が表示する
            Layout::Tables => {}
            Layout::Sheets => self.sheets(ui),
            Layout::Render => self.studio(ui, renderer),
            _ => drop(egui::CentralPanel::default().frame(Frame::NONE).show(ui, |ui| self.viewports(ui, renderer))),
        }
        if !self.layout.modeling() {
            self.drop_live(renderer);
        }
        // 作図の画面の外でのダブルタップは無視する
        self.control.smart = false;
        // 使う画面がなくなったら、作っている途中の形状を捨てる
        let rendering = self.windows.studio.as_ref().is_some_and(|s| s.wants(self.layout == Layout::Render));
        if self.viewer.idle() && !rendering {
            self.work.stage = None;
        }
        self.finish_export();
        self.finish_ifc();
        self.finish_views();
        if self.layout == Layout::Tables {
            self.table(std::time::Duration::ZERO);
        }
        self.rest(ui.ctx(), renderer);
        let ctx = ui.ctx().clone();
        self.receive(&ctx);
        let before = self.engine.scene.dirty.len();
        self.model.highlight(&mut self.engine.scene, &self.selected, self.hovered);
        if self.engine.scene.dirty.len() != before {
            self.marks += 1;
            ui.ctx().request_repaint();
        }
        // 保存できていない間は、知らせを出し続ける
        let trouble = self.doc.trouble();
        if trouble.is_none() && self.notice.trouble.is_some() {
            self.say("保存できました");
        }
        self.notice.trouble = trouble;
        // 保存は別のスレッドで進むので、操作の直後は、失敗していないかをもう一度確かめる
        if self.notice.trouble.is_some() || self.notice.checked != self.cache.edits {
            self.notice.checked = self.cache.edits;
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(900));
        }
    }

    /// キーボードの操作。文字の欄はすべて Swift にあるので、ここに届くキーは作図の操作だけになる。
    fn keys(&mut self, ui: &mut Ui) {
        let cmd = Modifiers::COMMAND;
        let shift = Modifiers::COMMAND | Modifiers::SHIFT;
        let mut run = vec![];
        let modeling = self.layout.modeling();
        ui.input_mut(|i| {
            for (m, k, a) in [
                (shift, Key::Z, Action::Redo), (cmd, Key::Z, Action::Undo),
                (cmd, Key::A, Action::SelectAll), (cmd, Key::Num0, Action::Fit), (cmd, Key::N, Action::New),
                (cmd, Key::O, Action::Open), (shift, Key::G, Action::Ungroup), (cmd, Key::G, Action::Group), (shift, Key::S, Action::SaveCopy), (cmd, Key::P, Action::Drawings), (cmd, Key::R, Action::Render),
                (cmd, Key::Num1, Action::Layout(Layout::Plan)), (cmd, Key::Num2, Action::Layout(Layout::Space)), (cmd, Key::Num3, Action::Drawings),
                (cmd, Key::Num4, Action::Tables), (cmd, Key::Num5, Action::Render),
            ] {
                // 図面や表を見ている間は、見えない部材を選ばない
                if (k != Key::A || modeling) && i.consume_key(m, k) {
                    run.push(a);
                }
            }
        });
        let none = Modifiers::NONE;
        let (mut cancel, mut enter, mut back, mut text) = (false, false, false, String::new());
        let taking = !self.input.points.is_empty();
        // 部材をつかんでいる間と動かした直後は、数字を距離として受け取る
        let shifting = modeling && (self.carries() || self.nudging());
        ui.input_mut(|i| {
            cancel = i.consume_key(none, Key::Escape);
            enter = i.consume_key(none, Key::Enter);
            back = i.consume_key(none, Key::Backspace) || i.consume_key(none, Key::Delete);
            for (k, a) in [
                (Key::F1, Action::Layout(Layout::Split)), (Key::F2, Action::Layout(Layout::Plan)),
                (Key::F3, Action::Layout(Layout::Space)), (Key::PageUp, Action::LevelUp), (Key::PageDown, Action::LevelDown),
            ] {
                if i.consume_key(none, k) {
                    run.push(a);
                }
            }
            if !modeling {
                // 作図の画面でなければ、道具の切り替えや削除をしない。Esc で作図の画面に戻る。
                cancel &= if self.windows.new { true } else {
                    run.extend(cancel.then_some(Action::Layout(self.model_layout)));
                    false
                };
                (enter, back) = (false, false);
                return;
            }
            if self.tool == Tool::Object && i.consume_key(none, Key::Space) {
                self.opt.angle = (self.opt.angle + 90.0).rem_euclid(360.0);
            }
            for t in &Tool::ALL {
                // 長さを打ち込んでいる間は、数字のキーでツールを切り替えない
                let digit = matches!(t.2, Key::Num1 | Key::Num2 | Key::Num3 | Key::Num4 | Key::Num5);
                if i.modifiers.is_none() && i.key_pressed(t.2) && !(digit && (taking || shifting)) {
                    run.push(Action::Tool(t.0));
                }
            }
            if taking || shifting {
                for e in &i.events {
                    if let egui::Event::Text(t) = e {
                        // 日本語入力のままでも打てるように、全角の数字と記号も受け付ける
                        text.extend(t.chars().map(half_width).filter(|c| "0123456789.,+-*/()".contains(*c)));
                    }
                }
            }
        });
        self.input.typed += &text;
        self.note_typing();
        if cancel {
            if self.windows.new && !self.doc.data.levels.is_empty() { self.windows.new = false } else { self.cancel() }
        }
        if back {
            if self.input.typed.pop().is_none() && !taking && !self.carries() && !self.nudge_typing() {
                run.push(Action::Delete);
            }
        }
        if enter {
            if self.tool == Tool::Underlay && self.input.points.len() == 2 {
                if let Some(v) = super::tools::expression(&self.input.typed) {
                    self.scale_underlay(v);
                }
            } else if self.carries() {
                let copy = ui.input(|i| i.modifiers.alt);
                self.drop_carry(copy);
            } else if self.input.typed.is_empty() {
                self.finish();
            } else if shifting {
                self.redo_nudge();
            } else if let Some(p) = self.typed_point() {
                let plan = self.input.snap_plan;
                self.click(p, plan);
            }
        }
        for a in run {
            // 見る画面では、道具の切り替えと削除のキーを無効にする
            if self.viewer.on && matches!(a, Action::Tool(_) | Action::Delete) {
                continue;
            }
            self.run(a);
        }
    }

    /// 部材を選択し、見える位置へ視点を動かす
    pub(super) fn show(&mut self, id: Id) {
        self.go(self.model_layout);
        self.set_tool(Tool::Select);
        self.selected = [id].into();
        let s = &self.engine.scene;
        let Some(k) = (0..s.chunks.len()).flat_map(|c| s.chunk_range(c)).find(|k| s.ids[*k] == id) else { return };
        let i = s.instances[k];
        let c = glam::Vec3::from(i.center);
        if let Some(l) = self.doc.data.sorted_levels().iter().rev().find(|l| l.1.z / 1000.0 <= c.z as f64 + 0.5) {
            self.level = l.0;
        }
        let cam = &mut self.panes[1].cam;
        let r = (glam::Vec3::from(i.half).length() * 5.0).max(6.0);
        cam.eye = c - cam.axes().0 * r;
        let plan = &mut self.panes[0].cam;
        plan.eye = c.truncate().extend(plan.eye.z);
    }
}
