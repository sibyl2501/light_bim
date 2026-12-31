// ---- 空と地面からの光。面の明るさ（real.wgsl）と、さえぎられる分の計算（develop.wgsl）で共通 ----
// 使う側は、probe.wgsl が求めた係数 probe を用意する。

// 向き n の面に、at 番目からの係数が表す光が当たる量（反射率1の面の明るさ）
fn gathered(at: u32, n: vec3f) -> vec3f {
    // 係数は、向きによる明るさの変化を9個の値にまとめたもの（2次までの球面調和関数）。
    // 0.282095 などは関数ごとの定数、1、2/3、1/4 は、面に斜めに当たる光ほど弱くなる分の重み。
    var c = probe[at].rgb * 0.282095;
    c += (probe[at + 1u].rgb * n.y + probe[at + 2u].rgb * n.z + probe[at + 3u].rgb * n.x) * 0.488603 * 2.0 / 3.0;
    c += (probe[at + 4u].rgb * n.x * n.y + probe[at + 5u].rgb * n.y * n.z + probe[at + 7u].rgb * n.x * n.z) * 1.092548 * 0.25;
    c += probe[at + 6u].rgb * 0.315392 * (3.0 * n.z * n.z - 1.0) * 0.25;
    c += probe[at + 8u].rgb * 0.546274 * (n.x * n.x - n.y * n.y) * 0.25;
    return max(c, vec3f(0.0));
}
