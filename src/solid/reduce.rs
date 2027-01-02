//! 形を保ったまま、三角形を減らす。
//!
//! 遠くにあって小さく見える部材のために、元の形とのずれが決めた長さに収まる範囲で、三角形をまとめて大きくする。
//! - つながった面：頂点を隣の頂点に寄せて、間の三角形をなくす。寄せたときに元の面から離れる距離を、
//!   面ごとの2次形式（quadric error metrics）で見積もり、離れ方の小さい辺から順に行う。
//!   この値は面積で重み付けした平均なので、床のように広い面と薄い側面からなる部材では、側面が大きく動いても小さくなる。
//!   そのため、周りの面と縁がそれぞれ動く距離も頂点ごとに積み上げ、決めた長さを超える寄せ方はしない。
//! - 葉のように、小さくて数の多いもの：一部だけを残し、その分だけ大きくして、全体の濃さを保つ。

use super::geometry::Mesh;
use glam::{DVec3, Vec3};
use std::collections::HashMap;

/// 平面までの距離の2乗を、頂点ごとに足し合わせたもの。値は面積で重み付けした平均になる。
#[derive(Clone, Copy, Default)]
struct Quadric {
    /// 対称行列の6成分、1次の項、定数、重み
    a: [f64; 6],
    b: DVec3,
    c: f64,
    w: f64,
}

impl Quadric {
    fn plane(n: DVec3, p: DVec3, w: f64) -> Quadric {
        let d = -n.dot(p);
        Quadric { a: [n.x * n.x, n.x * n.y, n.x * n.z, n.y * n.y, n.y * n.z, n.z * n.z].map(|v| v * w), b: n * d * w, c: d * d * w, w }
    }

    fn add(self, o: Quadric) -> Quadric {
        Quadric { a: std::array::from_fn(|i| self.a[i] + o.a[i]), b: self.b + o.b, c: self.c + o.c, w: self.w + o.w }
    }

    /// 点 p から、足し合わせた平面までの距離の2乗の平均
    fn at(&self, p: DVec3) -> f64 {
        let [xx, xy, xz, yy, yz, zz] = self.a;
        let q = p.x * p.x * xx + p.y * p.y * yy + p.z * p.z * zz + 2.0 * (p.x * p.y * xy + p.x * p.z * xz + p.y * p.z * yz);
        ((q + 2.0 * self.b.dot(p) + self.c) / self.w.max(1e-30)).max(0.0)
    }
}

/// つながった面1つ分。頂点の番号は、位置の同じ頂点をまとめたもの。
struct Piece {
    tris: Vec<[u32; 3]>,
    mat: u8,
}

/// 同じ位置の頂点を1つにまとめる。戻り値は、頂点ごとの新しい番号と、まとめた頂点の元の番号。
fn weld(m: &Mesh) -> (Vec<u32>, Vec<u32>) {
    let mut seen: HashMap<[i32; 3], u32> = HashMap::with_capacity(m.pos.len());
    let mut first = vec![];
    let to = m.pos.iter().enumerate().map(|(k, p)| {
        // 0.02mm の升目
        let cell = p.map(|v| (v * 5e4).round() as i32);
        *seen.entry(cell).or_insert_with(|| {
            first.push(k as u32);
            first.len() as u32 - 1
        })
    });
    (to.collect(), first)
}

/// 頂点を共有し、素材が同じ三角形を、1つの面にまとめる
fn pieces(m: &Mesh, to: &[u32], count: usize) -> Vec<Piece> {
    let mat = |t: &[u32]| m.mat.get(t[0] as usize).copied().unwrap_or(0);
    let mut groups: Vec<(u8, Vec<[u32; 3]>)> = vec![];
    for t in m.idx.chunks_exact(3) {
        let w = [to[t[0] as usize], to[t[1] as usize], to[t[2] as usize]];
        if w[0] == w[1] || w[1] == w[2] || w[0] == w[2] {
            continue;
        }
        let k = mat(t);
        match groups.iter_mut().find(|g| g.0 == k) {
            Some(g) => g.1.push(w),
            None => groups.push((k, vec![w])),
        }
    }
    let mut out = vec![];
    let mut parent: Vec<u32> = vec![];
    for (mat, tris) in groups {
        parent.clear();
        parent.extend(0..count as u32);
        fn root(p: &mut [u32], mut v: u32) -> u32 {
            while p[v as usize] != v {
                p[v as usize] = p[p[v as usize] as usize];
                v = p[v as usize];
            }
            v
        }
        for t in &tris {
            let a = root(&mut parent, t[0]);
            for v in &t[1..] {
                let b = root(&mut parent, *v);
                parent[b as usize] = a;
            }
        }
        // 元の並びの順に面を並べ、同じ入力からいつも同じ結果を得る
        let mut at: HashMap<u32, usize> = HashMap::new();
        for t in tris {
            let k = *at.entry(root(&mut parent, t[0])).or_insert_with(|| {
                out.push(Piece { tris: vec![], mat });
                out.len() - 1
            });
            out[k].tris.push(t);
        }
    }
    out
}

fn area(pos: &[Vec3], tris: &[[u32; 3]]) -> f32 {
    tris.iter().map(|t| normal(pos, t).length()).sum::<f32>() / 2.0
}

/// 面の向き。長さは面積の2倍。
fn normal(pos: &[Vec3], t: &[u32; 3]) -> Vec3 {
    let [a, b, c] = t.map(|v| pos[v as usize]);
    (b - a).cross(c - a)
}

/// 0〜1 の、番号で決まる乱数
fn pick(k: u32) -> f32 {
    let h = (k ^ k >> 15).wrapping_mul(0x2C1B_3C6D);
    let h = (h ^ h >> 12).wrapping_mul(0x297A_2D39);
    (h ^ h >> 15) as f32 / u32::MAX as f32
}

/// 元の形とのずれが tolerance（m）ほどに収まるように、三角形を減らす。
/// 画像の上での位置と、面の向きは引き継がない。
pub fn reduce(m: &Mesh, tolerance: f32) -> Mesh {
    let (to, first) = weld(m);
    let mut pos: Vec<Vec3> = first.iter().map(|k| Vec3::from(m.pos[*k as usize])).collect();
    let mut list = pieces(m, &to, first.len());

    // 葉のように、小さくて数の多いものは、一部だけを残して大きくする。壁のパネルなどは、間引くと奥の面がまだらに見えるので残す。
    let sizes: Vec<(Vec3, f32)> = list
        .iter()
        .map(|p| {
            let (lo, hi) = p.tris.iter().flatten().fold((Vec3::MAX, Vec3::MIN), |(a, b), v| (a.min(pos[*v as usize]), b.max(pos[*v as usize])));
            ((lo + hi) / 2.0, (hi - lo).length() / 2.0)
        })
        .collect();
    let limit = tolerance * 1.2;
    let many = |open: bool| sizes.iter().zip(&list).filter(|(s, p)| s.1 < limit && super::geometry::is_open(p.mat) == open).count() >= 12;
    let (leaves, parts) = (many(true), many(false));
    let mut k = 0;
    list.retain(|p| {
        let (mid, r) = sizes[k];
        k += 1;
        if r >= limit {
            return true;
        }
        let open = super::geometry::is_open(p.mat);
        if !(open && leaves) {
            // 数が少なければ、1画素に満たないものだけを省く
            return !open && parts || r > tolerance * 0.4;
        }
        let keep = (r / limit).powi(2).max(1.0 / 200.0);
        if pick(k as u32) >= keep {
            return false;
        }
        let grow = keep.sqrt().recip();
        let mut done: Vec<u32> = p.tris.iter().flatten().copied().collect();
        done.sort_unstable();
        done.dedup();
        for v in done {
            let q = &mut pos[v as usize];
            *q = mid + (*q - mid) * grow;
        }
        true
    });

    let mut slot = vec![u32::MAX; pos.len()];
    let (lo, hi) = m.bounds();
    let middle = (lo + hi) / 2.0;
    for p in &mut list {
        if p.tris.len() < 5 {
            continue;
        }
        let before = area(&pos, &p.tris);
        // 手すりのような細い物は、寄せすぎると消えてしまう。面積が大きく減るなら、許すずれを小さくしてやり直す。
        for part in [1.0, 0.5, 0.25, 0.1] {
            let made = collapse(&pos, &p.tris, tolerance * part, middle, &mut slot);
            if area(&pos, &made) > before * 0.6 {
                p.tris = made;
                break;
            }
        }
    }

    let mut out = Mesh::default();
    let mut seen: HashMap<(u32, u8), u32> = HashMap::new();
    for p in &list {
        for v in p.tris.iter().flatten() {
            let n = *seen.entry((*v, p.mat)).or_insert_with(|| {
                out.pos.push(pos[*v as usize].into());
                if !m.mat.is_empty() {
                    out.mat.push(p.mat);
                }
                if let Some(c) = m.tone.get(first[*v as usize] as usize) {
                    out.tone.push(*c);
                }
                out.pos.len() as u32 - 1
            });
            out.idx.push(n);
        }
    }
    out
}

/// 素材ごとの、外を向いた面の面積
fn faces(m: &Mesh) -> [f32; 256] {
    let (lo, hi) = m.bounds();
    let middle = (lo + hi) / 2.0;
    let mut out = [0.0; 256];
    for t in m.idx.chunks_exact(3) {
        let [a, b, c] = [t[0], t[1], t[2]].map(|v| Vec3::from(m.pos[v as usize]));
        let n = (b - a).cross(c - a);
        if n.dot(a - middle) > 0.0 {
            out[m.mat.get(t[0] as usize).copied().unwrap_or(0) as usize] += n.length() / 2.0;
        }
    }
    out
}

/// 離れた部品も升目でまとめて、三角形を減らす。壁と窓の割合が大きく変わるときは、升目を小さくしてやり直す。
/// 減らせなければ None。strict なら、割合を保てないときも None にする。
pub fn simplify(m: &Mesh, cell: f32, strict: bool, keep: impl Fn(u8) -> bool) -> Option<Mesh> {
    let before = faces(m);
    let whole: f32 = before.iter().sum();
    let mut last = None;
    for part in [1.0, 0.6, 0.35] {
        let made = merge(m, cell * part, &keep);
        if made.triangles() * 3 > m.triangles() * 2 {
            break;
        }
        let after = faces(&made);
        if before.iter().zip(&after).all(|(a, b)| (a - b).abs() < (a * 0.3).max(whole * 0.06)) {
            return Some(made);
        }
        last = last.or((!strict).then_some(made));
    }
    last
}

/// 幅 cell の升目ごとに、頂点を1つにまとめる。離れた部品どうしもまとまるので、細かい部品の多い形を、小さく見えるときに軽くできる。
/// keep が true を返す素材の面は、そのまま残す。
fn merge(m: &Mesh, cell: f32, keep: impl Fn(u8) -> bool) -> Mesh {
    let mat = |v: u32| m.mat.get(v as usize).copied().unwrap_or(0);
    let (lo, hi) = m.bounds();
    let middle = (lo + hi) / 2.0;
    let mut cells: HashMap<([i32; 3], u8), u32> = HashMap::new();
    let mut out = Mesh::default();
    let add = |out: &mut Mesh, v: u32| {
        out.pos.push(m.pos[v as usize]);
        out.mat.extend(m.mat.get(v as usize));
        out.tone.extend(m.tone.get(v as usize));
        out.pos.len() as u32 - 1
    };
    let mut seen = std::collections::HashSet::new();
    for t in m.idx.chunks_exact(3) {
        let kept = keep(mat(t[0]));
        let mut n = [0; 3];
        for (n, v) in n.iter_mut().zip(t) {
            if kept {
                *n = add(&mut out, *v);
                continue;
            }
            let p = Vec3::from(m.pos[*v as usize]);
            *n = *cells.entry((((p - middle) / cell).floor().as_ivec3().to_array(), mat(*v))).or_insert_with(|| add(&mut out, *v));
            // 升目の中では、軸ごとに中心から最も遠い位置を残す。外側の面が平らなまま残り、奥の面より前に出た面が、奥へ隠れない。
            let old = Vec3::from(out.pos[*n as usize]);
            out.pos[*n as usize] = Vec3::select((p - middle).abs().cmpgt((old - middle).abs()), p, old).into();
        }
        if n[0] == n[1] || n[1] == n[2] || n[0] == n[2] {
            continue;
        }
        // 重なった面は1枚にする。裏と表は、別の面として残す。
        let least = (0..3).min_by_key(|k| n[*k]).unwrap_or(0);
        if kept || seen.insert([n[least], n[(least + 1) % 3], n[(least + 2) % 3]]) {
            out.idx.extend(n);
        }
    }
    out
}

/// 頂点の半分以上が、平らでも角でもない、なだらかな所にあるか
fn is_round(pos: &[Vec3], tris: &[[u32; 3]]) -> bool {
    let mut mean = vec![Vec3::ZERO; pos.len()];
    let normals: Vec<Vec3> = tris.iter().map(|t| normal(pos, t).normalize_or_zero()).collect();
    for (t, n) in tris.iter().zip(&normals) {
        t.iter().for_each(|v| mean[*v as usize] += *n);
    }
    // 周りの面の向きが、平均の向きからいちばん離れている所の余弦
    let mut least = vec![1.0f32; pos.len()];
    for (t, n) in tris.iter().zip(&normals) {
        t.iter().for_each(|v| least[*v as usize] = least[*v as usize].min(n.dot(mean[*v as usize].normalize_or_zero())));
    }
    least.iter().filter(|c| (0.85..0.9999).contains(*c)).count() * 2 > pos.len()
}

/// from を to に寄せたときに、縁の線が from から離れる距離。near は、from を使う三角形。
/// 縁は、1つの三角形だけが使う辺と、薄い板の上面と下面のように、折り返して重なった三角形どうしの辺。
fn edge_gap(pos: &[Vec3], list: &[[u32; 3]], near: &[u32], from: u32, to: u32) -> f32 {
    let (p, q) = (pos[from as usize], pos[to as usize]);
    let mut most = 0.0f32;
    for v in near.iter().flat_map(|k| list[*k as usize]).filter(|v| *v != from && *v != to) {
        let mut sides = near.iter().map(|k| list[*k as usize]).filter(|t| t.contains(&v)).map(|t| normal(pos, &t).normalize_or_zero());
        let first = sides.next().unwrap_or(Vec3::ZERO);
        if sides.next().is_none_or(|n| first.dot(n) < -0.5) {
            most = most.max((p - q).cross((pos[v as usize] - q).normalize_or_zero()).length());
        }
    }
    most
}

/// 頂点を隣に寄せて、三角形を減らす。slot は、頂点の番号を詰め直すための作業用の並び（すべて u32::MAX）。
fn collapse(all: &[Vec3], tris: &[[u32; 3]], tolerance: f32, middle: Vec3, slot: &mut [u32]) -> Vec<[u32; 3]> {
    // この面が使う頂点だけに、0 から番号を付ける
    let mut used: Vec<u32> = vec![];
    let mut list: Vec<[u32; 3]> = tris
        .iter()
        .map(|t| {
            t.map(|v| {
                if slot[v as usize] == u32::MAX {
                    slot[v as usize] = used.len() as u32;
                    used.push(v);
                }
                slot[v as usize]
            })
        })
        .collect();
    used.iter().for_each(|v| slot[*v as usize] = u32::MAX);
    let pos: Vec<Vec3> = used.iter().map(|v| all[*v as usize]).collect();
    let n = pos.len();
    // 頂点ごとに、周りの面までの距離の2乗を求める式を作る
    let mut quadric = quadrics(&pos, &list);

    // 外側の面は、内側へ寄せない。窓ガラスのすぐ前にある壁が、ガラスの奥へ隠れるのを防ぐ。
    // 球や人のように、なだらかな面でできた物は、寄せる向きが必ず少し内側になるので、許すずれまでは認める。
    let sink = tolerance * if is_round(&pos, &list) { 0.8 } else { 0.05 };
    let most = (tolerance as f64 * 0.6).powi(2);
    let mut target: Vec<u32> = (0..n as u32).collect();
    let mut locked = vec![false; n];
    // 頂点ごとの、これまでに寄せてできたずれ
    let mut drift = vec![0.0f32; n];
    let (mut start, mut around) = (vec![0u32; n + 1], vec![0u32; 0]);
    // 寄せられる頂点がなくなるまで繰り返す。1回の中では、寄せた頂点の周りを locked にして、同じ面を2度変えない。
    for _ in 0..24 {
        // 頂点ごとの三角形の一覧を、1本の並びに詰める
        start.iter_mut().for_each(|v| *v = 0);
        list.iter().flatten().for_each(|v| start[*v as usize + 1] += 1);
        for i in 1..=n {
            start[i] += start[i - 1];
        }
        around.clear();
        around.resize(list.len() * 3, 0);
        let mut next = start.clone();
        for (k, t) in list.iter().enumerate() {
            for v in t {
                around[next[*v as usize] as usize] = k as u32;
                next[*v as usize] += 1;
            }
        }
        // 寄せる向きごとのずれ：(距離の2乗, 動かす頂点, 寄せる先)
        let moves = candidates(&pos, &list, &quadric, most);
        locked.iter_mut().for_each(|v| *v = false);
        target.iter_mut().enumerate().for_each(|(k, v)| *v = k as u32);
        let mut count = 0;
        for (_, from, to) in moves {
            if locked[from as usize] || locked[to as usize] {
                continue;
            }
            let near = &around[start[from as usize] as usize..start[from as usize + 1] as usize];
            // 寄せたときに裏返る面や、つぶれて細くなる面があれば、やめる
            let mut far = edge_gap(&pos, &list, near, from, to);
            let bad = near.iter().map(|k| list[*k as usize]).filter(|t| !t.contains(&to)).any(|t| {
                let old = normal(&pos, &t);
                let new = normal(&pos, &t.map(|v| if v == from { to } else { v }));
                let from = pos[from as usize];
                let by = pos[to as usize] - from;
                let sinks = old.dot(from - middle) > 0.0 && old.dot(by) < -sink * old.length();
                far = far.max(new.dot(by).abs() / new.length().max(1e-12));
                sinks || old.dot(new) <= 0.25 * old.length() * new.length()
            });
            // 少しずつ何度も寄せて、へこみが埋まってしまわないように、ずれは積み上げて数える
            far += drift[from as usize];
            if bad || far > tolerance {
                continue;
            }
            drift[to as usize] = drift[to as usize].max(far);
            for k in near {
                list[*k as usize].iter().for_each(|v| locked[*v as usize] = true);
            }
            let other = &around[start[to as usize] as usize..start[to as usize + 1] as usize];
            for k in other {
                list[*k as usize].iter().for_each(|v| locked[*v as usize] = true);
            }
            target[from as usize] = to;
            quadric[to as usize] = quadric[to as usize].add(quadric[from as usize]);
            count += 1;
        }
        if count == 0 {
            break;
        }
        list.iter_mut().for_each(|t| *t = t.map(|v| target[v as usize]));
        list.retain(|t| t[0] != t[1] && t[1] != t[2] && t[0] != t[2]);
    }
    list.iter().map(|t| t.map(|v| used[v as usize])).collect()
}

/// 頂点ごとに、周りの面までの距離の2乗を求める式（Quadric）を作る。
/// 値が小さい頂点ほど、平らな所にある。そこを隣へ寄せても形が変わらないので、画面で違いが分からないまま三角形を減らせる。
fn quadrics(pos: &[Vec3], list: &[[u32; 3]]) -> Vec<Quadric> {
    let deep = |v: u32| pos[v as usize].as_dvec3();
    let mut quadric = vec![Quadric::default(); pos.len()];
    let mut edges: Vec<(u32, u32, u32)> = Vec::with_capacity(list.len() * 3);
    for (k, t) in list.iter().enumerate() {
        let c = normal(pos, t).as_dvec3();
        let size = c.length();
        if size > 0.0 {
            let q = Quadric::plane(c / size, deep(t[0]), size / 2.0);
            t.iter().for_each(|v| quadric[*v as usize] = quadric[*v as usize].add(q));
        }
        edges.extend((0..3).map(|i| (t[i].min(t[(i + 1) % 3]), t[i].max(t[(i + 1) % 3]), k as u32)));
    }
    edges.sort_unstable();
    // 縁の辺では、縁に沿ってだけ動けるように、面に垂直な平面も加える
    for e in edges.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)).filter(|e| e.len() == 1) {
        let (a, b, k) = e[0];
        let along = deep(b) - deep(a);
        let side = along.cross(normal(pos, &list[k as usize]).as_dvec3());
        if let Some(side) = side.try_normalize() {
            let q = Quadric::plane(side, deep(a), along.length_squared());
            for v in [a, b] {
                quadric[v as usize] = quadric[v as usize].add(q);
            }
        }
    }
    quadric
}

/// 寄せてよい頂点の組 (距離の2乗, 動かす頂点, 寄せる先) を、ずれの小さい順に並べる。
/// 距離の2乗が most を超える組は入れない。most は、`tolerance`（画面で目立たないずれの大きさ、m）から決まる。
fn candidates(pos: &[Vec3], list: &[[u32; 3]], quadric: &[Quadric], most: f64) -> Vec<(f64, u32, u32)> {
    let deep = |v: u32| pos[v as usize].as_dvec3();
    let mut moves: Vec<(f64, u32, u32)> = vec![];
    for t in list {
        for i in 0..3 {
            let (a, b) = (t[i], t[(i + 1) % 3]);
            let q = quadric[a as usize].add(quadric[b as usize]);
            let (ea, eb) = (q.at(deep(a)), q.at(deep(b)));
            let (e, from, to) = if ea <= eb { (ea, b, a) } else { (eb, a, b) };
            if e <= most {
                moves.push((e, from, to));
            }
        }
    }
    moves.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    moves
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 細かく分けた球
    fn ball(n: u32) -> Mesh {
        let mut m = Mesh::default();
        let ring: Vec<[f32; 2]> = (0..=n).map(|i| (i as f32 / n as f32 * std::f32::consts::PI).sin_cos()).map(|(s, c)| [s.abs(), -c]).collect();
        m.revolve(&ring, n * 2, 0.0, 0.0);
        m
    }

    #[test]
    fn sphere_keeps_its_shape_with_fewer_triangles() {
        let m = ball(40);
        let mut last = m.triangles();
        for (tolerance, most) in [(0.01, 0.35), (0.03, 0.12), (0.09, 0.05)] {
            let r = reduce(&m, tolerance);
            println!("許すずれ {tolerance}：三角形 {} → {}、体積 {:.3} → {:.3}", m.triangles(), r.triangles(), m.volume(), r.volume());
            assert!(r.triangles() < last && (r.triangles() as f32) < m.triangles() as f32 * most, "{}", r.triangles());
            // どの頂点も球面の上にあり、面も中へ入り込みすぎない
            for t in r.idx.chunks_exact(3) {
                let mid = t.iter().map(|k| Vec3::from(r.pos[*k as usize])).sum::<Vec3>() / 3.0;
                assert!(1.0 - mid.length() < tolerance * 3.0, "面が {} 離れた", 1.0 - mid.length());
            }
            assert!(r.volume() > m.volume() * (1.0 - tolerance * 4.0));
            last = r.triangles();
        }
    }

    #[test]
    fn flat_faces_merge_without_moving_the_outline() {
        // 細かく分けた1枚の板。ずれが 0 に近くても、2枚の三角形にまとまる。
        let n = 12u32;
        let mut m = Mesh::default();
        for y in 0..=n {
            m.pos.extend((0..=n).map(|x| [x as f32 / n as f32, y as f32 / n as f32, 0.0]));
        }
        for y in 0..n {
            for x in 0..n {
                let a = y * (n + 1) + x;
                m.idx.extend([a, a + 1, a + n + 2, a, a + n + 2, a + n + 1]);
            }
        }
        let r = reduce(&m, 1e-4);
        assert!(r.triangles() <= 6, "{}", r.triangles());
        let (lo, hi) = r.bounds();
        assert!(lo.abs().max_element() < 1e-6 && (hi - Vec3::new(1.0, 1.0, 0.0)).abs().max_element() < 1e-6);
    }

    #[test]
    fn notches_in_wide_thin_slabs_stay_open() {
        // 縁を細かく分けた、厚さ15mm の天井。へこみを少しずつ削ると、最後には埋まってしまう。
        // 1つは幅60m で円弧にへこみ、もう1つは2つの翼が「く」の字に開いた高層ビルの平面。
        let arc = (0..=60).map(|k| std::f32::consts::PI * k as f32 / 60.0).map(|a| [30.0 - 24.0 * a.cos(), 18.0 * a.sin()]);
        let bay: Vec<[f32; 2]> = [[0.0, 40.0], [0.0, 0.0]].into_iter().chain(arc).chain([[60.0, 0.0], [60.0, 40.0]]).collect();
        let wings = vec![
            [-63.0, 21.0], [-86.0, 7.0], [-69.0, -21.5], [-55.8, -13.5], [-9.2, 14.4], [-9.0, 14.5], [17.75, 29.76], [18.02, 29.91], [18.31, 30.08], [18.47, 29.78], [18.62, 29.52], [24.4, 18.9], [31.8, 6.2],
            [33.5, 3.4], [59.9, -40.8], [64.6, -39.2], [65.2, -39.0], [67.1, -45.7], [74.0, -46.1], [85.1, -43.2], [83.1, -35.0], [86.1, -34.1], [82.7, -22.2], [78.8, -15.4], [51.4, 9.3], [36.2, 21.9], [33.6, 24.1],
            [18.0, 37.0], [9.7, 41.5], [2.3, 44.3], [-9.1, 46.1], [-20.5, 45.2], [-32.5, 40.0],
        ];
        // 上から見た面積
        let size = |m: &Mesh| {
            let pos: Vec<Vec3> = m.pos.iter().map(|p| Vec3::from(*p)).collect();
            triples(m).iter().map(|t| normal(&pos, t).z.max(0.0)).sum::<f32>() / 2.0
        };
        for outline in [bay, wings] {
            let mut m = Mesh::default();
            m.extrude(&outline, &[], 0.0, 0.015, |x, y, z| [x, y, z]);
            // 側面のない、上面だけの形でも調べる
            let top = Mesh { idx: m.idx.chunks_exact(3).filter(|t| t.iter().all(|v| m.pos[*v as usize][2] > 0.01)).flatten().copied().collect(), ..m.clone() };
            for m in [m, top] {
                for tolerance in [0.3, 1.0, 3.0] {
                    let r = reduce(&m, tolerance);
                    println!("許すずれ {tolerance}：三角形 {} → {}、面積 {:.0} → {:.0}", m.triangles(), r.triangles(), size(&m), size(&r));
                    assert!(r.triangles() < m.triangles() && (size(&r) / size(&m) - 1.0).abs() < 0.05);
                }
            }
        }
    }

    #[test]
    fn thin_bars_do_not_vanish_and_leaves_keep_their_area() {
        // 太さより大きなずれを許しても、細い棒は残る
        let mut bars = Mesh::default();
        for k in 0..10 {
            let x = k as f32 * 0.12;
            bars.cuboid([x, 0.0, 0.0], [x + 0.02, 0.02, 1.0]);
        }
        let r = reduce(&bars, 0.05);
        assert!(area(&r.pos.iter().map(|p| Vec3::from(*p)).collect::<Vec<_>>(), &triples(&r)) > 0.5);
        // 小さな葉は枚数を減らして大きくし、面積の合計を保つ
        let mut leaves = Mesh::default();
        for k in 0..4000u32 {
            let at = Vec3::new(pick(k * 3), pick(k * 3 + 1), pick(k * 3 + 2)) * 4.0;
            let n = leaves.pos.len() as u32;
            leaves.pos.extend([[0.0, 0.0], [0.06, 0.0], [0.06, 0.04], [0.0, 0.04]].map(|c: [f32; 2]| [at.x + c[0], at.y + c[1], at.z]));
            leaves.idx.extend([n, n + 1, n + 2, n, n + 2, n + 3]);
            leaves.mat.extend([crate::geometry::LEAF; 4]);
        }
        let r = reduce(&leaves, 0.12);
        let size = |m: &Mesh| area(&m.pos.iter().map(|p| Vec3::from(*p)).collect::<Vec<_>>(), &triples(m));
        println!("葉 {} → {}枚、面積 {:.2} → {:.2}", leaves.triangles() / 2, r.triangles() / 2, size(&leaves), size(&r));
        assert!(r.triangles() * 8 < leaves.triangles());
        assert!((size(&r) / size(&leaves) - 1.0).abs() < 0.2);
    }

    #[test]
    fn loose_parts_merge_when_seen_from_afar() {
        // 細かい部品を並べた机のような形。つながっていないので、頂点を寄せるだけでは減らない。
        let mut m = Mesh::default();
        for k in 0..400 {
            let (x, y) = ((k % 20) as f32 * 0.3, (k / 20) as f32 * 0.3);
            m.cuboid([x, y, 0.0], [x + 0.2, y + 0.2, 0.7]);
        }
        let r = merge(&m, 0.8, |_| false);
        assert!(r.triangles() * 8 < m.triangles(), "{} → {}", m.triangles(), r.triangles());
        let ((a, b), (c, d)) = (m.bounds(), r.bounds());
        assert!((a - c).length() < 0.4 && (b - d).length() < 0.4, "全体の大きさは変わらない");
        assert_eq!(merge(&m, 0.8, |_| true).triangles(), m.triangles());
    }

    fn triples(m: &Mesh) -> Vec<[u32; 3]> {
        m.idx.chunks_exact(3).map(|t| [t[0], t[1], t[2]]).collect()
    }
}
