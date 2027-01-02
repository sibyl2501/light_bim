//! 作図面の色と書体。色の役割は、赤（選んだ部材と、描いている途中の線）と、青（吸着の案内）の2つに絞り、ほかは灰色にする。

use crate::text::japanese_font;
use egui::{Color32, Context, FontData, FontDefinitions, FontFamily};
use std::sync::Arc;

/// 図面の用紙とレンダリングの画像の、周りの色（明るい外観のとき）
pub const CANVAS: Color32 = Color32::from_gray(236);
pub const RED: Color32 = Color32::from_rgb(208, 44, 28);
pub const BLUE: Color32 = Color32::from_rgb(0, 98, 158);

/// 作図面を暗い背景にしているか。Swift の画面が、macOS の外観に合わせて切り替える。
static DARK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn dark() -> bool {
    DARK.load(std::sync::atomic::Ordering::Relaxed)
}
pub fn set_dark(on: bool) {
    DARK.store(on, std::sync::atomic::Ordering::Relaxed);
}
/// 明るい背景と暗い背景で使い分ける色
pub fn pick(light: Color32, dim: Color32) -> Color32 {
    if dark() { dim } else { light }
}
/// 作図面に重ねる線と文字の灰色。暗い背景では明暗を入れ替える。
pub fn gray(n: u8) -> Color32 {
    pick(Color32::from_gray(n), Color32::from_gray((240.0 - 0.77 * n as f32) as u8))
}
/// 文字の下に敷く、少し透ける背景の色
pub fn veil(alpha: u8) -> Color32 {
    pick(Color32::from_white_alpha(alpha), Color32::from_rgba_unmultiplied(30, 32, 36, alpha))
}
/// 描いている部材や、動かした先を示す色
pub fn accent() -> Color32 {
    pick(RED, Color32::from_rgb(255, 112, 88))
}
/// 吸着と補助線の色
pub fn guide() -> Color32 {
    pick(BLUE, Color32::from_rgb(92, 186, 245))
}

/// 作図面の文字に使う日本語の書体を egui に設定する。設定の欄は Swift が表示するので、部品の見た目は決めない。
pub fn style(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    if let Some(data) = japanese_font() {
        fonts.font_data.insert("jp".into(), Arc::new(FontData::from_static(data).tweak(egui::FontTweak { y_offset_factor: 0.11, ..Default::default() })));
        fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "jp".into());
    }
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Light);
    // 拡大・縮小はUIではなく図面に対して行う
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
}
