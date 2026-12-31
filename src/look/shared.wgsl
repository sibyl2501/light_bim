
// ---- 画面用（shader.wgsl）とレンダリング用（trace.wgsl）で共通 ----
// この前に、palette.rs の shared() が、MAT_ 素材、PAT_ 模様、ROLE_ 分類の番号を書き出す。

// 素材の表の1行（palette.rs の Row と同じ並び）
struct Look { rgb: vec3f, rough: f32, metal: f32, pattern: u32, joint: vec2f, inner: u32, relief: f32, glass: u32, base: u32, normal: u32, gloss: u32, cut: f32, pad: u32 }

// 形状の中で使う素材の番号から、表の行を求める（palette.rs の of_material と同じ式）
fn row_of(mat: u32) -> u32 {
    // 128 以降は取り込んだ材料で、番号がそのまま行になる
    return select(select(select(36u + mat, 20u + mat, mat < 4u), select(64u + mat, 65u + mat, mat >= 41u), mat >= 28u), mat, mat >= 128u);
}

const PI = 3.14159265;

// 人の目が感じる明るさ。緑を強く、青を弱く数える。
fn luminance(c: vec3f) -> f32 { return dot(c, vec3f(0.2126, 0.7152, 0.0722)); }

// 位置から決まる 0〜1 の値。同じ位置なら、いつも同じ値になる。
fn hash(p: vec3f) -> f32 {
    var q = fract(p * vec3f(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yxz + 33.33);
    return fract((q.x + q.y) * q.z);
}

// なめらかに変わる 0〜1 のむら（値ノイズ）。1m ごとの格子の値をつなぐ。
fn noise_at(p: vec3f) -> f32 {
    let i = floor(p);
    let f = fract(p);
    // 格子の点で変化が止まるように、重みを滑らかな曲線にする。そのまま使うと、格子の境に折れ目が見える。
    let u = f * f * (3.0 - 2.0 * f);
    let a = mix(mix(hash(i), hash(i + vec3f(1.0, 0.0, 0.0)), u.x), mix(hash(i + vec3f(0.0, 1.0, 0.0)), hash(i + vec3f(1.0, 1.0, 0.0)), u.x), u.y);
    let b = mix(mix(hash(i + vec3f(0.0, 0.0, 1.0)), hash(i + vec3f(1.0, 0.0, 1.0)), u.x), mix(hash(i + vec3f(0.0, 1.0, 1.0)), hash(i + vec3f(1.0)), u.x), u.y);
    return mix(a, b, u.z);
}

// 四元数 q で向きを変える。unturn は逆向き。
fn turn(q: vec4f, v: vec3f) -> vec3f {
    let t = cross(q.xyz, v) + q.w * v;
    return v + 2.0 * cross(q.xyz, t);
}

fn unturn(q: vec4f, v: vec3f) -> vec3f { return turn(vec4f(-q.xyz, q.w), v); }

// 面の上の2方向の位置。傾いた屋根では、軒に平行な向きと、登る向きにする。
fn on_face(p: vec3f, n: vec3f) -> vec2f {
    let a = abs(n);
    if a.z > 0.45 {
        if length(n.xy) < 0.02 { return p.xy; }
        let g = normalize(n.xy) * sign(n.z);
        return vec2f(dot(p.xy, vec2f(-g.y, g.x)), -dot(p.xy, g) / a.z);
    }
    return select(p.xz, p.yz, a.x > a.y);
}
