// 光の経路を1画素ずつ追う（パストレーシング）。1回の実行で、各画素に標本を1つ加える。
const PI = 3.14159265;
const BOX = 0xffffffffu;
const SKY = vec2u(128u, 64u);

struct Setup {
    eye: vec3f, frame: u32,
    front: vec3f, bounces: u32,
    right: vec3f, lights: u32,
    up: vec3f, white: u32,
    sun: vec3f, sun_size: f32,
    sunlight: vec3f, ground: f32,
    clip: vec2f, size: vec2u,
    row: u32, rows: u32, ground_look: u32, lamp_gain: f32,
    exposure: f32, denoise: u32, passes: u32, pad: u32,
}
struct Node { min: vec3f, first: u32, max: vec3f, count: u32 }
struct Item { center: vec3f, root: u32, half: vec3f, look: u32, rot: vec4f }
struct Triangle { v: vec3f, mat: u32, e1: vec3f, p1: u32, e2: vec3f, p2: u32 }
struct Look { rgb: vec3f, rough: f32, metal: f32, pattern: u32, p0: u32, p1: u32 }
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

var<private> seed: u32;

fn rand() -> f32 {
    seed = seed * 747796405u + 2891336453u;
    let w = ((seed >> ((seed >> 28u) + 4u)) ^ seed) * 277803737u;
    return f32((w >> 22u) ^ w) * 2.3283064e-10;
}

fn hash(p: vec3f) -> f32 {
    var q = fract(p * vec3f(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yxz + 33.33);
    return fract((q.x + q.y) * q.z);
}

fn noise(p: vec3f) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = mix(mix(hash(i), hash(i + vec3f(1.0, 0.0, 0.0)), u.x), mix(hash(i + vec3f(0.0, 1.0, 0.0)), hash(i + vec3f(1.0, 1.0, 0.0)), u.x), u.y);
    let b = mix(mix(hash(i + vec3f(0.0, 0.0, 1.0)), hash(i + vec3f(1.0, 0.0, 1.0)), u.x), mix(hash(i + vec3f(0.0, 1.0, 1.0)), hash(i + vec3f(1.0)), u.x), u.y);
    return mix(a, b, u.z);
}

fn turn(q: vec4f, v: vec3f) -> vec3f {
    let t = cross(q.xyz, v) + q.w * v;
    return v + 2.0 * cross(q.xyz, t);
}
fn unturn(q: vec4f, v: vec3f) -> vec3f { return turn(vec4f(-q.xyz, q.w), v); }

// ---- 交差 ----

struct Hit {
    t: f32,
    item: u32,
    // 部材の座標での法線と素材
    normal: vec3f,
    mat: u32,
}

// 高さの範囲で切断しているとき、見える範囲にある点か
fn shown(z: f32) -> bool { return z >= setup.clip.x && z <= setup.clip.y; }

fn enter(n: Node, o: vec3f, inv: vec3f, far: f32) -> f32 {
    let a = (n.min - o) * inv;
    let b = (n.max - o) * inv;
    let lo = min(a, b);
    let hi = max(a, b);
    let t0 = max(max(lo.x, lo.y), max(lo.z, 0.0));
    let t1 = min(min(hi.x, hi.y), min(hi.z, far));
    return select(1e30, t0, t0 <= t1);
}

fn safe_inverse(d: vec3f) -> vec3f {
    return 1.0 / select(d, vec3f(1e-8), abs(d) < vec3f(1e-8));
}

// 植栽の葉：形状の表面を細かく抜き、葉の隙間を作る
fn is_gap(mat: u32, p: vec3f) -> bool {
    if mat != 8u { return false; }
    return noise(p * 19.0) * 0.7 + noise(p * 47.0) * 0.3 < 0.52;
}

fn is_glass(item: u32, mat: u32) -> bool {
    return mat == 2u || (mat == 0u && looks[items[item].look].pattern == 6u);
}

// shadow が true なら、間に不透明なものがあるかだけを調べ、ガラスを通った割合を through に掛ける
fn trace(o: vec3f, d: vec3f, far: f32, shadow: bool, through: ptr<function, f32>) -> Hit {
    var hit = Hit(far, BOX, vec3f(0.0), 0u);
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
            let near = select(n.first + 1u, n.first, a <= b);
            if min(a, b) < 1e29 {
                if max(a, b) < 1e29 && sp < 40u { stack[sp] = n.first + n.first + 1u - near; sp += 1u; }
                node = near;
                continue;
            }
        } else {
            for (var k = n.first; k < n.first + n.count; k++) {
                let it = items[k];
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
                        hit = Hit(t, k, s, 0u);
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
                                if is_gap(tri.mat, lo + ld * t) { continue; }
                                if shadow {
                                    if !is_glass(k, tri.mat) { hit.item = k; return hit; }
                                    *through *= 0.92;
                                } else {
                                    hit = Hit(t, k, normalize(cross(tri.e1, tri.e2)), tri.mat);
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

// ---- 空と地面 ----

fn sky(d: vec3f) -> vec3f {
    let alt = asin(clamp(d.z, 0.0, 1.0));
    let flat = normalize(vec2f(setup.sun.x, setup.sun.y) + vec2f(1e-6, 0.0));
    let side = normalize(d.xy + vec2f(1e-6, 0.0));
    let az = acos(clamp(dot(flat, side), -1.0, 1.0));
    let u = az / PI * f32(SKY.x) - 0.5;
    let v = sqrt(alt / (PI / 2.0)) * f32(SKY.y) - 0.5;
    let i = vec2u(u32(clamp(floor(u), 0.0, 126.0)), u32(clamp(floor(v), 0.0, 62.0)));
    let f = clamp(vec2f(u, v) - vec2f(i), vec2f(0.0), vec2f(1.0));
    let at = i.y * SKY.x + i.x;
    return mix(mix(sky_table[at].rgb, sky_table[at + 1u].rgb, f.x), mix(sky_table[at + SKY.x].rgb, sky_table[at + SKY.x + 1u].rgb, f.x), f.y);
}

// ---- 素材 ----

struct Surface { rgb: vec3f, rough: f32, metal: f32 }

fn grid_line(v: f32, size: f32, width: f32) -> f32 {
    let r = abs(fract(v / size + 0.5) - 0.5) * size;
    return 1.0 - smoothstep(width * 0.5, width, r);
}

// p は部材の座標での位置（m）、n は法線、half は部材の寸法の半分
fn surface(index: u32, p: vec3f, n: vec3f, half: vec3f, item: u32) -> Surface {
    let l = looks[index];
    var s = Surface(l.rgb, l.rough, l.metal);
    if setup.white != 0u && l.pattern != 7u {
        return Surface(vec3f(0.75), 0.95, 0.0);
    }
    let a = abs(n);
    // 面の上の2方向
    var uv = p.xy;
    if a.x >= a.y && a.x >= a.z { uv = p.yz; } else if a.y >= a.z { uv = p.xz; }
    switch l.pattern {
        case 1u: {
            // 木：最も長い方向に木目を通す。薄く広い面では板を並べる。
            var q = p;
            var h = half;
            if half.y > half.x && half.y >= half.z { q = p.yxz; h = half.yxz; } else if half.z > half.x { q = p.zxy; h = half.zxy; }
            var tone = 1.0;
            var id = f32(item % 97u);
            if h.y > 0.6 && h.z < 0.1 {
                let row = floor(q.y / 0.12);
                let shift = hash(vec3f(row, 3.0, 1.0)) * 1.8;
                let plank = floor((q.x + shift) / 1.82);
                id += row * 13.0 + plank * 7.0;
                tone = 0.82 + 0.34 * hash(vec3f(row, plank, 5.0));
                tone *= 1.0 - 0.55 * max(grid_line(q.y, 0.12, 0.0016), grid_line(q.x + shift, 1.82, 0.0016));
            }
            let g = noise(vec3f(q.x * 1.3, q.y * 26.0, q.z * 26.0) + id * 11.3);
            let fine = noise(vec3f(q.x * 9.0, q.y * 190.0, q.z * 190.0) + id);
            s.rgb *= tone * (0.78 + 0.30 * g + 0.12 * fine);
            s.rough = clamp(s.rough + 0.12 * (g - 0.5), 0.15, 1.0);
        }
        case 2u: {
            let g = noise(p * 1.7) * 0.6 + noise(p * 7.0) * 0.28 + noise(p * 60.0) * 0.12;
            s.rgb *= 0.84 + 0.30 * g;
            if index == 25u {
                // 打放し：型枠の目地と、間隔をそろえた穴
                let j = max(grid_line(uv.x, 1.8, 0.004), grid_line(uv.y, 0.9, 0.004));
                let c = abs(fract(uv / vec2f(0.6, 0.45)) - 0.5) * vec2f(0.6, 0.45);
                s.rgb *= 1.0 - 0.35 * j - 0.45 * (1.0 - smoothstep(0.011, 0.014, length(c)));
            }
        }
        case 3u: {
            let row = floor(uv.y / 0.075);
            let x = uv.x + 0.115 * (row - 2.0 * floor(row / 2.0));
            let m = max(grid_line(uv.y, 0.075, 0.009), grid_line(x, 0.23, 0.009));
            let k = hash(vec3f(floor(x / 0.23), row, 2.0));
            s.rgb = mix(s.rgb * (0.72 + 0.5 * k) * (0.9 + 0.2 * noise(p * 90.0)), vec3f(0.45, 0.43, 0.40), m);
        }
        case 4u: {
            var size = vec2f(0.3, 0.3);
            if a.z < 0.5 { size = vec2f(0.2, 0.1); }
            let m = max(grid_line(uv.x, size.x, 0.003), grid_line(uv.y, size.y, 0.003));
            let k = hash(vec3f(floor(uv / size), 4.0));
            s.rgb = mix(s.rgb * (0.9 + 0.2 * k), vec3f(0.30), m * 0.8);
            s.rough = mix(s.rough, 0.95, m);
        }
        case 5u: {
            let g = noise(p * 0.7) * 0.5 + noise(p * 5.0) * 0.3 + noise(p * 45.0) * 0.4;
            s.rgb *= vec3f(0.75 + 0.5 * g, 0.62 + 0.7 * g, 0.7 + 0.4 * g);
        }
        case 8u: { s.rgb *= 0.85 + 0.3 * noise(p * 380.0); }
        default: {}
    }
    s.rgb = clamp(s.rgb, vec3f(0.0), vec3f(0.95));
    return s;
}

fn basis(n: vec3f) -> mat3x3f {
    let s = select(-1.0, 1.0, n.z >= 0.0);
    let a = -1.0 / (s + n.z);
    let b = n.x * n.y * a;
    return mat3x3f(vec3f(1.0 + s * n.x * n.x * a, s * b, -s * n.x), vec3f(b, s + n.y * n.y * a, -n.y), n);
}

fn luminance(c: vec3f) -> f32 { return dot(c, vec3f(0.2126, 0.7152, 0.0722)); }

fn fresnel(f0: vec3f, c: f32) -> vec3f {
    return f0 + (1.0 - f0) * pow(clamp(1.0 - c, 0.0, 1.0), 5.0);
}

// 面の反射率 × cos と、その向きが選ばれる確率密度。v と l は面から離れる向き。
struct Bsdf { value: vec3f, pdf: f32 }

fn chance(s: Surface, nv: f32) -> f32 {
    let f = luminance(fresnel(mix(vec3f(0.04), s.rgb, s.metal), nv));
    let d = luminance(s.rgb) * (1.0 - s.metal);
    return clamp(f / max(f + d, 1e-4), 0.08, 1.0);
}

fn evaluate(s: Surface, n: vec3f, v: vec3f, l: vec3f) -> Bsdf {
    let nl = dot(n, l);
    let nv = max(dot(n, v), 1e-3);
    if nl <= 0.0 { return Bsdf(vec3f(0.0), 0.0); }
    let h = normalize(v + l);
    let nh = clamp(dot(n, h), 0.0, 1.0);
    let vh = clamp(dot(v, h), 1e-4, 1.0);
    let a = max(s.rough * s.rough, 0.002);
    let a2 = a * a;
    let k = nh * nh * (a2 - 1.0) + 1.0;
    let d = a2 / (PI * k * k);
    let gv = 2.0 * nv / (nv + sqrt(a2 + (1.0 - a2) * nv * nv));
    let gl = 2.0 * nl / (nl + sqrt(a2 + (1.0 - a2) * nl * nl));
    let f = fresnel(mix(vec3f(0.04), s.rgb, s.metal), vh);
    let spec = f * d * gv * gl / (4.0 * nv);
    let diffuse = (1.0 - f) * (1.0 - s.metal) * s.rgb / PI * nl;
    let p = chance(s, nv);
    return Bsdf(spec + diffuse, p * d * gv / (4.0 * nv) + (1.0 - p) * nl / PI);
}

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
    let r = sqrt(r1);
    return m * vec3f(r * cos(r2), r * sin(r2), sqrt(max(1.0 - r1, 0.0)));
}

// ---- 光源 ----

fn visible(o: vec3f, d: vec3f, far: f32) -> f32 {
    var through = 1.0;
    let h = trace(o, d, far, true, &through);
    return select(0.0, through, h.item == BOX);
}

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

fn lamplight(p: vec3f, n: vec3f, v: vec3f, s: Surface) -> vec3f {
    if setup.lights == 0u { return vec3f(0.0); }
    let i = lights[min(u32(rand() * f32(setup.lights)), setup.lights - 1u)];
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
    return f.value * i.rgb * i.glow * setup.lamp_gain * area * facing / d2 * f32(setup.lights) * visible(p, l, near);
}

// ---- 経路 ----

fn limit(c: vec3f, most: f32) -> vec3f {
    let m = max(c.r, max(c.g, c.b));
    return select(c, c * most / m, m > most);
}

// valid が false なら、手がかりには使わない（ガラスに映った像など）
struct Result { light: vec3f, rgb: vec3f, normal: vec3f, depth: f32, valid: bool }

fn path(origin: vec3f, direction: vec3f, spread: f32) -> Result {
    var o = origin;
    var d = direction;
    var out = Result(vec3f(0.0), vec3f(1.0), vec3f(0.0), 1e4, true);
    var weight = vec3f(1.0);
    var first = true;
    // 直前が鏡のような反射か、視点から直接か。光源そのものを見せてよいときだけ true。
    var sharp = true;
    var diffuse = 0u;
    // 視点から最初に当たるガラスでの、反射か透過かの選択。標本の間で偏りなく散らす。
    var choice = spread;
    // 明るさの単位は太陽の強さによるので、夜や室内でも同じ割合で外れ値を抑える
    for (var bounce = 0u; bounce < setup.bounces + 12u; bounce++) {
        var none = 1.0;
        var hit = trace(o, d, 1e5, false, &none);
        // 地面
        var on_ground = false;
        if d.z < -1e-5 && shown(setup.ground) {
            let t = (setup.ground - o.z) / d.z;
            if t > 1e-4 && t < hit.t && t < 2e4 { hit.t = t; hit.item = BOX; on_ground = true; }
        }
        if hit.item == BOX && !on_ground {
            var c = sky(vec3f(d.xy, max(d.z, 0.0)));
            if sharp && dot(d, setup.sun) > cos(setup.sun_size) && setup.sun.z > 0.0 {
                // 鏡に映る太陽。強すぎる点を避けるため、明るさに上限を設ける。
                c += min(setup.sunlight / (PI * setup.sun_size * setup.sun_size), vec3f(400.0));
            }
            out.light += limit(weight * c, select(12.0, 1e5, first));
            break;
        }
        let p = o + d * hit.t;
        var n = vec3f(0.0, 0.0, 1.0);
        var s: Surface;
        var look = setup.ground_look;
        if on_ground {
            s = surface(look, vec3f(p.xy, 0.0), n, vec3f(1e3, 1e3, 1.0), 0u);
        } else {
            let it = items[hit.item];
            n = turn(it.rot, hit.normal);
            let back = dot(n, d) > 0.0;
            look = it.look;
            if hit.mat != 0u { look = select(36u + hit.mat, 20u + hit.mat, hit.mat < 4u); }
            if looks[look].pattern == 6u {
                // ガラス：一部を反射し、残りはまっすぐ通す
                let c = abs(dot(n, d));
                let f = 0.04 + 0.96 * pow(1.0 - c, 5.0);
                let pick = select(rand(), choice, first);
                choice = fract(choice * 7.0 + 0.37);
                if pick < f {
                    if first { out.valid = false; }
                    let m = select(n, -n, back);
                    d = reflect(d, m);
                    o = p + m * 5e-4;
                } else {
                    weight *= vec3f(0.955, 0.985, 0.975);
                    o = p + d * 5e-4;
                }
                continue;
            }
            if back && (setup.clip.y < 1e8 || setup.clip.x > -1e8) {
                // 切断した部材の内側が見えているので、切り口として塗る
                if first { out.rgb = vec3f(1.0); out.normal = vec3f(0.0, 0.0, 1.0); out.depth = hit.t; }
                out.light += weight * vec3f(0.018, 0.02, 0.024) * (luminance(setup.sunlight) * 0.3 + luminance(sky(vec3f(0.0, 0.0, 1.0))) * 3.0);
                break;
            }
            if back { n = -n; }
            if hit.mat == 8u {
                // 葉は向きがばらばらなので、法線を揺らす
                let k = floor(unturn(it.rot, p - it.center) * 23.0);
                n = normalize(n + 1.1 * (vec3f(hash(k), hash(k + 5.1), hash(k + 9.3)) - 0.5));
                if dot(n, d) > 0.0 { n = normalize(n - 2.0 * dot(n, d) * d); }
            }
            s = surface(look, unturn(it.rot, p - it.center), hit.normal, it.half, hit.item);
        }
        if looks[look].pattern == 7u {
            if first { out.rgb = vec3f(1.0); out.normal = n; out.depth = hit.t; }
            // 照明器具。直接照らす分は lamplight で数えているので、見えるときだけ加える。
            if sharp { out.light += weight * s.rgb * setup.lamp_gain * 1.2; }
            break;
        }
        if first {
            out.rgb = max(s.rgb * (1.0 - s.metal) + s.metal, vec3f(0.02));
            out.normal = n;
            out.depth = hit.t;
        }
        let v = -d;
        o = p + n * 5e-4;
        let direct = sunshine(o, n, v, s) + lamplight(o, n, v, s);
        out.light += limit(weight * direct, select(12.0, 1e5, first));
        diffuse += 1u;
        if diffuse >= setup.bounces { break; }
        let l = sample_direction(s, n, v);
        let f = evaluate(s, n, v, l);
        if f.pdf <= 1e-7 { break; }
        weight *= f.value / f.pdf;
        // 寄与の小さい経路は、確率で打ち切る
        if diffuse > 2u {
            let q = clamp(max(weight.r, max(weight.g, weight.b)), 0.05, 0.95);
            if rand() > q { break; }
            weight /= q;
        }
        sharp = s.rough < 0.2 && s.metal > 0.5;
        first = false;
        d = l;
    }
    return out;
}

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
    let d = normalize(setup.front + setup.right * q.x - setup.up * q.y);
    var c = path(setup.eye, d, fract(hash(vec3f(vec2f(pixel), 7.0)) + f32(setup.frame) * 0.61803399));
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
