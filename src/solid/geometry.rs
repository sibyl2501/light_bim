//! 部材のパラメータから表示用の形状を作る。
//!
//! どの部材も、原点を中心とする外接直方体（params の先頭3値が x, y, z の寸法）に
//! ちょうど収まるように作る。形状を作らなくても外接直方体が分かるので、
//! 索引の作成と視野判定に形状は要らない。
//!
//! 使われる順
//! 1. solid、sweep、panel：部材の寸法から params を作る（joint.rs から呼ぶ）
//! 2. build：params から三角形（Mesh）を作る。表示や書き出しで必要になったときに呼ぶ
//! 3. clusters：三角形を、GPU に送る64個以下のまとまり（Cluster）に分ける
//!
//! params の4番目から後の意味は、種類（Kind）ごとに違う。作る関数と読む関数で、並びをそろえる。

use glam::Vec3;

/// 形の作り方。0〜12 は、100万部材の検証用モデル（model.rs）で使う。Column は、ただの直方体を作るときにも使う。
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
    /// 家具や設備などの部品（parts/mod.rs）
    Part = 16,
    /// らせん階段
    Spiral = 17,
    /// 取り込んだ立体（asset.rs）
    Mesh = 18,
}

pub const KINDS: [(Kind, &str); 19] = [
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
    (Kind::Part, "部品"),
    (Kind::Spiral, "らせん階段"),
    (Kind::Mesh, "取り込んだ立体"),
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

/// 三角形の集まりで表した立体。長さは m で、原点は外接直方体の中心。
/// 画面（clusters で分けて GPU へ送る）、レンダリング、図面、IFC の書き出しが、同じ build の結果を使う。
#[derive(Default, Clone)]
pub struct Mesh {
    /// 頂点の位置
    pub pos: Vec<[f32; 3]>,
    /// 頂点の番号。3つで1つの三角形になり、外から見て反時計回りに並べる。
    pub idx: Vec<u32>,
    /// 頂点ごとの素材。空ならすべて BASE。
    pub mat: Vec<u8>,
    /// 頂点ごとの、画像の上での位置、色、面の向き（asset.rs の Shape3 と同じ）。画像を使わない形では空。
    pub uv: Vec<[f32; 2]>,
    pub tone: Vec<u32>,
    pub normal: Vec<u32>,
}

/// 素材の番号を決める。同じ名前を、GPU側のコード（MAT_名前）にも渡す。
// Rust の文法：macro_rules! は、書いた並びからコードを生成する仕組み。下の materials! { … } の中身を、コンパイルの時に定数の宣言へ書き換える。
// $name:ident は「名前を1つ受け取り、$name と呼ぶ」、$n:literal は「数などの値を1つ受け取る」という意味。
// $( … )* は、中に書いた並びの0回以上の繰り返しで、受け取る側と作る側の両方で使う。stringify!($name) は、名前を文字列にする。
// 関数では定数の宣言を作れないので、番号と名前の一覧を1か所に書くためにマクロを使っている。
macro_rules! materials {
    ($($(#[$note:meta])* $name:ident = $n:literal;)*) => {
        $($(#[$note])* pub const $name: u8 = $n;)*
        /// 素材の名前と番号の一覧
        pub const NAMED: &[(&str, u8)] = &[$((stringify!($name), $n)),*];
    };
}

materials! {
    /// 部材そのものの素材。色は部材ごとに決まる。
    BASE = 0;
    FRAME = 1;
    GLASS = 2;
    DOOR = 3;
    /// 部品の素材。palette.rs の 40 番以降と同じ順。
    CERAMIC = 4;
    CLOTH = 5;
    DARK = 6;
    CHROME = 7;
    LEAF = 8;
    BARK = 9;
    LAMP = 10;
    WOOD = 11;
    SCREEN = 12;
    MIRROR = 13;
    #[allow(dead_code)]
    FIGURE = 14;
    CAR = 15;
    RUBBER = 16;
    WHITE = 17;
    LINEN = 18;
    STONE = 19;
    /// 建具の枠の色とガラスの種類
    FRAME_WHITE = 20;
    FRAME_SILVER = 21;
    FRAME_BRONZE = 22;
    /// 型板ガラスやすりガラス
    FROST = 23;
    /// 熱線反射ガラス
    TINT = 24;
    /// 壁の内側の面。部材の符号の、内側の仕上げで描く。
    INNER = 25;
    /// 亜鉛めっき
    GALV = 26;
    RED = 27;
    /// Low-E などの、少し反射するガラス
    LOWE = 28;
    SKIN = 29;
    DENIM = 30;
    PAPER = 31;
    CANVAS = 32;
    /// 遠くの建物の窓。夕方からは、一部に明かりがともる。
    WINDOW = 33;
    /// 紅葉、桜の花、草花、草の穂
    MAPLE = 34;
    BLOSSOM = 35;
    PETAL = 36;
    PLUME = 37;
    /// 庭の石
    ROCK = 38;
    HAIR = 39;
    LIP = 40;
    /// 事務室などの、白く光る面
    LAMP_WHITE = 41;
}

/// 素材の番号の数
pub const MATERIALS: u8 = 42;

/// 葉や花びらのように、薄くて折れ目の多い素材か。輪郭線を描かず、裏からも見える。
pub fn is_leaf(mat: u8) -> bool {
    mat == LEAF || (MAPLE..=PLUME).contains(&mat) || (crate::paint::LEAVES..crate::paint::CLEAR).contains(&mat)
}

/// 閉じた立体になっていない素材か。葉は1枚の面で、枝は両端の開いた筒なので、裏の面も描く。
pub fn is_open(mat: u8) -> bool {
    is_leaf(mat) || mat == BARK
}

/// 折れ目に輪郭線を引かない形か。葉の塊と人は、どこも曲面なので、線を引くと網のように見える。
// Rust の文法：戻り値の impl Fn(u32) -> bool は「u32 を受け取り bool を返す、呼び出せるもの」。クロージャ（その場で書く関数）の型には名前がないので、こう書く。
// '_ は、返すクロージャが mesh を借りたままであることを表す。mesh を捨てた後に呼ぶコードは、コンパイルエラーになる。
pub fn is_soft(mesh: &Mesh) -> impl Fn(u32) -> bool + '_ {
    // 画像を貼った形は、画像の継ぎ目で頂点が分かれているので、そこに線が出てしまう
    let person = mesh.mat.contains(&HAIR) || !mesh.tone.is_empty();
    move |i| person || mesh.mat.get(i as usize).is_some_and(|m| is_leaf(*m))
}

/// 建具とカーテンウォールで選べる、枠の色とガラスの種類。並びは doc::FRAMES、GLASSES と同じ。
pub const FRAME_MATS: [u8; 5] = [FRAME, FRAME_WHITE, FRAME_SILVER, FRAME_BRONZE, WOOD];
pub const GLASS_MATS: [u8; 4] = [GLASS, FROST, TINT, LOWE];

/// 向こう側が透けて見える素材か
pub fn is_clear(mat: u8) -> bool {
    matches!(mat, GLASS | TINT | LOWE) || mat >= crate::paint::CLEAR
}

/// 断面の上の点（m）
pub type P2 = [f32; 2];

/// 多角形の面積の2倍。反時計回りなら正。
pub fn area2(p: &[P2]) -> f32 {
    (0..p.len())
        .map(|i| {
            let (a, b) = (p[i], p[(i + 1) % p.len()]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum()
}

pub fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<P2> {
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
    // Rust の文法：引数の map: impl Fn(…) には、関数やクロージャを渡せる。渡したものごとに専用のコードが作られるので、呼び出しの手間がほとんどかからない。
    // Fn は何度でも呼べるもの、FnMut は呼んだときに外の変数を書き換えてもよいもの、FnOnce は1度だけ呼べるもの。下の with は、1度しか呼ばないので FnOnce で受け取る。
    pub fn extrude(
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
        // 穴を除いた断面を三角形に分ける。starts は、輪郭ごとの最初の点の番号。
        let tris = earcutr::earcut(&flat, &starts[1..], 2).unwrap_or_default();
        let base = self.pos.len() as u32;
        // 頂点は、w0 側の全部、w1 側の全部の順に並べる。w0 側の番号に n を足すと、w1 側の同じ点になる。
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
            // w0 側の面は w1 側と逆を向くので、頂点の順も逆にする
            self.idx.extend([a, c, b, a + n, b + n, c + n]);
        }
        // 側面。輪郭の辺ごとに、三角形を2つ張る。
        for (r, s) in rings.iter().zip(&starts) {
            for i in 0..r.len() {
                let a = base + (s + i) as u32;
                let b = base + (s + (i + 1) % r.len()) as u32;
                self.idx.extend([a, b, b + n, a, b + n, a + n]);
            }
        }
    }

    /// 立面（xz）の輪郭を y0 から y1 まで押し出し、素材 mat を付ける
    pub fn stand(&mut self, ring: &[P2], y0: f32, y1: f32, mat: u8) {
        self.with(mat, |m| m.panel(ring, &[], y0, y1));
    }

    /// 立面（xz）の、穴のあいた板
    pub fn ring_plate(&mut self, outer: &[P2], inner: &[P2], y0: f32, y1: f32) {
        self.panel(outer, &[inner.to_vec()], y0, y1);
    }

    /// 平面（xy）の断面を z 方向に押し出す
    pub fn prism(&mut self, outer: &[P2], holes: &[Vec<P2>], z0: f32, z1: f32) {
        self.extrude(outer, holes, z0, z1, |u, v, w| [u, v, w]);
    }

    /// 立面（xz）の断面を厚さ y 方向に押し出す
    pub fn panel(&mut self, outer: &[P2], holes: &[Vec<P2>], y0: f32, y1: f32) {
        self.extrude(outer, holes, -y1, -y0, |u, v, w| [u, -w, v]);
    }

    pub fn cuboid(&mut self, min: [f32; 3], max: [f32; 3]) {
        self.prism(&rect(min[0], min[1], max[0], max[1]), &[], min[2], max[2]);
    }

    /// 半径の変化を (半径, z) の折れ線で与え、z 軸まわりに回転させる。
    /// 折れ線の両端の半径は 0 とし、下端から外側を通って上端へ向かう。
    pub fn revolve(&mut self, profile: &[P2], seg: u32, cx: f32, cy: f32) {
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

    /// f の中で加えた形に、素材 mat を付ける
    pub fn with(&mut self, mat: u8, f: impl FnOnce(&mut Self)) {
        self.mat.resize(self.pos.len(), BASE);
        f(self);
        self.mat.resize(self.pos.len(), mat);
    }

    /// 高さごとの輪郭（点の数は同じ、反時計回り）を、下から順につないだ立体
    pub fn loft(&mut self, layers: &[(Vec<P2>, f32)], mat: u8) {
        self.stack(layers, mat, |p, w| [p[0], p[1], w]);
    }

    /// 横から見た輪郭 (y, z) を、x 方向に順につないだ立体
    pub fn across(&mut self, layers: &[(Vec<P2>, f32)], mat: u8) {
        self.stack(layers, mat, |p, w| [w, p[0], p[1]]);
    }

    /// 輪郭 layers を順に重ね、間に側面、両端に面を張る。map は輪郭の点と高さから、部材の座標を求める。
    fn stack(&mut self, layers: &[(Vec<P2>, f32)], mat: u8, map: impl Fn(P2, f32) -> [f32; 3]) {
        // 時計回りの輪郭は裏返す
        let layers: Vec<(Vec<P2>, f32)> = layers.iter().map(|(r, w)| {
            let mut r = r.clone();
            if area2(&layers[layers.len() / 2].0) < 0.0 { r.reverse(); }
            (r, *w)
        }).collect();
        self.with(mat, |m| {
            let n = layers[0].0.len() as u32;
            let base = m.pos.len() as u32;
            for (r, w) in &layers {
                m.pos.extend(r.iter().map(|p| map(*p, *w)));
            }
            for k in 0..layers.len() as u32 - 1 {
                for i in 0..n {
                    let (a, b) = (base + k * n + i, base + k * n + (i + 1) % n);
                    m.idx.extend([a, b, b + n, a, b + n, a + n]);
                }
            }
            let cap = |r: &[P2]| -> Vec<u32> {
                let flat: Vec<f32> = r.iter().flatten().copied().collect();
                let mut t: Vec<u32> = earcutr::earcut(&flat, &[], 2).unwrap_or_default().into_iter().map(|i| i as u32).collect();
                for t in t.chunks_exact_mut(3) {
                    if area2(&[r[t[0] as usize], r[t[1] as usize], r[t[2] as usize]]) < 0.0 { t.swap(1, 2); }
                }
                t
            };
            let last = base + (layers.len() as u32 - 1) * n;
            for t in cap(&layers[0].0).chunks_exact(3) { m.idx.extend([base + t[0], base + t[2], base + t[1]]); }
            for t in cap(&layers[layers.len() - 1].0).chunks_exact(3) { m.idx.extend([last + t[0], last + t[1], last + t[2]]); }
        });
    }

    /// 下から上へ続く輪郭を外面とし、厚さ t の内面を付けた、下の開いた殻。上はふさぐ。
    pub fn shell(&mut self, layers: &[(Vec<P2>, f32)], t: f32, mat: u8) {
        self.with(mat, |m| {
            let n = layers[0].0.len() as u32;
            let base = m.pos.len() as u32;
            let k = layers.len() as u32;
            for inner in [false, true] {
                for (i, (r, z)) in layers.iter().enumerate() {
                    m.pos.extend(r.iter().map(|p| {
                        let len = (p[0] * p[0] + p[1] * p[1]).sqrt().max(1e-6);
                        let s = if inner { ((len - t) / len).max(0.1) } else { 1.0 };
                        let drop = if inner && i + 1 == layers.len() { t } else { 0.0 };
                        [p[0] * s, p[1] * s, z - drop]
                    }));
                }
            }
            let v = |inner: u32, layer: u32, i: u32| base + (inner * k + layer) * n + i % n;
            for i in 0..n {
                for l in 0..k - 1 {
                    let (a, b, c, d) = (v(0, l, i), v(0, l, i + 1), v(0, l + 1, i + 1), v(0, l + 1, i));
                    m.idx.extend([a, b, c, a, c, d]);
                    let (a, b, c, d) = (v(1, l, i), v(1, l, i + 1), v(1, l + 1, i + 1), v(1, l + 1, i));
                    m.idx.extend([a, c, b, a, d, c]);
                }
                // 下の縁
                let (a, b, c, d) = (v(0, 0, i), v(0, 0, i + 1), v(1, 0, i + 1), v(1, 0, i));
                m.idx.extend([a, c, b, a, d, c]);
            }
            for i in 1..n - 1 {
                m.idx.extend([v(0, k - 1, 0), v(0, k - 1, i), v(0, k - 1, i + 1)]);
                m.idx.extend([v(1, k - 1, 0), v(1, k - 1, i + 1), v(1, k - 1, i)]);
            }
        });
    }

    /// 上に開いた槽。lo〜hi が外形、a〜b が槽の縁、depth が深さ。
    pub fn basin(&mut self, lo: [f32; 3], hi: [f32; 3], a: P2, b: P2, depth: f32) {
        let base = self.pos.len() as u32;
        let ring = |m: &mut Self, a: P2, b: P2, z: f32| m.pos.extend([[a[0], a[1], z], [b[0], a[1], z], [b[0], b[1], z], [a[0], b[1], z]]);
        // i、j は、槽の底を縁より小さくする幅。4つの輪を、外形の下端、外形の上端、槽の縁、槽の底の順に置き、隣り合う輪の間に面を張る。
        let (i, j) = ((b[0] - a[0]) * 0.1, (b[1] - a[1]) * 0.12);
        ring(self, [lo[0], lo[1]], [hi[0], hi[1]], lo[2]);
        ring(self, [lo[0], lo[1]], [hi[0], hi[1]], hi[2]);
        ring(self, a, b, hi[2]);
        ring(self, [a[0] + i, a[1] + j], [b[0] - i, b[1] - j], hi[2] - depth.min(hi[2] - lo[2] - 0.01));
        for l in 0..3 {
            for k in 0..4 {
                let (p, q) = (base + l * 4 + k, base + l * 4 + (k + 1) % 4);
                self.idx.extend([p, q, q + 4, p, q + 4, p + 4]);
            }
        }
        self.idx.extend([base, base + 2, base + 1, base, base + 3, base + 2]);
        let t = base + 12;
        self.idx.extend([t, t + 1, t + 2, t, t + 2, t + 3]);
    }

    /// 2点を結ぶ細い棒（6角形の断面）
    pub fn bar(&mut self, a: [f32; 3], b: [f32; 3], r: f32) {
        let (a, b) = (Vec3::from(a), Vec3::from(b));
        // d は棒の軸の向き、u と v は、軸に垂直で互いに直交する2方向。u と v の面に6角形を描き、両端に置く。
        let d = (b - a).normalize_or_zero();
        let u = d.cross(if d.z.abs() < 0.9 { Vec3::Z } else { Vec3::X }).normalize_or_zero();
        let v = d.cross(u);
        let base = self.pos.len() as u32;
        for p in [a, b] {
            for i in 0..6 {
                let (s, c) = (i as f32 / 6.0 * std::f32::consts::TAU).sin_cos();
                self.pos.push((p + (u * c + v * s) * r).into());
            }
        }
        for i in 0..6 {
            let (p, q) = (base + i, base + (i + 1) % 6);
            self.idx.extend([p, q, q + 6, p, q + 6, p + 6]);
        }
        for i in 1..5 {
            self.idx.extend([base, base + i + 1, base + i, base + 6, base + 6 + i, base + 7 + i]);
        }
    }

    /// 薄い菱形の葉
    pub fn leaf(&mut self, a: [f32; 3], b: [f32; 3], w: f32, mat: u8) {
        self.with(mat, |m| {
            let (a, b) = (Vec3::from(a), Vec3::from(b));
            let side = (b - a).cross(Vec3::Z).normalize_or_zero() * w;
            let mid = a.lerp(b, 0.5) + Vec3::Z * w * 0.4;
            let base = m.pos.len() as u32;
            let t = Vec3::Z * 0.002;
            for p in [a, mid - side, b, mid + side, mid + t, mid - t] {
                m.pos.push(p.into());
            }
            for i in 0..4 {
                let (p, q) = (base + i, base + (i + 1) % 4);
                m.idx.extend([p, base + 4, q, p, q, base + 5]);
            }
        });
    }

    /// 断面を stations に沿って動かす。
    /// p[3] は stations の数。続けて1つにつき9個（位置、断面の横の向き、上の向き）、最後に断面の輪郭（read_rings）。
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
            // 3点とも始めの断面にあれば始めの端の面、1点もなければ終わりの端の面、混ざっていれば側面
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

    /// らせん階段。p[3..] は (外の半径, 芯柱の半径, 高さ, 段数, 始まりの角度, 回る角度)
    fn spiral(&mut self, p: &[f32]) {
        let (r, core, h, n, start, turn) = (p[3], p[4], p[5], p[6].max(1.0), p[7], p[8]);
        let half = h / 2.0;
        let rise = h / n;
        let tall = half + 0.9;
        self.cylinder(0.0, 0.0, core, -half, tall, 24);
        let at = |a: f32, r: f32| [r * a.cos(), r * a.sin()];
        let step = turn / n;
        for i in 0..n as i32 {
            let (a, z) = (start + step * i as f32, -half + rise * (i + 1) as f32);
            let mut ring = vec![at(a, core * 0.9)];
            ring.extend((0..=4).map(|k| at(a + step * 1.08 * k as f32 / 4.0, r)));
            ring.push(at(a + step * 1.08, core * 0.9));
            self.prism(&ring, &[], z - 0.045, z);
            // 手すり子と手すり
            let (b, c) = (at(a + step * 0.5, r - 0.03), at(a + step * 1.5, r - 0.03));
            self.with(FRAME, |m| {
                m.bar([b[0], b[1], z - 0.02], [b[0], b[1], z + 0.88], 0.009);
                if i + 1 < n as i32 {
                    m.bar([b[0], b[1], z + 0.88], [c[0], c[1], z + 0.88 + rise], 0.02);
                }
            });
        }
    }

    /// 開口や建具のある壁、カーテンウォール、手すり。p は panel 関数で作る。
    ///
    /// p[3..7] は、中心の高さ、高さ、厚さ、区切りの数 n。
    /// 続けて区切りごとに5個：位置 x, y、左向きのベクトル x, y、始点からの長さ。
    /// 残り（rest）の先頭が種類で、0 壁、1 カーテンウォール、2 手すり、3 上端が屋根に沿う壁、4 傾いた壁。
    fn panels(&mut self, p: &[f32]) {
        let (cz, height, thick, n) = (p[3], p[4], p[5], p[6] as usize);
        let line: Vec<&[f32]> = p[7..7 + n * 5].chunks_exact(5).collect();
        let stops: Vec<f32> = line.iter().map(|l| l[4]).collect();
        let (first, len) = (stops[0], stops[n - 1]);
        let rest = &p[7 + n * 5..];
        let grade = if rest[0] == 2.0 { rest[2] } else { 0.0 };
        // 傾いた壁：高さあたりの左へのずれと、両端の長さの変化。まっすぐな壁だけなので、x が進む向き、y が左になる。
        let [lean, s0, s1] = if rest[0] == 4.0 { [rest[2], rest[3], rest[4]] } else { [0.0; 3] };
        // 長さ s、芯からの左へのずれ y、高さ z の位置
        let at = |s: f32, y: f32, z: f32| {
            let k = stops.partition_point(|v| *v <= s).clamp(1, n - 1);
            let (a, b) = (line[k - 1], line[k]);
            let t = ((s - a[4]) / (b[4] - a[4])).clamp(0.0, 1.0);
            let mix = |i: usize| a[i] + (b[i] - a[i]) * t;
            let (u, v) = (if k == 1 { s0 } else { 0.0 }, if k == n - 1 { s1 } else { 0.0 });
            let slant = u + (v - u) * t;
            [mix(0) + mix(2) * y + slant * z, mix(1) + mix(3) * y + lean * z, z - cz + grade * (s - first)]
        };
        if rest[0] == 2.0 {
            return self.railing(&at, &stops, first, len, thick, height, rest[1] as u8);
        }
        if rest[0] == 1.0 {
            let (u, v, face, depth) = (rest[1], rest[2], rest[3], rest[4]);
            let (frame, glass) = (FRAME_MATS[(rest[5] as usize).min(4)], GLASS_MATS[(rest[6] as usize).min(3)]);
            let bars = |length: f32, pitch: f32| {
                let k = (length / pitch - 0.05).ceil().max(1.0) as usize;
                (0..=k).map(move |i| (length - face) * i as f32 / k as f32)
            };
            self.block(&at, &stops, [first, len], [-0.006, 0.006], [face * 0.5, height - face * 0.5], glass);
            for s in bars(len - first, u) {
                self.block(&at, &stops, [first + s, first + s + face], [-depth / 2.0, depth / 2.0], [0.0, height], frame);
            }
            for z in bars(height, v) {
                self.block(&at, &stops, [first, len], [-depth * 0.4, depth * 0.4], [z, z + face], frame);
            }
            return;
        }
        let holes: Vec<&[f32]> = rest[if rest[0] == 4.0 { 5 } else { 2 }..].chunks_exact(5).take(rest[1] as usize).collect();
        let empty = |s: f32, z: f32| holes.iter().any(|h| s > h[0] && s < h[2] && z > h[1] && z < h[3]);
        // 屋根に合わせた上端：(始点からの長さ, 右の面の高さ, 左の面の高さ)
        let tops: Vec<&[f32]> = if rest[0] == 3.0 { rest[3 + holes.len() * 5..].chunks_exact(3).collect() } else { vec![] };
        // 開口の端と壁の区切りで、壁を格子に切る。開口の中の升目だけを空けて、残りを立体にする。
        let ss = breaks(stops.iter().copied().chain(holes.iter().flat_map(|h| [h[0], h[2]])).chain(tops.iter().map(|t| t[0])));
        let zs = breaks([0.0, height].into_iter().chain(holes.iter().flat_map(|h| [h[1], h[3]])));
        if tops.is_empty() {
            self.cells(&at, &ss, &zs, thick / 2.0, |s, z| !empty(s, z));
        } else {
            let top = |s: f32, y: f32| {
                let k = tops.partition_point(|t| t[0] <= s).clamp(1, tops.len() - 1);
                let (a, b) = (tops[k - 1], tops[k]);
                let t = ((s - a[0]) / (b[0] - a[0])).clamp(0.0, 1.0);
                let i = if y < 0.0 { 1 } else { 2 };
                a[i] + (b[i] - a[i]) * t
            };
            // 上端より上の点を上端まで下げる。開口は上端より下にしかないので、開口の形は変わらない。
            self.cells(&|s, y, z| at(s, y, z.min(top(s, y))), &ss, &zs, thick / 2.0, |s, z| !empty(s, z));
            self.mat = (0..self.pos.len()).map(|i| if i % 2 == 1 { INNER } else { BASE }).collect();
            self.weld();
        }
        // 進む向きの左の面を、内側とする。頂点は右の面と左の面で交互に並ぶ。
        if tops.is_empty() {
            self.mat = (0..self.pos.len()).map(|i| if i % 2 == 1 { INNER } else { BASE }).collect();
        }
        // h[4] は、下の4ビットが建具の種類、その上が開き方（flip）
        for h in holes.iter().filter(|h| h[4] as u32 % 16 != 0) {
            crate::sash::fill(h, thick, &mut |s, y, z, mat| self.block(&at, &stops, s, y, z, mat));
        }
    }

    /// 手すり。style は 0 縦格子、1 ガラス、2 横桟。
    #[allow(clippy::too_many_arguments)]
    fn railing(&mut self, at: &impl Fn(f32, f32, f32) -> [f32; 3], stops: &[f32], first: f32, last: f32, thick: f32, height: f32, style: u8) {
        // y は笠木の幅の半分。支柱は 1.2m 以下の間隔で立て、上端に厚さ 35mm の笠木を載せる。
        let y = thick / 2.0;
        let len = last - first;
        let n = (len / 1.2).ceil().max(1.0);
        for i in 0..=n as i32 {
            let s = first + (len - 0.03) * i as f32 / n;
            self.block(at, stops, [s, s + 0.03], [-0.015, 0.015], [0.0, height - 0.035], FRAME);
        }
        self.block(at, stops, [first, last], [-y, y], [height - 0.035, height], WOOD);
        match style {
            1 => self.block(at, stops, [first + 0.03, last - 0.03], [-0.005, 0.005], [0.06, height - 0.06], GLASS),
            2 => {
                // 横桟は、およそ 13cm おきに並べる
                let rows = ((height - 0.15) / 0.13).floor().max(1.0) as i32;
                for i in 0..rows {
                    let z = 0.09 + (height - 0.2) * i as f32 / rows as f32;
                    self.block(at, stops, [first, last], [-0.006, 0.006], [z, z + 0.012], FRAME);
                }
            }
            _ => {
                self.block(at, stops, [first, last], [-0.01, 0.01], [0.07, 0.09], FRAME);
                // 縦の格子は、人がすり抜けないように、11cm 以下の間隔で並べる
                let m = (len / 0.11).ceil().max(1.0);
                for i in 1..m as i32 {
                    let s = first + len * i as f32 / m;
                    self.block(at, stops, [s - 0.005, s + 0.005], [-0.005, 0.005], [0.09, height - 0.036], FRAME);
                }
            }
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
        // 升目 (i, k) に立体があるか。壁の外なら偽。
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
        // 長さ i 番目、高さ k 番目の頂点。side は 0 が右の面、1 が左の面。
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
                // 隣の升目が空いている側にだけ、厚さの面を張る。壁の端と、開口の内側の面になる。
                if !on(i - 1, k) { quad([v(i, k, 1), v(i, k, 0), v(i, l, 0), v(i, l, 1)]); }
                if !on(j, k) { quad([v(j, k, 0), v(j, k, 1), v(j, l, 1), v(j, l, 0)]); }
                if !on(i, k - 1) { quad([v(i, k, 1), v(j, k, 1), v(j, k, 0), v(i, k, 0)]); }
                if !on(i, l) { quad([v(i, l, 0), v(j, l, 0), v(j, l, 1), v(i, l, 1)]); }
            }
        }
    }

    /// 同じ位置の頂点を1つにまとめ、面積のなくなった三角形を除く
    fn weld(&mut self) {
        let mut first: std::collections::HashMap<[u32; 3], u32> = Default::default();
        let (mut pos, mut mat) = (vec![], vec![]);
        // ビット列で比べるので、0 を足して -0.0 を 0.0 にそろえておく
        let to: Vec<u32> = self.pos.iter().zip(&self.mat).map(|(p, m)| {
            *first.entry(p.map(|v| (v + 0.0).to_bits())).or_insert_with(|| {
                pos.push(*p);
                mat.push(*m);
                pos.len() as u32 - 1
            })
        }).collect();
        let idx = self.idx.chunks_exact(3).map(|t| [to[t[0] as usize], to[t[1] as usize], to[t[2] as usize]]);
        self.idx = idx.filter(|t| t[0] != t[1] && t[1] != t[2] && t[2] != t[0]).flatten().collect();
        self.pos = pos;
        self.mat = mat;
    }

    /// 取り込んだ立体。p[3..7] は素材の番号、p[7] は左右反転、残りはあけた開口（carve::recipe）。
    /// fine なら、画面用の粗い形があっても、元の細かさにする。
    fn imported(&mut self, p: &[f32], fine: bool) {
        let Some(mut m) = crate::asset::find(&p[3..7]) else { return };
        let whole = p.len() <= 8;
        // 計算できなければ、切る前の形にする。理由は「点検」に出る。
        if let Some(Ok(cut)) = (!whole).then(|| crate::carve::hollow(&m, &p[3..7], &p[8..])) {
            m = cut;
        }
        if let Some(c) = m.coarse.clone().filter(|_| !fine) {
            m = c;
        }
        let flip = p[7] == 1.0;
        self.pos = m.pos.iter().map(|q| [if flip { -q[0] } else { q[0] }, q[1], q[2]]).collect();
        self.idx = m.idx.clone();
        self.mat = m.mat.clone();
        // 開口をあけた形では頂点の並びが変わるので、画像は使わない
        if whole {
            (self.uv, self.tone) = (m.uv.clone(), m.tone.clone());
            self.normal = if flip { m.normal.iter().map(|n| crate::render::mirror_normal(*n)).collect() } else { m.normal.clone() };
        }
        if flip {
            self.idx.chunks_exact_mut(3).for_each(|t| t.swap(1, 2));
        }
    }

    pub fn cylinder(&mut self, cx: f32, cy: f32, r: f32, z0: f32, z1: f32, seg: u32) {
        self.revolve(&[[0.0, z0], [r, z0], [r, z1], [0.0, z1]], seg, cx, cy);
    }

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

/// レンダリング用の細かい形。粗い形を持たないものは build と同じ。
pub fn finest(kind: Kind, p: &[f32]) -> Mesh {
    if kind != Kind::Mesh {
        return build(kind, p);
    }
    let mut m = Mesh::default();
    m.imported(p, true);
    m
}

/// パラメータから形状を作る。同じ入力からは常に同じ形状ができる。
pub fn build(kind: Kind, p: &[f32]) -> Mesh {
    let (sx, sy, sz) = (p[0], p[1], p[2]);
    let (hx, hy, hz) = (sx / 2.0, sy / 2.0, sz / 2.0);
    let mut m = Mesh::default();
    match kind {
        Kind::Column | Kind::Light => m.cuboid([-hx, -hy, -hz], [hx, hy, hz]),
        Kind::Wall | Kind::Slab | Kind::Beam | Kind::Window | Kind::Door | Kind::Desk | Kind::Chair | Kind::Basin | Kind::Railing | Kind::Pipe | Kind::Sprinkler => crate::model::shape(&mut m, kind, p),
        Kind::Solid => {
            let (axis, h, s0, s1) = (p[3], p[4], p[5], p[6]);
            let rings = read_rings(&p[7..]);
            let Some((outer, holes)) = rings.split_first() else { return m };
            // axis、s0、s1 の意味は、solid 関数の説明にある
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
        Kind::Mesh => m.imported(p, false),
        Kind::Part => {
            let Some(part) = crate::parts::Part::from_u8(p[3] as u8) else { return m };
            m = crate::parts::build(part, sx, sy, sz);
            if p[4] == 1.0 {
                m.pos.iter_mut().for_each(|p| p[0] = -p[0]);
                m.idx.chunks_exact_mut(3).for_each(|t| t.swap(1, 2));
            }
        }
        Kind::Spiral => m.spiral(p),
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

/// パラメータから輪郭を読む。並びは「輪郭の数、（点の数、x、y、x、y、…）の繰り返し」。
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

pub fn circle(cx: f32, cy: f32, r: f32, n: usize) -> Vec<P2> {
    (0..n).map(|i| (i as f32 / n as f32 * std::f32::consts::TAU).sin_cos()).map(|(s, c)| [cx + r * c, cy + r * s]).collect()
}

/// 壁の開口。長さは壁の始点から曲線に沿って測る。
#[derive(Clone, Copy, Debug)]
pub struct Hole {
    pub s0: f32,
    pub z0: f32,
    pub s1: f32,
    pub z1: f32,
    /// 建具の種類（doc::Fill の番号）
    pub fill: u8,
    /// 吊元と開く向き（doc::Opening::flip）
    pub flip: u8,
}

/// 板の種類ごとに違う寸法。壁、カーテンウォール、手すりは、芯の線に沿った板として同じ仕組みで作る。
pub enum PanelBody {
    Wall(Vec<Hole>),
    /// 上端の高さが変わる壁：(始点からの長さ, 右の面の高さ, 左の面の高さ)
    Sloped(Vec<Hole>, Vec<[f32; 3]>),
    /// 傾いた壁：高さあたりの左へのずれと、始点・終点での、高さあたりの進む向きへのずれ
    Lean(Vec<Hole>, [f32; 3]),
    /// 方立と無目の間隔、見付け、見込み
    /// frame と glass は、枠の色とガラスの種類（doc::FRAMES、GLASSES の番号）
    Curtain { u: f32, v: f32, face: f32, depth: f32, frame: u8, glass: u8 },
    /// 手すり。grade は進む長さあたりの上がり。
    Rail { style: u8, grade: f32 },
}

/// Kind::Panel のパラメータを作る。line は壁の芯の (位置, 左向き, 始点からの長さ)。
/// 両端の左向きは、留めにするときは長さを変えて斜めにしておく。
pub fn panel(line: &[([f32; 2], [f32; 2], f32)], height: f32, thick: f32, body: &PanelBody) -> (Vec<f32>, Vec3) {
    let grade = if let PanelBody::Rail { grade, .. } = body { *grade } else { 0.0 };
    let points = line.iter().enumerate().flat_map(|(i, (p, n, s))| {
        let up = grade * (s - line[0].2);
        let shift = match body {
            PanelBody::Lean(_, [k, s0, s1]) => [(if i == 0 { *s0 } else if i == line.len() - 1 { *s1 } else { 0.0 }) * height, k * height],
            _ => [0.0; 2],
        };
        [-0.5, 0.5].into_iter().flat_map(move |k| {
            let q = [p[0] + n[0] * thick * k, p[1] + n[1] * thick * k];
            [Vec3::new(q[0], q[1], up), Vec3::new(q[0] + shift[0], q[1] + shift[1], up + height)]
        })
    });
    centred(points, |c| {
        // ここから並べる順は、読む側の panels とそろえる。
        // 中心の高さ、高さ、厚さ、点の数、点ごとの5個（位置 x, y、左向き x, y、始点からの長さ）、板の種類、種類ごとの値。
        // 開口は5個ずつで、始まり、下端、終わり、上端、建具の種類 + 向き × 16。
        let mut p = vec![c.z, height, thick, line.len() as f32];
        for (q, n, s) in line {
            p.extend([q[0] - c.x, q[1] - c.y, n[0], n[1], *s]);
        }
        match body {
            PanelBody::Wall(holes) => {
                p.extend([0.0, holes.len() as f32]);
                p.extend(holes.iter().flat_map(|h| [h.s0, h.z0, h.s1, h.z1, (h.fill as u32 + h.flip as u32 * 16) as f32]));
            }
            PanelBody::Lean(holes, lean) => {
                p.extend([4.0, holes.len() as f32]);
                p.extend(lean);
                p.extend(holes.iter().flat_map(|h| [h.s0, h.z0, h.s1, h.z1, (h.fill as u32 + h.flip as u32 * 16) as f32]));
            }
            PanelBody::Sloped(holes, tops) => {
                p.extend([3.0, holes.len() as f32]);
                p.extend(holes.iter().flat_map(|h| [h.s0, h.z0, h.s1, h.z1, (h.fill as u32 + h.flip as u32 * 16) as f32]));
                p.push(tops.len() as f32);
                p.extend(tops.iter().flatten());
            }
            PanelBody::Curtain { u, v, face, depth, frame, glass } => p.extend([1.0, *u, *v, *face, *depth, *frame as f32, *glass as f32]),
            PanelBody::Rail { style, grade } => p.extend([2.0, *style as f32, *grade]),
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
    // 何万回も呼ばれるので、伸ばしながら確保し直さずに済むように、長さを先に決める
    let mut p = Vec::with_capacity(8 + rings.iter().map(|r| 1 + r.len() * 2).sum::<usize>());
    p.extend([size[0] * 2.0, size[1] * 2.0, size[2] * 2.0, axis as f32, half, s0, s1, rings.len() as f32]);
    for r in rings {
        p.push(r.len() as f32);
        p.extend(r.iter().flatten());
    }
    p
}

/// 寸法の半分。形のパラメータの先頭3つは、どの種類でも外接直方体の寸法なので、形を作らなくても分かる。
pub fn half_size(params: &[f32]) -> Vec3 {
    Vec3::new(params[0], params[1], params[2]) / 2.0
}

// ---- クラスタ ----

/// クラスタ1つの大きさ（バイト）、三角形の数の上限、「三角形の少ないクラスタ」とみなす三角形の数
pub const CLUSTER_BYTES: usize = 1024;
pub const CLUSTER_TRIS: usize = 64;
pub const SMALL_TRIS: usize = 16;
/// 頂点の番号に使うバイト数。三角形1つに3つ、番号1つに1バイトを使う。
const INDEX_BYTES: usize = CLUSTER_TRIS * 3;
/// 1頂点は i16 が4つ（x, y, z, 素材）で8バイト。色を持つ形では、続けて色の4バイト。
// Rust の文法：const fn は、コンパイルの時にも計算できる関数。定数や配列の長さを求める式の中でも呼べる。
const fn cluster_verts(size: usize) -> usize {
    (CLUSTER_BYTES - INDEX_BYTES) / size
}

/// 三角形64個以下のまとまり。大きさが固定なので、GPUメモリの断片化が起きない。
/// 先頭192バイトが頂点番号（下位7bit）、残りが量子化した頂点。
/// 頂点番号の最上位bitは、その頂点から次の頂点への辺を輪郭線として描く印。
#[derive(Clone, Copy)]
// Rust の文法：align(4) は、メモリの上で4の倍数の位置に置く指定。バイトの列を、f32 や u32 の列として GPU へ渡せるようにする。
#[repr(C, align(4))]
pub struct Cluster(pub [u8; CLUSTER_BYTES]);

/// クラスタの範囲。画面の外にあるか、裏を向いているかを、頂点を調べずに判定するために使う。
#[derive(Clone, Copy, Default)]
pub struct Bounds {
    /// 頂点の範囲の、中心と、幅の半分。部材の寸法の半分を 127 とした値。
    pub center: [i8; 3],
    pub half: [i8; 3],
    /// 面の向きの平均と、そこからの開き（sin の値）。127 を 1 とする。開きが 127 なら、向きがそろっていない。
    pub axis: [i8; 3],
    pub spread: i8,
}

impl Cluster {
    /// 範囲を求める。欠けないように、外側へ丸める。half は部材の寸法の半分、toned は、頂点が色を持つか。
    pub fn bounds(&self, half: Vec3, toned: bool) -> Bounds {
        let size = if toned { 12 } else { 8 };
        let at = |v: usize| {
            let k = INDEX_BYTES + v * size;
            Vec3::from([0, 2, 4].map(|a| i16::from_le_bytes([self.0[k + a], self.0[k + a + 1]]) as f32 / 32767.0))
        };
        let corners = self.0[..INDEX_BYTES].iter().map(|b| (b & 127) as usize);
        let (min, max) = corners.fold((Vec3::MAX, Vec3::MIN), |(a, b), v| (a.min(at(v)), b.max(at(v))));
        let center = ((min + max) / 2.0 * 127.0).round();
        let reach = (max * 127.0 - center).max(center - min * 127.0).ceil().min(Vec3::splat(127.0));
        // 三角形の数が足りない所は、頂点番号が 0 のままなので、面積 0 として除かれる
        let normals: Vec<Vec3> = self.0[..INDEX_BYTES].chunks_exact(3).filter_map(|t| {
            let [a, b, c] = [t[0], t[1], t[2]].map(|v| at((v & 127) as usize) * half);
            (b - a).cross(c - a).try_normalize()
        }).collect();
        let axis = normals.iter().sum::<Vec3>().normalize_or_zero();
        // least は、平均の向きから最も離れた面との角度の cos。それを sin に直して spread に入れる。
        let least = normals.iter().map(|n| n.dot(axis)).fold(1.0, f32::min);
        // 向きを i8 に丸めた分の余裕を加える
        let spread = if least > 0.0 && !self.is_open() { ((1.0 - least * least).sqrt() * 127.0 + 3.0).ceil().min(127.0) } else { 127.0 };
        let small = |v: Vec3| v.to_array().map(|v| v as i8);
        Bounds { center: small(center), half: small(reach), axis: small((axis * 127.0).round()), spread: spread as i8 }
    }
    pub fn is_glass(&self) -> bool {
        is_clear(self.0[INDEX_BYTES + 6])
    }
    pub fn is_open(&self) -> bool {
        is_open(self.0[INDEX_BYTES + 6])
    }
    /// 三角形が SMALL_TRIS 個以下か。頂点の処理を短く済ませられる。
    pub fn is_small(&self) -> bool {
        self.0[SMALL_TRIS * 3..SMALL_TRIS * 3 + 3].iter().all(|v| v & 127 == 0)
    }
}

/// 位置を、部材の寸法の半分を 32767 とする16ビットの整数に直す。f32 の3つ（12バイト）が、素材の番号を入れる欄を含めて8バイトで済む。
/// シェーダーでは、部材の寸法の半分を掛けて元の位置に戻す。
pub fn quantize(p: [f32; 3], half: Vec3) -> [i16; 4] {
    let q = |v: f32, h: f32| (v / h * 32767.0).round().clamp(-32767.0, 32767.0) as i16;
    [q(p[0], half.x), q(p[1], half.y), q(p[2], half.z), 0]
}

/// 輪郭線として描く辺（面の向きが30度以上変わる辺）。
/// 辺ごとに最初の面の向きを first に入れ、もう1つの面の向きが近ければ smooth に入れて、最後に除く。
pub fn sharp_edges(mesh: &Mesh) -> std::collections::HashSet<(u32, u32)> {
    let p = |i: u32| Vec3::from(mesh.pos[i as usize]);
    let mut first = std::collections::HashMap::<(u32, u32), Vec3>::new();
    let mut smooth = std::collections::HashSet::new();
    let soft = is_soft(mesh);
    for t in mesh.idx.chunks_exact(3).filter(|t| !soft(t[0])) {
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

/// 描き方の違う素材を分ける番号。1 は裏も描く葉など、2 はガラス。
fn kind(mat: u8) -> u8 {
    if is_clear(mat) { 2 } else { is_open(mat) as u8 }
}

/// クラスタに詰める順に並べた三角形。
/// 三角形の多い形は、同じ向きの面を同じクラスタに集める。裏を向いたクラスタを、まとめて省けるようになる。
fn grouped(mesh: &Mesh) -> Vec<&[u32]> {
    let mut order: Vec<&[u32]> = mesh.idx.chunks_exact(3).collect();
    if order.len() > CLUSTER_TRIS {
        order.sort_by_cached_key(|t| {
            let own = kind(mesh.mat.get(t[0] as usize).copied().unwrap_or(BASE));
            let [a, b, c] = [t[0], t[1], t[2]].map(|v| Vec3::from(mesh.pos[v as usize]));
            let n = (b - a).cross(c - a);
            let axis = n.abs().max_position();
            (own, if own == 1 { 0 } else { axis * 2 + (n[axis] < 0.0) as usize })
        });
    }
    order
}

/// 形状を、GPUに送る固定長のクラスタ（三角形64個まで）に分ける。
/// 頂点番号を7ビットに収めるため、クラスタごとに0から振り直す。複数のクラスタで使う頂点は、それぞれに入れる。
pub fn clusters(mesh: &Mesh, half: Vec3) -> Vec<Cluster> {
    let sharp = sharp_edges(mesh);
    let mat = |v: u32| mesh.mat.get(v as usize).copied().unwrap_or(BASE);
    let size = if mesh.tone.is_empty() { 8 } else { 12 };
    let mut last = 0;
    let mut out = vec![];
    let mut cur = Cluster([0; CLUSTER_BYTES]);
    let (mut verts, mut tris) = (Vec::<u32>::new(), 0);
    for t in grouped(mesh) {
        // この三角形のために、新しく加える頂点の数
        let added = t.iter().filter(|v| !verts.contains(v)).count();
        // ガラスと、裏も描くものは別に描くので、同じクラスタに混ぜない
        let own = kind(mat(t[0]));
        if tris == CLUSTER_TRIS || verts.len() + added > cluster_verts(size) || own != last && tris > 0 {
            out.push(cur);
            cur = Cluster([0; CLUSTER_BYTES]);
            verts.clear();
            tris = 0;
        }
        last = own;
        for (k, v) in t.iter().enumerate() {
            let slot = verts.iter().position(|x| x == v).unwrap_or_else(|| {
                let at = INDEX_BYTES + verts.len() * size;
                let mut q = quantize(mesh.pos[*v as usize], half);
                q[3] = mat(*v) as i16;
                cur.0[at..at + 8].copy_from_slice(bytemuck::cast_slice(&q));
                if let Some(c) = mesh.tone.get(*v as usize) {
                    cur.0[at + 8..at + 12].copy_from_slice(&c.to_le_bytes());
                }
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
                Hole { s0: 0.5, z0: 0.0, s1: 1.4, z1: 2.1, fill: 2, flip: 0 },
                Hole { s0: 2.0, z0: 0.9, s1: 4.1, z1: 2.1, fill: 1, flip: 0 },
            ]))),
            (Kind::Panel, curved(PanelBody::Curtain { u: 1.5, v: 1.4, face: 0.05, depth: 0.15, frame: 0, glass: 0 })),
            (Kind::Panel, curved(PanelBody::Rail { style: 0, grade: 0.0 })),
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
    fn all_fittings_and_railings_are_closed() {
        let mut list: Vec<Vec<f32>> = (1..=12)
            .flat_map(|fill| [0, 1, 2, 3, 4, 32 + 8, 64 + 16].map(move |flip| curved(PanelBody::Wall(vec![Hole { s0: 1.0, z0: 0.0, s1: 2.8, z1: 2.1, fill, flip }]))))
            .collect();
        list.extend((0..3).flat_map(|style| [0.0, 0.6].map(|grade| curved(PanelBody::Rail { style, grade }))));
        for p in &list {
            let m = build(Kind::Panel, p);
            let (lo, hi) = m.bounds();
            let half = half_size(p) + 1e-3;
            assert!(hi.cmple(half).all() && lo.cmpge(-half).all(), "範囲をはみ出す: {lo} {hi} {half}");
            assert_closed(&m, "建具か手すり");
        }
        let spiral = [3.0, 3.0, 5.0, 1.5, 0.1, 3.0, 15.0, 0.4, 5.5];
        assert_closed(&build(Kind::Spiral, &spiral), "らせん階段");
        assert!(build(Kind::Spiral, &spiral).volume() > 0.0);
    }

    fn assert_closed(m: &Mesh, name: &str) {
        let mut edges = std::collections::HashMap::<(u32, u32), i32>::new();
        for t in m.idx.chunks_exact(3) {
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                *edges.entry((a.min(b), a.max(b))).or_default() += if a < b { 1 } else { -1 };
            }
        }
        assert!(edges.values().all(|v| *v == 0), "{name} に隙間がある");
    }

    #[test]
    fn curved_shapes_have_expected_volume() {
        // 半円アーチ：断面積 × 図心の軌跡の長さ
        let expect = (0.16 - 0.1296) * std::f32::consts::PI * 4.0;
        assert!((build(Kind::Sweep, &arch()).volume() / expect - 1.0).abs() < 0.01);
        // 円弧の壁：開口を除いた体積。開口だけなら建具の分は入らない。
        let hole = |fill| Hole { s0: 2.0, z0: 0.9, s1: 4.0, z1: 2.1, fill, flip: 0 };
        let v = |f| build(Kind::Panel, &curved(PanelBody::Wall(vec![hole(f)]))).volume();
        let expect = (5.0 * 60f32.to_radians() * 2.8 - 2.0 * 1.2) * 0.15;
        assert!((v(0) / expect - 1.0).abs() < 0.01, "{} {expect}", v(0));
        assert!(v(1) > v(0) && v(1) < v(0) + 0.1, "窓の枠とガラスが加わる");
    }

    #[test]
    fn glass_is_kept_in_separate_clusters() {
        let p = curved(PanelBody::Curtain { u: 1.5, v: 1.4, face: 0.05, depth: 0.15, frame: 0, glass: 0 });
        let m = build(Kind::Panel, &p);
        let c = clusters(&m, half_size(&p));
        assert!(c.iter().any(Cluster::is_glass) && c.iter().any(|c| !c.is_glass()));
        for c in &c {
            for t in c.0[..INDEX_BYTES].chunks_exact(3).filter(|t| t[0] & 127 != t[1] & 127) {
                let mat = c.0[INDEX_BYTES + (t[0] & 127) as usize * 8 + 6];
                assert_eq!(is_clear(mat), c.is_glass());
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
            // 並べ替えで、三角形が増えたり減ったりしないこと
            let order = grouped(&m);
            let sorted = |mut v: Vec<&[u32]>| {
                v.sort_unstable();
                v.concat()
            };
            assert_eq!(sorted(order.clone()), sorted(m.idx.chunks_exact(3).collect()), "{k:?}");
            // 復元した全三角形が、並べ替えた三角形と同じ順で同じ位置にあること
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
            for (r, i) in restored.iter().zip(order.concat().iter()) {
                assert!((*r - Vec3::from(m.pos[*i as usize])).length() <= tol, "{k:?}");
            }
        }
    }
}
