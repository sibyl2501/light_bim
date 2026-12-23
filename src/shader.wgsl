struct Camera { view_proj: mat4x4f, eye: vec3f, pad: f32 }
struct Instance { center: vec3f, yaw: f32, half: vec3f, tag: u32 }

@group(0) @binding(0) var<uniform> camera: Camera;
@group(0) @binding(1) var<storage, read> instances: array<Instance>;
@group(0) @binding(2) var<storage, read> boxes: array<u32>;
@group(0) @binding(3) var<storage, read> entries: array<vec2u>;
@group(0) @binding(4) var<storage, read> clusters: array<u32>;

struct Varying {
    @builtin(position) clip: vec4f,
    @location(0) rel: vec3f,
    @location(1) @interpolate(flat) kind: u32,
}

fn place(i: Instance, local: vec3f) -> Varying {
    let p = local * i.half;
    let s = sin(i.yaw);
    let c = cos(i.yaw);
    // 先に視点を引くことで、敷地が広くても座標の丸め誤差を小さくする
    let rel = (i.center - camera.eye) + vec3f(c * p.x - s * p.y, s * p.x + c * p.y, p.z);
    return Varying(camera.view_proj * vec4f(rel, 1.0), rel, i.tag >> 28u);
}

// 頂点データを読まずに、14頂点の三角形ストリップで直方体を描く
@vertex
fn vs_box(@builtin(vertex_index) v: u32, @builtin(instance_index) n: u32) -> Varying {
    let b = 1u << v;
    let corner = vec3f(
        select(-1.0, 1.0, (0x287au & b) != 0u),
        select(-1.0, 1.0, (0x02afu & b) != 0u),
        select(-1.0, 1.0, (0x31e3u & b) != 0u),
    );
    var i = instances[boxes[n]];
    if (i.tag >> 28u) == 5u {
        // 簡略化した壁には開口がないので、窓を壁の表面より少し外へ出して見えるようにする
        i.half.y *= 2.3;
    }
    return place(i, corner);
}

// 形状の種類が何万あっても、描画命令は1回で済む
@vertex
fn vs_cluster(@builtin(vertex_index) v: u32, @builtin(instance_index) n: u32) -> Varying {
    let e = entries[n];
    let base = e.y * 256u;
    let index = (clusters[base + v / 4u] >> (8u * (v % 4u))) & 0xffu;
    let at = base + 48u + index * 2u;
    let xy = unpack2x16snorm(clusters[at]);
    let z = unpack2x16snorm(clusters[at + 1u]).x;
    return place(instances[e.x], vec3f(xy, z));
}

const COLORS = array<vec3f, 13>(
    vec3f(0.62, 0.62, 0.60), vec3f(0.95, 0.93, 0.80), vec3f(0.80, 0.78, 0.74),
    vec3f(0.58, 0.57, 0.55), vec3f(0.55, 0.33, 0.27), vec3f(0.34, 0.50, 0.60),
    vec3f(0.55, 0.40, 0.26), vec3f(0.72, 0.56, 0.38), vec3f(0.24, 0.33, 0.45),
    vec3f(0.90, 0.92, 0.93), vec3f(0.38, 0.40, 0.42), vec3f(0.35, 0.52, 0.42),
    vec3f(0.75, 0.25, 0.20),
);

@fragment
fn fs(in: Varying) -> @location(0) vec4f {
    var n = normalize(cross(dpdx(in.rel), dpdy(in.rel)));
    n = select(n, -n, dot(n, in.rel) > 0.0);
    let sun = max(dot(n, normalize(vec3f(-0.4, -0.7, 0.8))), 0.0);
    let sky = 0.5 + 0.5 * n.z;
    let color = COLORS[in.kind] * (0.30 + 0.25 * sky + 0.55 * sun);
    return vec4f(color, 1.0);
}
