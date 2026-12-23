//! 部材のパラメータから表示用の形状を作る。
//!
//! どの部材も、原点を中心とする外接直方体（params の先頭3値が x, y, z の寸法）に
//! ちょうど収まるように作る。形状を作らなくても外接直方体が分かるので、
//! 索引の作成と視野判定に形状は要らない。

use glam::Vec3;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
#[repr(u8)]
pub enum Kind {
    Column = 0,
    Light = 1,
    Wall = 2,
    Slab = 3,
    Beam = 4,
    Window = 5,
    Door = 6,
    Desk = 7,
    Chair = 8,
    Basin = 9,
    Railing = 10,
    Pipe = 11,
    Sprinkler = 12,
    /// 断面と押し出しで表す汎用の立体。編集する部材はすべてこれか、単純な直方体になる。
    Solid = 13,
}

pub const KINDS: [(Kind, &str); 14] = [
    (Kind::Column, "柱"),
    (Kind::Light, "照明"),
    (Kind::Wall, "壁"),
    (Kind::Slab, "床"),
    (Kind::Beam, "梁"),
    (Kind::Window, "窓"),
    (Kind::Door, "ドア"),
    (Kind::Desk, "机"),
    (Kind::Chair, "椅子"),
    (Kind::Basin, "洗面器"),
    (Kind::Railing, "手すり"),
    (Kind::Pipe, "配管"),
    (Kind::Sprinkler, "スプリンクラー"),
    (Kind::Solid, "立体"),
];

impl Kind {
    pub fn from_u8(v: u8) -> Option<Kind> {
        KINDS.get(v as usize).map(|k| k.0)
    }
    pub fn label(self) -> &'static str {
        KINDS[self as usize].1
    }
    /// 外接直方体そのものが正確な形状になる部材。形状データを作る必要がない。
    pub fn is_box(self) -> bool {
        matches!(self, Kind::Column | Kind::Light)
    }
}

#[derive(Default, Clone)]
pub struct Mesh {
    pub pos: Vec<[f32; 3]>,
    pub idx: Vec<u32>,
}

pub type P2 = [f32; 2];

pub fn area2(p: &[P2]) -> f32 {
    (0..p.len())
        .map(|i| {
            let (a, b) = (p[i], p[(i + 1) % p.len()]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum()
}

fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<P2> {
    vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
}

impl Mesh {
    pub fn triangles(&self) -> usize {
        self.idx.len() / 3
    }

    /// 穴のある2D断面を w0 から w1 まで押し出す。map は向きを保つ座標変換。
    fn extrude(
        &mut self,
        outer: &[P2],
        holes: &[Vec<P2>],
        w0: f32,
        w1: f32,
        map: impl Fn(f32, f32, f32) -> [f32; 3],
    ) {
        let mut rings: Vec<Vec<P2>> = vec![outer.to_vec()];
        rings.extend(holes.iter().cloned());
        for (i, r) in rings.iter_mut().enumerate() {
            // 外周は反時計回り、穴は時計回りに揃える
            if (area2(r) > 0.0) != (i == 0) {
                r.reverse();
            }
        }
        let flat: Vec<f32> = rings.iter().flatten().flat_map(|p| [p[0], p[1]]).collect();
        let mut starts = vec![];
        let mut n = 0;
        for r in &rings {
            starts.push(n);
            n += r.len();
        }
        let tris = earcutr::earcut(&flat, &starts[1..], 2).unwrap_or_default();
        let base = self.pos.len() as u32;
        for w in [w0, w1] {
            for p in rings.iter().flatten() {
                self.pos.push(map(p[0], p[1], w));
            }
        }
        let n = n as u32;
        for t in tris.chunks_exact(3) {
            let p = |i: usize| [flat[i * 2], flat[i * 2 + 1]];
            let (a, mut b, mut c) = (t[0], t[1], t[2]);
            if area2(&[p(a), p(b), p(c)]) < 0.0 {
                std::mem::swap(&mut b, &mut c);
            }
            let (a, b, c) = (a as u32 + base, b as u32 + base, c as u32 + base);
            self.idx.extend([a, c, b, a + n, b + n, c + n]);
        }
        for (r, s) in rings.iter().zip(&starts) {
            for i in 0..r.len() {
                let a = base + (s + i) as u32;
                let b = base + (s + (i + 1) % r.len()) as u32;
                self.idx.extend([a, b, b + n, a, b + n, a + n]);
            }
        }
    }

    /// 平面（xy）の断面を z 方向に押し出す
    fn prism(&mut self, outer: &[P2], holes: &[Vec<P2>], z0: f32, z1: f32) {
        self.extrude(outer, holes, z0, z1, |u, v, w| [u, v, w]);
    }

    /// 立面（xz）の断面を厚さ y 方向に押し出す
    fn panel(&mut self, outer: &[P2], holes: &[Vec<P2>], y0: f32, y1: f32) {
        self.extrude(outer, holes, -y1, -y0, |u, v, w| [u, -w, v]);
    }

    fn cuboid(&mut self, min: [f32; 3], max: [f32; 3]) {
        self.prism(&rect(min[0], min[1], max[0], max[1]), &[], min[2], max[2]);
    }

    /// 半径の変化を (半径, z) の折れ線で与え、z 軸まわりに回転させる。
    /// 折れ線の両端の半径は 0 とし、下端から外側を通って上端へ向かう。
    fn revolve(&mut self, profile: &[P2], seg: u32, cx: f32, cy: f32) {
        let base = self.pos.len() as u32;
        let last = profile.len() - 1;
        self.pos.push([cx, cy, profile[0][1]]);
        for p in &profile[1..last] {
            for s in 0..seg {
                let a = s as f32 / seg as f32 * std::f32::consts::TAU;
                self.pos.push([cx + p[0] * a.cos(), cy + p[0] * a.sin(), p[1]]);
            }
        }
        self.pos.push([cx, cy, profile[last][1]]);
        let ring = |k: usize, s: u32| base + 1 + k as u32 * seg + s % seg;
        let top = self.pos.len() as u32 - 1;
        for s in 0..seg {
            self.idx.extend([base, ring(0, s + 1), ring(0, s)]);
            for k in 0..last - 2 {
                let (a, b) = (ring(k, s), ring(k, s + 1));
                let (c, d) = (ring(k + 1, s), ring(k + 1, s + 1));
                self.idx.extend([a, b, d, a, d, c]);
            }
            self.idx.extend([ring(last - 2, s), ring(last - 2, s + 1), top]);
        }
    }

    fn cylinder(&mut self, cx: f32, cy: f32, r: f32, z0: f32, z1: f32, seg: u32) {
        self.revolve(&[[0.0, z0], [r, z0], [r, z1], [0.0, z1]], seg, cx, cy);
    }

    #[cfg(test)]
    pub fn bounds(&self) -> (Vec3, Vec3) {
        self.pos.iter().fold(
            (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
            |(lo, hi), p| (lo.min(Vec3::from(*p)), hi.max(Vec3::from(*p))),
        )
    }

    /// 符号付き体積。面の向きが外向きに揃っていれば正になる。
    #[cfg(test)]
    pub fn volume(&self) -> f32 {
        let p = |i: u32| Vec3::from(self.pos[i as usize]);
        self.idx
            .chunks_exact(3)
            .map(|t| p(t[0]).dot(p(t[1]).cross(p(t[2]))) / 6.0)
            .sum()
    }
}

/// パラメータから形状を作る。同じ入力からは常に同じ形状ができる。
pub fn build(kind: Kind, p: &[f32]) -> Mesh {
    let (sx, sy, sz) = (p[0], p[1], p[2]);
    let (hx, hy, hz) = (sx / 2.0, sy / 2.0, sz / 2.0);
    let mut m = Mesh::default();
    match kind {
        Kind::Column | Kind::Light => m.cuboid([-hx, -hy, -hz], [hx, hy, hz]),
        Kind::Wall => {
            // p[3..] は開口 (左端, 下端, 幅, 高さ) の並び。左から順に、重ならないこと。
            let mut outer = vec![[-hx, -hz]];
            let mut holes = vec![];
            for o in p[3..].chunks_exact(4) {
                let (x0, z0) = (o[0] - hx, o[1] - hz);
                let (x1, z1) = (x0 + o[2], z0 + o[3]);
                if o[1] <= 0.0 {
                    // 床まで開く開口は穴ではなく、外周の切り欠きにする
                    outer.extend([[x0, -hz], [x0, z1], [x1, z1], [x1, -hz]]);
                } else {
                    holes.push(rect(x0, z0, x1, z1));
                }
            }
            outer.extend([[hx, -hz], [hx, hz], [-hx, hz]]);
            m.panel(&outer, &holes, -hy, hy);
        }
        Kind::Slab => {
            // p[3..7] は階段などの吹き抜け (左端, 手前端, 幅, 奥行)
            let (x, y) = (p[3] - hx, p[4] - hy);
            let hole = rect(x, y, x + p[5], y + p[6]);
            m.prism(&rect(-hx, -hy, hx, hy), &[hole], -hz, hz);
        }
        Kind::Beam => {
            // H形鋼。p[3] はウェブ厚、p[4] はフランジ厚
            let (w, f) = (p[3] / 2.0, hz - p[4]);
            let section = [
                [-hy, -hz], [hy, -hz], [hy, -f], [w, -f], [w, f], [hy, f],
                [hy, hz], [-hy, hz], [-hy, f], [-w, f], [-w, -f], [-hy, -f],
            ];
            m.extrude(&section, &[], -hx, hx, |u, v, w| [w, u, v]);
        }
        Kind::Window => {
            let panes = p[3].max(1.0) as usize;
            let t = 0.05;
            let w = (sx - t * (panes + 1) as f32) / panes as f32;
            let holes: Vec<_> = (0..panes)
                .map(|i| {
                    let x = -hx + t + i as f32 * (w + t);
                    rect(x, -hz + t, x + w, hz - t)
                })
                .collect();
            m.panel(&rect(-hx, -hz, hx, hz), &holes, -hy, hy);
            for h in &holes {
                m.cuboid([h[0][0], -0.006, h[0][1]], [h[2][0], 0.006, h[2][1]]);
            }
        }
        Kind::Door => {
            let t = 0.04;
            let frame = [
                [-hx, -hz], [-hx + t, -hz], [-hx + t, hz - t], [hx - t, hz - t],
                [hx - t, -hz], [hx, -hz], [hx, hz], [-hx, hz],
            ];
            m.panel(&frame, &[], -hy * 0.6, hy * 0.6);
            m.cuboid([-hx + t, -0.02, -hz + 0.005], [hx - t, 0.02, hz - t]);
            for (y0, y1) in [(-hy, -0.02), (0.02, hy)] {
                m.cuboid([hx - 0.16, y0, -0.01], [hx - 0.08, y1, 0.01]);
                m.cylinder(hx - 0.12, (y0 + y1) / 2.0, 0.012, -0.12, 0.12, 12);
            }
        }
        Kind::Desk => {
            m.cuboid([-hx, -hy, hz - 0.03], [hx, hy, hz]);
            for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                let (cx, cy) = (x * (hx - 0.05), y * (hy - 0.05));
                m.cylinder(cx, cy, 0.025, -hz, hz - 0.03, 16);
            }
            for i in 0..3 {
                let z = hz - 0.05 - 0.15 * i as f32;
                m.cuboid([hx - 0.5, -hy + 0.02, z - 0.14], [hx - 0.1, hy - 0.05, z]);
            }
        }
        Kind::Chair => {
            m.cuboid([-hx, -hy, -0.04], [hx, hy, 0.02]);
            m.cuboid([-hx * 0.9, hy - 0.05, 0.02], [hx * 0.9, hy, hz]);
            m.cylinder(0.0, 0.0, 0.03, -hz + 0.08, -0.04, 16);
            m.cuboid([-hx, -0.025, -hz + 0.05], [hx, 0.025, -hz + 0.08]);
            m.cuboid([-0.025, -hy, -hz + 0.05], [0.025, hy, -hz + 0.08]);
            for (x, y) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
                let (cx, cy) = (x * (hx - 0.03), y * (hy - 0.03));
                m.cylinder(cx, cy, 0.025, -hz, -hz + 0.05, 12);
            }
        }
        Kind::Basin => {
            let r = hx.min(hy);
            let mut prof = vec![[0.0, -hz], [r * 0.35, -hz], [r * 0.3, -hz * 0.2]];
            for i in 0..=8 {
                let a = i as f32 / 8.0 * std::f32::consts::FRAC_PI_2;
                prof.push([r * (0.3 + 0.7 * a.sin()), hz - hz * 0.9 * a.cos()]);
            }
            for i in 0..=6 {
                let a = i as f32 / 6.0 * std::f32::consts::FRAC_PI_2;
                prof.push([r * 0.9 * a.cos(), hz - hz * 0.6 * a.sin()]);
            }
            let n = prof.len() - 1;
            prof[n][0] = 0.0;
            m.revolve(&prof, 48, 0.0, 0.0);
        }
        Kind::Railing => {
            m.cuboid([-hx, -hy, hz - 0.04], [hx, hy, hz]);
            m.cuboid([-hx, -hy, -hz], [hx, hy, -hz + 0.02]);
            let n = (sx / 0.11).floor().max(1.0) as u32;
            for i in 0..n {
                let x = -hx + sx * (i as f32 + 0.5) / n as f32;
                m.cylinder(x, 0.0, hy * 0.5, -hz + 0.02, hz - 0.04, 10);
            }
        }
        Kind::Pipe => {
            // 縦管。両端と中央に継手が付く
            let r = hx.min(hy);
            let thin = r * 0.8;
            let prof = [
                [0.0, -hz], [r, -hz], [r, -hz + 0.1], [thin, -hz + 0.1], [thin, -0.05], [r, -0.05],
                [r, 0.05], [thin, 0.05], [thin, hz - 0.1], [r, hz - 0.1], [r, hz], [0.0, hz],
            ];
            m.revolve(&prof, 24, 0.0, 0.0);
        }
        Kind::Sprinkler => {
            let r = hx.min(hy);
            let prof = [
                [0.0, -hz], [r * 0.5, -hz], [r * 0.5, -hz * 0.8], [r * 0.2, -hz * 0.8],
                [r * 0.2, hz * 0.5], [r, hz * 0.5], [r, hz], [0.0, hz],
            ];
            m.revolve(&prof, 16, 0.0, 0.0);
        }
        Kind::Solid => {
            let (axis, h, s0, s1) = (p[3], p[4], p[5], p[6]);
            let mut rings: Vec<Vec<P2>> = vec![];
            let mut at = 8;
            for _ in 0..p[7] as usize {
                let n = p[at] as usize;
                rings.push(p[at + 1..at + 1 + n * 2].chunks_exact(2).map(|c| [c[0], c[1]]).collect());
                at += 1 + n * 2;
            }
            let Some((outer, holes)) = rings.split_first() else { return m };
            match axis as u8 {
                0 => m.extrude(outer, holes, -h, h, |u, v, w| {
                    [w + v * if w < 0.0 { s0 } else { s1 }, u, v]
                }),
                1 => {
                    let lo = outer.iter().fold(f32::MAX, |a, p| a.min(p[0])) + 1e-4;
                    let hi = outer.iter().fold(f32::MIN, |a, p| a.max(p[0])) - 1e-4;
                    m.extrude(outer, holes, -h, h, |u, v, w| {
                        let shear = if u < lo { s0 } else if u > hi { s1 } else { 0.0 };
                        [u - w * shear, -w, v]
                    });
                }
                _ => m.extrude(outer, holes, -h, h, |u, v, w| [u, v, w + u * s0 + v * s1]),
            }
        }
    }
    m
}

/// Kind::Solid のパラメータを作る。rings は外周と穴で、外接長方形の中心を原点とする。
/// - axis 0：断面 (y, z) を x 方向へ。s0, s1 は両端の切り口の傾き（z あたりの x）
/// - axis 1：立面 (x, z) を y 方向へ。s0, s1 は左右の端の傾き（y あたりの x、壁の留め用）
/// - axis 2：平面 (x, y) を z 方向へ。s0, s1 は x, y 方向の勾配
pub fn solid(axis: u8, half: f32, s0: f32, s1: f32, rings: &[Vec<P2>]) -> Vec<f32> {
    let extent = |k: usize| rings.iter().flatten().fold(0f32, |a, p| a.max(p[k].abs()));
    let (u, v) = (extent(0), extent(1));
    let s = s0.abs().max(s1.abs());
    let size = match axis {
        0 => [half + v * s, u, v],
        1 => [u + half * s, half, v],
        _ => [u, v, half + u * s0.abs() + v * s1.abs()],
    };
    let mut p = vec![size[0] * 2.0, size[1] * 2.0, size[2] * 2.0, axis as f32, half, s0, s1, rings.len() as f32];
    for r in rings {
        p.push(r.len() as f32);
        p.extend(r.iter().flatten());
    }
    p
}

pub fn half_size(params: &[f32]) -> Vec3 {
    Vec3::new(params[0], params[1], params[2]) / 2.0
}

// ---- クラスタ ----

pub const CLUSTER_BYTES: usize = 1024;
pub const CLUSTER_TRIS: usize = 64;
const INDEX_BYTES: usize = CLUSTER_TRIS * 3;
/// 1頂点は i16 が4つ（x, y, z, 予備）で8バイト
const CLUSTER_VERTS: usize = (CLUSTER_BYTES - INDEX_BYTES) / 8;

/// 三角形64個以下のまとまり。大きさが固定なので、GPUメモリの断片化が起きない。
/// 先頭192バイトが頂点番号（下位7bit）、残りが量子化した頂点。
/// 頂点番号の最上位bitは、その頂点から次の頂点への辺を輪郭線として描く印。
#[derive(Clone, Copy)]
#[repr(C, align(4))]
pub struct Cluster(pub [u8; CLUSTER_BYTES]);

pub fn quantize(p: [f32; 3], half: Vec3) -> [i16; 4] {
    let q = |v: f32, h: f32| (v / h * 32767.0).round().clamp(-32767.0, 32767.0) as i16;
    [q(p[0], half.x), q(p[1], half.y), q(p[2], half.z), 0]
}

/// 輪郭線として描く辺（面の向きが30度以上変わる辺）
pub fn sharp_edges(mesh: &Mesh) -> std::collections::HashSet<(u32, u32)> {
    let p = |i: u32| Vec3::from(mesh.pos[i as usize]);
    let mut first = std::collections::HashMap::<(u32, u32), Vec3>::new();
    let mut smooth = std::collections::HashSet::new();
    for t in mesh.idx.chunks_exact(3) {
        let n = (p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0])).normalize_or_zero();
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let key = (a.min(b), a.max(b));
            match first.get(&key) {
                Some(m) if m.dot(n) > 0.866 => {
                    smooth.insert(key);
                }
                Some(_) => {}
                None => {
                    first.insert(key, n);
                }
            }
        }
    }
    first.into_keys().filter(|k| !smooth.contains(k)).collect()
}

pub fn clusters(mesh: &Mesh, half: Vec3) -> Vec<Cluster> {
    let sharp = sharp_edges(mesh);
    let mut out = vec![];
    let mut cur = Cluster([0; CLUSTER_BYTES]);
    let (mut verts, mut tris) = (Vec::<u32>::new(), 0);
    for t in mesh.idx.chunks_exact(3) {
        let added = t.iter().filter(|v| !verts.contains(v)).count();
        if tris == CLUSTER_TRIS || verts.len() + added > CLUSTER_VERTS {
            out.push(cur);
            cur = Cluster([0; CLUSTER_BYTES]);
            verts.clear();
            tris = 0;
        }
        for (k, v) in t.iter().enumerate() {
            let slot = verts.iter().position(|x| x == v).unwrap_or_else(|| {
                let at = INDEX_BYTES + verts.len() * 8;
                let q = quantize(mesh.pos[*v as usize], half);
                cur.0[at..at + 8].copy_from_slice(bytemuck::cast_slice(&q));
                verts.push(*v);
                verts.len() - 1
            });
            let next = t[(k + 1) % 3];
            let edge = sharp.contains(&(*v.min(&next), *v.max(&next)));
            cur.0[tris * 3 + k] = slot as u8 | (edge as u8) << 7;
        }
        tris += 1;
    }
    if tris > 0 {
        out.push(cur);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 全種類の代表的なパラメータ
    fn samples() -> Vec<(Kind, Vec<f32>)> {
        vec![
            (Kind::Column, vec![0.6, 0.6, 3.0]),
            (Kind::Light, vec![1.2, 0.3, 0.08]),
            (Kind::Wall, vec![6.0, 0.15, 2.8, 1.0, 0.0, 0.9, 2.1, 3.0, 0.9, 1.6, 1.2]),
            (Kind::Slab, vec![48.0, 14.4, 0.2, 2.0, 3.0, 2.5, 5.0]),
            (Kind::Beam, vec![6.0, 0.2, 0.4, 0.008, 0.013]),
            (Kind::Window, vec![3.0, 0.1, 1.5, 3.0]),
            (Kind::Door, vec![0.9, 0.2, 2.1]),
            (Kind::Desk, vec![1.4, 0.7, 0.72]),
            (Kind::Chair, vec![0.5, 0.5, 0.9]),
            (Kind::Basin, vec![0.5, 0.5, 0.8]),
            (Kind::Railing, vec![6.0, 0.05, 1.1]),
            (Kind::Pipe, vec![0.1, 0.1, 3.0]),
            (Kind::Sprinkler, vec![0.06, 0.06, 0.08]),
            // 両端を斜めに切った垂木、留めにした窓付きの壁、勾配のある多角形の板
            (Kind::Solid, solid(0, 2.0, 0.4, 0.4, &[rect(-0.03, -0.05, 0.03, 0.05)])),
            (Kind::Solid, solid(1, 0.09, 1.0, -1.0, &[rect(-3.0, -1.4, 3.0, 1.4), rect(-1.0, -0.5, 1.0, 0.6)])),
            (Kind::Solid, solid(2, 0.1, 0.4, 0.0, &[vec![[-3.0, -2.0], [3.0, -2.0], [3.0, 2.0], [0.0, 2.0], [0.0, 1.0], [-3.0, 1.0]]])),
        ]
    }

    #[test]
    fn meshes_fit_declared_box_and_face_outward() {
        for (k, p) in samples() {
            let m = build(k, &p);
            assert!(m.volume() > 0.0, "{k:?} の面が内向き");
            let (lo, hi) = m.bounds();
            let half = Vec3::new(p[0], p[1], p[2]) / 2.0;
            assert!((hi - half).abs().max_element() < 1e-3, "{k:?} 上限 {hi} != {half}");
            assert!((lo + half).abs().max_element() < 1e-3, "{k:?} 下限 {lo} != {half}");
        }
    }

    #[test]
    fn meshes_are_closed() {
        // 閉じた立体では、どの辺も逆向きの辺と対になる
        for (k, p) in samples() {
            let mut edges = std::collections::HashMap::<(u32, u32), i32>::new();
            for t in build(k, &p).idx.chunks_exact(3) {
                for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                    *edges.entry((a.min(b), a.max(b))).or_default() += if a < b { 1 } else { -1 };
                }
            }
            assert!(edges.values().all(|v| *v == 0), "{k:?} に隙間がある");
        }
    }

    #[test]
    fn wall_volume_excludes_openings() {
        let p = &samples()[2].1;
        let expect = (6.0 * 2.8 - 0.9 * 2.1 - 1.6 * 1.2) * 0.15;
        assert!((build(Kind::Wall, p).volume() - expect).abs() < 1e-3);
    }

    #[test]
    fn slab_volume_excludes_shaft() {
        let p = &samples()[3].1;
        let expect = (48.0 * 14.4 - 2.5 * 5.0) * 0.2;
        assert!((build(Kind::Slab, p).volume() - expect).abs() < 0.05);
    }

    #[test]
    fn clusters_keep_every_triangle_within_tolerance() {
        for (k, p) in samples() {
            let m = build(k, &p);
            let half = Vec3::new(p[0], p[1], p[2]) / 2.0;
            // 復元した全三角形が、元の三角形と同じ順で同じ位置にあること
            let mut restored = vec![];
            for c in clusters(&m, half) {
                for t in c.0[..INDEX_BYTES].chunks_exact(3) {
                    let t = [t[0] & 127, t[1] & 127, t[2] & 127];
                    if t[0] == t[1] {
                        continue;
                    }
                    for i in t {
                        let at = INDEX_BYTES + i as usize * 8;
                        let q: [i16; 4] = bytemuck::pod_read_unaligned(&c.0[at..at + 8]);
                        restored.push(Vec3::new(q[0] as f32, q[1] as f32, q[2] as f32) / 32767.0 * half);
                    }
                }
            }
            assert_eq!(restored.len(), m.idx.len(), "{k:?} の三角形が欠けた");
            // 量子化誤差は寸法の 1/65534 以下。48m の床でも 0.8mm 未満。
            let tol = half.max_element() / 32767.0 * 0.51 * 3f32.sqrt() + 1e-5;
            for (r, i) in restored.iter().zip(&m.idx) {
                assert!((*r - Vec3::from(m.pos[*i as usize])).length() <= tol, "{k:?}");
            }
        }
    }
}
