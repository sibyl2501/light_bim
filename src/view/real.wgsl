// 動かしている間の3Dを、レンダリングに近い見た目で描く。
// 頂点の処理は shader.wgsl、素材と空の計算は look/ の surface.wgsl と sky.wgsl を使い、光は、太陽の影と、空と地面からの光の平均で近似する。

// 光の条件。daylight.rs の Setup と、項目の順と大きさをそろえる。
struct Setup {
    sun: vec3f, sun_size: f32,
    sunlight: vec3f, ground: f32,
    white: u32, clouds: f32, lamp_gain: f32, ground_look: u32,
    size: vec2u, exposure: f32, vivid: f32,
    // blend は、露出を前のコマの値から今の値へ近づける割合。town は、想像の建物の番号が tags の何番目から始まるか。
    dusk: f32, blend: f32, town: u32, pad: u32,
    core: vec4f,
    // 視線と、画面の右端と上端までの向き
    front: vec4f, right: vec4f, up: vec4f,
    // 影の画像の、横と縦の向き
    across: vec4f, along: vec4f,
    // 影の画像ごとの、写した範囲の中心（視点からの差）と、幅の半分（m）。幅が 0 なら、まだない。
    maps: array<vec4f, 4>,
    // 画面の大きさ。size は、そのうち描いた大きさ。
    full: vec4u,
    // 空の向きと、その深度の画像が写した範囲。並びは maps と同じ。
    ways: array<vec4f, 12>,
    open: array<vec4f, 12>,
}

@group(1) @binding(0) var<uniform> setup: Setup;
@group(1) @binding(1) var<storage, read> sky_table: array<vec4f>;
// 部材ごとに決まる番号
@group(1) @binding(2) var<storage, read> tags: array<u32>;
// 空からの光と、地面からの照り返し（probe.wgsl）
@group(1) @binding(3) var<storage, read> probe: array<vec4f>;
@group(1) @binding(4) var sun_maps: texture_depth_2d_array;
@group(1) @binding(5) var nearer: sampler_comparison;

// ---- look/ の計算に渡すもの ----

var<private> tag_from = 0u;
fn tag(item: u32) -> u32 {
    if item == BOX { return 0u; }
    return tags[item + tag_from];
}
fn half_of(item: u32) -> vec3f { return instances[item].half; }

// 1画素より細かいむらは平均の値にして、動かしたときのちらつきを防ぐ
fn noise(p: vec3f) -> f32 {
    let w = fwidth(p);
    let k = 1.0 - smoothstep(0.3, 0.9, max(w.x, max(w.y, w.z)));
    if k <= 0.0 { return 0.5; }
    return mix(0.5, noise_at(p), k);
}
fn coarse(p: vec2f) -> bool {
    let w = fwidth(p);
    return max(w.x, w.y) > 0.6;
}
// 1画素より細い目地は、1画素の幅にして、その分だけ薄くする
fn grid_line(v: f32, size: f32, width: f32) -> f32 {
    let r = abs(fract(v / size + 0.5) - 0.5) * size;
    let px = fwidth(v);
    let w = max(width, px);
    return (1.0 - smoothstep(w * 0.5, w, r)) * width / w;
}

// ---- 光 ----

// 点 rel（視点からの差）に、日光が届く割合。細かい影の画像から順に、その点が写っているものを使う。soft なら、縁をぼかす。
fn sunlit(rel: vec3f, n: vec3f, soft: bool) -> f32 {
    let texel = 1.0 / f32(textureDimensions(sun_maps).x);
    for (var k = 0u; k < 4u; k++) {
        let m = setup.maps[k];
        if m.w <= 0.0 { continue; }
        // 面が自分の影に入らないように、面から少し浮かせる
        let q = rel + n * m.w * texel * 3.0 - m.xyz;
        let at = vec2f(dot(q, setup.across.xyz), dot(q, setup.along.xyz)) / m.w;
        if max(abs(at.x), abs(at.y)) > 0.985 { continue; }
        let uv = vec2f(at.x, -at.y) * 0.5 + 0.5;
        let z = -dot(q, setup.sun) / (m.w * 6.0) + 0.5;
        if !soft { return textureSampleCompareLevel(sun_maps, nearer, uv, k, z); }
        // 4点の比較を、それぞれ隣の画素と混ぜて、縁をぼかす
        let r = texel * 0.75;
        return 0.25 * (textureSampleCompareLevel(sun_maps, nearer, uv + vec2f(-r, -r * 0.4), k, z)
            + textureSampleCompareLevel(sun_maps, nearer, uv + vec2f(r * 0.4, -r), k, z)
            + textureSampleCompareLevel(sun_maps, nearer, uv + vec2f(r, r * 0.4), k, z)
            + textureSampleCompareLevel(sun_maps, nearer, uv + vec2f(-r * 0.4, r), k, z));
    }
    return 1.0;
}

// 向き r に見える、空か地面の明るさ
fn around(r: vec3f) -> vec3f {
    let up = clouds(r, sky(vec3f(r.xy, max(r.z, 0.0))));
    let down = gathered(9u, vec3f(0.0, 0.0, -1.0));
    return mix(down, up, smoothstep(-0.03, 0.03, r.z));
}

// 遠くの物は、空気の分だけ地平線の空の色に近づける（trace.wgsl の path と同じ式）
fn hazy(c: vec3f, rel: vec3f) -> vec3f {
    let t = length(rel);
    let far = 1.0 - exp(-max(t - 60.0, 0.0) / 2600.0 * clamp(setup.sun_size / 0.0047 - 1.0, 0.0, 4.0));
    return mix(c, sky(normalize(vec3f(rel.xy, 0.03 * t))), far);
}

// 面の明るさ。w は、そのうち空と地面からの光の割合で、さえぎられる分を後で除くのに使う（develop.wgsl）。flat_ は凹凸を付ける前の向き。
fn lit(rel: vec3f, n: vec3f, flat_: vec3f, s: Surface, leaf: bool) -> vec4f {
    // つやのある面には、空と地面が映る。粗い面ほど、ぼけて平均の明るさに近づく。
    let r = reflect(normalize(rel), n);
    var mirror = gathered(0u, r) + gathered(9u, r);
    if s.rough < 0.55 { mirror = mix(around(r), mirror, smoothstep(0.05, 0.55, s.rough)); }
    return shaded(rel, n, flat_, s, leaf, mirror, true);
}

// mirror は、面に映る明るさ。soft_sun は、影の縁をぼかすか。
fn shaded(rel: vec3f, n: vec3f, flat_: vec3f, s: Surface, leaf: bool, mirror: vec3f, soft_sun: bool) -> vec4f {
    let v = -normalize(rel);
    var direct = vec3f(0.0);
    let through = s.rgb * select(vec3f(0.95, 0.95, 0.42), vec3f(0.92, 0.86, 0.90), s.rgb.b > 0.35);
    let facing = dot(flat_, setup.sun);
    if setup.sun.z > 0.0 && (facing > 0.0 || leaf) {
        let sun = sunlit(rel, select(-flat_, flat_, facing > 0.0), soft_sun) * setup.sunlight;
        if facing > 0.0 { direct = evaluate(s, n, v, setup.sun).value * sun; } else { direct = through / PI * -facing * sun; }
    }
    let base = s.rgb * (1.0 - s.metal);
    var soft = base * (gathered(0u, n) + gathered(9u, n));
    if leaf { soft = soft * 0.7 + through * (gathered(0u, -n) + gathered(9u, -n)) * 0.3; }
    let f = fresnel(mix(vec3f(0.04), s.rgb, s.metal), max(dot(n, v), 0.0)) * (1.0 - 0.75 * s.rough * (1.0 - s.metal));
    soft = soft * (1.0 - f) + mirror * f;
    let c = direct + soft;
    return vec4f(c, luminance(soft) / max(luminance(c), 1e-5));
}

// ---- 部材 ----

// 面に使う素材の行。壁の内側と、床や屋根の下の面には、もう1つの仕上げを使う（shader.wgsl の shade と同じ）。
fn row_at(in: Varying, n: vec3f) -> u32 {
    let row = in.style & 0xffu;
    let inner = looks[row].inner;
    if inner == 0u { return row; }
    let kind = (in.style >> 16u) & 31u;
    let flat = kind == ROLE_FLOOR || kind == ROLE_ROOF || kind == ROLE_CEILING;
    let inside = (in.style & 0x800u) != 0u || ((in.lines & 15u) == 8u && kind == ROLE_WALL && in.at.y > 0.9995) || (flat && n.z < -0.3);
    return select(row, inner, inside);
}

// 細かい凹凸の分だけ傾けた向き。隣の画素との高さの差から求める。
fn bumped(l: Look, uv: vec2f, p: vec3f, rel: vec3f, n: vec3f, px: f32) -> vec3f {
    if l.relief <= 0.0 || setup.white != 0u { return n; }
    let j = select(l.joint, l.joint.yx, l.joint.x <= 0.0);
    let k = 1.0 - smoothstep(0.1, 0.4, px / max(min(j.x, select(j.y, j.x, j.y <= 0.0)), 0.02));
    if k <= 0.0 { return n; }
    let h = height(l, uv, p) * l.relief * k;
    let dx = dpdx(rel);
    let dy = dpdy(rel);
    let a = cross(dy, n);
    let b = cross(n, dx);
    let det = dot(dx, a);
    let g = sign(det) * (dpdx(h) * a + dpdy(h) * b) / max(abs(det), 1e-12);
    return normalize(n - g * min(1.0, 1.2 / max(length(g), 1e-6)));
}

fn chosen(style: u32, c: vec3f) -> vec3f {
    if (style & 0x100u) != 0u { return mix(c, vec3f(0.80, 0.022, 0.008), 0.82); }
    if (style & 0x200u) != 0u { return mix(c, vec3f(1.0, 0.34, 0.20), 0.38); }
    return c;
}

fn real(in: Varying, front: bool) -> vec4f {
    let v = -normalize(in.rel);
    var n = normalize(cross(dpdx(in.rel), dpdy(in.rel)));
    n = select(-n, n, dot(n, v) > 0.0);
    let px = max(length(dpdx(in.rel)), length(dpdy(in.rel)));
    let id = in.lines >> 4u;
    let i = instances[id];
    let p = unturn(i.rot, in.rel + (camera.eye - i.center));
    let m = unturn(i.rot, n);
    let row = row_at(in, n);
    let l = looks[row];
    let uv = on_face(p, m);
    var s = surface(row, p, m, i.half, id);
    if in.tone.w > 0.5 && setup.white == 0u { s.rgb = l.rgb * pow(in.tone.rgb, vec3f(2.2)); }
    // 目地の間隔より画素が大きい所では、1枚ごとの色の違いをならす
    let gap = max(min(select(l.joint.x, 9.0, l.joint.x <= 0.0), select(l.joint.y, 9.0, l.joint.y <= 0.0)), 0.01);
    if l.pattern == PAT_TATAMI { s.rgb = mix(s.rgb, l.rgb * 0.86, smoothstep(0.002, 0.005, px)); }
    if gap < 8.0 && setup.white == 0u { s.rgb = mix(s.rgb, l.rgb * 0.95, smoothstep(0.35, 1.0, px / gap)); }
    if l.pattern == PAT_GRASS && n.z > 0.9 && setup.white == 0u { s.rgb = meadow(l.rgb, p.xy) * 0.66; }
    s.rgb = chosen(in.style, s.rgb);
    if !front {
        // 切断した部材の内側が見えている所は、切り口として塗る
        if (in.style & 0x100u) != 0u { return vec4f(s.rgb * luminance(gathered(0u, vec3f(0.0, 0.0, 1.0))), 0.0); }
        return vec4f(vec3f(0.018, 0.02, 0.024) * (luminance(setup.sunlight) * 0.3 + luminance(sky(vec3f(0.0, 0.0, 1.0))) * 3.0), 0.0);
    }
    if l.pattern == PAT_LAMP { return vec4f(hazy(s.rgb * setup.lamp_gain * 1.2, in.rel), 0.0); }
    let bent = unturn(vec4f(-i.rot.xyz, i.rot.w), m);
    var c = lit(in.rel, bumped(l, uv, p, in.rel, bent, px), n, s, l.pattern == PAT_LEAF);
    if setup.lamp_gain > 0.0 && setup.white == 0u && setup.sun.z < 0.16 {
        // 日が沈むと光る窓と看板
        let dusk = 1.0 - smoothstep(0.0, 0.16, setup.sun.z);
        if l.pattern == PAT_WINDOW { c += vec4f(window_light(p, id) * dusk, 0.0); }
        if l.pattern == PAT_GLOW { c += vec4f(s.rgb * GLOW * dusk, 0.0); }
    }
    return vec4f(hazy(c.rgb, in.rel), c.a);
}

@fragment
fn fs_real(in: Varying) -> @location(0) vec4f { return real(in, true); }

// 遠くの葉と枝。三角形ごとに、最初の頂点で1回だけ光を計算し、中は同じ色で塗る。
struct Leaf { @builtin(position) clip: vec4f, @location(0) @interpolate(flat, first) light: vec4f, @location(1) z: f32 }

@vertex
fn vs_leaf(@builtin(vertex_index) v: u32, @builtin(instance_index) n: u32) -> Leaf {
    let a = cluster_vertex(v, n);
    var out = Leaf(a.clip, vec4f(0.0), a.rel.z + camera.eye.z);
    if v % 3u != 0u { return out; }
    let b = cluster_vertex(v + 1u, n).rel;
    let c = cluster_vertex(v + 2u, n).rel;
    let across = cross(b - a.rel, c - a.rel);
    if dot(across, across) <= 0.0 { return out; }
    let rel = (a.rel + b + c) / 3.0;
    let up = normalize(across) * select(1.0, -1.0, dot(across, rel) > 0.0);
    let item = entries[n].x;
    let i = instances[item];
    let l = looks[a.style & 0xffu];
    let leaf = l.pattern == PAT_LEAF;
    // 枝は、樹皮の割れ目をならした濃さにする
    var s = Surface(l.rgb * 0.8, l.rough, l.metal);
    if setup.white != 0u { s = Surface(vec3f(0.75), 0.95, 0.0); } else if leaf {
        let p = unturn(i.rot, rel + (camera.eye - i.center));
        let tree = tree_of(item);
        var branch = 0.0;
        if reddened(l) { branch = noise_at(p * 0.9 + tree * 9.0); }
        s.rgb = foliage(l, tree, branch, noise_at(p * 1.6) * 0.5 + hash(p * 17.0) * 0.5);
    }
    s.rgb = chosen(a.style, s.rgb);
    let r = reflect(normalize(rel), up);
    let light = shaded(rel, up, up, s, leaf, gathered(0u, r) + gathered(9u, r), false);
    out.light = vec4f(hazy(light.rgb, rel), light.a);
    return out;
}

@fragment
fn fs_leaf(in: Leaf) -> @location(0) vec4f { return in.light; }

@fragment
fn fs_leaf_clip(in: Leaf) -> @location(0) vec4f {
    if in.z < camera.clip.x || in.z > camera.clip.y { discard; }
    return in.light;
}

fn outside(rel: vec3f) -> bool {
    let z = rel.z + camera.eye.z;
    return z < camera.clip.x || z > camera.clip.y;
}

@fragment
fn fs_real_clip(in: Varying, @builtin(front_facing) front: bool) -> Cut {
    let color = real(in, front);
    if outside(in.rel) { discard; }
    var depth = in.clip.z;
    if !front {
        // 切り口を、同じ高さにある面より少し手前に寄せる（fs_clip と同じ）
        let t = min(0.005 / max(abs(in.rel.z), 1e-6), 0.05 / max(length(in.rel), 1e-6));
        let p = camera.view_proj * vec4f(in.rel - in.rel * t, 1.0);
        depth = clamp(p.z / p.w, 0.0, 1.0);
    }
    return Cut(color, depth);
}

// 輪郭線を描かないので、頂点の処理を軽くする
@vertex
fn vs_solid(@builtin(vertex_index) v: u32, @builtin(instance_index) n: u32) -> Varying { return cluster_vertex(v, n); }

// weld.wgsl が書き出した頂点番号で描く
@vertex
fn vs_welded(@builtin(vertex_index) k: u32) -> Varying { return cluster_point(k & 127u, k >> 7u); }

// ガラス：映る空の明るさと、奥から通ってくる光の割合。奥の絵に掛けて足すので、並べ替えが要らない。
fn clear(in: Varying) -> vec4f {
    let v = -normalize(in.rel);
    var n = normalize(cross(dpdx(in.rel), dpdy(in.rel)));
    n = select(-n, n, dot(n, v) > 0.0);
    let row = in.style & 0xffu;
    let l = looks[row];
    if (in.style & 0x300u) != 0u { return vec4f(chosen(in.style, vec3f(0.6)) * luminance(gathered(0u, vec3f(0.0, 0.0, 1.0))) * 0.6, 0.4); }
    if l.pattern == PAT_FROST {
        return vec4f(hazy(0.35 * (gathered(0u, n) + gathered(9u, n)), in.rel), 0.45);
    }
    let dark = row == row_of(MAT_TINT) || l.glass == 1u;
    let low = row == row_of(MAT_LOWE) || l.glass == 2u;
    let base = select(select(0.04, 0.22, dark), 0.13, low);
    let f = base + (1.0 - base) * pow(1.0 - abs(dot(n, v)), 5.0);
    // 板ガラスには面が2つある。手前の面だけを描くので、2面分の反射と透過をまとめる。
    let both = 2.0 * f / (1.0 + f);
    let tint = select(select(0.96, 0.20, dark), 0.77, low);
    return vec4f(hazy(around(reflect(-v, n)) * both, in.rel), (1.0 - both) * tint);
}

@fragment
fn fs_real_glass(in: Varying) -> @location(0) vec4f { return clear(in); }

@fragment
fn fs_real_glass_clip(in: Varying) -> @location(0) vec4f {
    let color = clear(in);
    if outside(in.rel) { discard; }
    return color;
}

// ---- 部材の外側：空、続きの地面、想像の街並み ----

struct Far { @builtin(position) clip: vec4f, @location(0) d: vec3f }

// 画面全体を覆う三角形。深度は最も遠い 0 にし、何も描かれていない所だけに塗る。
@vertex
fn vs_sky(@builtin(vertex_index) v: u32) -> Far {
    let at = vec2f(f32(v & 1u), f32(v >> 1u)) * 4.0 - 1.0;
    return Far(vec4f(at, 0.0, 1.0), setup.front.xyz + setup.right.xyz * at.x + setup.up.xyz * at.y);
}

@fragment
fn fs_sky(in: Far) -> @location(0) vec4f {
    let d = normalize(in.d);
    var c = hills(d, clouds(d, sky(vec3f(d.xy, max(d.z, 0.0)))));
    let edge = cos(setup.sun_size);
    if setup.sun.z > 0.0 && dot(d, setup.sun) > edge { c += min(setup.sunlight / (PI * setup.sun_size * setup.sun_size), vec3f(400.0)); }
    return vec4f(c, 0.0);
}

// 敷地の外へ続く平らな地面
@vertex
fn vs_ground(@builtin(vertex_index) v: u32) -> Far {
    let p = vec3f((vec2f(f32(v & 1u), f32(v >> 1u)) * 2.0 - 1.0) * 2e4, setup.ground - camera.eye.z);
    return Far(camera.view_proj * vec4f(p, 1.0), p);
}

@fragment
fn fs_ground(in: Far) -> @location(0) vec4f {
    // 広い面を補間すると手前の位置がずれるので、画面の位置から求め直す
    let at = in.clip.xy / vec2f(setup.size) * 2.0 - 1.0;
    let d = setup.front.xyz + setup.right.xyz * at.x - setup.up.xyz * at.y;
    let rel = d * ((setup.ground - camera.eye.z) / min(d.z, -1e-6));
    let p = vec3f(rel.xy + camera.eye.xy, 0.0);
    let n = vec3f(0.0, 0.0, 1.0);
    let l = looks[setup.ground_look];
    var s = surface(setup.ground_look, p, n, vec3f(1e3, 1e3, 1.0), BOX);
    if l.pattern == PAT_GRASS && setup.white == 0u { s.rgb = meadow(l.rgb, p.xy) * 0.66; }
    let px = max(length(dpdx(rel)), length(dpdy(rel)));
    let c = lit(rel, bumped(l, on_face(p, n), p, rel, n, px), n, s, false);
    return vec4f(hazy(c.rgb, rel), c.a);
}

@vertex
fn vs_town(@builtin(vertex_index) v: u32, @builtin(instance_index) n: u32) -> Varying {
    var out = box_corner(v, n);
    let i = instances[n];
    if in_the_way(i.center, i.half, camera.eye) { out.clip = vec4f(2.0, 2.0, 2.0, 1.0); }
    return out;
}

@fragment
fn fs_town(in: Varying) -> @location(0) vec4f {
    let v = -normalize(in.rel);
    var n = normalize(cross(dpdx(in.rel), dpdy(in.rel)));
    n = select(-n, n, dot(n, v) > 0.0);
    let id = in.lines >> 4u;
    tag_from = setup.town;
    let s = block_face(in.rel + (camera.eye - instances[id].center), n, id);
    let dusk = 1.0 - smoothstep(0.0, 0.16, setup.sun.z);
    let c = lit(in.rel, n, n, s, false);
    return vec4f(hazy(c.rgb + town_light * dusk * setup.lamp_gain, in.rel), c.a);
}

// ---- 影の画像 ----

struct Cast { @builtin(position) clip: vec4f, @location(0) z: f32 }

fn cast_from(v: Varying, keep: bool) -> Cast {
    // 写す範囲より太陽に近い物は、いちばん手前に寄せて、影だけを残す
    let at = vec4f(v.clip.xy, max(v.clip.z, 0.0), 1.0);
    return Cast(select(vec4f(2.0, 2.0, 2.0, 1.0), at, keep), v.rel.z + camera.eye.z);
}

@vertex
fn cast_box(@builtin(vertex_index) v: u32, @builtin(instance_index) n: u32) -> Cast {
    let pattern = looks[instances[boxes[n]].style & 0xffu].pattern;
    return cast_from(box_corner(v, boxes[n]), pattern != PAT_GLASS && pattern != PAT_FROST);
}

@vertex
fn cast_cluster(@builtin(vertex_index) v: u32, @builtin(instance_index) n: u32) -> Cast { return cast_from(cluster_vertex(v, n), true); }

@fragment
fn cast_clip(in: Cast) {
    if in.z < camera.clip.x || in.z > camera.clip.y { discard; }
}
