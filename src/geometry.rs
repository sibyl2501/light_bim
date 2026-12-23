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
    /// 断面を曲線に沿って動かした立体
    Sweep = 14,
    /// 開口や建具のある壁、カーテンウォール。円弧にもなる。
    Panel = 15,
}

pub const KINDS: [(Kind, &str); 16] = [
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
    (Kind::Sweep, "曲線材"),
    (Kind::Panel, "壁面"),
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
    /// 頂点ごとの素材。空ならすべて BASE。
    pub mat: Vec<u8>,
}

/// 部材そのものの素材。色は部材ごとに決まる。
pub const BASE: u8 = 0;
pub const FRAME: u8 = 1;
pub const GLASS: u8 = 2;
pub const DOOR: u8 = 3;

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

/// 並べ替えて、近すぎる値を除く
fn breaks(v: impl Iterator<Item = f32>) -> Vec<f32> {
    let mut v: Vec<f32> = v.collect();
    v.sort_by(f32::total_cmp);
    v.dedup_by(|a, b| *a - *b < 1e-4);
    v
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

    /// 断面を stations に沿って動かす
    fn sweep(&mut self, p: &[f32]) {
        let n = p[3] as usize;
        let v = |k: usize| Vec3::new(p[k], p[k + 1], p[k + 2]);
        let rings = read_rings(&p[4 + n * 9..]);
        // まっすぐな立体を作ってから、断面の列を曲線に合わせて置き直す
        let mut flat = Mesh::default();
        flat.extrude(&rings[0], &rings[1..], 0.0, 1.0, |a, b, w| [a, b, w]);
        let ring = flat.pos.len() / 2;
        for k in 0..n {
            let at = 4 + k * 9;
            let (o, side, up) = (v(at), v(at + 3), v(at + 6));
            self.pos.extend(flat.pos[..ring].iter().map(|q| <[f32; 3]>::from(o + side * q[0] + up * q[1])));
        }
        let ring = ring as u32;
        let last = (n as u32 - 1) * ring;
        for t in flat.idx.chunks_exact(3) {
            let ends = t.iter().filter(|i| **i < ring).count();
            match ends {
                3 => self.idx.extend(t),
                0 => self.idx.extend(t.iter().map(|i| i - ring + last)),
                // 側面は区間ごとに繰り返す
                _ => (0..n as u32 - 1).for_each(|k| self.idx.extend(t.iter().map(|i| i + k * ring))),
            }
        }
        // 押し出しの向きは side × up なので、曲線の進む向きと逆なら面を裏返す
        let forward = v(4 + 9) - v(4);
        if v(4 + 3).cross(v(4 + 6)).dot(forward) < 0.0 {
            self.idx.chunks_exact_mut(3).for_each(|t| t.swap(1, 2));
        }
    }

    /// 開口や建具のある壁、カーテンウォール
    fn panels(&mut self, p: &[f32]) {
        let (cz, height, thick, n) = (p[3], p[4], p[5], p[6] as usize);
        let line: Vec<&[f32]> = p[7..7 + n * 5].chunks_exact(5).collect();
        let stops: Vec<f32> = line.iter().map(|l| l[4]).collect();
        let (first, len) = (stops[0], stops[n - 1]);
        // 長さ s、芯からの左へのずれ y、高さ z の位置
        let at = |s: f32, y: f32, z: f32| {
            let k = stops.partition_point(|v| *v <= s).clamp(1, n - 1);
            let (a, b) = (line[k - 1], line[k]);
            let t = ((s - a[4]) / (b[4] - a[4])).clamp(0.0, 1.0);
            let mix = |i: usize| a[i] + (b[i] - a[i]) * t;
            [mix(0) + mix(2) * y, mix(1) + mix(3) * y, z - cz]
        };
        let rest = &p[7 + n * 5..];
        if rest[0] == 1.0 {
            let (u, v, face, depth) = (rest[1], rest[2], rest[3], rest[4]);
            let bars = |length: f32, pitch: f32| {
                let k = (length / pitch - 0.05).ceil().max(1.0) as usize;
                (0..=k).map(move |i| (length - face) * i as f32 / k as f32)
            };
            self.block(&at, &stops, [first, len], [-0.006, 0.006], [face * 0.5, height - face * 0.5], GLASS);
            for s in bars(len - first, u) {
                self.block(&at, &stops, [first + s, first + s + face], [-depth / 2.0, depth / 2.0], [0.0, height], FRAME);
            }
            for z in bars(height, v) {
                self.block(&at, &stops, [first, len], [-depth * 0.4, depth * 0.4], [z, z + face], FRAME);
            }
            return;
        }
        let holes: Vec<&[f32]> = rest[2..].chunks_exact(5).take(rest[1] as usize).collect();
        let empty = |s: f32, z: f32| holes.iter().any(|h| s > h[0] && s < h[2] && z > h[1] && z < h[3]);
        let ss = breaks(stops.iter().copied().chain(holes.iter().flat_map(|h| [h[0], h[2]])));
        let zs = breaks([0.0, height].into_iter().chain(holes.iter().flat_map(|h| [h[1], h[3]])));
        self.cells(&at, &ss, &zs, thick / 2.0, |s, z| !empty(s, z));
        self.mat.resize(self.pos.len(), BASE);
        for h in holes {
            let (s0, z0, s1, z1) = (h[0], h[1], h[2], h[3]);
            let (w, y) = (0.05f32.min((s1 - s0) / 8.0), (thick / 2.0).min(0.06));
            let glass = if h[4] == 1.0 { true } else if h[4] == 2.0 { false } else { continue };
            for s in [s0, s1 - w] {
                self.block(&at, &stops, [s, s + w], [-y, y], [z0, z1], FRAME);
            }
            self.block(&at, &stops, [s0 + w, s1 - w], [-y, y], [z1 - w, z1], FRAME);
            if !glass {
                self.block(&at, &stops, [s0 + w, s1 - w], [-0.02, 0.02], [z0, z1 - w], DOOR);
                self.block(&at, &stops, [s1 - w - 0.16, s1 - w - 0.06], [-0.07, 0.07], [z0 + 0.98, z0 + 1.0], FRAME);
                continue;
            }
            self.block(&at, &stops, [s0 + w, s1 - w], [-y, y], [z0, z0 + w], FRAME);
            let panes = ((s1 - s0) / 1.0).round().max(1.0);
            for i in 1..panes as i32 {
                let s = s0 + (s1 - s0) * i as f32 / panes;
                self.block(&at, &stops, [s - w / 2.0, s + w / 2.0], [-y * 0.7, y * 0.7], [z0 + w, z1 - w], FRAME);
            }
            self.block(&at, &stops, [s0 + w, s1 - w], [-0.004, 0.004], [z0 + w, z1 - w], GLASS);
        }
    }

    /// 曲線に沿った直方体
    fn block(&mut self, at: &impl Fn(f32, f32, f32) -> [f32; 3], stops: &[f32], s: [f32; 2], y: [f32; 2], z: [f32; 2], mat: u8) {
        if s[1] - s[0] < 1e-4 || z[1] - z[0] < 1e-4 {
            return;
        }
        let ss = breaks(stops.iter().copied().filter(|v| *v > s[0] && *v < s[1]).chain(s));
        let (mid, half) = ((y[0] + y[1]) / 2.0, (y[1] - y[0]) / 2.0);
        self.cells(&|a, b, c| at(a, b + mid, c), &ss, &z, half, |_, _| true);
        self.mat.resize(self.pos.len(), mat);
    }

    /// 長さと高さで区切った升目のうち、filled のものだけを厚さ half×2 の立体にする
    fn cells(&mut self, at: &impl Fn(f32, f32, f32) -> [f32; 3], ss: &[f32], zs: &[f32], half: f32, filled: impl Fn(f32, f32) -> bool) {
        let (n, m) = (ss.len() as i32 - 1, zs.len() as i32 - 1);
        let on = |i: i32, k: i32| {
            i >= 0 && k >= 0 && i < n && k < m
                && filled((ss[i as usize] + ss[i as usize + 1]) / 2.0, (zs[k as usize] + zs[k as usize + 1]) / 2.0)
        };
        let base = self.pos.len() as u32;
        for s in ss {
            for z in zs {
                self.pos.extend([at(*s, -half, *z), at(*s, half, *z)]);
            }
        }
        let v = |i: i32, k: i32, side: u32| base + (i as u32 * zs.len() as u32 + k as u32) * 2 + side;
        let mut quad = |q: [u32; 4]| self.idx.extend([q[0], q[1], q[2], q[0], q[2], q[3]]);
        for i in 0..n {
            for k in 0..m {
                if !on(i, k) {
                    continue;
                }
                let (j, l) = (i + 1, k + 1);
                quad([v(i, k, 0), v(j, k, 0), v(j, l, 0), v(i, l, 0)]);
                quad([v(j, k, 1), v(i, k, 1), v(i, l, 1), v(j, l, 1)]);
                if !on(i - 1, k) { quad([v(i, k, 1), v(i, k, 0), v(i, l, 0), v(i, l, 1)]); }
                if !on(j, k) { quad([v(j, k, 0), v(j, k, 1), v(j, l, 1), v(j, l, 0)]); }
                if !on(i, k - 1) { quad([v(i, k, 1), v(j, k, 1), v(j, k, 0), v(i, k, 0)]); }
                if !on(i, l) { quad([v(i, l, 0), v(j, l, 0), v(j, l, 1), v(i, l, 1)]); }
            }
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
            let rings = read_rings(&p[7..]);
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
        Kind::Sweep => m.sweep(p),
        Kind::Panel => m.panels(p),
    }
    m
}

/// 曲線上の1か所での位置と断面の向き
#[derive(Clone, Copy)]
pub struct Station {
    pub at: Vec3,
    pub side: Vec3,
    pub up: Vec3,
}

fn read_rings(p: &[f32]) -> Vec<Vec<P2>> {
    let (mut rings, mut at) = (vec![], 1);
    for _ in 0..p[0] as usize {
        let n = p[at] as usize;
        rings.push(p[at + 1..at + 1 + n * 2].chunks_exact(2).map(|c| [c[0], c[1]]).collect());
        at += 1 + n * 2;
    }
    rings
}

/// 外接直方体の中心を原点に移したパラメータを作る。戻り値は (パラメータ, 移した量)。
fn centred(points: impl Iterator<Item = Vec3>, body: impl FnOnce(Vec3) -> Vec<f32>) -> (Vec<f32>, Vec3) {
    let (lo, hi) = points.fold((Vec3::MAX, Vec3::MIN), |(l, h), p| (l.min(p), h.max(p)));
    let mut p = (hi - lo).to_array().to_vec();
    p.extend(body((lo + hi) / 2.0));
    (p, (lo + hi) / 2.0)
}

/// Kind::Sweep のパラメータを作る。rings は断面 (side 方向, up 方向)。
pub fn sweep(stations: &[Station], rings: &[Vec<P2>]) -> (Vec<f32>, Vec3) {
    let points = stations.iter().flat_map(|s| rings.iter().flatten().map(|p| s.at + s.side * p[0] + s.up * p[1]));
    centred(points, |c| {
        let mut p = vec![stations.len() as f32];
        for s in stations {
            p.extend((s.at - c).to_array().into_iter().chain(s.side.to_array()).chain(s.up.to_array()));
        }
        p.push(rings.len() as f32);
        for r in rings {
            p.push(r.len() as f32);
            p.extend(r.iter().flatten());
        }
        p
    })
}

/// 壁の開口。長さは壁の始点から曲線に沿って測る。
#[derive(Clone, Copy, Debug)]
pub struct Hole {
    pub s0: f32,
    pub z0: f32,
    pub s1: f32,
    pub z1: f32,
    /// 0 は開口だけ、1 は窓、2 はドア
    pub fill: u8,
}

pub enum PanelBody {
    Wall(Vec<Hole>),
    /// 方立と無目の間隔、見付け、見込み
    Curtain { u: f32, v: f32, face: f32, depth: f32 },
}

/// Kind::Panel のパラメータを作る。line は壁の芯の (位置, 左向き, 始点からの長さ)。
/// 両端の左向きは、留めにするときは長さを変えて斜めにしておく。
pub fn panel(line: &[([f32; 2], [f32; 2], f32)], height: f32, thick: f32, body: &PanelBody) -> (Vec<f32>, Vec3) {
    let points = line.iter().flat_map(|(p, n, _)| {
        [-0.5, 0.5].into_iter().flat_map(move |k| {
            let q = [p[0] + n[0] * thick * k, p[1] + n[1] * thick * k];
            [Vec3::new(q[0], q[1], 0.0), Vec3::new(q[0], q[1], height)]
        })
    });
    centred(points, |c| {
        let mut p = vec![c.z, height, thick, line.len() as f32];
        for (q, n, s) in line {
            p.extend([q[0] - c.x, q[1] - c.y, n[0], n[1], *s]);
        }
        match body {
            PanelBody::Wall(holes) => {
                p.extend([0.0, holes.len() as f32]);
                p.extend(holes.iter().flat_map(|h| [h.s0, h.z0, h.s1, h.z1, h.fill as f32]));
            }
            PanelBody::Curtain { u, v, face, depth } => p.extend([1.0, *u, *v, *face, *depth]),
        }
        p
    })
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
/// 1頂点は i16 が4つ（x, y, z, 素材）で8バイト
const CLUSTER_VERTS: usize = (CLUSTER_BYTES - INDEX_BYTES) / 8;

/// 三角形64個以下のまとまり。大きさが固定なので、GPUメモリの断片化が起きない。
/// 先頭192バイトが頂点番号（下位7bit）、残りが量子化した頂点。
/// 頂点番号の最上位bitは、その頂点から次の頂点への辺を輪郭線として描く印。
#[derive(Clone, Copy)]
#[repr(C, align(4))]
pub struct Cluster(pub [u8; CLUSTER_BYTES]);

impl Cluster {
    pub fn is_glass(&self) -> bool {
        self.0[INDEX_BYTES + 6] == GLASS
    }
}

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
    let mat = |v: u32| mesh.mat.get(v as usize).copied().unwrap_or(BASE);
    let mut glass = false;
    let mut out = vec![];
    let mut cur = Cluster([0; CLUSTER_BYTES]);
    let (mut verts, mut tris) = (Vec::<u32>::new(), 0);
    for t in mesh.idx.chunks_exact(3) {
        let added = t.iter().filter(|v| !verts.contains(v)).count();
        // ガラスは別に描くので、同じクラスタに混ぜない
        let clear = mat(t[0]) == GLASS;
        if tris == CLUSTER_TRIS || verts.len() + added > CLUSTER_VERTS || clear != glass && tris > 0 {
            out.push(cur);
            cur = Cluster([0; CLUSTER_BYTES]);
            verts.clear();
            tris = 0;
        }
        glass = clear;
        for (k, v) in t.iter().enumerate() {
            let slot = verts.iter().position(|x| x == v).unwrap_or_else(|| {
                let at = INDEX_BYTES + verts.len() * 8;
                let mut q = quantize(mesh.pos[*v as usize], half);
                q[3] = mat(*v) as i16;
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
            (Kind::Sweep, arch()),
            (Kind::Panel, curved(PanelBody::Wall(vec![
                Hole { s0: 0.5, z0: 0.0, s1: 1.4, z1: 2.1, fill: 2 },
                Hole { s0: 2.0, z0: 0.9, s1: 4.1, z1: 2.1, fill: 1 },
            ]))),
            (Kind::Panel, curved(PanelBody::Curtain { u: 1.5, v: 1.4, face: 0.05, depth: 0.15 })),
            (Kind::Solid, solid(2, 0.1, 0.4, 0.0, &[vec![[-3.0, -2.0], [3.0, -2.0], [3.0, 2.0], [0.0, 2.0], [0.0, 1.0], [-3.0, 1.0]]])),
        ]
    }

    /// 半径5m、中心角60度の壁面
    fn curved(body: PanelBody) -> Vec<f32> {
        let line: Vec<_> = (0..=12)
            .map(|i| {
                let a = (i as f32 * 5.0).to_radians();
                ([5.0 * a.cos(), 5.0 * a.sin()], [-a.cos(), -a.sin()], 5.0 * a)
            })
            .collect();
        panel(&line, 2.8, 0.15, &body).0
    }

    /// 半円のアーチ。断面は中空の角形。
    fn arch() -> Vec<f32> {
        let stations: Vec<_> = (0..=36)
            .map(|i| {
                let a = std::f32::consts::PI - (i as f32 * 5.0).to_radians();
                let up = Vec3::new(a.cos(), 0.0, a.sin());
                Station { at: up * 4.0, side: Vec3::Y, up }
            })
            .collect();
        sweep(&stations, &[rect(-0.2, -0.2, 0.2, 0.2), rect(-0.18, -0.18, 0.18, 0.18)]).0
    }

    #[test]
    fn curved_shapes_have_expected_volume() {
        // 半円アーチ：断面積 × 図心の軌跡の長さ
        let expect = (0.16 - 0.1296) * std::f32::consts::PI * 4.0;
        assert!((build(Kind::Sweep, &arch()).volume() / expect - 1.0).abs() < 0.01);
        // 円弧の壁：開口を除いた体積。開口だけなら建具の分は入らない。
        let hole = |fill| Hole { s0: 2.0, z0: 0.9, s1: 4.0, z1: 2.1, fill };
        let v = |f| build(Kind::Panel, &curved(PanelBody::Wall(vec![hole(f)]))).volume();
        let expect = (5.0 * 60f32.to_radians() * 2.8 - 2.0 * 1.2) * 0.15;
        assert!((v(0) / expect - 1.0).abs() < 0.01, "{} {expect}", v(0));
        assert!(v(1) > v(0) && v(1) < v(0) + 0.1, "窓の枠とガラスが加わる");
    }

    #[test]
    fn glass_is_kept_in_separate_clusters() {
        let p = curved(PanelBody::Curtain { u: 1.5, v: 1.4, face: 0.05, depth: 0.15 });
        let m = build(Kind::Panel, &p);
        let c = clusters(&m, half_size(&p));
        assert!(c.iter().any(Cluster::is_glass) && c.iter().any(|c| !c.is_glass()));
        for c in &c {
            for t in c.0[..INDEX_BYTES].chunks_exact(3).filter(|t| t[0] & 127 != t[1] & 127) {
                let mat = c.0[INDEX_BYTES + (t[0] & 127) as usize * 8 + 6];
                assert_eq!(mat == GLASS, c.is_glass());
            }
        }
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
