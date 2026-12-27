// ふだんの3Dに、日なたと影の区別を付ける。面の色と陰影は shader.wgsl の shade をそのまま使う。

// 光の条件。shadow.rs の Setup と、項目の順と大きさをそろえる。
struct Setup {
    sun: vec3f, pad: f32,
    // 影の画像の、横と縦の向き
    across: vec4f, along: vec4f,
    // 影の画像ごとの、写した範囲の中心（視点からの差）と、幅の半分（m）。幅が 0 なら、まだない。
    maps: array<vec4f, 4>,
}

@group(1) @binding(0) var<uniform> setup: Setup;
@group(1) @binding(1) var sun_maps: texture_depth_2d_array;
@group(1) @binding(2) var nearer: sampler_comparison;

// 光の来る向きと、日光が届く割合を、shade に渡す
fn face_sun(in: Varying) {
    var n = normalize(cross(dpdx(in.rel), dpdy(in.rel)));
    n = select(n, -n, dot(n, in.rel) > 0.0);
    sun_from = setup.sun;
    sun_share = select(0.0, sunlit(in.rel, n, true), dot(n, setup.sun) > 0.0);
    sun_fill = 0.32 * (1.0 - sun_share);
}

@fragment
fn fs_shade(in: Varying) -> @location(0) vec4f {
    face_sun(in);
    return shade(in, true);
}

@fragment
fn fs_shade_clip(in: Varying, @builtin(front_facing) front: bool) -> Cut {
    face_sun(in);
    return cut_at(in, front);
}

@fragment
fn fs_shade_glass(in: Varying) -> Glass {
    face_sun(in);
    return glass(shade(in, true));
}

@fragment
fn fs_shade_glass_clip(in: Varying) -> Glass {
    face_sun(in);
    return glass_at(in);
}

