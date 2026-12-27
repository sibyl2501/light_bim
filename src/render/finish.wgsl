// 仕上げ：ノイズ除去、露出の自動調整、階調の変換。
struct Setup {
    eye: vec3f, frame: u32,
    front: vec3f, bounces: u32,
    right: vec3f, lights: u32,
    up: vec3f, white: u32,
    sun: vec3f, sun_size: f32,
    sunlight: vec3f, ground: f32,
    clip: vec2f, size: vec2u,
    row: u32, rows: u32, ground_look: u32, lamp_gain: f32,
    exposure: f32, denoise: u32, passes: u32, clouds: f32,
    lawn: u32, lens: f32, focus: f32, glow: f32,
    mapped: u32, vivid: f32, dusk: f32, pad1: u32,
    // 建物の範囲の中心と、角までの長さ
    core: vec4f,
}
@group(0) @binding(0) var<uniform> setup: Setup;
@group(0) @binding(1) var<storage, read> total: array<vec4f>;
@group(0) @binding(2) var<storage, read> guide: array<vec4u>;
// rgb は反射率で割った明るさ、w はそのばらつき
@group(0) @binding(3) var<storage, read> source: array<vec2u>;
@group(0) @binding(4) var<storage, read_write> output: array<vec2u>;
@group(0) @binding(5) var<storage, read_write> meter: array<f32>;
@group(0) @binding(6) var image: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(7) var<uniform> step: vec4u;

fn luminance(c: vec3f) -> f32 { return dot(c, vec3f(0.2126, 0.7152, 0.0722)); }
fn pack(v: vec4f) -> vec2u { return vec2u(pack2x16float(v.xy), pack2x16float(v.zw)); }
fn unpack(v: vec2u) -> vec4f { return vec4f(unpack2x16float(v.x), unpack2x16float(v.y)); }

struct Guide { rgb: vec3f, depth: f32, normal: vec3f }
fn guide_at(i: u32) -> Guide {
    let g = guide[i];
    let a = unpack(g.xy);
    return Guide(max(a.xyz, vec3f(0.02)), a.w, unpack(g.zw).xyz);
}

@compute @workgroup_size(8, 8)
fn prepare(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= setup.size.x || id.y >= setup.size.y { return; }
    let i = id.y * setup.size.x + id.x;
    let n = max(f32(setup.frame), 1.0);
    let c = total[i].rgb / n;
    let g = guide_at(i);
    // 標本どうしのばらつきから、平均の誤差を見積もる。標本が少ないうちは大きめに見る。
    let y = luminance(c);
    let spread = max(total[i].w / n - y * y, 0.0) / n + y * y * 0.5 / (n * n);
    let k = luminance(g.rgb);
    output[i] = pack(vec4f(min(c / g.rgb, vec3f(6e4)), min(spread / (k * k), 6e4)));
}

// 向き・距離・明るさの近い画素だけで平均する。間隔を1, 2, 4…と広げて繰り返す。
@compute @workgroup_size(8, 8)
fn smooth_(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= setup.size.x || id.y >= setup.size.y { return; }
    let i = id.y * setup.size.x + id.x;
    let c = unpack(source[i]);
    let g = guide_at(i);
    let weights = array<f32, 3>(0.375, 0.25, 0.0625);
    var sum = c.rgb * weights[0] * weights[0];
    var spread = c.w * weights[0] * weights[0] * weights[0] * weights[0];
    var w0 = weights[0] * weights[0];
    let y = luminance(c.rgb);
    let gap = i32(step.x);
    // ばらつきは周囲3×3画素で均す。1画素だけで見ると、たまたま暗い（明るい）画素を
    // 「ばらつきが小さい」と誤り、点として残してしまう。
    var near = 0.0;
    var near_w = 0.0;
    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            let q = clamp(vec2i(id.xy) + vec2i(dx, dy), vec2i(0), vec2i(setup.size) - 1);
            let w = f32((2 - abs(dx)) * (2 - abs(dy)));
            near += unpack(source[u32(q.y) * setup.size.x + u32(q.x)]).w * w;
            near_w += w;
        }
    }
    let sigma = 3.6 * sqrt(max(near / near_w, 0.0)) + 1e-4;
    let own = max(dot(g.normal, g.normal), 1e-3);
    for (var dy = -2; dy <= 2; dy++) {
        for (var dx = -2; dx <= 2; dx++) {
            if dx == 0 && dy == 0 { continue; }
            let q = vec2i(id.xy) + vec2i(dx, dy) * gap;
            if q.x < 0 || q.y < 0 || q.x >= i32(setup.size.x) || q.y >= i32(setup.size.y) { continue; }
            let j = u32(q.y) * setup.size.x + u32(q.x);
            let e = unpack(source[j]);
            let h = guide_at(j);
            // 輪郭の画素では向きの平均が短くなるので、長さで割って比べる
            let same = dot(g.normal, h.normal) / max(own, dot(h.normal, h.normal));
            let normal = pow(clamp(same, 0.0, 1.0), 40.0) + f32(g.depth > 9e3 && h.depth > 9e3);
            // 違う向きの面にまたがる画素では、色だけを手がかりにして両側と平均する
            let mixed = (1.0 - smoothstep(0.90, 0.985, own)) * f32(gap <= select(2, 8, setup.lens > 0.0)) * f32(g.depth < 9e3);
            let depth = exp(-abs(g.depth - h.depth) / (0.012 * g.depth * f32(gap) + 0.02));
            let rgb = exp(-dot(abs(g.rgb - h.rgb), vec3f(1.0)) * 4.0);
            let light = exp(-abs(y - luminance(e.rgb)) / sigma);
            let w = weights[abs(dx)] * weights[abs(dy)] * mix(min(normal, 1.0) * depth, 0.6, mixed) * rgb * light;
            sum += e.rgb * w;
            spread += e.w * w * w;
            w0 += w;
        }
    }
    output[i] = pack(vec4f(sum / w0, spread / (w0 * w0)));
}

fn color(i: u32) -> vec3f {
    if setup.denoise != 0u { return unpack(source[i]).rgb * guide_at(i).rgb; }
    return total[i].rgb / max(f32(setup.frame), 1.0);
}

// 露出を決めるときの、明るい方から数えた画素の割合と、そこに許す明るさ（白く飛び始めるのは 2 前後）
const BRIGHT = 0.04;
const WHITE = 1.8;

// 画面の明るさの平均（対数）から露出を決める
@compute @workgroup_size(1)
fn measure() {
    var sum = 0.0;
    var n = 0.0;
    // 15mより遠い物と空が写っている画素
    var far = 0.0;
    // 明るさを4分の1段ごとに数えたもの
    var count = array<f32, 128>();
    for (var y = 0u; y < 48u; y++) {
        for (var x = 0u; x < 72u; x++) {
            let p = vec2u((x * 2u + 1u) * setup.size.x / 144u, (y * 2u + 1u) * setup.size.y / 96u);
            let i = p.y * setup.size.x + p.x;
            let l = luminance(color(i));
            // 中央の重みを大きく、空の重みを小さくする
            let c = 1.0 - 0.6 * length(vec2f(f32(x) / 71.0, f32(y) / 47.0) - 0.5);
            let w = c * select(1.0, 0.35, guide_at(i).depth > 9e3);
            sum += log2(max(l, 1e-5)) * w;
            n += w;
            if guide_at(i).depth > 15.0 { far += 1.0; }
            count[u32(clamp((log2(max(l, 1e-5)) + 18.0) * 4.0, 0.0, 127.0))] += 1.0;
        }
    }
    let mean = sum / n;
    var k = 0.31 / exp2(mean);
    if setup.dusk > 0.0 {
        // 平均だけで決めると、夜も昼と同じ明るさになる。暗い景色ほど控えめに写し、窓や照明が白く飛ばないようにする。
        // 明かりのついた室内は夕方の屋外と同じくらい明るいので、遠くまで見えるかどうかで見分け、ふだんに近い明るさで写す。
        let open = smoothstep(0.12, 0.35, far / (72.0 * 48.0));
        let edge = mix(-10.5, -8.5, open);
        let dark = 1.0 - smoothstep(edge, edge + 2.5, mean);
        var top = 127u;
        var above = count[127];
        while top > 0u && above < BRIGHT * 72.0 * 48.0 { top -= 1u; above += count[top]; }
        let night = min(k * exp2(-1.6 * dark), WHITE / exp2(f32(top) / 4.0 - 18.0));
        k = exp2(mix(log2(k), log2(night), setup.dusk));
    }
    meter[0] = k;
}

// AgX による階調の変換（Benjamin Wrensch の近似式）
fn agx(v: vec3f) -> vec3f {
    let m = mat3x3f(vec3f(0.842479062, 0.0423282422, 0.0423756950), vec3f(0.0784335999, 0.878468636, 0.0784336000), vec3f(0.0792237451, 0.0791661274, 0.879142973));
    let e = clamp((log2(max(m * v, vec3f(1e-10))) + 12.47393) / (4.026069 + 12.47393), vec3f(0.0), vec3f(1.0));
    let e2 = e * e;
    let e4 = e2 * e2;
    var c = 15.5 * e4 * e2 - 40.14 * e4 * e + 31.96 * e4 - 6.868 * e2 * e + 0.4298 * e2 + 0.1191 * e - 0.00232;
    // 少しだけ締まった見た目にする
    c = pow(max(c, vec3f(0.0)), vec3f(1.14));
    c = max(vec3f(luminance(c)) + (c - luminance(c)) * 1.16, vec3f(0.0));
    let back = mat3x3f(vec3f(1.19687900, -0.0528968517, -0.0529716355), vec3f(-0.0980208811, 1.15190313, -0.0980434501), vec3f(-0.0990297504, -0.0989611768, 1.15107367));
    return clamp(back * c, vec3f(0.0), vec3f(1.0));
}

// ---- 明るい所からにじむ光。縦横8分の1の画像を output に作り、縦と横に分けてぼかす ----

// 縦横8分の1にした画像の大きさ
fn small() -> vec2u { return (setup.size + 7u) / 8u; }

// 明るい部分だけを取り出して、縦横8分の1に縮める
@compute @workgroup_size(8, 8)
fn bright(@builtin(global_invocation_id) id: vec3u) {
    let n = small();
    if id.x >= n.x || id.y >= n.y { return; }
    var sum = vec3f(0.0);
    for (var y = 1u; y < 8u; y += 2u) {
        for (var x = 1u; x < 8u; x += 2u) {
            let q = min(id.xy * 8u + vec2u(x, y), setup.size - 1u);
            let c = color(q.y * setup.size.x + q.x) * meter[0] * setup.exposure;
            let l = luminance(c);
            // 白く飛ぶ明るさを超えた分だけを使い、点の強さには上限を設ける
            sum += c * (min(max(l - 1.6, 0.0), 14.0) / max(l, 1e-4));
        }
    }
    output[id.y * n.x + id.x] = pack(vec4f(sum / 16.0, 0.0));
}

fn spread(at: vec2u, along: vec2i, from_: u32) -> vec3f {
    let n = small();
    // 鋭い芯と、広いすそを重ねる。大きさは画像の高さに合わせる。
    let k = f32(n.y) / 90.0;
    var sum = vec3f(0.0);
    var all = 0.0;
    for (var i = -20; i <= 20; i++) {
        let d = f32(i) / k;
        let w = 0.62 * exp(-d * d / 3.0) + 0.38 * exp(-d * d / 70.0);
        let q = clamp(vec2i(at) + along * i, vec2i(0), vec2i(n) - 1);
        sum += unpack(output[from_ + u32(q.y) * n.x + u32(q.x)]).rgb * w;
        all += w;
    }
    return sum / all;
}

@compute @workgroup_size(8, 8)
fn spread_x(@builtin(global_invocation_id) id: vec3u) {
    let n = small();
    if id.x >= n.x || id.y >= n.y { return; }
    output[n.x * n.y + id.y * n.x + id.x] = pack(vec4f(spread(id.xy, vec2i(1, 0), 0u), 0.0));
}

@compute @workgroup_size(8, 8)
fn spread_y(@builtin(global_invocation_id) id: vec3u) {
    let n = small();
    if id.x >= n.x || id.y >= n.y { return; }
    output[id.y * n.x + id.x] = pack(vec4f(spread(id.xy, vec2i(0, 1), n.x * n.y), 0.0));
}

fn halo(at: vec2u) -> vec3f {
    let n = small();
    let q = (vec2f(at) + 0.5) / 8.0 - 0.5;
    let i = vec2i(floor(q));
    let f = q - floor(q);
    var c = array<vec3f, 4>();
    for (var k = 0; k < 4; k++) {
        let p = clamp(i + vec2i(k & 1, k >> 1), vec2i(0), vec2i(n) - 1);
        c[k] = unpack(output[u32(p.y) * n.x + u32(p.x)]).rgb;
    }
    return mix(mix(c[0], c[1], f.x), mix(c[2], c[3], f.x), f.y);
}

@compute @workgroup_size(8, 8)
fn develop(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= setup.size.x || id.y >= setup.size.y { return; }
    let i = id.y * setup.size.x + id.x;
    var light = color(i) * meter[0] * setup.exposure;
    if setup.glow > 0.0 { light += halo(id.xy) * setup.glow; }
    // 明るさを変えずに、灰色からの離れ方だけを変える
    var c = agx(light);
    let gray = vec3f(luminance(c));
    c = clamp(gray + (c - gray) * setup.vivid, vec3f(0.0), vec3f(1.0));
    textureStore(image, id.xy, vec4f(c, 1.0));
}
