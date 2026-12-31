// 描くクラスタの三角形を、頂点番号の並びに書き出す。shader.wgsl の後ろにつなげて使う。
// 頂点シェーダーでクラスタを直接読むと、隣の三角形と共有する頂点も、三角形ごとに計算し直すことになる。
// 番号の並びにしておけば、GPU が計算済みの頂点を使い回す。裏を向いた三角形も、ここで除く。

struct Welded {
    // 三角形の多いクラスタの数。その後ろに、少ないクラスタが続く。
    large: u32,
    // 裏を向いた三角形も描くか（高さで切断するとき）
    both: u32,
    // 書き出す三角形の数
    total: u32,
    pad: u32,
    list: array<u32>,
}

@group(1) @binding(0) var<storage, read_write> welded: Welded;

// 三角形の多いクラスタと少ないクラスタの、書き出す三角形の数。実際の数が少なくても、この数で固定する。
const LARGE: u32 = 64u;
const SMALL: u32 = 16u;

// 三角形1つを、並列の処理1つで受け持つ。t は、書き出す並びの中での三角形の番号。
@compute @workgroup_size(64)
fn weld(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) local: u32) {
    let t = (group.x + group.y * 256u) * 64u + local;
    if t >= welded.total { return; }
    var n = t / LARGE;
    var k = t % LARGE;
    if n >= welded.large {
        let rest = t - welded.large * LARGE;
        n = welded.large + rest / SMALL;
        k = rest % SMALL;
    }
    // n はクラスタの番号、k はその中での三角形の番号になった。頂点の番号と位置を読む。
    let e = entries[n];
    let base = base_of(n);
    let i = instances[e.x];
    let step = select(2u, 3u, (i.style & 0x1000u) != 0u);
    var v: array<u32, 3>;
    var p: array<vec3f, 3>;
    for (var c = 0u; c < 3u; c++) {
        v[c] = index_byte(base, k * 3u + c) & 127u;
        let at = base + 48u + v[c] * step;
        p[c] = vec3f(unpack2x16snorm(clusters[at]), unpack2x16snorm(clusters[at + 1u]).x) * i.half;
    }
    // 視点を部材の向きに合わせて回し、面の表にあるかを調べる
    let away = camera.eye - i.center;
    let turn = cross(-i.rot.xyz, away) + i.rot.w * away;
    let eye = away + 2.0 * cross(-i.rot.xyz, turn);
    let front = dot(cross(p[1] - p[0], p[2] - p[0]), eye - p[0]) > 0.0;
    // 描かない三角形は、3つとも同じ番号にして、面積をなくす
    let shown = front || welded.both != 0u;
    for (var c = 0u; c < 3u; c++) {
        welded.list[t * 3u + c] = n << 7u | v[select(0u, c, shown)];
    }
}
