// 光線が最初に当たる面を、自前の階層（bvh.rs）をたどって探す。専用の回路がない機種で使う。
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
