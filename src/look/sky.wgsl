// ---- 空と雲。レンダリング（trace.wgsl）と、動かしている間の3D（real.wgsl）で共通 ----
// 使う側は、setup（sun、sunlight、clouds）、sky_table、noise を用意する。

// 空の明るさの表の大きさ（render/sun.rs の SKY_W、SKY_H）
const SKY = vec2u(128u, 64u);

// 向き d の空の明るさ。表の縦は高度、横は太陽からの方位で、近い4つの値を混ぜて読む。
// 明るさは地平線の近くで大きく変わるので、縦の目盛りは高度の平方根にして、低い所を細かくしてある。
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

// 地平線の山並み。雲を描くときだけ、遠くにかすんだ稜線を2重に重ねる。
fn hills(d: vec3f, base: vec3f) -> vec3f {
    if setup.clouds <= 0.0 || d.z > 0.09 { return base; }
    let q = normalize(d.xy);
    // far と near は、向きごとの稜線の高さ（視線の上向きの成分）。それより下を向く視線を、山の色にする。
    let far = 0.022 + 0.045 * noise(vec3f(q * 2.6, 2.0)) + 0.010 * noise(vec3f(q * 13.0, 5.0));
    let near = 0.004 + 0.020 * noise(vec3f(q * 5.0, 8.0)) + 0.006 * noise(vec3f(q * 60.0, 1.0));
    let haze = sky(vec3f(d.xy, 0.03));
    let light = luminance(setup.sunlight) * 0.02 + luminance(haze) * 0.18;
    if d.z < near { return mix(haze, vec3f(0.32, 0.46, 0.24) * light, 0.66); }
    if d.z < far { return mix(haze, vec3f(0.30, 0.42, 0.42) * light, 0.34); }
    return base;
}

// 薄い雲。空を高い所の平らな面に見立て、大きさの違う乱れを重ねる。
fn clouds(d: vec3f, base: vec3f) -> vec3f {
    if setup.clouds <= 0.0 || d.z < 0.015 { return base; }
    let p = d.xy / (d.z + 0.10);
    let q = vec3f(p.x * 0.55 + 3.1, p.y * 0.8 - 1.7, 0.5);
    // warp は模様をゆがめる量、n は雲の厚さ。5つのむらを、細かいものほど弱く重ねる。
    let warp = noise(q * 1.3) * 0.9;
    let n = noise(q + warp) * 0.50 + noise(q * 2.3 + warp) * 0.26 + noise(q * 5.1 + 7.0) * 0.14 + noise(q * 11.0) * 0.07 + noise(q * 23.0) * 0.03;
    // 厚さが edge を超えた所から雲になる。雲の量（clouds）が多いほど edge が下がり、空を広く覆う。a は雲の濃さ。
    let edge = 0.78 - 0.5 * setup.clouds;
    let a = smoothstep(edge, edge + 0.26, n) * smoothstep(0.015, 0.16, d.z);
    // 日の側の縁を明るく、厚い所を少し暗くする
    let to = vec3f(setup.sun.xy * 0.35, 0.0);
    let lit = clamp(0.5 + 2.2 * (n - noise(q + warp + to) * 0.62 - 0.19), 0.0, 1.0);
    let white = vec3f(luminance(setup.sunlight)) * 0.075 * (0.75 + 0.5 * lit) + base * 0.55;
    return mix(base, white, a * 0.92);
}
