//! 上下左右のパネルと補助画面。

use super::theme::{self, BLUE, INK, MUTED, RED, act, choice, heading, item, line_edit, main_act, muted, option, row, strong};
use super::gestures::Hand;
use super::pace::Pace;
use super::viewport::number;
use super::{Action, App, GROUPS, Layout, Range, Shape, Summary, Tool};
use crate::asset::Content;
use crate::build::{self, RoofKind, StairShape, Template, parse_spans};
use crate::parts::GROUPS as PARTS;
use crate::doc::*;
use crate::bench::{footprint, mb};
use egui::{Button, ComboBox, DragValue, Frame, Key, Margin, Modifiers, Panel, Rect, RichText, ScrollArea, Stroke, Ui, vec2};
use glam::DVec2;
use std::collections::BTreeMap;

/// 数値の入力欄。ドラッグ中や入力中は仮の値を見せ、終わったときだけ Some を返す。
/// 1回の操作で、Undoの記録が1つだけ残るようにするため。
pub(super) fn field(ui: &mut Ui, key: impl std::hash::Hash + std::fmt::Debug, value: f64, unit: &str, range: std::ops::RangeInclusive<f64>) -> Option<f64> {
    number_field(ui, key, value, unit, range, 1.0)
}

/// 0.1 刻みの入力欄
pub(super) fn fine(ui: &mut Ui, key: impl std::hash::Hash + std::fmt::Debug, value: f64, unit: &str, range: std::ops::RangeInclusive<f64>) -> Option<f64> {
    number_field(ui, key, value, unit, range, 10.0)
}

/// 数値の入力欄。入力の途中では変えず、確定したときだけ新しい値を返す。値は 1/parts の単位に丸める。
fn number_field(ui: &mut Ui, key: impl std::hash::Hash + std::fmt::Debug, value: f64, unit: &str, range: std::ops::RangeInclusive<f64>, parts: f64) -> Option<f64> {
    let id = ui.scope_id().with(("field", key));
    let mut v = ui.data(|d| d.get_temp::<f64>(id)).unwrap_or(value);
    let r = theme::right(
        ui,
        DragValue::new(&mut v)
            .speed(if parts > 1.0 { 0.5 } else { 5.0 })
            .range(range)
            .suffix(unit)
            .max_decimals(1)
            .custom_parser(super::tools::expression),
    );
    if r.changed() {
        v = (v * parts).round() / parts;
        ui.data_mut(|d| d.insert_temp(id, v));
    }
    let done = r.drag_stopped() || r.lost_focus();
    if done || !(r.dragged() || r.has_focus() || r.changed()) {
        ui.data_mut(|d| d.remove::<f64>(id));
        // 変更と終了が同じフレームで届くこともあるので、値の違いだけを見る
        return ((v - value).abs() > 1e-6).then_some(v);
    }
    None
}

impl App {
    /// 画面全体を組み立てる。1コマごとに1回呼ばれる。
    pub fn ui(&mut self, ui: &mut Ui, renderer: &mut egui_wgpu::Renderer) {
        // 修飾キーだけの知らせは、操作とみなさない
        if ui.input(|i| i.pointer.any_down() || i.events.iter().any(|e| !matches!(e, egui::Event::ModifiersChanged(_)))) {
            self.touched = std::time::Instant::now();
        }
        self.keys(ui);
        self.nudging();
        let fill = ui.visuals().panel_fill;
        let side = |w: f32| Frame::new().fill(fill).inner_margin(Margin::symmetric(w as i8, 0));
        Panel::top("top").exact_size(40.0).frame(side(10.0)).show(ui, |ui| self.top(ui));
        Panel::bottom("bottom").exact_size(26.0).frame(side(12.0)).show(ui, |ui| self.bottom(ui));
        match self.layout {
            Layout::Sheets => self.sheets(ui),
            Layout::Tables => self.tables(ui),
            Layout::Render => self.studio(ui, renderer),
            _ => {
                Panel::left("left").resizable(false).exact_size(theme::TILE.x * 2.0 + 12.0).frame(side(5.0)).show(ui, |ui| {
                    ScrollArea::vertical().show(ui, |ui| self.tools(ui));
                });
                Panel::right("right").default_size(278.0).frame(side(16.0)).show(ui, |ui| {
                    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                        self.right(ui);
                        ui.add_space(16.0);
                    });
                });
                egui::CentralPanel::default().frame(Frame::NONE).show(ui, |ui| self.viewports(ui, renderer));
            }
        }
        // 作図の画面の外でのダブルタップは無視する
        self.smart = false;
        self.finish_export();
        self.rest(ui.ctx(), renderer);
        self.dialogs(ui);
        let ctx = ui.ctx().clone();
        self.underlay_dialogs(&ctx);
        self.receive(&ctx);
        let before = self.engine.scene.dirty.len();
        self.model.highlight(&mut self.engine.scene, &self.selected, self.hovered);
        if self.engine.scene.dirty.len() != before {
            self.marks += 1;
            ui.ctx().request_repaint();
        }
        // 保存できていない間は、知らせを出し続ける
        let trouble = self.doc.trouble();
        if trouble.is_none() && self.trouble.is_some() {
            self.say("保存できました");
        }
        self.trouble = trouble;
        // 保存は別のスレッドで進むので、操作の直後は、失敗していないかをもう一度見に来る
        if self.trouble.is_some() || self.checked != self.edits {
            self.checked = self.edits;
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
            let taking = !self.points.is_empty();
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
            self.typed += &text;
            self.note_typing();
            if cancel {
                if self.windows.new && !self.doc.data.levels.is_empty() { self.windows.new = false } else { self.cancel() }
            }
            if back {
                if self.typed.pop().is_none() && !taking && !self.carries() && !self.nudge_typing() {
                    run.push(Action::Delete);
                }
            }
            if enter {
                if self.tool == Tool::Underlay && self.points.len() == 2 {
                    if let Some(v) = super::tools::expression(&self.typed) {
                        self.scale_underlay(v);
                    }
                } else if self.carries() {
                    let copy = ui.input(|i| i.modifiers.alt);
                    self.drop_carry(copy);
                } else if self.typed.is_empty() {
                    self.finish();
                } else if shifting {
                    self.redo_nudge();
                } else if let Some(p) = self.typed_point() {
                    let plan = self.snap_plan;
                    self.click(p, plan);
                }
            }
        }
        for a in run {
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
                for a in [Action::Drawings, Action::Ifc, Action::OpenIfc, Action::LoadUnderlay] {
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
                for a in [Action::Tables, Action::Quantities, Action::Check, Action::Grids] {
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
                    self.hidden ^= bit;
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
                if option(ui, self.hand == h, n).clicked() {
                    *run = Some(Action::Hand(h));
                }
            }
        });
        if self.hand == Hand::Trackpad {
            ui.label(muted("3本指は、Macの「システム設定 → アクセシビリティ → ポインタコントロール」で「3本指のドラッグ」を選ぶと使えます。"));
        }
        heading(ui, "画面の動き");
        ui.horizontal(|ui| {
            for (p, _, n) in Pace::ALL {
                if option(ui, self.pace == p, n).clicked() {
                    *run = Some(Action::Pace(p));
                }
            }
        });
        if self.pace == Pace::Auto {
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
                            self.points.clear();
                        }
                        if let (true, Some((_, up))) = (open, list.get(n + 1)) {
                            // 階高を変えると、それより上の階がまとめて動く
                            let at = Rect::from_min_max(egui::pos2(r.rect.right() - 82.0, r.rect.top()), r.rect.max);
                            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(at).id_salt(("storey", *id)));
                            ui.spacing_mut().interact_size.x = 80.0;
                            if let Some(h) = field(&mut ui, ("storey", id), up.z - l.z, "", 200.0..=50_000.0) {
                                let d = h - (up.z - l.z);
                                let items = list[n + 1..].iter().map(|(i, l)| (*i, Some(Item::Level(Level { z: l.z + d, ..l.clone() })))).collect();
                                edit = Some(("階高を変更", items));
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

    fn right(&mut self, ui: &mut Ui) {
        if self.selected.is_empty() || self.tool != Tool::Select {
            self.tool_panel(ui);
        } else {
            self.properties(ui);
        }
    }

    /// 今の設定での、点ごとの案内
    fn hints(&self) -> &'static [&'static str] {
        match self.tool {
            Tool::Room if self.opt.room_auto => &["部屋にする範囲の内側をクリック（壁の芯で測ります）"],
            Tool::Trim if self.opt.corner => &["1本目の、残す側をクリック", "2本目の、残す側をクリック"],
            Tool::Turn if self.opt.turn_points => &["回転の中心をクリック", "回す前の向きの点をクリック", "回した後の向きの点をクリック"],
            Tool::Underlay if self.under.moving => &["下図の上の点をクリック", "その点を動かす先をクリック"],
            Tool::Select if self.hand == Hand::Trackpad => match self.layout {
                Layout::Space => &["クリックで選択。2本指で回転、3本指で平行移動、ピンチで拡大（Shift＋3本指で範囲選択）"],
                _ => &["クリックで選択。選んだ部材は3本指で移動（Option で複写）、それ以外の所からは範囲選択。2本指で画面移動"],
            },
            t => t.info().4,
        }
    }

    /// ツールの設定と、置く部材の符号
    fn tool_panel(&mut self, ui: &mut Ui) {
        let info = self.tool.info();
        title(ui, info.1, info.2.name());
        let arc = self.arc_ends().is_some();
        let hints = self.hints();
        for (i, h) in hints.iter().enumerate() {
            let now = !arc && i == (self.points.len() + self.picked.is_some() as usize).min(hints.len() - 1);
            let text = if hints.len() > 1 { format!("{}　{h}", i + 1) } else { h.to_string() };
            ui.label(RichText::new(text).color(if now { INK } else { MUTED }));
        }
        if self.opt.arc && matches!(self.tool, Tool::Beam | Tool::Wall | Tool::Curtain | Tool::Slab | Tool::Railing) {
            ui.label(RichText::new(ARC_HINT).color(if arc { INK } else { MUTED }));
        }
        ui.add_space(4.0);
        let o = &mut self.opt;
        let num = |ui: &mut Ui, l: &str, v: &mut f64, unit: &str, r: std::ops::RangeInclusive<f64>| {
            row(ui, l, |ui| theme::right(ui, DragValue::new(v).speed(5.0).range(r).suffix(unit).custom_parser(super::tools::expression)));
        };
        match self.tool {
            Tool::Beam => {
                ui.checkbox(&mut o.upper, "上の階の高さに架ける");
                ui.checkbox(&mut o.arc, "平面で円弧にする");
                num(ui, "上への反り", &mut o.rise, " mm", -20_000.0..=20_000.0);
            }
            Tool::Slant => num(ui, "上への反り", &mut o.rise, " mm", -20_000.0..=20_000.0),
            Tool::Wall | Tool::Curtain => {
                ui.checkbox(&mut o.arc, "円弧にする");
                if self.tool == Tool::Wall {
                    ui.checkbox(&mut o.attach, "上端を屋根に合わせる");
                }
                num(ui, "芯ずれ", &mut o.offset, " mm", -2000.0..=2000.0);
                if self.tool == Tool::Curtain {
                    num(ui, "方立の間隔", &mut o.curtain.0, " mm", 100.0..=20_000.0);
                    num(ui, "無目の間隔", &mut o.curtain.1, " mm", 100.0..=20_000.0);
                }
            }
            Tool::Room => {
                ui.radio_value(&mut o.room_auto, true, "壁に囲まれた範囲をクリック");
                ui.radio_value(&mut o.room_auto, false, "輪郭を描く");
                if o.room_auto {
                    ui.label(RichText::new("壁を動かすと、部屋の範囲と面積も変わります").small().color(MUTED));
                } else {
                    outline(ui, &mut o.shape, &mut o.arc);
                }
            }
            Tool::Trim => {
                ui.radio_value(&mut o.corner, false, "境界の線まで延ばす・切る");
                ui.radio_value(&mut o.corner, true, "2本を角にそろえる");
                ui.label(RichText::new("どちらも、残したい側をクリックします。境界は Esc で選び直せます。").small().color(MUTED));
            }
            Tool::Parallel => {
                num(ui, "間隔", &mut o.distance, " mm", 1.0..=100_000.0);
                ui.label(RichText::new("芯どうしの間隔です。部材の左右どちらを指すかで、写す側が決まります。").small().color(MUTED));
            }
            Tool::Slab | Tool::Void => {
                outline(ui, &mut o.shape, &mut o.arc);
                if self.tool == Tool::Void {
                    ui.checkbox(&mut o.skylight, "屋根にあけて、天窓を入れる");
                }
                if self.tool == Tool::Slab {
                    num(ui, "高さのずれ", &mut o.slab_dz, " mm", -20_000.0..=20_000.0);
                }
            }
            Tool::Footing => num(ui, "せい・杭の長さ", &mut o.depth, " mm", 100.0..=80_000.0),
            Tool::Stair => {
                ui.horizontal(|ui| {
                    for (v, n) in [(StairShape::Straight, "直進"), (StairShape::Bend, "L字"), (StairShape::Turn, "折返し"), (StairShape::Spiral, "らせん")] {
                        choice(ui, &mut o.stair_shape, v, n);
                    }
                });
                let spiral = o.stair_shape == StairShape::Spiral;
                if spiral {
                    ui.label(RichText::new("中心、外周の上り始めの順にクリックします").small().color(MUTED));
                    num(ui, "回る角度", &mut o.turn, "°", 90.0..=1080.0);
                } else {
                    num(ui, "幅", &mut o.stair, " mm", 300.0..=10_000.0);
                    ui.checkbox(&mut o.stair_rail, "手すりを付ける");
                }
                ui.checkbox(&mut o.stair_void, "上の階の床に穴をあける");
                if o.stair_shape != StairShape::Straight {
                    ui.horizontal(|ui| {
                        choice(ui, &mut o.stair_left, true, if spiral { "左回り" } else { "左へ曲がる" });
                        choice(ui, &mut o.stair_left, false, if spiral { "右回り" } else { "右へ曲がる" });
                    });
                }
            }
            Tool::Railing => {
                ui.checkbox(&mut o.arc, "円弧にする");
                ui.horizontal(|ui| {
                    for (v, n) in RAILS {
                        choice(ui, &mut o.rail_style, v, n);
                    }
                });
            }
            Tool::Object => {
                num(ui, "向き", &mut o.angle, "°", -360.0..=360.0);
                num(ui, "床からの高さ", &mut o.lift, " mm", -5000.0..=20_000.0);
                ui.checkbox(&mut o.mirror, "左右を反転");
                ui.checkbox(&mut o.hug, "壁の近くでは、背面を壁に付ける");
            }
            Tool::Opening => {
                ui.horizontal_wrapped(|ui| {
                    for (name, fill, size) in FITTINGS {
                        if option(ui, o.fill == fill && o.opening == size, name).clicked() {
                            (o.fill, o.opening) = (fill, size);
                        }
                    }
                });
                let mut end = o.flip & 1 == 1;
                ui.checkbox(&mut end, "吊元を壁の終点側にする");
                o.flip = o.flip & !1 | end as u8;
                ui.label(RichText::new("ドアは、クリックした側へ開きます").small().color(MUTED));
                fitting_rows(ui, "new", &mut o.flip);
                num(ui, "幅", &mut o.opening.0, " mm", 50.0..=50_000.0);
                num(ui, "高さ", &mut o.opening.1, " mm", 50.0..=20_000.0);
                num(ui, "下端の高さ", &mut o.opening.2, " mm", 0.0..=20_000.0);
            }
            Tool::Spread => {
                num(ui, "間隔", &mut o.pitch, " mm", 50.0..=20_000.0);
                ui.checkbox(&mut o.ends, "両端にも置く");
            }
            Tool::Roof => {
                ui.horizontal(|ui| {
                    for (k, n) in ROOFS {
                        choice(ui, &mut o.roof, k, n);
                    }
                });
                if o.roof == RoofKind::Hip {
                    ui.checkbox(&mut o.roof_polygon, "L字などの多角形に架ける");
                }
                if o.roof != RoofKind::Hip { ui.horizontal(|ui| {
                    choice(ui, &mut o.ridge_x, true, "棟を東西に");
                    choice(ui, &mut o.ridge_x, false, "棟を南北に");
                }); }
                if o.roof == RoofKind::Shed {
                    ui.checkbox(&mut o.shed_flip, "高い側を反対にする");
                }
                if o.roof == RoofKind::Vault {
                    num(ui, "矢高", &mut o.vault_rise, " mm", 100.0..=50_000.0);
                    num(ui, "梁の間隔", &mut o.rib_pitch, " mm", 300.0..=20_000.0);
                } else {
                    num(ui, "勾配", &mut o.slope, " 寸", 0.5..=20.0);
                    num(ui, "軒の出", &mut o.eaves, " mm", 0.0..=3000.0);
                }
                if o.roof != RoofKind::Vault {
                    ui.checkbox(&mut o.edges[0], "破風板・鼻隠しを付ける");
                    ui.checkbox(&mut o.edges[1], "雨樋を付ける");
                    ui.checkbox(&mut o.edges[2], "軒天を張る");
                }
                if o.roof != RoofKind::Hip {
                    num(ui, "けらばの出", &mut o.verge, " mm", 0.0..=3000.0);
                    ui.checkbox(&mut o.gable, "妻側の壁の上端を屋根に合わせる");
                }
            }
            Tool::Copy => {
                row(ui, "回数", |ui| theme::right(ui, DragValue::new(&mut o.copies).range(1..=200)));
                if o.copies > 1 {
                    ui.horizontal(|ui| {
                        choice(ui, &mut o.divide, false, "同じ間隔で続ける");
                        choice(ui, &mut o.divide, true, "距離を等分する");
                    });
                }
                row(ui, "列の数", |ui| theme::right(ui, DragValue::new(&mut o.rows).range(1..=100))).on_hover_text("複写する向きと直角に、同じ並びを増やします");
                if o.rows > 1 {
                    num(ui, "列の間隔", &mut o.row_gap, " mm", -200_000.0..=200_000.0);
                    ui.label(muted("正の値なら、進む向きの左側に並びます"));
                }
            }
            Tool::Turn => {
                ui.horizontal(|ui| {
                    choice(ui, &mut o.turn_points, false, "角度を入力");
                    choice(ui, &mut o.turn_points, true, "2点で指示");
                });
                ui.checkbox(&mut o.keep, "元を残して複写する");
                if o.keep {
                    row(ui, "回数", |ui| theme::right(ui, DragValue::new(&mut o.copies).range(1..=200)));
                    ui.checkbox(&mut o.circle, "1周を等分する");
                }
                if !o.turn_points && !(o.keep && o.circle) {
                    num(ui, "角度", &mut o.turn_angle, "°", -360.0..=360.0);
                    ui.label(muted("正の値なら、左回り"));
                }
                if !o.turn_points && ui.add(act("選択の中央を中心にして回す")).clicked() {
                    self.turn_here();
                    return;
                }
            }
            Tool::Mirror => drop(ui.checkbox(&mut o.keep, "元を残して複写する")),
            _ => {}
        }
        if !matches!(self.tool, Tool::Select | Tool::Opening | Tool::Trim | Tool::Parallel) {
            num(ui, "刻み", &mut o.step, " mm", 1.0..=10_000.0);
            ui.label(RichText::new("Shift：向きを固定　Alt：スナップなし").small().color(MUTED));
        }
        let picks = !matches!(self.tool, Tool::Select | Tool::Opening | Tool::Roof | Tool::Move | Tool::Copy | Tool::Turn | Tool::Mirror | Tool::Dim | Tool::Room | Tool::Void | Tool::Trim | Tool::Parallel | Tool::Split | Tool::Underlay);
        if picks {
            heading(ui, "符号");
            let current = self.current_type(self.tool);
            let mut list: Vec<(Id, Type)> = self.doc.data.types.iter().filter(|t| self.tool.fits(t.1)).map(|(i, t)| (*i, t.clone())).collect();
            if self.tool == Tool::Object {
                self.part_list(ui, &list, current);
                list.clear();
            }
            list.sort_by_key(|t| t.1.material);
            let mut last = None;
            for (id, t) in list {
                if last != Some(t.material) {
                    ui.add_space(3.0);
                    ui.label(muted(t.material.label()));
                    last = Some(t.material);
                }
                if item(ui, current == Some(id), &t.name, &t.section.label()).clicked() {
                    self.set_type(self.tool, id);
                    self.points.clear();
                }
            }
            if let Some(id) = self.current_type(self.tool) {
                self.type_editor(ui, id, false);
            }
        } else if self.tool == Tool::Underlay {
            self.underlay_panel(ui);
        } else if self.tool == Tool::Room {
            self.room_list(ui);
        } else if self.tool == Tool::Dim {
            self.dimension_list(ui);
        } else if self.tool == Tool::Select {
            ui.label(RichText::new("部材を選ぶと、ここで断面や位置を編集できます。ダブルクリックで同じ符号をまとめて選べます。").color(MUTED));
        }
    }

    /// 部品の一覧。分類ごとにまとめ、言葉で絞り込める。
    fn part_list(&mut self, ui: &mut Ui, list: &[(Id, Type)], current: Option<Id>) {
        let w = ui.available_width() - 4.0;
        line_edit(ui, &mut self.filter, "名前で絞り込む", w);
        let words = self.filter.trim().to_owned();
        for (g, group) in PARTS.iter().enumerate() {
            let items: Vec<_> = list
                .iter()
                .filter(|(_, t)| t.part.is_some_and(|p| p.info().group == g) && (words.is_empty() || t.name.contains(&words)))
                .collect();
            if items.is_empty() {
                continue;
            }
            egui::CollapsingHeader::new(*group).default_open(true).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (id, t) in items {
                        if option(ui, current == Some(*id), &t.name).on_hover_text(t.section.label()).clicked() {
                            self.set_type(Tool::Object, *id);
                        }
                    }
                });
            });
        }
    }

    /// 作業中の階の部屋
    fn room_list(&mut self, ui: &mut Ui) {
        let list: Vec<(Id, Room)> = self.doc.data.rooms.iter().filter(|r| r.1.level == self.level).map(|(i, r)| (*i, r.clone())).collect();
        let total: f64 = list.iter().map(|r| r.1.area()).sum();
        heading(ui, &format!("この階の部屋　{}室　{total:.2} m²", list.len()));
        ui.horizontal(|ui| {
            if ui.add(act("まとめて作る")).on_hover_text("壁に囲まれていて、まだ部屋のない範囲すべてに作ります").clicked() {
                self.run(Action::AutoRooms);
            }
            if ui.add(act("面積表・仕上表…")).clicked() {
                self.run(Action::Tables);
            }
        });
        for (id, r) in list {
            ui.horizontal(|ui| {
                if let Some(name) = text_field(ui, ("room", id), &r.name) {
                    self.commit("部屋の名前を変更", vec![(id, Some(Item::Room(Room { name, ..r.clone() })))]);
                }
                ui.label(format!("{:.2} m²", r.area()));
                if r.note != crate::region::CLOSED {
                    let (t, h) = if r.note == crate::region::OPEN { ("壁が開いています", "壁に囲まれていないため、前の輪郭のままです") } else { ("隣とつながっています", "仕切りの壁がなくなり、ほかの部屋と同じ範囲になっています") };
                    ui.label(RichText::new(t).small().color(RED)).on_hover_text(h);
                }
                if ui.add(act("削除")).clicked() {
                    self.commit("部屋を削除", vec![(id, None)]);
                }
            });
            egui::CollapsingHeader::new(RichText::new("仕上げ").small()).id_salt(("finishes", id)).show(ui, |ui| {
                self.room_editor(ui, id, &r);
                if r.seed.is_none() && ui.add(act("壁に合わせて輪郭を決める")).on_hover_text("以後、壁を動かすと部屋の範囲も変わります").clicked() {
                    self.commit("部屋を壁に合わせる", vec![(id, Some(Item::Room(Room { seed: Some(r.center().into()), ..r.clone() })))]);
                }
            });
        }
    }

    /// 作業中の階に書き込んだ寸法の一覧
    fn dimension_list(&mut self, ui: &mut Ui) {
        let list: Vec<(Id, Dim)> = self.doc.data.dims.iter().filter(|d| d.1.level == self.level).map(|(i, d)| (*i, *d)).collect();
        heading(ui, &format!("この階の寸法　{}件", list.len()));
        for (id, d) in list {
            ui.horizontal(|ui| {
                let len = (glam::DVec2::from(d.b) - glam::DVec2::from(d.a)).dot(d.dir.into()).abs();
                ui.label(format!("{} mm", number(len)));
                if ui.add(act("削除")).clicked() {
                    self.commit("寸法を削除", vec![(id, None)]);
                }
            });
        }
    }

    /// 符号の編集。変更すると、同じ符号の部材すべてに反映される。
    fn type_editor(&mut self, ui: &mut Ui, id: Id, selection: bool) {
        let Some(t) = self.doc.data.types.get(&id).cloned() else { return };
        let used = self.used(id);
        heading(ui, &format!("符号「{}」の断面", t.name));
        let note = if used > 0 { format!("変更すると {} 個すべてに反映されます", number(used as f64)) } else { "まだ使われていません".into() };
        ui.label(muted(note));
        let mut next = t.clone();
        if let Some(name) = row(ui, "名前", |ui| text_field(ui, ("type", id), &t.name)) {
            next.name = name;
        }
        row(ui, "役割", |ui| ui.label(format!("{}・{}", t.role.label(), t.material.label())));
        if t.role == Role::Curtain {
            for (l, v, list) in [("枠の色", &mut next.finish, &FRAMES[..]), ("ガラス", &mut next.inner, &GLASSES[..])] {
                row(ui, l, |ui| {
                    ComboBox::from_id_salt((l, id)).selected_text(list[(*v as usize).min(list.len() - 1)]).show_ui(ui, |ui| {
                        for (i, n) in list.iter().enumerate() {
                            ui.selectable_value(v, i as u8, *n);
                        }
                    });
                });
            }
        } else if t.part.is_none_or(|p| p.main().is_some()) {
            self.skin_editor(ui, id, &t, &mut next);
        }
        let plate = matches!(t.section, Section::Plate { .. });
        if t.role == Role::Curtain {
            ui.label(RichText::new("幅は枠の見付け、せいは枠の見込みです").small().color(MUTED));
        } else if t.role == Role::Railing {
            ui.label(RichText::new("幅は笠木の幅、せいは手すりの高さです").small().color(MUTED));
        } else if !plate && t.part.is_none() {
            let kinds: [(&str, Section); 9] = {
                let (b, h) = t.section.size();
                [
                    ("矩形", Section::Rect { b, h }),
                    ("H形", Section::H { h, b, tw: (b * 0.04).round().max(3.0), tf: (h * 0.035).round().max(4.0) }),
                    ("角形鋼管", Section::Tube { b, h, t: (b * 0.045).round().max(2.0) }),
                    ("円形", Section::Round { d: b, t: 0.0 }),
                    ("山形鋼", Section::Angle { h, b, t: (b * 0.08).round().max(3.0) }),
                    ("溝形鋼", Section::Channel { h, b, tw: (b * 0.09).round().max(4.0), tf: (h * 0.05).round().max(5.0) }),
                    ("リップ溝形鋼", Section::Lip { h, b, c: (h * 0.2).round().max(8.0), t: 2.3 }),
                    ("T形鋼", Section::Tee { h, b, tw: (b * 0.04).round().max(5.0), tf: (h * 0.1).round().max(6.0) }),
                    ("半円の樋", Section::Gutter { d: b, t: 2.0 }),
                ]
            };
            row(ui, "断面形", |ui| {
                let now = kinds.iter().find(|k| std::mem::discriminant(&k.1) == std::mem::discriminant(&t.section)).map_or("", |k| k.0);
                ComboBox::from_id_salt(("shape", id)).selected_text(now).show_ui(ui, |ui| {
                    for (n, s) in kinds {
                        if ui.selectable_label(now == n, n).clicked() && now != n {
                            next.section = s;
                        }
                    }
                });
            });
        }
        let num = |ui: &mut Ui, l: &str, v: &mut f64| {
            if let Some(x) = row(ui, l, |ui| field(ui, (l, id), *v, " mm", 0.0..=20_000.0)) {
                *v = x;
            }
        };
        match &mut next.section {
            Section::Rect { b, h } => {
                num(ui, "幅", b);
                num(ui, "せい", h);
            }
            Section::H { h, b, tw, tf } => {
                num(ui, "せい", h);
                num(ui, "幅", b);
                num(ui, "ウェブ厚", tw);
                num(ui, "フランジ厚", tf);
            }
            Section::Tube { b, h, t } => {
                num(ui, "幅", b);
                num(ui, "せい", h);
                num(ui, "板厚", t);
            }
            Section::Round { d, t } => {
                num(ui, "直径", d);
                num(ui, "肉厚", t);
                ui.label(RichText::new("肉厚を0にすると中実になります").small().color(MUTED));
            }
            Section::Plate { t: thick } if t.layers.is_empty() => num(ui, "厚さ", thick),
            Section::Plate { t: thick } => drop(row(ui, "厚さ", |ui| ui.label(format!("{thick} mm（層の合計）")))),
            Section::Angle { h, b, t } => {
                num(ui, "縦の辺", h);
                num(ui, "横の辺", b);
                num(ui, "板厚", t);
            }
            Section::Channel { h, b, tw, tf } | Section::Tee { h, b, tw, tf } => {
                num(ui, "せい", h);
                num(ui, "幅", b);
                num(ui, "ウェブ厚", tw);
                num(ui, "フランジ厚", tf);
            }
            Section::Lip { h, b, c, t } => {
                num(ui, "せい", h);
                num(ui, "幅", b);
                num(ui, "リップ", c);
                num(ui, "板厚", t);
            }
            Section::Gutter { d, t } => {
                num(ui, "直径", d);
                num(ui, "板厚", t);
            }
            Section::Block { w, d, h } => {
                num(ui, "幅", w);
                num(ui, "奥行き", d);
                num(ui, "高さ", h);
            }
        }
        self.grade_editor(ui, id, &t, &mut next);
        if plate && matches!(t.role, Role::Wall | Role::Floor | Role::Roof | Role::Ceiling) {
            if let Some(list) = self.layer_editor(ui, id, &t) {
                if !list.is_empty() {
                    next.section = Section::Plate { t: (crate::layers::thickness(&list) * 1000.0).round() / 1000.0 };
                }
                next.layers = list;
            }
        }
        if next != t {
            if next.section.valid() {
                self.commit("符号を変更", vec![(id, Some(Item::Type(next)))]);
            } else {
                self.say("その寸法では断面が成り立ちません");
            }
        }
        ui.horizontal(|ui| {
            let text = if selection { "選択した部材だけ別の符号にする" } else { "この符号を複製" };
            if ui.add(act(text)).clicked() {
                let name = (2..).map(|n| format!("{}-{n}", t.name)).find(|n| self.doc.data.types.values().all(|t| t.name != *n)).unwrap_or_default();
                let new = self.doc.new_id();
                let mut items: build::Items = vec![(new, Some(Item::Type(Type { name, ..t.clone() })))];
                if selection {
                    for i in self.selected.iter() {
                        if let Some(e) = self.doc.data.elements.get(i).filter(|e| e.ty == id) {
                            items.push((*i, Some(Item::Element(Element { ty: new, body: e.body.clone() }))));
                        }
                    }
                }
                self.commit("符号を複製", items);
                if !selection {
                    self.set_type(self.tool, new);
                }
            }
            if used == 0 && ui.add(act("削除")).clicked() {
                self.commit("符号を削除", vec![(id, None)]);
            }
        });
    }

    /// 符号の仕上げ：外側と内側の種類、色、目地の間隔
    fn skin_editor(&mut self, ui: &mut Ui, id: Id, t: &Type, next: &mut Type) {
        let two = crate::palette::two_sided(t);
        let (outer, inner) = match (two, t.role) {
            (true, Role::Wall) => ("外側の仕上げ", "内側の仕上げ"),
            (true, _) => ("上面の仕上げ", "下面の仕上げ"),
            _ => ("仕上げ", ""),
        };
        let layered = two && !t.layers.is_empty();
        let base = if layered { "層に合わせる" } else if t.part.is_some() { "標準" } else { "材料の色" };
        finish_row(ui, ("finish", id), outer, base, &mut next.finish);
        if two {
            finish_row(ui, ("inner", id), inner, if layered { "層に合わせる" } else { "反対の面と同じ" }, &mut next.inner);
        }
        let shown = self.model.skins.rows[self.model.skins.of(id) as usize];
        let key = ui.scope_id().with(("tint", id));
        row(ui, "色", |ui| {
            let now = t.tint.unwrap_or(shown.rgb.map(|v| (v * 255.0).round() as u8));
            let mut c = ui.data(|d| d.get_temp::<[u8; 3]>(key)).unwrap_or(now);
            if ui.color_edit_button_srgb(&mut c).changed() {
                ui.data_mut(|d| d.insert_temp(key, c));
            }
            // 色を選んでいる間は記録せず、指を離したときに1回だけ記録する
            if c != now && !ui.input(|i| i.pointer.any_down()) {
                ui.data_mut(|d| d.remove::<[u8; 3]>(key));
                next.tint = Some(c);
            }
            if t.tint.is_some() && ui.add(act("標準の色に戻す")).clicked() {
                next.tint = None;
            }
        });
        let pattern = crate::palette::LOOKS.iter().map(|l| l.pattern).find(|p| *p as u32 == shown.pattern);
        let joints = pattern.map_or((false, false), |p| p.joints());
        if joints.0 {
            row(ui, "目地の間隔", |ui| {
                if joints.1 {
                    halve(ui);
                }
                for k in 0..1 + joints.1 as usize {
                    let now = if t.joint[k] > 0.0 { t.joint[k] } else { (shown.joint[k] as f64 * 1000.0).round() };
                    if let Some(v) = field(ui, ("joint", k, id), now, "", 0.0..=10_000.0) {
                        next.joint[k] = v;
                    }
                }
            });
        }
    }

    /// 材種、配筋、SRC・CFT の設定
    fn grade_editor(&mut self, ui: &mut Ui, id: Id, t: &Type, next: &mut Type) {
        if t.part.is_some() || matches!(t.role, Role::Curtain | Role::Railing | Role::Site) {
            return;
        }
        let list: &[&str] = match t.material {
            Material::Timber | Material::Panel => &["すぎ 無等級", "ひのき 無等級", "べいまつ 無等級", "すぎ E70", "べいまつ E110", "集成材 E95-F270", "集成材 E105-F300", "LVL 80E", "CLT Mx60-3-3", "CLT Mx60-5-5", "CLT Mx60-5-7", "構造用合板 特類"],
            Material::Concrete => &["Fc18", "Fc21", "Fc24", "Fc27", "Fc30", "Fc36", "Fc42", "Fc60"],
            Material::Steel => &["SS400", "SN400B", "SN490B", "SM490A", "STKR400", "STKN490B", "BCR295", "BCP325", "SSC400", "SUS304"],
            Material::Glass => &["フロート", "強化", "合わせ", "Low-E 複層"],
        };
        row(ui, "材種", |ui| {
            if let Some(v) = text_field(ui, ("grade", id), &t.grade) {
                next.grade = v;
            }
            ui.menu_button("▼", |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                for g in list {
                    if ui.button(*g).clicked() {
                        next.grade = (*g).into();
                        ui.close();
                    }
                }
                if ui.button("書かない").clicked() {
                    next.grade.clear();
                    ui.close();
                }
            });
        });
        let line = matches!(t.section, Section::Rect { .. } | Section::Round { .. });
        if t.material == Material::Concrete {
            if let Some(v) = row(ui, "配筋", |ui| text_field(ui, ("rebar", id), &t.rebar)) {
                next.rebar = v;
            }
            if line && matches!(t.role, Role::Column | Role::Girder | Role::Beam) {
                let mut on = t.core.is_some();
                let (b, h) = t.section.size();
                if ui.checkbox(&mut on, "鉄骨を入れる（SRC）").changed() {
                    next.core = on.then(|| Section::H { h: (h * 0.6).round(), b: (b * 0.4).round(), tw: 9.0, tf: 16.0 });
                }
                if let Some(Section::H { h, b, tw, tf }) = &mut next.core {
                    for (l, a, c) in [("鉄骨 せい・幅", h, b), ("ウェブ・フランジ", tw, tf)] {
                        row(ui, l, |ui| {
                            halve(ui);
                            for (k, v) in [a, c].into_iter().enumerate() {
                                if let Some(x) = field(ui, ("core", l, k, id), *v, "", 1.0..=3000.0) {
                                    *v = x;
                                }
                            }
                        });
                    }
                }
            }
        }
        if t.material == Material::Steel && matches!(t.section, Section::Tube { .. } | Section::Round { .. }) {
            ui.checkbox(&mut next.filled, "コンクリートを詰める（CFT）");
        }
    }

    /// 右の欄：選んだ部材の寸法と位置、数量。数量などは、選択と編集が変わったときだけ求め直す。
    fn properties(&mut self, ui: &mut Ui) {
        let key = (self.edits, self.selected.stamp());
        if self.summary.as_ref().is_none_or(|s| s.0 != key) {
            let mut s = Summary::default();
            for i in self.selected.iter() {
                if let Some(e) = self.doc.data.elements.get(i) {
                    *s.counts.entry(e.ty).or_default() += 1;
                }
                s.volume += self.model.net.get(i).map_or(0.0, |n| n.volume);
            }
            if let (1, Some(id)) = (self.selected.len(), self.selected.iter().next()) {
                s.overlap = crate::carve::overlaps(&self.doc.data, &self.model, Some(*id)).volume.get(id).copied().unwrap_or(0.0);
            }
            s.roof = self.doc.data.roofs.iter().find(|(_, r)| r.members.iter().any(|m| self.selected.contains(m))).map(|r| *r.0);
            self.summary = Some((key, s));
        }
        let Some((_, Summary { counts, volume, roof, .. })) = self.summary.clone() else { return };
        title(ui, &format!("{} 個を選択中", number(self.selected.len() as f64)), "");
        for (t, n) in counts.iter().take(6) {
            if let Some(t) = self.doc.data.types.get(t) {
                item(ui, false, &format!("{}　{}", t.name, t.section.label()), &format!("{n}"));
            }
        }
        if counts.len() > 6 {
            ui.label(format!("ほか {} 種類", counts.len() - 6));
        }
        ui.label(RichText::new(format!("体積 {volume:.3} m³")).color(MUTED));
        ui.horizontal_wrapped(|ui| {
            let tied = self.selected.iter().next().is_some_and(|i| crate::group::owner(&self.doc.data, *i).is_some());
            for a in [Action::Tool(Tool::Move), Action::Tool(Tool::Copy), Action::Tool(Tool::Turn), Action::Tool(Tool::Mirror), Action::CopyUp, Action::Rotate, Action::MirrorX, Action::MirrorY, Action::Group, Action::Delete] {
                let n = match a { Action::Tool(t) => t.info().1, Action::CopyUp => "上の階へ", Action::Rotate => "90°回転", Action::MirrorX => "左右反転", Action::MirrorY => "上下反転", Action::Group => "グループにする", _ => "削除" };
                if tied && a == Action::Group {
                    continue;
                }
                if ui.add(act(n)).clicked() {
                    self.run(a);
                }
            }
        });
        self.group_editor(ui);
        let Some((&first, _)) = counts.iter().next() else { return };
        // 同じ種類の部材だけなら、符号をまとめて付け替えられる
        let class = |t: &Type| {
            match t.role {
                Role::Curtain => return Some(9),
                Role::Railing => return Some(11),
                _ if t.part.is_some() => return Some(10),
                _ => {}
            }
            [Tool::Slab, Tool::Wall, Tool::Stair].iter().position(|x| x.fits(t) && matches!(t.section, Section::Plate { .. }))
        };
        let types = self.doc.data.types.clone();
        let kind = types.get(&first).map(class);
        if counts.keys().all(|t| types.get(t).map(class) == kind) {
            let now = if counts.len() == 1 { types.get(&first).map_or(String::new(), |t| t.name.clone()) } else { "（複数）".into() };
            let mut pick = None;
            row(ui, "符号", |ui| {
                ComboBox::from_id_salt("type").selected_text(now).show_ui(ui, |ui| {
                    for (id, t) in types.iter().filter(|t| Some(class(t.1)) == kind) {
                        if ui.selectable_label(counts.len() == 1 && *id == first, format!("{}　{}", t.name, t.section.label())).clicked() {
                            pick = Some(*id);
                        }
                    }
                });
            });
            if let Some(ty) = pick {
                let items = self.selected.iter().filter_map(|i| Some((*i, Some(Item::Element(Element { ty, body: self.doc.data.elements.get(i)?.body.clone() }))))).collect();
                self.commit("符号を付け替え", items);
            }
        }
        if let Some(r) = roof {
            self.roof_editor(ui, r);
        }
        if let Some(id) = self.selected.iter().copied().next().filter(|_| self.selected.len() == 1) {
            self.element_editor(ui, id);
        }
        if counts.len() == 1 {
            self.type_editor(ui, first, true);
        }
    }

    /// 小屋組全体の設定。変えると、部材をすべて作り直す。
    fn roof_editor(&mut self, ui: &mut Ui, id: Id) {
        let Some(a) = self.doc.data.roofs.get(&id).cloned() else { return };
        heading(ui, "小屋組全体");
        let mut next = a.clone();
        let r = &mut next.roof;
        let rect = a.ring.len() == 4;
        ui.horizontal(|ui| {
            for (k, n) in ROOFS {
                if ui.add_enabled_ui(rect || k == RoofKind::Hip, |ui| option(ui, r.kind == k, n)).inner.clicked() {
                    r.kind = k;
                }
            }
        });
        if r.kind != RoofKind::Hip {
            ui.horizontal(|ui| {
                choice(ui, &mut r.ridge_x, true, "棟を横に");
                choice(ui, &mut r.ridge_x, false, "棟を縦に");
            });
        }
        if r.kind == RoofKind::Shed {
            ui.checkbox(&mut r.flip, "高い側を反対にする");
        }
        let num = |ui: &mut Ui, l: &str, v: &mut f64, unit: &str, range: std::ops::RangeInclusive<f64>, k: f64| {
            if let Some(x) = row(ui, l, |ui| field(ui, ("roof", l, id), *v * k, unit, range)) {
                *v = x / k;
            }
        };
        if r.kind == RoofKind::Vault {
            num(ui, "矢高", &mut r.rise, " mm", 100.0..=50_000.0, 1.0);
            num(ui, "梁の間隔", &mut r.rib_pitch, " mm", 300.0..=20_000.0, 1.0);
        } else {
            // 入力欄は整数に丸めるので、勾配は10倍（パーセント）で扱う
            num(ui, "勾配", &mut r.pitch, " %", 5.0..=200.0, 10.0);
            ui.label(RichText::new(format!("{} 寸勾配", r.pitch)).small().color(MUTED));
            num(ui, "軒の出", &mut r.eaves, " mm", 0.0..=3000.0, 1.0);
            num(ui, "垂木の間隔", &mut r.rafter_pitch, " mm", 100.0..=5000.0, 1.0);
            num(ui, "母屋の間隔", &mut r.purlin_pitch, " mm", 300.0..=5000.0, 1.0);
        }
        if r.kind != RoofKind::Hip {
            num(ui, "けらばの出", &mut r.verge, " mm", 0.0..=3000.0, 1.0);
        }
        if next.roof.kind != RoofKind::Vault {
            let names = build::default_roof(&build::type_ids(&self.doc.data));
            let r = &mut next.roof;
            for (n, on, to) in [("破風板・鼻隠しを付ける", &mut r.fascia, names.fascia), ("雨樋を付ける", &mut r.gutter, names.gutter), ("軒天を張る", &mut r.soffit, names.soffit)] {
                let mut v = *on > 0;
                if ui.checkbox(&mut v, n).changed() {
                    *on = if v { to } else { 0 };
                }
            }
            r.spout = if r.gutter == 0 { 0 } else if r.spout == 0 { names.spout } else { r.spout };
        }
        num(ui, "桁の高さ", &mut next.at.dz, " mm", -100_000.0..=100_000.0, 1.0);
        ui.label(RichText::new("変えると小屋組の部材をすべて作り直すので、1本ずつ直した内容は元に戻ります。").small().color(MUTED));
        if ui.add(act("小屋組全体を選択")).clicked() {
            self.selected = a.members.iter().copied().filter(|m| self.doc.data.elements.contains_key(m)).collect();
        }
        if next != a {
            match build::rebuild_roof(&mut self.doc, id, next) {
                Ok(items) => self.commit("小屋組を作り直し", items),
                Err(e) => self.say(e),
            }
        }
    }

    /// 部材1つの位置と形
    fn element_editor(&mut self, ui: &mut Ui, id: Id) {
        let Some(e) = self.doc.data.elements.get(&id).cloned() else { return };
        let levels: Vec<(Id, String)> = self.doc.data.sorted_levels().iter().map(|(i, l)| (*i, l.name.clone())).collect();
        let mut next = e.clone();
        let mut turn = false;
        let height = |ui: &mut Ui, key: &str, label: &str, p: &mut Point| {
            row(ui, label, |ui| {
                let name = levels.iter().find(|l| l.0 == p.level).map_or("", |l| l.1.as_str());
                ComboBox::from_id_salt((key, "level", id)).selected_text(name).width(52.0).show_ui(ui, |ui| {
                    for (i, n) in &levels {
                        ui.selectable_value(&mut p.level, *i, n);
                    }
                });
                ui.spacing_mut().interact_size.x = (ui.max_rect().right() - ui.cursor().left()).max(40.0);
                if let Some(v) = field(ui, (key, "dz", id), p.dz, " mm", -100_000.0..=100_000.0) {
                    p.dz = v;
                }
            });
        };
        let place = |ui: &mut Ui, key: &str, label: &str, p: &mut Point| {
            row(ui, label, |ui| {
                halve(ui);
                if let Some(v) = field(ui, (key, "x", id), p.x, "", -1e7..=1e7) { p.x = v; }
                if let Some(v) = field(ui, (key, "y", id), p.y, "", -1e7..=1e7) { p.y = v; }
            });
        };
        heading(ui, "位置（x, y と、階からの高さ）");
        match &mut next.body {
            Body::Member { a, b, roll, align, bulge, arch } => {
                let post = a.xy().distance(b.xy()) < 1.0;
                if post {
                    let old = *a;
                    place(ui, "a", "位置", a);
                    b.set_xy(b.xy() + a.xy() - old.xy());
                } else {
                    place(ui, "a", "始点", a);
                }
                height(ui, "a", if post { "下端" } else { "始点の高さ" }, a);
                if !post {
                    place(ui, "b", "終点", b);
                }
                height(ui, "b", if post { "上端" } else { "終点の高さ" }, b);
                if let Some(v) = row(ui, "軸の回転", |ui| field(ui, ("roll", id), *roll, "°", -360.0..=360.0)) {
                    *roll = v;
                }
                if !post {
                    curve(ui, "円弧の矢高", bulge, a.xy().distance(b.xy()), id);
                    curve(ui, "上への反り", arch, a.xy().distance(b.xy()), id);
                    row(ui, "基準の位置", |ui| {
                        for (v, n) in [(Align::Top, "上端"), (Align::Center, "中心"), (Align::Bottom, "下端")] {
                            choice(ui, align, v, n);
                        }
                    });
                }
            }
            Body::Wall { a, b, top, offset, openings, bulge, attach, lean } => {
                place(ui, "a", "始点", a);
                place(ui, "b", "終点", b);
                height(ui, "a", "下端", a);
                height(ui, "top", "上端", top);
                if let Some(v) = row(ui, "芯ずれ", |ui| field(ui, ("offset", id), *offset, " mm", -5000.0..=5000.0)) {
                    *offset = v;
                }
                curve(ui, "円弧の矢高", bulge, a.xy().distance(b.xy()), id);
                ui.checkbox(attach, "上端を屋根に合わせる").on_hover_text("屋根の下面まで壁を延ばすか切ります。屋根のない所は、上端の高さのままです");
                // 円弧の壁と、屋根に合わせる壁では使えないので、欄を出さない
                if *bulge == 0.0 && !*attach {
                    let r = ui.scope(|ui| row(ui, "傾き", |ui| field(ui, ("lean", id), *lean, "°", -LEAN..=LEAN)));
                    r.response.on_hover_text("鉛直が0°。正なら、始点から終点へ向かって左に倒れます。厚さは壁に直角に測ります");
                    if let Some(v) = r.inner {
                        *lean = v;
                    }
                }
                if ui.add(act("内と外を入れ替える")).clicked() {
                    turn = true;
                }
                heading(ui, &format!("開口　{}か所", openings.len()));
                let mut remove = None;
                for (n, o) in openings.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("{}", n + 1)).color(MUTED));
                        ComboBox::from_id_salt(("fill", n, id)).selected_text(o.fill.label()).width(84.0).show_ui(ui, |ui| {
                            for (v, n) in Fill::ALL {
                                ui.selectable_value(&mut o.fill, v, n);
                            }
                        });
                        for (bit, n, h) in [(1, "吊元", "吊元を反対側にする"), (2, "開き", "反対側へ開く")] {
                            if ui.add(act(n)).on_hover_text(h).clicked() {
                                o.flip ^= bit;
                            }
                        }
                        if ui.add(act("削除")).clicked() {
                            remove = Some(n);
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.spacing_mut().interact_size.x = (ui.available_width() - 24.0) / 4.0;
                        for (k, h, v) in [("at", "始点からの距離", &mut o.at), ("sill", "下端の高さ", &mut o.sill), ("w", "幅", &mut o.w), ("h", "高さ", &mut o.h)] {
                            ui.scope(|ui| {
                                if let Some(x) = field(ui, (k, n, id), *v, "", 0.0..=100_000.0) { *v = x; }
                            }).response.on_hover_text(h);
                        }
                    });
                    fitting_rows(ui, &format!("{id} {n}"), &mut o.flip);
                }
                if !openings.is_empty() {
                    ui.label(RichText::new("左から：始点からの距離、下端の高さ、幅、高さ").small().color(MUTED));
                }
                if let Some(n) = remove {
                    openings.remove(n);
                }
            }
            Body::Slab { at, slope, outline, holes } => {
                height(ui, "at", "上面の高さ", at);
                for (k, l) in ["x方向の勾配", "y方向の勾配"].iter().enumerate() {
                    if let Some(v) = row(ui, l, |ui| field(ui, ("slope", k, id), slope[k] * 100.0, " %", -300.0..=300.0)) {
                        slope[k] = v / 100.0;
                    }
                }
                if !holes.is_empty() {
                    heading(ui, &format!("穴　{}か所", holes.len()));
                    let mut fill = None;
                    for (n, h) in holes.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(format!("{}　{:.2} m²", n + 1, crate::region::size(h) / 1e6));
                            if ui.add(act("ふさぐ")).clicked() { fill = Some(n); }
                        });
                    }
                    if let Some(n) = fill { holes.remove(n); }
                }
                heading(ui, "角の座標");
                for (n, p) in outline.iter_mut().enumerate().take(40) {
                    row(ui, &format!("{}", n + 1), |ui| {
                        halve(ui);
                        for k in 0..2 {
                            if let Some(v) = field(ui, ("ring", n, k, id), p[k], "", -1e7..=1e7) { p[k] = v; }
                        }
                    });
                }
            }
            Body::Curtain { a, b, top, offset, bulge, u, v } => {
                place(ui, "a", "始点", a);
                place(ui, "b", "終点", b);
                height(ui, "a", "下端", a);
                height(ui, "top", "上端", top);
                curve(ui, "円弧の矢高", bulge, a.xy().distance(b.xy()), id);
                for (l, x, r) in [("芯ずれ", offset, -5000.0..=5000.0), ("方立の間隔", u, 100.0..=20_000.0), ("無目の間隔", v, 100.0..=20_000.0)] {
                    if let Some(n) = row(ui, l, |ui| field(ui, (l, id), *x, " mm", r)) {
                        *x = n;
                    }
                }
            }
            Body::Railing { a, b, bulge, style } => {
                place(ui, "a", "始点", a);
                height(ui, "a", "始点の高さ", a);
                place(ui, "b", "終点", b);
                height(ui, "b", "終点の高さ", b);
                curve(ui, "円弧の矢高", bulge, a.xy().distance(b.xy()), id);
                ui.horizontal(|ui| {
                    for (v, n) in RAILS {
                        choice(ui, style, v, n);
                    }
                });
            }
            Body::Object { at, angle, flip } | Body::Mesh { at, angle, flip, .. } => {
                place(ui, "at", "位置", at);
                height(ui, "at", "高さ", at);
                if let Some(v) = row(ui, "向き", |ui| field(ui, ("angle", id), *angle, "°", -360.0..=360.0)) {
                    *angle = v.rem_euclid(360.0);
                }
                ui.checkbox(flip, "左右を反転");
                if let Body::Mesh { shape, cuts, .. } = &mut next.body
                    && let Some(Content::Shape(m)) = self.doc.data.assets.get(shape).map(|a| &a.content)
                {
                    cut_rows(ui, id, m, cuts);
                }
            }
            Body::Spiral { at, top, radius, start, turn } => {
                let old = *at;
                place(ui, "at", "中心", at);
                if *at != old {
                    top.set_xy(at.xy());
                }
                height(ui, "at", "下端", at);
                height(ui, "top", "上端", top);
                for (l, v, u, r) in [("半径", radius, " mm", 400.0..=20_000.0), ("始まりの向き", start, "°", -360.0..=360.0), ("回る角度", turn, "°", -1080.0..=1080.0)] {
                    if let Some(n) = row(ui, l, |ui| field(ui, (l, id), *v, u, r)) {
                        *v = n;
                    }
                }
            }
            Body::Shell { a, b, width, arch } => {
                place(ui, "a", "始点", a);
                height(ui, "a", "始点の高さ", a);
                place(ui, "b", "終点", b);
                height(ui, "b", "終点の高さ", b);
                if let Some(v) = row(ui, "幅", |ui| field(ui, ("shell", id), *width, " mm", 100.0..=200_000.0)) {
                    *width = v;
                }
                curve(ui, "矢高", arch, a.xy().distance(b.xy()), id);
            }
            Body::Stair { a, b, width } => {
                place(ui, "a", "上り始め", a);
                height(ui, "a", "下端", a);
                place(ui, "b", "上り終わり", b);
                height(ui, "b", "上端", b);
                if let Some(v) = row(ui, "幅", |ui| field(ui, ("width", id), *width, " mm", 300.0..=20_000.0)) {
                    *width = v;
                }
                let (run, rise) = (a.xy().distance(b.xy()), self.doc.data.z(b) - self.doc.data.z(a));
                let n = (rise / 200.0).ceil().max(1.0);
                ui.label(RichText::new(format!("{n}段　蹴上げ {:.0}　踏面 {:.0}", rise / n, run / n)).color(MUTED));
            }
        }
        if let Some(net) = self.model.net.get(&id) {
            let (len, vol) = (net.length, net.volume);
            let len = if len > 0.0 { format!("正味の長さ {} mm　", number(len * 1000.0)) } else { String::new() };
            let area = if net.area > 0.0 { format!("面積 {:.2} m²　", net.area) } else { String::new() };
            ui.label(RichText::new(format!("{len}{area}体積 {vol:.3} m³")).color(MUTED));
            let over = self.summary.as_ref().map_or(0.0, |s| s.1.overlap);
            if over > 0.0 {
                ui.label(RichText::new(format!("うちRCの柱・梁・基礎と重なる部分 {over:.3} m³")).color(MUTED));
            }
        }
        if turn {
            next = crate::edit::reverse(&next);
        }
        if next != e {
            self.commit("部材を変更", vec![(id, Some(Item::Element(next)))]);
        }
    }

    /// 下の帯：操作の案内、知らせ、部材数、メモリ、かかった時間
    fn bottom(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let info = self.tool.info();
            if let Some(t) = &self.trouble {
                ui.label(strong(t.as_str(), 12.5).color(RED));
            }
            let recent = self.message.as_ref().filter(|m| m.1.elapsed().as_secs_f32() < 6.0).map(|m| m.0.clone());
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
                    ui.label(format!("{}：{}", info.1, hints[(self.points.len() + self.picked.is_some() as usize).min(hints.len() - 1)]));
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
    fn show(&mut self, id: Id) {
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
        let mut rows: BTreeMap<(Material, Role, String), (usize, f64, crate::derive::Net, String)> = BTreeMap::new();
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

/// 取り込んだ立体にあけた開口の一覧
fn cut_rows(ui: &mut Ui, id: Id, m: &crate::asset::Shape3, cuts: &mut Vec<Cut>) {
    heading(ui, &format!("開口　{}か所", cuts.len()));
    if cuts.is_empty() {
        ui.label(RichText::new("開口ツール（O）で、立った面をクリックするとあけられます").small().color(MUTED));
        return;
    }
    let mut remove = None;
    for (n, c) in cuts.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{}", n + 1)).color(MUTED));
            ComboBox::from_id_salt(("fill", n, id)).selected_text(c.fill.label()).width(84.0).show_ui(ui, |ui| {
                for (v, n) in Fill::ALL {
                    ui.selectable_value(&mut c.fill, v, n);
                }
            });
            for (bit, n, h) in [(1, "吊元", "吊元を反対側にする"), (2, "開き", "反対側へ開く")] {
                if ui.add(act(n)).on_hover_text(h).clicked() {
                    c.flip ^= bit;
                }
            }
            if ui.add(act("削除")).clicked() {
                remove = Some(n);
            }
        });
        // 位置は、立体の左端と下端からの距離で表す
        let u = c.dir();
        let ([lo, _], [bottom, _]) = crate::carve::span(m, u);
        let p = DVec2::new(c.at[0], c.at[1]);
        let r = |v: f64| (v * 100.0).round() / 100.0;
        let mut v = [r(p.dot(u) - c.w / 2.0 - lo), r(c.at[2] - c.h / 2.0 - bottom), c.w, c.h, c.d];
        let old = v;
        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.x = (ui.available_width() - 32.0) / 5.0;
            for (k, h) in ["立体の左端からの距離", "立体の下端からの高さ", "幅", "高さ", "奥行き"].into_iter().enumerate() {
                ui.scope(|ui| {
                    let least = if k < 2 { -100_000.0 } else { 10.0 };
                    if let Some(x) = field(ui, ("cut", k, n, id), v[k], "", least..=100_000.0) { v[k] = x; }
                }).response.on_hover_text(h);
            }
        });
        if v != old {
            let q = u * (lo + v[0] + v[2] / 2.0) + u.perp() * p.dot(u.perp());
            c.at = [r(q.x), r(q.y), r(bottom + v[1] + v[3] / 2.0)];
            (c.w, c.h, c.d) = (v[2], v[3], v[4]);
        }
        fitting_rows(ui, &format!("{id} {n}"), &mut c.flip);
    }
    ui.label(RichText::new("左から：左端からの距離、下端からの高さ、幅、高さ、奥行き（左右は、あけた面から見た向き）").small().color(MUTED));
    if let Err(e) = crate::carve::pierced(m, cuts) {
        ui.label(RichText::new(format!("この開口は計算できないので、切る前の形を表示しています（{e}）")).color(RED));
    }
    if let Some(n) = remove {
        cuts.remove(n);
    }
}

const ARC_HINT: &str = "円弧の通過点をクリック、または矢高を入力して Enter";
const ROOFS: [(RoofKind, &str); 4] = [(RoofKind::Gable, "切妻"), (RoofKind::Shed, "片流れ"), (RoofKind::Hip, "寄棟"), (RoofKind::Vault, "ヴォールト")];

/// 輪郭の描き方を選ぶ欄
fn outline(ui: &mut Ui, shape: &mut Shape, arc: &mut bool) {
    ui.horizontal(|ui| {
        choice(ui, shape, Shape::Rect, "長方形");
        choice(ui, shape, Shape::Polygon, "多角形");
        choice(ui, shape, Shape::Circle, "円（中心→半径）");
    });
    if *shape == Shape::Polygon {
        ui.checkbox(arc, "次の辺を円弧にする");
    }
}
const RAILS: [(u8, &str); 3] = [(0, "縦格子"), (1, "ガラス"), (2, "横桟")];
/// よく使う建具：名前、種類、（幅、高さ、下端の高さ）
const FITTINGS: [(&str, Fill, (f64, f64, f64)); 15] = [
    ("腰窓", Fill::Sliding, (1650.0, 1100.0, 900.0)),
    ("掃き出し窓", Fill::Sliding, (1650.0, 2100.0, 0.0)),
    ("開き窓", Fill::Casement, (600.0, 900.0, 1100.0)),
    ("FIX窓", Fill::Window, (1600.0, 1200.0, 900.0)),
    ("片開きドア", Fill::Door, (800.0, 2000.0, 0.0)),
    ("玄関ドア", Fill::Door, (950.0, 2300.0, 0.0)),
    ("両開きドア", Fill::DoubleDoor, (1600.0, 2100.0, 0.0)),
    ("引き戸", Fill::SlideDoor, (800.0, 2000.0, 0.0)),
    ("ガラスドア", Fill::GlassDoor, (900.0, 2100.0, 0.0)),
    ("シャッター", Fill::Shutter, (2700.0, 2400.0, 0.0)),
    ("すべり出し窓", Fill::Awning, (800.0, 700.0, 1300.0)),
    ("上げ下げ窓", Fill::Hung, (700.0, 1300.0, 800.0)),
    ("折れ戸", Fill::Folding, (3000.0, 2200.0, 0.0)),
    ("ガラリ", Fill::Louver, (600.0, 600.0, 1700.0)),
    ("開口だけ", Fill::Open, (900.0, 2100.0, 0.0)),
];

/// 円弧を矢高（弦からの膨らみ、mm）で編集する
fn curve(ui: &mut Ui, label: &str, bulge: &mut f64, chord: f64, id: Id) {
    let half = (chord / 2.0).max(1.0);
    if let Some(v) = row(ui, label, |ui| field(ui, (label, id), (*bulge * half).round(), " mm", -half..=half)) {
        *bulge = v / half;
    }
}

pub(super) fn label(a: Action) -> &'static str {
    Action::ALL.iter().find(|x| x.0 == a).map_or("", |x| x.1)
}

fn half_width(c: char) -> char {
    match c {
        '！'..='～' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
        '、' => ',',
        '。' => '.',
        'ー' | '−' => '-',
        '×' => '*',
        _ => c,
    }
}

/// 文字の入力欄。入力が終わったときだけ、変わった文字列を返す。
pub(super) fn text_field(ui: &mut Ui, key: impl std::hash::Hash + std::fmt::Debug, value: &str) -> Option<String> {
    let id = ui.scope_id().with(("text", key));
    let mut v = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| value.to_owned());
    let r = line_edit(ui, &mut v, "", 110.0);
    if r.lost_focus() {
        ui.data_mut(|d| d.remove::<String>(id));
        let v = v.trim().to_owned();
        return (!v.is_empty() && v != value).then_some(v);
    }
    if r.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, v));
    }
    None
}

/// 仕上げを選ぶ1行。一覧には、実際の色を添える。
fn finish_row(ui: &mut Ui, key: impl std::hash::Hash + std::fmt::Debug, label: &str, none: &str, value: &mut u8) {
    let name = |i: u8| if i == 0 { none } else { FINISHES.get(i as usize - 1).copied().unwrap_or("") };
    row(ui, label, |ui| {
        ComboBox::from_id_salt(key).selected_text(name(*value)).height(420.0).show_ui(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for i in 0..=FINISHES.len() as u8 {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), egui::Sense::hover());
                    if i > 0 {
                        let c = crate::palette::LOOKS[crate::palette::of_finish(i) as usize].rgb.map(|v| (v * 255.0) as u8);
                        ui.painter().rect_filled(rect, 0.0, egui::Color32::from_rgb(c[0], c[1], c[2]));
                    }
                    ui.selectable_value(value, i, name(i));
                });
            }
        });
    });
}

/// 1行に2つの数値を置くときの幅にする
fn halve(ui: &mut Ui) {
    ui.spacing_mut().interact_size.x = (ui.spacing().interact_size.x - ui.spacing().item_spacing.x) / 2.0;
}

/// 右の欄のいちばん上：道具の名前とキー、または選択した数
fn title(ui: &mut Ui, text: &str, key: &str) {
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        ui.label(strong(text, 17.0));
        ui.label(muted(key));
    });
    ui.add_space(2.0);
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

/// 建具の枠の色とガラスの種類
fn fitting_rows(ui: &mut Ui, key: &str, flip: &mut u8) {
    let (mut frame, mut glass) = fitting_look(*flip);
    row(ui, "枠とガラス", |ui| {
        halve(ui);
        let w = ui.spacing().interact_size.x;
        for (k, v, list) in [("frame", &mut frame, &FRAMES[..]), ("glass", &mut glass, &GLASSES[..])] {
            ComboBox::from_id_salt((k, key)).selected_text(list[*v]).width(w).show_ui(ui, |ui| {
                for (i, n) in list.iter().enumerate() {
                    ui.selectable_value(v, i, *n);
                }
            });
        }
    });
    *flip = set_fitting_look(*flip, frame, glass);
}
