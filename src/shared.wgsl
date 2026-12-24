
// ---- 画面用（shader.wgsl）とレンダリング用（trace.wgsl）で共通 ----
// この前に、palette.rs の shared() が、MAT_ 素材、PAT_ 模様、ROLE_ 分類の番号を書き出す。

// 素材の表の1行（palette.rs の Row と同じ並び）
struct Look { rgb: vec3f, rough: f32, metal: f32, pattern: u32, joint: vec2f, inner: u32, relief: f32, pad: vec2u }

// 形状の中で使う素材の番号から、表の行を求める（palette.rs の of_material と同じ式）
fn row_of(mat: u32) -> u32 {
    return select(select(36u + mat, 20u + mat, mat < 4u), 64u + mat, mat >= 28u);
}
