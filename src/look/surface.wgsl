// ---- 素材の色、質感、反射。レンダリング（trace.wgsl）と、動かしている間の3D（real.wgsl）で共通 ----
// 使う側は、次のものを用意する。
//   setup の white、core、ground と、looks（素材の表）
//   half_of(部材) と tag(部材)：部材の寸法の半分と、部材ごとに決まる番号
//   noise(位置) と grid_line(位置, 間隔, 幅)：むらと目地。3Dでは、1画素より細かい模様を消して、ちらつきを防ぐ
//   coarse(位置)：石の並びなどが1画素より細かければ true

// 部材ではないことを表す番号
const BOX = 0xffffffffu;
// 光る面の明るさ。日の当たる面を 1 とした値。
const GLOW = 0.06;

// 想像の建物の窓の明かり。block_face が決める。
var<private> town_light = vec3f(0.0);

struct Surface { rgb: vec3f, rough: f32, metal: f32 }

// 1段ごとに半分ずらした並び：x は段の中の位置、y は段の番号
fn running(uv: vec2f, j: vec2f) -> vec2f {
    let row = floor(uv.y / j.y);
    return vec2f(uv.x + j.x * 0.5 * (row - 2.0 * floor(row / 2.0)), row);
}

// 目地の線の中なら 1、外なら 0 に近い値。joint は目地の間隔、w は目地の幅（m）で、間隔が 0 の向きには目地がない。
fn groove(joint: vec2f, uv: vec2f, w: f32) -> f32 {
    var m = 0.0;
    if joint.x > 0.0 { m = grid_line(uv.x, joint.x, w); }
    if joint.y > 0.0 { m = max(m, grid_line(uv.y, joint.y, w)); }
    return m;
}

// 不規則な石の並び：x は隣の石との境までの距離、y は石ごとの乱数
fn cells(p: vec2f) -> vec2f {
    if coarse(p) { return vec2f(0.4, 0.5); }
    let i = floor(p);
    // 升目ごとに石の中心を1つ置き、周りの9升から、いちばん近い中心と2番目に近い中心までの距離を求める。
    // 境の上では2つの距離が等しいので、その差が、境までの距離の目安になる。
    var near = vec2f(9.0);
    var id = 0.0;
    for (var a = -1; a <= 1; a++) {
        for (var b = -1; b <= 1; b++) {
            let c = i + vec2f(f32(a), f32(b));
            let q = c + 0.15 + 0.7 * vec2f(hash(vec3f(c, 1.0)), hash(vec3f(c, 2.0)));
            let d = distance(p, q);
            if d < near.x { near = vec2f(d, near.x); id = hash(vec3f(c, 3.0)); } else if d < near.y { near.y = d; }
        }
    }
    return vec2f(near.y - near.x, id);
}

// 樹皮：縦に長い割れ目
fn bark(p: vec3f) -> f32 {
    let w = noise(p * vec3f(9.0, 9.0, 4.0)) * 1.5;
    let a = 1.0 - abs(2.0 * noise(vec3f(p.x * 34.0 + w, p.y * 34.0 - w, p.z * 5.5)) - 1.0);
    let b = 1.0 - abs(2.0 * noise(vec3f(p.x * 90.0, p.y * 90.0, p.z * 19.0 + w)) - 1.0);
    return 1.0 - pow(a, 3.0) * 0.75 - pow(b, 3.0) * 0.25;
}

// 芝の色のむら。日なたの乾いた所、よく茂った所、葉ごとの違い。
fn meadow(rgb: vec3f, q: vec2f) -> vec3f {
    let wide = noise(vec3f(q * 0.11, 3.0)) * 0.55 + noise(vec3f(q * 0.47, 7.0)) * 0.45;
    let near = noise(vec3f(q * 7.0, 9.0)) * 0.35 + noise(vec3f(q * 31.0, 2.0)) * 0.30 + noise(vec3f(q * 120.0, 5.0)) * 0.35;
    let dry = smoothstep(0.42, 0.80, wide * 0.55 + near * 0.45);
    let lush = mix(rgb * vec3f(0.55, 0.62, 0.62), rgb * vec3f(1.12, 1.02, 1.05), near);
    return mix(lush, rgb * vec3f(1.75, 1.18, 1.45), dry * 0.55);
}

// 歩く面の汚れ：雨の跡のような大きなむらと、小さな染み
fn worn(q: vec2f) -> f32 {
    let wide = noise(vec3f(q * 0.31, 1.0)) * 0.5 + noise(vec3f(q * 1.3, 5.0)) * 0.3 + noise(vec3f(q * 5.2, 8.0)) * 0.2;
    let spot = smoothstep(0.70, 0.80, noise(vec3f(q * 6.5, 12.0)));
    return (0.76 + 0.44 * wide) * (1.0 - 0.13 * spot);
}

// 木ごとに決まる 0〜1 の値
fn tree_of(item: u32) -> f32 { return hash(vec3f(f32(tag(item) % 509u), 2.0, 7.0)); }

// 紅葉した葉か
fn reddened(l: Look) -> bool { return l.rgb.b <= 0.35 && l.rgb.r > l.rgb.g * 3.0; }

// 葉の色。木ごと（tree）、枝ごと（branch）、葉ごと（g）に少しずつ変える。
fn foliage(l: Look, tree: f32, branch: f32, g: f32) -> vec3f {
    // 花と穂は、色みを変えずに濃淡だけを付ける
    if l.rgb.b > 0.35 { return l.rgb * (0.86 + 0.24 * g); }
    let c = l.rgb * (mix(vec3f(0.62, 0.74, 0.62), vec3f(1.22, 1.12, 0.86), g) * mix(vec3f(0.88, 0.95, 1.0), vec3f(1.12, 1.03, 0.85), tree));
    // 紅葉は、枝ごとに赤から橙へ移る
    if reddened(l) { return mix(c, vec3f(0.42, 0.17, 0.02) * (0.6 + 0.7 * g), smoothstep(0.35, 0.85, branch)); }
    return c;
}

// 表面の高さ（0〜1）。光の当たり方だけに使い、形は変えない。
fn height(l: Look, uv: vec2f, p: vec3f) -> f32 {
    // 模様ごとの高さ。grid_line と groove に渡す長さは目地の幅（m）、noise に掛ける数は、大きいほど細かいむらになる。
    // 結果に素材の relief を掛け、法線の傾きに直して使う（trace.wgsl の bump、real.wgsl の bumped）。
    let j = max(l.joint, vec2f(0.001));
    switch l.pattern {
        case PAT_CONCRETE: { return 1.0 - groove(l.joint, uv, 0.008) + 0.25 * noise(p * 25.0); }
        case PAT_BRICK: {
            let b = running(uv, j);
            return (1.0 - max(grid_line(uv.y, j.y, 0.012), grid_line(b.x, j.x, 0.012))) * (0.85 + 0.15 * noise(p * 120.0));
        }
        case PAT_TILE, PAT_MARBLE, PAT_GRANITE: { return 1.0 - groove(l.joint, uv, 0.005); }
        case PAT_BARK: { return bark(p); }
        case PAT_PLANK: { return 1.0 - groove(l.joint, uv, 0.007); }
        case PAT_SEAM: { return 1.0 - smoothstep(0.006, 0.016, abs(fract(uv.x / j.x + 0.5) - 0.5) * j.x); }
        case PAT_CORRUGATE: { return smoothstep(0.12, 0.38, abs(fract(uv.x / j.x) - 0.5)); }
        case PAT_KAWARA: {
            let r = fract(uv.x / j.x);
            return 0.6 * (0.5 - 0.5 * cos(r * 2.0 * PI)) + 0.4 * (1.0 - fract(uv.y / j.y));
        }
        case PAT_TATAMI: { return 0.5 + 0.5 * sin(uv.y * 780.0); }
        case PAT_STONE: { return smoothstep(0.0, 0.3, cells(uv / j.x).x) * (0.75 + 0.25 * noise(p * 22.0)); }
        case PAT_GRAVEL: { return smoothstep(0.0, 0.5, cells(uv / 0.028).x); }
        case PAT_WATER: { return noise(vec3f(uv * 1.3, 0.0)) * 0.6 + noise(vec3f(uv * 4.1, 5.0)) * 0.28 + noise(vec3f(uv * 11.0, 9.0)) * 0.12; }
        case PAT_STUCCO: { return noise(p * 85.0) * 0.6 + noise(p * 210.0) * 0.4; }
        case PAT_PAPER: { return noise(p * 320.0); }
        case PAT_CARPET: { return noise(p * 260.0); }
        case PAT_SKIN: { return noise(p * 900.0); }
        case PAT_HAIR: { return noise(vec3f(p.xy * 900.0, p.z * 60.0)); }
        case PAT_SHINGLE: {
            let b = running(uv, j);
            return (1.0 - fract(uv.y / j.y)) * (1.0 - grid_line(b.x, j.x, 0.006));
        }
        default: { return 0.0; }
    }
}

// 素材 index の、点 p での色と質感。木目や目地などの模様も、ここで計算する。
// p は部材の座標での位置（m）、n は法線、half は部材の寸法の半分。
fn surface(index: u32, p: vec3f, n: vec3f, half: vec3f, item: u32) -> Surface {
    let l = looks[index];
    var s = Surface(l.rgb, l.rough, l.metal);
    if setup.white != 0u && l.pattern != PAT_LAMP {
        return Surface(vec3f(0.75), 0.95, 0.0);
    }
    let uv = on_face(p, n);
    let j = max(l.joint, vec2f(0.001));
    // 歩く面の汚れは、使う素材が3つあっても、ここで1回だけ求める。
    // 素材ごとに worn を呼ぶと、関数が展開されなくなり、どの素材でも4倍以上遅くなる（Apple の GPU で確認）。
    var wear = 1.0;
    if n.z > 0.9 && (l.pattern == PAT_BRICK || l.pattern == PAT_GRANITE || l.pattern == PAT_STUCCO) { wear = worn(p.xy); }
    switch l.pattern {
        case PAT_WOOD: {
            // 木：最も長い方向に木目を通す。薄く広い面では板を並べる。
            var q = p;
            var h = half;
            if half.y > half.x && half.y >= half.z { q = p.yxz; h = half.yxz; } else if half.z > half.x { q = p.zxy; h = half.zxy; }
            var tone = 1.0;
            var id = f32(tag(item) % 97u);
            if h.y > 0.6 && h.z < 0.1 {
                let row = floor(q.y / 0.12);
                let shift = hash(vec3f(row, 3.0, 1.0)) * 1.8;
                let plank = floor((q.x + shift) / 1.82);
                id += row * 13.0 + plank * 7.0;
                tone = 0.82 + 0.34 * hash(vec3f(row, plank, 5.0));
                tone *= 1.0 - 0.55 * max(grid_line(q.y, 0.12, 0.0016), grid_line(q.x + shift, 1.82, 0.0016));
            }
            let g = noise(vec3f(q.x * 1.3, q.y * 26.0, q.z * 26.0) + id * 11.3);
            let fine = noise(vec3f(q.x * 9.0, q.y * 190.0, q.z * 190.0) + id);
            // 年輪：丸太の芯をずらして斜めに切ったときに出る、山形の筋
            let k = vec3f(hash(vec3f(id, 1.0, 2.0)), hash(vec3f(id, 3.0, 4.0)), hash(vec3f(id, 5.0, 6.0)));
            let bend = (noise(vec3f(q.x * 0.9, q.y * 5.0, id)) - 0.5) * 0.035;
            let ring = length(vec2f(q.y - floor(q.y / 0.12) * 0.12 * step(0.6, h.y) + (k.x - 0.5) * 0.11 + bend, q.z + 0.015 + 0.05 * k.y + q.x * (k.z - 0.5) * 0.07));
            let year = fract(ring * 105.0 + noise(vec3f(q.x * 2.0, q.y * 30.0, id)) * 0.7);
            let late = smoothstep(0.35, 0.92, year) * (1.0 - smoothstep(0.92, 1.0, year));
            let grain = tone * (0.84 + 0.24 * g + 0.14 * fine);
            s.rgb *= mix(vec3f(1.05, 1.03, 1.0), vec3f(0.74, 0.65, 0.56), late * 0.62) * grain;
            s.rough = clamp(s.rough + 0.12 * (g - 0.5), 0.15, 1.0);
        }
        case PAT_CONCRETE: {
            let g = noise(p * 1.7) * 0.6 + noise(p * 7.0) * 0.28 + noise(p * 60.0) * 0.12;
            s.rgb *= 0.84 + 0.30 * g;
            if l.joint.x > 0.0 {
                // 打放し：型枠の目地と、間隔をそろえた穴
                let m = max(grid_line(uv.x, j.x, 0.004), grid_line(uv.y, j.y, 0.004));
                let hole = j / vec2f(3.0, 2.0);
                let c = abs(fract(uv / hole) - 0.5) * hole;
                s.rgb *= 1.0 - 0.35 * m - 0.45 * (1.0 - smoothstep(0.011, 0.014, length(c)));
            }
        }
        case PAT_BRICK: {
            let b = running(uv, j);
            let m = max(grid_line(uv.y, j.y, 0.009), grid_line(b.x, j.x, 0.009));
            let k = hash(vec3f(floor(b.x / j.x), b.y, 2.0));
            s.rgb = mix(s.rgb * (0.72 + 0.5 * k) * (0.9 + 0.2 * noise(p * 90.0)), min(vec3f(0.45, 0.43, 0.40), s.rgb * 0.7), m);
            if n.z > 0.9 { s.rgb *= wear * (0.86 + 0.28 * noise(p * 260.0)); }
        }
        case PAT_TILE: {
            let m = max(grid_line(uv.x, j.x, 0.003), grid_line(uv.y, j.y, 0.003));
            let k = hash(vec3f(floor(uv / j), 4.0));
            s.rgb = mix(s.rgb * (0.9 + 0.2 * k), vec3f(0.30), m * 0.8);
            s.rough = mix(s.rough, 0.95, m);
        }
        case PAT_LEAF: {
            let tree = tree_of(item);
            var branch = 0.0;
            if reddened(l) { branch = noise(p * 0.9 + tree * 9.0); }
            s.rgb = foliage(l, tree, branch, noise(p * 1.6) * 0.5 + noise(p * 17.0) * 0.5);
        }
        case PAT_SKIN: {
            let red = noise(p * 28.0) * 0.6 + noise(p * 75.0) * 0.4 - 0.5;
            s.rgb *= vec3f(1.0 + 0.05 * red, 1.0 - 0.09 * red, 1.0 - 0.10 * red) * (0.96 + 0.08 * noise(p * 700.0));
            s.rough = clamp(s.rough + 0.10 * (noise(p * 180.0) - 0.5), 0.2, 1.0);
        }
        case PAT_HAIR: {
            let strand = noise(vec3f(p.xy * 900.0, p.z * 60.0)) * 0.6 + noise(vec3f(p.xy * 260.0, p.z * 25.0)) * 0.4;
            s.rgb *= 0.55 + 0.95 * strand;
        }
        case PAT_CLOTH: { s.rgb *= 0.85 + 0.3 * noise(p * 380.0); }
        case PAT_PLANK: {
            // 板1枚ごとに色を少し変え、木の色なら木目を通す
            let id = floor(uv / select(vec2f(1e6), j, l.joint > vec2f(0.0)));
            s.rgb *= 0.88 + 0.24 * hash(vec3f(id, 6.0));
            if l.rgb.r > l.rgb.b * 1.3 || l.rough > 0.8 && l.rgb.r < 0.05 {
                s.rgb *= 0.82 + 0.36 * noise(vec3f(uv.x * 55.0, uv.y * 2.2, id.x * 7.3));
            }
            s.rgb *= 1.0 - 0.5 * groove(l.joint, uv, 0.0028);
        }
        case PAT_SEAM: { s.rgb *= 0.96 + 0.08 * noise(vec3f(uv * 0.7, 1.0)); }
        case PAT_KAWARA: {
            let id = floor(uv / j);
            s.rgb *= 0.78 + 0.44 * hash(vec3f(id, 9.0));
        }
        case PAT_TATAMI: {
            // 畳：い草の筋と、縁
            let edge = abs(fract(uv.x / j.x + 0.5) - 0.5) * j.x;
            let turn = floor(uv.x / j.x) + floor(uv.y / j.y);
            s.rgb *= 0.86 + 0.14 * sin(uv.y * 780.0) + 0.12 * (hash(vec3f(floor(uv / j), 3.0)) - 0.5) + 0.02 * sin(turn);
            if edge < 0.028 { s.rgb = vec3f(0.035, 0.06, 0.045); }
            s.rgb *= 1.0 - 0.5 * grid_line(uv.y, j.y, 0.004);
        }
        case PAT_STONE: {
            let c = cells(uv / j.x);
            s.rgb = mix(s.rgb * (0.65 + 0.7 * c.y) * (0.8 + 0.4 * noise(p * 30.0)), s.rgb * 0.35, 1.0 - smoothstep(0.02, 0.07, c.x));
        }
        case PAT_GRAVEL: {
            let c = cells(uv / 0.028);
            s.rgb *= (0.55 + 0.8 * c.y) * (0.45 + 0.55 * smoothstep(0.0, 0.25, c.x));
        }
        case PAT_STUCCO: {
            if n.z > 0.9 && l.rgb.g < 0.12 {
                // アスファルト：骨材の粒、すり減りのむら、細いひび
                let grit = noise(p * 190.0) * 0.6 + noise(p * 420.0) * 0.4;
                let q = p.xy * 0.55 + 0.35 * vec2f(noise(vec3f(p.xy * 2.1, 1.0)), noise(vec3f(p.xy * 2.1, 4.0)));
                let crack = (1.0 - smoothstep(0.0, 0.010, cells(q).x)) * smoothstep(0.55, 0.75, noise(vec3f(p.xy * 0.4, 6.0)));
                s.rgb *= wear * (0.55 + 0.9 * grit) * (1.0 - 0.6 * crack);
            } else { s.rgb *= 0.93 + 0.10 * noise(p * 3.0) + 0.06 * noise(p * 55.0); }
        }
        case PAT_GRASS: { s.rgb = meadow(s.rgb, p.xy + p.z) * 0.86; }
        case PAT_BARK: {
            let k = bark(p);
            let moss = smoothstep(0.62, 0.8, noise(p * vec3f(6.0, 6.0, 2.5) + 4.0));
            s.rgb = mix(s.rgb * (0.30 + 0.85 * k) * (0.85 + 0.3 * noise(p * 140.0)), vec3f(0.20, 0.21, 0.13) * (0.5 + 0.6 * k), moss * 0.35);
        }
        case PAT_CARPET: { s.rgb *= 0.70 + 0.55 * noise(p * 330.0); }
        case PAT_MARBLE: {
            // 大理石：ゆがめた縞を脈にする
            let id = floor(uv / j);
            let q = p * 1.6 + vec3f(id * 3.7, 0.0);
            let w = noise(q * 1.7) * 2.4 + noise(q * 5.0) * 0.9;
            let vein = pow(1.0 - abs(sin((q.x + q.y * 0.6 + q.z) * 1.9 + w * 2.6)), 9.0);
            s.rgb *= (0.92 + 0.12 * noise(q * 2.0)) * (1.0 - 0.20 * vein);
            s.rgb *= 1.0 - 0.5 * groove(l.joint, uv, 0.0015);
        }
        case PAT_GRANITE: {
            let g = noise(p * 210.0) * 0.6 + noise(p * 480.0) * 0.4;
            s.rgb *= 0.45 + 1.1 * g;
            // 石1枚ごとの濃淡と、外で使うざらついた面の汚れ
            s.rgb *= 0.90 + 0.20 * hash(vec3f(floor(uv / j), 8.0));
            if n.z > 0.9 && l.rough > 0.2 { s.rgb *= mix(1.0, wear, 0.75); }
            s.rgb *= 1.0 - 0.5 * groove(l.joint, uv, 0.003);
        }
        case PAT_ART: {
            // 抽象画：ゆがめた色の面と、絵の具の濃淡。絵ごとに配色を変える。
            let k = f32(tag(item) % 251u);
            let q = uv * 2.1 + vec2f(noise(vec3f(uv * 3.0, k)), noise(vec3f(uv * 3.0, k + 9.0))) * 1.3 + k;
            let c = cells(q);
            let a = c.y * 6.283 + k;
            // 顔料らしい、鮮やかさを抑えた色にする
            let raw = vec3f(0.42) + 0.36 * vec3f(sin(a), sin(a * 1.3 + 2.1), sin(a * 0.7 + 4.0));
            let tone = mix(vec3f(luminance(raw)) * vec3f(1.10, 1.0, 0.84), raw * vec3f(1.05, 0.95, 0.85), 0.45);
            s.rgb = mix(s.rgb, tone * tone, smoothstep(0.30, 0.42, hash(vec3f(floor(q), k)))) * (0.82 + 0.36 * noise(vec3f(uv * 60.0, k)));
        }
        case PAT_SHINGLE: {
            let b = running(uv, j);
            s.rgb *= (0.80 + 0.36 * hash(vec3f(floor(b.x / j.x), b.y, 5.0))) * (0.93 + 0.14 * noise(p * 60.0));
            s.rgb *= 1.0 - 0.6 * max(grid_line(uv.y, j.y, 0.006), grid_line(b.x, j.x, 0.004));
        }
        case PAT_WINDOW: {
            // 窓：細い枠と、ところどころに下りたブラインド
            let c = chamber(p, item);
            let drop = fract((p.z + half.z - 0.9) / 3.7);
            if hash(c + 11.0) < 0.34 && drop > 1.0 - 0.75 * hash(c + 5.0) { s = Surface(vec3f(0.50, 0.49, 0.46), 0.5, 0.0); }
            if grid_line(uv.x, 1.8, 0.06) > 0.5 { s = Surface(vec3f(0.10, 0.105, 0.11), 0.4, 0.3); }
        }
        default: {}
    }
    s.rgb = clamp(s.rgb, vec3f(0.0), vec3f(0.95));
    return s;
}

// 遠くの建物の窓の、部屋の番号。階の高さと柱の間隔は parts/outdoor.rs の街の建物に合わせる。
fn chamber(q: vec3f, item: u32) -> vec3f {
    let side = select(q.x, q.y + 500.0, abs(q.x) / half_of(item).x > abs(q.y) / half_of(item).y);
    return vec3f(floor(side / 3.6), floor((q.z + half_of(item).z - 0.9) / 3.7), f32(tag(item) % 613u));
}

// 夜の窓の明かりの色。事務所の照明に多い青みのある白を基本にして、warm の割合の階だけを電球色にする。
// floor は階、room は部屋を表す値。
fn lamp_tone(floor: vec3f, room: vec3f, warm: f32) -> vec3f {
    if hash(floor + 21.0) < warm { return mix(vec3f(1.0, 0.70, 0.40), vec3f(1.0, 0.80, 0.56), hash(room + 7.0)); }
    return mix(vec3f(0.58, 0.79, 1.0), vec3f(0.84, 0.93, 1.0), hash(floor + 23.0) * 0.7 + hash(room + 7.0) * 0.3);
}

// 遠くの建物の窓から漏れる明かり。q は部材の座標での位置。
fn window_light(q: vec3f, item: u32) -> vec3f {
    let c = chamber(q, item);
    // 遠景では、近くの建物が1つの部材にまとまっているので、30m ごとの升でも分ける
    let block = floor(q.xy / 30.0);
    let floor_of = vec3f(block.x, c.y, c.z + block.y * 17.0);
    // 階ごとに、ほとんどついた階、一部だけの階、ほとんど消えた階がある
    let use_of = hash(floor_of + 2.0);
    let busy = select(select(0.32, 0.88, use_of > 0.74), 0.05, use_of < 0.40);
    if hash(c) > busy { return vec3f(0.0); }
    // 階の中の高さ（0〜1）。天井に近いほど明るく、机や家具のある下の方は暗い。
    let up = fract((q.z + half_of(item).z - 0.9) / 3.7);
    // 床と天井裏の高さでは、外壁の帯に隠れて光らない。
    let shade = (0.30 + 0.95 * smoothstep(0.20, 0.80, up)) * step(0.20, up) * step(up, 0.84);
    // 同じ階の部屋は明るさをそろえ、ブラインドを下ろした部屋だけを暗くする
    let blind = select(1.0, 0.45, hash(c + 5.0) < 0.25);
    return lamp_tone(floor_of, c, 0.15) * (0.0012 + 0.0018 * hash(floor_of + 3.0)) * shade * blind;
}

// 想像の建物の面。p は建物の中心からの位置、n は面の向き。
fn block_face(p: vec3f, n: vec3f, item: u32) -> Surface {
    town_light = vec3f(0.0);
    let half = half_of(item);
    let k = f32(tag(item) % 997u);
    let a = hash(vec3f(k, 1.0, 4.0));
    let b = hash(vec3f(k, 2.0, 5.0));
    let kind = hash(vec3f(k, 3.0, 6.0));
    if setup.white != 0u { return Surface(vec3f(0.80), 0.8, 0.0); }
    if n.z > 0.5 { return Surface(vec3f(0.17 + 0.20 * a) * mix(vec3f(1.0), vec3f(1.05, 0.98, 0.90), b), 0.9, 0.0); }
    var wall = mix(vec3f(0.36, 0.34, 0.31), vec3f(0.58, 0.56, 0.53), a);
    if b > 0.86 { wall = vec3f(0.27, 0.19, 0.14) * (0.7 + 0.6 * a); }
    if b < 0.16 { wall = vec3f(0.15, 0.155, 0.165) * (0.7 + 0.8 * a); }
    let low = half.z < 6.0;
    let h = p.z + half.z - 2.0;
    let story = select(3.4 + 0.6 * a, 2.8, low);
    let bay = select(1.8 + 2.0 * b, 2.6, low);
    let side = abs(n.x) > 0.5;
    let u = select(p.x, p.y, side) / bay + 100.0;
    let v = h / story;
    let f = fract(vec2f(u, v));
    // 住宅は小さな窓、ほかは、連続した窓、1つずつの窓、全面のガラスのどれか
    var glass = f.x > 0.22 && f.x < 0.78 && f.y > 0.30 && f.y < 0.78;
    if !low && kind < 0.35 { glass = f.y > 0.32 && f.y < 0.84; }
    if !low && kind > 0.78 { glass = f.x > 0.05 && f.y > 0.14; }
    let room = vec3f(floor(u), floor(v), k + select(0.0, 7.0, side) + select(0.0, 3.0, n.x + n.y > 0.0));
    if low && hash(room + 5.0) < 0.45 { glass = false; }
    // 最上部は壁で終える
    if !glass || p.z > half.z - 1.0 { return Surface(wall, 0.85, 0.0); }
    if hash(room) < 0.10 + 0.40 * hash(vec3f(room.yz, 2.0)) {
        // 低い住宅では、部屋ごとに色が違う
        town_light = lamp_tone(select(vec3f(0.0, room.y, k), room, low), room, select(0.15, 0.4, low)) * (0.002 + 0.0045 * hash(room + 3.0));
    }
    return Surface(mix(vec3f(0.035, 0.045, 0.055), vec3f(0.12, 0.13, 0.14), hash(room + 9.0)), 0.25, 0.0);
}

// 中心 center、寸法の半分 half の想像の建物が、視点 e のすぐ近くにあるか、視点から本物の建物を見る線をさえぎるか
fn in_the_way(center: vec3f, half: vec3f, e: vec3f) -> bool {
    let size = length(half.xy);
    let top = center.z + half.z;
    let c = center.xy - e.xy;
    if length(c) < 25.0 + size && e.z < top + 5.0 { return true; }
    let to = setup.core.xy - e.xy;
    let inner = length(to) - setup.core.z;
    if inner <= 0.0 { return false; }
    let dir = normalize(to);
    let along = dot(c, dir);
    if along <= -size || along > inner + size { return false; }
    if abs(c.x * dir.y - c.y * dir.x) > setup.core.z * clamp(along / inner, 0.0, 1.0) + size { return false; }
    return top > setup.ground + (e.z - setup.ground) * (1.0 - clamp(along / inner, 0.0, 1.0));
}

// ---- 反射 ----

// 法線 n を z 軸とする直交座標系。n がどの向きでも、割り算の分母が 0 に近づかない求め方（Duff ほか）。
fn basis(n: vec3f) -> mat3x3f {
    let s = select(-1.0, 1.0, n.z >= 0.0);
    let a = -1.0 / (s + n.z);
    let b = n.x * n.y * a;
    return mat3x3f(vec3f(1.0 + s * n.x * n.x * a, s * b, -s * n.x), vec3f(b, s + n.y * n.y * a, -n.y), n);
}

// 浅い角度で見るほど反射が強くなる割合（Schlick の近似）。c は、視線と面の法線の間の角度の余弦。
fn fresnel(f0: vec3f, c: f32) -> vec3f {
    return f0 + (1.0 - f0) * pow(clamp(1.0 - c, 0.0, 1.0), 5.0);
}

// 面の反射率 × cos と、その向きが選ばれる確率密度。v と l は面から離れる向き。
struct Bsdf { value: vec3f, pdf: f32 }

// 次に追う向きを、鏡面の反射から選ぶ確率。残りは、四方へ散る反射から選ぶ。
fn chance(s: Surface, nv: f32) -> f32 {
    let f = luminance(fresnel(mix(vec3f(0.04), s.rgb, s.metal), nv));
    let d = luminance(s.rgb) * (1.0 - s.metal);
    return clamp(f / max(f + d, 1e-4), 0.08, 1.0);
}

// 面が、l から来た光を v へ返す割合。微小な面の集まりとみなす鏡面の反射（GGX）と、四方へ散る反射の和。
fn evaluate(s: Surface, n: vec3f, v: vec3f, l: vec3f) -> Bsdf {
    let nl = dot(n, l);
    let nv = max(dot(n, v), 1e-3);
    if nl <= 0.0 { return Bsdf(vec3f(0.0), 0.0); }
    // h は、v と l の中間の向き。この向きを向いた微小な面だけが、l の光を v へ鏡のように返す。
    let h = normalize(v + l);
    let nh = clamp(dot(n, h), 0.0, 1.0);
    let vh = clamp(dot(v, h), 1e-4, 1.0);
    let a = max(s.rough * s.rough, 0.002);
    let a2 = a * a;
    // d は、h を向いた微小な面の割合。粗い面ほど広く散らばる。
    let k = nh * nh * (a2 - 1.0) + 1.0;
    let d = a2 / (PI * k * k);
    // gv と gl は、ほかの微小な面にさえぎられずに見える割合（Smith の式）
    let gv = 2.0 * nv / (nv + sqrt(a2 + (1.0 - a2) * nv * nv));
    let gl = 2.0 * nl / (nl + sqrt(a2 + (1.0 - a2) * nl * nl));
    let f = fresnel(mix(vec3f(0.04), s.rgb, s.metal), vh);
    let spec = f * d * gv * gl / (4.0 * nv);
    let diffuse = (1.0 - f) * (1.0 - s.metal) * s.rgb / PI * nl;
    // 確率密度は、鏡面の反射から選ぶ場合と、四方へ散る反射から選ぶ場合を、選ぶ確率で重み付けした和
    let p = chance(s, nv);
    return Bsdf(spec + diffuse, p * d * gv / (4.0 * nv) + (1.0 - p) * nl / PI);
}
