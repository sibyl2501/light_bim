struct Camera {
    view_proj: mat4x4f,
    eye: vec3f, ortho: f32,
    dir: vec3f, edges: f32,
    clip: vec2f, pad: vec2f,
}
struct Instance { center: vec3f, shape: u32, half: vec3f, style: u32, rot: vec4f }

@group(0) @binding(0) var<uniform> camera: Camera;
@group(0) @binding(1) var<storage, read> instances: array<Instance>;
@group(0) @binding(2) var<storage, read> boxes: array<u32>;
@group(0) @binding(3) var<storage, read> entries: array<vec2u>;
@group(0) @binding(4) var<storage, read> clusters: array<u32>;

struct Varying {
    @builtin(position) clip: vec4f,
    @location(0) rel: vec3f,
    @location(1) @interpolate(flat) style: u32,
    // 直方体では面内の位置（-1〜1）、クラスタでは三角形の重心座標。輪郭線を描くのに使う。
    @location(2) at: vec3f,
    // クラスタだけ：輪郭線を描く辺。直方体では 8。
    @location(3) @interpolate(flat) lines: u32,
}

fn place(i: Instance, local: vec3f, at: vec3f, lines: u32) -> Varying {
    let p = local * i.half;
    let t = cross(i.rot.xyz, p) + i.rot.w * p;
    // 先に視点を引くことで、敷地が広くても座標の丸め誤差を小さくする
    let rel = (i.center - camera.eye) + p + 2.0 * cross(i.rot.xyz, t);
    return Varying(camera.view_proj * vec4f(rel, 1.0), rel, i.style, at, lines);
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
    if (i.style & 0xffu) == 5u {
        // 簡略化した壁には開口がないので、窓を壁の表面より少し外へ出して見えるようにする
        i.half.y *= 2.3;
    }
    return place(i, corner, corner, 8u);
}

fn index_byte(base: u32, v: u32) -> u32 {
    return (clusters[base + v / 4u] >> (8u * (v % 4u))) & 0xffu;
}

// 形状の種類が何万あっても、描画命令は1回で済む
@vertex
fn vs_cluster(@builtin(vertex_index) v: u32, @builtin(instance_index) n: u32) -> Varying {
    let e = entries[n];
    let base = e.y * 256u;
    let at = base + 48u + (index_byte(base, v) & 127u) * 2u;
    let xy = unpack2x16snorm(clusters[at]);
    let z = unpack2x16snorm(clusters[at + 1u]).x;
    let t = v / 3u * 3u;
    let lines = (index_byte(base, t) >> 7u) | ((index_byte(base, t + 1u) >> 7u) << 1u)
        | ((index_byte(base, t + 2u) >> 7u) << 2u);
    let k = v % 3u;
    let bary = vec3f(f32(k == 0u), f32(k == 1u), f32(k == 2u));
    var i = instances[e.x];
    // 枠・ガラス・ドアは、部材の色ではなく素材の色で描く
    let material = clusters[at + 1u] >> 16u;
    if material != 0u { i.style = (i.style & 0xffffff00u) | (20u + material); }
    return place(i, vec3f(xy, z), bary, lines);
}

const COLORS = array<vec3f, 40>(
    vec3f(0.62, 0.62, 0.60), vec3f(0.95, 0.93, 0.80), vec3f(0.80, 0.78, 0.74),
    vec3f(0.58, 0.57, 0.55), vec3f(0.55, 0.33, 0.27), vec3f(0.34, 0.50, 0.60),
    vec3f(0.55, 0.40, 0.26), vec3f(0.72, 0.56, 0.38), vec3f(0.24, 0.33, 0.45),
    vec3f(0.90, 0.92, 0.93), vec3f(0.38, 0.40, 0.42), vec3f(0.35, 0.52, 0.42),
    vec3f(0.75, 0.25, 0.20), vec3f(0.60, 0.60, 0.60), vec3f(0.60, 0.60, 0.60),
    vec3f(0.60, 0.60, 0.60),
    // 16〜20：木、コンクリート、鉄骨、面材、基礎
    vec3f(0.84, 0.64, 0.40), vec3f(0.74, 0.74, 0.71), vec3f(0.60, 0.27, 0.21),
    vec3f(0.88, 0.77, 0.57), vec3f(0.60, 0.61, 0.62),
    // 21〜23：建具の枠、ガラス、ドア
    vec3f(0.30, 0.32, 0.34), vec3f(0.38, 0.60, 0.70), vec3f(0.62, 0.42, 0.25),
    // 24〜：仕上げ（doc.rs の FINISHES と同じ順）
    vec3f(0.93, 0.93, 0.91), vec3f(0.80, 0.80, 0.78), vec3f(0.62, 0.30, 0.22),
    vec3f(0.66, 0.44, 0.25), vec3f(0.16, 0.17, 0.18), vec3f(0.72, 0.74, 0.76),
    vec3f(0.78, 0.70, 0.56), vec3f(0.36, 0.38, 0.41), vec3f(0.60, 0.40, 0.26),
    vec3f(0.28, 0.46, 0.38), vec3f(0.36, 0.52, 0.24), vec3f(0.20, 0.32, 0.50),
    vec3f(0.60, 0.60, 0.60), vec3f(0.60, 0.60, 0.60), vec3f(0.60, 0.60, 0.60),
    vec3f(0.60, 0.60, 0.60),
);

// 輪郭線の濃さ。部材が画面上で小さいときは、線で塗りつぶさないよう薄くする。
fn outline(in: Varying) -> f32 {
    let w = fwidth(in.at);
    if in.lines == 8u {
        let a = abs(in.at);
        let d = (1.0 - a) / max(w, vec3f(1e-6));
        // 3方向のうち1つは面の向きそのものなので除き、残り2方向の近い方を採る
        var near = min(d.y, d.z);
        var wide = max(w.y, w.z);
        if a.y >= a.x && a.y >= a.z { near = min(d.x, d.z); wide = max(w.x, w.z); }
        else if a.z >= a.x { near = min(d.x, d.y); wide = max(w.x, w.y); }
        return (1.0 - smoothstep(0.6, 1.6, near)) * (1.0 - smoothstep(0.1, 0.5, wide));
    }
    let d = in.at / max(w, vec3f(1e-6));
    var near = 9.0;
    var wide = 0.0;
    if (in.lines & 1u) != 0u { near = min(near, d.z); }
    if (in.lines & 2u) != 0u { near = min(near, d.x); }
    if (in.lines & 4u) != 0u { near = min(near, d.y); }
    wide = max(w.x, max(w.y, w.z));
    return (1.0 - smoothstep(0.6, 1.6, near)) * (1.0 - smoothstep(0.15, 0.6, wide));
}

fn shade(in: Varying, front: bool) -> vec4f {
    var n = normalize(cross(dpdx(in.rel), dpdy(in.rel)));
    let line = outline(in);
    let view = select(in.rel, camera.dir, camera.ortho > 0.0);
    n = select(n, -n, dot(n, view) > 0.0);
    var base = COLORS[min(in.style & 0xffu, 39u)];
    if (in.style & 0x100u) != 0u { base = mix(base, vec3f(0.08, 0.42, 0.95), 0.62); }
    else if (in.style & 0x200u) != 0u { base = mix(base, vec3f(0.35, 0.65, 1.0), 0.35); }
    if !front {
        // 切断面から見える裏面は塗りつぶし、切り口として見せる
        return vec4f(mix(base * 0.35, vec3f(0.12, 0.14, 0.18), 0.5), 1.0);
    }
    let sun = max(dot(n, normalize(vec3f(-0.4, -0.7, 0.8))), 0.0);
    let sky = 0.5 + 0.5 * n.z;
    let color = base * (0.30 + 0.25 * sky + 0.55 * sun);
    return vec4f(mix(color, color * 0.25, line * camera.edges), 1.0);
}

@fragment
fn fs(in: Varying) -> @location(0) vec4f {
    return shade(in, true);
}

struct Cut {
    @location(0) color: vec4f,
    @builtin(frag_depth) depth: f32,
}

// 高さの範囲で切断するとき。切り取った先に見える裏面を、切り口として塗る。
// 壁の底と床の上面のように同じ高さの面があると、描く順番によって切り口が消えるので、
// 裏面を高さにして5mmだけ手前に寄せる。最も薄い面材（9mm）より小さくし、表の面とは逆転させない。
@fragment
fn fs_clip(in: Varying, @builtin(front_facing) front: bool) -> Cut {
    let color = shade(in, front);
    let z = in.rel.z + camera.eye.z;
    if z < camera.clip.x || z > camera.clip.y { discard; }
    var depth = in.clip.z;
    if !front {
        let along = select(in.rel, camera.dir, camera.ortho > 0.0);
        let t = min(0.005 / max(abs(along.z), 1e-6), 0.05 / max(length(along), 1e-6));
        let p = camera.view_proj * vec4f(in.rel - along * t, 1.0);
        depth = clamp(p.z / p.w, 0.0, 1.0);
    }
    return Cut(color, depth);
}

struct Glass {
    @location(0) color: vec4f,
    @builtin(sample_mask) mask: u32,
}

// ガラスは、1画素4標本のうち2つだけを塗って半透明に見せる。奥行き順の並べ替えが要らない。
// 0番の標本は塗らないので、隠れた部材の判定ではガラスの奥まで見える。
fn glass(color: vec4f) -> Glass {
    return Glass(color, 10u);
}

@fragment
fn fs_glass(in: Varying) -> Glass {
    return glass(shade(in, true));
}

@fragment
fn fs_glass_clip(in: Varying) -> Glass {
    let color = shade(in, true);
    let z = in.rel.z + camera.eye.z;
    if z < camera.clip.x || z > camera.clip.y { discard; }
    return glass(color);
}
