// ---- 露出と階調の変換。レンダリング（finish.wgsl）と、動かしている間の3D（develop.wgsl）で共通 ----
// 使う側は、setup（size、dusk、vivid）と、画素の明るさと距離を返す seen(位置) を用意する。

fn luminance(c: vec3f) -> f32 { return dot(c, vec3f(0.2126, 0.7152, 0.0722)); }

// 露出を決めるときの、明るい方から数えた画素の割合と、そこに許す明るさ（白く飛び始めるのは 2 前後）
const BRIGHT = 0.04;
const WHITE = 1.8;

// 明るさを4分の1段ごとに数えたもの
var<private> count: array<f32, 128>;

// 明るさを測る点。画面の横72、縦48に分けた (x, y) 番目の、明るさ（対数）、重み、15mより遠い物か空なら 1。
fn spot(x: u32, y: u32) -> vec3f {
    let s = seen(vec2u((x * 2u + 1u) * setup.size.x / 144u, (y * 2u + 1u) * setup.size.y / 96u));
    // 中央の重みを大きく、空の重みを小さくする
    let c = 1.0 - 0.6 * length(vec2f(f32(x) / 71.0, f32(y) / 47.0) - 0.5);
    return vec3f(log2(max(luminance(s.rgb), 1e-5)), c * select(1.0, 0.35, s.w > 9e3), f32(s.w > 15.0));
}

fn step_of(l: f32) -> u32 { return u32(clamp((l + 18.0) * 4.0, 0.0, 127.0)); }

// 全部の点を順に測り、露出を決める
fn metered() -> f32 {
    var all = vec3f(0.0);
    for (var y = 0u; y < 48u; y++) {
        for (var x = 0u; x < 72u; x++) {
            let s = spot(x, y);
            all += vec3f(s.x * s.y, s.yz);
            count[step_of(s.x)] += 1.0;
        }
    }
    return exposure_for(all.x, all.y, all.z);
}

// 明るさ（対数）に重みを掛けた合計 sum、重みの合計 n、遠い点の数 far、count から、露出を決める
fn exposure_for(sum: f32, n: f32, far: f32) -> f32 {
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
    return k;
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

// 光の強さから、画面に出す色を求める
fn toned(light: vec3f) -> vec3f {
    // 明るさを変えずに、灰色からの離れ方だけを変える
    let c = agx(light);
    let gray = vec3f(luminance(c));
    return clamp(gray + (c - gray) * setup.vivid, vec3f(0.0), vec3f(1.0));
}
