// 影の画像から、日光が届くかを調べる。使う側は、setup（sun、across、along、maps）、sun_maps、nearer を用意する。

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
