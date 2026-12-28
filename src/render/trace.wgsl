// 光の経路を1画素ずつ追う（パストレーシング）。1回の実行で、各画素に標本を1つ加える。
//
// 面が視点へ返す明るさは、あらゆる向きから届く光の合計（積分）になる。すべての向きは計算できないので、
// 向きを乱数で選んで追い、その向きの選ばれやすさ（pdf）で割ってから平均する（モンテカルロ法）。
// 標本を増やすほど、平均は正しい明るさに近づき、画像のざらつきが減る。
//
// 処理の順：main（画素から光線を出す）→ path（反射を繰り返して明るさを集める）。path の中では、反射のたびに
// trace（当たる面を探す）→ surface（素材を求める）→ sunshine と lamplight（直接届く光）→ sample_direction（次の向き）と進む。
//
// MAPPED は画像を貼った形があるか、TOWN は街の外側に想像の建物があるか。render/mod.rs が、組み合わせごとに計算を用意する。
const NEAR = 24u;

// 計算の条件。render/mod.rs の Setup と、項目の順と大きさをそろえる。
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
    // 画像の上での位置を持つ三角形の数。triangles の先頭に集めてある。
    mapped: u32, vivid: f32, dusk: f32, pad1: u32,
    // 建物の範囲の中心と、角までの長さ
    core: vec4f,
}
// 探索の階層の1つの範囲（render/bvh.rs）。count が 0 なら、first は2つの子の先頭。0 でなければ、部材か三角形の先頭。
struct Node { min: vec3f, first: u32, max: vec3f, count: u32 }
// 部材1つ。root は形の階層の先頭で、BOX なら直方体。look は下位8ビットが素材、次の8ビットが面の塗り分けの種類、上位16ビットが部材ごとの番号。
struct Item { center: vec3f, root: u32, half: vec3f, look: u32, rot: vec4f }
// 三角形。v は1つ目の頂点、e1 と e2 はほかの2つの頂点までの差。mat、p1、p2 に、3つの頂点の法線を24ビットずつ入れる（mat の下位8ビットは素材）。
struct Triangle { v: vec3f, mat: u32, e1: vec3f, p1: u32, e2: vec3f, p2: u32 }
// normal が 0 なら球、そうでなければその向きの円板
struct Light { at: vec3f, r: f32, normal: vec3f, glow: f32, rgb: vec3f, pad: f32 }

@group(0) @binding(0) var<uniform> setup: Setup;
@group(0) @binding(1) var<storage, read> nodes: array<Node>;
@group(0) @binding(2) var<storage, read> items: array<Item>;
@group(0) @binding(3) var<storage, read> triangles: array<Triangle>;
@group(0) @binding(4) var<storage, read> looks: array<Look>;
@group(0) @binding(5) var<storage, read> sky_table: array<vec4f>;
@group(0) @binding(6) var<storage, read> lights: array<Light>;
// rgb は明るさの合計、w は輝度の2乗の合計
@group(0) @binding(7) var<storage, read_write> total: array<vec4f>;
// 最初に当たった面の色・距離・向き（ノイズ除去の手がかり）
@group(0) @binding(8) var<storage, read_write> guide: array<vec4u>;
// 三角形の3つの頂点の、画像の上での位置
@group(0) @binding(9) var<storage, read> places: array<vec2f>;
// 画像の、画素の並びの先頭、幅、高さ
@group(0) @binding(10) var<storage, read> maps: array<vec4u>;
@group(0) @binding(11) var<storage, read> texels: array<u32>;
// 場所ごとの、近くて明るい照明の番号（render/mod.rs の nearby）
@group(0) @binding(12) var<storage, read> near_lights: array<u32>;

var<private> seed: u32;

// 0以上1未満の乱数（PCG）。画素と標本の番号から決まるので、同じ条件なら同じ画像になる。
fn rand() -> f32 {
    seed = seed * 747796405u + 2891336453u;
    let w = ((seed >> ((seed >> 28u) + 4u)) ^ seed) * 277803737u;
    return f32((w >> 22u) ^ w) * 2.3283064e-10;
}

// ---- 交差 ----

struct Hit {
    t: f32,
    item: u32,
    // 部材の座標での法線と素材
    normal: vec3f,
    mat: u32,
    // 曲面を滑らかに見せるための法線
    smooth_: vec3f,
    // 当たった三角形と、その中の重心座標
    tri: u32,
    bary: vec2f,
}

// 24ビットに収めた向きを戻す。向きは、八面体の表面に写し、平面に開いた12ビット2つの座標で保存している。
fn unpack_normal(v: u32) -> vec3f {
    let p = vec2f(f32(v & 4095u), f32((v >> 12u) & 4095u)) / 4095.0 * 2.0 - 1.0;
    let z = 1.0 - abs(p.x) - abs(p.y);
    let q = select(p, (1.0 - abs(p.yx)) * select(vec2f(-1.0), vec2f(1.0), p >= vec2f(0.0)), z < 0.0);
    return normalize(vec3f(q, z));
}

// 高さの範囲で切断しているとき、見える範囲にある点か
fn shown(z: f32) -> bool { return z >= setup.clip.x && z <= setup.clip.y; }

// 直線が範囲 n に入る距離。通らないか、far より遠ければ 1e30。inv は、向きの各成分の逆数。
fn enter(n: Node, o: vec3f, inv: vec3f, far: f32) -> f32 {
    let a = (n.min - o) * inv;
    let b = (n.max - o) * inv;
    let lo = min(a, b);
    let hi = max(a, b);
    // 3つの軸のどれでも範囲の中にいる区間が、t0 から t1 まで。空なら通らない（スラブ法）。
    let t0 = max(max(lo.x, lo.y), max(lo.z, 0.0));
    let t1 = min(min(hi.x, hi.y), min(hi.z, far));
    return select(1e30, t0, t0 <= t1);
}

// 芝1区画の1辺と、葉の高さの上限（m）。foliage.rs の LAWN と TALL に合わせる。
const LAWN = 0.8;
const TALL = 0.05;
struct Grass { t: f32, normal: vec3f, id: u32 }

// 高さ ground の地面に敷いた芝との交差。区画ごとに90度単位で向きを変え、繰り返しを目立たなくする。
fn lawn(o: vec3f, d: vec3f, far: f32, ground: f32) -> Grass {
    var out = Grass(1e30, vec3f(0.0), 0u);
    var at = 1e-5;
    var stack: array<u32, 32>;
    for (var step = 0; step < 6 && at < far; step++) {
        let cell = floor((o.xy + d.xy * (at + 1e-5)) / LAWN);
        let c = (cell + 0.5) * LAWN;
        let edge = (c + sign(d.xy) * LAWN * 0.5 - o.xy) / select(d.xy, vec2f(1e-9), abs(d.xy) < vec2f(1e-9));
        let end = min(far, max(min(abs(edge.x), abs(edge.y)), at + 1e-4));
        // 区画の向き
        let q = u32(hash(vec3f(cell, 11.0)) * 4.0) & 3u;
        let k = vec2f(array(1.0, 0.0, -1.0, 0.0)[q], array(0.0, 1.0, 0.0, -1.0)[q]);
        let r = o.xy - c;
        let lo = vec3f(r.x * k.x + r.y * k.y, r.y * k.x - r.x * k.y, o.z - ground);
        let ld = vec3f(d.x * k.x + d.y * k.y, d.y * k.x - d.x * k.y, d.z);
        let li = safe_inverse(ld);
        var best = end;
        var sp = 0u;
        var m = setup.lawn;
        if enter(nodes[m], lo, li, best) < 1e29 {
            loop {
                let c = nodes[m];
                if c.count == 0u {
                    let a = enter(nodes[c.first], lo, li, best);
                    let b = enter(nodes[c.first + 1u], lo, li, best);
                    let near = select(c.first + 1u, c.first, a <= b);
                    if min(a, b) < 1e29 {
                        if max(a, b) < 1e29 && sp < 32u { stack[sp] = c.first + c.first + 1u - near; sp += 1u; }
                        m = near;
                        continue;
                    }
                } else {
                    for (var i = c.first; i < c.first + c.count; i++) {
                        let tri = triangles[i];
                        let p = cross(ld, tri.e2);
                        let det = dot(tri.e1, p);
                        if abs(det) < 1e-14 { continue; }
                        let f = 1.0 / det;
                        let s = lo - tri.v;
                        let u = f * dot(s, p);
                        let q = cross(s, tri.e1);
                        let v = f * dot(ld, q);
                        let t = f * dot(tri.e2, q);
                        if u < 0.0 || v < 0.0 || u + v > 1.0 || t < at || t >= best { continue; }
                        best = t;
                        let n = normalize(cross(tri.e1, tri.e2));
                        out = Grass(t, vec3f(n.x * k.x - n.y * k.y, n.x * k.y + n.y * k.x, n.z), i);
                    }
                }
                if sp == 0u { break; }
                sp -= 1u;
                m = stack[sp];
            }
        }
        if out.t < 1e29 { return out; }
        at = end + 1e-5;
    }
    return out;
}

fn safe_inverse(d: vec3f) -> vec3f {
    return 1.0 / select(d, vec3f(1e-8), abs(d) < vec3f(1e-8));
}

fn is_glass(item: u32, mat: u32) -> bool {
    return mat == MAT_GLASS || mat == MAT_FROST || mat == MAT_TINT || mat == MAT_LOWE || (mat == MAT_BASE && looks[items[item].look & 0xffu].pattern == PAT_GLASS)
        || (mat >= 128u && (looks[mat].pattern == PAT_GLASS || looks[mat].pattern == PAT_FROST));
}

// ---- 貼った画像 ----

fn texel(m: vec4u, x: i32, y: i32) -> vec4f {
    let w = i32(m.y);
    let h = i32(m.z);
    return unpack4x8unorm(texels[m.x + u32(((y % h) + h) % h * w + ((x % w) + w) % w)]);
}

fn to_linear(c: vec3f) -> vec3f {
    return select(pow((c + 0.055) / 1.055, vec3f(2.4)), c / 12.92, c <= vec3f(0.04045));
}

// 画像 map（1から数える）の、位置 uv での値。隣の4画素をなめらかにつなぐ。
fn image(map: u32, uv: vec2f, color: bool) -> vec4f {
    let m = maps[map - 1u];
    let q = fract(uv) * vec2f(f32(m.y), f32(m.z)) - 0.5;
    let i = vec2i(floor(q));
    let f = q - floor(q);
    var c = array<vec4f, 4>(texel(m, i.x, i.y), texel(m, i.x + 1, i.y), texel(m, i.x, i.y + 1), texel(m, i.x + 1, i.y + 1));
    if color { for (var k = 0; k < 4; k++) { c[k] = vec4f(to_linear(c[k].rgb), c[k].a); } }
    return mix(mix(c[0], c[1], f.x), mix(c[2], c[3], f.x), f.y);
}

// 三角形 tri の中の、重心座標 b の点の、画像の上での位置
fn place_on(tri: u32, b: vec2f) -> vec2f {
    let k = tri * 3u;
    return places[k] * (1.0 - b.x - b.y) + places[k + 1u] * b.x + places[k + 2u] * b.y;
}

// 髪や葉のように、画像で縁を抜いた面の、抜けた所か
fn hollow(tri: u32, b: vec2f, mat: u32) -> bool {
    let l = looks[mat];
    if tri >= setup.mapped || l.cut == 0.0 || l.base == 0u { return false; }
    let a = image(l.base, place_on(tri, b), false).a;
    return a < select(l.cut, rand(), l.cut < 0.0);
}

// 画像に描かれた凹凸で、部材の座標での面の向き n を傾ける
fn carved(tri: u32, uv: vec2f, map: u32, n: vec3f) -> vec3f {
    let t = triangles[tri];
    let a = places[tri * 3u + 1u] - places[tri * 3u];
    let b = places[tri * 3u + 2u] - places[tri * 3u];
    let det = a.x * b.y - b.x * a.y;
    if abs(det) < 1e-14 { return n; }
    // 画像の右と上の向き
    let right = (t.e1 * b.y - t.e2 * a.y) / det;
    let along = normalize(right - n * dot(n, right));
    let down = (t.e2 * a.x - t.e1 * b.x) / det;
    let up = -normalize(down - n * dot(n, down));
    let v = image(map, uv, false).xyz * 2.0 - 1.0;
    return normalize(along * v.x + up * v.y + n * max(v.z, 0.05));
}

// ---- 街の外側の、想像の建物（town.rs） ----

// 本物の建物から出る光線では、想像の建物を無視する。日当たりや室内の明るさを変えないため。
var<private> without_town = false;
// 視点から出て、まだ何にも当たっていない光線か
var<private> from_eye = false;

// 街の外側の、想像の建物か
fn is_town(item: u32) -> bool { return TOWN && ((items[item].look >> 8u) & 255u) == 3u; }

// 光線が最初に当たる面を探す。o が始点、d が向き、far が調べる長さ。
// 部材の階層をたどって光線の通る部材を見つけ、部材の中では、形状の階層をたどって三角形を見つける。
// shadow が true なら、間に不透明なものがあるかだけを調べ、ガラスを通った割合を through に掛ける。
fn trace(o: vec3f, d: vec3f, far: f32, shadow: bool, through: ptr<function, f32>) -> Hit {
    var hit = Hit(far, BOX, vec3f(0.0), 0u, vec3f(0.0), BOX, vec2f(0.0));
    var stack: array<u32, 40>;
    var sp = 0u;
    let inv = safe_inverse(d);
    var node = 0u;
    if enter(nodes[0], o, inv, far) > 1e29 { return hit; }
    loop {
        let n = nodes[node];
        if n.count == 0u {
            let a = enter(nodes[n.first], o, inv, hit.t);
            let b = enter(nodes[n.first + 1u], o, inv, hit.t);
            // 近い方の子から調べ、遠い方は stack に入れておく。近くの面に当たれば、遠い方は調べずに済むことが多い。
            // 2つの子の番号の和から near を引くと、もう一方の番号になる。
            let near = select(n.first + 1u, n.first, a <= b);
            if min(a, b) < 1e29 {
                if max(a, b) < 1e29 && sp < 40u { stack[sp] = n.first + n.first + 1u - near; sp += 1u; }
                node = near;
                continue;
            }
        } else {
            for (var k = n.first; k < n.first + n.count; k++) {
                let it = items[k];
                if TOWN && ((it.look >> 8u) & 255u) == 3u && (without_town || from_eye && in_the_way(it.center, it.half, setup.eye)) { continue; }
                // 光線を部材の座標に直す。部材を回さずに済むので、同じ形状を何か所でも使える。
                let lo = unturn(it.rot, o - it.center);
                let ld = unturn(it.rot, d);
                let li = safe_inverse(ld);
                if it.root == BOX {
                    let a = (-it.half - lo) * li;
                    let b = (it.half - lo) * li;
                    let mn = min(a, b);
                    let mx = max(a, b);
                    let t0 = max(mn.x, max(mn.y, mn.z));
                    let t1 = min(mx.x, min(mx.y, mx.z));
                    if t0 > t1 || t1 <= 1e-5 { continue; }
                    // t0 は直方体に入る距離、t1 は出る距離。始点が中にあるか、手前の面が切断で消えていれば、出る側の面に当たる。
                    var t = t0;
                    var s = vec3f(0.0);
                    if t0 > 1e-5 && t0 < hit.t && shown(o.z + d.z * t0) {
                        // 稜線ちょうどに当たっても、向きは1つに決める
                        s = -sign(ld) * select(select(vec3f(0.0, 0.0, 1.0), vec3f(0.0, 1.0, 0.0), t0 == mn.y), vec3f(1.0, 0.0, 0.0), t0 == mn.x);
                    } else if t1 < hit.t && shown(o.z + d.z * t1) && (t0 <= 1e-5 || !shown(o.z + d.z * t0)) {
                        t = t1;
                        s = sign(ld) * select(select(vec3f(0.0, 0.0, 1.0), vec3f(0.0, 1.0, 0.0), t1 == mx.y), vec3f(1.0, 0.0, 0.0), t1 == mx.x);
                    } else { continue; }
                    if shadow {
                        if !is_glass(k, 0u) { hit.item = k; return hit; }
                        *through *= 0.92;
                    } else {
                        hit = Hit(t, k, s, 0u, s, BOX, vec2f(0.0));
                    }
                } else {
                    // 形状の中の階層をたどる
                    let base = sp;
                    var m = it.root;
                    if enter(nodes[m], lo, li, hit.t) > 1e29 { continue; }
                    loop {
                        let c = nodes[m];
                        if c.count == 0u {
                            let a = enter(nodes[c.first], lo, li, hit.t);
                            let b = enter(nodes[c.first + 1u], lo, li, hit.t);
                            let near = select(c.first + 1u, c.first, a <= b);
                            if min(a, b) < 1e29 {
                                if max(a, b) < 1e29 && sp < 40u { stack[sp] = c.first + c.first + 1u - near; sp += 1u; }
                                m = near;
                                continue;
                            }
                        } else {
                            for (var i = c.first; i < c.first + c.count; i++) {
                                let tri = triangles[i];
                                // 光線と三角形の交差（Möller–Trumbore 法）。u と v は重心座標で、どちらも0以上、和が1以下なら三角形の中に当たる。
                                let p = cross(ld, tri.e2);
                                let det = dot(tri.e1, p);
                                if abs(det) < 1e-12 { continue; }
                                let f = 1.0 / det;
                                let s = lo - tri.v;
                                let u = f * dot(s, p);
                                let q = cross(s, tri.e1);
                                let v = f * dot(ld, q);
                                let t = f * dot(tri.e2, q);
                                if u < 0.0 || v < 0.0 || u + v > 1.0 || t <= 1e-5 || t >= hit.t || !shown(o.z + d.z * t) { continue; }
                                let mat = tri.mat & 255u;
                                if MAPPED && i < setup.mapped && hollow(i, vec2f(u, v), mat) { continue; }
                                if shadow {
                                    if !is_glass(k, mat) { hit.item = k; return hit; }
                                    *through *= select(select(select(0.92, 0.75, mat == MAT_FROST), 0.35, mat == MAT_TINT), 0.72, mat == MAT_LOWE);
                                } else {
                                    let n = unpack_normal(tri.mat >> 8u) * (1.0 - u - v) + unpack_normal(tri.p1) * u + unpack_normal(tri.p2) * v;
                                    hit = Hit(t, k, normalize(cross(tri.e1, tri.e2)), mat, normalize(n), select(BOX, i, MAPPED), select(vec2f(0.0), vec2f(u, v), MAPPED));
                                }
                            }
                        }
                        if sp == base { break; }
                        sp -= 1u;
                        m = stack[sp];
                    }
                }
            }
        }
        if sp == 0u { break; }
        sp -= 1u;
        node = stack[sp];
    }
    return hit;
}

// ---- 素材 ----

fn half_of(item: u32) -> vec3f { return items[item].half; }

fn noise(p: vec3f) -> f32 { return noise_at(p); }

// 1画素に何度も光線を通して平均するので、細かい石の並びもそのまま計算する
fn coarse(p: vec2f) -> bool { return false; }

fn grid_line(v: f32, size: f32, width: f32) -> f32 {
    let r = abs(fract(v / size + 0.5) - 0.5) * size;
    return 1.0 - smoothstep(width * 0.5, width, r);
}

// 凹凸の分だけ傾けた法線（部材の座標）。遠くでは調べる間隔を広げ、細かい凹凸のちらつきを防ぐ。
fn bump(index: u32, p: vec3f, n: vec3f, away: f32) -> vec3f {
    let l = looks[index];
    if l.relief <= 0.0 || setup.white != 0u { return n; }
    let e = clamp(away * 0.0009, 0.0006, 0.05);
    let b = basis(n);
    let at = height(l, on_face(p, n), p);
    let q = p + b[0] * e;
    let r = p + b[1] * e;
    let du = (height(l, on_face(q, n), q) - at) * l.relief / e;
    let dv = (height(l, on_face(r, n), r) - at) * l.relief / e;
    return normalize(n - b[0] * clamp(du, -1.5, 1.5) - b[1] * clamp(dv, -1.5, 1.5));
}

// 部材ごとに決まる番号。木目や葉の色のばらつきに使う。items の順は、ほかの部材を足すだけで変わるので使わない。
fn tag(item: u32) -> u32 {
    if item == BOX { return 0u; }
    return items[item].look >> 16u;
}

// 次に追う向きを、反射の強い向きほど選ばれやすいように、乱数で決める。選ばれやすさは evaluate の pdf。
fn sample_direction(s: Surface, n: vec3f, v: vec3f) -> vec3f {
    let m = basis(n);
    let r1 = rand();
    let r2 = rand() * 2.0 * PI;
    if rand() < chance(s, max(dot(n, v), 1e-3)) {
        // 見える微小面の分布から選ぶ（Heitz の方法）
        let a = max(s.rough * s.rough, 0.002);
        let w = v * m;
        let e = normalize(vec3f(a * w.x, a * w.y, max(w.z, 1e-4)));
        let len = dot(e.xy, e.xy);
        let t1 = select(vec3f(1.0, 0.0, 0.0), vec3f(-e.y, e.x, 0.0) / sqrt(max(len, 1e-12)), len > 1e-10);
        let t2 = cross(e, t1);
        let r = sqrt(r1);
        let x = r * cos(r2);
        let k = 0.5 * (1.0 + e.z);
        let y = (1.0 - k) * sqrt(max(1.0 - x * x, 0.0)) + k * r * sin(r2);
        let h = x * t1 + y * t2 + sqrt(max(1.0 - x * x - y * y, 0.0)) * e;
        let half = m * normalize(vec3f(a * h.x, a * h.y, max(h.z, 1e-6)));
        return reflect(-v, half);
    }
    // 拡散反射：面に垂直な向きほど選ばれやすくする（cos に比例）
    let r = sqrt(r1);
    return m * vec3f(r * cos(r2), r * sin(r2), sqrt(max(1.0 - r1, 0.0)));
}

// ---- 光源 ----

// o から d の向きの far までに、不透明な物があれば 0。ガラスだけなら、通り抜ける光の割合。
fn visible(o: vec3f, d: vec3f, far: f32) -> f32 {
    var through = 1.0;
    let h = trace(o, d, far, true, &through);
    return select(0.0, through, h.item == BOX);
}

// 太陽から直接届く光で、面が v へ返す明るさ
fn sunshine(p: vec3f, n: vec3f, v: vec3f, s: Surface) -> vec3f {
    if setup.sun.z <= 0.0 { return vec3f(0.0); }
    // 太陽の見かけの大きさの分だけ、影の縁をぼかす
    let r = sqrt(rand()) * setup.sun_size;
    let a = rand() * 2.0 * PI;
    let l = normalize(basis(setup.sun) * vec3f(r * cos(a), r * sin(a), 1.0));
    let f = evaluate(s, n, v, l);
    if f.pdf <= 0.0 { return vec3f(0.0); }
    return f.value * setup.sunlight * visible(p, l, 1e5);
}

// 葉の裏から差す日光が、葉を通って見える分
fn glow_through(p: vec3f, n: vec3f, through: vec3f) -> vec3f {
    let c = -dot(n, setup.sun);
    if setup.sun.z <= 0.0 || c <= 0.0 { return vec3f(0.0); }
    return through / PI * c * setup.sunlight * visible(p - n * 5e-4, setup.sun, 1e5);
}

// 点 p のある区画の、照明の一覧の先頭。なければ 0。
fn near_cell(p: vec3f) -> u32 {
    let n = vec3u(near_lights[0], near_lights[1], near_lights[2]);
    if n.x == 0u { return 0u; }
    let lo = vec3f(bitcast<f32>(near_lights[3]), bitcast<f32>(near_lights[4]), bitcast<f32>(near_lights[5]));
    let size = vec3f(vec2f(bitcast<f32>(near_lights[6])), bitcast<f32>(near_lights[7]));
    let q = (p - lo) / size;
    if any(q < vec3f(0.0)) || any(q >= vec3f(n)) { return 0u; }
    let c = vec3u(q);
    return 8u + ((c.z * n.y + c.y) * n.x + c.x) * (NEAR + 1u);
}

// 照明 light が、区画 cell の一覧に入っているか
fn in_cell(cell: u32, light: u32) -> bool {
    for (var k = 1u; k <= near_lights[cell]; k++) {
        if near_lights[cell + k] == light { return true; }
    }
    return false;
}

// 照明から直接届く光で、面が v へ返す明るさ。計算するのは、乱数で選んだ照明1つだけ（リサンプリング、RIS）。
fn lamplight(p: vec3f, n: vec3f, v: vec3f, s: Surface) -> vec3f {
    if setup.lights == 0u { return vec3f(0.0); }
    // 照明を何個か選び、その中から、近くて明るいものほど高い確率で1つを使う。
    // 選ばれやすさの分だけ明るさを割り戻すので、平均は、全部を同じ確率で選ぶときと変わらない。
    var i = lights[0];
    var share = 1.0;
    if setup.lights > 1u {
        let tries = min(setup.lights, 10u);
        // 照明が多いときは、たいてい近くの一覧から選び、ときどき一覧にない照明から選ぶ。
        // 2つに重なりはないので、選ぶ割合で割り戻せば、平均は変わらない。
        let cell = near_cell(p);
        let close = cell > 0u && rand() < 0.85;
        let count = select(setup.lights, near_lights[cell], close);
        var sum = 0.0;
        var own = 0.0;
        for (var k = 0u; k < tries; k++) {
            var id = min(u32(rand() * f32(count)), count - 1u);
            if close { id = near_lights[cell + 1u + id]; } else if cell > 0u && in_cell(cell, id) { continue; }
            let c = lights[id];
            let to = c.at - p;
            let far = max(dot(to, to), c.r * c.r);
            let dir = to / sqrt(far);
            let down = select(1.0, max(-dot(dir, c.normal), 0.0), dot(c.normal, c.normal) > 0.5);
            // どちらかが裏を向いていても、大きな照明の端は見えることがあるので、0にはしない
            let w = c.glow * c.r * c.r / far * (down + 0.02) * (max(dot(dir, n), 0.0) + 0.05);
            sum += w;
            // ここまでの合計に対する割合の確率で入れ替えると、最後には、w に比例した確率で1つが残る
            if rand() * sum < w { i = c; own = w; }
        }
        if own <= 0.0 { return vec3f(0.0); }
        share = sum / f32(tries) * f32(count) / own;
        if cell > 0u { share /= select(0.15, 0.85, close); }
    }
    var l = i.at - p;
    // 光る面の上の1点を選ぶ
    let r = sqrt(rand()) * i.r;
    let a = rand() * 2.0 * PI;
    let disc = dot(i.normal, i.normal) > 0.5;
    let axis = select(normalize(-l), i.normal, disc);
    let m = basis(axis);
    l += m * vec3f(r * cos(a), r * sin(a), 0.0);
    let d2 = max(dot(l, l), 1e-4);
    let d = sqrt(d2);
    l /= d;
    let facing = max(dot(-l, axis), 0.0);
    let f = evaluate(s, n, v, l);
    if f.pdf <= 0.0 || facing <= 0.0 { return vec3f(0.0); }
    let area = PI * i.r * i.r;
    let near = d - select(i.r + 0.004, 0.004, disc);
    if near <= 0.0 { return vec3f(0.0); }
    return f.value * i.rgb * i.glow * setup.lamp_gain * area * facing / d2 * share * visible(p, l, near);
}

// ---- 光の経路 ----

// 明るさの上限。まれに当たるとても明るい光が、画像に白い点として残るのを防ぐ。
fn limit(c: vec3f, most: f32) -> vec3f {
    let m = max(c.r, max(c.g, c.b));
    return select(c, c * most / m, m > most);
}

// valid が false なら、手がかりには使わない（ガラスに映った像など）
struct Result { light: vec3f, rgb: vec3f, normal: vec3f, depth: f32, valid: bool }

// 視点から出た光線を反射させながら追い、その画素に入る明るさを求める。
// 面に当たるたびに、太陽と照明から直接届く光を足し、次の向きへ進む。weight は、ここまでの反射で残っている光の割合。
fn path(origin: vec3f, direction: vec3f, spread: f32) -> Result {
    var o = origin;
    var d = direction;
    var out = Result(vec3f(0.0), vec3f(1.0), vec3f(0.0), 1e4, true);
    var weight = vec3f(1.0);
    var first = true;
    without_town = false;
    // 直前が鏡のような反射か、視点から直接か。光源そのものを見せてよいときだけ true。
    var sharp = true;
    var diffuse = 0u;
    // 視点から最初に当たるガラスでの、反射か透過かの選択。標本の間で偏りなく散らす。
    var choice = spread;
    // 明るさの単位は太陽の強さによるので、夜や室内でも同じ割合で外れ値を抑える
    for (var bounce = 0u; bounce < setup.bounces + 12u; bounce++) {
        // 1. 当たる面を探す。部材と、限りなく広がる地面のうち、近い方。
        var none = 1.0;
        if TOWN { from_eye = first; }
        var hit = trace(o, d, 1e5, false, &none);
        if TOWN { from_eye = false; }
        // 地面
        var on_ground = false;
        if d.z < -1e-5 && shown(setup.ground) {
            let t = (setup.ground - o.z) / d.z;
            if t > 1e-4 && t < hit.t && t < 2e4 { hit.t = t; hit.item = BOX; on_ground = true; }
        }
        // 2. 何にも当たらなければ、空と太陽の光を足して終える
        if hit.item == BOX && !on_ground {
            var c = hills(d, clouds(d, sky(vec3f(d.xy, max(d.z, 0.0)))));
            if sharp && dot(d, setup.sun) > cos(setup.sun_size) && setup.sun.z > 0.0 {
                // 鏡に映る太陽。強すぎる点を避けるため、明るさに上限を設ける。
                c += min(setup.sunlight / (PI * setup.sun_size * setup.sun_size), vec3f(400.0));
            }
            out.light += limit(weight * c, select(12.0, 1e5, first));
            break;
        }
        // 遠くの物は、空気の分だけ地平線の空の色に近づける
        if first && hit.t > 60.0 {
            // かすみの設定は、太陽の周りのにじみの大きさ（mod.rs の sun_size）に入っている
            let far = 1.0 - exp(-(hit.t - 60.0) / 2600.0 * clamp(setup.sun_size / 0.0047 - 1.0, 0.0, 4.0));
            out.light += weight * far * sky(normalize(vec3f(d.xy, 0.03)));
            weight *= 1.0 - far;
        }
        // 3. 当たった面の素材 s と向き n を求める。ガラスなら、反射するか通すかを選んで、次の面へ進む。
        var p = o + d * hit.t;
        // 芝の葉に当たったか、周りの葉に遮られずに届く光の割合
        var blade = false;
        var shade = 1.0;
        var floor_ = p.z;
        var n = vec3f(0.0, 0.0, 1.0);
        // 凹凸を付ける前の向き
        var plain = n;
        var s: Surface;
        var look = setup.ground_look;
        if on_ground {
            if TOWN { without_town = distance(p.xy, setup.core.xy) < setup.core.z; }
            s = surface(look, vec3f(p.xy, 0.0), n, vec3f(1e3, 1e3, 1.0), BOX);
            n = bump(look, vec3f(p.xy, 0.0), n, hit.t);
        } else {
            let it = items[hit.item];
            n = turn(it.rot, hit.normal);
            let back = dot(n, d) > 0.0;
            look = it.look & 0xffu;
            let side = (it.look >> 8u) & 255u;
            if hit.mat == MAT_BASE || hit.mat == MAT_INNER {
                let inside = hit.mat == MAT_INNER || (side == 1u && it.root == BOX && hit.normal.y > 0.5) || (side == 2u && hit.normal.z < -0.3);
                if inside && looks[look].inner != 0u { look = looks[look].inner; }
            } else { look = row_of(hit.mat); }
            if looks[look].pattern == PAT_FROST {
                // すりガラス：向きを散らして通す
                weight *= vec3f(0.80, 0.83, 0.82);
                o = p + d * 5e-4;
                d = normalize(d + 0.55 * (vec3f(rand(), rand(), rand()) + vec3f(rand(), rand(), rand()) - 1.0));
                if first { out.valid = false; }
                first = false;
                sharp = false;
                continue;
            }
            if looks[look].pattern == PAT_GLASS {
                // ガラス：一部を反射し、残りはまっすぐ通す
                let c = abs(dot(n, d));
                // 熱線反射ガラスは、多く反射し、通す光を減らす
                let dark = hit.mat == MAT_TINT || looks[look].glass == 1u;
                let low = hit.mat == MAT_LOWE || looks[look].glass == 2u;
                // 反射する割合は、正面から見ると base で、斜めになるほど1に近づく（Schlick の近似）
                let base = select(select(0.04, 0.22, dark), 0.13, low);
                let f = base + (1.0 - base) * pow(1.0 - c, 5.0);
                let pick = select(rand(), choice, first);
                choice = fract(choice * 7.0 + 0.37);
                if pick < f {
                    if first { out.valid = false; }
                    let m = select(n, -n, back);
                    d = reflect(d, m);
                    o = p + m * 5e-4;
                } else {
                    weight *= select(select(vec3f(0.955, 0.985, 0.975), vec3f(0.38, 0.46, 0.48), dark), vec3f(0.80, 0.90, 0.88), low);
                    o = p + d * 5e-4;
                }
                continue;
            }
            if back && looks[look].pattern != PAT_LEAF && (setup.clip.y < 1e8 || setup.clip.x > -1e8) {
                // 切断した部材の内側が見えているので、切り口として塗る
                if first { out.rgb = vec3f(1.0); out.normal = vec3f(0.0, 0.0, 1.0); out.depth = hit.t; }
                out.light += weight * vec3f(0.018, 0.02, 0.024) * (luminance(setup.sunlight) * 0.3 + luminance(sky(vec3f(0.0, 0.0, 1.0))) * 3.0);
                break;
            }
            if back { n = -n; }
            plain = n;
            let local = unturn(it.rot, p - it.center);
            if TOWN {
                without_town = side != 3u;
                if side == 3u { s = block_face(local, hit.normal, hit.item); } else { s = surface(look, local, hit.normal, it.half, hit.item); }
            } else {
                s = surface(look, local, hit.normal, it.half, hit.item);
            }
            var smoothed = hit.smooth_;
            if MAPPED && hit.tri < setup.mapped && setup.white == 0u {
                let l = looks[look];
                let uv = place_on(hit.tri, hit.bary);
                if l.base != 0u { s.rgb = l.rgb * image(l.base, uv, true).rgb; }
                if l.gloss != 0u {
                    let g = image(l.gloss, uv, false);
                    s.rough = clamp(l.rough * g.g, 0.05, 1.0);
                    s.metal = l.metal * g.b;
                }
                if l.normal != 0u { smoothed = carved(hit.tri, uv, l.normal, smoothed); }
            }
            // 凹凸で面の裏側へ向いてしまう法線は使わない
            let m = turn(it.rot, bump(look, local, smoothed, hit.t)) * select(1.0, -1.0, back);
            if dot(m, d) < -0.02 { n = m; }
        }
        if looks[look].pattern == PAT_GRASS && plain.z > 0.9 && setup.white == 0u {
            floor_ = p.z;
            // 芝：近くでは、敷いた芝の葉に当たる所を探す。遠くは平均の色にし、間は確率で混ぜる。
            let field = meadow(looks[look].rgb, p.xy);
            s.rgb = field * 0.66;
            if first && setup.lawn != BOX && rand() > smoothstep(10.0, 24.0, hit.t) {
                let back = min(TALL / max(-d.z, 1e-3), hit.t);
                let g = lawn(p - d * back, d, back, p.z);
                if g.t < back {
                    let at = p - d * (back - g.t);
                    let h = clamp((at.z - p.z) / TALL, 0.0, 1.0);
                    let k = hash(vec3f(f32(g.id % 9973u), 3.0, 5.0));
                    // 根元は黄色く暗く、葉先は明るい。ところどころに枯れた葉を混ぜる。
                    s.rgb = field * mix(vec3f(0.95, 0.72, 0.65), vec3f(1.25, 1.30, 1.15), h) * (0.72 + 0.56 * k);
                    if k > 0.93 { s.rgb = vec3f(0.30, 0.25, 0.13) * (0.5 + 0.7 * h); }
                    s.rough = 0.55;
                    n = select(g.normal, -g.normal, dot(g.normal, d) > 0.0);
                    blade = true;
                    p = at;
                    // 周りの葉が空を隠す分
                    shade = mix(0.34, 1.0, h);
                } else {
                    s.rgb = mix(vec3f(0.070, 0.060, 0.034), field * 0.7, 0.65);
                    shade = 0.40;
                }
            }
        }
        // 4. 面そのものが光っていれば、その光を足す
        if looks[look].pattern == PAT_LAMP {
            if first { out.rgb = vec3f(1.0); out.normal = n; out.depth = hit.t; }
            // 照明器具。直接照らす分は lamplight で数えているので、見えるときだけ加える。
            if sharp { out.light += weight * s.rgb * setup.lamp_gain * 1.2; }
            break;
        }
        if looks[look].pattern == PAT_WINDOW && setup.white == 0u {
            // 日が傾いたら、部屋ごとに明かりをともす
            let dusk = 1.0 - smoothstep(0.0, 0.16, setup.sun.z);
            let lit = window_light(unturn(items[hit.item].rot, p - items[hit.item].center), hit.item);
            out.light += limit(weight * lit * dusk * setup.lamp_gain, select(12.0, 1e5, first));
        }
        if TOWN && !on_ground && is_town(hit.item) {
            let dusk = 1.0 - smoothstep(0.0, 0.16, setup.sun.z);
            out.light += limit(weight * town_light * dusk * setup.lamp_gain, select(12.0, 1e5, first));
        }
        if looks[look].pattern == PAT_GLOW && setup.white == 0u {
            // 光る面は、日が沈むと、その色で光って周りも照らす
            let dusk = 1.0 - smoothstep(0.0, 0.16, setup.sun.z);
            out.light += limit(weight * s.rgb * GLOW * dusk * setup.lamp_gain, select(12.0, 1e5, first));
        }
        if first {
            out.rgb = max(s.rgb * (1.0 - s.metal) + s.metal, vec3f(0.02));
            out.normal = n;
            out.depth = hit.t;
        }
        // 5. 太陽と照明から直接届く光を足す
        let v = -d;
        o = p + plain * 5e-4;
        var direct = sunshine(o, n, v, s) + lamplight(o, n, v, s);
        // 薄い葉は、光の一部を黄緑にして裏へ通す
        let thin = (looks[look].pattern == PAT_LEAF || blade) && setup.white == 0u;
        let pale = s.rgb.b > 0.35;
        let through = s.rgb * select(vec3f(0.95, 0.95, 0.42), vec3f(0.92, 0.86, 0.90), pale);
        if blade { plain = n; }
        if thin { direct += glow_through(p, plain, through); }
        if shade < 1.0 {
            // 日光は、出ていく向きに別の葉があれば届かない
            let up = (1.0 - select(0.0, (p.z - floor_) / TALL, blade)) * TALL / max(setup.sun.z, 0.05);
            if setup.sun.z > 0.0 && lawn(p + setup.sun * 1e-3, setup.sun, up, floor_).t < up { direct *= 0.12; }
            weight *= shade;
        }
        out.light += limit(weight * direct, select(12.0, 1e5, first));
        diffuse += 1u;
        if diffuse >= setup.bounces { break; }
        // 6. 次に進む向きを選ぶ。薄い葉では、4割を裏へ通し、残りを反射させる。選んだ割合で割るので、平均は変わらない。
        if thin && rand() < 0.4 {
            let r = sqrt(rand());
            let a = rand() * 2.0 * PI;
            d = basis(-plain) * vec3f(r * cos(a), r * sin(a), sqrt(max(1.0 - r * r, 0.0)));
            o = p - plain * 5e-4;
            weight *= through / 0.4;
            let q = clamp(max(weight.r, max(weight.g, weight.b)) * 1.6, 0.08, 1.0);
            if rand() > q { break; }
            weight /= q;
            sharp = false;
            first = false;
            continue;
        }
        if thin { weight /= 0.6; }
        let l = sample_direction(s, n, v);
        if dot(l, plain) <= 0.0 { break; }
        let f = evaluate(s, n, v, l);
        if f.pdf <= 1e-7 { break; }
        // 選ばれやすさで割る。選ばれやすい向きばかり数えても、平均が正しい明るさになる。
        weight *= f.value / f.pdf;
        // 寄与の小さい経路は、確率 1 - q で打ち切る。続けるときに q で割るので、平均は変わらない（ロシアンルーレット）。
        // 葉や芝は反射する光が少ないので、早くから打ち切る
        if diffuse > 2u || thin {
            let q = clamp(max(weight.r, max(weight.g, weight.b)) * select(1.0, 1.6, thin), 0.05, select(0.95, 1.0, thin));
            if rand() > q { break; }
            weight /= q;
        }
        sharp = s.rough < 0.2 && s.metal > 0.5;
        first = false;
        d = l;
    }
    return out;
}

// 画素1つに、標本を1つ加える。明るさは total に足し、最初に当たった面の色、距離、向きは guide に平均で残す。
@compute @workgroup_size(8, 4)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let pixel = vec2u(id.x, id.y + setup.row);
    if pixel.x >= setup.size.x || pixel.y >= setup.size.y || id.y >= setup.rows { return; }
    let at = pixel.y * setup.size.x + pixel.x;
    seed = (at * 1973u + setup.frame * 9277u) ^ (setup.frame * 26699u + 0x9e3779b9u);
    rand();
    // 画素の中で位置をずらし、縁を滑らかにする
    let r = vec2f(rand() + rand(), rand() + rand()) - 0.5;
    let q = (vec2f(pixel) + r) / vec2f(setup.size) * 2.0 - 1.0;
    var eye = setup.eye;
    var d = setup.front + setup.right * q.x - setup.up * q.y;
    if setup.lens > 0.0 {
        // ぼけを付けるときは、レンズの開口の中の1点から、ピントの合う面の同じ点を狙う
        let r = sqrt(rand()) * setup.lens;
        let a = rand() * 2.0 * PI;
        let side = (normalize(setup.right) * cos(a) + normalize(setup.up) * sin(a)) * r;
        eye += side;
        d = d * (setup.focus / length(setup.front)) - side;
    }
    d = normalize(d);
    var c = path(eye, d, fract(hash(vec3f(vec2f(pixel), 7.0)) + f32(setup.frame) * 0.61803399));
    // 計算できなかった値（NaN）や、大きすぎる値は捨てる。1つでも足すと、その画素の平均が元に戻らない。
    if !(luminance(c.light) >= 0.0 && luminance(c.light) < 1e6) { c.light = vec3f(0.0); }
    if setup.frame == 0u { total[at] = vec4f(0.0); guide[at] = vec4u(0u); }
    let y = luminance(c.light);
    total[at] += vec4f(c.light, y * y);
    // 手がかりは平均を半精度で持つ
    let g = guide[at];
    let a = vec4f(unpack2x16float(g.x), unpack2x16float(g.y));
    let b = vec4f(unpack2x16float(g.z), unpack2x16float(g.w));
    // w には、手がかりに使えた標本の数を入れる
    if !c.valid { return; }
    let m = b.w;
    let a1 = a + (vec4f(c.rgb, min(c.depth, 6e4)) - a) / (m + 1.0);
    let b1 = vec4f(b.xyz + (c.normal - b.xyz) / (m + 1.0), min(m + 1.0, 2000.0));
    guide[at] = vec4u(pack2x16float(a1.xy), pack2x16float(a1.zw), pack2x16float(b1.xy), pack2x16float(b1.zw));
}
