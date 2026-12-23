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
    lawn: u32, pad_a: u32, pad_b: u32, pad_c: u32,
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
            let mixed = (1.0 - smoothstep(0.90, 0.985, own)) * f32(gap <= 2) * f32(g.depth < 9e3);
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

// 画面の明るさの平均（対数）から露出を決める
@compute @workgroup_size(1)
fn measure() {
    var sum = 0.0;
    var n = 0.0;
    for (var y = 0u; y < 48u; y++) {
        for (var x = 0u; x < 72u; x++) {
            let p = vec2u((x * 2u + 1u) * setup.size.x / 144u, (y * 2u + 1u) * setup.size.y / 96u);
            let i = p.y * setup.size.x + p.x;
            let l = luminance(color(i));
            // 中央を重く、空を軽く見る
            let c = 1.0 - 0.6 * length(vec2f(f32(x) / 71.0, f32(y) / 47.0) - 0.5);
            let w = c * select(1.0, 0.35, guide_at(i).depth > 9e3);
            sum += log2(max(l, 1e-5)) * w;
            n += w;
        }
    }
    meter[0] = 0.31 / exp2(sum / n);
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

@compute @workgroup_size(8, 8)
fn develop(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= setup.size.x || id.y >= setup.size.y { return; }
    let i = id.y * setup.size.x + id.x;
    let c = agx(color(i) * meter[0] * setup.exposure);
    textureStore(image, id.xy, vec4f(c, 1.0));
}
