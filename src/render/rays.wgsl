// 光線が最初に当たる面を、GPU の専用の回路で探す（rays.rs）。search.wgsl の trace と同じ結果を返す。
// 部材の root は、ここでは階層の先頭ではなく、形の三角形の先頭を表す。
@group(0) @binding(13) var tree: acceleration_structure;

// 直方体の、当たった三角形の面の向き（rays.rs の cube と同じ順）
fn side(tri: u32) -> vec3f {
    let f = tri / 2u;
    let way = select(-1.0, 1.0, (f & 1u) == 1u);
    return vec3f(select(0.0, way, f < 2u), select(0.0, way, f == 2u || f == 3u), select(0.0, way, f >= 4u));
}

// ガラスの直方体で、出る側の面だけを数えればよいか。入る側の面も数えられるなら false。
fn only_out(it: Item, n: vec3f, o: vec3f, d: vec3f) -> bool {
    let lo = unturn(it.rot, o - it.center);
    let ld = unturn(it.rot, d);
    if dot(n, ld) <= 0.0 { return true; }
    let li = safe_inverse(ld);
    let mn = min((-it.half - lo) * li, (it.half - lo) * li);
    let t0 = max(mn.x, max(mn.y, mn.z));
    return t0 <= 1e-5 || !shown(o.z + d.z * t0);
}

// 点 o から向き d へ、far までの間で最初に当たる面。
// shadow なら、さえぎる物があるかだけを調べ、途中のガラスが通す光の割合を through に掛ける。
fn trace(o: vec3f, d: vec3f, far: f32, shadow: bool, through: ptr<function, f32>) -> Hit {
    var hit = Hit(far, BOX, vec3f(0.0), 0u, vec3f(0.0), BOX, vec2f(0.0));
    let cut = setup.clip.y < 1e8 || setup.clip.x > -1e8;
    // 1 はすべて不透明とみなす、2 はすべて調べる、4 は最初に当たったもので終える
    var flags = select(0u, 4u, shadow);
    if cut || TOWN && from_eye { flags |= 2u; } else if !shadow && !MAPPED { flags |= 1u; }
    // 想像の建物は2、ほかは1の部材
    let mask = select(255u, 1u, TOWN && without_town);
    var q: ray_query;
    rayQueryInitialize(&q, tree, RayDesc(flags, mask, 1e-5, far, o, d));
    // 不透明と分かっている面は回路が処理し、調べる必要のある面だけがここに来る
    while rayQueryProceed(&q) {
        let c = rayQueryGetCandidateIntersection(&q);
        let k = c.instance_custom_data;
        let it = items[k];
        if cut && !shown(o.z + d.z * c.t) { continue; }
        if TOWN && from_eye && ((it.look >> 8u) & 255u) == 3u && in_the_way(it.center, it.half, setup.eye) { continue; }
        if it.root == BOX {
            if shadow && is_glass(k, 0u) {
                if only_out(it, side(c.primitive_index), o, d) { *through *= 0.92; }
                continue;
            }
        } else {
            let i = it.root + c.primitive_index;
            let mat = triangles[i].mat & 255u;
            if MAPPED && i < setup.mapped && hollow(i, c.barycentrics, mat) { continue; }
            if shadow && is_glass(k, mat) {
                *through *= select(select(select(0.92, 0.75, mat == MAT_FROST), 0.35, mat == MAT_TINT), 0.72, mat == MAT_LOWE);
                continue;
            }
        }
        rayQueryConfirmIntersection(&q);
    }
    // 確定した面から、位置、法線、素材を求める
    let c = rayQueryGetCommittedIntersection(&q);
    if c.kind == RAY_QUERY_INTERSECTION_NONE { return hit; }
    let k = c.instance_custom_data;
    if shadow { hit.item = k; return hit; }
    let root = items[k].root;
    if root == BOX {
        let s = side(c.primitive_index);
        return Hit(c.t, k, s, 0u, s, BOX, vec2f(0.0));
    }
    let i = root + c.primitive_index;
    let tri = triangles[i];
    let b = c.barycentrics;
    let n = unpack_normal(tri.mat >> 8u) * (1.0 - b.x - b.y) + unpack_normal(tri.p1) * b.x + unpack_normal(tri.p2) * b.y;
    return Hit(c.t, k, normalize(cross(tri.e1, tri.e2)), tri.mat & 255u, normalize(n), select(BOX, i, MAPPED), select(vec2f(0.0), b, MAPPED));
}
