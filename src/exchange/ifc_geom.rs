//! IFC の形状を読む。長さは mm に直す。

use crate::doc::Section;
use crate::step::{File, Ref, Row, Val};
use glam::{DAffine2, DAffine3, DMat2, DMat3, DVec2, DVec3};
use std::collections::HashMap;

/// 形を読むときの記録
#[derive(Clone, Default)]
pub struct Log {
    /// 読めなかった形と、その理由
    pub miss: Vec<String>,
    /// 隙間や重なりを直してから計算した立体の数
    pub healed: usize,
}

impl Log {
    fn push(&mut self, s: String) {
        self.miss.push(s);
    }
}

/// 押し出しの断面
#[derive(Clone)]
pub struct Profile {
    /// 寸法で表せる断面なら、その種類
    pub section: Option<Section>,
    /// 外周と穴。section があるときは、中心を原点とする。
    pub rings: Vec<Vec<DVec2>>,
    pub place: DAffine2,
}

/// 読み取った形。押し出しなら断面と長さを残し、後で壁や柱の寸法に直せるようにする。長さは mm。
#[derive(Clone)]
pub enum Geo {
    /// 断面 profile を at の xy 平面に置き、dir（長さを含む、at を掛けた後の向き）へ押し出す
    Extrude { at: DAffine3, profile: Profile, dir: DVec3 },
    Mesh(Tris),
}

/// 三角形の集まり
#[derive(Clone, Default)]
pub struct Tris {
    pub pos: Vec<DVec3>,
    pub idx: Vec<u32>,
}

/// 部材の形のうちの1つ
#[derive(Clone)]
pub struct Piece {
    pub geo: Geo,
    /// 表面の色。Reader::skins の番号
    pub color: Option<u32>,
    /// 屋根などで切り取られた形か
    pub clipped: bool,
    /// 立体どうしの引き算で切り取られた形か。壁や床の寸法には直せない。
    pub carved: bool,
}

/// IFC の形状を読む。単位の換算と、表面の色の対応を持つ。
pub struct Reader<'a> {
    pub file: &'a File,
    /// ファイルの長さ1あたりの mm
    pub unit: f64,
    /// 角度1あたりのラジアン
    pub angle: f64,
    /// ファイルにある表面の色
    pub skins: Vec<Skin>,
    colors: HashMap<Ref, u32>,
}

/// 形の元になる行、参照して置くときの変換、参照に付いた色。変換は、値をビットの並びのまま比べる。
pub type Origin = (Ref, [u64; 12], Option<u32>);

/// 表面の色（IFCSURFACESTYLE）
#[derive(Clone, Debug, PartialEq)]
pub struct Skin {
    pub name: String,
    /// sRGB の 0〜1
    pub rgb: [f64; 3],
    /// 透明度（0 で不透明）
    pub clear: f64,
}

/// 原点 o、z 軸の向き z、x 軸のおおよその向き x から、直交する座標系を作る
fn affine(o: DVec3, z: DVec3, x: DVec3) -> DAffine3 {
    let z = z.try_normalize().unwrap_or(DVec3::Z);
    let x = (x - z * x.dot(z)).try_normalize().unwrap_or_else(|| z.any_orthonormal_vector());
    DAffine3::from_mat3_translation(DMat3::from_cols(x, z.cross(x), z), o)
}

/// 多角形の法線（Newell の方法）。長さは面積の2倍。頂点が1つの平面から少し外れていても求められる。
pub fn newell(p: &[DVec3]) -> DVec3 {
    (0..p.len()).map(|i| p[i].cross(p[(i + 1) % p.len()])).sum()
}

impl Tris {
    /// 平らな多角形（外周と穴）を加える
    fn face(&mut self, rings: &[Vec<DVec3>]) {
        let Some(outer) = rings.first().filter(|r| r.len() >= 3) else { return };
        let n = newell(outer).normalize_or_zero();
        if n == DVec3::ZERO {
            return;
        }
        // 面の上の2つの軸 u, v で平面の座標に直し、穴を除いた範囲を三角形に分ける
        let u = n.any_orthonormal_vector();
        let v = n.cross(u);
        let base = self.pos.len() as u32;
        let flat: Vec<f64> = rings.iter().flatten().flat_map(|p| [p.dot(u), p.dot(v)]).collect();
        let mut starts = vec![];
        let mut k = outer.len();
        for r in &rings[1..] {
            starts.push(k);
            k += r.len();
        }
        let tris = if rings.len() == 1 && outer.len() == 3 { vec![0, 1, 2] } else { earcutr::earcut(&flat, &starts, 2).unwrap_or_default() };
        self.pos.extend(rings.iter().flatten());
        // 三角形の回る向きを、外周とそろえる
        for t in tris.chunks_exact(3) {
            let p = |i: usize| DVec2::new(flat[i * 2], flat[i * 2 + 1]);
            let ccw = (p(t[1]) - p(t[0])).perp_dot(p(t[2]) - p(t[0])) >= 0.0;
            let (b, c) = if ccw { (t[1], t[2]) } else { (t[2], t[1]) };
            self.idx.extend([t[0], b, c].map(|i| base + i as u32));
        }
    }

    /// 体積。原点と各三角形が作る四面体の、符号付きの体積を足す。面がすべて裏返っていれば負になる。
    pub fn volume(&self) -> f64 {
        let p = |i: u32| self.pos[i as usize];
        self.idx.chunks_exact(3).map(|t| p(t[0]).dot(p(t[1]).cross(p(t[2])))).sum::<f64>() / 6.0
    }

    /// 平面 (点 o、向き n) の n 側を切り落とし、切り口をふさぐ
    pub fn clip(&self, o: DVec3, n: DVec3) -> Tris {
        let mut out = Tris::default();
        let side = |p: DVec3| (p - o).dot(n);
        let mut cut: Vec<(DVec3, DVec3)> = vec![];
        // 三角形を1つずつ切る。残る側の頂点と、平面をまたぐ辺の交点を順に並べると、残る多角形になる。
        for t in self.idx.chunks_exact(3) {
            let p = [t[0], t[1], t[2]].map(|i| self.pos[i as usize]);
            let d = p.map(side);
            let mut ring = vec![];
            let mut edge = vec![];
            for i in 0..3 {
                let j = (i + 1) % 3;
                let keep = |v: f64| v <= 1e-6;
                if keep(d[i]) {
                    ring.push(p[i]);
                }
                if keep(d[i]) != keep(d[j]) {
                    let q = p[i].lerp(p[j], d[i] / (d[i] - d[j]));
                    ring.push(q);
                    edge.push((q, keep(d[i])));
                }
            }
            if ring.len() >= 3 {
                let base = out.pos.len() as u32;
                out.pos.extend(&ring);
                (1..ring.len() as u32 - 1).for_each(|i| out.idx.extend([base, base + i, base + i + 1]));
            }
            if let [a, b] = edge[..] {
                // 切り口の輪郭は、残した三角形の辺と逆向きにたどる
                cut.push(if a.1 { (b.0, a.0) } else { (a.0, b.0) });
            }
        }
        // 切り口の線分を、端の点が同じものどうしでつなぎ、閉じた輪郭にする
        let key = |p: DVec3| (p * 100.0).round().as_i64vec3();
        let mut next: HashMap<glam::I64Vec3, Vec<DVec3>> = HashMap::new();
        for (a, b) in cut.iter().filter(|(a, b)| key(*a) != key(*b)) {
            next.entry(key(*a)).or_default().push(*b);
        }
        let mut rings: Vec<Vec<DVec3>> = vec![];
        let mut starts: Vec<_> = next.keys().copied().collect();
        starts.sort_by_key(|k| k.to_array());
        for s in starts {
            while let Some(mut p) = next.get_mut(&s).and_then(Vec::pop) {
                let mut ring = vec![p];
                while key(p) != s {
                    let Some(q) = next.get_mut(&key(p)).and_then(Vec::pop) else { break };
                    ring.push(q);
                    p = q;
                }
                if ring.len() >= 3 {
                    rings.push(ring);
                }
            }
        }
        // 外周（切り口の向きと同じ回り方）ごとに、その内側の穴を合わせる
        let (outer, inner): (Vec<_>, Vec<_>) = rings.into_iter().partition(|r| newell(r).dot(n) > 0.0);
        let u = n.any_orthonormal_vector();
        let flat = |p: DVec3| -> [f64; 2] { [p.dot(u), p.dot(n.cross(u))] };
        for o in outer {
            let ring: Vec<[f64; 2]> = o.iter().map(|p| flat(*p)).collect();
            let mut all = vec![o];
            all.extend(inner.iter().filter(|h| crate::region::inside(flat(h[0]).into(), &ring)).cloned());
            out.face(&all);
        }
        out
    }

    /// m で動かした三角形
    fn moved(&self, m: &DAffine3) -> Tris {
        let mut idx = self.idx.clone();
        // 鏡映では面が裏返るので、頂点の順を入れ替えて表に戻す
        if m.matrix3.determinant() < 0.0 {
            idx.chunks_exact_mut(3).for_each(|t| t.swap(1, 2));
        }
        Tris { pos: self.pos.iter().map(|p| m.transform_point3(*p)).collect(), idx }
    }
}

impl Geo {
    pub fn moved(&self, m: &DAffine3) -> Geo {
        match self {
            Geo::Extrude { at, profile, dir } => Geo::Extrude { at: *m * *at, profile: profile.clone(), dir: m.transform_vector3(*dir) },
            Geo::Mesh(t) => Geo::Mesh(t.moved(m)),
        }
    }

    pub fn volume(&self) -> f64 {
        self.tris().volume()
    }

    /// 三角形の集まりに直す。押し出しでは、両端の面と側面を作る。
    pub fn tris(&self) -> Tris {
        let Geo::Extrude { at, profile, dir } = self else {
            let Geo::Mesh(t) = self else { unreachable!() };
            return t.clone();
        };
        let mut out = Tris::default();
        let base: Vec<Vec<DVec3>> = profile
            .rings
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let mut r: Vec<DVec2> = r.iter().map(|p| profile.place.transform_point2(*p)).collect();
                if (crate::roof::area(&r) > 0.0) != (i == 0) {
                    r.reverse();
                }
                r.iter().map(|p| at.transform_point3(p.extend(0.0))).collect()
            })
            .collect();
        let top: Vec<Vec<DVec3>> = base.iter().map(|r| r.iter().map(|p| *p + *dir).collect()).collect();
        let under: Vec<Vec<DVec3>> = base.iter().map(|r| r.iter().rev().copied().collect()).collect();
        out.face(&under);
        out.face(&top);
        for (a, b) in base.iter().zip(&top) {
            for i in 0..a.len() {
                let j = (i + 1) % a.len();
                out.face(&[vec![a[i], a[j], b[j], b[i]]]);
            }
        }
        // 断面の向きと押し出しの向きが逆なら、裏返っている
        if out.volume() < 0.0 {
            out.idx.chunks_exact_mut(3).for_each(|t| t.swap(1, 2));
        }
        out
    }
}

impl Piece {
    /// tools を引く。keep なら、tools と重なる部分だけを残す。計算できなければ、理由を miss に加えて元の形のままにする。
    pub fn cut(&mut self, tools: &[Tris], keep: bool, miss: &mut Log) -> bool {
        let whole = self.geo.tris();
        match crate::carve::cut(&whole, tools, keep) {
            Ok(c) => {
                miss.healed += c.healed;
                if let Some(t) = c.tris {
                    self.geo = Geo::Mesh(t);
                    self.carved = true;
                }
                true
            }
            Err(e) => {
                miss.push(format!("立体どうしの引き算（{e}）"));
                false
            }
        }
    }
}

fn rect(w: f64, h: f64) -> Vec<DVec2> {
    let (w, h) = (w / 2.0, h / 2.0);
    vec![DVec2::new(-w, -h), DVec2::new(w, -h), DVec2::new(w, h), DVec2::new(-w, h)]
}

fn circle(r: f64) -> Vec<DVec2> {
    (0..32).map(|i| DVec2::from_angle(i as f64 / 32.0 * std::f64::consts::TAU) * r).collect()
}

fn poly(v: &[[f64; 2]]) -> Vec<DVec2> {
    v.iter().map(|p| DVec2::from(*p)).collect()
}

/// 入れ子の深さの上限。参照が循環した壊れたファイルで止まらなくなるのを防ぐ。
const DEEP: usize = 24;

impl<'a> Reader<'a> {
    /// 長さと角度の単位、形に付いた色を先に読んでおく
    pub fn new(file: &'a File) -> Self {
        let mut r = Reader { file, unit: 1.0, angle: 1.0, skins: vec![], colors: HashMap::new() };
        let mut known: HashMap<Ref, u32> = HashMap::new();
        for id in file.of("IFCPROJECT") {
            let units = file.row(*id).and_then(|p| file.row(p.link(8)?)).map(|u| u.at(0).links()).unwrap_or_default();
            for u in units.into_iter().filter_map(|u| file.row(u)) {
                let (kind, k) = (u.text(1).unwrap_or("").to_owned(), r.unit_size(&u, 0));
                match kind.as_str() {
                    "LENGTHUNIT" => r.unit = k * 1000.0,
                    "PLANEANGLEUNIT" => r.angle = k,
                    _ => {}
                }
            }
        }
        for id in file.of("IFCSTYLEDITEM") {
            let Some(s) = file.row(*id) else { continue };
            // 1つの要素だけを、かっこなしで書くファイルもある
            let list = s.link(1).map_or_else(|| s.at(1).links(), |l| vec![l]);
            let c = r.style(&list, 0, &mut known);
            if let (Some(item), Some(c)) = (s.link(0), c) {
                r.colors.insert(item, c);
            }
            // 材料に付いた色は、色の行の番号から引く
            if let Some(c) = c {
                r.colors.insert(*id, c);
            }
        }
        r
    }

    /// 単位の大きさ（m またはラジアン）
    fn unit_size(&self, u: &Row, depth: usize) -> f64 {
        if u.name == "IFCSIUNIT" {
            let k = ["MICRO", "MILLI", "CENTI", "DECI", "KILO"].iter().position(|p| u.text(2) == Some(p));
            return k.map_or(1.0, |k| [1e-6, 1e-3, 1e-2, 0.1, 1e3][k]);
        }
        // 換算で決まる単位（フィートや度など）
        let m = u.link(3).and_then(|m| self.file.row(m));
        let base = m.as_ref().and_then(|m| self.file.row(m.link(1)?)).filter(|_| depth < 4).map_or(1.0, |b| self.unit_size(&b, depth + 1));
        m.and_then(|m| m.num(0)).unwrap_or(1.0) * base
    }

    /// 見た目の指定から、面の色を探す。known は、読み終えた IFCSURFACESTYLE の番号。
    fn style(&mut self, list: &[Ref], depth: usize, known: &mut HashMap<Ref, u32>) -> Option<u32> {
        for id in list {
            if let Some(k) = known.get(id) {
                return Some(*k);
            }
            let Some(s) = self.file.row(*id) else { continue };
            let found = match s.name.as_str() {
                "IFCPRESENTATIONSTYLEASSIGNMENT" if depth < 4 => self.style(&s.at(0).links(), depth + 1, known),
                "IFCSURFACESTYLE" => s.at(2).links().into_iter().filter_map(|i| self.file.row(i)).find(|r| r.name == "IFCSURFACESTYLERENDERING" || r.name == "IFCSURFACESTYLESHADING").and_then(|r| {
                    let c = self.file.row(r.link(0)?)?;
                    let skin = Skin { name: s.text(0).unwrap_or("").to_owned(), rgb: [c.num(1)?, c.num(2)?, c.num(3)?], clear: r.num(1).unwrap_or(0.0) };
                    let k = self.skins.iter().position(|o| *o == skin).unwrap_or_else(|| {
                        self.skins.push(skin);
                        self.skins.len() - 1
                    }) as u32;
                    known.insert(*id, k);
                    Some(k)
                }),
                _ => None,
            };
            if found.is_some() {
                return found;
            }
        }
        None
    }

    /// 材料（IFCMATERIAL）に付いた色。Archicad などは、形ではなく材料に色を付ける。
    pub fn material_skins(&self) -> HashMap<Ref, u32> {
        let rows = self.file.of("IFCMATERIALDEFINITIONREPRESENTATION").iter().filter_map(|i| self.file.row(*i));
        rows.filter_map(|m| {
            let items = m.at(2).links().into_iter().filter_map(|r| self.file.row(r)).flat_map(|r| r.at(3).links()).collect::<Vec<_>>();
            Some((m.link(3)?, *items.iter().find_map(|i| self.colors.get(i))?))
        })
        .collect()
    }

    fn point(&self, id: Ref) -> Option<DVec3> {
        let v = self.file.row(id)?.at(0).nums();
        Some(DVec3::new(*v.first()?, *v.get(1)?, v.get(2).copied().unwrap_or(0.0)) * self.unit)
    }

    fn direction(&self, id: Option<Ref>) -> Option<DVec3> {
        let v = self.file.row(id?)?.at(0).nums();
        Some(DVec3::new(*v.first()?, *v.get(1)?, v.get(2).copied().unwrap_or(0.0)))
    }

    /// 座標軸の行（IFCAXIS2PLACEMENT2D／3D）を、その座標から外側の座標への変換にする。省略された軸は標準の向きとみなす。
    pub fn axes(&self, id: Option<Ref>) -> DAffine3 {
        let Some(r) = id.and_then(|i| self.file.row(i)) else { return DAffine3::IDENTITY };
        let o = r.link(0).and_then(|p| self.point(p)).unwrap_or(DVec3::ZERO);
        if r.name == "IFCAXIS2PLACEMENT2D" {
            let x = self.direction(r.link(1)).unwrap_or(DVec3::X);
            return affine(o, DVec3::Z, x);
        }
        affine(o, self.direction(r.link(1)).unwrap_or(DVec3::Z), self.direction(r.link(2)).unwrap_or(DVec3::X))
    }

    /// axes の、平面での変換
    fn axes2(&self, id: Option<Ref>) -> DAffine2 {
        let m = self.axes(id);
        DAffine2::from_cols(m.x_axis.truncate(), m.y_axis.truncate(), m.translation.truncate())
    }

    /// 部材の配置（建物全体の座標）
    pub fn placement(&self, id: Option<Ref>) -> DAffine3 {
        let mut m = DAffine3::IDENTITY;
        let mut next = id;
        // 配置は親からの位置で書かれているので、親をたどりながら、その変換を左から掛けていく
        for _ in 0..DEEP {
            let Some(r) = next.and_then(|i| self.file.row(i)) else { break };
            if r.name != "IFCLOCALPLACEMENT" {
                break;
            }
            m = self.axes(r.link(1)) * m;
            next = r.link(0);
        }
        m
    }

    /// 拡大や鏡映を含む変換
    fn operator(&self, r: &Row) -> DAffine3 {
        let o = r.link(2).and_then(|p| self.point(p)).unwrap_or(DVec3::ZERO);
        let k = r.num(3).unwrap_or(1.0);
        let x = self.direction(r.link(0)).unwrap_or(DVec3::X).normalize_or(DVec3::X);
        if r.name.contains("2D") {
            let y = self.direction(r.link(1)).unwrap_or(DVec3::new(-x.y, x.x, 0.0)).normalize_or(DVec3::Y);
            let k2 = r.num(4).unwrap_or(k);
            return DAffine3::from_mat3_translation(DMat3::from_cols(x * k, y * k2, DVec3::Z), o);
        }
        let z = self.direction(r.link(4)).unwrap_or(DVec3::Z).normalize_or(DVec3::Z);
        let x = (x - z * x.dot(z)).normalize_or(z.any_orthonormal_vector());
        let mut y = z.cross(x);
        if self.direction(r.link(1)).is_some_and(|d| d.dot(y) < 0.0) {
            y = -y;
        }
        let (k2, k3) = (r.num(5).unwrap_or(k), r.num(6).unwrap_or(k));
        DAffine3::from_mat3_translation(DMat3::from_cols(x * k, y * k2, z * k3), o)
    }

    /// 曲線を折れ線にする
    pub fn curve(&self, id: Ref, depth: usize) -> Vec<DVec3> {
        let Some(r) = self.file.row(id).filter(|_| depth < DEEP) else { return vec![] };
        match r.name.as_str() {
            "IFCPOLYLINE" => r.at(0).links().into_iter().filter_map(|p| self.point(p)).collect(),
            "IFCINDEXEDPOLYCURVE" => {
                let p = r.link(0).map_or(vec![], |l| self.points(l));
                let at = |i: f64| p.get(i as usize - 1).copied();
                if r.at(1).list().is_empty() {
                    return p;
                }
                let mut out: Vec<DVec3> = vec![];
                for s in r.at(1).list() {
                    let Val::Typed(kind, v) = s else { continue };
                    let i = v.first().map(Val::nums).unwrap_or_default();
                    let q: Vec<DVec3> = i.iter().filter(|i| **i >= 1.0).filter_map(|i| at(*i)).collect();
                    let q = match (kind.as_str(), &q[..]) {
                        ("IFCARCINDEX", [a, m, b]) => arc3(*a, *m, *b),
                        _ => q,
                    };
                    out.extend(q.into_iter().skip(if out.is_empty() { 0 } else { 1 }));
                }
                out
            }
            // つないだ曲線。印が F の曲線は、逆向きにたどる。
            "IFCCOMPOSITECURVE" | "IFC2DCOMPOSITECURVE" => {
                let mut out: Vec<DVec3> = vec![];
                for s in r.at(0).links().into_iter().filter_map(|s| self.file.row(s)) {
                    let Some(c) = s.link(2) else { continue };
                    let mut p = self.curve(c, depth + 1);
                    if s.text(1) == Some("F") {
                        p.reverse();
                    }
                    let skip = out.last().zip(p.first()).is_some_and(|(a, b)| a.distance(*b) < 1.0) as usize;
                    out.extend(p.into_iter().skip(skip));
                }
                out
            }
            "IFCCIRCLE" => self.round(&r, 0.0, std::f64::consts::TAU),
            "IFCELLIPSE" => self.round(&r, 0.0, std::f64::consts::TAU),
            // 曲線の一部。両端は、点か、曲線の上の位置を表す数で書かれている。
            "IFCTRIMMEDCURVE" => {
                let Some(b) = r.link(0).and_then(|b| self.file.row(b)) else { return vec![] };
                let sense = r.text(3) != Some("F");
                let point = |v: &Val| v.list().iter().find_map(|t| self.point(t.link()?));
                let param = |v: &Val| v.list().iter().find_map(|t| if let Val::Ref(_) = t { None } else { t.num() });
                if b.name == "IFCLINE" {
                    let o = b.link(0).and_then(|p| self.point(p)).unwrap_or_default();
                    let v = b.link(1).and_then(|v| self.file.row(v));
                    let d = v.as_ref().and_then(|v| self.direction(v.link(0))).unwrap_or(DVec3::X).normalize_or(DVec3::X);
                    let k = v.and_then(|v| v.num(1)).unwrap_or(1.0) * self.unit;
                    let end = |v: &Val| point(v).unwrap_or_else(|| o + d * k * param(v).unwrap_or(0.0));
                    return vec![end(r.at(1)), end(r.at(2))];
                }
                let m = self.axes(b.link(0));
                let (ra, rb) = self.radii(&b);
                let turn = |v: &Val| {
                    param(v).map(|p| p * self.angle).or_else(|| {
                        let q = m.inverse().transform_point3(point(v)?);
                        Some((q.y / rb).atan2(q.x / ra))
                    })
                };
                let (Some(a), Some(mut b1)) = (turn(r.at(1)), turn(r.at(2))) else { return vec![] };
                let full = std::f64::consts::TAU;
                // a から1周以内になるように、同じ向きの角度に直す
                let gap = if sense { (b1 - a).rem_euclid(full) } else { (a - b1).rem_euclid(full) };
                let gap = if gap <= 1e-9 { full } else { gap };
                b1 = if sense { a + gap } else { a - gap };
                self.round(&b, a, b1)
            }
            _ => vec![],
        }
    }

    /// 円か楕円の、x 軸と y 軸の向きの半径
    fn radii(&self, c: &Row) -> (f64, f64) {
        let a = c.num(1).unwrap_or(1.0) * self.unit;
        (a, if c.name == "IFCELLIPSE" { c.num(2).unwrap_or(1.0) * self.unit } else { a })
    }

    /// 円か楕円の、角度 a から b までの折れ線。約7.5度ごとに分ける。
    fn round(&self, c: &Row, a: f64, b: f64) -> Vec<DVec3> {
        let (m, (ra, rb)) = (self.axes(c.link(0)), self.radii(c));
        let n = ((b - a).abs() / 7.5f64.to_radians()).ceil().clamp(2.0, 96.0) as usize;
        (0..=n).map(|i| {
            let (s, k) = (a + (b - a) * i as f64 / n as f64).sin_cos();
            m.transform_point3(DVec3::new(ra * k, rb * s, 0.0))
        }).collect()
    }

    /// 点の一覧の行（IFCCARTESIANPOINTLIST）
    fn points(&self, id: Ref) -> Vec<DVec3> {
        let Some(r) = self.file.row(id) else { return vec![] };
        r.at(0).list().iter().map(|p| {
            let v = p.nums();
            let k = |i: usize| v.get(i).copied().unwrap_or(0.0);
            DVec3::new(k(0), k(1), k(2)) * self.unit
        }).collect()
    }

    /// 曲線を輪郭にする。重なった点と、始点に戻る最後の点を除く。
    fn ring(&self, id: Ref) -> Vec<DVec2> {
        let mut p: Vec<DVec2> = self.curve(id, 0).iter().map(|p| p.truncate()).collect();
        p.dedup_by(|a, b| a.distance(*b) < 0.01);
        while p.len() > 1 && p[0].distance(p[p.len() - 1]) < 0.01 {
            p.pop();
        }
        p
    }

    /// 断面を読む。depth は、ほかの断面を参照する深さ。
    fn profiles(&self, id: Ref, depth: usize) -> Vec<Profile> {
        let Some(r) = self.file.row(id).filter(|_| depth < 6) else { return vec![] };
        // 番号は、IFC の仕様での属性の並び（0 から数える）。2 が位置、3 から後ろは断面の種類ごとの寸法。
        let n = |i: usize| r.num(i).unwrap_or(0.0) * self.unit;
        let place = || self.axes2(r.link(2));
        let (section, rings, place) = match r.name.as_str() {
            "IFCRECTANGLEPROFILEDEF" | "IFCROUNDEDRECTANGLEPROFILEDEF" => (Some(Section::Rect { b: n(3), h: n(4) }), vec![rect(n(3), n(4))], place()),
            "IFCRECTANGLEHOLLOWPROFILEDEF" => {
                let (b, h, t) = (n(3), n(4), n(5));
                (Some(Section::Tube { b, h, t }), vec![rect(b, h), rect(b - 2.0 * t, h - 2.0 * t)], place())
            }
            "IFCCIRCLEPROFILEDEF" => (Some(Section::Round { d: n(3) * 2.0, t: 0.0 }), vec![circle(n(3))], place()),
            "IFCCIRCLEHOLLOWPROFILEDEF" => (Some(Section::Round { d: n(3) * 2.0, t: n(4) }), vec![circle(n(3)), circle(n(3) - n(4))], place()),
            "IFCLSHAPEPROFILEDEF" | "IFCUSHAPEPROFILEDEF" | "IFCCSHAPEPROFILEDEF" | "IFCTSHAPEPROFILEDEF" => {
                let (h, b) = (n(3), if r.num(4).is_some() { n(4) } else { n(3) });
                let s = match r.name.as_str() {
                    "IFCLSHAPEPROFILEDEF" => Section::Angle { h, b, t: n(5) },
                    "IFCUSHAPEPROFILEDEF" => Section::Channel { h, b, tw: n(5), tf: n(6) },
                    "IFCCSHAPEPROFILEDEF" => Section::Lip { h, b, t: n(5), c: n(6) },
                    _ => Section::Tee { h, b, tw: n(5), tf: n(6) },
                };
                let rings = crate::joint::section_rings(&s, b, h).iter().map(|r| poly(&r.iter().map(|p| [p[0] as f64 * 1000.0, p[1] as f64 * 1000.0]).collect::<Vec<_>>())).collect();
                (Some(s), rings, place())
            }
            "IFCISHAPEPROFILEDEF" => {
                let (b, h, tw, tf) = (n(3), n(4), n(5), n(6));
                let (w, k, t, f) = (b / 2.0, h / 2.0, tw / 2.0, h / 2.0 - tf);
                let ring = poly(&[[-w, -k], [w, -k], [w, -f], [t, -f], [t, f], [w, f], [w, k], [-w, k], [-w, f], [-t, f], [-t, -f], [-w, -f]]);
                (Some(Section::H { h, b, tw, tf }), vec![ring], place())
            }
            "IFCASYMMETRICISHAPEPROFILEDEF" => {
                let (b1, h, tw, tf, b2) = (n(3) / 2.0, n(4) / 2.0, n(5) / 2.0, n(6), n(8) / 2.0);
                let tf2 = r.num(9).map_or(tf, |v| v * self.unit);
                let ring = poly(&[[-b1, -h], [b1, -h], [b1, tf - h], [tw, tf - h], [tw, h - tf2], [b2, h - tf2], [b2, h], [-b2, h], [-b2, h - tf2], [-tw, h - tf2], [-tw, tf - h], [-b1, tf - h]]);
                (None, vec![ring], place())
            }
            "IFCZSHAPEPROFILEDEF" => {
                let (h, b, tw, tf) = (n(3) / 2.0, n(4), n(5) / 2.0, n(6));
                (None, vec![poly(&[[-tw, -h], [b - tw, -h], [b - tw, tf - h], [tw, tf - h], [tw, h], [tw - b, h], [tw - b, h - tf], [-tw, h - tf]])], place())
            }
            "IFCARBITRARYCLOSEDPROFILEDEF" | "IFCARBITRARYPROFILEDEFWITHVOIDS" => {
                let mut rings: Vec<Vec<DVec2>> = r.link(2).map(|c| self.ring(c)).into_iter().collect();
                rings.extend(r.at(3).links().into_iter().map(|c| self.ring(c)).filter(|r| r.len() >= 3));
                (None, rings, DAffine2::IDENTITY)
            }
            "IFCDERIVEDPROFILEDEF" | "IFCMIRROREDPROFILEDEF" => {
                let m = r.link(3).and_then(|o| self.file.row(o)).map_or(DAffine2::from_mat2(DMat2::from_diagonal(DVec2::new(-1.0, 1.0))), |o| {
                    let m = self.operator(&o);
                    DAffine2::from_cols(m.x_axis.truncate(), m.y_axis.truncate(), m.translation.truncate())
                });
                let mut list = r.link(2).map_or(vec![], |p| self.profiles(p, depth + 1));
                for p in &mut list {
                    p.place = m * p.place;
                    if (m.matrix2.x_axis.length() - 1.0).abs() > 1e-6 {
                        p.section = None;
                    }
                }
                return list;
            }
            "IFCCOMPOSITEPROFILEDEF" => return r.at(2).links().into_iter().flat_map(|p| self.profiles(p, depth + 1)).collect(),
            _ => return vec![],
        };
        if rings.first().is_none_or(|r| r.len() < 3 || crate::roof::area(r).abs() < 0.01) {
            return vec![];
        }
        vec![Profile { section: section.filter(Section::valid), rings, place }]
    }

    /// 部材の形のうち、body を表す部分の行
    fn items(&self, shape: Ref) -> Vec<Ref> {
        let Some(s) = self.file.row(shape) else { return vec![] };
        let reps: Vec<Row> = s.at(2).links().into_iter().filter_map(|r| self.file.row(r)).collect();
        let named = |n: &[&str]| reps.iter().find(|r| r.text(1).is_some_and(|t| n.contains(&t)));
        let rep = named(&["Body", "Body-Fallback", "Facetation"]).or_else(|| {
            reps.iter().find(|r| !r.text(1).is_some_and(|t| ["Axis", "Box", "FootPrint", "Annotation", "Plan", "Clearance", "Profile", "CoG"].contains(&t)))
        });
        rep.map_or(vec![], |r| r.at(3).links())
    }

    /// 部材の形。body を表す部分だけを、部材の配置を掛ける前の座標で返す。
    pub fn body(&self, shape: Ref, miss: &mut Log) -> Vec<Piece> {
        self.items(shape).into_iter().flat_map(|i| self.item(i, 0, miss)).collect()
    }

    /// 部材の形の元。これが等しい部材どうしは、body も等しい。三角形を作らずに調べられる。
    pub fn origin(&self, shape: Ref) -> Vec<Origin> {
        self.items(shape).into_iter().map(|i| {
            let r = self.file.row(i).filter(|r| r.name == "IFCMAPPEDITEM");
            let Some((r, map)) = r.and_then(|r| { let m = r.link(0)?; Some((r, m)) }) else { return (i, [0; 12], None) };
            let to = r.link(1).and_then(|t| self.file.row(t)).map_or(DAffine3::IDENTITY, |t| self.operator(&t));
            (map, to.to_cols_array().map(f64::to_bits), self.colors.get(&i).copied())
        }).collect()
    }

    /// 形状1つを読む。立体の足し引きや、置いた図形は、中身をたどる。読めないものは miss に記録する。
    fn item(&self, id: Ref, depth: usize, miss: &mut Log) -> Vec<Piece> {
        let Some(r) = self.file.row(id).filter(|_| depth < DEEP) else { return vec![] };
        let color = self.colors.get(&id).copied();
        let mesh = |t: Tris| vec![Piece { geo: Geo::Mesh(t), color, clipped: false, carved: false }];
        // 属性の番号は、IFC の仕様での並び（0 から数える）。例えば押し出しは、0 断面、1 位置、2 向き、3 長さ。
        let mut out = match r.name.as_str() {
            "IFCEXTRUDEDAREASOLID" | "IFCEXTRUDEDAREASOLIDTAPERED" => {
                let at = self.axes(r.link(1));
                let dir = at.transform_vector3(self.direction(r.link(2)).unwrap_or(DVec3::Z).normalize_or(DVec3::Z)) * r.num(3).unwrap_or(0.0) * self.unit;
                let list = r.link(0).map_or(vec![], |p| self.profiles(p, 0));
                if list.is_empty() || dir.length() < 0.01 {
                    miss.push(r.link(0).and_then(|p| self.file.row(p)).map_or(r.name.clone(), |p| p.name));
                    return vec![];
                }
                list.into_iter().map(|profile| Piece { geo: Geo::Extrude { at, profile, dir }, color, clipped: false, carved: false }).collect()
            }
            // 断面を、軸の周りに回した立体
            "IFCREVOLVEDAREASOLID" => {
                let at = self.axes(r.link(1));
                let axis = r.link(2).and_then(|a| self.file.row(a));
                let o = axis.as_ref().and_then(|a| self.point(a.link(0)?)).unwrap_or_default();
                let d = axis.and_then(|a| self.direction(a.link(1))).unwrap_or(DVec3::Z).normalize_or(DVec3::Z);
                let turn = r.num(3).unwrap_or(0.0) * self.angle;
                r.link(0).map_or(vec![], |p| self.profiles(p, 0)).iter().flat_map(|p| mesh(revolve(p, o, d, turn).moved(&at))).collect()
            }
            // 平らな面を1枚ずつ並べた立体
            "IFCFACETEDBREP" | "IFCFACETEDBREPWITHVOIDS" => r.link(0).map_or(vec![], |s| mesh(self.shell(&[s]))),
            "IFCSHELLBASEDSURFACEMODEL" | "IFCFACEBASEDSURFACEMODEL" => mesh(self.shell(&r.at(0).links())),
            "IFCCLOSEDSHELL" | "IFCOPENSHELL" | "IFCCONNECTEDFACESET" => mesh(self.shell(&[id])),
            // 三角形の集まり。頂点の番号は 1 から始まる。map があれば、それを通して別の番号に読み替える。
            "IFCTRIANGULATEDFACESET" | "IFCTRIANGULATEDIRREGULARNETWORK" => mesh(self.triangles(&r)),
            // 多角形の面の集まり。穴のある面も含む。
            "IFCPOLYGONALFACESET" => {
                let pos = r.link(0).map_or(vec![], |p| self.points(p));
                let mut t = Tris::default();
                for f in r.at(2).links().into_iter().filter_map(|f| self.file.row(f)) {
                    let ring = |v: &Val| -> Vec<DVec3> { v.nums().iter().filter(|i| **i >= 1.0).filter_map(|i| pos.get(*i as usize - 1).copied()).collect() };
                    let mut rings = vec![ring(f.at(0))];
                    rings.extend(f.at(1).list().iter().map(ring));
                    t.face(&rings);
                }
                mesh(t)
            }
            // 別の所に1度だけ書かれた形を、位置や大きさを変えて置いたもの
            "IFCMAPPEDITEM" => {
                let Some(map) = r.link(0).and_then(|m| self.file.row(m)) else { return vec![] };
                let to = r.link(1).and_then(|t| self.file.row(t)).map_or(DAffine3::IDENTITY, |t| self.operator(&t));
                let m = to * self.axes(map.link(0));
                let items = map.link(1).and_then(|r| self.file.row(r)).map_or(vec![], |r| r.at(3).links());
                items.into_iter().flat_map(|i| self.item(i, depth + 1, miss)).map(|p| Piece { geo: p.geo.moved(&m), ..p }).collect()
            }
            // 立体どうしの足し引き。相手が HALFSPACE（平面の片側全体）なら、平面で切る計算で済ませる。
            "IFCBOOLEANCLIPPINGRESULT" | "IFCBOOLEANRESULT" => self.boolean(&r, depth, miss),
            "IFCCSGSOLID" => r.link(0).map_or(vec![], |t| self.item(t, depth + 1, miss)),
            "IFCBLOCK" | "IFCRIGHTCIRCULARCYLINDER" => {
                let n = |i: usize| r.num(i).unwrap_or(0.0) * self.unit;
                // 直方体は角を、円柱は底の中心を原点とする
                let (section, ring, place, h) = if r.name == "IFCBLOCK" {
                    (Section::Rect { b: n(1), h: n(2) }, rect(n(1), n(2)), DVec2::new(n(1), n(2)) / 2.0, n(3))
                } else {
                    (Section::Round { d: n(2) * 2.0, t: 0.0 }, circle(n(2)), DVec2::ZERO, n(1))
                };
                if !section.valid() || h < 0.01 {
                    return vec![];
                }
                let at = self.axes(r.link(0));
                let profile = Profile { section: Some(section), rings: vec![ring], place: DAffine2::from_translation(place) };
                vec![Piece { geo: Geo::Extrude { at, profile, dir: at.transform_vector3(DVec3::Z) * h }, color, clipped: false, carved: false }]
            }
            // 線に沿って円を動かした立体（鉄筋や管）。折れ線の区間ごとに円柱を置く。
            "IFCSWEPTDISKSOLID" => mesh(self.pipe(&r)),
            // 立体ではなく、範囲や線を表すもの
            "IFCBOUNDINGBOX" | "IFCGEOMETRICCURVESET" | "IFCGEOMETRICSET" | "IFCPOLYLINE" => vec![],
            other => {
                miss.push(other.into());
                vec![]
            }
        };
        if color.is_some() {
            out.iter_mut().for_each(|p| p.color = p.color.or(color));
        }
        out.retain(|p| !matches!(&p.geo, Geo::Mesh(t) if t.idx.is_empty()));
        out
    }

    /// 三角形の集まりを読む。番号が範囲の外にある三角形は、除いて続ける。
    fn triangles(&self, r: &Row) -> Tris {
        let pos = r.link(0).map_or(vec![], |p| self.points(p));
        let map = r.at(4).nums();
        let fix = |v: f64| if map.is_empty() { v } else { map.get(v as usize - 1).copied().unwrap_or(1.0) };
        let n = pos.len() as f64;
        let tri = r.at(3).list().iter().map(Val::nums).filter(|t| t.len() == 3 && t.iter().all(|v| *v >= 1.0));
        let idx = tri.filter(|t| t.iter().all(|v| fix(*v) >= 1.0 && fix(*v) <= n)).flat_map(|t| t.into_iter().map(|v| fix(v) as u32 - 1).collect::<Vec<_>>()).collect();
        Tris { pos, idx }
    }

    /// 立体どうしの足し引き。窓や扉の穴、屋根の勾配で切った壁などが、この計算を通って画面の形になる。
    /// op は UNION（足す）、DIFFERENCE（引く）、INTERSECTION（重なりだけを残す）のどれか。
    fn boolean(&self, r: &Row, depth: usize, miss: &mut Log) -> Vec<Piece> {
        let mut list = r.link(1).map_or(vec![], |a| self.item(a, depth + 1, miss));
        let (Some(op), Some(id)) = (r.text(0), r.link(2)) else { return list };
        let Some(h) = self.file.row(id) else { return list };
        if op == "UNION" {
            list.extend(self.item(id, depth + 1, miss));
        } else if h.name.contains("HALFSPACE") {
            if let Some(s) = h.link(0).and_then(|s| self.file.row(s)) {
                self.halve(&mut list, &h, self.axes(s.link(0)), op == "INTERSECTION", miss);
            }
        } else {
            // 引く側は深さを余分に増やして早く上限に達するようにし、参照が循環したファイルで呼び出しが増え続けるのを防ぐ
            let tools: Vec<Tris> = self.item(id, depth + 4, miss).iter().map(|p| p.geo.tris()).collect();
            for x in &mut list {
                x.cut(&tools, op == "INTERSECTION", miss);
            }
        }
        list
    }

    /// 線に沿って円を動かした立体（鉄筋や管）。radius は管の半径（mm）。
    fn pipe(&self, r: &Row) -> Tris {
        let p = r.link(0).map_or(vec![], |c| self.curve(c, 0));
        let radius = r.num(1).unwrap_or(0.01) * self.unit;
        let mut t = Tris::default();
        for w in p.windows(2).filter(|w| w[0].distance(w[1]) > 0.1) {
            let base = t.pos.len() as u32;
            let mut m = crate::geometry::Mesh::default();
            let o = w[0];
            m.bar([0.0; 3], ((w[1] - o) / 1000.0).as_vec3().into(), (radius / 1000.0) as f32);
            t.pos.extend(m.pos.iter().map(|q| o + glam::Vec3::from(*q).as_dvec3() * 1000.0));
            t.idx.extend(m.idx.iter().map(|i| i + base));
        }
        t
    }

    /// 平面 plane の片側（h が範囲付きなら、その範囲の中だけ）を切り落とす。keep なら、そこだけを残す。
    fn halve(&self, list: &mut [Piece], h: &Row, plane: DAffine3, keep: bool, miss: &mut Log) {
        let o = plane.translation;
        // AgreementFlag が真なら、面の法線の反対側が取り除かれる
        let n = plane.matrix3.z_axis * if h.text(1) == Some("F") { 1.0 } else { -1.0 };
        let bound = (h.name == "IFCPOLYGONALBOUNDEDHALFSPACE").then(|| (self.axes(h.link(2)), h.link(3).map_or(vec![], |c| self.ring(c)))).filter(|b| b.1.len() >= 3);
        for x in list {
            let whole = x.geo.tris();
            let plain = whole.clip(o, if keep { -n } else { n });
            if let Some((at, ring)) = &bound {
                // 範囲を、部材より少し大きい柱にする
                let back = at.inverse();
                let (lo, hi) = whole.pos.iter().map(|p| back.transform_point3(*p)).fold((DVec3::MAX, DVec3::MIN), |(l, h), p| (l.min(p), h.max(p)));
                let (lo, hi) = (lo - 100.0, hi + 100.0);
                let profile = Profile { section: None, rings: vec![ring.clone()], place: DAffine2::IDENTITY };
                let mut tool = Geo::Extrude { at: DAffine3::from_translation(DVec3::Z * lo.z), profile, dir: DVec3::Z * (hi.z - lo.z) }.tris();
                for (p, d) in [(lo, -DVec3::X), (lo, -DVec3::Y), (hi, DVec3::X), (hi, DVec3::Y)] {
                    if tool.pos.iter().any(|q| (*q - p).dot(d) > 0.0) {
                        tool = tool.clip(p, d);
                    }
                }
                let tool = tool.moved(at).clip(o, -n);
                let mut cut = x.clone();
                cut.cut(&[tool], keep, miss);
                // 範囲が部材をすべて覆うなら、範囲のないときと同じ
                if (cut.geo.volume() - plain.volume()).abs() > 1e-6 * whole.volume().abs() {
                    *x = cut;
                    continue;
                }
            }
            x.geo = Geo::Mesh(plain);
            x.clipped = true;
        }
    }

    /// 面の集まり（シェル）を三角形にする
    fn shell(&self, ids: &[Ref]) -> Tris {
        let mut t = Tris::default();
        for s in ids.iter().filter_map(|s| self.file.row(*s)) {
            for f in s.at(0).links().into_iter().filter_map(|f| self.file.row(f)) {
                let mut rings: Vec<(bool, Vec<DVec3>)> = f.at(0).links().into_iter().filter_map(|b| self.file.row(b)).filter_map(|b| {
                    let l = self.file.row(b.link(0)?).filter(|l| l.name == "IFCPOLYLOOP")?;
                    let mut p: Vec<DVec3> = l.at(0).links().into_iter().filter_map(|p| self.point(p)).collect();
                    if b.text(1) == Some("F") {
                        p.reverse();
                    }
                    Some((b.name == "IFCFACEOUTERBOUND", p))
                }).collect();
                rings.sort_by_key(|r| !r.0);
                // 外周の印がないファイルでは、最も大きい輪郭を外周とみなす
                if rings.len() > 1 && !rings[0].0 {
                    rings.sort_by(|a, b| newell(&b.1).length().total_cmp(&newell(&a.1).length()));
                }
                t.face(&rings.into_iter().map(|r| r.1).collect::<Vec<_>>());
            }
        }
        t
    }
}

/// 3点を通る円弧
fn arc3(a: DVec3, m: DVec3, b: DVec3) -> Vec<DVec3> {
    let n = (m - a).cross(b - a);
    if n.length() < 1e-6 {
        return vec![a, m, b];
    }
    let x = (b - a).normalize();
    let y = n.normalize().cross(x);
    let flat = |p: DVec3| DVec2::new((p - a).dot(x), (p - a).dot(y));
    let path = crate::path::Path::new(DVec2::ZERO, flat(b), crate::path::bulge_through(DVec2::ZERO, flat(b), flat(m)));
    let k = (path.theta.abs() / 7.5f64.to_radians()).ceil().max(2.0) as usize;
    let mut out: Vec<DVec3> = (0..=k).map(|i| path.point(path.len() * i as f64 / k as f64)).map(|p| a + x * p.x + y * p.y).collect();
    out[k] = b;
    out
}

/// 断面を、点 o を通る軸 d の周りに turn だけ回した立体
fn revolve(p: &Profile, o: DVec3, d: DVec3, turn: f64) -> Tris {
    let mut t = Tris::default();
    // 壊れたファイルの大きな角度で、面が際限なく増えるのを防ぐ
    let turn = turn.clamp(-std::f64::consts::TAU, std::f64::consts::TAU);
    let n = (turn.abs() / 7.5f64.to_radians()).ceil().max(2.0) as usize;
    let whole = (turn.abs() - std::f64::consts::TAU).abs() < 1e-6;
    let at = |k: usize| -> Vec<Vec<DVec3>> {
        let q = glam::DQuat::from_axis_angle(d, turn * k as f64 / n as f64);
        p.rings.iter().map(|r| r.iter().map(|v| o + q * (p.place.transform_point2(*v).extend(0.0) - o)).collect()).collect()
    };
    let list: Vec<_> = (0..=n).map(at).collect();
    if !whole {
        t.face(&list[0].iter().map(|r| r.iter().rev().copied().collect()).collect::<Vec<_>>());
        t.face(&list[n]);
    }
    for w in list.windows(2) {
        for (a, b) in w[0].iter().zip(&w[1]) {
            for i in 0..a.len() {
                let j = (i + 1) % a.len();
                // 軸の上の点では三角形になる
                let mut q = vec![a[i], a[j], b[j], b[i]];
                q.dedup_by(|x, y| x.distance(*y) < 1e-6);
                t.face(&[q]);
            }
        }
    }
    if t.volume() < 0.0 {
        t.idx.chunks_exact_mut(3).for_each(|t| t.swap(1, 2));
    }
    t
}
