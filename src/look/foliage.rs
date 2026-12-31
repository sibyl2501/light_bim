//! レンダリングで使う細かい形。操作中の画面では葉の塊や粗い人（parts/）を描き、
//! 光を計算するときだけ、幹から枝分かれした木と1枚ずつの葉、指や目鼻のある人に差し替える。

use crate::geometry::{BARK, BASE, BLOSSOM, LEAF, MAPLE, Mesh};
use crate::parts::Part;
use glam::Vec3;
use std::f32::consts::{PI, TAU};

/// 決まった順番で出る乱数。同じ部品はいつも同じ形になる。
struct Rng(u32);

impl Rng {
    fn unit(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / 16_777_216.0
    }
    fn span(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.unit()
    }
    /// 向きの偏りがない単位ベクトル
    fn direction(&mut self) -> Vec3 {
        let (z, a) = (self.span(-1.0, 1.0), self.span(0.0, TAU));
        let r = (1.0 - z * z).sqrt();
        Vec3::new(r * a.cos(), r * a.sin(), z)
    }
}

/// grow で細かい形を作れる部品か
pub fn grows(part: Part) -> bool {
    use Part::*;
    matches!(part, Tree | Clump | Maple | Cherry | Rock | Person | Walker | Woman | Pine | Conifer | Shrub | Hedge | Planter)
}

/// 葉のある部品と人なら、細かい形を作る。種類を増やすときは grows にも加える。x、y は幅と奥行きの半分、h は高さ（m）。原点は箱の中心。
pub fn grow(part: Part, x: f32, y: f32, h: f32) -> Option<Mesh> {
    let mut m = Mesh::default();
    let mut g = Rng(0x9E37_79B9 ^ part as u32);
    match part {
        Part::Tree => tree(&mut m, &mut g, Vec3::new(x, y, h), 1, 0.30, 1.0),
        Part::Clump => tree(&mut m, &mut g, Vec3::new(x, y, h), 5, 0.34, 1.0),
        Part::Maple => {
            // 低い所から枝を広げる
            tree(&mut m, &mut g, Vec3::new(x, y, h), 3, 0.24, 0.72);
            m.mat.iter_mut().filter(|v| **v == LEAF).for_each(|v| *v = MAPLE);
        }
        Part::Cherry => {
            tree(&mut m, &mut g, Vec3::new(x, y, h), 2, 0.28, 0.80);
            m.mat.iter_mut().filter(|v| **v == LEAF).for_each(|v| *v = BLOSSOM);
        }
        Part::Rock => rock(&mut m, &mut g, x, y, h),
        Part::Person | Part::Walker | Part::Woman => {
            use crate::parts::figure::{Pose, figure};
            let pose = match part { Part::Person => Pose::Stand, Part::Walker => Pose::Walk, _ => Pose::Stroll };
            figure(&mut m, h, glam::Vec2::new(x, y), pose, true);
        }
        Part::Pine => pine(&mut m, &mut g, x, y, h),
        Part::Conifer => conifer(&mut m, &mut g, x, y, h),
        Part::Shrub => {
            for _ in 0..14 {
                let d = g.direction();
                tube(&mut m, Vec3::ZERO, 0.012 * h, Vec3::new(d.x * x * 0.7, d.y * y * 0.7, h * 0.6), 0.004 * h, 5);
            }
            bush(&mut m, &mut g, Vec3::new(0.0, 0.0, h * 0.5), Vec3::new(x, y, h * 0.5), 2.0, 0.055);
        }
        // 刈り込んだ生垣は、角の丸い箱の形にする
        Part::Hedge => {
            let stems = (x * 2.0 / 0.4).ceil() as i32;
            for i in 0..stems {
                let at = -x + 2.0 * x * (i as f32 + 0.5) / stems as f32;
                tube(&mut m, Vec3::new(at, 0.0, 0.0), 0.014, Vec3::new(at + 0.05, 0.02, h * 0.7), 0.006, 5);
            }
            bush(&mut m, &mut g, Vec3::new(0.0, 0.0, h * 0.52), Vec3::new(x, y, h * 0.48), 7.0, 0.05);
        }
        Part::Planter => {
            // 鉢はそのまま使い、葉の塊だけを入れ替える
            let whole = crate::parts::build(part, x * 2.0, y * 2.0, h);
            m.pos = whole.pos.iter().map(|p| [p[0], p[1], p[2] + h / 2.0]).collect();
            m.idx = whole.idx.chunks_exact(3).filter(|t| whole.mat.get(t[0] as usize) != Some(&LEAF)).flatten().copied().collect();
            m.mat = whole.mat;
            bush(&mut m, &mut g, Vec3::new(0.0, 0.0, h * 0.66), Vec3::new(x * 0.98, y * 0.98, h * 0.34), 4.0, 0.05);
        }
        _ => return None,
    }
    // 寸法どおりの箱に収める
    let half = Vec3::new(x, y, h / 2.0);
    for p in &mut m.pos {
        *p = (Vec3::from(*p) - Vec3::Z * h / 2.0).clamp(-half, half).into();
    }
    Some(m)
}

/// 葉の素材の面だけを取り出す：三角形、素材の番号、1つ目の頂点の番号
fn leaves(m: &Mesh) -> impl Iterator<Item = ([Vec3; 3], u8, u32)> + '_ {
    let p = |i: u32| Vec3::from(m.pos[i as usize]);
    m.idx.chunks_exact(3).filter(|t| m.mat.get(t[0] as usize).is_some_and(|k| crate::geometry::is_leaf(*k))).map(move |t| ([p(t[0]), p(t[1]), p(t[2])], m.mat[t[0] as usize], t[0]))
}

/// 三角形の面積
fn size(t: &[Vec3; 3]) -> f32 {
    (t[1] - t[0]).cross(t[2] - t[0]).length() * 0.5
}

/// 葉が塊で表されていて、clothe で葉を付ける形か。葉の面が細かければ、葉の形まで入っているとみなす。
pub fn bare(m: &Mesh) -> bool {
    let (n, area) = leaves(m).fold((0, 0.0), |(n, a), f| (n + 1, a + size(&f.0)));
    m.uv.is_empty() && n > 0 && area / n as f32 >= 0.002
}

/// 葉の塊として取り込んだ木に、葉を1枚ずつ付ける。IFC の木は、球や多面体の塊で書かれていることが多い。
/// 付けなくてよい形（bare でないもの）は、そのまま返す。
pub fn clothe(m: Mesh) -> Mesh {
    use crate::geometry::is_leaf;
    /// 1つの木に付ける葉の数の上限
    const MOST: f32 = 70_000.0;
    let green = |t: &[u32]| m.mat.get(t[0] as usize).is_some_and(|k| is_leaf(*k));
    if !bare(&m) {
        return m;
    }
    let faces: Vec<([Vec3; 3], u8, u32)> = leaves(&m).collect();
    let area: f32 = faces.iter().map(|f| size(&f.0)).sum();
    // つながった面ごとに、塊の中心と大きさを求める
    let mut root: Vec<u32> = (0..m.pos.len() as u32).collect();
    fn find(root: &mut [u32], mut i: u32) -> u32 {
        while root[i as usize] != i {
            root[i as usize] = root[root[i as usize] as usize];
            i = root[i as usize];
        }
        i
    }
    for t in m.idx.chunks_exact(3) {
        for k in [t[1], t[2]] {
            let (a, b) = (find(&mut root, t[0]), find(&mut root, k));
            root[a as usize] = b;
        }
    }
    let mut lumps: std::collections::BTreeMap<u32, (Vec3, Vec3)> = Default::default();
    for (t, _, v) in &faces {
        let e = lumps.entry(find(&mut root, *v)).or_insert((Vec3::MAX, Vec3::MIN));
        *e = t.iter().fold(*e, |e, q| (e.0.min(*q), e.1.max(*q)));
    }
    let balls: Vec<(u32, Vec3, Vec3)> = lumps.into_iter().map(|(k, (lo, hi))| (k, (lo + hi) / 2.0, ((hi - lo) / 2.0).max(Vec3::splat(0.02)))).collect();
    // 葉の面積の合計を、塊の表面の約1.6倍にする
    let count = (1.6 * area / (0.08 * 0.08 * 0.27)).clamp(400.0, MOST);
    let len = (1.6 * area / (count * 0.27)).sqrt().clamp(0.05, 0.17);
    let mut g = Rng(0x9E37_79B9 ^ faces.len() as u32);
    let mut out = Mesh { pos: m.pos.clone(), idx: m.idx.chunks_exact(3).filter(|t| !green(t)).flatten().copied().collect(), mat: m.mat.clone(), ..Default::default() };
    for (t, mat, v) in &faces {
        let own = find(&mut root, *v);
        let Some((_, c, r)) = balls.iter().find(|b| b.0 == own).copied() else { continue };
        let n = (t[1] - t[0]).cross(t[2] - t[0]).normalize_or(Vec3::Z);
        // 端数は確率で切り上げ、小さな面にも偏りなく付ける
        let want = count * size(t) / area;
        let from = out.pos.len();
        for _ in 0..(want + g.unit()) as usize {
            let (a, b) = (g.unit(), g.unit());
            let (a, b) = if a + b > 1.0 { (1.0 - a, 1.0 - b) } else { (a, b) };
            let on = t[0] + (t[1] - t[0]) * a + (t[2] - t[0]) * b;
            // 表面の近くに多く、奥にも少し付ける
            let at = on.lerp(c, 0.50 * g.unit().powi(2));
            // ほかの塊の中に隠れる所には付けない
            if balls.iter().any(|(k, c, r)| *k != own && ((at - *c) / *r).length_squared() < 0.5) {
                continue;
            }
            let out_ = ((at - c) / r).normalize_or(n).lerp(n, 0.4).normalize_or(n);
            sprig(&mut out, &mut g, at, out_, len * 1.7, len);
        }
        out.mat[from..].fill(*mat);
    }
    // 元の範囲からはみ出すと、交差の計算から漏れる
    let (lo, hi) = m.bounds();
    out.pos.iter_mut().for_each(|q| *q = Vec3::from(*q).clamp(lo, hi).into());
    out
}

/// 両端の太さが違う枝
fn tube(m: &mut Mesh, a: Vec3, ra: f32, b: Vec3, rb: f32, n: u32) {
    let d = (b - a).normalize_or(Vec3::Z);
    let u = d.cross(if d.z.abs() < 0.9 { Vec3::Z } else { Vec3::X }).normalize();
    let v = d.cross(u);
    m.with(BARK, |m| {
        let base = m.pos.len() as u32;
        for (c, r) in [(a, ra), (b, rb)] {
            for i in 0..n {
                let (s, k) = (i as f32 / n as f32 * TAU).sin_cos();
                m.pos.push((c + (u * k + v * s) * r).into());
            }
        }
        for i in 0..n {
            let j = (i + 1) % n;
            m.idx.extend([base + i, base + j, base + n + i, base + j, base + n + j, base + n + i]);
        }
    });
}

/// 葉を1枚。中央の脈で軽く折り、先をとがらせる。
fn leaf(m: &mut Mesh, at: Vec3, along: Vec3, up: Vec3, len: f32, wide: f32) {
    let side = along.cross(up).normalize_or(Vec3::X) * wide * 0.5;
    let up = side.cross(along).normalize_or(Vec3::Z);
    let mid = at + along * len * 0.42 + up * wide * 0.16;
    m.with(LEAF, |m| {
        let k = m.pos.len() as u32;
        for p in [at, mid - side, at + along * len - up * len * 0.08, mid + side] {
            m.pos.push(p.into());
        }
        m.idx.extend([k, k + 2, k + 1, k, k + 3, k + 2]);
    });
}

/// 枝先の周りに散らす葉。out は株の外側への向き。
fn sprig(m: &mut Mesh, g: &mut Rng, at: Vec3, out: Vec3, spread: f32, len: f32) {
    let p = at + g.direction() * spread * g.unit().sqrt();
    let along = (out * 0.7 + g.direction() + Vec3::NEG_Z * 0.25).normalize_or(Vec3::X);
    let up = (Vec3::Z * 0.9 + out * 0.4 + g.direction() * 0.8).normalize_or(Vec3::Z);
    let l = len * g.span(0.7, 1.2);
    leaf(m, p, along, up, l, l * 0.52);
}

/// 樹冠の点へ向かって枝を伸ばした木。stems は根元の幹の数、base は枝下の高さの割合、fine は葉の大きさの倍率。
fn tree(m: &mut Mesh, g: &mut Rng, size: Vec3, stems: usize, base: f32, fine: f32) {
    let h = size.z;
    let (mid, half) = (h * (1.0 + base) / 2.0, h * (1.0 - base) / 2.0);
    // 樹冠は、いくつかのふくらみを重ねた形にする
    let lumps: Vec<(Vec3, f32)> = (0..16).map(|_| (g.direction(), g.span(0.0, 0.26))).collect();
    let edge = |d: Vec3| 0.76 + lumps.iter().map(|(c, k)| k * ((d.dot(*c) - 0.72).max(0.0) / 0.28)).fold(0.0, f32::max);
    let mut goals: Vec<Vec3> = (0..620)
        .map(|_| {
            let d = g.direction();
            let r = g.span(0.18, 1.0f32).powf(0.45) * edge(d);
            // 下側は平らに近づける
            let z = if d.z < 0.0 { d.z * 0.78 } else { d.z };
            Vec3::new(d.x * r * size.x, d.y * r * size.y, mid + z * r * half)
        })
        .collect();
    let step = h * 0.034;
    // (位置, 親の番号)
    let mut nodes: Vec<(Vec3, usize)> = vec![];
    for s in 0..stems {
        let a = s as f32 * 2.399;
        let lean = if stems > 1 { Vec3::new(a.cos() * size.x * 0.36, a.sin() * size.y * 0.36, 0.0) } else { Vec3::new(0.02, 0.015, 0.0) * h };
        let start = if stems > 1 { Vec3::new(a.cos(), a.sin(), 0.0) * 0.07 } else { Vec3::ZERO };
        let n = (h * (base + 0.12) / step).ceil() as usize;
        for i in 0..=n {
            let t = i as f32 / n as f32;
            let sway = Vec3::new((t * 5.0 + a).sin(), (t * 4.0 + a * 2.0).cos(), 0.0) * h * 0.006 * t;
            nodes.push((start + lean * t * t + sway + Vec3::Z * h * (base + 0.12) * t, if i == 0 { usize::MAX } else { nodes.len() - 1 }));
        }
    }
    // 各点は、いちばん近い枝だけを引き寄せる
    for _ in 0..70 {
        let mut pull: Vec<Vec3> = vec![Vec3::ZERO; nodes.len()];
        for q in &goals {
            let near = (0..nodes.len()).min_by(|a, b| nodes[*a].0.distance_squared(*q).total_cmp(&nodes[*b].0.distance_squared(*q))).unwrap();
            pull[near] += (*q - nodes[near].0).normalize_or_zero();
        }
        let before = nodes.len();
        for (i, p) in pull.iter().enumerate().filter(|(_, p)| p.length_squared() > 0.0) {
            let at = nodes[i].0 + (p.normalize() + g.direction() * 0.22 + Vec3::Z * 0.06).normalize() * step;
            // 引く点が釣り合って同じ所を行き来するときは、そこで止める
            if nodes.iter().all(|n| n.0.distance_squared(at) > step * step * 0.2) {
                nodes.push((at, i));
            }
        }
        if nodes.len() == before {
            break;
        }
        goals.retain(|q| nodes[before..].iter().all(|n| n.0.distance(*q) > step * 1.35));
        if goals.is_empty() || nodes.len() > 2600 {
            break;
        }
    }
    // 枝の太さ：断面積が、先の枝の断面積の合計になるようにする
    let mut area = vec![0.0f32; nodes.len()];
    // その枝より先にある節の数
    let mut ahead = vec![0u32; nodes.len()];
    let twig = 0.0011 * h;
    for i in (0..nodes.len()).rev() {
        area[i] = area[i].max(twig * twig);
        let up = nodes[i].1;
        if up != usize::MAX {
            area[up] += area[i];
            ahead[up] += 1 + ahead[i];
        }
    }
    let thick = if stems > 1 { 0.011 } else { 0.021 } * h;
    let root = area[0].sqrt();
    let radius = |i: usize| (area[i].sqrt() / root)* thick + twig * 0.4;
    for (i, (p, up)) in nodes.iter().enumerate().filter(|(_, n)| n.1 != usize::MAX) {
        let flare = |z: f32| 1.0 + 0.55 * (1.0 - z / (0.05 * h)).max(0.0);
        let (a, b) = (nodes[*up].0, *p);
        let r = radius(i);
        // 分かれた所では、急に太さが変わらないようにする
        let from = radius(*up).min(r * 1.35);
        tube(m, a, from * flare(a.z), b, r * flare(b.z), if r > thick * 0.3 { 12 } else if r > thick * 0.1 { 6 } else { 4 });
    }
    let twigs: Vec<usize> = (0..nodes.len()).filter(|i| ahead[*i] < 8 && nodes[*i].0.z > h * base * 0.8).collect();
    let count = 27_000usize;
    // 葉の面積の合計が、樹冠を上から見た面積の約5倍になる大きさ
    let len = (5.0 * PI * size.x * size.y / (count as f32 * 0.27)).sqrt().clamp(0.05, 0.16) * fine;
    let heart = Vec3::Z * mid;
    for k in 0..count {
        let i = twigs[k % twigs.len()];
        let at = nodes[i].0;
        sprig(m, g, at, (at - heart).normalize_or(Vec3::Z), step * if ahead[i] == 0 { 1.5 } else { 1.1 }, len);
    }
}

/// 低く茂った株。power が大きいほど、箱に近い形になる。
fn bush(m: &mut Mesh, g: &mut Rng, c: Vec3, r: Vec3, power: f32, len: f32) {
    let shape = |d: Vec3| {
        let k = d.abs().powf(power);
        (k.x + k.y + k.z).powf(-1.0 / power)
    };
    let lumps: Vec<(Vec3, f32)> = (0..22).map(|_| (g.direction(), g.span(0.0, if power > 5.0 { 0.03 } else { 0.10 }))).collect();
    let area = 4.0 * PI * ((r.x * r.y).powf(1.6) + (r.y * r.z).powf(1.6) + (r.x * r.z).powf(1.6)).powf(1.0 / 1.6) / 3f32.powf(1.0 / 1.6);
    let count = ((2.6 * area / (len * len * 0.27)) as usize).clamp(1500, 16_000);
    let len = len.max((2.0 * area / (count as f32 * 0.27)).sqrt());
    for _ in 0..count {
        // 箱の面の上の1点を、広さに合わせて選び、その向きを使う
        let sides = [r.y * r.z, r.z * r.x, r.x * r.y];
        let mut pick = g.unit() * sides.iter().sum::<f32>();
        let axis = (0..2).find(|i| { pick -= sides[*i]; pick < 0.0 }).unwrap_or(2);
        let mut d = Vec3::new(g.span(-1.0, 1.0), g.span(-1.0, 1.0), g.span(-1.0, 1.0));
        d[axis] = if g.unit() < 0.5 { -1.0 } else { 1.0 };
        let d = d.normalize();
        let bump = 0.90 + lumps.iter().map(|(c, k)| k * ((d.dot(*c) - 0.8).max(0.0) / 0.2)).fold(0.0, f32::max);
        // 外側ほど葉を多くする
        let k = shape(d) * bump * (1.0 - 0.40 * g.unit().powf(2.0));
        let p = c + d * k * r;
        sprig(m, g, p, (d / r).normalize_or(Vec3::Z), len * 0.5, len);
    }
}

/// 平らな面で割れ、角の少し取れた石。下は地面で切る。
fn rock(m: &mut Mesh, g: &mut Rng, x: f32, y: f32, h: f32) {
    // 石を囲む平面：(向き, 中心からの距離)
    let faces: Vec<(Vec3, f32)> = (0..17).map(|_| {
        let d = g.direction();
        (Vec3::new(d.x, d.y, d.z * 0.7 + 0.12).normalize_or(Vec3::Z), g.span(0.66, 0.95))
    }).collect();
    let lumps: Vec<(Vec3, f32)> = (0..60).map(|_| (g.direction(), g.span(-0.030, 0.030))).collect();
    let reach = |d: Vec3| {
        // いちばん近い平面までの距離。隣の平面との角は、わずかに丸める。
        let soft: f32 = faces.iter().map(|(n, k)| (-(k / d.dot(*n).max(0.05)) * 16.0).exp()).sum();
        let r = -soft.ln() / 16.0;
        r.clamp(0.4, 1.1) + lumps.iter().map(|(c, k)| k * ((d.dot(*c) - 0.86).max(0.0) / 0.14)).sum::<f32>()
    };
    let (rings, seg) = (44u32, 72u32);
    m.with(BASE, |m| {
        for i in 0..=rings {
            let a = PI * (i as f32 / rings as f32 - 0.5);
            for j in 0..seg {
                let b = j as f32 / seg as f32 * TAU;
                let d = Vec3::new(a.cos() * b.cos(), a.cos() * b.sin(), a.sin());
                let p = d * reach(d);
                m.pos.push([p.x * x * 1.12, p.y * y * 1.12, (h * 0.42 + p.z * h * 0.66).max(0.0)]);
            }
        }
        for i in 0..rings {
            for j in 0..seg {
                let (a, b) = (i * seg + j, i * seg + (j + 1) % seg);
                m.idx.extend([a, b, b + seg, a, b + seg, a + seg]);
            }
        }
    });
}

/// 曲がった幹から枝を張り、枝先ごとに葉の棚を作った松
fn pine(m: &mut Mesh, g: &mut Rng, x: f32, y: f32, h: f32) {
    // line は幹の曲がり、thick は幹の太さ。t は、幹に沿った位置（0 が根元、1 が先端）。
    let line = |t: f32| Vec3::new((t * 4.2).sin() * x * 0.16, (t * 3.1 + 0.8).sin() * y * 0.10 - y * 0.07, h * 0.90 * t);
    let thick = |t: f32| h * 0.026 * (1.0 - 0.82 * t);
    for i in 0..22 {
        let (a, b) = (i as f32 / 22.0, (i + 1) as f32 / 22.0);
        tube(m, line(a), thick(a) * if i == 0 { 1.5 } else { 1.0 }, line(b), thick(b), 12);
    }
    // 棚の中心と大きさ
    let mut pads: Vec<(Vec3, f32)> = vec![(line(1.0) + Vec3::Z * h * 0.02, 0.36)];
    for i in 0..13 {
        let t = 0.34 + 0.60 * i as f32 / 13.0;
        // 2.399（黄金角、約137.5度）ずつ回すと、上から見て枝が重なりにくい。reach は枝の長さで、上の枝ほど短い。
        let a = i as f32 * 2.399 + 0.4;
        let reach = 0.80 * (1.0 - t).powf(0.55) + 0.14;
        let from = line(t);
        let to = Vec3::new(a.cos() * x * reach, a.sin() * y * reach, from.z + h * g.span(-0.02, 0.05));
        let bend = (from + to) / 2.0 + Vec3::Z * h * 0.035;
        tube(m, from, thick(t) * 0.55, bend, thick(t) * 0.36, 6);
        tube(m, bend, thick(t) * 0.36, to, thick(t) * 0.16, 5);
        pads.push((to + Vec3::Z * h * 0.012, 0.25 + 0.17 * (1.0 - t)));
    }
    let len = 0.10;
    let total: f32 = pads.iter().map(|p| p.1 * p.1).sum();
    for (c, r) in pads {
        // 葉の束を、上の丸い座布団のような形に並べる
        let n = (4200.0 * r * r / total) as i32;
        for _ in 0..n {
            let (a, q) = (g.span(0.0, TAU), g.unit().sqrt());
            let dome = (1.0 - q * q).max(0.0).sqrt();
            let p = c + Vec3::new(a.cos() * q * r * x, a.sin() * q * r * y, h * 0.045 * dome * g.span(0.2, 1.0));
            let out = Vec3::new(a.cos() * q * 0.8, a.sin() * q * 0.8, 0.9);
            for _ in 0..8 {
                let v = (out + g.direction() * 0.62).normalize_or(Vec3::Z);
                leaf(m, p, v, g.direction(), len * g.span(0.75, 1.15), 0.0055);
            }
        }
    }
}

/// 段になった枝に、細い葉を密に付けた針葉樹
fn conifer(m: &mut Mesh, g: &mut Rng, x: f32, y: f32, h: f32) {
    // 高さ z での幹の太さ。twigs には、小枝の付け根と、伸びる向きと長さを集める。
    let trunk = |z: f32| 0.017 * h * (1.0 - z / h).max(0.03);
    for i in 0..12 {
        let (a, b) = (h * i as f32 / 12.0, h * (i + 1) as f32 / 12.0);
        tube(m, Vec3::Z * a, trunk(a), Vec3::Z * b, trunk(b), 10);
    }
    let mut twigs: Vec<(Vec3, Vec3)> = vec![];
    // whorls は枝の段の数、t は段の高さの割合、n はその段の枝の数。上の段ほど枝を短く、少なくする。
    let whorls = 26;
    for w in 0..whorls {
        let t = w as f32 / whorls as f32;
        let z = h * (0.09 + 0.88 * t);
        let n = 9 - (t * 4.0) as i32;
        for k in 0..n {
            let a = (k as f32 + g.span(-0.25, 0.25)) / n as f32 * TAU + w as f32 * 1.1;
            let reach = (1.0 - t).powf(0.85) * g.span(0.78, 1.0);
            let to = Vec3::new(a.cos() * x * reach, a.sin() * y * reach, z + h * (0.03 - 0.075 * (1.0 - t)));
            let from = Vec3::Z * (z + h * 0.012);
            tube(m, from, trunk(z) * 0.26, to, 0.0012 * h, 4);
            let d = to - from;
            let across = d.cross(Vec3::Z).normalize_or(Vec3::X);
            // 枝の左右に付ける小枝の組の数。sag は、枝の中ほどを自重で下げる量。
            let sprays = (d.length() / (0.028 * h)).ceil().max(2.0) as i32;
            for s in 1..=sprays {
                let u = s as f32 / sprays as f32;
                let sag = Vec3::NEG_Z * h * 0.012 * (u * PI).sin();
                for side in [-1.0, 1.0] {
                    let q = from + d * u + sag;
                    let v = (d.normalize() * 0.8 + across * side * 0.8 + Vec3::NEG_Z * 0.2).normalize();
                    twigs.push((q, v * d.length() * 0.30 * (1.15 - u * 0.75)));
                }
            }
        }
    }
    // 葉の総数が、枝の数によらず約2万6千枚になるように割り振る
    let each = (26_000 / twigs.len()).max(4);
    let len = 0.013 * h;
    for (at, d) in twigs {
        for i in 0..each {
            let u = (i as f32 + g.unit()) / each as f32;
            let v = (d.normalize_or(Vec3::X) * 0.9 + g.direction() * 0.75).normalize_or(Vec3::X);
            leaf(m, at + d * u, v, g.direction(), len * g.span(0.8, 1.3), len * 0.22);
        }
    }
}

/// 芝の1辺の長さと、葉の高さの上限（m）。trace.wgsl の LAWN と TALL に合わせる。
pub const LAWN: f32 = 0.8;
pub const TALL: f32 = 0.05;

/// 芝を1区画。地面に繰り返し敷くので、端からはみ出す葉は反対側にも置く。原点は区画の中央の地面。
pub fn lawn() -> Mesh {
    let mut m = Mesh::default();
    let mut g = Rng(0x5EED_1A3B);
    let half = LAWN / 2.0;
    // 葉は株ごとにまとまって生える
    let tufts: Vec<(f32, f32, f32)> = (0..1300).map(|_| (g.span(-half, half), g.span(-half, half), g.span(0.55, 1.0))).collect();
    for i in 0..10_500 {
        let (cx, cy, vigor) = tufts[i % tufts.len()];
        let (a, r) = (g.span(0.0, TAU), 0.022 * g.unit().sqrt());
        let at = Vec3::new(cx + r * a.cos(), cy + r * a.sin(), 0.0);
        let turn = g.span(0.0, TAU);
        let lean = Vec3::new(turn.cos(), turn.sin(), 0.0);
        let z = TALL * vigor * g.span(0.45, 0.98);
        let reach = z * g.span(0.15, 1.0);
        let side = Vec3::new(-turn.sin(), turn.cos(), 0.0) * g.span(0.0011, 0.0021);
        // 途中で折れ曲がり、先が垂れる
        let (mid, tip) = (at + lean * reach * 0.38 + Vec3::Z * z * 0.68, at + lean * reach + Vec3::Z * z);
        for (dx, dy) in [(0.0, 0.0), (LAWN, 0.0), (-LAWN, 0.0), (0.0, LAWN), (0.0, -LAWN)] {
            let d = Vec3::new(dx, dy, 0.0);
            if [at + d, tip + d].iter().all(|p| p.x.abs() > half || p.y.abs() > half) {
                continue;
            }
            let k = m.pos.len() as u32;
            m.pos.extend([at + d - side, at + d + side, mid + d - side, mid + d + side, tip + d].map(<[f32; 3]>::from));
            m.idx.extend([k, k + 1, k + 3, k, k + 3, k + 2, k + 2, k + 3, k + 4]);
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plants_fill_their_box_and_stay_light() {
        for (part, x, y, h) in [(Part::Tree, 2.0, 2.0, 6.0), (Part::Tree, 3.25, 3.25, 9.0), (Part::Clump, 1.5, 1.5, 4.5), (Part::Conifer, 1.5, 1.5, 7.0), (Part::Shrub, 0.45, 0.45, 0.7), (Part::Hedge, 1.0, 0.3, 1.5), (Part::Planter, 0.6, 0.3, 1.0), (Part::Maple, 2.1, 2.1, 4.6), (Part::Cherry, 3.25, 3.25, 6.2), (Part::Pine, 2.1, 1.8, 5.0), (Part::Rock, 0.7, 0.5, 0.8)] {
            let m = grow(part, x, y, h).unwrap();
            let (lo, hi) = m.bounds();
            let size = hi - lo;
            println!("{part:?} 三角形 {}  大きさ {size}", m.idx.len() / 3);
            assert!(size.x > x * 1.6 && size.y > y * 1.6 && size.z > h * 0.93, "{part:?} が小さい: {size}");
            assert!(lo.cmpge(Vec3::new(-x, -y, -h / 2.0) - 1e-4).all() && hi.cmple(Vec3::new(x, y, h / 2.0) + 1e-4).all());
            assert!(m.idx.len() / 3 < 85_000);
            assert!(m.pos.iter().flatten().all(|v| v.is_finite()));
            // 毎回同じ形になる
            assert_eq!(m.pos, grow(part, x, y, h).unwrap().pos);
        }
        assert!(grow(Part::Sofa, 1.0, 1.0, 1.0).is_none());
    }

    #[test]
    fn imported_lumps_get_leaves() {
        // 幹と、2つの塊からなる木
        let mut m = Mesh::default();
        crate::parts::rod(&mut m, 0.0, 0.0, 0.1, 0.0, 2.0, BARK);
        for (x, seed) in [(-0.8, 1), (0.8, 2)] {
            crate::parts::blob(&mut m, [x, 0.0, 3.0], [1.4, 1.4, 1.2], seed, MAPLE);
        }
        let (lo, hi) = m.bounds();
        let c = clothe(m.clone());
        let leaves = c.idx.chunks_exact(3).filter(|t| c.mat[t[0] as usize] == MAPLE).count() / 2;
        assert!((3000..70_000).contains(&leaves), "{leaves}");
        assert_eq!(c.idx.chunks_exact(3).filter(|t| c.mat[t[0] as usize] == BARK).count(), m.idx.chunks_exact(3).filter(|t| m.mat[t[0] as usize] == BARK).count());
        let (a, b) = c.bounds();
        assert!(a.cmpge(lo - 1e-5).all() && b.cmple(hi + 1e-5).all());
        // 葉の形まで入っているものは変えない
        assert_eq!(clothe(c.clone()).idx.len(), c.idx.len());
    }

    /// 細かい形の有無を、実際に作って調べた結果とそろえる
    #[test]
    fn detail_is_known_without_making_it() {
        for p in crate::parts::PARTS {
            let [x, y, h] = p.size.map(|v| v as f32 / 1000.0);
            let s = crate::model::Shape { kind: crate::geometry::Kind::Part, params: vec![x, y, h, p.part as u8 as f32, 0.0] };
            let built = crate::geometry::build(s.kind, &s.params);
            assert_eq!(crate::render::has_detail(&s, &built), crate::render::detailed(&s, &built).is_some(), "{}", p.name);
        }
    }
}
