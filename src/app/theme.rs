//! 見た目の決まりと、画面の部品。
//!
//! 囲みと角丸を使わず、罫線と文字の位置揃えで区切る。色の役割は3つに絞る。
//! 墨：文字と、選んでいる道具。赤：選んだ部材と、描いている途中の線。青：吸着の案内。

use super::Tool;
use egui::{DragValue, 
    Align, Align2, Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Painter, Pos2, Rect, Response, RichText, Sense, Shape, Stroke,
    TextStyle, Ui, Vec2, pos2, vec2,
};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

pub const INK: Color32 = Color32::from_gray(26);
pub const MUTED: Color32 = Color32::from_gray(112);
pub const LINE: Color32 = Color32::from_gray(214);
pub const FAINT: Color32 = Color32::from_gray(234);
pub const HOVER: Color32 = Color32::from_gray(238);
pub const CANVAS: Color32 = Color32::from_gray(236);
pub const RED: Color32 = Color32::from_rgb(208, 44, 28);
pub const BLUE: Color32 = Color32::from_rgb(0, 98, 158);

const TEXT: f32 = 12.5;

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

/// OSに入っている日本語フォントを使う。太さは W3 か W6 のように指定する。
/// 約10MBあるので、読み込まずにファイルをそのまま割り当て、使う部分だけをメモリに置く。
fn system_font(weight: &str, others: &[&str]) -> Option<&'static [u8]> {
    let end = format!("{weight}.ttc");
    let mut files: Vec<PathBuf> = std::fs::read_dir("/System/Library/Fonts")
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('ヒ') && n.to_string_lossy().ends_with(&end)))
        .collect();
    files.extend(others.iter().map(PathBuf::from));
    files.into_iter().find_map(|f| {
        let file = std::fs::File::open(f).ok()?;
        // OSのフォントは、動作中に書き換えられることがない
        let map = unsafe { memmap2::Mmap::map(&file) }.ok()?;
        Some(&**Box::leak(Box::new(map)))
    })
}

pub fn japanese_font() -> Option<&'static [u8]> {
    static FONT: OnceLock<Option<&'static [u8]>> = OnceLock::new();
    *FONT.get_or_init(|| system_font("W3", &["C:/Windows/Fonts/YuGothM.ttc", "C:/Windows/Fonts/meiryo.ttc", "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc"]))
}

fn bold_font() -> Option<&'static [u8]> {
    static FONT: OnceLock<Option<&'static [u8]>> = OnceLock::new();
    *FONT.get_or_init(|| system_font("W6", &["C:/Windows/Fonts/YuGothB.ttc", "C:/Windows/Fonts/meiryob.ttc", "/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc"]))
}

/// 書体、色、余白、線の太さなど、画面全体の見た目を egui に設定する
pub fn style(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    let strong = FontFamily::Name("bold".into());
    let rest = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    fonts.families.insert(strong.clone(), rest);
    let normal = [FontFamily::Proportional, FontFamily::Monospace];
    for (name, data, families) in [("jp", japanese_font(), &normal[..]), ("jp bold", bold_font().or(japanese_font()), &[strong][..])] {
        let Some(data) = data else { continue };
        fonts.font_data.insert(name.into(), Arc::new(FontData::from_static(data).tweak(egui::FontTweak { y_offset_factor: 0.11, ..Default::default() })));
        for f in families {
            fonts.families.entry(f.clone()).or_default().insert(0, name.into());
        }
    }
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Light);
    ctx.all_styles_mut(|s| {
        for (k, size) in [(TextStyle::Body, TEXT), (TextStyle::Button, TEXT), (TextStyle::Monospace, 12.0), (TextStyle::Small, 10.5), (TextStyle::Heading, 16.0)] {
            s.text_styles.insert(k, FontId::proportional(size));
        }
        s.spacing.item_spacing = vec2(8.0, 4.0);
        s.spacing.button_padding = vec2(5.0, 3.0);
        s.spacing.interact_size = vec2(40.0, 20.0);
        s.spacing.icon_width = 13.0;
        s.spacing.icon_width_inner = 7.0;
        s.spacing.menu_margin = egui::Margin::symmetric(6, 8);
        s.spacing.window_margin = egui::Margin::symmetric(18, 14);
        s.spacing.scroll.bar_width = 6.0;
        s.interaction.selectable_labels = false;
        let v = &mut s.visuals;
        v.panel_fill = Color32::WHITE;
        v.window_fill = Color32::WHITE;
        v.window_stroke = Stroke::new(1.0, Color32::from_gray(150));
        v.window_corner_radius = CornerRadius::ZERO;
        v.menu_corner_radius = CornerRadius::ZERO;
        v.window_shadow = egui::Shadow { offset: [0, 6], blur: 22, spread: 0, color: Color32::from_black_alpha(38) };
        v.popup_shadow = egui::Shadow { offset: [0, 4], blur: 12, spread: 0, color: Color32::from_black_alpha(30) };
        v.extreme_bg_color = Color32::from_gray(244);
        v.faint_bg_color = Color32::from_gray(248);
        v.selection.bg_fill = INK;
        v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
        v.slider_trailing_fill = true;
        v.handle_shape = egui::style::HandleShape::Rect { aspect_ratio: 0.45 };
        let w = &mut v.widgets;
        for (state, fill, text) in [
            (&mut w.noninteractive, Color32::TRANSPARENT, INK),
            (&mut w.inactive, Color32::TRANSPARENT, INK),
            (&mut w.hovered, HOVER, INK),
            (&mut w.active, Color32::from_gray(222), INK),
            (&mut w.open, Color32::WHITE, INK),
        ] {
            state.weak_bg_fill = fill;
            state.bg_stroke = Stroke::NONE;
            state.corner_radius = CornerRadius::ZERO;
            state.expansion = 0.0;
            state.fg_stroke = Stroke::new(1.0, text);
        }
        w.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
        // チェック欄とつまみの色
        w.inactive.bg_fill = Color32::from_gray(222);
        w.hovered.bg_fill = Color32::from_gray(206);
        w.active.bg_fill = Color32::from_gray(190);
    });
    // 拡大・縮小はUIではなく図面に対して行う
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
}

// ---- 部品 ----

pub fn strong(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).font(bold(size)).color(INK)
}

pub fn muted(text: impl Into<String>) -> RichText {
    RichText::new(text).small().color(MUTED)
}

/// 見出しと、その下の罫線
pub fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(12.0);
    let r = ui.label(strong(text, TEXT));
    ui.painter().hline(ui.max_rect().x_range(), r.rect.bottom() + 3.0, Stroke::new(1.0, INK));
    ui.add_space(3.0);
}

/// 項目名と値の1行。下に細い罫線を引く。
pub fn row<R>(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    const LABEL: f32 = 88.0;
    let size = vec2(ui.available_width(), 24.0);
    let r = ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_size(size);
        ui.allocate_ui_with_layout(vec2(LABEL, 22.0), egui::Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_size(vec2(LABEL, 22.0));
            ui.label(RichText::new(label).color(MUTED));
        });
        let rest = (ui.max_rect().right() - ui.cursor().left()).max(60.0);
        ui.spacing_mut().interact_size.x = rest;
        ui.spacing_mut().combo_width = rest;
        add(ui)
    });
    ui.painter().hline(ui.max_rect().x_range(), r.response.rect.bottom() + 2.0, Stroke::new(1.0, FAINT));
    r.inner
}

/// 数値を右に寄せて置く。欄のどこでも押せるよう、左の余白も欄に含める。幅は spacing.interact_size.x で決まる。
pub fn right(ui: &mut Ui, value: egui::DragValue<'_>) -> Response {
    let w = ui.spacing().interact_size.x;
    ui.allocate_ui_with_layout(vec2(w, 22.0), egui::Layout::right_to_left(Align::Center), |ui| ui.add(value.prefix(egui::Atom::grow()))).inner
}

/// 文字の入力欄。下線だけを引く。
pub fn line_edit(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> Response {
    let r = ui.add(egui::TextEdit::singleline(text).hint_text(hint).desired_width(width).frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(2, 3))));
    let color = if r.has_focus() { INK } else if r.hovered() { MUTED } else { LINE };
    ui.painter().hline(r.rect.x_range(), r.rect.bottom(), Stroke::new(1.0, color));
    r
}

/// 並んだ選択肢の1つ。選んでいるものは墨の文字と下線、ほかは灰色の文字。
pub fn option(ui: &mut Ui, on: bool, text: &str) -> Response {
    let font = if on { bold(TEXT) } else { FontId::proportional(TEXT) };
    let g = ui.painter().layout_no_wrap(text.into(), font, Color32::PLACEHOLDER);
    // 太さで幅が変わって、隣の文字が動くのを防ぐ
    let wide = ui.painter().layout_no_wrap(text.into(), bold(TEXT), Color32::PLACEHOLDER).size().x;
    let (rect, r) = ui.allocate_exact_size(vec2(wide + 4.0, 22.0), Sense::click());
    let color = if on || r.hovered() { INK } else { MUTED };
    ui.painter().galley(rect.left_center() + vec2(2.0, -g.size().y / 2.0), g, color);
    if on {
        ui.painter().hline(rect.shrink2(vec2(2.0, 0.0)).x_range(), rect.bottom() - 1.0, Stroke::new(1.5, INK));
    }
    r
}

pub fn choice<T: PartialEq>(ui: &mut Ui, value: &mut T, this: T, text: &str) -> Response {
    let mut r = option(ui, *value == this, text);
    if r.clicked() && *value != this {
        *value = this;
        r.mark_changed();
    }
    r
}

/// 操作を実行する文字。下線で、押せることを示す。
pub fn act(text: impl Into<String>) -> impl egui::Widget {
    let text = text.into();
    move |ui: &mut Ui| {
        let g = ui.painter().layout_no_wrap(text, FontId::proportional(TEXT), Color32::PLACEHOLDER);
        let (rect, r) = ui.allocate_exact_size(g.size() + vec2(2.0, 6.0), Sense::click());
        let color = if r.is_pointer_button_down_on() { RED } else { INK };
        ui.painter().galley(rect.min + vec2(1.0, 3.0), g, color);
        ui.painter().hline(rect.x_range(), rect.bottom() - 2.0, Stroke::new(1.0, if r.hovered() { INK } else { Color32::from_gray(165) }));
        r
    }
}

/// その画面の主な操作。墨で塗る。
pub fn main_act(text: impl Into<String>) -> impl egui::Widget {
    let text = text.into();
    move |ui: &mut Ui| {
        let g = ui.painter().layout_no_wrap(text, bold(TEXT), Color32::WHITE);
        let (rect, r) = ui.allocate_exact_size(g.size() + vec2(26.0, 13.0), Sense::click());
        ui.painter().rect_filled(rect, 0.0, if r.hovered() { Color32::from_gray(66) } else { INK });
        ui.painter().galley(rect.center() - g.size() / 2.0, g, Color32::WHITE);
        r
    }
}

/// 一覧の1行。左に名前、右に補足。
pub fn item(ui: &mut Ui, on: bool, left: &str, right: &str) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 21.0), Sense::click());
    if !ui.is_rect_visible(rect) {
        return r;
    }
    let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    if on || r.hovered() {
        p.rect_filled(rect, 0.0, if on { INK } else { HOVER });
    }
    let (a, b) = if on { (Color32::WHITE, Color32::from_gray(190)) } else { (INK, MUTED) };
    let g = p.layout_no_wrap(right.into(), FontId::proportional(11.0), b);
    let edge = rect.right() - 5.0 - g.size().x;
    p.galley(pos2(edge, rect.center().y - g.size().y / 2.0), g, b);
    // 名前が長いときは、補足の手前で切る
    let name = p.with_clip_rect(p.clip_rect().intersect(Rect::everything_left_of(edge - 4.0)));
    name.text(rect.left_center() + vec2(5.0, 0.0), Align2::LEFT_CENTER, left, FontId::proportional(TEXT), a);
    if !on {
        ui.painter().hline(rect.x_range(), rect.bottom() + 2.0, Stroke::new(1.0, FAINT));
    }
    r
}

/// 上端のタブ
pub fn tab(ui: &mut Ui, on: bool, text: &str) -> Response {
    let font = if on { bold(13.5) } else { FontId::proportional(13.5) };
    let g = ui.painter().layout_no_wrap(text.into(), font, Color32::PLACEHOLDER);
    let wide = ui.painter().layout_no_wrap(text.into(), bold(13.5), Color32::PLACEHOLDER).size().x;
    let (rect, r) = ui.allocate_exact_size(vec2(wide + 24.0, ui.max_rect().height()), Sense::click());
    let color = if on || r.hovered() { INK } else { MUTED };
    ui.painter().galley(rect.center() - g.size() / 2.0, g, color);
    if on {
        ui.painter().rect_filled(Rect::from_min_max(pos2(rect.left() + 10.0, rect.bottom() - 3.0), pos2(rect.right() - 10.0, rect.bottom())), 0.0, INK);
    }
    r
}

pub const TILE: Vec2 = vec2(54.0, 47.0);

/// 道具のタイル：記号、名前、キー
pub fn tile(ui: &mut Ui, on: bool, tool: Tool, name: &str, key: &str) -> Response {
    let (rect, r) = ui.allocate_exact_size(TILE, Sense::click());
    let p = ui.painter();
    if on || r.hovered() {
        p.rect_filled(rect, 0.0, if on { INK } else { HOVER });
    }
    let (ink, sub) = if on { (Color32::WHITE, Color32::from_gray(170)) } else { (INK, Color32::from_gray(150)) };
    let back = if on { INK } else if r.hovered() { HOVER } else { Color32::WHITE };
    icon(p, Rect::from_center_size(pos2(rect.center().x, rect.top() + 18.0), Vec2::splat(24.0)), tool, ink, back);
    p.text(pos2(rect.center().x, rect.bottom() - 9.0), Align2::CENTER_CENTER, name, FontId::proportional(10.5), ink);
    p.text(rect.right_top() + vec2(-4.0, 3.0), Align2::RIGHT_TOP, key, FontId::proportional(8.0), sub);
    r
}

/// 表。見出しは上に固定し、見える行だけを描く。数だけの欄は右に寄せる。
pub fn table(ui: &mut Ui, head: &[&str], widths: &[f64], rows: &[Vec<String>]) {
    const H: f32 = 23.0;
    let total: f64 = widths.iter().sum::<f64>().max(1e-9);
    let numeric = |s: &str| s.chars().next().is_some_and(|c| c.is_ascii_digit() || c == '-') && s.chars().all(|c| c.is_ascii_digit() || ".,-+ ".contains(c));
    // 見出しの寄せ方を、下の欄の多くに合わせる
    let nums: Vec<bool> = (0..head.len()).map(|c| {
        let cells = || rows.iter().take(40).filter_map(|r| r.get(c)).filter(|s| !s.is_empty());
        cells().count() > 0 && cells().filter(|s| numeric(s)).count() * 2 > cells().count()
    }).collect();
    egui::ScrollArea::horizontal().auto_shrink(false).show(ui, |ui| {
        let width = ui.available_width().clamp(720.0, 1100.0);
        let line = |ui: &mut Ui, cells: &mut dyn Iterator<Item = &str>, top: bool| {
            let (rect, _) = ui.allocate_exact_size(vec2(width, H), Sense::hover());
            let mut x = rect.left();
            for (c, text) in cells.enumerate() {
                let w = (widths.get(c).copied().unwrap_or(1.0) / total) as f32 * width;
                let cell = Rect::from_min_size(pos2(x, rect.top()), vec2(w, H)).shrink2(vec2(6.0, 0.0));
                let p = ui.painter().with_clip_rect(cell.intersect(ui.clip_rect()));
                let (at, align) = if nums.get(c).copied().unwrap_or(false) { (cell.right_center(), Align2::RIGHT_CENTER) } else { (cell.left_center(), Align2::LEFT_CENTER) };
                p.text(at, align, text, if top { bold(11.5) } else { FontId::proportional(TEXT) }, INK);
                x += w;
            }
            ui.painter().hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, if top { INK } else { FAINT }));
        };
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            line(ui, &mut head.iter().copied(), true);
            egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, H, rows.len(), |ui, range| {
                for r in &rows[range] {
                    line(ui, &mut r.iter().map(String::as_str), false);
                }
            });
        });
    });
}

// ---- 道具の記号 ----

/// 24×24 の枠の中の図形
enum Mark {
    /// 折れ線
    Line(&'static [[f32; 2]]),
    /// 細い線（補助の線）
    Thin(&'static [[f32; 2]]),
    Dash([f32; 2], [f32; 2]),
    /// 閉じた輪郭
    Ring(&'static [[f32; 2]]),
    /// 塗りつぶし（凸の多角形）
    Fill(&'static [[f32; 2]]),
    /// 地の色で塗った輪郭。後ろの線を隠す。
    Over(&'static [[f32; 2]]),
    /// 円弧：中心、半径、始まりと終わりの角度（度、右が0で下回り）
    Arc([f32; 2], f32, f32, f32),
}

/// 図面での描き方（平面・断面・立面）をもとにした記号
fn marks(t: Tool) -> &'static [Mark] {
    use Mark::*;
    match t {
        Tool::Select => &[Ring(&[[7.0, 3.0], [7.0, 19.0], [11.0, 15.2], [13.8, 21.0], [16.4, 19.8], [13.7, 14.2], [19.0, 13.8]])],
        // 平面：通り芯の交点に立つ柱
        Tool::Column => &[Dash([12.0, 1.5], [12.0, 22.5]), Dash([1.5, 12.0], [22.5, 12.0]), Fill(&[[7.5, 7.5], [16.5, 7.5], [16.5, 16.5], [7.5, 16.5]])],
        // 平面：柱の間に架かる梁
        Tool::Beam => &[
            Fill(&[[1.5, 8.5], [6.5, 8.5], [6.5, 15.5], [1.5, 15.5]]), Fill(&[[17.5, 8.5], [22.5, 8.5], [22.5, 15.5], [17.5, 15.5]]),
            Line(&[[6.5, 9.8], [17.5, 9.8]]), Line(&[[6.5, 14.2], [17.5, 14.2]]), Dash([6.5, 12.0], [17.5, 12.0]),
        ],
        // 立面：軸組の中の筋かい
        Tool::Slant => &[Thin(&[[3.0, 21.5], [3.0, 3.0], [21.0, 3.0], [21.0, 21.5]]), Thin(&[[1.5, 21.5], [22.5, 21.5]]), Line(&[[3.0, 18.5], [18.0, 3.0]]), Line(&[[6.0, 21.5], [21.0, 6.0]])],
        // 平面：切断した壁
        Tool::Wall => &[
            Ring(&[[1.5, 8.0], [22.5, 8.0], [22.5, 16.0], [1.5, 16.0]]),
            Thin(&[[3.0, 16.0], [11.0, 8.0]]), Thin(&[[8.0, 16.0], [16.0, 8.0]]), Thin(&[[13.0, 16.0], [21.0, 8.0]]),
        ],
        // 斜めから見た床版
        Tool::Slab => &[Ring(&[[12.0, 5.0], [22.5, 10.5], [12.0, 16.0], [1.5, 10.5]]), Line(&[[1.5, 10.5], [1.5, 14.0], [12.0, 19.5], [22.5, 14.0], [22.5, 10.5]]), Line(&[[12.0, 16.0], [12.0, 19.5]])],
        // 断面：地面の下の基礎
        Tool::Footing => &[Ring(&[[9.0, 2.0], [15.0, 2.0], [15.0, 14.0], [21.5, 14.0], [21.5, 20.5], [2.5, 20.5], [2.5, 14.0], [9.0, 14.0]]), Thin(&[[1.0, 8.0], [9.0, 8.0]]), Thin(&[[15.0, 8.0], [23.0, 8.0]])],
        // 平面：踏面の線と上る向き
        Tool::Stair => &[
            Ring(&[[1.5, 5.5], [22.5, 5.5], [22.5, 18.5], [1.5, 18.5]]),
            Thin(&[[5.7, 5.5], [5.7, 18.5]]), Thin(&[[9.9, 5.5], [9.9, 18.5]]), Thin(&[[14.1, 5.5], [14.1, 18.5]]), Thin(&[[18.3, 5.5], [18.3, 18.5]]),
            Line(&[[3.5, 12.0], [20.5, 12.0]]), Line(&[[17.0, 9.2], [20.5, 12.0], [17.0, 14.8]]),
        ],
        // 平面：片開き戸
        Tool::Opening => &[
            Fill(&[[1.0, 17.0], [5.0, 17.0], [5.0, 21.0], [1.0, 21.0]]), Fill(&[[19.0, 17.0], [23.0, 17.0], [23.0, 21.0], [19.0, 21.0]]),
            Line(&[[5.0, 19.0], [5.0, 5.0]]), Arc([5.0, 19.0], 14.0, -90.0, 0.0),
        ],
        // 平面：等しい間隔に並ぶ部材
        Tool::Spread => &[
            Thin(&[[1.5, 4.0], [22.5, 4.0]]), Thin(&[[1.5, 20.0], [22.5, 20.0]]),
            Line(&[[4.0, 4.0], [4.0, 20.0]]), Line(&[[9.3, 4.0], [9.3, 20.0]]), Line(&[[14.7, 4.0], [14.7, 20.0]]), Line(&[[20.0, 4.0], [20.0, 20.0]]),
        ],
        // 断面：和小屋
        Tool::Roof => &[
            Line(&[[1.0, 15.5], [12.0, 4.5], [23.0, 15.5]]), Line(&[[3.5, 17.0], [20.5, 17.0]]), Line(&[[12.0, 4.5], [12.0, 17.0]]),
            Thin(&[[7.5, 9.5], [7.5, 17.0]]), Thin(&[[16.5, 9.5], [16.5, 17.0]]), Thin(&[[5.0, 17.0], [5.0, 21.5]]), Thin(&[[19.0, 17.0], [19.0, 21.5]]),
        ],
        Tool::Move => &[
            Line(&[[12.0, 2.0], [12.0, 22.0]]), Line(&[[2.0, 12.0], [22.0, 12.0]]),
            Line(&[[9.2, 4.8], [12.0, 2.0], [14.8, 4.8]]), Line(&[[9.2, 19.2], [12.0, 22.0], [14.8, 19.2]]),
            Line(&[[4.8, 9.2], [2.0, 12.0], [4.8, 14.8]]), Line(&[[19.2, 9.2], [22.0, 12.0], [19.2, 14.8]]),
        ],
        Tool::Copy => &[Ring(&[[2.5, 2.5], [15.0, 2.5], [15.0, 15.0], [2.5, 15.0]]), Over(&[[9.0, 9.0], [21.5, 9.0], [21.5, 21.5], [9.0, 21.5]])],
        // 立面：方立と無目
        Tool::Curtain => &[
            Ring(&[[3.0, 2.0], [21.0, 2.0], [21.0, 22.0], [3.0, 22.0]]),
            Thin(&[[9.0, 2.0], [9.0, 22.0]]), Thin(&[[15.0, 2.0], [15.0, 22.0]]), Thin(&[[3.0, 7.0], [21.0, 7.0]]), Thin(&[[3.0, 17.0], [21.0, 17.0]]),
        ],
        Tool::Dim => &[
            Thin(&[[3.5, 5.0], [3.5, 19.0]]), Thin(&[[20.5, 5.0], [20.5, 19.0]]), Line(&[[1.0, 14.0], [23.0, 14.0]]),
            Line(&[[1.5, 16.0], [5.5, 12.0]]), Line(&[[18.5, 16.0], [22.5, 12.0]]), Thin(&[[9.0, 9.5], [15.0, 9.5]]),
        ],
        // 平面：椅子
        Tool::Object => &[Ring(&[[6.0, 8.0], [18.0, 8.0], [18.0, 20.5], [6.0, 20.5]]), Ring(&[[5.0, 3.5], [19.0, 3.5], [19.0, 7.0], [5.0, 7.0]]), Line(&[[3.0, 9.5], [3.0, 17.5]]), Line(&[[21.0, 9.5], [21.0, 17.5]])],
        // 立面：縦格子の手すり
        Tool::Railing => &[
            Line(&[[1.0, 5.0], [23.0, 5.0]]), Line(&[[1.0, 20.0], [23.0, 20.0]]), Line(&[[3.0, 5.0], [3.0, 20.0]]), Line(&[[21.0, 5.0], [21.0, 20.0]]),
            Thin(&[[6.6, 5.0], [6.6, 17.5]]), Thin(&[[10.2, 5.0], [10.2, 17.5]]), Thin(&[[13.8, 5.0], [13.8, 17.5]]), Thin(&[[17.4, 5.0], [17.4, 17.5]]), Thin(&[[3.0, 17.5], [21.0, 17.5]]),
        ],
        // 平面：部屋の輪郭と、名前・面積の文字
        Tool::Room => &[Ring(&[[2.5, 3.0], [21.5, 3.0], [21.5, 21.0], [10.0, 21.0], [10.0, 15.5], [2.5, 15.5]]), Line(&[[8.0, 7.8], [16.0, 7.8]]), Thin(&[[9.5, 11.2], [14.5, 11.2]])],
        // 平面：吹き抜けの記号
        Tool::Void => &[
            Ring(&[[1.5, 3.0], [22.5, 3.0], [22.5, 21.0], [1.5, 21.0]]), Ring(&[[6.0, 7.0], [18.0, 7.0], [18.0, 17.0], [6.0, 17.0]]),
            Thin(&[[6.0, 7.0], [18.0, 17.0]]), Thin(&[[18.0, 7.0], [6.0, 17.0]]),
        ],
        Tool::Trim => &[Line(&[[16.0, 2.0], [16.0, 22.0]]), Line(&[[2.0, 7.5], [16.0, 7.5]]), Dash([16.0, 7.5], [23.0, 7.5]), Line(&[[2.0, 16.5], [8.5, 16.5]]), Dash([8.5, 16.5], [16.0, 16.5])],
        // 中心のまわりに回した長方形
        Tool::Turn => &[
            Ring(&[[2.5, 12.0], [11.0, 12.0], [11.0, 21.5], [2.5, 21.5]]), Thin(&[[12.8, 12.0], [16.6, 4.4], [22.5, 7.4], [18.7, 15.0], [12.8, 12.0]]),
            Arc([11.0, 12.0], 8.5, 180.0, 262.0), Line(&[[7.4, 6.2], [10.0, 3.4], [6.6, 1.6]]),
        ],
        // 軸で折り返した三角形
        Tool::Mirror => &[Dash([12.0, 1.5], [12.0, 22.5]), Ring(&[[9.0, 5.0], [9.0, 19.0], [1.5, 19.0]]), Thin(&[[15.0, 5.0], [15.0, 19.0], [22.5, 19.0], [15.0, 5.0]])],
        Tool::Parallel => &[Line(&[[2.0, 14.0], [14.0, 2.0]]), Line(&[[10.0, 22.0], [22.0, 10.0]]), Thin(&[[8.8, 8.8], [15.0, 15.0]]), Thin(&[[11.4, 15.0], [15.0, 15.0], [15.0, 11.4]])],
        Tool::Split => &[Line(&[[1.5, 12.0], [9.0, 12.0]]), Line(&[[15.0, 12.0], [22.5, 12.0]]), Line(&[[7.0, 18.5], [11.0, 5.5]]), Line(&[[13.0, 18.5], [17.0, 5.5]])],
        Tool::Underlay => &[
            Ring(&[[4.0, 2.0], [15.0, 2.0], [20.0, 7.0], [20.0, 22.0], [4.0, 22.0]]), Line(&[[15.0, 2.0], [15.0, 7.0], [20.0, 7.0]]),
            Thin(&[[7.5, 11.0], [16.5, 11.0], [16.5, 18.5], [7.5, 18.5], [7.5, 11.0]]), Thin(&[[12.0, 11.0], [12.0, 15.0]]),
        ],
    }
}

/// 道具の記号を描く。形は marks が、24×24 のます目で決める。
fn icon(p: &Painter, rect: Rect, t: Tool, ink: Color32, back: Color32) {
    let k = rect.width() / 24.0;
    let at = |q: [f32; 2]| rect.min + vec2(q[0], q[1]) * k;
    let all = |v: &[[f32; 2]]| v.iter().map(|q| at(*q)).collect::<Vec<Pos2>>();
    let pen = Stroke::new(1.2, ink);
    let thin = Stroke::new(0.8, ink.gamma_multiply(0.75));
    for m in marks(t) {
        match m {
            Mark::Line(v) => drop(p.add(Shape::line(all(v), pen))),
            Mark::Thin(v) => drop(p.add(Shape::line(all(v), thin))),
            Mark::Dash(a, b) => drop(p.extend(Shape::dashed_line(&[at(*a), at(*b)], thin, 2.4, 1.6))),
            Mark::Ring(v) => drop(p.add(Shape::closed_line(all(v), pen))),
            Mark::Fill(v) => drop(p.add(Shape::convex_polygon(all(v), ink, Stroke::NONE))),
            Mark::Over(v) => drop(p.add(Shape::convex_polygon(all(v), back, pen))),
            Mark::Arc(c, r, a, b) => {
                let v = (0..=16).map(|i| (a + (b - a) * i as f32 / 16.0).to_radians()).map(|t| at([c[0] + r * t.cos(), c[1] + r * t.sin()])).collect();
                p.add(Shape::line(v, thin));
            }
        }
    }
}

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
    let r = right(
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
