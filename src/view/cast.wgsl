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
