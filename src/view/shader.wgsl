// ふだんの3Dと平面を描くシェーダー。部材は、遠くの物なら直方体、近くの物ならクラスタ（三角形のまとまり）で描く。
//
// 位置は、視点からの差（rel）で計算する。敷地の座標のままだと、f32 の桁が足りずに頂点が揺れて見えるため。
// 視点と表示の条件。engine.rs の CameraUniform と、項目の順と大きさをそろえる。
// ortho は 0 なら透視投影、edges は輪郭線の濃さ、clip は表示する高さの範囲、dark は暗い背景か。
struct Camera {
    view_proj: mat4x4f,
    eye: vec3f, ortho: f32,
    dir: vec3f, edges: f32,
    clip: vec2f, dark: f32, pad: f32,
}
// 部材1つ。scene.rs の Instance と同じ並び。
struct Instance { center: vec3f, shape: u32, half: vec3f, style: u32, rot: vec4f }

@group(0) @binding(0) var<uniform> camera: Camera;
@group(0) @binding(1) var<storage, read> instances: array<Instance>;
@group(0) @binding(2) var<storage, read> boxes: array<u32>;
@group(0) @binding(3) var<storage, read> entries: array<vec2u>;
@group(0) @binding(4) var<storage, read> clusters: array<u32>;
@group(0) @binding(5) var<storage, read> looks: array<Look>;

// 頂点から画素へ渡す値。rel は視点からの差、style は engine.rs と同じビットの並び。
struct Varying {
    @builtin(position) clip: vec4f,
    @location(0) rel: vec3f,
    @location(1) @interpolate(flat) style: u32,
    // 直方体では面内の位置（-1〜1）、クラスタでは三角形の重心座標。輪郭線を描くのに使う。
    @location(2) at: vec3f,
    // 下位4ビットは、クラスタでは輪郭線を描く辺、直方体では 8。それより上は部材の番号。
    @location(3) @interpolate(flat) lines: u32,
    // 頂点の色。画像を貼る素材だけが使い、w が 1 になる。
    @location(4) tone: vec4f,
}

// n は部材の番号。頂点ごとに渡す値を増やさないように、輪郭線の印と同じ整数に入れる。
fn place(i: Instance, n: u32, local: vec3f, at: vec3f, lines: u32) -> Varying {
    let p = local * i.half;
    let t = cross(i.rot.xyz, p) + i.rot.w * p;
    // 先に視点を引くことで、敷地が広くても座標の丸め誤差を小さくする
    let rel = (i.center - camera.eye) + p + 2.0 * cross(i.rot.xyz, t);
    return Varying(camera.view_proj * vec4f(rel, 1.0), rel, i.style, at, lines | n << 4u, vec4f(0.0));
}

// 頂点データを読まずに、14頂点の三角形ストリップで直方体を描く
fn box_corner(v: u32, id: u32) -> Varying {
    // 3つの定数は、14個の頂点の x, y, z がそれぞれ正か負かを、1ビットずつ並べたもの
    let b = 1u << v;
    let corner = vec3f(
        select(-1.0, 1.0, (0x287au & b) != 0u),
        select(-1.0, 1.0, (0x02afu & b) != 0u),
        select(-1.0, 1.0, (0x31e3u & b) != 0u),
    );
    var i = instances[id];
    if (i.style & 0xffu) == 5u {
        // 簡略化した壁には開口がないので、窓を壁の表面より少し外へ出して見えるようにする
        i.half.y *= 2.3;
    }
    return place(i, id, corner, corner, 8u);
}

// クラスタの先頭48語にある、v 番目のバイト。下位7ビットが頂点の番号、最上位のビットが輪郭線を描く辺の印。
// 頂点は48語の後ろに、1つにつき2語（頂点の色があれば3語）で続く。
fn index_byte(base: u32, v: u32) -> u32 {
    return (clusters[base + v / 4u] >> (8u * (v % 4u))) & 0xffu;
}

// n 番目に描くクラスタの、clusters の中での先頭。entries の上の3ビットは、三角形を減らした段。
fn base_of(n: u32) -> u32 { return (entries[n].y & 0x1fffffffu) * 256u; }

// 形状の種類が何万あっても、描画命令は1回で済む
fn cluster_vertex(v: u32, n: u32) -> Varying { return cluster_point(index_byte(base_of(n), v) & 127u, n); }

// n 番目に描くクラスタの、k 番目の頂点
fn cluster_point(k: u32, n: u32) -> Varying {
    let e = entries[n];
    var i = instances[e.x];
    let toned = (i.style & 0x1000u) != 0u;
    let at = base_of(n) + 48u + k * select(2u, 3u, toned);
    let xy = unpack2x16snorm(clusters[at]);
    let zm = clusters[at + 1u];
    // 枠・ガラス・ドアは、部材の色ではなく素材の色で描く
    let material = zm >> 16u;
    if material == MAT_INNER { i.style |= 0x800u; } else if material != MAT_BASE { i.style = (i.style & 0xffffff00u) | row_of(material); }
    var out = place(i, e.x, vec3f(xy, unpack2x16snorm(zm).x), vec3f(0.0), 0u);
    let level = e.y >> 29u;
    let pattern = looks[i.style & 0xffu].pattern;
    if level > 0u && (pattern == PAT_WINDOW || pattern == PAT_GLASS || pattern == PAT_FROST) {
        // 三角形を減らすと、窓のすぐ前にある壁が、窓の面より奥へずれることがある。窓の深度だけを、ずれの分だけ奥へ動かす。
        let far = out.rel * (1.0 + LOOSE[level] * length(i.half) / max(length(out.rel), 0.1));
        let p = camera.view_proj * vec4f(far, 1.0);
        out.clip.z = p.z / p.w * out.clip.w;
    }
    if toned && looks[row_of(material)].base != 0u { out.tone = vec4f(unpack4x8unorm(clusters[at + 2u]).rgb, 1.0); }
    return out;
}

// 輪郭線を描くための値を加えたもの
fn cluster_corner(v: u32, n: u32) -> Varying {
    var out = cluster_vertex(v, n);
    let base = base_of(n);
    let t = v / 3u * 3u;
    out.lines |= (index_byte(base, t) >> 7u) | ((index_byte(base, t + 1u) >> 7u) << 1u) | ((index_byte(base, t + 2u) >> 7u) << 2u);
    let k = v % 3u;
    out.at = vec3f(f32(k == 0u), f32(k == 1u), f32(k == 2u));
    return out;
}

@vertex
fn vs_box(@builtin(vertex_index) v: u32, @builtin(instance_index) n: u32) -> Varying { return box_corner(v, boxes[n]); }

@vertex
fn vs_cluster(@builtin(vertex_index) v: u32, @builtin(instance_index) n: u32) -> Varying { return cluster_corner(v, n); }

// 輪郭線の濃さ。部材が画面上で小さいときは、線で塗りつぶさないように薄くする。
fn outline(in: Varying) -> f32 {
    let w = fwidth(in.at);
    if (in.lines & 15u) == 8u {
        let a = abs(in.at);
        let d = (1.0 - a) / max(w, vec3f(1e-6));
        // 3方向のうち1つは面の向きそのものなので除き、残り2方向の近い方を使う
        var near = min(d.y, d.z);
        var wide = max(w.y, w.z);
        if a.y >= a.x && a.y >= a.z { near = min(d.x, d.z); wide = max(w.x, w.z); }
        else if a.z >= a.x { near = min(d.x, d.y); wide = max(w.x, w.y); }
        return (1.0 - smoothstep(0.6, 1.6, near)) * (1.0 - smoothstep(0.1, 0.5, wide));
    }
    // 三角形では、重心座標の各成分が、向かいの辺までの距離に比例する
    let d = in.at / max(w, vec3f(1e-6));
    var near = 9.0;
    var wide = 0.0;
    if (in.lines & 1u) != 0u { near = min(near, d.z); }
    if (in.lines & 2u) != 0u { near = min(near, d.x); }
    if (in.lines & 4u) != 0u { near = min(near, d.y); }
    wide = max(w.x, max(w.y, w.z));
    return (1.0 - smoothstep(0.6, 1.6, near)) * (1.0 - smoothstep(0.15, 0.6, wide));
}

// 間隔 size で並ぶ、幅 w の線の濃さ。px は1画素の大きさ（m）で、細かすぎる線は薄くして、ちらつきを防ぐ。
fn ruled(v: f32, size: f32, w: f32, px: f32) -> f32 {
    if size <= 0.0 { return 0.0; }
    let r = abs(fract(v / size + 0.5) - 0.5) * size;
    let half = max(w, px) * 0.5;
    return (1.0 - smoothstep(half, half + px, r)) * clamp((size / px - 3.0) / 5.0, 0.0, 1.0);
}

// 目地や板の継ぎ目の濃さ
fn joints(l: Look, uv: vec2f, px: f32) -> f32 {
    let j = l.joint;
    switch l.pattern {
        // れんがと、下から重ねる板は、1段ごとに半分ずらす
        case PAT_BRICK, PAT_SHINGLE: {
            let row = floor(uv.y / max(j.y, 0.001));
            let shift = j.x * 0.5 * (row - 2.0 * floor(row / 2.0));
            return max(ruled(uv.y, j.y, 0.008, px), ruled(uv.x + shift, j.x, 0.008, px));
        }
        case PAT_SEAM: { return ruled(uv.x, j.x, 0.02, px); }
        case PAT_CORRUGATE: { return ruled(uv.x, j.x, j.x * 0.3, px) * 0.8; }
        case PAT_KAWARA: { return max(ruled(uv.y, j.y, 0.02, px), ruled(uv.x, j.x, 0.03, px) * 0.6); }
        case PAT_TATAMI: { return ruled(uv.x, j.x, 0.05, px); }
        case PAT_STONE: { return max(ruled(uv.y, j.x * 0.6, 0.02, px), ruled(uv.x + floor(uv.y / (j.x * 0.6)) * j.x * 0.37, j.x, 0.02, px)); }
        case PAT_CONCRETE, PAT_TILE, PAT_PLANK, PAT_MARBLE, PAT_GRANITE: { return max(ruled(uv.x, j.x, 0.005, px), ruled(uv.y, j.y, 0.005, px)); }
        default: { return 0.0; }
    }
}

// 光の来る向きと、日光が届く割合。影を付けるときは、面ごとに shade.wgsl が書き換える。
var<private> sun_from = vec3f(-0.352, -0.616, 0.704);
var<private> sun_share = 1.0;
// 日陰で、面の向きによって付ける明るさの差
var<private> sun_fill = 0.0;

// 面の色を決める：仕上げ、目地、選択の色、簡単な日当たり、輪郭線。front が false なら、切断面から見えた裏側。
fn shade(in: Varying, front: bool) -> vec4f {
    var n = normalize(cross(dpdx(in.rel), dpdy(in.rel)));
    let line = outline(in);
    let view = select(in.rel, camera.dir, camera.ortho > 0.0);
    n = select(n, -n, dot(n, view) > 0.0);
    var l = looks[in.style & 0xffu];
    if l.inner != 0u {
        // 壁では内側の面、床と屋根では下の面に、もう1つの仕上げを使う
        let kind = (in.style >> 16u) & 31u;
        let flat = kind == ROLE_FLOOR || kind == ROLE_ROOF || kind == ROLE_CEILING;
        if (in.style & 0x800u) != 0u || ((in.lines & 15u) == 8u && kind == ROLE_WALL && in.at.y > 0.9995) || (flat && n.z < -0.3) { l = looks[l.inner]; }
    }
    var base = select(l.rgb, in.tone.rgb, in.tone.w > 0.5);
    let px = max(length(dpdx(in.rel)), length(dpdy(in.rel)));
    if l.joint.x + l.joint.y > 0.0 {
        // 目地のある面だけ、部材の座標での位置と向きを求め直す
        let i = instances[in.lines >> 4u];
        let back = vec4f(-i.rot.xyz, i.rot.w);
        base *= 1.0 - 0.42 * joints(l, on_face(turn(back, in.rel + (camera.eye - i.center)), turn(back, n)), px);
    }
    if (in.style & 0x100u) != 0u { base = mix(base, vec3f(0.96, 0.17, 0.09), 0.82); }
    else if (in.style & 0x200u) != 0u { base = mix(base, vec3f(1.0, 0.62, 0.48), 0.38); }
    if !front {
        // 切断面から見える裏面は塗りつぶし、切り口として見せる。選んだ部材は赤のまま塗り、平面でも見分けられるようにする。
        if (in.style & 0x100u) != 0u { return vec4f(base * 0.9, 1.0); }
        // 暗い背景では、切り口が背景に紛れないように明るく塗る
        if camera.dark > 0.0 { return vec4f(mix(base * 0.6, vec3f(0.86, 0.88, 0.92), 0.6), 1.0); }
        return vec4f(mix(base * 0.35, vec3f(0.12, 0.14, 0.18), 0.5), 1.0);
    }
    let sun = max(dot(n, sun_from), 0.0) * sun_share + sun_fill * (0.5 + 0.5 * dot(n, vec3f(-0.352, -0.616, 0.704)));
    let sky = 0.5 + 0.5 * n.z;
    let color = base * (0.30 + 0.25 * sky + 0.55 * sun);
    let edge = select(color * 0.25, color * 0.35 + 0.42, camera.dark > 0.0 && camera.ortho > 0.0);
    return vec4f(mix(color, edge, line * camera.edges), 1.0);
}

@fragment
fn fs(in: Varying) -> @location(0) vec4f { return shade(in, true); }

// 色と、書き換えた深度
struct Cut {
    @location(0) color: vec4f,
    @builtin(frag_depth) depth: f32,
}

// 高さの範囲で切断するとき。切り取った先に見える裏面を、切り口として塗る。
// 壁の底と床の上面のように同じ高さの面があると、描く順番によって切り口が消えるので、
// 裏面を高さにして5mmだけ手前に寄せる。最も薄い面材（9mm）より小さくし、表の面とは逆転させない。
@fragment
fn fs_clip(in: Varying, @builtin(front_facing) front: bool) -> Cut { return cut_at(in, front); }

// 高さの範囲の外を捨て、裏面なら深度を手前に寄せる
fn cut_at(in: Varying, front: bool) -> Cut {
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

// 色と、塗る標本の番号（ビットの並び）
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
fn fs_glass_clip(in: Varying) -> Glass { return glass_at(in); }

// 高さの範囲で切断しているときの、ガラス
fn glass_at(in: Varying) -> Glass {
    let color = shade(in, true);
    let z = in.rel.z + camera.eye.z;
    if z < camera.clip.x || z > camera.clip.y { discard; }
    return glass(color);
}
