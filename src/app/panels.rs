//! egui の画面の、上下と左の欄、メニュー、キー、補助の画面。右の欄は editor.rs にある。Swift の画面では native/ が受け持つ。

use super::{Action, App, GROUPS, Layout, Range, Tool};
use super::editor::halve;
use super::gestures::Hand;
use super::options::ARC_HINT;
use super::pace::Pace;
use super::theme::{self, BLUE, INK, MUTED, RED, act, field, heading, item, line_edit, main_act, muted, option, row, strong, text_field};
use crate::bench::{footprint, mb};
use crate::build::{self, Template, parse_spans};
use crate::doc::*;
use crate::text::number;
use egui::{Button, DragValue, Frame, Key, Margin, Modifiers, Panel, Rect, RichText, ScrollArea, Stroke, Ui, vec2};
use std::collections::BTreeMap;

impl App {
    /// 画面全体を組み立てる。1コマごとに1回呼ばれる。
    pub fn ui(&mut self, ui: &mut Ui, renderer: &mut egui_wgpu::Renderer) {
        // 修飾キーだけの知らせは、操作とみなさない
        if ui.input(|i| i.pointer.any_down() || i.events.iter().any(|e| !matches!(e, egui::Event::ModifiersChanged(_)))) {
            self.control.touched = std::time::Instant::now();
        }
        self.keys(ui);
        self.nudging();
        let fill = ui.visuals().panel_fill;
        let side = |w: f32| Frame::new().fill(fill).inner_margin(Margin::symmetric(w as i8, 0));
        if !self.native {
            Panel::top("top").exact_size(40.0).frame(side(10.0)).show(ui, |ui| self.top(ui));
            Panel::bottom("bottom").exact_size(26.0).frame(side(12.0)).show(ui, |ui| self.bottom(ui));
        }
        match self.layout {
            // Swift の画面では、一覧表は Swift が表示する
            Layout::Tables if self.native => {}
            Layout::Sheets => self.sheets(ui),
            Layout::Tables => self.tables(ui),
            Layout::Render => self.studio(ui, renderer),
            _ if self.native => drop(egui::CentralPanel::default().frame(Frame::NONE).show(ui, |ui| self.viewports(ui, renderer))),
            _ => {
                if !self.viewer.on {
                    Panel::left("left").resizable(false).exact_size(theme::TILE.x * 2.0 + 12.0).frame(side(5.0)).show(ui, |ui| {
                        ScrollArea::vertical().show(ui, |ui| self.tools(ui));
                    });
                }
                // 見る画面では、右の欄の幅を決めておき、3Dの画像の大きさが変わらないようにする
                let right = if self.viewer.on { Panel::right("viewer").resizable(false).exact_size(300.0) } else { Panel::right("right").default_size(278.0) };
                right.frame(side(16.0)).show(ui, |ui| {
                    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                        self.right(ui);
                        ui.add_space(16.0);
                    });
                });
                egui::CentralPanel::default().frame(Frame::NONE).show(ui, |ui| self.viewports(ui, renderer));
            }
        }
        if !self.layout.modeling() {
            self.drop_live(renderer);
        }
        // 作図の画面の外でのダブルタップは無視する
        self.control.smart = false;
        self.finish_export();
        self.rest(ui.ctx(), renderer);
        let ctx = ui.ctx().clone();
        if !self.native {
            self.dialogs(ui);
            self.underlay_dialogs(&ctx);
            self.model_dialog(&ctx);
        }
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
        // 保存は別のスレッドで進むので、操作の直後は、失敗していないかをもう一度見に来る
        if self.notice.trouble.is_some() || self.notice.checked != self.cache.edits {
            self.notice.checked = self.cache.edits;
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(900));
        }
    }

    /// キーボードの操作。文字の入力中は、道具の切り替えなど1文字のキーを働かせない。
    fn keys(&mut self, ui: &mut Ui) {
        let cmd = Modifiers::COMMAND;
        let shift = Modifiers::COMMAND | Modifiers::SHIFT;
        let mut run = vec![];
        let (mut copy, mut paste) = (false, false);
        ui.input(|i| {
            for e in &i.events {
                copy |= matches!(e, egui::Event::Copy);
                paste |= matches!(e, egui::Event::Paste(_));
            }
        });
        let typing = ui.ctx().egui_wants_keyboard_input();
        let modeling = self.layout.modeling();
        ui.input_mut(|i| {
            for (m, k, a) in [
                (shift, Key::Z, Action::Redo), (cmd, Key::Z, Action::Undo), (cmd, Key::K, Action::Palette),
                (cmd, Key::A, Action::SelectAll), (cmd, Key::Num0, Action::Fit), (cmd, Key::N, Action::New),
                (cmd, Key::O, Action::Open), (shift, Key::G, Action::Ungroup), (cmd, Key::G, Action::Group), (shift, Key::S, Action::SaveCopy), (cmd, Key::P, Action::Drawings), (cmd, Key::R, Action::Render),
                (cmd, Key::Num1, Action::Layout(Layout::Plan)), (cmd, Key::Num2, Action::Layout(Layout::Space)), (cmd, Key::Num3, Action::Drawings),
                (cmd, Key::Num4, Action::Tables), (cmd, Key::Num5, Action::Render),
            ] {
                // 欄に入力している間は、文字の全選択や取り消しとして扱う
                let text = typing && matches!(k, Key::A | Key::Z);
                // 図面や表を見ている間は、見えない部材を選ばない
                let text = text || k == Key::A && !modeling;
                if !text && i.consume_key(m, k) {
                    run.push(a);
                }
            }
        });
        if !typing && modeling && copy {
            self.copy();
            // 空のクリップボードでは貼り付けの操作が届かないので、文字も入れておく
            ui.ctx().copy_text("LightBIM の部材".into());
        }
        if !typing && modeling && paste {
            self.paste();
        }
        if self.windows.palette.is_none() && !ui.ctx().egui_wants_keyboard_input() {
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
                            // 日本語入力のままでも打てるよう、全角の数字と記号も受け付ける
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
        }
        for a in run {
            // 見る画面では、道具の切り替えと削除のキーを働かせない
            if self.viewer.on && matches!(a, Action::Tool(_) | Action::Delete) {
                continue;
            }
            self.run(a);
        }
    }

    /// 上の帯：メニュー、タブ、元に戻す、検索
    fn top(&mut self, ui: &mut Ui) {
        let mut run = None;
        // 押したら閉じる項目
        fn entry(ui: &mut Ui, run: &mut Option<Action>, a: Action, text: &str) {
            let key = Action::ALL.iter().find(|x| x.0 == a).map_or("", |x| x.3);
            if ui.add(Button::new(text).shortcut_text(RichText::new(key).color(MUTED)).min_size(vec2(210.0, 22.0))).clicked() {
                *run = Some(a);
                ui.close();
            }
        }
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.menu_button("ファイル", |ui| {
                for (a, n) in [(Action::New, "新しい建物…"), (Action::SaveCopy, "写しを保存…")] {
                    entry(ui, &mut run, a, n);
                    if a == Action::New && ui.add(Button::new("開く…").shortcut_text(RichText::new("⌘O").color(MUTED)).min_size(vec2(210.0, 22.0))).clicked() {
                        run = Some(Action::Open);
                        ui.close();
                    }
                }
                ui.separator();
                for a in [Action::Drawings, Action::Ifc, Action::ViewIfc, Action::OpenIfc, Action::LoadUnderlay, Action::LoadModel] {
                    entry(ui, &mut run, a, label(a));
                }
                ui.separator();
                ui.label(muted("変更は自動で保存されます"));
            });
            ui.menu_button("一括", |ui| {
                for a in [Action::GridColumns, Action::GridBeams, Action::GridSlabs, Action::AutoRooms, Action::RoomTrims, Action::FloorPosts, Action::CopyUp, Action::Rotate, Action::MirrorX, Action::MirrorY, Action::Group, Action::Ungroup, Action::Attach, Action::Reverse] {
                    entry(ui, &mut run, a, label(a));
                }
            });
            ui.menu_button("確認", |ui| {
                for a in [Action::Tables, Action::Quantities, Action::Check, Action::Grids, Action::SuggestViews] {
                    entry(ui, &mut run, a, label(a));
                }
            });
            // 表示する分類を続けて切り替えられるよう、外を押すまで閉じない
            let config = egui::containers::menu::MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
            egui::containers::menu::MenuButton::new("表示").config(config).ui(ui, |ui| {
                // 低いウィンドウでも、下の項目まで選べるようにする
                let height = ui.ctx().content_rect().bottom() - ui.cursor().top() - 12.0;
                ScrollArea::vertical().max_height(height).show(ui, |ui| self.show_menu(ui, &mut run));
            });
            ui.add_space(14.0);
            let (rect, _) = ui.allocate_exact_size(vec2(1.0, 16.0), egui::Sense::hover());
            ui.painter().vline(rect.center().x, rect.y_range(), Stroke::new(1.0, theme::LINE));
            ui.add_space(6.0);
            let split = self.layout == Layout::Split;
            for (l, n) in [(Layout::Plan, "平面"), (Layout::Space, "3D"), (Layout::Sheets, "図面"), (Layout::Tables, "表"), (Layout::Render, "レンダリング")] {
                let on = self.layout == l || split && matches!(l, Layout::Plan | Layout::Space);
                let a = match l { Layout::Sheets => Action::Drawings, Layout::Tables => Action::Tables, Layout::Render => Action::Render, l => Action::Layout(l) };
                let key = Action::ALL.iter().find(|x| x.0 == a).map_or("", |x| x.3);
                if theme::tab(ui, on, n).on_hover_text(key).clicked() {
                    run = Some(a);
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                if ui.add(Button::new("検索").shortcut_text(RichText::new("⌘K").color(MUTED))).on_hover_text("道具や機能を名前で探します").clicked() {
                    run = Some(Action::Palette);
                }
                let (undo, redo) = (self.doc.undo_label().unwrap_or(""), self.doc.redo_label().unwrap_or(""));
                for (label, a, n, key) in [(redo, Action::Redo, "やり直す", "⇧⌘Z"), (undo, Action::Undo, "戻す", "⌘Z")] {
                    if ui.add_enabled(!label.is_empty(), Button::new(n)).on_hover_text(format!("{label}　{key}")).clicked() {
                        run = Some(a);
                    }
                }
                if self.layout.modeling() {
                    if ui.button("全体表示").on_hover_text("⌘0").clicked() {
                        run = Some(Action::Fit);
                    }
                    if option(ui, split, "並べる").on_hover_text("平面と3Dを左右に並べます　F1").clicked() {
                        run = Some(Action::Layout(if split { Layout::Plan } else { Layout::Split }));
                    }
                }
            });
        });
        if let Some(a) = run {
            self.run(a);
        }
    }

    /// 「表示」のメニュー：並べ方、3Dの範囲、分類ごとの表示
    fn show_menu(&mut self, ui: &mut Ui, run: &mut Option<Action>) {
        ui.set_width(250.0);
        ui.horizontal(|ui| {
            for (l, n) in [(Layout::Plan, "平面"), (Layout::Space, "3D"), (Layout::Split, "並べる")] {
                if option(ui, self.layout == l, n).clicked() {
                    *run = Some(Action::Layout(l));
                }
            }
        });
        heading(ui, "3Dの範囲");
        self.ranges(ui, run);
        ui.checkbox(&mut self.viewer.fine, "視点を止めたら高画質にする");
        ui.checkbox(&mut self.viewer.on, "編集の道具を隠して、見る画面にする");
        heading(ui, "保存した視点");
        self.view_list(ui, None);
        heading(ui, "平面");
        ui.checkbox(&mut self.xray, "床を透かして、下の部材を見せる");
        heading(ui, "表示する分類");
        egui::Grid::new("show").num_columns(2).min_col_width(118.0).spacing(vec2(4.0, 3.0)).show(ui, |ui| {
            for (n, r) in Role::ALL.iter().enumerate() {
                let bit = 1 << *r as u32;
                let mut on = self.hidden & bit == 0;
                if ui.checkbox(&mut on, r.label()).changed() {
                    self.set_layers(self.hidden ^ bit, self.model.veiled.clone());
                }
                if n % 2 == 1 {
                    ui.end_row();
                }
            }
        });
        ui.add_space(4.0);
        if ui.add(act("すべて表示")).clicked() {
            *run = Some(Action::ShowAll);
        }
        heading(ui, "視点と部材の動かし方");
        ui.horizontal(|ui| {
            for (h, n) in [(Hand::Trackpad, "トラックパッド"), (Hand::Mouse, "マウス")] {
                if option(ui, self.control.hand == h, n).clicked() {
                    *run = Some(Action::Hand(h));
                }
            }
        });
        if self.control.hand == Hand::Trackpad {
            ui.label(muted("3本指は、Macの「システム設定 → アクセシビリティ → ポインタコントロール」で「3本指のドラッグ」を選ぶと使えます。"));
        }
        heading(ui, "拡大と移動の速さ");
        ui.horizontal(|ui| {
            for (s, _, n) in super::Speed::ALL {
                if option(ui, self.control.speed == s, n).clicked() {
                    *run = Some(Action::Speed(s));
                }
            }
        });
        ui.label(muted("W A S D での移動は、高い所にいるほど速くなります。Shift を押すと、さらに5倍になります。"));
        heading(ui, "画面の動き");
        ui.horizontal(|ui| {
            for (p, _, n) in Pace::ALL {
                if option(ui, self.control.pace == p, n).clicked() {
                    *run = Some(Action::Pace(p));
                }
            }
        });
        if self.control.pace == Pace::Auto {
            ui.label(muted("レンダリングの計算中と、Macの低電力モードや発熱のときだけ、1秒30コマに抑えます。"));
        }
    }

    pub(super) fn ranges(&mut self, ui: &mut Ui, run: &mut Option<Action>) {
        ui.horizontal(|ui| {
            for (r, n) in [(Range::All, "全体"), (Range::Cut, "この階で切断"), (Range::Only, "この階だけ")] {
                if option(ui, self.range == r, n).clicked() {
                    *run = Some(Action::Range(r));
                }
            }
        });
    }

    /// 左：道具のタイルを2列に並べる
    fn tools(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing = vec2(1.0, 1.0);
        for (name, list) in GROUPS {
            ui.add_space(7.0);
            ui.label(muted(format!(" {name}")));
            ui.add_space(1.0);
            for pair in list.chunks(2) {
                ui.horizontal(|ui| {
                    for t in pair {
                        let i = t.info();
                        if theme::tile(ui, self.tool == *t, *t, i.1, i.2.symbol_or_name()).on_hover_text(i.4.join(" → ")).clicked() {
                            self.run(Action::Tool(*t));
                        }
                    }
                });
            }
        }
        ui.add_space(8.0);
    }

    /// 作図面の左上：階の一覧。断面図の高さの記号で示す。
    pub(super) fn levels(&mut self, ctx: &egui::Context, view: Rect) {
        let list: Vec<(Id, Level)> = self.doc.data.sorted_levels().into_iter().map(|(i, l)| (i, l.clone())).collect();
        let mut edit: Option<(&str, build::Items)> = None;
        // 作業階が変わったら、一覧の見える位置まで送る
        let id = egui::Id::unique("shown level");
        let moved = ctx.data(|d| d.get_temp::<Id>(id)) != Some(self.level);
        ctx.data_mut(|d| d.insert_temp(id, self.level));
        let open = self.windows.levels;
        let width = if open { 164.0 } else { LEVELS };
        let frame = Frame::new().fill(egui::Color32::from_white_alpha(236)).inner_margin(Margin::symmetric(8, 6));
        egui::Area::new(egui::Id::unique("levels")).fixed_pos(view.min).constrain(false).fade_in(false).show(ctx, |ui| {
            frame.show(ui, |ui| {
                ui.set_width(width - 16.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                ScrollArea::vertical().max_height((view.height() - 130.0).clamp(60.0, 420.0)).show(ui, |ui| {
                    for n in (0..list.len()).rev() {
                        let (id, l) = &list[n];
                        let r = level_mark(ui, self.level == *id, &l.name, l.z, open);
                        if moved && self.level == *id {
                            r.scroll_to_me(Some(egui::Align::Center));
                        }
                        if r.clicked() {
                            self.level = *id;
                            self.input.points.clear();
                        }
                        if let (true, Some((_, up))) = (open, list.get(n + 1)) {
                            // 階高を変えると、それより上の階がまとめて動く
                            let at = Rect::from_min_max(egui::pos2(r.rect.right() - 82.0, r.rect.top()), r.rect.max);
                            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(at).id_salt(("storey", *id)));
                            ui.spacing_mut().interact_size.x = 80.0;
                            if let Some(h) = field(&mut ui, ("storey", id), up.z - l.z, "", 200.0..=50_000.0) {
                                let d = h - (up.z - l.z);
                                let new: Vec<(Id, f64)> = list[n + 1..].iter().map(|(i, l)| (*i, l.z + d)).collect();
                                edit = Some(("階高を変更", crate::build::set_levels(&self.doc.data, &new)));
                            }
                        }
                    }
                });
                ui.add_space(5.0);
                ui.spacing_mut().item_spacing.y = 5.0;
                if open {
                    ui.label(muted("右の数字は階高（mm）"));
                    if let Some(l) = self.doc.data.levels.get(&self.level).cloned() {
                        ui.horizontal(|ui| {
                            ui.label(muted("名前"));
                            if let Some(name) = text_field(ui, ("level", self.level), &l.name) {
                                edit = Some(("階の名前を変更", vec![(self.level, Some(Item::Level(Level { name, ..l })))]));
                            }
                        });
                    }
                    ui.horizontal(|ui| {
                        if ui.add(act("階を追加")).on_hover_text("最上階の上に、同じ階高で追加します").clicked() {
                            let top = list.last().map_or(0.0, |l| l.1.z);
                            let h = if list.len() > 1 { top - list[list.len() - 2].1.z } else { 3500.0 };
                            let name = format!("{}F", (list.len()..).find(|n| list.iter().all(|l| l.1.name != format!("{n}F"))).unwrap_or(1));
                            edit = Some(("階を追加", vec![(self.doc.new_id(), Some(Item::Level(Level { name, z: top + h })))]));
                        }
                        if ui.add(act("削除")).on_hover_text("作業中の階を削除します（部材が使っている階は削除できません）").clicked() {
                            let used = self.doc.data.elements.values().any(|e| e.points().iter().any(|p| p.level == self.level));
                            if used {
                                self.say("この階を基準にした部材があるため、削除できません");
                            } else if list.len() > 1 {
                                edit = Some(("階を削除", vec![(self.level, None)]));
                            }
                        }
                    });
                }
                if ui.add(act(if open { "編集を終える" } else { "階を編集" })).on_hover_text("階高、名前、階の追加と削除").clicked() {
                    self.windows.levels = !open;
                }
            });
        });
        if let Some((label, items)) = edit {
            self.commit(label, items);
        }
    }

    /// 下の帯：操作の案内、知らせ、部材数、メモリ、かかった時間
    fn bottom(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let info = self.tool.info();
            if let Some(t) = &self.notice.trouble {
                ui.label(strong(t.as_str(), 12.5).color(RED));
            }
            let recent = self.notice.message.as_ref().filter(|m| m.1.elapsed().as_secs_f32() < 6.0).map(|m| m.0.clone());
            match recent {
                Some(m) => {
                    ui.label(RichText::new(m).color(BLUE));
                    ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
                }
                None if self.under.busy().is_some() => drop(ui.label(self.under.busy().unwrap_or(""))),
                None if !self.layout.modeling() => drop(ui.label(RichText::new("Esc で作図の画面に戻ります").color(MUTED))),
                None if self.arc_ends().is_some() => drop(ui.label(ARC_HINT)),
                None => {
                    let hints = self.hints();
                    ui.label(format!("{}：{}", info.1, hints[(self.input.points.len() + self.input.picked.is_some() as usize).min(hints.len() - 1)]));
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let frame: f32 = self.panes.iter().map(|p| p.stats.cpu_ms).sum();
                let text = format!(
                    "{} 部材　メモリ {:.0}MB　描画 {frame:.1}ms　編集 {:.1}ms",
                    number(self.doc.data.elements.len() as f64), mb(footprint().0), self.edit_ms
                );
                ui.label(RichText::new(text).small().color(MUTED));
                // ほかのタブを見ている間も計算が進んでいることを知らせる
                if let Some((done, total)) = self.rendering() {
                    ui.label(RichText::new(format!("レンダリング {}%", done * 100 / total.max(1))).small());
                }
                let name = self.doc.path.file_stem().map_or(String::new(), |s| s.to_string_lossy().into_owned());
                ui.label(RichText::new(name).small());
            });
        });
    }

    /// 中央に開く補助の画面：検索、新しい建物、通り芯、階、点検の結果など
    fn dialogs(&mut self, ui: &mut Ui) {
        self.palette(ui);
        let ctx = ui.ctx().clone();
        let center = |title: &'static str| egui::Window::new(title).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]);

        if self.windows.new {
            let mut open = true;
            let mut pick = None;
            center("新しい建物").open(&mut open).show(&ctx, |ui| {
                ui.label(RichText::new("書類フォルダの LightBIM に保存し、以後の変更も自動で保存します。").color(MUTED));
                for (t, name, note) in Template::ALL {
                    if template(ui, name, note).clicked() {
                        pick = Some(t);
                    }
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(muted("躯体だけの見本"));
                    ui.spacing_mut().item_spacing.x = 14.0;
                    for (t, name) in Template::FRAMES {
                        if ui.add(act(name)).clicked() {
                            pick = Some(t);
                        }
                    }
                });
                ui.add_space(4.0);
                if ui.add(act("別のファイルを開く…")).clicked() {
                    self.windows.new = false;
                    self.run(Action::Open);
                }
            });
            self.windows.new &= open;
            if let Some(t) = pick {
                self.new_file(t);
            }
        }

        if let Some((mut xs, mut ys, mut follow)) = self.windows.grids.take() {
            let (mut open, mut done) = (true, false);
            center("通り芯").open(&mut open).show(&ctx, |ui| {
                ui.label(RichText::new("間隔を左（下）から順に入力します。例：6000*3, 8000").color(MUTED));
                row(ui, "X方向", |ui| line_edit(ui, &mut xs, "", 260.0));
                row(ui, "Y方向", |ui| line_edit(ui, &mut ys, "", 260.0));
                ui.checkbox(&mut follow, "部材も通り芯に合わせて動かす");
                let spans = (parse_spans(&xs), parse_spans(&ys));
                match &spans {
                    (Ok(x), Ok(y)) => {
                        ui.label(format!("全長　X {} mm　Y {} mm", number(x.iter().sum()), number(y.iter().sum())));
                        if ui.add(main_act("変更する")).clicked() {
                            let items = build::set_grids(&mut self.doc, x, y, follow);
                            self.commit("通り芯を変更", items);
                            done = true;
                        }
                    }
                    (Err(e), _) | (_, Err(e)) => drop(ui.label(RichText::new(e).color(RED))),
                }
            });
            if open && !done {
                self.windows.grids = Some((xs, ys, follow));
            }
        }

        if let Some((mut from, mut to, mut twist)) = self.windows.copy_up {
            let (mut open, mut done) = (true, false);
            center("上の階へ複写").open(&mut open).show(&ctx, |ui| {
                ui.label(format!("選択した {} 個を複写します", self.selected.len()));
                row(ui, "範囲", |ui| {
                    ui.spacing_mut().interact_size.x = 64.0;
                    ui.add(DragValue::new(&mut from).range(-100..=to).suffix(" 階上"));
                    ui.label("から");
                    ui.add(DragValue::new(&mut to).range(from..=100).suffix(" 階上"));
                    ui.label("まで");
                });
                heading(ui, "階ごとの変形（ねじれと絞り）");
                row(ui, "回転", |ui| theme::right(ui, DragValue::new(&mut twist.angle).speed(0.1).range(-45.0..=45.0).suffix("° / 階")));
                let mut percent = twist.scale * 100.0;
                row(ui, "拡大率", |ui| theme::right(ui, DragValue::new(&mut percent).speed(0.1).range(50.0..=150.0).suffix("% / 階")));
                twist.scale = percent / 100.0;
                row(ui, "中心", |ui| {
                    halve(ui);
                    theme::right(ui, DragValue::new(&mut twist.center.x).speed(50.0));
                    theme::right(ui, DragValue::new(&mut twist.center.y).speed(50.0));
                });
                if twist.angle != 0.0 || twist.scale != 1.0 {
                    ui.label(RichText::new("作業中の階を起点に変形します。選択した部材も、上端が次の階の形に合うように変わります。").small().color(MUTED));
                }
                // 変形すると写しどうしの形が合わなくなるので、グループのままでは行わない
                let tied = !twist.is_none() && self.selected.iter().any(|i| crate::group::owner(&self.doc.data, *i).is_some());
                if tied {
                    ui.label(RichText::new("グループの部材は、ねじれや絞りを付けて複写できません。先にグループを解除してください。").small().color(RED));
                }
                if ui.add_enabled(!tied, main_act("複写する")).clicked() {
                    let ids: Vec<Id> = self.selected.iter().copied().collect();
                    let items = build::copy_levels(&mut self.doc, &ids, from, to, self.level, twist);
                    let n = items.iter().filter(|i| matches!(i.1, Some(Item::Element(_)))).count();
                    self.commit("上の階へ複写", items);
                    self.say(if n == 0 { "複写先の階がありません。先に階を追加してください".into() } else { format!("{n}個を複写しました") });
                    done = true;
                }
            });
            self.windows.copy_up = (open && !done).then_some((from, to, twist));
        }

        if let Some(list) = self.windows.checks.take() {
            let mut open = true;
            let mut go = None;
            egui::Window::new("躯体の点検").collapsible(false).open(&mut open).default_size([420.0, 300.0]).default_pos([280.0, 120.0]).show(&ctx, |ui| {
                ui.label(RichText::new("支えのない柱や梁、重なりなどを探します。構造計算ではありません。").small().color(MUTED));
                if list.is_empty() {
                    ui.label("問題は見つかりませんでした。");
                } else {
                    ui.label(format!("{}件（クリックで選択して表示）", list.len()));
                }
                ScrollArea::vertical().show_rows(ui, 21.0, list.len(), |ui, range| {
                    for (id, text) in &list[range] {
                        if item(ui, self.selected.contains(id), text, "").clicked() {
                            go = Some(*id);
                        }
                    }
                });
            });
            if open {
                self.windows.checks = Some(list);
            }
            if let Some(id) = go {
                self.show(id);
            }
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

    /// 符号ごとの数量。画面に出す表と、CSV の内容を返す。
    pub(super) fn quantities(&self) -> (crate::tables::Table, String) {
        let mut rows: BTreeMap<(Material, Role, String), (usize, f64, crate::joint::Net, String)> = BTreeMap::new();
        let over = crate::carve::overlaps(&self.doc.data, &self.model, None);
        for (id, e) in &self.doc.data.elements {
            let (Some(t), Some(net)) = (self.doc.data.types.get(&e.ty), self.model.net.get(id)) else { continue };
            let r = rows.entry((t.material, t.role, t.name.clone())).or_insert((0, 0.0, Default::default(), t.section.label()));
            r.0 += 1;
            r.1 += net.length;
            r.2.volume += net.volume - over.volume.get(id).copied().unwrap_or(0.0);
            r.2.area += net.area;
        }
        let mut csv = String::from("\u{feff}材料,役割,符号,断面,個数,長さm,面積m2,体積m3,重量t\n");
        let mut out = vec![];
        for ((m, r, n), (c, l, net, s)) in &rows {
            let (v, a) = (net.volume, net.area);
            let steel = *m == Material::Steel;
            let w = if steel { format!("{:.3}", v * 7.85) } else { String::new() };
            csv += &format!("{},{},{},{s},{c},{l:.3},{a:.3},{v:.4},{w}\n", m.label(), r.label(), n.replace(',', " "));
            let some = |v: f64, d: usize| if v > 0.0 { format!("{v:.d$}") } else { "-".into() };
            out.push(vec![m.label().into(), r.label().into(), n.clone(), s.clone(), number(*c as f64), some(*l, 1), some(a, 1), format!("{v:.2}"), if steel { format!("{:.1}", v * 7.85) } else { "-".into() }]);
        }
        let table = crate::tables::Table {
            head: vec!["材料", "役割", "符号", "断面", "個数", "長さ m", "面積 m²", "体積 m³", "鉄骨 t"],
            widths: vec![1.3, 1.1, 1.9, 2.3, 0.8, 1.0, 1.0, 1.0, 0.8],
            rows: out,
            note: if over.failed == 0 {
                "仕口で切り詰めた後の値です。RCの柱・梁・基礎と床が重なる部分は、床の体積から差し引いています。面積には含みます。"
            } else {
                "仕口で切り詰めた後の値です。RCの柱・梁・基礎と床が重なる部分は、床の体積から差し引いていますが、計算できずに残した床があります。"
            },
        };
        (table, csv)
    }

    /// ⌘K の機能検索
    fn palette(&mut self, ui: &mut Ui) {
        let Some((mut query, mut at)) = self.windows.palette.take() else { return };
        let mut list: Vec<(Action, String, &str)> = Tool::ALL.iter().map(|t| (Action::Tool(t.0), format!("{}ツール", t.1), t.2.name())).collect();
        list.extend(Action::ALL.iter().map(|a| (a.0, a.1.to_owned(), a.3)));
        let words = |a: Action| match a {
            Action::Tool(t) => t.info().3,
            _ => Action::ALL.iter().find(|x| x.0 == a).map_or("", |x| x.2),
        };
        let q = query.to_lowercase();
        list.retain(|(a, n, _)| q.split_whitespace().all(|w| n.to_lowercase().contains(w) || words(*a).to_lowercase().contains(w)));
        let (mut close, mut run) = (false, None);
        ui.input_mut(|i| {
            close = i.consume_key(Modifiers::NONE, Key::Escape);
            if i.consume_key(Modifiers::NONE, Key::ArrowDown) { at += 1; }
            if i.consume_key(Modifiers::NONE, Key::ArrowUp) { at = at.saturating_sub(1); }
        });
        at = at.min(list.len().saturating_sub(1));
        egui::Window::new("palette").title_bar(false).resizable(false).anchor(egui::Align2::CENTER_TOP, [0.0, 90.0]).fixed_size([440.0, 380.0]).show(ui.ctx(), |ui| {
            let r = ui.add(egui::TextEdit::singleline(&mut query).hint_text("機能の名前（例：はしら、複写、section）").desired_width(412.0).font(egui::TextStyle::Heading).frame(Frame::NONE.inner_margin(Margin::symmetric(4, 5))));
            ui.painter().hline(r.rect.x_range(), r.rect.bottom(), Stroke::new(1.5, INK));
            ui.add_space(4.0);
            r.request_focus();
            if r.changed() { at = 0; }
            if ui.input(|i| i.key_pressed(Key::Enter)) {
                run = list.get(at).map(|l| l.0);
            }
            ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                for (n, (a, name, key)) in list.iter().enumerate() {
                    let r = item(ui, n == at, name, key);
                    if n == at { r.scroll_to_me(None); }
                    if r.clicked() { run = Some(*a); }
                }
                if list.is_empty() {
                    ui.label(RichText::new("見つかりません").color(MUTED));
                }
            });
        });
        if let Some(a) = run {
            self.run(a);
        } else if !close {
            self.windows.palette = Some((query, at));
        }
    }
}

pub(super) fn label(a: Action) -> &'static str {
    Action::ALL.iter().find(|x| x.0 == a).map_or("", |x| x.1)
}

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

/// 「新しい建物」の1行：名前と説明
fn template(ui: &mut Ui, name: &str, note: &str) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(430.0, 46.0), egui::Sense::click());
    let p = ui.painter();
    if r.hovered() {
        p.rect_filled(rect, 0.0, theme::HOVER);
    }
    p.text(rect.min + vec2(8.0, 7.0), egui::Align2::LEFT_TOP, name, theme::bold(14.0), INK);
    p.text(rect.min + vec2(8.0, 27.0), egui::Align2::LEFT_TOP, note, egui::FontId::proportional(10.5), MUTED);
    p.hline(rect.x_range(), rect.bottom() + 2.0, Stroke::new(1.0, theme::LINE));
    r
}

/// 階の一覧の幅
pub(super) const LEVELS: f32 = 128.0;

/// 階1つ：高さの記号（▽、作業中の階は▼）、名前、基準からの高さ
fn level_mark(ui: &mut Ui, on: bool, name: &str, z: f64, editing: bool) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 21.0), egui::Sense::click());
    let p = ui.painter();
    if r.hovered() && !on {
        p.rect_filled(rect, 0.0, theme::HOVER);
    }
    let color = if on || r.hovered() { INK } else { MUTED };
    let y = rect.center().y;
    let tip = [vec2(1.0, -4.5), vec2(11.0, -4.5), vec2(6.0, 3.5)].map(|d| egui::pos2(rect.left(), y) + d).to_vec();
    p.add(if on { egui::Shape::convex_polygon(tip, INK, Stroke::NONE) } else { egui::Shape::closed_line(tip, Stroke::new(1.0, color)) });
    let font = if on { theme::bold(12.5) } else { egui::FontId::proportional(12.5) };
    p.text(egui::pos2(rect.left() + 17.0, y), egui::Align2::LEFT_CENTER, name, font.clone(), color);
    if !editing {
        let text = if z.abs() < 0.5 { "±0".into() } else if z > 0.0 { format!("+{}", number(z)) } else { number(z) };
        p.text(egui::pos2(rect.right(), y), egui::Align2::RIGHT_CENTER, text, egui::FontId::new(11.5, font.family), color);
    }
    if on {
        p.hline(rect.x_range(), rect.bottom() - 1.0, Stroke::new(1.0, INK));
    }
    r
}
