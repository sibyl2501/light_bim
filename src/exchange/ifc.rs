//! 建物を IFC4 で書き出す。長さの単位は mm。
//!
//! まっすぐな部材・壁・水平な床は、断面と押し出しで表す（相手のソフトで寸法を読める）。
//! 勾配のある部材、傾いた柱、階段、曲面は、三角形の面で表す。
//! 壁の開口は「開口」として書き出し、窓とドアをそこに入れる。

use crate::derive::Model;
use crate::doc::{Body, Data, Element, FINISHES, Fill, Id, Role, Section, Type, risers};
use crate::geometry::{self, BASE, DOOR, GLASS, Kind, Mesh};
use crate::joint::Solid;
use crate::paint::Paint;
use crate::text::Fixed;
use glam::{DVec2, DVec3};
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::io;

/// STEP の番号
type Ref = u32;

/// IFC の行を順に書く。行を1つ加えるたびに番号を付け、その番号（Ref）でほかの行から参照する。
struct Writer<'a> {
    to: &'a mut dyn io::Write,
    /// まだ to へ書いていない行
    out: String,
    /// 書き込みに失敗したときの理由。以後は書かず、最後に返す。
    failed: Option<io::Error>,
    next: Ref,
    /// 点や向きなど、同じ内容を何度も使う行
    shared: HashMap<String, Ref>,
    /// 部品の形。(符号, 立体のパラメータ) ごとに1回だけ書き、置いた所からは参照する。
    parts: HashMap<(Id, Vec<u32>), Ref>,
    /// 2つ以上の部材で使っている、取り込んだ立体
    repeated: std::collections::HashSet<Id>,
    seed: u64,
}

/// STEP の実数。必ず小数点を含める。
fn real(v: f64) -> String {
    let v = if v.abs() < 5e-7 { 0.0 } else { v };
    let mut s = Fixed::<6>(v).to_string();
    s.truncate(s.trim_end_matches('0').len());
    s
}

/// STEP の文字列。ASCII 以外は \X2\ で書く。
fn text(s: &str) -> String {
    let mut out = String::from("'");
    let mut wide = false;
    for c in s.chars() {
        let plain = (' '..='~').contains(&c);
        if plain == wide {
            out.push_str(if plain { "\\X0\\" } else { "\\X2\\" });
            wide = !plain;
        }
        match c {
            '\'' => out.push_str("''"),
            '\\' => out.push_str("\\\\"),
            c if plain => out.push(c),
            c => c.encode_utf16(&mut [0; 2]).iter().for_each(|u| out.push_str(&format!("{u:04X}"))),
        }
    }
    if wide {
        out.push_str("\\X0\\");
    }
    out.push('\'');
    out
}

/// 番号の並びを (#1,#2,…) の形で書く
fn list(refs: &[Ref]) -> String {
    let v: Vec<String> = refs.iter().map(|r| format!("#{r}")).collect();
    format!("({})", v.join(","))
}

impl Writer<'_> {
    /// 行を1つ書き、付けた番号を返す
    fn add(&mut self, body: impl AsRef<str>) -> Ref {
        self.next += 1;
        let _ = writeln!(self.out, "#{}={};", self.next, body.as_ref());
        if self.out.len() >= 1 << 20 {
            self.flush();
        }
        self.next
    }

    /// たまった行を書く。街並みの IFC は数百MBになるので、全体を持たずに少しずつ書く。
    fn flush(&mut self) {
        if self.failed.is_none() {
            self.failed = self.to.write_all(self.out.as_bytes()).err();
        }
        self.out.clear();
    }

    /// 同じ内容の行があれば、その番号を使い回す。なければ書く。
    fn share(&mut self, body: String) -> Ref {
        if let Some(r) = self.shared.get(&body) {
            return *r;
        }
        let r = self.add(&body);
        self.shared.insert(body, r);
        r
    }

    /// 部材のIDと用途から決まる GlobalId。書き出し直しても同じ値になる。
    fn guid(&self, use_: &str, id: u64) -> String {
        let mut hash = [self.seed ^ 0x9E37_79B9_7F4A_7C15, self.seed.rotate_left(32) ^ 0xC2B2_AE3D_27D4_EB4F];
        for b in use_.bytes().chain(id.to_le_bytes()) {
            for (k, h) in hash.iter_mut().enumerate() {
                *h = (*h ^ b as u64).wrapping_mul(0x100_0000_01B3 + k as u64 * 2);
                *h ^= *h >> 29;
            }
        }
        // 128ビットの値を、IFC で決められた64種類の文字を使い、22文字で書く
        let bits = (hash[0] as u128) << 64 | hash[1] as u128;
        const DIGITS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz_$";
        let s: String = (0..22).map(|i| DIGITS[(bits >> (126 - i * 6) & 63) as usize] as char).collect();
        format!("'{s}'")
    }

    fn point(&mut self, p: DVec3) -> Ref {
        self.share(format!("IFCCARTESIANPOINT(({},{},{}))", real(p.x), real(p.y), real(p.z)))
    }
    fn point2(&mut self, p: DVec2) -> Ref {
        self.share(format!("IFCCARTESIANPOINT(({},{}))", real(p.x), real(p.y)))
    }
    fn direction(&mut self, d: DVec3) -> Ref {
        self.share(format!("IFCDIRECTION(({},{},{}))", real(d.x), real(d.y), real(d.z)))
    }
    /// 位置 at と、z 軸、x 軸の向き。向きが標準のままなら省いて書く。
    fn axes(&mut self, at: DVec3, z: DVec3, x: DVec3) -> Ref {
        let p = self.point(at);
        if z == DVec3::Z && x == DVec3::X {
            return self.share(format!("IFCAXIS2PLACEMENT3D(#{p},$,$)"));
        }
        let (z, x) = (self.direction(z), self.direction(x));
        self.share(format!("IFCAXIS2PLACEMENT3D(#{p},#{z},#{x})"))
    }
    /// parent（なければ全体の座標）を基準にした配置
    fn placement(&mut self, parent: Option<Ref>, at: DVec3, z: DVec3, x: DVec3) -> Ref {
        let a = self.axes(at, z, x);
        let parent = parent.map_or("$".into(), |p| format!("#{p}"));
        self.add(format!("IFCLOCALPLACEMENT({parent},#{a})"))
    }

    /// 閉じた折れ線。最後に始点へ戻る。
    fn polyline(&mut self, ring: &[DVec2]) -> Ref {
        let mut refs: Vec<Ref> = ring.iter().map(|p| self.point2(*p)).collect();
        refs.push(refs[0]);
        self.add(format!("IFCPOLYLINE({})", list(&refs)))
    }

    /// 任意の形の断面。rings の先頭が外周で、残りは穴。
    fn profile(&mut self, rings: &[Vec<DVec2>]) -> Ref {
        let outer = self.polyline(&rings[0]);
        if rings.len() == 1 {
            return self.add(format!("IFCARBITRARYCLOSEDPROFILEDEF(.AREA.,$,#{outer})"));
        }
        let holes: Vec<Ref> = rings[1..].iter().map(|r| self.polyline(r)).collect();
        self.add(format!("IFCARBITRARYPROFILEDEFWITHVOIDS(.AREA.,$,#{outer},{})", list(&holes)))
    }

    /// 断面を z 方向へ押し出す
    fn extrude(&mut self, profile: Ref, base: DVec3, height: f64) -> Ref {
        let a = self.axes(base, DVec3::Z, DVec3::X);
        let d = self.direction(DVec3::Z);
        self.add(format!("IFCEXTRUDEDAREASOLID(#{profile},#{a},#{d},{})", real(height)))
    }

    /// 三角形の面。素材が合う面だけを使う。
    fn faces(&mut self, mesh: &Mesh, keep: impl Fn(u8) -> bool) -> Option<Ref> {
        let mut index: HashMap<u32, u32> = HashMap::new();
        let (mut points, mut tris) = (String::new(), String::new());
        for t in mesh.idx.chunks_exact(3) {
            if !keep(mesh.mat.get(t[0] as usize).copied().unwrap_or(BASE)) {
                continue;
            }
            let mut v = [0; 3];
            for (k, i) in t.iter().enumerate() {
                let n = index.len() as u32 + 1;
                v[k] = *index.entry(*i).or_insert_with(|| {
                    let p = mesh.pos[*i as usize].map(|v| real((v as f64 * 1e6).round() / 1e3));
                    let _ = write!(points, "{}({},{},{})", if n > 1 { "," } else { "" }, p[0], p[1], p[2]);
                    n
                });
            }
            let _ = write!(tris, "{}({},{},{})", if tris.is_empty() { "" } else { "," }, v[0], v[1], v[2]);
        }
        if index.is_empty() {
            return None;
        }
        let p = self.add(format!("IFCCARTESIANPOINTLIST3D(({points}))"));
        Some(self.add(format!("IFCTRIANGULATEDFACESET(#{p},$,.T.,({tris}),$)")))
    }

    /// 形に色を付ける
    fn paint(&mut self, item: Ref, name: &str, rgb: [f64; 3], clear: f64) {
        let c = self.share(format!("IFCCOLOURRGB($,{},{},{})", real(rgb[0]), real(rgb[1]), real(rgb[2])));
        let r = self.share(format!("IFCSURFACESTYLERENDERING(#{c},{},$,$,$,$,$,$,.NOTDEFINED.)", real(clear)));
        let s = self.share(format!("IFCSURFACESTYLE({},.BOTH.,(#{r}))", text(name)));
        self.add(format!("IFCSTYLEDITEM(#{item},(#{s}),$)"));
    }

    fn shape(&mut self, body: Ref, kind: &str, items: &[Ref]) -> Ref {
        let r = self.add(format!("IFCSHAPEREPRESENTATION(#{body},'Body','{kind}',{})", list(items)));
        self.add(format!("IFCPRODUCTDEFINITIONSHAPE($,$,(#{r}))"))
    }

    fn relate(&mut self, entity: &str, use_: &str, id: u64, tail: String) {
        let g = self.guid(use_, id);
        self.add(format!("{entity}({g},$,$,$,{tail})"));
    }
}

/// 緯度や経度を、度、分、秒、100万分の1秒の整数で書く。負の値では、どの数も負にする。
fn degrees(v: f64) -> String {
    let n = (v * 3.6e9).round() as i64;
    format!("({},{},{},{})", n / 3_600_000_000, n / 60_000_000 % 60, n / 1_000_000 % 60, n % 1_000_000)
}

fn rgb_of(index: u32) -> [f64; 3] {
    crate::palette::LOOKS[index as usize].rgb.map(f64::from)
}

/// 部品の素材の名前。geometry.rs の番号の順で、読み込むときに paint.rs が同じ仕上げを選べる言葉にする。
const LABELS: [&str; geometry::MATERIALS as usize] = [
    "部材", "枠", "ガラス", "木の扉", "陶器", "布", "樹脂 黒", "クロム", "葉", "樹皮", "光る面", "木", "画面", "鏡", "人", "車体", "ゴム", "白い塗装", "リネンの布", "石",
    "白い枠", "アルミの枠", "ブロンズ色の枠", "すりガラス", "熱線反射ガラス", "内側", "亜鉛めっき", "赤い塗装", "Low-Eガラス", "肌", "デニムの布", "紙", "絵", "街の窓",
    "紅葉", "花", "花びら", "草の穂", "庭石", "髪", "唇", "白く光る面",
];

/// 建具の枠、ガラス、扉の色（0〜1）
const FRAME_RGB: [f64; 3] = [0.30, 0.32, 0.34];
const GLASS_RGB: [f64; 3] = [0.64, 0.79, 0.85];
const DOOR_RGB: [f64; 3] = [0.62, 0.42, 0.25];

/// (部材の種類, PredefinedType, 数量の名前)
fn class(t: &Type, body: &Body) -> (&'static str, &'static str, &'static str) {
    use crate::parts::Part;
    match (body, t.role) {
        (Body::Object { .. }, _) => match t.part {
            Some(Part::Toilet) => ("IFCSANITARYTERMINAL", ".TOILETPAN.", ""),
            Some(Part::Bath) => ("IFCSANITARYTERMINAL", ".BATH.", ""),
            Some(Part::WashStand) => ("IFCSANITARYTERMINAL", ".WASHHANDBASIN.", ""),
            Some(Part::Urinal) => ("IFCSANITARYTERMINAL", ".URINAL.", ""),
            Some(Part::WashCounter) => ("IFCSANITARYTERMINAL", ".WASHHANDBASIN.", ""),
            Some(Part::Island) => ("IFCSANITARYTERMINAL", ".SINK.", ""),
            Some(Part::OaDesk) => ("IFCFURNITURE", ".DESK.", ""),
            Some(Part::DoubleBed) => ("IFCFURNITURE", ".BED.", ""),
            Some(Part::MeetingTable) => ("IFCFURNITURE", ".TABLE.", ""),
            Some(Part::Stool) => ("IFCFURNITURE", ".CHAIR.", ""),
            Some(Part::Armchair) => ("IFCFURNITURE", ".SOFA.", ""),
            Some(Part::Cupboard | Part::ShoeBox | Part::Locker) => ("IFCFURNITURE", ".SHELF.", ""),
            Some(p) if p.light() => ("IFCLIGHTFIXTURE", ".POINTSOURCE.", ""),
            Some(Part::Bed) => ("IFCFURNITURE", ".BED.", ""),
            Some(Part::Desk) => ("IFCFURNITURE", ".DESK.", ""),
            Some(Part::Table) => ("IFCFURNITURE", ".TABLE.", ""),
            Some(Part::OfficeChair | Part::DiningChair) => ("IFCFURNITURE", ".CHAIR.", ""),
            Some(Part::Sofa) => ("IFCFURNITURE", ".SOFA.", ""),
            Some(Part::Theater | Part::Waiting | Part::Banquette) => ("IFCFURNITURE", ".CHAIR.", ""),
            Some(Part::CafeTable | Part::DisplayTable | Part::NightTable) => ("IFCFURNITURE", ".TABLE.", ""),
            Some(Part::Gondola | Part::WallShelf | Part::Rack | Part::Showcase) => ("IFCFURNITURE", ".SHELF.", ""),
            Some(Part::Shelf | Part::Closet) => ("IFCFURNITURE", ".SHELF.", ""),
            Some(Part::Pew | Part::Lounge) => ("IFCFURNITURE", ".CHAIR.", ""),
            Some(Part::Bookcase) => ("IFCFURNITURE", ".SHELF.", ""),
            _ if t.role == Role::Object => ("IFCFURNITURE", ".NOTDEFINED.", ""),
            _ => ("IFCBUILDINGELEMENTPROXY", ".NOTDEFINED.", ""),
        },
        // 立体で表した窓（名前が「窓」で始まる壁の部材）
        (Body::Mesh { .. }, Role::Wall) if t.name.starts_with("窓 ") => ("IFCWINDOW", ".WINDOW.", ""),
        // 取り込んだ立体は断面や厚さが分からないので、数量を書かない
        (Body::Mesh { .. }, role) => match role {
            Role::Wall => ("IFCWALL", ".NOTDEFINED.", ""),
            Role::Floor => ("IFCSLAB", ".FLOOR.", ""),
            Role::Roof => ("IFCSLAB", ".ROOF.", ""),
            Role::Column => ("IFCCOLUMN", ".NOTDEFINED.", ""),
            Role::Girder | Role::Beam => ("IFCBEAM", ".NOTDEFINED.", ""),
            Role::Footing => ("IFCFOOTING", ".NOTDEFINED.", ""),
            Role::Ceiling => ("IFCCOVERING", ".NOTDEFINED.", ""),
            Role::Railing => ("IFCRAILING", ".NOTDEFINED.", ""),
            Role::Curtain => ("IFCPLATE", ".NOTDEFINED.", ""),
            _ => ("IFCBUILDINGELEMENTPROXY", ".NOTDEFINED.", ""),
        },
        (Body::Railing { .. }, _) => ("IFCRAILING", ".GUARDRAIL.", "Qto_RailingBaseQuantities"),
        (Body::Spiral { .. }, _) => ("IFCSTAIRFLIGHT", ".SPIRAL.", "Qto_StairFlightBaseQuantities"),
        (Body::Slab { .. }, Role::Trim) => ("IFCCOVERING", ".CEILING.", "Qto_CoveringBaseQuantities"),
        (Body::Slab { .. }, Role::Ceiling) => ("IFCCOVERING", ".CEILING.", "Qto_CoveringBaseQuantities"),
        (Body::Slab { .. }, Role::Site) => ("IFCBUILDINGELEMENTPROXY", ".NOTDEFINED.", ""),
        (Body::Slab { .. }, Role::Stair) => ("IFCSLAB", ".LANDING.", "Qto_SlabBaseQuantities"),
        (Body::Stair { .. }, _) => ("IFCSTAIRFLIGHT", ".STRAIGHT.", "Qto_StairFlightBaseQuantities"),
        (Body::Curtain { .. }, _) => ("IFCCURTAINWALL", ".NOTDEFINED.", "Qto_CurtainWallQuantities"),
        (Body::Wall { .. }, Role::Footing) => ("IFCFOOTING", ".STRIP_FOOTING.", "Qto_FootingBaseQuantities"),
        (Body::Wall { .. }, _) => ("IFCWALL", ".STANDARD.", "Qto_WallBaseQuantities"),
        (Body::Shell { .. }, _) | (Body::Slab { .. }, Role::Roof) => ("IFCSLAB", ".ROOF.", "Qto_SlabBaseQuantities"),
        (Body::Slab { .. }, Role::Footing) => ("IFCSLAB", ".BASESLAB.", "Qto_SlabBaseQuantities"),
        (Body::Slab { .. }, _) => ("IFCSLAB", ".FLOOR.", "Qto_SlabBaseQuantities"),
        (_, Role::Trim) => ("IFCCOVERING", ".MOLDING.", ""),
        (_, Role::Pipe) if matches!(t.section, Section::Round { .. }) => ("IFCPIPESEGMENT", ".RIGIDSEGMENT.", ""),
        (_, Role::Pipe) => ("IFCDUCTSEGMENT", ".RIGIDSEGMENT.", ""),
        (_, Role::Column) => ("IFCCOLUMN", ".COLUMN.", "Qto_ColumnBaseQuantities"),
        (Body::Member { a, b, .. }, Role::Footing) if a.xy() == b.xy() => ("IFCFOOTING", ".PAD_FOOTING.", "Qto_FootingBaseQuantities"),
        (_, Role::Footing) => ("IFCFOOTING", ".FOOTING_BEAM.", "Qto_FootingBaseQuantities"),
        (_, Role::Girder) => ("IFCBEAM", ".BEAM.", "Qto_BeamBaseQuantities"),
        (_, Role::Beam) => ("IFCBEAM", ".JOIST.", "Qto_BeamBaseQuantities"),
        (_, Role::Purlin) => ("IFCMEMBER", ".PURLIN.", "Qto_MemberBaseQuantities"),
        (_, Role::Rafter) => ("IFCMEMBER", ".RAFTER.", "Qto_MemberBaseQuantities"),
        (_, Role::Stud) => ("IFCMEMBER", ".STUD.", "Qto_MemberBaseQuantities"),
        (_, Role::Brace) => ("IFCMEMBER", ".BRACE.", "Qto_MemberBaseQuantities"),
        _ => ("IFCMEMBER", ".MEMBER.", "Qto_MemberBaseQuantities"),
    }
}

/// 壁の芯の線（位置, 左向き, 長さ）と、高さ・厚さ・開口。geometry::panel のパラメータから読む。単位は m。
struct Wall {
    line: Vec<(DVec2, DVec2, f64)>,
    height: f64,
    thick: f64,
    /// (始まり, 下端, 終わり, 上端, 建具)
    holes: Vec<[f64; 5]>,
    /// 高さあたりの左へのずれと、両端の進む向きへのずれ
    lean: [f64; 3],
}

impl Wall {
    /// 立体のパラメータから、壁としての寸法と開口を取り出す。まっすぐな壁でなければ None。
    fn read(s: &Solid) -> Option<Wall> {
        let h = s.half.as_dvec3();
        let Some((kind, p)) = &s.params else {
            let end = |x: f64| (DVec2::new(x * h.x, 0.0), DVec2::Y, x * h.x + h.x);
            return Some(Wall { line: vec![end(-1.0), end(1.0)], height: h.z * 2.0, thick: h.y * 2.0, holes: vec![], lean: [0.0; 3] });
        };
        if *kind != Kind::Panel {
            return None;
        }
        // パラメータの並び：4 高さ、5 厚さ、6 折れ点の数、7 から折れ点ごとに5つ（位置、左向き、長さ）。
        // その後ろに、壁の種類（0 垂直、4 傾き）、開口の数、傾きの3つの数（傾いた壁だけ）、開口ごとの5つの数が続く。
        let n = p[6] as usize;
        let v = |i: usize| p[i] as f64;
        let line = (0..n).map(|i| 7 + i * 5).map(|i| (DVec2::new(v(i), v(i + 1)), DVec2::new(v(i + 2), v(i + 3)), v(i + 4))).collect();
        let rest = 7 + n * 5;
        let (lean, at) = match p[rest] {
            0.0 => ([0.0; 3], rest + 2),
            4.0 => ([v(rest + 2), v(rest + 3), v(rest + 4)], rest + 5),
            _ => return None,
        };
        let holes = (0..p[rest + 1] as usize).map(|k| std::array::from_fn(|j| v(at + k * 5 + j))).collect();
        Some(Wall { line, height: v(4), thick: v(5), holes, lean })
    }

    /// 輪郭を、壁の傾きに沿って高さ h（mm）だけ押し出す
    fn raise(&self, w: &mut Writer, profile: Ref, base: DVec3, h: f64) -> Ref {
        if self.lean[0] == 0.0 {
            return w.extrude(profile, base, h);
        }
        // 傾いた向きに測った長さで書く
        let up = DVec3::new(0.0, self.lean[0], 1.0);
        let a = w.axes(base + DVec3::Y * self.lean[0] * (base.z + self.height * 500.0), DVec3::Z, DVec3::X);
        let d = w.direction(up.normalize());
        w.add(format!("IFCEXTRUDEDAREASOLID(#{profile},#{a},#{d},{})", real(h * up.length())))
    }

    /// 角に合わせて斜めに切る端：(面の上の点, 切り落とす側へ向く法線)。長さは mm。
    fn ends(&self) -> Vec<(DVec3, DVec3)> {
        if self.lean == [0.0; 3] {
            return vec![];
        }
        let last = self.line.len() - 1;
        [(0, self.lean[1], -1.0), (last, self.lean[2], 1.0)].into_iter().filter_map(|(i, slant, sign)| {
            let (p, n, _) = self.line[i];
            let face = n.extend(0.0).cross(DVec3::new(slant, self.lean[0], 1.0)).normalize();
            (n.x.abs() > 1e-6 || slant.abs() > 1e-6).then_some((p.extend(-self.height / 2.0) * 1000.0, face * sign * face.x.signum()))
        }).collect()
    }

    /// 芯の線の s0〜s1 を、両側へ half ずつ広げた輪郭（mm）
    fn outline(&self, s0: f64, s1: f64, half: f64) -> Vec<DVec2> {
        let at = |s: f64| {
            let k = self.line.partition_point(|l| l.2 <= s).clamp(1, self.line.len() - 1);
            let (a, b) = (&self.line[k - 1], &self.line[k]);
            let t = ((s - a.2) / (b.2 - a.2)).clamp(0.0, 1.0);
            (a.0.lerp(b.0, t), a.1.lerp(b.1, t))
        };
        let mut stops: Vec<f64> = self.line.iter().map(|l| l.2).filter(|s| *s > s0 + 1e-4 && *s < s1 - 1e-4).collect();
        stops.insert(0, s0);
        stops.push(s1);
        let side = |k: f64| stops.iter().map(move |s| at(*s)).map(move |(p, n)| (p + n * half * k) * 1000.0).collect::<Vec<_>>();
        let mut ring = side(-1.0);
        ring.extend(side(1.0).into_iter().rev());
        ring
    }
}

/// 階ごとの、階の番号、位置の番号、床の高さ（mm）と、その階に入れる部材と部屋
type Storeys = BTreeMap<Id, (Ref, Ref, f64, Vec<Ref>)>;

/// 建物を IFC4 で to に書く。seed は GlobalId の元になる、建物ごとの番号。
pub fn write(data: &Data, model: &Model, name: &str, seed: u64, time: &str, to: &mut dyn io::Write) -> io::Result<()> {
    let mut used = std::collections::HashSet::new();
    let repeated = data.elements.values().filter_map(|e| match &e.body { Body::Mesh { shape, .. } => Some(*shape), _ => None }).filter(|s| !used.insert(*s)).collect();
    let mut w = Writer { to, out: String::new(), failed: None, next: 0, shared: HashMap::new(), parts: HashMap::new(), repeated, seed };
    let _ = write!(
        w.out,
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('ViewDefinition [ReferenceView_V1.2]'),'2;1');\nFILE_NAME({},'{time}',(''),(''),'light-bim','light-bim','');\nFILE_SCHEMA(('IFC4'));\nENDSEC;\nDATA;\n",
        text(&format!("{name}.ifc"))
    );
    // 座標系、単位、プロジェクト、敷地、建物
    let origin = w.axes(DVec3::ZERO, DVec3::Z, DVec3::X);
    let context = w.add(format!("IFCGEOMETRICREPRESENTATIONCONTEXT($,'Model',3,1.E-5,#{origin},$)"));
    let body = w.add(format!("IFCGEOMETRICREPRESENTATIONSUBCONTEXT('Body','Model',*,*,*,*,#{context},$,.MODEL_VIEW.,$)"));
    let plan = w.add(format!("IFCGEOMETRICREPRESENTATIONSUBCONTEXT('FootPrint','Model',*,*,*,*,#{context},$,.PLAN_VIEW.,$)"));
    let units: Vec<Ref> = ["LENGTHUNIT.,.MILLI.,.METRE.", "AREAUNIT.,$,.SQUARE_METRE.", "VOLUMEUNIT.,$,.CUBIC_METRE.", "PLANEANGLEUNIT.,$,.RADIAN."]
        .map(|u| w.add(format!("IFCSIUNIT(*,.{u})")))
        .to_vec();
    let units = w.add(format!("IFCUNITASSIGNMENT({})", list(&units)));
    let g = w.guid("project", 0);
    let project = w.add(format!("IFCPROJECT({g},$,{},$,$,$,$,(#{context}),#{units})", text(name)));
    let (site, at) = write_site(&mut w, data);
    let at = w.placement(Some(at), DVec3::ZERO, DVec3::Z, DVec3::X);
    let g = w.guid("building", 0);
    let building = w.add(format!("IFCBUILDING({g},$,{},$,$,#{at},$,$,.ELEMENT.,$,$,$)", text(name)));
    w.relate("IFCRELAGGREGATES", "agg-project", 0, format!("#{project},(#{site})"));
    w.relate("IFCRELAGGREGATES", "agg-site", 0, format!("#{site},(#{building})"));

    // 階
    let mut storeys = Storeys::new();
    for (id, l) in data.sorted_levels() {
        let place = w.placement(Some(at), DVec3::Z * l.z, DVec3::Z, DVec3::X);
        let g = w.guid("storey", id as u64);
        let r = w.add(format!("IFCBUILDINGSTOREY({g},$,{},$,$,#{place},$,$,.ELEMENT.,{})", text(&l.name), real(l.z)));
        storeys.insert(id, (r, place, l.z, vec![]));
    }
    let refs: Vec<Ref> = data.sorted_levels().iter().map(|l| storeys[&l.0].0).collect();
    if !refs.is_empty() {
        w.relate("IFCRELAGGREGATES", "agg-building", 0, format!("#{building},{}", list(&refs)));
    }
    let Some(ground) = data.sorted_levels().first().map(|l| l.0) else { return finish(w) };

    if let Some(g) = grid(&mut w, data, plan, storeys[&ground].1) {
        if let Some(s) = storeys.get_mut(&ground) {
            s.3.push(g);
        }
    }

    // 部材。符号ごとにまとめて型と結び付けるため、書いた部材の番号を by_type に記録しておく。
    let mut by_type: BTreeMap<(Id, &str, &str), Vec<Ref>> = BTreeMap::new();
    let mut ids: Vec<Id> = data.elements.keys().copied().collect();
    ids.sort_unstable();
    // 立体は並列に求め、書き出しは番号の順に進める。少しずつ求めて、一時的に使うメモリを抑える。
    let joiner = model.joiner(data);
    let solids = ids.chunks(1 << 13).flat_map(|part| part.par_iter().map(|id| (*id, joiner.solid(*id, &data.elements[id]))).collect::<Vec<_>>());
    for (id, solid) in solids {
        let e = &data.elements[&id];
        let (Some(t), Some(s)) = (data.types.get(&e.ty), solid) else { continue };
        let level = e.points()[0].level;
        let Some((_, storey, z, _)) = storeys.get(&level).or(storeys.get(&ground)) else { continue };
        let (storey, z) = (*storey, *z);
        let made = element(&mut w, data, id, e, t, model.skins.rgb(e.ty).map(f64::from), &s, body, storey, z);
        by_type.entry((e.ty, made.class.0, made.class.1)).or_default().push(made.product);
        if let Some(s) = storeys.get_mut(&level) {
            s.3.push(made.product);
            s.3.extend(made.fillings);
        }
    }
    // 部屋
    write_rooms(&mut w, data, &storeys, body);
    // 部材と部屋を、それぞれの階に入れる
    for (id, s) in &storeys {
        if !s.3.is_empty() {
            w.relate("IFCRELCONTAINEDINSPATIALSTRUCTURE", "contain", *id as u64, format!("{},#{}", list(&s.3), s.0));
        }
    }

    write_types(&mut w, data, &by_type);
    finish(w)
}

/// 敷地を書く。戻り値は、敷地と、その位置の番号。
/// `Site` の緯度と経度は、ほかのソフトで日影を求めるときの位置になる。出典（source）は、ほかのソフトでも見えるように、専用の属性にも入れる。
fn write_site(w: &mut Writer, data: &Data) -> (Ref, Ref) {
    let at = w.placement(None, DVec3::ZERO, DVec3::Z, DVec3::X);
    let g = w.guid("site", 0);
    // 敷地の位置と説明。説明がなければ、ほかのソフトでも見えるように、元にしたデータの出典を入れる。
    let land = data.sites.values().next();
    let angle = |v: Option<f64>| v.map_or("$".to_owned(), degrees);
    let source = land.map_or("", |s| &s.source);
    let note = land.map_or("", |s| &s.note);
    let note = Some(if note.is_empty() { source } else { note }).filter(|n| !n.is_empty()).map_or("$".to_owned(), text);
    let (lat, lon) = (angle(land.and_then(|s| s.latitude)), angle(land.and_then(|s| s.longitude)));
    let site = w.add(format!("IFCSITE({g},$,{},{note},$,#{at},$,$,.ELEMENT.,{lat},{lon},$,$,$)", text("敷地")));
    if !source.is_empty() {
        let v = w.add(format!("IFCPROPERTYSINGLEVALUE({},$,IFCTEXT({}),$)", text(crate::ifc_info::SOURCE.1), text(source)));
        let g = w.guid("source", 0);
        let set = w.add(format!("IFCPROPERTYSET({g},$,{},$,(#{v}))", text(crate::ifc_info::SOURCE.0)));
        w.relate("IFCRELDEFINESBYPROPERTIES", "source-of", 0, format!("(#{site}),#{set}"));
    }
    (site, at)
}

/// 部屋を、床から上の階までの高さの立体（IfcSpace）として書き、床面積を付ける。ほかのソフトでは、室名と面積として表示される。
fn write_rooms(w: &mut Writer, data: &Data, storeys: &Storeys, body: Ref) {
    for (id, room) in &data.rooms {
        let Some((storey, parent, z, _)) = storeys.get(&room.level) else { continue };
        let (storey, parent) = (*storey, *parent);
        let above = data.sorted_levels().iter().map(|l| l.1.z).find(|h| *h > *z + 500.0).map_or(2700.0, |h| h - *z);
        let mut ring: Vec<DVec2> = room.outline.iter().map(|p| DVec2::from(*p)).collect();
        if crate::roof::area(&ring) < 0.0 {
            ring.reverse();
        }
        let p = w.profile(&[ring]);
        let solid = w.extrude(p, DVec3::ZERO, above);
        let shape = w.shape(body, "SweptSolid", &[solid]);
        let at = w.placement(Some(parent), DVec3::ZERO, DVec3::Z, DVec3::X);
        let g = w.guid("room", *id as u64);
        let r = w.add(format!("IFCSPACE({g},$,{},$,$,#{at},#{shape},{},.ELEMENT.,.INTERNAL.,$)", text(&room.name), text(&room.name)));
        w.relate("IFCRELAGGREGATES", "agg-room", *id as u64, format!("#{storey},(#{r})"));
        let q = w.share(format!("IFCQUANTITYAREA('GrossFloorArea',$,$,{},$)", real(room.area())));
        let g = w.guid("room-quantity", *id as u64);
        let set = w.add(format!("IFCELEMENTQUANTITY({g},$,'Qto_SpaceBaseQuantities',$,$,(#{q}))"));
        w.relate("IFCRELDEFINESBYPROPERTIES", "room-define", *id as u64, format!("(#{r}),#{set}"));
    }
}

/// 符号を「型」として書き、使っている部材と、材料か層構成に結び付ける。ほかのソフトでは、部材を選んだときの型の名前と材料になる。
/// by_type は、符号と IFC の種類の組ごとの、書いた部材の番号。
fn write_types(w: &mut Writer, data: &Data, by_type: &BTreeMap<(Id, &str, &str), Vec<Ref>>) {
    // 符号を「型」として書き、材料を結び付ける
    let mut materials: BTreeMap<String, Vec<Ref>> = BTreeMap::new();
    for ((id, class, kind), members) in by_type {
        let t = &data.types[id];
        let key = format!("{class}{kind}");
        let g = w.guid(&key, *id as u64);
        let label = format!("{} {}", t.name, t.section.label());
        // 家具の型だけは、組み立て場所の項目が1つ多い
        let extra = if *class == "IFCFURNITURE" { ".NOTDEFINED.," } else { "" };
        let more = if *class == "IFCWINDOW" { ",.NOTDEFINED.,$,$" } else { "" };
        let r = w.add(format!("{class}TYPE({g},$,{},{},$,$,$,$,$,{extra}{kind}{more})", text(&t.name), text(&label)));
        w.relate("IFCRELDEFINESBYTYPE", &format!("type{key}"), *id as u64, format!("{},#{r}", list(members)));
        let material = material(data, t);
        if t.layers.is_empty() {
            materials.entry(material).or_default().push(r);
            continue;
        }
        let parts: Vec<Ref> = t.layers.iter().map(|l| {
            let m = w.share(format!("IFCMATERIAL({},$,$)", text(l.stuff.info().name)));
            let air = if l.stuff == crate::layers::Stuff::Air { ".T." } else { ".F." };
            w.add(format!("IFCMATERIALLAYER(#{m},{},{air},{},$,$,$)", real(l.t), text(l.stuff.info().name)))
        }).collect();
        let set = w.add(format!("IFCMATERIALLAYERSET({},{},$)", list(&parts), text(&t.name)));
        w.relate("IFCRELASSOCIATESMATERIAL", &format!("layers{key}"), *id as u64, format!("(#{r}),#{set}"));
    }
    for (i, (name, types)) in materials.iter().enumerate() {
        let m = w.share(format!("IFCMATERIAL({},$,$)", text(name)));
        w.relate("IFCRELASSOCIATESMATERIAL", "material", i as u64, format!("{},#{m}", list(types)));
    }
}

/// 終わりの行を書き、書き込みに失敗していれば、その理由を返す
fn finish(mut w: Writer) -> io::Result<()> {
    w.out.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
    w.flush();
    w.failed.map_or(Ok(()), Err)
}

/// 書き出す内容を文字列にする
#[cfg(test)]
pub fn written(data: &Data, model: &Model, name: &str, seed: u64, time: &str) -> String {
    let mut out = vec![];
    write(data, model, name, seed, time, &mut out).unwrap();
    String::from_utf8(out).unwrap()
}

/// 通り芯
fn grid(w: &mut Writer, data: &Data, plan: Ref, parent: Ref) -> Option<Ref> {
    let range = |along: bool| {
        let p = crate::build::grid_positions(data, along);
        Some((p.first()? - 3000.0, p.last()? + 3000.0))
    };
    let (x, y) = (range(true)?, range(false)?);
    let mut axes = [vec![], vec![]];
    let mut curves = vec![];
    let mut list_: Vec<_> = data.grids.values().collect();
    list_.sort_by(|a, b| a.pos.total_cmp(&b.pos));
    for g in list_ {
        let ends = if g.along_y { [DVec2::new(g.pos, y.0), DVec2::new(g.pos, y.1)] } else { [DVec2::new(x.0, g.pos), DVec2::new(x.1, g.pos)] };
        let p = ends.map(|p| w.point2(p));
        let c = w.add(format!("IFCPOLYLINE({})", list(&p)));
        curves.push(c);
        axes[!g.along_y as usize].push(w.add(format!("IFCGRIDAXIS({},#{c},.T.)", text(&g.name))));
    }
    let set = w.add(format!("IFCGEOMETRICCURVESET({})", list(&curves)));
    let r = w.add(format!("IFCSHAPEREPRESENTATION(#{plan},'FootPrint','GeometricCurveSet',(#{set}))"));
    let r = w.add(format!("IFCPRODUCTDEFINITIONSHAPE($,$,(#{r}))"));
    let at = w.placement(Some(parent), DVec3::ZERO, DVec3::Z, DVec3::X);
    let g = w.guid("grid", 0);
    Some(w.add(format!("IFCGRID({g},$,{},$,$,#{at},#{r},{},{},$,.RECTANGULAR.)", text("通り芯"), list(&axes[0]), list(&axes[1]))))
}

/// 書いた部材1つの番号と、その開口に入れた建具の番号
struct Made {
    product: Ref,
    fillings: Vec<Ref>,
    class: (&'static str, &'static str, &'static str),
}

/// 断面をそのまま押し出せる線材なら、断面の種類を書く
fn section_profile(w: &mut Writer, s: &Section) -> Ref {
    let at = w.point2(DVec2::ZERO);
    let at = w.share(format!("IFCAXIS2PLACEMENT2D(#{at},$)"));
    let r = real;
    let body = match *s {
        Section::Rect { b, h } => format!("IFCRECTANGLEPROFILEDEF(.AREA.,$,#{at},{},{})", r(b), r(h)),
        Section::H { h, b, tw, tf } => format!("IFCISHAPEPROFILEDEF(.AREA.,$,#{at},{},{},{},{},$,$,$)", r(b), r(h), r(tw), r(tf)),
        Section::Tube { b, h, t } => format!("IFCRECTANGLEHOLLOWPROFILEDEF(.AREA.,$,#{at},{},{},{},$,$)", r(b), r(h), r(t)),
        Section::Round { d, t: 0.0 } => format!("IFCCIRCLEPROFILEDEF(.AREA.,$,#{at},{})", r(d / 2.0)),
        Section::Round { d, t } => format!("IFCCIRCLEHOLLOWPROFILEDEF(.AREA.,$,#{at},{},{})", r(d / 2.0), r(t)),
        Section::Angle { h, b, t } => format!("IFCLSHAPEPROFILEDEF(.AREA.,$,#{at},{},{},{},$,$,$)", r(h), r(b), r(t)),
        Section::Channel { h, b, tw, tf } => format!("IFCUSHAPEPROFILEDEF(.AREA.,$,#{at},{},{},{},{},$,$,$)", r(h), r(b), r(tw), r(tf)),
        Section::Lip { h, b, c, t } => format!("IFCCSHAPEPROFILEDEF(.AREA.,$,#{at},{},{},{},{},$)", r(h), r(b), r(t), r(c)),
        Section::Tee { h, b, tw, tf } => format!("IFCTSHAPEPROFILEDEF(.AREA.,$,#{at},{},{},{},{},$,$,$,$,$)", r(h), r(b), r(tw), r(tf)),
        Section::Gutter { .. } => {
            let (b, h) = s.size();
            let rings: Vec<Vec<DVec2>> = crate::joint::section_rings(s, b, h).iter().map(|r| r.iter().map(|p| DVec2::new(p[0] as f64, p[1] as f64) * 1000.0).collect()).collect();
            return w.profile(&rings);
        }
        Section::Plate { t } => format!("IFCRECTANGLEPROFILEDEF(.AREA.,$,#{at},{},{})", r(t), r(t)),
        Section::Block { w, d, .. } => format!("IFCRECTANGLEPROFILEDEF(.AREA.,$,#{at},{},{})", r(w), r(d)),
    };
    w.share(body)
}

/// 両端を鉛直に切った、勾配のある矩形断面の部材なら、長さ（mm）と、傾きの余弦
fn oblique(s: &Solid, t: &Type) -> Option<(f64, f64)> {
    let (Some((Kind::Solid, p)), Section::Rect { .. }) = (&s.params, t.section) else { return None };
    let d = s.rot * DVec3::X;
    let (cos, side) = (d.truncate().length(), s.rot * DVec3::Y);
    // 軸まわりに回した部材は、幅の向きが水平にならない
    (p[3] == 0.0 && p[5] == p[6] && p[5] != 0.0 && side.z.abs() < 1e-6 && cos > 0.05).then_some((p[4] as f64 * 2000.0, cos))
}

/// 材料の名前。取り込んだ材料なら元の名前、仕上げを選んであれば、それも書く。
fn material(data: &Data, t: &Type) -> String {
    if let Some(p) = t.paint.and_then(|p| data.paints.get(&p)) {
        return p.name.clone();
    }
    let finish = (t.finish as usize).checked_sub(1).and_then(|i| FINISHES.get(i));
    finish.map_or(t.material.label().to_owned(), |f| format!("{}（{f}）", t.material.label()))
}

/// 部材1つ：形、位置、色、数量と、壁なら開口と建具。z は階の床の高さ（mm）。
#[allow(clippy::too_many_arguments)]
fn element(w: &mut Writer, data: &Data, id: Id, e: &Element, t: &Type, rgb: [f64; 3], s: &Solid, body: Ref, storey: Ref, z: f64) -> Made {
    let class = class(t, &e.body);
    let center = s.center * 1000.0 - DVec3::Z * z;
    let (x, up) = (s.rot * DVec3::X, s.rot * DVec3::Z);
    let wall = matches!(e.body, Body::Wall { .. }).then(|| Wall::read(s)).flatten();
    let paint = |slot: u8| data.paints.values().find(|p| p.slot == slot);
    let look = material(data, t);
    // ガラスとして取り込んだ材料は、透けることも書く
    let clear = t.paint.and_then(|p| data.paints.get(&p)).is_some_and(Paint::clear) as u8 as f64 * 0.6;
    // 1. 断面と押し出しで表せるなら、寸法の読める形で書く
    let (place, mut kind, mut items) = swept(w, e, t, s, wall.as_ref(), storey, center);
    for i in &items {
        w.paint(*i, &look, rgb, clear);
    }
    let place = place.unwrap_or_else(|| w.placement(Some(storey), center, up, x));
    // 同じ部品や、同じ取り込んだ立体を何個も置くとファイルが大きくなるので、形は1回だけ書く
    let again = matches!(&e.body, Body::Mesh { shape, .. } if w.repeated.contains(shape));
    let part = s.params.as_ref().filter(|p| p.0 == Kind::Part || again).map(|p| (e.ty, p.1.iter().map(|v| v.to_bits()).collect::<Vec<u32>>()));
    let known = part.as_ref().and_then(|k| w.parts.get(k).copied());
    // 2. 表せなければ、素材ごとに分けた三角形の面で書く
    if items.is_empty() && known.is_none() {
        kind = "Tessellation";
        let mesh = match &s.params {
            Some((k, p)) => geometry::build(*k, p),
            None => geometry::build(Kind::Column, &(s.half * 2.0).to_array()),
        };
        let used: std::collections::BTreeSet<u8> = mesh.mat.iter().copied().chain(mesh.mat.is_empty().then_some(BASE)).map(|m| if m == geometry::INNER { BASE } else { m }).collect();
        for keep in used {
            if let Some(i) = w.faces(&mesh, |m| m == keep || keep == BASE && m == geometry::INNER) {
                let (name, rgb) = match paint(keep) {
                    _ if keep == BASE => (look.clone(), rgb),
                    Some(p) => (p.name.clone(), p.look().rgb.map(f64::from)),
                    None => (LABELS.get(keep as usize).map_or("素材", |l| l).to_owned(), rgb_of(crate::palette::of_material(keep))),
                };
                w.paint(i, &name, rgb, if geometry::is_clear(keep) { 0.6 } else { 0.0 });
                items.push(i);
            }
        }
    }
    // 3. 何度も使う形は1つだけ書いておき、部材からはそれを参照する
    if let Some(key) = part {
        let map = known.unwrap_or_else(|| {
            let r = w.add(format!("IFCSHAPEREPRESENTATION(#{body},'Body','{kind}',{})", list(&items)));
            let o = w.axes(DVec3::ZERO, DVec3::Z, DVec3::X);
            let map = w.add(format!("IFCREPRESENTATIONMAP(#{o},#{r})"));
            w.parts.insert(key, map);
            map
        });
        let o = w.point(DVec3::ZERO);
        let to = w.share(format!("IFCCARTESIANTRANSFORMATIONOPERATOR3D($,$,#{o},$,$)"));
        items = vec![w.add(format!("IFCMAPPEDITEM(#{map},#{to})"))];
        kind = "MappedRepresentation";
    }
    // 4. 部材の行を書き、種類に応じた属性、開口に入る建具、数量を付ける
    let shape = w.shape(body, kind, &items);
    let g = w.guid("element", id as u64);
    let head = format!("{g},$,{},$,{},#{place},#{shape},'{id}'", text(&t.name), text(&t.section.label()));
    let product = match (&e.body, class.0) {
        (Body::Stair { a, b, steps, .. }, _) => {
            let rise = data.z(b) - data.z(a);
            let n = risers(rise, *steps) as f64;
            let run = a.xy().distance(b.xy());
            w.add(format!("IFCSTAIRFLIGHT({head},{n:.0},{n:.0},{},{},.STRAIGHT.)", real(rise / n), real(run / n)))
        }
        (Body::Spiral { at, top, steps, .. }, _) => {
            let rise = data.z(top) - data.z(at);
            let n = risers(rise, *steps);
            w.add(format!("IFCSTAIRFLIGHT({head},{n},{n},{},$,.SPIRAL.)", real(rise / n as f64)))
        }
        // 立体の窓は、部材の向きに沿った外形を、高さと幅にする
        (_, "IFCWINDOW") => {
            let size = s.half.as_dvec3() * 2000.0;
            w.add(format!("IFCWINDOW({head},{},{},{},.NOTDEFINED.,$)", real(size.z.max(1.0)), real(size.x.max(1.0)), class.1))
        }
        (_, c) => w.add(format!("{c}({head},{})", class.1)),
    };
    let fillings = wall.as_ref().map_or(vec![], |wall| openings(w, id, s, wall, body, place, product));
    quantities(w, id, s, class.2, product);
    Made { product, fillings, class }
}

/// 断面と押し出しで表せる部材の形：(置く位置, 表し方, 形)。表せなければ、形は空。
/// center は、階の床から測った部材の中心（mm）。
fn swept(w: &mut Writer, e: &Element, t: &Type, s: &Solid, wall: Option<&Wall>, storey: Ref, center: DVec3) -> (Option<Ref>, &'static str, Vec<Ref>) {
    let (x, y) = (s.rot * DVec3::X, s.rot * DVec3::Y);
    let half = s.half.as_dvec3() * 1000.0;
    // 両端を直角に切った、まっすぐな線材か
    let straight = match &s.params {
        None => true,
        Some((Kind::Solid, p)) => p[3] == 0.0 && p[5] == 0.0 && p[6] == 0.0,
        _ => false,
    };
    let (mut place, mut kind, mut items) = (None, "SweptSolid", vec![]);
    match (&e.body, wall) {
        (Body::Member { .. }, _) if straight => {
            // 部材の軸を z、断面の幅を x に向ける
            place = Some(w.placement(Some(storey), center - x * half.x, x, y));
            let p = section_profile(w, &t.section);
            items.push(w.extrude(p, DVec3::ZERO, half.x * 2.0));
        }
        (Body::Member { .. }, _) if oblique(s, t).is_some() => {
            // 勾配のある部材は、鉛直な面に置いた断面を、勾配に沿って押し出す
            let (len, cos) = oblique(s, t).unwrap_or((1.0, 1.0));
            let level = DVec3::new(x.x, x.y, 0.0) / cos;
            place = Some(w.placement(Some(storey), center - x * len / 2.0, level, y));
            let (b, h) = t.section.size();
            let p = section_profile(w, &Section::Rect { b, h: h / cos });
            let a = w.axes(DVec3::ZERO, DVec3::Z, DVec3::X);
            let d = w.direction(DVec3::new(0.0, x.z, cos));
            items.push(w.add(format!("IFCEXTRUDEDAREASOLID(#{p},#{a},#{d},{})", real(len))));
        }
        (_, Some(wall)) => {
            let (l0, l1) = (wall.line[0].2, wall.line[wall.line.len() - 1].2);
            let ends = wall.ends();
            let ring = if ends.is_empty() { wall.outline(l0, l1, wall.thick / 2.0) } else {
                // 両端を余分に延ばした壁を、角の面で切る
                let more = wall.thick * 3.0 + wall.lean.iter().fold(0.0, |a: f64, v| a.max(v.abs())) * wall.height + 0.1;
                let (x0, x1) = (wall.line[0].0.x - more, wall.line[wall.line.len() - 1].0.x + more);
                let (y, t) = (wall.line[0].0.y, wall.thick / 2.0);
                [(x0, -t), (x1, -t), (x1, t), (x0, t)].map(|(x, d)| DVec2::new(x, y + d) * 1000.0).to_vec()
            };
            let p = w.profile(&[ring]);
            let mut solid = wall.raise(w, p, DVec3::Z * -half.z, wall.height * 1000.0);
            for (o, n) in ends {
                let a = w.axes(o, n, n.any_orthonormal_vector());
                let plane = w.add(format!("IFCPLANE(#{a})"));
                let space = w.add(format!("IFCHALFSPACESOLID(#{plane},.F.)"));
                solid = w.add(format!("IFCBOOLEANCLIPPINGRESULT(.DIFFERENCE.,#{solid},#{space})"));
                kind = "Clipping";
            }
            items.push(solid);
        }
        (Body::Slab { outline, holes, slope: [0.0, 0.0], .. }, _) => {
            // 平面の座標をそのまま使うと、相手のソフトで輪郭を編集しやすい
            let mid = (s.center * 1000.0).truncate();
            let rings: Vec<Vec<DVec2>> = std::iter::once(outline).chain(holes).map(|r| {
                let mut r: Vec<DVec2> = r.iter().map(|p| DVec2::from(*p) - mid).collect();
                if crate::roof::area(&r) < 0.0 { r.reverse(); }
                r
            }).collect();
            let p = w.profile(&rings);
            items.push(w.extrude(p, DVec3::Z * -half.z, half.z * 2.0));
        }
        (Body::Slab { outline, holes, slope, .. }, _) => {
            // 傾いた板は、傾いた面に描いた輪郭を鉛直に押し出す
            let g = DVec2::from(*slope);
            let n = DVec3::new(-g.x, -g.y, 1.0).normalize();
            let x = DVec3::new(1.0, 0.0, g.x).normalize();
            let y = n.cross(x);
            let mid = (s.center * 1000.0).truncate();
            let rings: Vec<Vec<DVec2>> = std::iter::once(outline).chain(holes).map(|r| {
                let mut r: Vec<DVec2> = r.iter().map(|p| DVec2::from(*p) - mid).map(|p| p.extend(g.dot(p))).map(|p| DVec2::new(p.dot(x), p.dot(y))).collect();
                if crate::roof::area(&r) < 0.0 { r.reverse(); }
                r
            }).collect();
            // 半分の厚さは、外接する箱から勾配による高低差を除いた値
            let thick = t.section.size().0 * (1.0 + g.length_squared()).sqrt();
            let p = w.profile(&rings);
            let a = w.axes(DVec3::Z * -thick / 2.0, n, x);
            let d = w.direction(DVec3::new(x.z, y.z, n.z));
            items.push(w.add(format!("IFCEXTRUDEDAREASOLID(#{p},#{a},#{d},{})", real(thick))));
        }
        _ => {}
    }
    (place, kind, items)
}

/// 壁の開口と、そこに入る建具。戻り値は建具。
fn openings(w: &mut Writer, id: Id, s: &Solid, wall: &Wall, body: Ref, place: Ref, product: Ref) -> Vec<Ref> {
    let half = s.half.as_dvec3() * 1000.0;
    let mut fillings = vec![];
    for (k, h) in wall.holes.iter().enumerate() {
        let key = (id as u64) << 16 | k as u64;
        // 壁より少し厚くし、面が重なって切り残しが出るのを防ぐ
        let p = w.profile(&[wall.outline(h[0], h[2], wall.thick / 2.0 + 0.02)]);
        let solid = wall.raise(w, p, DVec3::Z * (h[1] * 1000.0 - half.z), (h[3] - h[1]) * 1000.0);
        let shape = w.shape(body, "SweptSolid", &[solid]);
        let at = w.placement(Some(place), DVec3::ZERO, DVec3::Z, DVec3::X);
        let g = w.guid("opening", key);
        let opening = w.add(format!("IFCOPENINGELEMENT({g},$,{},$,$,#{at},#{shape},$,.OPENING.)", text("開口")));
        w.relate("IFCRELVOIDSELEMENT", "void", key, format!("#{product},#{opening}"));
        let fill = Fill::ALL.iter().map(|f| f.0).find(|f| *f as u32 == h[4] as u32 % 16).unwrap_or_default();
        let Some((_, params)) = s.params.as_ref().filter(|_| fill != Fill::Open) else { continue };
        // 同じ壁で、この開口だけを持つ形を作り、建具の部分を取り出す
        let start = params.len() - wall.holes.len() * 5;
        let mut one = params[..start].to_vec();
        one[if wall.lean == [0.0; 3] { start - 1 } else { start - 4 }] = 1.0;
        one.extend_from_slice(&params[start + k * 5..start + k * 5 + 5]);
        let mesh = geometry::build(Kind::Panel, &one);
        let mut parts = vec![];
        for mat in (1..geometry::MATERIALS).filter(|m| *m != geometry::INNER) {
            let (rgb, clear, name) = match mat {
                geometry::FRAME => (FRAME_RGB, 0.0, "枠"),
                GLASS => (GLASS_RGB, 0.6, "ガラス"),
                DOOR => (DOOR_RGB, 0.0, "扉"),
                geometry::CHROME => (rgb_of(43), 0.0, "金物"),
                m => (rgb_of(crate::palette::of_material(m)), if geometry::is_clear(m) { 0.4 } else { 0.0 }, "建具"),
            };
            if let Some(i) = w.faces(&mesh, |m| m == mat) {
                w.paint(i, name, rgb, clear);
                parts.push(i);
            }
        }
        let shape = w.shape(body, "Tessellation", &parts);
        let at = w.placement(Some(at), DVec3::ZERO, DVec3::Z, DVec3::X);
        let (height, width) = (real((h[3] - h[1]) * 1000.0), real((h[2] - h[0]) * 1000.0));
        let g = w.guid("filling", key);
        let label = text(fill.label());
        let filling = if fill.is_window() {
            w.add(format!("IFCWINDOW({g},$,{},$,$,#{at},#{shape},$,{height},{width},.WINDOW.,.NOTDEFINED.,$)", label))
        } else {
            // 吊元は、開く側から見た左右で表す
            let left = (h[4] as u32 / 16 & 1 == 1) == (h[4] as u32 / 16 & 2 == 2);
            let how = match fill {
                Fill::DoubleDoor => "DOUBLE_DOOR_SINGLE_SWING",
                Fill::SlideDoor => "SLIDING_TO_LEFT",
                Fill::Shutter => "ROLLINGUP",
                Fill::Folding => "FOLDING_TO_LEFT",
                _ if left => "SINGLE_SWING_LEFT",
                _ => "SINGLE_SWING_RIGHT",
            };
            w.add(format!("IFCDOOR({g},$,{label},$,$,#{at},#{shape},$,{height},{width},.DOOR.,.{how}.,$)"))
        };
        w.relate("IFCRELFILLSELEMENT", "fill", key, format!("#{opening},#{filling}"));
        fillings.push(filling);
    }
    fillings
}

/// 長さ・面積・体積
fn quantities(w: &mut Writer, id: Id, s: &Solid, set: &str, product: Ref) {
    if set.is_empty() {
        return;
    }
    let mut q = vec![];
    if s.net.length > 0.0 {
        q.push(w.share(format!("IFCQUANTITYLENGTH('Length',$,$,{},$)", real(s.net.length * 1000.0))));
    }
    if s.net.area > 0.0 {
        let name = if set.contains("Wall") { "NetSideArea" } else { "NetArea" };
        q.push(w.share(format!("IFCQUANTITYAREA('{name}',$,$,{},$)", real(s.net.area))));
    }
    if s.net.volume > 0.0 {
        q.push(w.share(format!("IFCQUANTITYVOLUME('NetVolume',$,$,{},$)", real(s.net.volume))));
    }
    if q.is_empty() {
        return;
    }
    let g = w.guid("quantity", id as u64);
    let set = w.add(format!("IFCELEMENTQUANTITY({g},$,'{set}',$,$,{})", list(&q)));
    w.relate("IFCRELDEFINESBYPROPERTIES", "define", id as u64, format!("(#{product}),#{set}"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::{Template, create};
    use crate::doc::Doc;
    use crate::scene::Scene;
    use std::collections::HashSet;

    #[test]
    fn strings_and_numbers_follow_step_syntax() {
        assert_eq!(text("C1 円柱's"), "'C1 \\X2\\518667F1\\X0\\''s'");
        assert_eq!((real(1.0).as_str(), real(-0.25).as_str(), real(1e-9).as_str()), ("1.", "-0.25", "0."));
    }

    #[test]
    fn references_are_defined_and_ids_are_unique_and_stable() {
        for t in [Template::Home, Template::House, Template::Concrete, Template::Twisted, Template::Villa, Template::Office, Template::Museum] {
            let path = std::env::temp_dir().join(format!("light-bim-ifc-write-{t:?}-{}.lbim", std::process::id()));
            let _ = std::fs::remove_file(&path);
            let mut d = Doc::open(&path).unwrap();
            create(&mut d, t);
            let mut m = Model::default();
            m.rebuild(&d.data, &mut Scene::default());
            let s = written(&d.data, &m, "見本", 42, "2026-12-23T00:00:00");
            assert!(s.is_ascii());
            let mut guids = HashSet::new();
            let mut last = 0;
            for l in s.lines().filter(|l| l.starts_with('#')) {
                let (id, rest) = l.split_once('=').unwrap();
                let id: u32 = id[1..].parse().unwrap();
                assert_eq!(id, last + 1);
                last = id;
                // 参照はすべて、それより前に定義された行を指す
                // 文字列の中の # は参照ではない
                let outside: String = rest.split('\'').step_by(2).collect();
                for r in outside.split('#').skip(1) {
                    let n: u32 = r[..r.find(|c: char| !c.is_ascii_digit()).unwrap()].parse().unwrap();
                    assert!(n > 0 && n < id, "{l}");
                }
                if let Some((_, g)) = rest.split_once("('").filter(|g| !g.0.contains("SURFACESTYLE") && g.1.as_bytes().get(22) == Some(&b'\'')) {
                    assert!(guids.insert(g[..22].to_owned()), "GlobalId が重複: {l}");
                    assert!(g.as_bytes()[0] <= b'3', "{l}");
                }
            }
            assert!(guids.len() > d.data.elements.len());
            assert_eq!(s, written(&d.data, &m, "見本", 42, "2026-12-23T00:00:00"));
            drop(d);
            let _ = std::fs::remove_file(path);
        }
    }
}
