// 空の全方向の明るさを、向きごとに引ける少ない数の係数（2次までの球面調和関数）にまとめる。
// probe の 0〜8 は雲も含めた空から、9〜17 は日の当たった地面からの照り返し。
@group(0) @binding(0) var<uniform> setup: Setup;
@group(0) @binding(1) var<storage, read> sky_table: array<vec4f>;
@group(0) @binding(2) var<storage, read> looks: array<Look>;
@group(0) @binding(3) var<storage, read_write> probe: array<vec4f>;

fn noise(p: vec3f) -> f32 { return noise_at(p); }

// 向き d から来る光 c を、係数に足す。y は、向き d での9つの球面調和関数の値。
fn add(at: u32, d: vec3f, c: vec3f) {
    let y = array<f32, 9>(0.282095, 0.488603 * d.y, 0.488603 * d.z, 0.488603 * d.x,
        1.092548 * d.x * d.y, 1.092548 * d.y * d.z, 0.315392 * (3.0 * d.z * d.z - 1.0), 1.092548 * d.x * d.z, 0.546274 * (d.x * d.x - d.y * d.y));
    for (var k = 0u; k < 9u; k++) { probe[at + k] += vec4f(c * y[k], 0.0); }
}

@compute @workgroup_size(1)
fn main() {
    for (var k = 0u; k < 18u; k++) { probe[k] = vec4f(0.0); }
    // 半球を、高さ（sin）と方位で等分する。どの区画も同じ広さになる。
    let n = vec2u(48u, 16u);
    let area = 2.0 * PI / f32(n.x * n.y);
    var level = vec3f(0.0);
    for (var j = 0u; j < n.y; j++) {
        for (var i = 0u; i < n.x; i++) {
            let z = (f32(j) + 0.5) / f32(n.y);
            let a = (f32(i) + 0.5) / f32(n.x) * 2.0 * PI;
            let d = vec3f(sqrt(1.0 - z * z) * vec2f(cos(a), sin(a)), z);
            let c = clouds(d, sky(d));
            add(0u, d, c * area);
            level += c * z * area;
        }
    }
    // 地面の色と、街や庭の平均的な明るさ（反射率 0.2）の中間で照り返すとみなす
    let base = mix(looks[setup.ground_look].rgb, vec3f(0.2), 0.5);
    let back = base / PI * (level + setup.sunlight * max(setup.sun.z, 0.0));
    for (var j = 0u; j < n.y; j++) {
        for (var i = 0u; i < n.x; i++) {
            let z = -(f32(j) + 0.5) / f32(n.y);
            let a = (f32(i) + 0.5) / f32(n.x) * 2.0 * PI;
            add(9u, vec3f(sqrt(1.0 - z * z) * vec2f(cos(a), sin(a)), z), back * area);
        }
    }
}
