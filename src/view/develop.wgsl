// 動かしている間の3Dの仕上げ：隅の暗がり、露出の自動調整、階調の変換。
@group(0) @binding(0) var<uniform> setup: Setup;
// rgb は光の強さ、w は空と地面からの光の割合
@group(0) @binding(1) var picture: texture_2d<f32>;
@group(0) @binding(2) var depth: texture_depth_multisampled_2d;
// 隅の暗がり（x）、奥行き（y）、空と地面が見える割合（z）、面の向きの上下（w）。縦横を半分にして計算する。
@group(0) @binding(3) var corners: texture_2d<f32>;
// 0 は露出（f32 をそのまま入れる）、1〜3 は明るさの合計、重みの合計、遠い点の数、4 からは明るさの段ごとの数
@group(0) @binding(4) var<storage, read_write> meter: array<atomic<u32>, 132>;
@group(0) @binding(4) var<storage, read> exposed: array<f32>;
@group(0) @binding(5) var<storage, read> probe: array<vec4f>;
// 空の12方向から見た深度
@group(0) @binding(6) var way_maps: texture_depth_2d_array;
@group(0) @binding(7) var nearer: sampler_comparison;
@group(0) @binding(8) var smooth_: sampler;

// camera.rs の NEAR と同じ値と、何もない所の奥行き（m）
const NEAR = 0.05;
const FAR = 1e4;

// 奥行き（m）。何もない所は FAR。
fn away(p: vec2i) -> f32 {
    let q = clamp(p, vec2i(0), vec2i(setup.size) - 1);
    return min(NEAR / max(textureLoad(depth, q, 0), 1e-9), FAR);
}

// 露出を測るときに使う、画素 p の明るさと奥行き
fn seen(p: vec2u) -> vec4f {
    let c = textureLoad(picture, p, 0);
    return vec4f(reaching(c, corner_at(vec2f(p) + 0.5)), away(vec2i(p)));
}

// 明るさを測る点を、並列に調べて数える。1つずつ順に調べると、それだけで数ms かかる。
@compute @workgroup_size(8, 8)
fn gauge(@builtin(global_invocation_id) id: vec3u) {
    let s = spot(id.x, id.y);
    atomicAdd(&meter[1], bitcast<u32>(i32(round(s.x * s.y * 256.0))));
    atomicAdd(&meter[2], u32(round(s.y * 1024.0)));
    atomicAdd(&meter[3], u32(s.z));
    atomicAdd(&meter[4u + step_of(s.x)], 1u);
}

// gauge が数えた結果から露出を決め、次のコマのために集計を 0 に戻す
@compute @workgroup_size(1)
fn measure() {
    for (var i = 0u; i < 128u; i++) { count[i] = f32(atomicExchange(&meter[4u + i], 0u)); }
    let sum = f32(bitcast<i32>(atomicExchange(&meter[1], 0u))) / 256.0;
    let n = f32(atomicExchange(&meter[2], 0u)) / 1024.0;
    let k = exposure_for(sum, n, f32(atomicExchange(&meter[3], 0u)));
    // 動かしている間は、少しずつ変えて、明るさのちらつきを防ぐ
    let old = bitcast<f32>(atomicLoad(&meter[0]));
    atomicStore(&meter[0], bitcast<u32>(select(k, exp2(mix(log2(max(old, 1e-9)), log2(k), setup.blend)), old > 0.0 && setup.blend < 1.0)));
}

@vertex
fn vs(@builtin(vertex_index) v: u32) -> @builtin(position) vec4f {
    return vec4f(vec2f(f32(v & 1u), f32(v >> 1u)) * 4.0 - 1.0, 0.0, 1.0);
}

// ---- 空と地面が見える割合 ----

// 点 rel（視点からの差）にある、向き n の面に、空と地面からの光がどれだけ届くか。
// 空の12方向のうち、さえぎる物のない向きの割合を、面の向きに近いほど重く数える。
// 少しずつずらして調べ、smoothed でならすことで、光の縁をぼかす。
fn opening(rel: vec3f, n: vec3f, turn: f32) -> f32 {
    let texel = 1.0 / f32(textureDimensions(way_maps).x);
    let shift = vec2f(cos(turn * 6.2832 * 5.0), sin(turn * 6.2832 * 5.0)) * sqrt(turn + 0.03) * texel * 5.0;
    // x は空、y は地面。地面は、横のほうが開いているほどよく見えるとみなす。
    var all = vec2f(1e-4);
    var open = vec2f(1e-4);
    for (var k = 0u; k < 12u; k++) {
        let d = setup.ways[k].xyz;
        let m = setup.open[k];
        let across = normalize(vec3f(-d.y, d.x, 0.0));
        let half = max(m.w, 1e-3);
        let q = rel + n * half * texel * 4.0 - m.xyz;
        let at = vec2f(dot(q, across), dot(q, cross(d, across))) / half;
        let s = textureSampleCompareLevel(way_maps, nearer, vec2f(at.x, -at.y) * 0.5 + 0.5 + shift, k, -dot(q, d) / (half * 6.0) + 0.5);
        // 写した範囲の端に近づくほど、さえぎる物がないとみなす
        let v = select(mix(s, 1.0, smoothstep(0.75, 0.97, max(abs(at.x), abs(at.y)))), 1.0, m.w <= 0.0);
        let w = vec2f(max(dot(n, d) + 0.15, 0.0), max(dot(n.xy, d.xy) + 0.35, 0.0) * (1.0 - d.z));
        all += w;
        open += w * v;
    }
    let part = vec2f(luminance(gathered(0u, n)), luminance(gathered(9u, n)));
    return dot(open / all, part) / max(part.x + part.y, 1e-9);
}

// 夜に照明をつけた部屋の、光の強さ
const ROOM: f32 = 0.002;

// 空も地面も見えない所の光を、外の光に対する割合で表したもの。周りの面で何度も反射した光なので、空の青みはない。
// z は面の向きの上下。上を向く面ほど、外では青い光が当たる。inside は、屋内とみなす度合い。
fn inner(z: f32, inside: f32) -> vec3f {
    let n = vec3f(sqrt(max(1.0 - z * z, 0.0)) * normalize(setup.sun.xy + vec2f(1e-6, 0.0)).yx * vec2f(-1.0, 1.0), z);
    let around = gathered(0u, n) + gathered(9u, n);
    let back = probe[9].rgb * 0.282095 * 2.0;
    // 暗くなったら、部屋の照明の分を足す。照明の一つずつは計算せず、どの部屋も同じ明るさとみなす。
    let lamps = select(0.0, (1.0 - smoothstep(0.0, 0.16, setup.sun.z)) * setup.lamp_gain, setup.white == 0u);
    return (vec3f(1.0, 0.93, 0.84) * luminance(back) * 0.25 + vec3f(0.86, 0.92, 1.0) * ROOM * lamps * inside) / max(around, vec3f(1e-9));
}

// ---- 隅の暗がり ----

// 画素 p に写る点の、視点からの位置
fn point(p: vec2i) -> vec3f {
    let at = (vec2f(p) + 0.5) / vec2f(setup.size) * 2.0 - 1.0;
    return (setup.front.xyz + setup.right.xyz * at.x - setup.up.xyz * at.y) * away(p);
}

// 周りの面が、どれだけ空をさえぎっているかを、8方向に4点ずつ調べる
@fragment
fn corner(@builtin(position) at: vec4f) -> @location(0) vec4f {
    let p = vec2i(at.xy) * 2;
    let z = away(p);
    if z >= FAR { return vec4f(1.0, FAR, 1.0, 0.0); }
    let c = point(p);
    // 隣との差が小さい側から、面の向きを求める
    let l = c - point(p - vec2i(1, 0));
    let r = point(p + vec2i(1, 0)) - c;
    let u = c - point(p - vec2i(0, 1));
    let d = point(p + vec2i(0, 1)) - c;
    let n = normalize(cross(select(u, d, dot(d, d) < dot(u, u)), select(l, r, dot(r, r) < dot(l, l))));
    // 調べる広さ。遠くを見るときほど広くする。
    let reach = clamp(z * 0.08, 0.6, 12.0);
    let wide = min(reach / z / length(setup.up.xyz) * f32(setup.size.y) * 0.5, f32(setup.size.y) * 0.12);
    let cell = vec2u(at.xy) % 4u;
    let turn = f32((cell.x * 5u + cell.y * 7u + (cell.x ^ cell.y) * 3u) % 16u) / 16.0;
    let open = opening(c, n, turn);
    if wide < 3.0 { return vec4f(1.0, z, open, n.z); }
    var dark = 0.0;
    for (var k = 0; k < 8; k++) {
        let a = (f32(k) + turn) * 0.785398;
        let dir = vec2f(cos(a), sin(a));
        var top = 0.0;
        for (var s = 0; s < 4; s++) {
            let far = (f32(s) + 0.4 + 0.6 * fract(turn * 7.0 + f32(k) * 0.37)) / 4.0;
            let e = point(p + vec2i(dir * wide * far * far + sign(dir))) - c;
            let len = length(e);
            top = max(top, (dot(e, n) / max(len, 1e-5) - 0.08) * clamp(1.0 - len * len / (reach * reach), 0.0, 1.0));
        }
        dark += top;
    }
    return vec4f(clamp(1.0 - dark / 8.0 * 1.5, 0.0, 1.0), z, open, n.z);
}

// 向きを4×4画素ごとに変えて調べたむらを、同じ奥行きの画素と平均してならす
@fragment
fn smoothed(@builtin(position) at: vec4f) -> @location(0) vec4f {
    let size = vec2i(setup.size + 1u) / 2;
    let c = textureLoad(corners, vec2i(at.xy), 0);
    var sum = vec3f(0.0);
    var all = 0.0;
    for (var y = -2; y < 2; y++) {
        for (var x = -2; x < 2; x++) {
            let q = textureLoad(corners, clamp(vec2i(at.xy) + vec2i(x, y), vec2i(0), size - 1), 0);
            let w = max(0.0, 1.0 - abs(q.y - c.y) / (0.03 * c.y + 0.02)) + 1e-4;
            sum += q.xzw * w;
            all += w;
        }
    }
    sum /= all;
    return vec4f(sum.x, c.y, sum.yz);
}

// 位置 at（画素の中心が .5）での、隅の暗がり（x）、空と地面が見える割合（y）、面の向きの上下（z）
fn corner_at(at: vec2f) -> vec3f {
    let z = away(vec2i(at));
    if z >= FAR { return vec3f(1.0); }
    // corners は縦横が半分の画像なので、周りの4画素の値を混ぜて使う。
    // 奥行きが大きく違う画素は重み w を小さくし、手前の物の縁に、奥の暗がりがにじまないようにする。
    let size = vec2i(setup.size + 1u) / 2;
    let q = at * 0.5 - 0.5;
    let i = vec2i(floor(q));
    let f = q - floor(q);
    var sum = vec3f(0.0);
    var all = 0.0;
    for (var k = 0; k < 4; k++) {
        let o = vec2i(k & 1, k >> 1);
        let s = textureLoad(corners, clamp(i + o, vec2i(0), size - 1), 0);
        let near = mix(1.0 - f, f, vec2f(o));
        let w = near.x * near.y * max(0.0, 1.0 - abs(s.y - z) / (0.05 * z + 0.03)) + 1e-4;
        sum += s.xzw * w;
        all += w;
    }
    return sum / all;
}

// 位置 at の明るさ c から、空と地面からの光のうち、さえぎられて届かない分を除く。k は corner_at の値。
fn reaching(c: vec4f, k: vec3f) -> vec3f {
    return c.rgb * mix(vec3f(1.0), mix(inner(k.z, 1.0 - smoothstep(0.08, 0.32, k.y)), vec3f(1.0), k.y) * k.x, c.a);
}

@fragment
fn develop(@builtin(position) at: vec4f) -> @location(0) vec4f {
    var light: vec3f;
    if setup.size.x == setup.full.x {
        light = reaching(textureLoad(picture, vec2i(at.xy), 0), corner_at(at.xy));
    } else {
        // 小さく描いたときは、周りの画素を混ぜて画面の大きさに広げる。動いている間だけなので、隅の暗がりは奥行きの差を見ずに混ぜる。
        let size = vec2f(setup.size);
        let p = clamp(at.xy * size / vec2f(setup.full.xy), vec2f(1.0), size - 1.0);
        let c = textureSampleLevel(picture, smooth_, p / vec2f(textureDimensions(picture)), 0.0);
        light = reaching(c, textureSampleLevel(corners, smooth_, p * 0.5 / vec2f(textureDimensions(corners)), 0.0).xzw);
    }
    // 画面に表示する色（sRGB の 0〜1）を、そのまま書く。ほかの表示の fs_box などと同じ扱いにする。
    return vec4f(toned(light * exposed[0] * setup.exposure), 1.0);
}
