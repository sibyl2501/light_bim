
// ---- 画面用（shader.wgsl）とレンダリング用（trace.wgsl）で共通 ----
// この前に、palette.rs の shared() が、MAT_ 素材、PAT_ 模様、ROLE_ 分類の番号を書き出す。

// 素材の表の1行（palette.rs の Row と同じ並び）
struct Look { rgb: vec3f, rough: f32, metal: f32, pattern: u32, joint: vec2f, inner: u32, relief: f32, glass: u32, base: u32, normal: u32, gloss: u32, cut: f32, pad: u32 }

// 形状の中で使う素材の番号から、表の行を求める（palette.rs の of_material と同じ式）
fn row_of(mat: u32) -> u32 {
    // 128 以降は取り込んだ材料で、番号がそのまま行になる
    return select(select(select(36u + mat, 20u + mat, mat < 4u), select(64u + mat, 65u + mat, mat >= 41u), mat >= 28u), mat, mat >= 128u);
}
