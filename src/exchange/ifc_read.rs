//! IFC を読み込み、編集できる部材に直す。
//!
//! まっすぐな壁・柱・梁と、平らな床・屋根は、断面や厚さを読み取って普通の部材にする。
//! 読み取れない形は、三角形の立体のまま取り込む（移動と回転だけができる）。
//! 色と材料の名前は、ペイント（paint.rs）として、どちらの部材にも引き継ぐ。
//!
//! 全体の流れは read_watched、部材1つの直し方は Tools::convert にある。
//!
//! IFC のファイルでは、1つのものを、番号の付いた1行（Row）で表す。r.text(2) や r.link(5) の数字は、
//! IFC の規格で決まっている属性の順番で、0 から数える。建物の部材では次のようになる。
//! 0 GlobalId、2 名前、4 種類の補足、5 置き場所（ObjectPlacement）、6 形（Representation）、7 タグ、8 細かい種類（PredefinedType。種類によってはない）
//! link は、ほかの行への参照を返す。

use crate::asset::{Asset, Content, Fact, Facts, Shape3};
use crate::build::Items;
use crate::doc::*;
use crate::geometry;
use crate::ifc_geom::{Geo, Log, Origin, Piece, Profile, Reader, Tris};
use crate::ifc_info::{self, Key, Stuff, Told};
use crate::paint::{Paint, Rules, Table};
use crate::path::bulge_through;
use crate::region::Ring;
use crate::roof::{area, simplify};
use crate::step::{File, Ref, Row};
use anyhow::{Context, Result};
use glam::{DAffine3, DMat3, DVec2, DVec3, Vec3};
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};

/// 読み込み方
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// 見るため。窓とドアも、IFC の形のまま取り込む。
    View,
    /// 編集するため。窓とドアを、大きさや種類を変えられる建具に直す。
    Edit,
}

/// 読み込んだ建物。番号は、この中だけの通し番号。
pub struct Imported {
    levels: Vec<Level>,
    grids: Vec<Grid>,
    types: Vec<Type>,
    shapes: Vec<Shape3>,
    /// (符号, 形)。階と符号と素材の番号は、それぞれの一覧での順番。
    elements: Vec<(usize, Body)>,
    rooms: Vec<Room>,
    /// types の paint は、この一覧での順番
    paints: Vec<Paint>,
    site: Site,
    facts: Vec<Fact>,
    /// 部材ごとの、facts での順番
    told: Vec<Vec<u32>>,
    /// 三角形を作った立体の数。同じ形を参照する部材では、1度だけ作る。
    #[cfg(test)]
    built: usize,
    pub report: Vec<String>,
}

impl Imported {
    /// 建物に加える内容にする。同じ内容の符号がすでにあれば、それを使う。
    /// 読み込んだ一覧での順番を、建物の中の番号（Id）に置き換えながら、参照される側から順に加える。
    pub fn items(self, doc: &mut Doc) -> Items {
        let mut items: Items = vec![];
        let mut add = |doc: &mut Doc, i: Item| {
            let id = doc.new_id();
            items.push((id, Some(i)));
            id
        };
        let levels: Vec<Id> = self.levels.into_iter().map(|l| add(doc, Item::Level(l))).collect();
        for g in self.grids {
            add(doc, Item::Grid(g));
        }
        let paints: Vec<Id> = self.paints.into_iter().map(|p| add(doc, Item::Paint(p))).collect();
        add(doc, Item::Site(self.site));
        let mut names: HashSet<String> = doc.data.types.values().map(|t| t.name.clone()).collect();
        let types: Vec<Id> = self
            .types
            .into_iter()
            .map(|mut t| {
                for p in [&mut t.paint, &mut t.inner_paint] {
                    *p = p.map(|k| paints[k as usize]);
                }
                let same = doc.data.types.iter().find(|(_, o)| t.paint.is_none() && t.inner_paint.is_none() && (o.role, o.material, o.section, &o.layers) == (t.role, t.material, t.section, &t.layers) && o.name == t.name);
                if let Some((id, _)) = same {
                    return *id;
                }
                // 同じ名前の別の符号があれば、後ろに番号を付ける
                let base = t.name.clone();
                let mut n = 2;
                while names.contains(&t.name) {
                    t.name = format!("{base} {n}");
                    n += 1;
                }
                names.insert(t.name.clone());
                add(doc, Item::Type(t))
            })
            .collect();
        let name = crate::export::name(&doc.path);
        let shapes: Vec<Id> = self.shapes.into_iter().map(|s| add(doc, Item::Asset(Asset { name: name.clone(), content: Content::Shape(s.into()) }))).collect();
        let mut told = vec![];
        for ((ty, mut body), facts) in self.elements.into_iter().zip(self.told) {
            if let Body::Mesh { shape, .. } = &mut body {
                *shape = shapes[*shape as usize];
            }
            let mut e = Element { ty: types[ty], body };
            e.points_mut().into_iter().for_each(|p| p.level = levels[p.level as usize]);
            let id = add(doc, Item::Element(e));
            told.push((id, facts.iter().map(|k| &self.facts[*k as usize]).collect::<Vec<_>>()));
        }
        if !told.is_empty() {
            add(doc, Item::Asset(Asset { name: "IFCの情報".into(), content: Content::Facts(Facts::new(&told).into()) }));
        }
        for mut r in self.rooms {
            r.level = levels[r.level as usize];
            add(doc, Item::Room(r));
        }
        items
    }
}

/// 部材の種類と、読み込んだときの役割
const CLASSES: [(&str, Role, &str); 46] = [
    ("IFCWALL", Role::Wall, "壁"), ("IFCWALLSTANDARDCASE", Role::Wall, "壁"), ("IFCWALLELEMENTEDCASE", Role::Wall, "壁"),
    ("IFCCOLUMN", Role::Column, "柱"), ("IFCCOLUMNSTANDARDCASE", Role::Column, "柱"),
    ("IFCBEAM", Role::Girder, "梁"), ("IFCBEAMSTANDARDCASE", Role::Girder, "梁"),
    ("IFCMEMBER", Role::Beam, "部材"), ("IFCMEMBERSTANDARDCASE", Role::Beam, "部材"),
    ("IFCSLAB", Role::Floor, "床"), ("IFCSLABSTANDARDCASE", Role::Floor, "床"), ("IFCSLABELEMENTEDCASE", Role::Floor, "床"),
    ("IFCROOF", Role::Roof, "屋根"), ("IFCCOVERING", Role::Ceiling, "仕上げ材"), ("IFCPLATE", Role::Curtain, "パネル"),
    ("IFCFOOTING", Role::Footing, "基礎"), ("IFCPILE", Role::Footing, "杭"), ("IFCCAISSONFOUNDATION", Role::Footing, "基礎"),
    ("IFCSTAIR", Role::Stair, "階段"), ("IFCSTAIRFLIGHT", Role::Stair, "階段"), ("IFCRAMP", Role::Stair, "スロープ"), ("IFCRAMPFLIGHT", Role::Stair, "スロープ"),
    ("IFCRAILING", Role::Railing, "手すり"), ("IFCCURTAINWALL", Role::Curtain, "カーテンウォール"),
    ("IFCDOOR", Role::Wall, "ドア"), ("IFCDOORSTANDARDCASE", Role::Wall, "ドア"), ("IFCWINDOW", Role::Wall, "窓"), ("IFCWINDOWSTANDARDCASE", Role::Wall, "窓"),
    ("IFCFURNITURE", Role::Object, "家具"), ("IFCFURNISHINGELEMENT", Role::Object, "家具"), ("IFCSYSTEMFURNITUREELEMENT", Role::Object, "家具"),
    ("IFCSANITARYTERMINAL", Role::Object, "衛生器具"), ("IFCLIGHTFIXTURE", Role::Object, "照明"), ("IFCFLOWTERMINAL", Role::Object, "設備"),
    ("IFCFLOWSEGMENT", Role::Pipe, "配管・ダクト"), ("IFCFLOWFITTING", Role::Object, "配管・ダクト"), ("IFCPIPESEGMENT", Role::Pipe, "配管"), ("IFCDUCTSEGMENT", Role::Pipe, "ダクト"),
    ("IFCBUILDINGELEMENTPROXY", Role::Object, "その他"), ("IFCBUILDINGELEMENTPART", Role::Object, "部分"), ("IFCGEOGRAPHICELEMENT", Role::Site, "外構"),
    ("IFCTRANSPORTELEMENT", Role::Object, "昇降機"), ("IFCELECTRICAPPLIANCE", Role::Object, "電気器具"), ("IFCSHADINGDEVICE", Role::Curtain, "日よけ"),
    ("IFCSITE", Role::Site, "敷地"),
    // ここにない種類の部材。形があれば、立体のまま読む。
    ("", Role::Object, "その他"),
];

/// 形を持つが、建物の部材ではないもの
const SKIPPED: [&str; 14] = [
    "IFCOPENINGELEMENT", "IFCOPENINGSTANDARDCASE", "IFCVOIDINGFEATURE", "IFCSPACE", "IFCSPATIALZONE", "IFCEXTERNALSPATIALELEMENT", "IFCANNOTATION", "IFCGRID",
    "IFCVIRTUALELEMENT", "IFCBUILDING", "IFCBUILDINGSTOREY", "IFCPROJECT", "IFCPORT", "IFCDISTRIBUTIONPORT",
];

/// CLASSES にない種類のうち、置き場所と形を持つもの
fn others(file: &File) -> Vec<Ref> {
    let known = |k: &str| CLASSES.iter().any(|c| c.0 == k) || SKIPPED.contains(&k) || k.starts_with("IFCREL") || k.starts_with("IFCSTRUCTURAL");
    let shaped = |id: &Ref| file.row(*id).and_then(|r| file.row(r.link(6)?)).is_some_and(|s| s.name == "IFCPRODUCTDEFINITIONSHAPE");
    file.kinds().filter(|k| !known(k)).map(|k| file.of(k)).filter(|l| l.iter().take(20).any(shaped)).flatten().copied().collect()
}

/// 部材1つを読んだ結果
struct Made {
    /// 形と、外側か上の面、内側か下の面の見た目
    bodies: Vec<(Raw, Option<Key>, Option<Key>)>,
    /// 開口に入れて、単独では置かない建具
    hosted: Vec<Ref>,
    log: Log,
    /// 開口があるのに、反映できなかった数
    solid_openings: usize,
}

/// 立体を分けた部分の、三角形と見た目
type Lump = Vec<(Tris, Option<Key>)>;

/// 座標は建物全体での mm
enum Raw {
    Member { a: DVec3, b: DVec3, roll: f64, section: Section },
    /// lean は高さあたりの左へのずれ
    Wall { a: DVec2, b: DVec2, bulge: f64, z: (f64, f64), t: f64, openings: Vec<Opening>, attach: bool, lean: f64 },
    /// at は上面の点
    Slab { at: DVec3, outline: Ring, holes: Vec<Ring>, slope: DVec2, t: f64 },
    /// at を原点に、z 軸まわりに angle 度回した座標での形
    Mesh { at: DVec3, angle: f64, half: f64, parts: Arc<Lump> },
}

/// rules は、前に選び直した、材料と仕上げの対応
pub fn load(path: &Path, how: How, rules: &Rules) -> Result<Imported> {
    load_watched(path, how, rules, &Watch::default())
}

/// 読み込みの進み具合と、中止の指示。読み込むスレッドと画面で共有する。
#[derive(Default)]
pub struct Watch {
    /// 終わった割合（千分率）
    part: AtomicU32,
    stop: AtomicBool,
}

impl Watch {
    pub fn part(&self) -> f32 {
        self.part.load(Relaxed) as f32 / 1000.0
    }
    pub fn cancel(&self) {
        self.stop.store(true, Relaxed);
    }
    fn stopped(&self) -> bool {
        self.stop.load(Relaxed)
    }
    /// 全体の k まで終わったことを書く。中止の指示があれば失敗にする。
    pub(crate) fn at(&self, k: f64) -> Result<()> {
        self.part.fetch_max((k * 1000.0) as u32, Relaxed);
        anyhow::ensure!(!self.stopped(), "読み込みを中止しました");
        Ok(())
    }
}

/// 進み具合を watch に書きながら読む
pub fn load_watched(path: &Path, how: How, rules: &Rules, watch: &Watch) -> Result<Imported> {
    let bytes = std::fs::read(path).with_context(|| format!("{} を読めない", path.display()))?;
    watch.at(PARSE.0)?;
    let file = File::parse_watched(bytes, &|k| watch.at(PARSE.0 + (PARSE.1 - PARSE.0) * k))?;
    let mut i = read_watched(file, how, rules, watch)?;
    i.site.file = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    Ok(i)
}

/// 部材どうしの関係
struct Links {
    /// 部材 → 入っている階や組
    parent: HashMap<Ref, Ref>,
    /// 部材 → 開口
    openings: HashMap<Ref, Vec<Ref>>,
    /// 開口 → 建具
    fills: HashMap<Ref, Ref>,
    /// 部材 → 型
    kinds: HashMap<Ref, Ref>,
}

impl Links {
    /// 関係を表す行を、種類ごとに読む
    fn new(file: &File) -> Links {
        let mut parent: HashMap<Ref, Ref> = HashMap::new();
        for kind in ["IFCRELAGGREGATES", "IFCRELNESTS"] {
            for r in file.of(kind).iter().filter_map(|r| file.row(*r)) {
                if let Some(p) = r.link(4) {
                    parent.extend(r.at(5).links().into_iter().map(|c| (c, p)));
                }
            }
        }
        for r in file.of("IFCRELCONTAINEDINSPATIALSTRUCTURE").iter().filter_map(|r| file.row(*r)) {
            if let Some(s) = r.link(5) {
                parent.extend(r.at(4).links().into_iter().map(|c| (c, s)));
            }
        }
        let mut openings: HashMap<Ref, Vec<Ref>> = HashMap::new();
        for r in file.of("IFCRELVOIDSELEMENT").iter().filter_map(|r| file.row(*r)) {
            if let (Some(e), Some(o)) = (r.link(4), r.link(5)) {
                openings.entry(e).or_default().push(o);
            }
        }
        let fills: HashMap<Ref, Ref> = file.of("IFCRELFILLSELEMENT").iter().filter_map(|r| file.row(*r)).filter_map(|r| Some((r.link(4)?, r.link(5)?))).collect();
        let mut kinds: HashMap<Ref, Ref> = HashMap::new();
        for r in file.of("IFCRELDEFINESBYTYPE").iter().filter_map(|r| file.row(*r)) {
            if let Some(t) = r.link(5) {
                kinds.extend(r.at(4).links().into_iter().map(|e| (e, t)));
            }
        }
        Links { parent, openings, fills, kinds }
    }

    /// 部材が入っている階の、storeys での順番
    fn storey(&self, mut id: Ref, storeys: &[(Ref, String, f64)]) -> Option<usize> {
        for _ in 0..12 {
            id = *self.parent.get(&id)?;
            if let Some(i) = storeys.iter().position(|s| s.0 == id) {
                return Some(i);
            }
        }
        None
    }

    /// 部材の材料。部材に書かれていなければ、型の材料。
    fn stuff<'a>(&self, materials: &'a HashMap<Ref, Stuff>, id: Ref) -> Option<&'a Stuff> {
        materials.get(&id).or_else(|| materials.get(self.kinds.get(&id)?))
    }
}

/// 階：(番号, 名前, 高さ mm)。低い順。
fn storeys(file: &File, g: &Reader) -> Vec<(Ref, String, f64)> {
    let mut list: Vec<(Ref, String, f64)> = file
        .of("IFCBUILDINGSTOREY")
        .iter()
        .filter_map(|i| {
            let r = file.row(*i)?;
            let z = g.placement(r.link(5)).translation.z;
            let z = if z == 0.0 { r.num(9).unwrap_or(0.0) * g.unit } else { z };
            Some((*i, r.text(2).or(r.text(7)).unwrap_or("階").to_owned(), (z * 1000.0).round() / 1000.0))
        })
        .collect();
    list.sort_by(|a, b| a.2.total_cmp(&b.2));
    list
}

/// 通り芯。x か y の向きにまっすぐなものだけを読む。
fn grids(file: &File, g: &Reader, shift: DVec2) -> Vec<Grid> {
    let mut out: Vec<Grid> = vec![];
    for i in file.of("IFCGRID").iter().filter_map(|i| file.row(*i)) {
        let m = g.placement(i.link(5));
        for a in [7, 8, 9].into_iter().flat_map(|k| i.at(k).links()).filter_map(|a| file.row(a)) {
            let p = a.link(1).map_or(vec![], |c| g.curve(c, 0));
            let (Some(p0), Some(p1)) = (p.first(), p.last()) else { continue };
            let (p0, p1) = (m.transform_point3(*p0).truncate() - shift, m.transform_point3(*p1).truncate() - shift);
            let along_y = (p0.x - p1.x).abs() < 1.0;
            if p0.distance(p1) > 1.0 && (along_y || (p0.y - p1.y).abs() < 1.0) {
                let pos = if along_y { p0.x } else { p0.y };
                let grid = Grid { name: a.text(0).unwrap_or("-").into(), along_y, pos: (pos * 1000.0).round() / 1000.0 };
                if !out.iter().any(|o| o.along_y == along_y && (o.pos - grid.pos).abs() < 1.0) {
                    out.push(grid);
                }
            }
        }
    }
    out
}

/// 部屋。level は、床の高さから階を求める。
fn space(file: &File, g: &Reader, id: Ref, shift: DVec2, level: &dyn Fn(f64) -> usize) -> Option<Room> {
    let r = file.row(id)?;
    let m = g.placement(r.link(5));
    let (at, outline) = g.body(r.link(6)?, &mut Log::default()).iter().filter_map(|p| plate(&p.geo.moved(&m))).find_map(|s| match s {
        Raw::Slab { at, outline, .. } => Some((at, outline)),
        _ => None,
    })?;
    // 番号と名前が分かれているファイルでは、名前を使う
    let name = r.text(7).or(r.text(2)).unwrap_or("部屋").to_owned();
    let outline = outline.into_iter().map(|p| [0, 1].map(|k| ((p[k] - shift[k]) * 100.0).round() / 100.0)).collect();
    Some(Room { level: level(at.z) as Id, name, outline, ..Room::default() })
}

/// 全体のうち、行を分ける処理、部材を直す処理が占める範囲と、立体を作り終えたとき。梅田の IFC（263MB）でかかった時間の割合による。
const PARSE: (f64, f64) = (0.01, 0.10);
const CONVERT: (f64, f64) = (0.35, 0.63);
const SOLIDS: f64 = 0.70;

#[cfg(test)]
fn read(file: File, how: How, rules: &Rules) -> Result<Imported> {
    read_watched(file, how, rules, &Watch::default())
}

/// IFC を読み、階、通り芯、符号、部材に直す。
///
/// 1. 部材どうしの関係と材料を集める（Links）
/// 2. 部材を1つずつ、壁や床などの形に直す。直せないものは立体にする（convert）
/// 3. 見た目に番号を付け、立体を作る（dress）
/// 4. 階からの高さに直し（Floors）、同じものどうしで符号をまとめて（Types）、部材にする
fn read_watched(file: File, how: How, rules: &Rules, watch: &Watch) -> Result<Imported> {
    let g = Reader::new(&file);
    let links = Links::new(&file);
    let materials = ifc_info::materials(&file, &g);
    let storeys = storeys(&file, &g);
    let found = convert(&file, &g, &links, &materials, how, watch)?;

    let mut levels: Vec<Level> = storeys.iter().map(|s| Level { name: s.1.clone(), z: s.2 }).collect();
    if levels.is_empty() {
        levels.push(Level { name: "1F".into(), z: 0.0 });
    }
    let floors = Floors { zs: levels.iter().map(|l| l.z).collect(), shift: away(&found) };
    let site = ifc_info::site(&file);
    let Dressed { marks, paints, mut solids } = dress(&found, rules, &site.project);
    watch.at(SOLIDS)?;

    let (mut types, mut tally, mut info) = (Types::default(), Tally::default(), Told::new(&file, g.unit));
    let (mut elements, mut told) = (vec![], vec![]);
    let hosted: HashSet<Ref> = found.iter().flat_map(|f| f.made.hosted.iter().copied()).collect();
    let mut marks = marks.into_iter();
    let total = found.len();
    for (n, Found { id, class, row, made }) in found.into_iter().enumerate() {
        if n % 1024 == 0 {
            watch.at(SOLIDS + (1.0 - SOLIDS) * n as f64 / total as f64)?;
        }
        let marks: Vec<Mark> = marks.by_ref().take(made.bodies.len()).collect();
        tally.trouble(made.log, made.solid_openings);
        if hosted.contains(&id) || made.bodies.is_empty() {
            continue;
        }
        let (class, role, label) = CLASSES[class];
        let kind = links.kinds.get(&id).copied();
        let kind_row = kind.and_then(|t| file.row(t));
        let stuff = links.stuff(&materials, id);
        let facts = info.gather(id, &row, label, kind.zip(kind_row.as_ref()), stuff);
        let name = kind_row.as_ref().and_then(|t| t.text(2)).or(row.text(2)).unwrap_or(label);
        let role = refine(role, class, &row, kind_row.as_ref());
        let known = stuff.map(Stuff::name).as_deref().and_then(guess);
        let home = links.storey(id, &storeys);
        for ((raw, ..), mark) in made.bodies.into_iter().zip(marks) {
            // 立体のままの部材は、種類と、主な材料ごとに1つの符号にまとめる
            let (shape, [look, inner]) = match mark {
                Mark::Solid(i) => { let (shape, main) = solids.place(i); (Some(shape), [main, None]) }
                Mark::Paint(looks) => (None, looks),
            };
            tally.count(label, shape.is_some());
            let (role, section, body) = floors.body(raw, role, home, shape);
            let (name, role, material) = if shape.is_some() {
                (format!("取込 {label}"), role, Material::Panel)
            } else {
                (name.to_owned(), if role == Role::Curtain { Role::Wall } else { role }, usual(section, role))
            };
            // 塗り分けられない形では、内側の見た目を使わない
            let inner = inner.filter(|_| inner != look && matches!(body, Body::Wall { .. } | Body::Slab { .. }));
            let ty = Type { name, role, material: known.unwrap_or(material), section, paint: look.map(|p| p as Id), inner_paint: inner.map(|p| p as Id), ..Default::default() };
            elements.push((types.find(ty), body));
            told.push(facts.clone());
        }
    }

    let shift = floors.shift;
    let level = |id: Ref, z: f64| links.storey(id, &storeys).unwrap_or_else(|| floors.under(z));
    let rooms = file.of("IFCSPACE").iter().filter_map(|i| space(&file, &g, *i, shift, &|z| level(*i, z))).collect();
    let mut out = Imported {
        levels, grids: grids(&file, &g, shift), types: types.list, shapes: solids.shapes, elements, rooms, paints, site, facts: info.facts, told, report: vec![],
        #[cfg(test)]
        built: solids.list.len(),
    };
    out.report = tally.report(&out, shift);
    anyhow::ensure!(out.elements.len() + out.rooms.len() + out.grids.len() > 0, "IFCの中に、読める部材がない");
    watch.at(1.0)?;
    Ok(out)
}

/// 形に直した部材
struct Found {
    id: Ref,
    /// CLASSES での順番
    class: usize,
    row: Row,
    made: Made,
}

/// すべての部材を、並列に形へ直す。番号の順に並べる。
fn convert(file: &File, g: &Reader, links: &Links, materials: &HashMap<Ref, Stuff>, how: How, watch: &Watch) -> Result<Vec<Found>> {
    let mut products: Vec<(Ref, usize)> = CLASSES.iter().enumerate().flat_map(|(k, c)| file.of(c.0).iter().map(move |i| (*i, k))).collect();
    products.extend(others(file).into_iter().map(|i| (i, CLASSES.len() - 1)));
    products.sort_unstable();
    let roofed = file.of("IFCSLAB").iter().chain(file.of("IFCROOF")).any(|i| file.row(*i).is_some_and(|r| r.name == "IFCROOF" || r.text(8) == Some("ROOF")));
    let stuff = |id: &Ref| links.stuff(materials, *id);
    let same = Same::new(file, g, &products, &stuff);
    let ops = Tools { file, g, links, same: &same, roofed, how };
    let count = AtomicUsize::new(0);
    let found = products.par_iter().filter_map(|(id, class)| {
        let n = count.fetch_add(1, Relaxed);
        if n % 64 == 0 && watch.at(CONVERT.0 + (CONVERT.1 - CONVERT.0) * n as f64 / products.len() as f64).is_err() || watch.stopped() {
            return None;
        }
        let row = file.row(*id)?;
        let made = ops.convert(*id, CLASSES[*class].1, &row, stuff(id).unwrap_or(&Stuff::default()));
        Some(Found { id: *id, class: *class, row, made })
    }).collect();
    watch.at(CONVERT.1)?;
    Ok(found)
}

/// 測量座標のように遠く離れた建物を、原点の近くへ寄せる距離。近ければ 0。
fn away(found: &[Found]) -> DVec2 {
    let lo = found.iter().flat_map(|f| &f.made.bodies).map(|b| match &b.0 {
        Raw::Member { a, b, .. } => a.min(*b).truncate(),
        Raw::Wall { a, b, .. } => a.min(*b),
        Raw::Slab { outline, .. } => outline.iter().fold(DVec2::MAX, |l, p| l.min((*p).into())),
        Raw::Mesh { at, half, .. } => at.truncate() - *half,
    }).fold(DVec2::MAX, DVec2::min);
    if lo.abs().max_element() > 1e6 && lo.x < f64::MAX { (lo / 1000.0).floor() * 1000.0 } else { DVec2::ZERO }
}

/// 部材の形1つの見た目
enum Mark {
    /// 外側か上の面、内側か下の面の、見た目の番号
    Paint([Option<usize>; 2]),
    /// 立体のままの形の、Solids::list での順番
    Solid(usize),
}

/// 見た目に番号を付けた結果
struct Dressed {
    /// found の形と同じ順
    marks: Vec<Mark>,
    paints: Vec<Paint>,
    solids: Solids,
}

/// 見た目の組に番号を付けてから、立体を並列に作る。同じ三角形を使う部材は、1つの立体にまとめる。
fn dress(found: &[Found], rules: &Rules, project: &str) -> Dressed {
    let mut table = Table::new(rules, project);
    let mut paint = |k: &Option<Key>| k.as_ref().map(|k| table.add(&k.name, k.rgb, k.choice));
    // 立体ごとの、三角形と、その部分ごとの見た目
    let mut lumps: Vec<(&Lump, Vec<Option<usize>>)> = vec![];
    let mut seen: HashMap<*const Lump, usize> = HashMap::new();
    let marks = found.iter().flat_map(|f| &f.made.bodies).map(|(raw, a, b)| match raw {
        Raw::Mesh { parts, .. } => Mark::Solid(*seen.entry(Arc::as_ptr(parts)).or_insert_with(|| {
            lumps.push((parts, parts.iter().map(|p| paint(&p.1)).collect()));
            lumps.len() - 1
        })),
        _ => Mark::Paint([paint(a), paint(b)]),
    }).collect();
    let paints = table.list;
    let list = lumps.par_iter().map(|(parts, slots)| {
        let s = shape(parts, |k| slots[k].map_or(geometry::BASE, |p| paints[p].slot));
        Solid { key: s.key(), shape: Some(s), at: 0, main: main_paint(parts, slots, |p| paints[p].clear()) }
    }).collect();
    Dressed { marks, paints, solids: Solids { list, shapes: vec![], known: HashMap::new() } }
}

/// 三角形にした立体
struct Solid {
    key: u64,
    /// 初めて置くときに、Solids::shapes へ移す
    shape: Option<Shape3>,
    /// shapes での順番
    at: usize,
    /// いちばん広い面の見た目
    main: Option<usize>,
}

/// 作った立体と、そのうち部材が使う形の一覧
struct Solids {
    list: Vec<Solid>,
    shapes: Vec<Shape3>,
    /// 形の中身から求めた値 → shapes での順番
    known: HashMap<u64, usize>,
}

impl Solids {
    /// i 番目の立体を使う部材の、形の番号と見た目。元が別でも、できた形が同じなら共有する。
    fn place(&mut self, i: usize) -> (usize, Option<usize>) {
        let s = &mut self.list[i];
        if let Some(shape) = s.shape.take() {
            s.at = *self.known.entry(s.key).or_insert_with(|| {
                self.shapes.push(shape);
                self.shapes.len() - 1
            });
        }
        (s.at, s.main)
    }
}

/// 階の高さと、建物全体を原点へ寄せる距離
struct Floors {
    zs: Vec<f64>,
    shift: DVec2,
}

impl Floors {
    /// 高さ z より下にある、いちばん近い階
    fn under(&self, z: f64) -> usize {
        self.zs.iter().rposition(|l| *l <= z).unwrap_or(0)
    }

    /// 階 l からの高さで表した点
    fn on(&self, p: DVec3, l: usize) -> Point {
        let round = |v: f64| (v * 1000.0).round() / 1000.0;
        Point { x: round(p.x - self.shift.x), y: round(p.y - self.shift.y), level: l as Id, dz: round(p.z - self.zs[l]) }
    }

    /// 高さは属する階 home からの差で表す。ちょうど別の階の高さなら、その階を基準にする。
    fn point(&self, p: DVec3, home: Option<usize>) -> Point {
        self.on(p, self.zs.iter().position(|l| (l - p.z).abs() < 0.5).or(home).unwrap_or_else(|| self.under(p.z + 1.0)))
    }

    fn ring(&self, r: Ring) -> Ring {
        r.into_iter().map(|p| [0, 1].map(|k| ((p[k] - self.shift[k]) * 100.0).round() / 100.0)).collect()
    }

    /// 読み取った形を部材にする。役割は、形に合わせて直すことがある。shape は、立体のままの部材が使う形の番号。
    fn body(&self, raw: Raw, role: Role, home: Option<usize>, shape: Option<usize>) -> (Role, Section, Body) {
        // 部材の基準になる点は、属する階が分かれば、いつもその階からの高さで表す
        let base = |p: DVec3| home.map_or_else(|| self.point(p, None), |h| self.on(p, h));
        match raw {
            Raw::Member { a, b, roll, section } => {
                let (flat, rise) = ((b - a).truncate().length(), (b.z - a.z).abs());
                let up = flat < 1.0;
                let role = if !up && role == Role::Column && flat > rise { Role::Girder } else { role };
                (role, section, Body::Member { a: base(a), b: if up { self.point(b, home) } else { base(b) }, roll, align: Align::Center, bulge: 0.0, arch: 0.0 })
            }
            Raw::Wall { a, b, bulge, z, t, openings, attach, lean } => {
                let top = self.point(a.extend(z.1), home);
                let lean = (lean.atan().to_degrees() * 1e4).round() / 1e4;
                (role, Section::Plate { t }, Body::Wall { a: base(a.extend(z.0)), b: base(b.extend(z.0)), top, offset: 0.0, openings, bulge, attach, lean })
            }
            Raw::Slab { at, outline, holes, slope, t } => {
                let role = if role == Role::Object { Role::Site } else { role };
                let holes = holes.into_iter().map(|h| self.ring(h)).collect();
                (role, Section::Plate { t }, Body::Slab { at: base(at), outline: self.ring(outline), holes, slope: slope.into() })
            }
            Raw::Mesh { at, angle, .. } => {
                (role, Section::Block { w: 1000.0, d: 1000.0, h: 1000.0 }, Body::Mesh { at: base(at), angle, flip: false, shape: shape.unwrap_or(0) as Id, cuts: vec![] })
            }
        }
    }
}

/// 読み込んだ部材の符号
#[derive(Default)]
struct Types {
    list: Vec<Type>,
    /// 名前と中身 → list での順番
    keys: HashMap<String, usize>,
    names: HashSet<String>,
    /// 同じ名前に付けた、最後の番号
    last: HashMap<String, usize>,
}

impl Types {
    /// 中身が同じ符号の番号。なければ加える。同じ名前でも寸法などが違えば、別の符号にして番号を付ける。
    fn find(&mut self, t: Type) -> usize {
        let key = format!("{}|{:?}|{:?}|{}|{:?}|{:?}", t.name, t.role, t.material, t.section.label(), t.paint, t.inner_paint);
        if let Some(i) = self.keys.get(&key) {
            return *i;
        }
        let mut name = t.name.clone();
        while self.names.contains(&name) {
            let n = self.last.entry(t.name.clone()).or_insert(1);
            *n += 1;
            name = format!("{} {n}", t.name);
        }
        self.names.insert(name.clone());
        self.keys.insert(key, self.list.len());
        self.list.push(Type { name, ..t });
        self.list.len() - 1
    }
}

/// 読み込みの報告に書く数
#[derive(Default)]
struct Tally {
    /// 種類ごとの、編集できる部材と、立体のままの部材の数
    kinds: BTreeMap<&'static str, (usize, usize)>,
    /// 読めなかった形と、その数
    miss: BTreeMap<String, usize>,
    /// 開口をあけられなかった数と、直してから切った立体の数
    blocked: usize,
    healed: usize,
}

impl Tally {
    fn trouble(&mut self, log: Log, blocked: usize) {
        self.blocked += blocked;
        self.healed += log.healed;
        log.miss.into_iter().for_each(|w| *self.miss.entry(w).or_default() += 1);
    }

    fn count(&mut self, label: &'static str, solid: bool) {
        let c = self.kinds.entry(label).or_default();
        *if solid { &mut c.1 } else { &mut c.0 } += 1;
    }

    /// 画面とコマンドに表示する文。shift は、原点へ寄せた距離。
    fn report(&self, i: &Imported, shift: DVec2) -> Vec<String> {
        let total = |k: fn(&(usize, usize)) -> usize| self.kinds.values().map(k).sum::<usize>();
        let list = |k: fn(&(usize, usize)) -> usize| self.kinds.iter().filter(|c| k(c.1) > 0).map(|c| format!("{} {}", c.0, k(c.1))).collect::<Vec<_>>().join("、");
        let mut out = vec![
            format!("階 {}、通り芯 {}、部屋 {}", i.levels.len(), i.grids.len(), i.rooms.len()),
            format!("編集できる部材 {}個（{}）", total(|c| c.0), list(|c| c.0)),
        ];
        if total(|c| c.1) > 0 {
            out.push(format!("立体のまま取り込んだ部材 {}個（{}）", total(|c| c.1), list(|c| c.1)));
        }
        if !i.paints.is_empty() {
            let found = i.paints.iter().filter(|p| p.choice != crate::paint::PLAIN).count();
            out.push(format!("色と材料 {}種（名前から仕上げを選んだもの {found}種）", i.paints.len()));
        }
        if self.blocked > 0 {
            out.push(format!("開口をあけられなかった壁や床 {}個", self.blocked));
        }
        if self.healed > 0 {
            out.push(format!("隙間や重なりを直してから切った立体 {}個", self.healed));
        }
        if !self.miss.is_empty() {
            out.push(format!("読めなかった形：{}", self.miss.iter().map(|(k, n)| format!("{k} {n}")).collect::<Vec<_>>().join("、")));
        }
        if shift != DVec2::ZERO {
            out.push(format!("原点から遠い座標だったので、x を {:.0}m、y を {:.0}m ずらしました", -shift.x / 1000.0, -shift.y / 1000.0));
        }
        out
    }
}

/// 材料が分からないときに、断面と役割から選ぶ材料
fn usual(section: Section, role: Role) -> Material {
    match (section, role) {
        (Section::H { .. } | Section::Tube { .. } | Section::Angle { .. } | Section::Channel { .. } | Section::Lip { .. } | Section::Tee { .. }, _) => Material::Steel,
        (_, Role::Beam | Role::Purlin | Role::Rafter | Role::Stud | Role::Brace) => Material::Timber,
        (_, Role::Ceiling | Role::Curtain) => Material::Panel,
        _ => Material::Concrete,
    }
}

/// 材料の名前から、材料の種類を推測する
fn guess(name: &str) -> Option<Material> {
    let n = name.to_lowercase();
    let has = |w: &[&str]| w.iter().any(|w| n.contains(w));
    if has(&["concrete", "コンクリート", "rc", "beton", "mortar"]) {
        Some(Material::Concrete)
    } else if has(&["steel", "鉄", "鋼", "metal", "s235", "s355", "ss400", "sn4"]) {
        Some(Material::Steel)
    } else if has(&["wood", "timber", "木", "spruce", "holz", "杉", "桧"]) {
        Some(Material::Timber)
    } else if has(&["glass", "ガラス"]) {
        Some(Material::Glass)
    } else if has(&["面材", "gypsum", "石こう", "石膏", "board", "合板", "plywood"]) {
        Some(Material::Panel)
    } else {
        None
    }
}

/// PredefinedType から役割を細かく決める
fn refine(role: Role, class: &str, row: &Row, kind: Option<&Row>) -> Role {
    let own = row.text(8).filter(|t| *t != "NOTDEFINED");
    let p = own.or_else(|| kind.and_then(|t| t.text(9))).unwrap_or("");
    match (class, p) {
        (c, "JOIST") if c.starts_with("IFCBEAM") => Role::Beam,
        (c, "PURLIN") if c.starts_with("IFCMEMBER") => Role::Purlin,
        (c, "RAFTER") if c.starts_with("IFCMEMBER") => Role::Rafter,
        (c, "STUD" | "POST") if c.starts_with("IFCMEMBER") => Role::Stud,
        (c, "BRACE") if c.starts_with("IFCMEMBER") => Role::Brace,
        (c, "ROOF") if c.starts_with("IFCSLAB") => Role::Roof,
        (c, "BASESLAB") if c.starts_with("IFCSLAB") => Role::Footing,
        (c, "LANDING") if c.starts_with("IFCSLAB") => Role::Stair,
        ("IFCCOVERING", "FLOORING") => Role::Floor,
        ("IFCCOVERING", "ROOFING") => Role::Roof,
        ("IFCCOVERING", "CLADDING") => Role::Wall,
        ("IFCCOVERING", "MOLDING" | "SKIRTINGBOARD") => Role::Trim,
        _ => role,
    }
}

/// 何か所かで使われている、立体のままの形。中心を原点とし、部材の配置のうち位置だけを除いてある。
struct Common {
    parts: Arc<Lump>,
    /// 元の座標での中心
    mid: DVec3,
    half: f64,
    /// 押し出しの形を含まないか
    plain: bool,
    log: Log,
}

impl Common {
    /// 部材の配置を、鉛直軸まわりの角度と、残りの変換 back に分けて渡す
    fn place(&self, angle: f64, back: &DAffine3) -> Raw {
        let at = DAffine3::from_rotation_z(angle.to_radians()).transform_point3(self.mid + back.translation);
        Raw::Mesh { at, angle, half: self.half, parts: self.parts.clone() }
    }
}

/// 同じ形を参照する部材を先に探し、三角形を1度だけ作っておく。
/// 木や照明のように同じ部品が数千個ある建物では、部材ごとに作ると、時間もメモリも部材の数だけ増える。
struct Same {
    list: Vec<Option<Common>>,
    /// 部材 → list での順番
    of: HashMap<Ref, usize>,
}

impl Same {
    /// 2つ以上の部材が使う形を探し、それぞれ1度だけ三角形にする。stuff は、部材の材料を返す関数。
    fn new<'a>(file: &File, g: &Reader, products: &[(Ref, usize)], stuff: &(impl Fn(&Ref) -> Option<&'a Stuff> + Sync)) -> Same {
        // 形の元、位置を除いた配置、材料がすべて等しければ、立体も等しい
        type Id = (Vec<Origin>, [u64; 9], String);
        let ids: Vec<Option<(Ref, Ref, Id)>> = products.par_iter().map(|(id, _)| {
            let row = file.row(*id)?;
            let shape = row.link(6)?;
            let turn = upright(&g.placement(row.link(5))).1.matrix3;
            let origin = g.origin(shape);
            (!origin.is_empty()).then(|| (*id, shape, (origin, turn.to_cols_array().map(|v| (v + 0.0).to_bits()), format!("{:?}", stuff(id)))))
        }).collect();
        let mut groups: HashMap<&Id, Vec<(Ref, Ref)>> = HashMap::new();
        for (id, shape, key) in ids.iter().flatten() {
            groups.entry(key).or_default().push((*id, *shape));
        }
        let groups: Vec<(&Id, Vec<(Ref, Ref)>)> = groups.into_iter().filter(|g| g.1.len() > 1).collect();
        let of = groups.iter().enumerate().flat_map(|(k, g)| g.1.iter().map(move |i| (i.0, k))).collect();
        let list = groups.par_iter().map(|(key, members)| {
            let (id, shape) = members[0];
            let mut log = Log::default();
            let turn = DAffine3::from_mat3(DMat3::from_cols_array(&key.1.map(f64::from_bits)));
            let body = g.body(shape, &mut log);
            let plain = body.iter().all(|p| matches!(p.geo, Geo::Mesh(_)));
            let (parts, mid, half) = centered(lump(&body, &turn, stuff(&id).unwrap_or(&Stuff::default()), g))?;
            Some(Common { parts, mid, half, plain, log })
        }).collect();
        Same { list, of }
    }

    fn get(&self, id: Ref) -> Option<&Common> {
        self.list[*self.of.get(&id)?].as_ref()
    }
}

/// 部材の配置を、鉛直軸まわりの角度（度）と、残りの変換に分ける。
/// 斜めに置いた部材は、回す前の形で持つ。同じ形を共有でき、板や木目の向きもそろう。
fn upright(place: &DAffine3) -> (f64, DAffine3) {
    let (x, up) = (place.matrix3.x_axis, place.matrix3.z_axis.normalize_or_zero().z);
    let angle = if up > 0.9999 { (x.y.atan2(x.x).to_degrees() * 1e6).round() / 1e6 } else { 0.0 };
    let mut back = DAffine3::from_rotation_z(-angle.to_radians()) * *place;
    // IFC の向きは小数6桁ほどなので、戻してもわずかに傾きが残る。残りを消して、向きの違う同じ部品の形を一致させる。
    if back.matrix3.abs_diff_eq(DMat3::IDENTITY, 1e-5) {
        back.matrix3 = DMat3::IDENTITY;
    }
    (angle, back)
}

/// 形を m で動かして三角形にし、見た目を付ける
fn lump(list: &[Piece], m: &DAffine3, stuff: &Stuff, g: &Reader) -> Lump {
    list.iter().map(|p| (p.geo.moved(m).tris(), stuff.keys(p.color, &g.skins, false).0)).collect()
}

struct Tools<'a> {
    file: &'a File,
    g: &'a Reader<'a>,
    links: &'a Links,
    same: &'a Same,
    /// 屋根があるか
    roofed: bool,
    how: How,
}

impl Tools<'_> {
    /// 部材1つを、編集できる形に直す。直せない形は、立体のまま取り込む。
    ///
    /// 1. 家具や建具など、立体のまま取り込むと決まっていて、同じ形をほかの部材も使うものは、共有の形を置いて終える
    /// 2. 形を、壁（wall、panel）、線材（member）、板（plate）のどれかとして読む
    /// 3. 部材の形をすべて読めたら、開口を建具や穴として入れて終える
    /// 4. 1つでも読めない形があれば、開口を引き算した立体にする
    fn convert(&self, id: Ref, role: Role, row: &Row, stuff: &Stuff) -> Made {
        let mut m = Made { bodies: vec![], hosted: vec![], log: Log::default(), solid_openings: 0 };
        let Some(shape) = row.link(6) else { return m };
        let place = self.g.placement(row.link(5));
        let (angle, back) = upright(&place);
        let holes = self.links.openings.get(&id).map_or(&[][..], Vec::as_slice);
        let same = self.same.get(id).filter(|_| holes.is_empty());
        let fitting = row.name.starts_with("IFCDOOR") || row.name.starts_with("IFCWINDOW");
        let lumped = matches!(role, Role::Object | Role::Site | Role::Railing | Role::Stair) && row.text(8) != Some("LANDING");
        // 種類のない部材でも、水平に広がる薄い板なら、舗装や地盤として読む
        let named = row.name == "IFCBUILDINGELEMENTPROXY" || row.name == "IFCGEOGRAPHICELEMENT";
        // 立体のまま取り込むと決まっている部材は、共有する形を置くだけで済む
        if let Some(c) = same.filter(|c| fitting || lumped && (c.plain || !named)) {
            m.log = c.log.clone();
            m.bodies.push((c.place(angle, &back), None, None));
            return m;
        }
        let list = self.g.body(shape, &mut m.log);
        let world: Vec<Piece> = list.iter().map(|p| Piece { geo: p.geo.moved(&place), ..p.clone() }).collect();
        if world.is_empty() {
            return m;
        }
        let mut done = vec![];
        let ground = |p: &Piece| {
            plate(&p.geo).filter(|r| named && matches!(r, Raw::Slab { outline, t, slope, .. } if *slope == DVec2::ZERO && *t < 500.0 && crate::region::size(outline) > 0.1e6))
        };
        for p in world.iter().filter(|_| !fitting) {
            let raw = match role {
                _ if lumped => ground(p),
                Role::Wall => wall(p).or_else(|| panel(p, &place)),
                Role::Footing if row.text(8) == Some("STRIP_FOOTING") => wall(p).or_else(|| panel(p, &place)),
                Role::Column | Role::Girder | Role::Beam | Role::Footing | Role::Trim | Role::Pipe => member(p).or_else(|| plate(&p.geo)),
                Role::Ceiling if matches!(row.text(8), Some("MOLDING" | "SKIRTINGBOARD")) => member(p).or_else(|| plate(&p.geo)),
                Role::Curtain => None,
                _ => plate(&p.geo),
            };
            match raw {
                Some(r) => done.push(r),
                None => break,
            }
        }
        // 上端を屋根に合わせる壁は、屋根がなければ形が決まらない
        let loose = !self.roofed && done.iter().any(|r| matches!(r, Raw::Wall { attach: true, .. }));
        // 一部でも読み取れない形があれば、全体を立体のまま取り込む
        if done.len() == world.len() && !loose {
            for o in holes {
                if !self.open(*o, &mut done, &mut m.hosted) {
                    m.solid_openings += 1;
                }
            }
            // 層は、壁では部材の y 軸、床では z 軸の向きに並ぶ
            let y = place.matrix3.y_axis.truncate();
            m.bodies = done.into_iter().zip(&world).map(|(r, p)| {
                let flip = match &r {
                    Raw::Wall { a, b, .. } => (*b - *a).perp().dot(y) > 0.0,
                    _ => false,
                };
                let (a, b) = stuff.keys(p.color, &self.g.skins, flip);
                (r, a, b)
            }).collect();
            return m;
        }
        if let Some(c) = same {
            m.bodies.push((c.place(angle, &back), None, None));
            return m;
        }
        // 開口は、部材の座標のまま引く。斜めに置いた部材でも、丸めの誤差が増えない。
        let mut list = list;
        let inverse = place.inverse();
        let mut blocked = false;
        for o in holes.iter().filter_map(|o| self.file.row(*o)) {
            let to = inverse * self.g.placement(o.link(5));
            let mut miss = Log::default();
            let tools: Vec<Tris> = o.link(6).map_or(vec![], |s| self.g.body(s, &mut miss)).iter().map(|p| p.geo.moved(&to).tris()).collect();
            blocked |= tools.is_empty() || !miss.miss.is_empty();
            m.log.healed += miss.healed;
            for p in &mut list {
                blocked |= !p.cut(&tools, false, &mut m.log);
            }
        }
        m.solid_openings += blocked as usize;
        let whole = centered(lump(&list, &DAffine3::from_mat3(back.matrix3), stuff, self.g));
        m.bodies.extend(whole.map(|(parts, mid, half)| (Common { parts, mid, half, plain: true, log: Log::default() }.place(angle, &back), None, None)));
        m
    }

    /// 開口を、壁なら建具、床なら穴として入れる
    fn open(&self, id: Ref, list: &mut [Raw], hosted: &mut Vec<Ref>) -> bool {
        let Some(row) = self.file.row(id) else { return false };
        let place = self.g.placement(row.link(5));
        let mut miss = Log::default();
        let cut: Vec<Geo> = row.link(6).map_or(vec![], |s| self.g.body(s, &mut miss)).iter().map(|p| p.geo.moved(&place)).collect();
        let points: Vec<DVec3> = cut.iter().flat_map(|g| g.tris().pos).collect();
        if points.is_empty() {
            return false;
        }
        for raw in list {
            match raw {
                Raw::Wall { a, b, bulge, z, openings, t, lean, .. } => {
                    let path = crate::path::Path::new(*a, *b, *bulge);
                    let (mut s, mut h) = ((f64::MAX, f64::MIN), (f64::MAX, f64::MIN));
                    let mut off = (f64::MAX, f64::MIN);
                    for p in &points {
                        let at = path.nearest(p.truncate()).1;
                        let n = (p.truncate() - path.point(at)).dot(path.tangent(at).perp()) - *lean * (p.z - z.0);
                        s = (s.0.min(at), s.1.max(at));
                        h = (h.0.min(p.z), h.1.max(p.z));
                        off = (off.0.min(n), off.1.max(n));
                    }
                    // 壁の厚さを貫いていない掘り込みは、開口にしない
                    if off.0 > -*t * 0.4 || off.1 < *t * 0.4 || s.1 - s.0 < 10.0 || h.1 < z.0 || h.0 > z.1 {
                        continue;
                    }
                    // 見るために読むときは、窓とドアを IFC の形のまま置くので、ここでは穴だけをあける
                    let shaped = |r: &Row| self.how == How::View && r.link(6).is_some();
                    let fill = self.links.fills.get(&id).and_then(|f| Some((*f, self.file.row(*f)?))).filter(|f| !shaped(&f.1));
                    let (kind, flip) = fill.as_ref().map_or((Fill::Open, 0), |f| self.fitting(&f.1, s.1 - s.0, &path, (s.0 + s.1) / 2.0));
                    let sill = (h.0 - z.0).max(0.0);
                    let r = |v: f64| (v * 100.0).round() / 100.0;
                    openings.push(Opening { at: r(s.0), sill: r(sill), w: r(s.1 - s.0), h: r(h.1.min(z.1) - z.0 - sill), fill: kind, flip });
                    hosted.extend(fill.map(|f| f.0));
                    return true;
                }
                Raw::Slab { outline, holes, .. } => {
                    let Some(ring) = cut.iter().find_map(|g| if let Some(Raw::Slab { outline, .. }) = plate(g) { Some(outline) } else { None }) else { continue };
                    if crate::region::overlap(&ring, outline) < 100.0 {
                        continue;
                    }
                    let left = crate::region::subtract(outline, holes, &[ring]);
                    if let [r] = &left[..] {
                        (*outline, *holes) = (r.outline.clone(), r.holes.clone());
                        return true;
                    }
                }
                _ => {}
            }
        }
        false
    }

    /// ドアと窓の種類と、開く向き
    fn fitting(&self, row: &Row, width: f64, path: &crate::path::Path, s: f64) -> (Fill, u8) {
        let name = row.text(2).unwrap_or("");
        let how = row.text(11).or(row.text(10)).unwrap_or("").to_owned();
        let fill = Fill::ALL.iter().map(|f| f.0).find(|f| *f != Fill::Open && f.label() == name).unwrap_or_else(|| {
            if row.name.starts_with("IFCWINDOW") {
                return if width > 1000.0 { Fill::Sliding } else { Fill::Casement };
            }
            match how.as_str() {
                h if h.contains("ROLLING") => Fill::Shutter,
                h if h.contains("FOLDING") => Fill::Folding,
                h if h.contains("SLIDING") => Fill::SlideDoor,
                h if h.starts_with("DOUBLE") => Fill::DoubleDoor,
                _ if width > 1300.0 => Fill::DoubleDoor,
                _ => Fill::Door,
            }
        });
        // ドアの配置の y 軸の側へ開き、LEFT なら x 軸の原点側が吊元になる
        let m = self.g.placement(row.link(5));
        let d = path.tangent(s);
        let (x, y) = (m.matrix3.x_axis.truncate(), m.matrix3.y_axis.truncate());
        let right = y.dot(d.perp()) < 0.0;
        let far = (x.dot(d) < 0.0) != how.contains("RIGHT");
        (fill, (right as u8) << 1 | far as u8)
    }
}

/// 高さが一定の、鉛直な板の輪郭から、壁の芯と厚さを求める
fn core(ring: &[DVec2]) -> Option<(DVec2, DVec2, f64, f64)> {
    let r = if ring.len() > 6 { ring.to_vec() } else { simplify(ring) };
    let n = r.len();
    if n < 4 || n % 2 == 1 {
        return None;
    }
    // 両側の面の点が向かい合うように組にする
    let mut best: Option<(f64, Vec<DVec2>, f64)> = None;
    // 輪郭の n 個の点は、片側の面を進み、端で折り返して、反対側の面を戻る。
    // どこで折り返すかは決まっていないので、始まりの点 k を順に変えて、厚さが一定になる組み方を探す。
    for k in 0..n / 2 {
        let pair: Vec<(DVec2, DVec2)> = (0..n / 2).map(|i| (r[(k + i) % n], r[(k + n - 1 - i) % n])).collect();
        let t = pair[0].0.distance(pair[0].1);
        if t < 1.0 || pair.iter().any(|p| (p.0.distance(p.1) - t).abs() > 0.5) {
            continue;
        }
        let mid: Vec<DVec2> = pair.iter().map(|p| (p.0 + p.1) / 2.0).collect();
        let len: f64 = mid.windows(2).map(|w| w[0].distance(w[1])).sum();
        // 端が直角に切られているものだけを壁とみなす
        let square = mid.len() < 2 || (pair[0].0 - pair[0].1).normalize().dot((mid[1] - mid[0]).normalize_or_zero()).abs() < 0.15;
        if square && best.as_ref().is_none_or(|b| len > b.0) {
            best = Some((len, mid, t));
        }
    }
    let (len, mid, t) = best.filter(|b| b.0 >= b.2 * 0.999)?;
    let (a, b) = (mid[0], mid[mid.len() - 1]);
    if mid.len() == 2 {
        return Some((a, b, 0.0, t));
    }
    let bulge = bulge_through(a, b, mid[mid.len() / 2]);
    let path = crate::path::Path::new(a, b, bulge);
    // 途中の点がすべて1つの円弧に乗るか
    (mid.iter().all(|p| path.nearest(*p).0 < 5.0) && (path.len() / len - 1.0).abs() < 0.02).then_some((a, b, bulge, t))
}

/// 断面の輪郭を、建物全体の座標での点にする
fn lift(at: &DAffine3, p: &Profile, ring: &[DVec2]) -> Vec<DVec3> {
    ring.iter().map(|q| at.transform_point3(p.place.transform_point2(*q).extend(0.0))).collect()
}

/// 押し出しの形を、壁（始点、終点、厚さ、高さ）として読む
fn wall(p: &Piece) -> Option<Raw> {
    let Geo::Extrude { at, profile, dir } = &p.geo else { return None };
    let ring = lift(at, profile, &profile.rings[0]);
    let z = ring[0].z;
    let upright = dir.truncate().length() < 1e-3 * dir.length();
    if profile.rings.len() > 1 || dir.z.abs() < 0.4 * dir.length() || ring.iter().any(|q| (q.z - z).abs() > 0.5) {
        return None;
    }
    // 傾いた壁では、下の端の輪郭を使う
    let foot = if !upright && dir.z < 0.0 { dir.truncate() } else { DVec2::ZERO };
    let flat: Vec<DVec2> = ring.iter().map(|q| q.truncate() + foot).collect();
    let (mut a, mut b, mut bulge, mut t) = core(&flat)?;
    // 線の向きは、断面の座標の x 軸にそろえる
    let x = at.transform_vector3(DVec3::X).truncate();
    if (b - a).dot(x) < -1e-6 {
        (a, b, bulge) = (b, a, -bulge);
    }
    let mut lean = 0.0;
    if !upright {
        let (d, shift) = ((b - a).normalize_or_zero(), dir.truncate() / dir.z);
        // 壁の面に直角な向きにだけ倒れているものを、傾いた壁とみなす
        if bulge != 0.0 || shift.dot(d).abs() > 1e-3 {
            return None;
        }
        lean = shift.dot(d.perp());
        t /= lean.hypot(1.0);
    }
    let z = (z.min(z + dir.z), z.max(z + dir.z));
    (t <= 1500.0).then(|| Raw::Wall { a, b, bulge, z, t: (t * 100.0).round() / 100.0, openings: vec![], attach: false, lean })
}

/// 両面が平らで、上端の形だけが違う壁（妻壁など）。上端は屋根に合わせる。
fn panel(p: &Piece, place: &DAffine3) -> Option<Raw> {
    // 立体どうしの引き算でできた穴や欠きは、上端の形だけでは表せない
    if p.carved {
        return None;
    }
    let t = p.geo.tris();
    let x = place.matrix3.x_axis.truncate().try_normalize()?;
    if place.matrix3.z_axis.z < 0.999 || t.pos.is_empty() {
        return None;
    }
    let o = place.translation.truncate();
    let local: Vec<DVec3> = t.pos.iter().map(|q| {
        let d = q.truncate() - o;
        DVec3::new(d.dot(x), d.dot(x.perp()), q.z)
    }).collect();
    let (lo, hi) = local.iter().fold((DVec3::MAX, DVec3::MIN), |(l, h), q| (l.min(*q), h.max(*q)));
    let size = hi - lo;
    let faces = local.iter().all(|q| q.y - lo.y < 1.0 || hi.y - q.y < 1.0);
    if !faces {
        return leaning(&t, o, x);
    }
    if size.y > 1000.0 || size.x < size.y || size.z < 100.0 {
        return None;
    }
    let mid = (lo.y + hi.y) / 2.0;
    let at = |s: f64| o + x * s + x.perp() * mid;
    // 上端が水平か。角の留めで、両端が厚さの分だけ斜めになっていてもよい。
    let span = |f: &dyn Fn(&&DVec3) -> bool| local.iter().filter(f).fold((f64::MAX, f64::MIN), |a, q| (a.0.min(q.x), a.1.max(q.x)));
    let top = span(&|q| hi.z - q.z < 1.0);
    let whole = local.iter().all(|q| q.z - lo.z < 1.0 || hi.z - q.z < 1.0) && top.0 - lo.x < size.y + 1.0 && hi.x - top.1 < size.y + 1.0;
    // 傾いた壁に合わせて、端だけが斜めになった壁
    if let Some(w) = (!whole).then(|| leaning(&t, o, x)).flatten() {
        return Some(w);
    }
    // 下の角がそろっていなければ、上端以外の形も違う
    let feet = local.iter().filter(|q| q.z - lo.z < 1.0).fold((f64::MAX, f64::MIN), |a, q| (a.0.min(q.x), a.1.max(q.x)));
    if feet.0 - lo.x > 1.0 || hi.x - feet.1 > 1.0 {
        return None;
    }
    // 留めの角では、両側の面の端の中央が芯の端になる
    let (right, left) = (span(&|q| q.y - lo.y < 1.0), span(&|q| hi.y - q.y < 1.0));
    let (s0, s1) = ((right.0 + left.0) / 2.0, (right.1 + left.1) / 2.0);
    let t0 = (size.y * 100.0).round() / 100.0;
    Some(Raw::Wall { a: at(s0), b: at(s1), bulge: 0.0, z: (lo.z, hi.z), t: t0, openings: vec![], attach: !whole, lean: 0.0 })
}

/// 6つ以下の平面だけでできた形か。角を厳密に求める計算は、窓の多い外壁では1つに数秒かかるので、先に除くために使う。
fn six_faced(t: &Tris) -> bool {
    // 座標の丸めで折れた面も1枚とみなすための幅（mm）
    const LOOSE: f64 = 5.0;
    let mut tris: Vec<(f64, [DVec3; 3], DVec3)> = t.idx.chunks_exact(3).map(|i| {
        let p = [0, 1, 2].map(|k| t.pos[i[k] as usize]);
        let n = (p[1] - p[0]).cross(p[2] - p[0]);
        (n.length(), p, n)
    }).filter(|t| t.0 > 1e-6).collect();
    // 広い三角形から順に面を決めると、小さな三角形の向きの誤差に影響されない
    tris.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
    let mut planes: Vec<(DVec3, DVec3)> = vec![];
    for (size, p, n) in tris {
        if !planes.iter().any(|(o, m)| p.iter().all(|q| (*q - *o).dot(*m).abs() < LOOSE)) {
            planes.push((p[0], n / size));
            if planes.len() > 6 {
                return false;
            }
        }
    }
    true
}

/// 傾いた壁か、傾いた壁に合わせて端を斜めに切った壁。上端と下端が水平で、角が8つのもの。
fn leaning(t: &Tris, o: DVec2, x: DVec2) -> Option<Raw> {
    if !six_faced(t) {
        return None;
    }
    let corners = crate::carve::corners(t)?;
    let local: Vec<DVec3> = corners.iter().map(|q| {
        let d = q.truncate() - o;
        DVec3::new(d.dot(x), d.dot(x.perp()), q.z)
    }).collect();
    let (z0, z1) = local.iter().fold((f64::MAX, f64::MIN), |a, q| (a.0.min(q.z), a.1.max(q.z)));
    // 高さ z にある4つの角：手前の面の (左端, 右端, 位置) と、奥の面の同じもの
    let level = |z: f64| -> Option<[[f64; 3]; 2]> {
        let mut v: Vec<&DVec3> = local.iter().filter(|q| (q.z - z).abs() < 1.0).collect();
        v.sort_by(|a, b| a.y.total_cmp(&b.y));
        let [a, b, c, d] = v[..] else { return None };
        ((a.y - b.y).abs() < 1.0 && (c.y - d.y).abs() < 1.0).then(|| [(a, b), (c, d)].map(|(p, q)| [p.x.min(q.x), p.x.max(q.x), (p.y + q.y) / 2.0]))
    };
    let ([near, far], [up, back]) = (level(z0)?, level(z1)?);
    let (wide, height) = (far[2] - near[2], z1 - z0);
    let lean = (up[2] - near[2]) / height.max(1.0);
    // 厚さの変わる立体は、上と下で幅が違う
    if local.len() != 8 || (back[2] - up[2] - wide).abs() > 1.0 || wide > 1500.0 || wide < 1.0 || height < 100.0 || lean.abs() > 1.8 {
        return None;
    }
    let (s0, s1, mid) = ((near[0] + far[0]) / 2.0, (near[1] + far[1]) / 2.0, (near[2] + far[2]) / 2.0);
    let at = |s: f64| o + x * s + x.perp() * mid;
    let t = (wide / lean.hypot(1.0) * 100.0).round() / 100.0;
    (s1 - s0 >= wide).then(|| Raw::Wall { a: at(s0), b: at(s1), bulge: 0.0, z: (z0, z1), t, openings: vec![], attach: false, lean })
}

/// 押し出しの形を、線材（軸と断面）として読む
fn member(p: &Piece) -> Option<Raw> {
    let Geo::Extrude { at, profile, dir } = &p.geo else { return None };
    let mut turn = profile.place;
    let section = match profile.section {
        Some(s) => s,
        // 長方形に描かれた輪郭は、矩形の断面として読む
        None if profile.rings.len() == 1 => {
            let r = simplify(&profile.rings[0]);
            let [a, b, c, d] = r[..] else { return None };
            if (a + c).distance(b + d) > 0.1 || (b - a).normalize().dot((c - b).normalize()).abs() > 1e-4 {
                return None;
            }
            let mid = profile.place.transform_point2((a + c) / 2.0);
            let x = profile.place.transform_vector2(b - a).normalize();
            // 輪郭を描き始めた辺によらず、x 軸に近い方を幅とする
            let (x, w, h) = if x.x.abs() >= x.y.abs() { (x, a.distance(b), b.distance(c)) } else { (x.perp(), b.distance(c), a.distance(b)) };
            turn = glam::DAffine2::from_cols(x, x.perp(), mid);
            Section::Rect { b: (w * 100.0).round() / 100.0, h: (h * 100.0).round() / 100.0 }
        }
        None => return None,
    };
    let d = dir.try_normalize()?;
    let (wide, tall) = (at.transform_vector3(turn.matrix2.x_axis.extend(0.0)), at.transform_vector3(turn.matrix2.y_axis.extend(0.0)));
    if wide.dot(d).abs() > 1e-3 || (wide.length() - 1.0).abs() > 1e-3 {
        return None;
    }
    // 端を鉛直に切った勾配のある部材では、軸に直角に測ったせいに直す
    // skew は、断面の縦の向きと軸の向きの内積。0 なら、断面は軸に直角になっている。
    let skew = tall.dot(d);
    let section = match section {
        s if skew.abs() <= 1e-3 => s,
        Section::Rect { b, h } if skew.abs() < 0.97 => Section::Rect { b, h: (h * (1.0 - skew * skew).sqrt() * 100.0).round() / 100.0 },
        _ => return None,
    };
    let tall = (tall - d * skew).normalize();
    let mut a = at.transform_point3(turn.translation.extend(0.0));
    let mut b = a + *dir;
    let roll = if a.truncate().distance(b.truncate()) < 1.0 {
        if b.z < a.z {
            std::mem::swap(&mut a, &mut b);
        }
        wide.truncate().to_angle()
    } else {
        let side = DVec3::Z.cross(d).normalize();
        let up = d.cross(side);
        d.dot(up.cross(tall)).atan2(up.dot(tall))
    };
    // 断面は180度回しても同じ
    let half = std::f64::consts::PI;
    let roll = (roll + half / 2.0).rem_euclid(half) - half / 2.0;
    let roll = (roll.to_degrees() * 1e4).round() / 1e4;
    Some(Raw::Member { a, b, roll, section })
}

/// 平らな板。傾いた板では、上面の輪郭を平面に投影する。
fn plate(g: &Geo) -> Option<Raw> {
    let Geo::Extrude { at, profile, dir } = g else { return None };
    let mut n = at.matrix3.z_axis.try_normalize()?;
    if n.z < 0.0 {
        n = -n;
    }
    let t = dir.dot(n).abs();
    if n.z < 0.2 || t < 0.1 {
        return None;
    }
    // 上の面は、押し出しの始まりと終わりのうち高い方
    let up = if dir.dot(n) > 0.0 { *dir } else { DVec3::ZERO };
    let ring = |r: &Vec<DVec2>, ccw: bool| -> Ring {
        let mut v: Vec<DVec2> = lift(at, profile, r).iter().map(|q| (*q + up).truncate()).collect();
        if (area(&v) > 0.0) != ccw {
            v.reverse();
        }
        simplify(&v).into_iter().map(Into::into).collect()
    };
    let outline = ring(&profile.rings[0], true);
    let p = lift(at, profile, &profile.rings[0])[0] + up;
    // 面に直角な向き n から、x、y 方向に1進んだときの上がりを求める
    let slope = DVec2::new(-n.x / n.z, -n.y / n.z);
    let slope = if slope.length() < 1e-6 { DVec2::ZERO } else { slope };
    let holes = profile.rings[1..].iter().map(|r| ring(r, false)).collect();
    (outline.len() >= 3).then(|| Raw::Slab { at: p, outline, holes, slope, t: (t * 100.0).round() / 100.0 })
}

/// 三角形の集まりの中心を求め、そこを原点にする。戻り値は、動かした形、中心、中心から角までの長さ。
fn centered(mut parts: Lump) -> Option<(Arc<Lump>, DVec3, f64)> {
    let (lo, hi) = parts.iter().flat_map(|l| &l.0.pos).fold((DVec3::MAX, DVec3::MIN), |(l, h), p| (l.min(*p), h.max(*p)));
    if lo.x > hi.x {
        return None;
    }
    // 中心は丸めない。丸めると、斜めに置いた部材では位置の端数が形に残り、同じ形どうしでも一致しなくなる。
    let mid = (lo + hi) / 2.0;
    parts.iter_mut().flat_map(|p| &mut p.0.pos).for_each(|p| *p -= mid);
    Some((parts.into(), mid, (hi - lo).length() / 2.0))
}

/// 四捨五入。ちょうど半分の値は、計算の誤差で上下が入れ替わらないように、必ず切り上げる。
/// IFC の座標は 0.001mm 単位で書かれることが多く、0.01mm 単位に丸めるときに、半分の値がよく現れる。
fn steady(p: DVec3) -> DVec3 {
    (p + 0.5 + 1e-5).floor()
}

/// 立体の中で、いちばん広い面に使われている材料。遠くにある部材は箱で描くので、その箱の色になる。
/// 材料のない面が混ざる立体では、その面まで同じ色になってしまうので決めない。透ける材料は、箱には向かないので除く。
fn main_paint(parts: &Lump, slots: &[Option<usize>], clear: impl Fn(usize) -> bool) -> Option<usize> {
    let mut area: BTreeMap<usize, f64> = BTreeMap::new();
    for ((t, _), slot) in parts.iter().zip(slots).filter(|p| !p.0.0.idx.is_empty()) {
        let [a, b] = [1, 2].map(|k| move |i: &[u32]| t.pos[i[k] as usize] - t.pos[i[0] as usize]);
        *area.entry((*slot)?).or_default() += t.idx.chunks_exact(3).map(|i| a(i).cross(b(i)).length()).sum::<f64>();
    }
    area.into_iter().filter(|a| !clear(a.0)).max_by(|a, b| a.1.total_cmp(&b.1)).map(|a| a.0)
}

/// 取り込んだ立体の形にまとめる。mat は、部分の順番から素材の番号を引く。
fn shape(parts: &Lump, mat: impl Fn(usize) -> u8) -> Shape3 {
    let mut s = Shape3::default();
    for (k, (t, _)) in parts.iter().enumerate() {
        // 同じ位置の頂点をまとめ、面積のなくなった三角形を除く
        let mut at: HashMap<[u32; 3], u32> = HashMap::new();
        let map: Vec<u32> = t.pos.iter().map(|p| {
            let q = (steady(*p * 100.0) / 1e5).as_vec3() + Vec3::ZERO;
            *at.entry(q.to_array().map(f32::to_bits)).or_insert_with(|| {
                s.pos.push(q.into());
                s.mat.push(mat(k));
                s.pos.len() as u32 - 1
            })
        }).collect();
        let tris = t.idx.chunks_exact(3).map(|i| [map[i[0] as usize], map[i[1] as usize], map[i[2] as usize]]);
        s.idx.extend(tris.filter(|t| t[0] != t[1] && t[1] != t[2] && t[2] != t[0]).flatten());
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::{Template, create};
    use crate::derive::Model;
    use crate::scene::Scene;

    /// 種類ごとの、立体の体積の合計（m³）
    fn volumes(d: &Doc) -> BTreeMap<Role, f64> {
        let mut m = Model::default();
        m.rebuild(&d.data, &mut Scene::default());
        let mut out = BTreeMap::new();
        for (id, e) in &d.data.elements {
            let Some(s) = m.solid(&d.data, *id) else { continue };
            let v = s.params.as_ref().map_or(8.0 * s.half.as_dvec3().element_product(), |(k, p)| geometry::build(*k, p).volume() as f64);
            *out.entry(d.data.types[&e.ty].role).or_default() += v;
        }
        out
    }

    /// 進み具合は戻らず、中止すると途中で終わる
    #[test]
    fn reading_can_be_watched_and_stopped() {
        let w = Watch::default();
        for k in [0.2, 0.5, 0.4] {
            w.at(k).unwrap();
        }
        assert!((w.part() - 0.5).abs() < 0.01);
        w.cancel();
        assert!(w.at(0.6).is_err());
        let mut d = Doc::open(&crate::doc::tests::temp("ifc-watch")).unwrap();
        create(&mut d, Template::House);
        let mut m = Model::default();
        m.rebuild(&d.data, &mut Scene::default());
        let text = crate::ifc::written(&d.data, &m, "x", 1, "2026-01-01T00:00:00");
        let file = || File::parse(text.clone().into()).unwrap();
        assert!(read_watched(file(), How::View, &Rules::default(), &w).is_err());
        let w = Watch::default();
        read_watched(file(), How::View, &Rules::default(), &w).unwrap();
        assert!(w.part() > 0.95, "{}", w.part());
    }

    /// 6つの面でできた形だけを、傾いた壁の候補に残す
    #[test]
    fn six_faced_shapes_are_told_from_the_rest() {
        let solid = |p: &[DVec2]| {
            let n = p.len() as u32;
            let pos = [0.0, 3000.0].iter().flat_map(|z| p.iter().map(|q| q.extend(*z))).collect();
            let mut idx: Vec<u32> = (1..n - 1).flat_map(|k| [0, k + 1, k, n, n + k, n + k + 1]).collect();
            idx.extend((0..n).flat_map(|a| { let b = (a + 1) % n; [a, b, n + b, a, n + b, n + a] }));
            Tris { pos, idx }
        };
        let quad = [DVec2::ZERO, DVec2::new(4000.0, 0.0), DVec2::new(3900.0, 150.0), DVec2::new(100.0, 150.0)];
        assert!(six_faced(&solid(&quad)));
        let five = [DVec2::ZERO, DVec2::new(4000.0, 0.0), DVec2::new(4000.0, 150.0), DVec2::new(2000.0, 400.0), DVec2::new(0.0, 150.0)];
        assert!(!six_faced(&solid(&five)));
    }

    fn round_trip(t: Template, name: &str) -> (Doc, Doc, Vec<String>) {
        let mut d = Doc::open(&crate::doc::tests::temp(&format!("ifc-{name}"))).unwrap();
        create(&mut d, t);
        let mut m = Model::default();
        m.rebuild(&d.data, &mut Scene::default());
        let text = crate::ifc::written(&d.data, &m, name, 1, "2026-01-01T00:00:00");
        let i = read(File::parse(text.into()).unwrap(), How::Edit, &Rules::default()).unwrap();
        let report = i.report.clone();
        let mut e = Doc::open(&crate::doc::tests::temp(&format!("ifc-{name}-back"))).unwrap();
        create(&mut e, Template::Blank);
        let items = i.items(&mut e);
        e.commit("読み込み", items);
        (d, e, report)
    }

    #[test]
    fn repeated_meshes_are_written_once() {
        use crate::asset::{Asset, Content, Shape3};
        let mut d = Doc::open(&crate::doc::tests::temp("ifc-meshes")).unwrap();
        create(&mut d, Template::Empty);
        let m = crate::parts::build(crate::parts::Part::Bench, 1.5, 0.5, 0.4);
        let shape = Shape3 { pos: m.pos.iter().map(|p| [p[0], p[1], p[2] - 0.2]).collect(), idx: m.idx.clone(), mat: m.mat.clone(), ..Default::default() };
        let (asset, ty) = (d.new_id(), d.new_id());
        d.commit("立体", vec![
            (asset, Some(Item::Asset(Asset { name: "家具".into(), content: Content::Shape(shape.into()) }))),
            (ty, Some(Item::Type(Type { name: "家具".into(), role: Role::Object, section: Section::Block { w: 1000.0, d: 1000.0, h: 1000.0 }, ..Default::default() }))),
        ]);
        let mut b = crate::build::Builder::new(&mut d);
        for i in 0..5 {
            let at = b.point(DVec3::new(i as f64 * 3000.0, 100.0, 200.0));
            b.add(ty, Body::Mesh { at, angle: i as f64 * 30.0, flip: false, shape: asset, cuts: vec![] });
        }
        let items = b.items;
        d.commit("配置", items);
        let mut m = Model::default();
        m.rebuild(&d.data, &mut Scene::default());
        let text = crate::ifc::written(&d.data, &m, "meshes", 1, "2026-01-01T00:00:00");
        assert_eq!([text.matches("=IFCREPRESENTATIONMAP(").count(), text.matches("=IFCMAPPEDITEM(").count()], [1, 5]);
        let i = read(File::parse(text.into()).unwrap(), How::View, &Rules::default()).unwrap();
        assert_eq!((i.elements.len(), i.shapes.len()), (5, 1));
    }

    #[test]
    fn repeated_parts_are_written_once() {
        use crate::parts::Part;
        let mut d = Doc::open(&crate::doc::tests::temp("ifc-parts")).unwrap();
        create(&mut d, Template::Empty);
        d.commit("敷地", vec![(9_000_000, Some(Item::Site(Site { latitude: Some(35.6742), longitude: Some(-0.7625), north: 0.0, source: "出典の例".into(), note: "角地".into(), ..Default::default() })))]);
        let find = |p: Part| *d.data.types.iter().find(|t| t.1.part == Some(p)).unwrap().0;
        let (tree, bench) = (find(Part::Tree), find(Part::Bench));
        let mut b = crate::build::Builder::new(&mut d);
        for i in 0..6 {
            b.object(tree, DVec3::new(i as f64 * 5123.0 - 300_001.0, i as f64 * 917.0, 7.0 * i as f64), 35.0 * i as f64);
            b.object(bench, DVec3::new(i as f64 * 5000.0, 3000.0, 0.0), 0.0);
        }
        let items = b.items;
        d.commit("部品", items);
        let mut m = Model::default();
        m.rebuild(&d.data, &mut Scene::default());
        let text = crate::ifc::written(&d.data, &m, "parts", 1, "2026-01-01T00:00:00");
        assert_eq!([text.matches("=IFCREPRESENTATIONMAP(").count(), text.matches("=IFCMAPPEDITEM(").count()], [2, 12]);
        assert!(text.contains("(35,40,27,120000),(0,-45,-45,0)"), "敷地の位置");
        let i = read(File::parse(text.into()).unwrap(), How::View, &Rules::default()).unwrap();
        // 置いた位置や向きが違っても、読み込んだ後に1つの形を共有する
        assert_eq!((i.elements.len(), i.shapes.len(), i.built), (12, 2, 2));
        // 遠くで箱として描くときの色は、いちばん広い材料の色にする
        let names: Vec<String> = i.elements.iter().filter_map(|e| i.types[e.0].paint.map(|p| i.paints[p as usize].name.clone())).collect();
        assert_eq!((names.len(), names.iter().filter(|n| n.ends_with('葉')).count()), (12, 6), "{names:?}");
        assert_eq!(i.site.latitude.map(|v| (v * 1e6).round()), Some(35_674_200.0));
        // 出典と説明は、別の名前のファイルから読んで書き出し直しても残る
        let path = std::env::temp_dir().join(format!("light-bim-source-{}.IFC", std::process::id()));
        let mut kept = Site::default();
        for name in ["1回目", "2回目"] {
            let text = crate::ifc::written(&d.data, &m, name, 1, "2026-01-01T00:00:00");
            std::fs::write(&path, text).unwrap();
            let i = load(&path, How::View, &Rules::default()).unwrap();
            assert_eq!((i.site.source.as_str(), i.site.note.as_str()), ("出典の例", "角地"), "{name}");
            assert!(i.site.file.ends_with(".IFC") && i.site.project.len() == 22);
            kept = i.site;
            d.commit("敷地", vec![(9_000_000, Some(Item::Site(kept.clone())))]);
        }
        std::fs::remove_file(&path).unwrap();
        // 説明のない敷地では、説明の欄にも出典を書くが、読み戻すと出典だけになる
        let only = |s: Site, d: &mut Doc| {
            d.commit("敷地", vec![(9_000_000, Some(Item::Site(s)))]);
            let text = crate::ifc::written(&d.data, &m, "x", 1, "2026-01-01T00:00:00");
            let site = text.lines().find(|l| l.contains("=IFCSITE(")).unwrap().to_owned();
            (site, read(File::parse(text.into()).unwrap(), How::View, &Rules::default()).unwrap().site)
        };
        let (line, s) = only(Site { note: String::new(), ..kept.clone() }, &mut d);
        assert!(line.contains("\\X2\\51FA5178306E4F8B\\X0\\") && (s.source.as_str(), s.note.as_str()) == ("出典の例", ""), "{line}");
        // ほかのソフトの説明は、出典とはみなさず、原文のまま残す
        let (_, s) = only(Site { source: String::new(), ..kept }, &mut d);
        assert_eq!((s.source.as_str(), s.note.as_str()), ("", "角地"));
        // 形式9までのファイルでは、出典の欄にファイルの名前が入っていた
        only(Site { source: "駅舎.ifc".into(), ..Default::default() }, &mut d);
        assert_eq!((d.data.sites[&9_000_000].source.as_str(), d.data.sites[&9_000_000].file.as_str()), ("", "駅舎.ifc"));
    }

    #[test]
    fn own_files_come_back_as_editable_members() {
        for (t, name) in [(Template::Concrete, "concrete"), (Template::House, "house"), (Template::Home, "home")] {
            let (d, e, report) = round_trip(t, name);
            assert_eq!(d.data.levels.len(), e.data.levels.len(), "{name}: {report:?}");
            assert_eq!(d.data.grids.len(), e.data.grids.len());
            assert_eq!(d.data.rooms.len(), e.data.rooms.len());
            let kind = |d: &Doc, f: fn(&Body) -> bool| d.data.elements.values().filter(|e| f(&e.body)).count();
            for (label, f) in [
                ("壁", (|b| matches!(b, Body::Wall { .. })) as fn(&Body) -> bool),
                ("床", |b| matches!(b, Body::Slab { .. })),
            ] {
                assert_eq!(kind(&d, f), kind(&e, f), "{name} の{label}: {report:?}");
            }
            let holes = |d: &Doc| {
                let mut v: Vec<_> = d.data.elements.values().filter_map(|e| if let Body::Wall { openings, .. } = &e.body { Some(openings) } else { None })
                    .flatten().map(|o| (o.fill as u8, o.w.round() as i32, o.h.round() as i32, o.sill.round() as i32)).collect();
                v.sort();
                v
            };
            assert_eq!(holes(&d), holes(&e), "{name} の開口");
            let (a, b) = (volumes(&d), volumes(&e));
            let sum = |v: &BTreeMap<Role, f64>| v.iter().filter(|v| !matches!(v.0, Role::Object | Role::Site)).map(|v| v.1).sum::<f64>();
            assert!((sum(&a) / sum(&b) - 1.0).abs() < 0.01, "{name} の体積: {a:?} {b:?}");
        }
    }

    /// 傾いた壁が、角の納まり、開口、建具も含めて、編集できる壁として戻る
    #[test]
    fn leaning_walls_come_back() {
        let mut d = Doc::open(&crate::doc::tests::temp("ifc-lean")).unwrap();
        create(&mut d, Template::Blank);
        let level = d.new_id();
        let ty = d.new_id();
        let mut items: Items = vec![
            (level, Some(Item::Level(Level { name: "1F".into(), z: 200.0 }))),
            (ty, Some(Item::Type(Type { name: "W20".into(), role: Role::Wall, material: Material::Concrete, section: Section::Plate { t: 200.0 }, ..Default::default() }))),
        ];
        let p = |v: [f64; 2], dz: f64| Point { x: v[0], y: v[1], level, dz };
        let hole = |at: f64, sill: f64, h: f64, fill: Fill| Opening { at, sill, w: 1000.0, h, fill, flip: 2 };
        let ring = [[0.0, 0.0], [7000.0, 1000.0], [6000.0, 6000.0], [500.0, 5000.0]];
        // 4枚の角のある壁と、離れた1枚
        let mut walls = vec![];
        for (i, lean) in [15.0, 0.0, -10.0, 20.0].into_iter().enumerate() {
            walls.push((ring[i], ring[(i + 1) % 4], lean, vec![hole(1500.0, 900.0, 1100.0, Fill::Window), hole(2700.0, 0.0, 2000.0, Fill::Door)]));
        }
        walls.push(([12_000.0, 0.0], [12_000.0, 4000.0], 30.0, vec![hole(1000.0, 500.0, 1500.0, Fill::Open)]));
        for (a, b, lean, openings) in walls {
            let body = Body::Wall { a: p(a, 0.0), b: p(b, 0.0), top: p(a, 3000.0), offset: 0.0, openings, bulge: 0.0, attach: false, lean };
            items.push((d.new_id(), Some(Item::Element(Element { ty, body }))));
        }
        d.commit("壁", items);
        let mut m = Model::default();
        m.rebuild(&d.data, &mut Scene::default());
        let text = crate::ifc::written(&d.data, &m, "lean", 1, "2026-01-01T00:00:00");
        assert!(text.contains("IFCHALFSPACESOLID") && !text.contains("IFCTRIANGULATEDFACESET(#0"));
        let i = read(File::parse(text.into()).unwrap(), How::Edit, &Rules::default()).unwrap();
        let mut e = Doc::open(&crate::doc::tests::temp("ifc-lean-back")).unwrap();
        create(&mut e, Template::Blank);
        let report = i.report.join(" ");
        let items = i.items(&mut e);
        e.commit("読み込み", items);
        let list = |d: &Doc| {
            let mut v: Vec<_> = d.data.elements.values().filter_map(|e| {
                let Body::Wall { a, b, top, openings, lean, .. } = &e.body else { return None };
                // 向きが逆に読まれても同じ壁とみなせるように、始点の小さい方にそろえる
                let r = |v: f64| (v * 10.0).round() as i64;
                let mut holes: Vec<_> = openings.iter().map(|o| (r(o.at / 10.0), r(o.sill / 10.0), r(o.w / 10.0), r(o.h / 10.0), o.fill as u8)).collect();
                holes.sort();
                Some(([a.x, a.y, b.x, b.y].map(|v| r(v / 10.0)), r(d.data.z(a) / 10.0), r(d.data.z(top) / 10.0), r(*lean), holes))
            }).collect();
            v.sort();
            v
        };
        assert_eq!(list(&d), list(&e), "{report}");
        let (a, b) = (volumes(&d), volumes(&e));
        assert!((a[&Role::Wall] / b[&Role::Wall] - 1.0).abs() < 1e-3, "{a:?} {b:?}");
    }

    /// 厚さの変わる立体を、傾いた壁と読み違えない
    #[test]
    fn wedges_are_not_leaning_walls() {
        let shape = "#20=IFCEXTRUDEDAREASOLID(#21,#22,#23,4.);\n#22=IFCAXIS2PLACEMENT3D(#4,#24,#25);\n#23=IFCDIRECTION((0.,0.,1.));\n#24=IFCDIRECTION((1.,0.,0.));\n#25=IFCDIRECTION((0.,1.,0.));\n\
            #21=IFCARBITRARYCLOSEDPROFILEDEF(.AREA.,$,#26);\n#26=IFCPOLYLINE((#27,#28,#29,#30,#27));\n\
            #27=IFCCARTESIANPOINT((0.,0.));\n#28=IFCCARTESIANPOINT((0.4,0.));\n";
        // 上端の幅が 0.2m の台形と、同じ幅のまま 0.5m ずれた平行四辺形
        let top = |a: f64, b: f64| format!("{shape}#29=IFCCARTESIANPOINT(({a:?},3.));\n#30=IFCCARTESIANPOINT(({b:?},3.));\n");
        let (n, v, _) = one("IFCWALL", &top(0.2, 0.0), 20, FLAT, "");
        assert!(n == 0 && (v - 0.3 * 3.0 * 4.0).abs() < 1e-4, "{n} {v}");
        let (n, _, r) = one("IFCWALL", &top(0.9, 0.5), 20, FLAT, "");
        assert_eq!(n, 1, "{r}");
    }

    /// 書き出した IFC の数字や記号をでたらめに変えても、必ず終わり、異常終了しないこと
    #[test]
    fn damaged_files_never_hang_or_crash() {
        let mut d = Doc::open(&crate::doc::tests::temp("ifc-damage")).unwrap();
        create(&mut d, Template::House);
        let mut m = Model::default();
        m.rebuild(&d.data, &mut Scene::default());
        // 部材を減らし、回転体と円弧も加えて、いろいろな処理を通す
        let ids: Vec<Id> = { let mut v: Vec<Id> = d.data.elements.keys().copied().collect(); v.sort(); v.into_iter().step_by(12).collect() };
        d.data.elements.retain(|i, _| ids.contains(i));
        let text = crate::ifc::written(&d.data, &m, "x", 1, "2026-01-01T00:00:00");
        let more = "#900001=IFCCARTESIANPOINT((0.,0.,0.));\n#900002=IFCDIRECTION((0.,1.,0.));\n#900003=IFCAXIS1PLACEMENT(#900001,#900002);\n\
            #900004=IFCAXIS2PLACEMENT3D(#900001,$,$);\n#900005=IFCCARTESIANPOINT((500.,0.));\n#900006=IFCAXIS2PLACEMENT2D(#900005,$);\n\
            #900007=IFCCIRCLE(#900006,100.);\n#900008=IFCTRIMMEDCURVE(#900007,(IFCPARAMETERVALUE(0.)),(IFCPARAMETERVALUE(3.)),.T.,.PARAMETER.);\n\
            #900009=IFCCOMPOSITECURVESEGMENT(.CONTINUOUS.,.T.,#900008);\n#900010=IFCCOMPOSITECURVE((#900009),.F.);\n\
            #900011=IFCARBITRARYCLOSEDPROFILEDEF(.AREA.,$,#900010);\n#900012=IFCREVOLVEDAREASOLID(#900011,#900004,#900003,6.28);\n\
            #900013=IFCSHAPEREPRESENTATION($,'Body','SweptSolid',(#900012));\n#900014=IFCPRODUCTDEFINITIONSHAPE($,$,(#900013));\n\
            #900015=IFCBUILDINGELEMENTPROXY('x',$,'x',$,$,$,#900014,$,$);\nENDSEC;\nEND-ISO";
        let good = text.replacen("ENDSEC;\nEND-ISO", more, 1).into_bytes();
        assert!(read(File::parse(good.clone()).unwrap(), How::Edit, &Rules::default()).unwrap().elements.len() > 5);
        let mut x = 88172645463325252u64;
        let mut rand = |n: usize| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; (x % n as u64) as usize };
        let start = std::time::Instant::now();
        for _ in 0..400 {
            let mut b = good.clone();
            for _ in 0..1 + rand(8) {
                // 半分は、回転体と円弧のある末尾を変える
                let i = if rand(2) == 0 { b.len() - 1 - rand(1300) } else { rand(b.len()) };
                match rand(3) {
                    0 => b[i] = b"0123456789.,()#$'-*E"[rand(20)],
                    1 => drop(b.splice(i..i, b"99999999".to_vec())),
                    _ => drop(b.drain(i..(i + rand(30)).min(b.len()))),
                }
            }
            let _ = File::parse(b).and_then(|f| read(f, How::View, &Rules::default()));
        }
        assert!(start.elapsed().as_secs() < 60, "終わるまでに時間がかかりすぎる");
    }

    /// 部材1つだけの IFC を読む。shape は形の行、place は部材の配置の (z軸, x軸)。単位は m。
    /// 戻り値は、編集できる部材の数、立体のままの部材の体積（m³）、報告。
    fn one(kind: &str, shape: &str, item: u32, place: [&str; 2], more: &str) -> (usize, f64, String) {
        let text = format!("ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\nFILE_NAME('','',(''),(''),'','','');\nFILE_SCHEMA(('IFC4'));\nENDSEC;\nDATA;\n\
            #1=IFCSIUNIT(*,.LENGTHUNIT.,$,.METRE.);\n#2=IFCUNITASSIGNMENT((#1));\n#3=IFCPROJECT('p',$,'p',$,$,$,$,(),#2);\n\
            #4=IFCCARTESIANPOINT((0.,0.,0.));\n#5=IFCAXIS2PLACEMENT3D(#4,$,$);\n#6=IFCAXIS2PLACEMENT2D(#4,$);\n\
            #7=IFCCARTESIANPOINT((12.3456,-7.891,0.4567));\n#8=IFCDIRECTION({});\n#9=IFCDIRECTION({});\n#10=IFCAXIS2PLACEMENT3D(#7,#8,#9);\n#11=IFCLOCALPLACEMENT($,#10);\n\
            {shape}\n#12=IFCSHAPEREPRESENTATION($,'Body','CSG',(#{item}));\n#13=IFCPRODUCTDEFINITIONSHAPE($,$,(#12));\n\
            #14={kind}('e',$,'e',$,$,#11,#13,$,$);\n{more}\nENDSEC;\nEND-ISO-10303-21;\n", place[0], place[1]);
        let i = read(File::parse(text.into_bytes()).unwrap(), How::Edit, &Rules::default()).unwrap();
        let lumps = i.elements.iter().filter_map(|e| if let Body::Mesh { shape, .. } = &e.1 { Some(&i.shapes[*shape as usize]) } else { None });
        let volume = lumps.map(|s| Tris { pos: s.pos.iter().map(|p| Vec3::from(*p).as_dvec3()).collect(), idx: s.idx.clone() }.volume()).sum();
        (i.elements.iter().filter(|e| !matches!(e.1, Body::Mesh { .. })).count(), volume, i.report.join("\n"))
    }

    /// 角の点 o、大きさ d の直方体。番号は id から3つ使う。
    fn block(id: u32, o: [f64; 3], d: [f64; 3]) -> String {
        format!("#{}=IFCCARTESIANPOINT(({:?},{:?},{:?}));\n#{}=IFCAXIS2PLACEMENT3D(#{},$,$);\n#{id}=IFCBLOCK(#{},{:?},{:?},{:?});\n", id + 1, o[0], o[1], o[2], id + 2, id + 1, id + 2, d[0], d[1], d[2])
    }

    const FLAT: [&str; 2] = ["(0.,0.,1.)", "(1.,0.,0.)"];
    const TILTED: [&str; 2] = ["(0.1,-0.3,0.9)", "(0.8,0.5,0.1)"];

    #[test]
    fn solids_are_cut_from_solids() {
        let wall = block(20, [0.0; 3], [4.0, 0.2, 3.0]);
        let near = |a: f64, b: f64, w: &str| assert!((a - b).abs() < 1e-4, "{w}: {a} {b}");
        let op = |id: u32, how: &str, a: u32, b: u32| format!("#{id}=IFCBOOLEANRESULT(.{how}.,#{a},#{b});\n");
        // 半径 r の32角形の面積
        let round = |r: f64| 16.0 * r * r * (std::f64::consts::PI / 16.0).sin();
        for place in [FLAT, TILTED] {
            // 両面にそろう窓。面は、平行な6面と開口の内側だけになる。
            let window = block(30, [1.0, 0.0, 0.9], [1.6, 0.2, 1.1]);
            let (n, v, r) = one("IFCWALL", &(wall.clone() + &window + &op(40, "DIFFERENCE", 20, 30)), 40, place, "");
            assert_eq!(n, 0, "穴のある形は、壁の寸法では表せない");
            near(v, 2.4 - 1.6 * 0.2 * 1.1, "窓");
            assert!(!r.contains("読めなかった"), "{r}");
            // 重なる部分だけを残す
            let (_, v, _) = one("IFCWALL", &(wall.clone() + &block(30, [3.0, -1.0, 1.0], [5.0, 5.0, 5.0]) + &op(40, "INTERSECTION", 20, 30)), 40, place, "");
            near(v, 1.0 * 0.2 * 2.0, "積");
            // 引いた形をさらに引く：壁 −（箱 − 円柱）。壁の厚さの途中までの掘り込みになる。
            let pin = "#50=IFCRIGHTCIRCULARCYLINDER(#52,2.,0.3);\n#51=IFCCARTESIANPOINT((2.,-1.,1.5));\n#52=IFCAXIS2PLACEMENT3D(#51,#53,$);\n#53=IFCDIRECTION((0.,1.,0.));\n";
            let nest = wall.clone() + &block(30, [1.0, 0.1, 1.0], [2.0, 0.4, 1.0]) + pin + &op(41, "DIFFERENCE", 30, 50) + &op(42, "DIFFERENCE", 20, 41) + "#43=IFCCSGSOLID(#42);\n";
            let (_, v, _) = one("IFCWALL", &nest, 43, place, "");
            near(v, 2.4 - (2.0 * 1.0 - round(0.3)) * 0.1, "入れ子");
            // 範囲付きの半空間：壁の右側だけ、高さ2mより上を切る
            let bound = "#60=IFCCARTESIANPOINT((0.,0.,2.));\n#61=IFCAXIS2PLACEMENT3D(#60,$,$);\n#62=IFCPLANE(#61);\n\
                #63=IFCCARTESIANPOINT((3.,-1.));\n#64=IFCCARTESIANPOINT((9000.,-1.));\n#65=IFCCARTESIANPOINT((9000.,1.));\n#66=IFCCARTESIANPOINT((3.,1.));\n#67=IFCPOLYLINE((#63,#64,#65,#66,#63));\n\
                #68=IFCPOLYGONALBOUNDEDHALFSPACE(#62,.F.,#5,#67);\n#69=IFCBOOLEANCLIPPINGRESULT(.DIFFERENCE.,#20,#68);\n";
            let (_, v, r) = one("IFCWALL", &(wall.clone() + bound), 69, place, "");
            near(v, 2.4 - 1.0 * 0.2 * 1.0, &format!("範囲付きの半空間 {r}"));
        }
        // 離れた立体を引いても形は変わらないので、編集できる壁のまま
        let (n, v, r) = one("IFCWALL", &(wall.clone() + &block(30, [9.0, 0.0, 0.0], [1.0; 3]) + &op(40, "DIFFERENCE", 20, 30)), 40, FLAT, "");
        assert_eq!((n, v), (1, 0.0), "{r}");
        // 閉じていない立体は引けない。理由を報告して、切る前の形で読む。
        let open = "#70=IFCCARTESIANPOINT((1.,-1.,1.));\n#71=IFCCARTESIANPOINT((2.,-1.,1.));\n#72=IFCCARTESIANPOINT((2.,1.,1.));\n#73=IFCPOLYLOOP((#70,#71,#72));\n#74=IFCFACEOUTERBOUND(#73,.T.);\n#75=IFCFACE((#74));\n#76=IFCOPENSHELL((#75));\n";
        let (n, _, r) = one("IFCWALL", &(wall.clone() + open + &op(40, "DIFFERENCE", 20, 76)), 40, FLAT, "");
        assert!(n == 1 && r.contains("立体どうしの引き算（閉じた立体になりません）"), "{n} {r}");
        // 上の面が欠け、1枚は裏返り、ほかの箱と重なった立体は、直してから引く
        let list = [[0, 0, 0], [1, 0, 0], [1, 1, 0], [0, 1, 0], [0, 0, 1], [1, 0, 1], [1, 1, 1], [0, 1, 1]];
        let at = |o: [f64; 3], d: [f64; 3]| list.map(|p| format!("({:?},{:?},{:?})", o[0] + d[0] * p[0] as f64, o[1] + d[1] * p[1] as f64, o[2] + d[2] * p[2] as f64)).join(",");
        let open = "(1,3,2),(1,4,3),(1,2,6),(1,6,5),(2,3,7),(2,6,7),(3,4,8),(3,8,7),(4,1,5),(4,5,8)";
        let full = "(9,11,10),(9,12,11),(9,10,14),(9,14,13),(10,11,15),(10,15,14),(11,12,16),(11,16,15),(12,9,13),(12,13,16),(13,14,15),(13,15,16)";
        let bad = format!("#70=IFCCARTESIANPOINTLIST3D(({},{}));\n#71=IFCTRIANGULATEDFACESET(#70,$,$,({open},{full}),$);\n", at([1.0, -1.0, 1.0], [1.0, 2.0, 1.0]), at([1.5, -1.0, 1.5], [1.0, 2.0, 1.0]));
        let (n, v, r) = one("IFCWALL", &(wall.clone() + &bad + &op(40, "DIFFERENCE", 20, 71)), 40, TILTED, "");
        assert!(n == 0 && r.contains("隙間や重なりを直してから切った立体 1個"), "{n} {r}");
        near(v, 2.4 - (1.0 + 1.0 - 0.25) * 0.2, "壊れた立体");
        // 自分自身を引くような、参照の循環したファイルでも終わる
        let t = std::time::Instant::now();
        one("IFCWALL", &(wall + &op(40, "DIFFERENCE", 41, 41) + &op(41, "INTERSECTION", 40, 20)), 40, FLAT, "#90=IFCGRID('g',$,$,$,$,$,$,(#91),$,$);\n#91=IFCGRIDAXIS('A',#92,.T.);\n#92=IFCPOLYLINE((#4,#93));\n#93=IFCCARTESIANPOINT((0.,9.,0.));");
        assert!(t.elapsed().as_secs() < 5);
    }

    /// 参照で置いた部品をまとめて読んでも、1つずつ読んだときと同じ形、位置、色になる
    #[test]
    fn shared_shapes_match_the_ones_read_alone() {
        let head = "ISO-10303-21;\nHEADER;\nFILE_SCHEMA(('IFC4'));\nENDSEC;\nDATA;\n\
            #1=IFCSIUNIT(*,.LENGTHUNIT.,$,.METRE.);\n#2=IFCUNITASSIGNMENT((#1));\n#3=IFCPROJECT('p',$,'p',$,$,$,$,(),#2);\n\
            #4=IFCCARTESIANPOINT((0.,0.,0.));\n#5=IFCAXIS2PLACEMENT3D(#4,$,$);\n#6=IFCDIRECTION((0.,0.,1.));\n#7=IFCDIRECTION((0.6,0.8,0.));\n#8=IFCDIRECTION((0.1,-0.3,0.9));\n#9=IFCDIRECTION((1.,0.,0.));\n\
            #10=IFCCARTESIANPOINTLIST3D(((0.,0.,0.),(1.2,0.,0.),(0.,0.7,0.),(0.1,0.2,1.7)));\n#11=IFCTRIANGULATEDFACESET(#10,$,$,((1,3,2),(1,2,4),(2,3,4),(3,1,4)),$);\n\
            #12=IFCSHAPEREPRESENTATION($,'Body','Tessellation',(#11));\n#13=IFCREPRESENTATIONMAP(#5,#12);\n\
            #14=IFCRECTANGLEPROFILEDEF(.AREA.,$,$,4.,0.2);\n#15=IFCEXTRUDEDAREASOLID(#14,#5,#6,3.);\n#16=IFCSHAPEREPRESENTATION($,'Body','SweptSolid',(#15));\n#17=IFCREPRESENTATIONMAP(#5,#16);\n\
            #20=IFCCARTESIANTRANSFORMATIONOPERATOR3D($,$,#4,$,$);\n#21=IFCCARTESIANTRANSFORMATIONOPERATOR3D($,$,#4,2.,$);\n\
            #22=IFCDIRECTION((0.,-1.,0.));\n#23=IFCCARTESIANTRANSFORMATIONOPERATOR3D(#9,#22,#4,1.,#6);\n#24=IFCCARTESIANTRANSFORMATIONOPERATOR3DNONUNIFORM($,$,#4,1.,$,0.5,3.);\n\
            #30=IFCCOLOURRGB($,0.6,0.3,0.2);\n#31=IFCSURFACESTYLERENDERING(#30,0.,$,$,$,$,$,$,.NOTDEFINED.);\n#32=IFCSURFACESTYLE('赤',.BOTH.,(#31));\n#33=IFCMATERIAL('れんが');\n#34=IFCMATERIAL('杉');\n";
        // 種類、参照する形、参照の変換、部材の向き、材料、参照に付ける色、開口
        let mut list = vec![];
        for (map, kinds) in [(13, ["IFCFURNITURE", "IFCWALL"]), (17, ["IFCBUILDINGELEMENTPROXY", "IFCWALL"])] {
            for kind in kinds {
                for to in [20, 21, 23, 24] {
                    for turn in ["$,$", "#6,#7", "#8,#9"] {
                        list.push((kind, map, to, turn, 33, false, false));
                    }
                }
                list.push((kind, map, 20, "$,$", 34, false, false));
                list.push((kind, map, 20, "$,$", 33, true, false));
            }
            list.push(("IFCWALL", map, 20, "$,$", 33, false, true));
        }
        // 同じものを、位置だけを変えて2つずつ置く
        let all: Vec<_> = list.iter().chain(&list).copied().enumerate().collect();
        let make = |some: &[(usize, (&str, u32, u32, &str, u32, bool, bool))]| {
            let mut text = head.to_owned();
            for (n, (kind, map, to, turn, material, red, hole)) in some {
                let i = 1000 + *n as u32 * 40;
                let at = |k: u32| i + k;
                text += &format!("#{}=IFCCARTESIANPOINT(({:?},{:?},{:?}));\n#{}=IFCAXIS2PLACEMENT3D(#{},{turn});\n#{}=IFCLOCALPLACEMENT($,#{});\n", at(0), *n as f64 * 7.123, *n as f64 * -1.017, *n as f64 * 0.25, at(1), at(0), at(2), at(1));
                text += &format!("#{}=IFCMAPPEDITEM(#{map},#{to});\n#{}=IFCSHAPEREPRESENTATION($,'Body','MappedRepresentation',(#{}));\n#{}=IFCPRODUCTDEFINITIONSHAPE($,$,(#{}));\n#{}={kind}('e{n}',$,'e',$,$,#{},#{},$,$);\n", at(3), at(4), at(3), at(5), at(4), at(6), at(2), at(5));
                text += &format!("#{}=IFCRELASSOCIATESMATERIAL('m{n}',$,$,$,(#{}),#{material});\n", at(7), at(6));
                if *red {
                    text += &format!("#{}=IFCSTYLEDITEM(#{},(#32),$);\n", at(8), at(3));
                }
                if *hole {
                    text += &block(at(10), [0.05, -0.5, 0.2], [0.3, 2.0, 0.4]);
                    text += &format!("#{}=IFCSHAPEREPRESENTATION($,'Body','CSG',(#{}));\n#{}=IFCPRODUCTDEFINITIONSHAPE($,$,(#{}));\n#{}=IFCOPENINGELEMENT('o{n}',$,'o',$,$,#{},#{},$,$);\n#{}=IFCRELVOIDSELEMENT('v{n}',$,$,$,#{},#{});\n",
                        at(14), at(10), at(15), at(14), at(16), at(2), at(15), at(17), at(6), at(16));
                }
            }
            let i = read(File::parse((text + "ENDSEC;\nEND-ISO-10303-21;\n").into_bytes()).unwrap(), How::View, &Rules::default()).unwrap();
            let paint = |p: Option<Id>| p.map(|p| { let p = &i.paints[p as usize]; (p.name.clone(), p.rgb, p.choice) });
            let look = |slot: &u8| i.paints.iter().find(|p| p.slot == *slot).map(|p| (p.name.clone(), p.rgb, p.choice));
            let out: Vec<String> = i.elements.iter().map(|(ty, body)| {
                let t = &i.types[*ty];
                let own = format!("{:?} {:?} {:?} {:?}", t.role, t.section, paint(t.paint), paint(t.inner_paint));
                let Body::Mesh { at, angle, shape, .. } = body else { return format!("{own} {body:?}") };
                let s = &i.shapes[*shape as usize];
                format!("{own} {at:?} {angle} {:?} {:?} {:?}", s.pos, s.idx, s.mat.iter().map(look).collect::<Vec<_>>())
            }).collect();
            (out, i.built)
        };
        let (together, built) = make(&all);
        let alone: Vec<String> = all.iter().flat_map(|e| make(&[*e]).0).collect();
        assert_eq!((together.len(), alone.len()), (all.len(), all.len()));
        for (k, (a, b)) in together.iter().zip(&alone).enumerate() {
            assert_eq!(a, b, "{:?}", all[k]);
        }
        let lumps = together.iter().filter(|t| t.starts_with("Object") || t.contains("Block")).count();
        assert!(built * 2 <= lumps + 2 && lumps > 60, "同じ形を何度も作っている: {built} / {lumps}");
    }

    /// 寸法を読み取れない壁にも、開口があく
    #[test]
    fn openings_are_cut_from_lumps() {
        let slab = "#80=IFCCARTESIANPOINT((0.5,-0.1,0.9));\n#81=IFCAXIS2PLACEMENT3D(#80,$,$);\n#82=IFCLOCALPLACEMENT(#11,#81);\n";
        // 上端が山形の、厚さの変わる壁。断面を x 方向へ押し出す。
        let shape = "#20=IFCEXTRUDEDAREASOLID(#21,#22,#23,4.);\n#22=IFCAXIS2PLACEMENT3D(#4,#24,#25);\n#23=IFCDIRECTION((0.,0.,1.));\n#24=IFCDIRECTION((1.,0.,0.));\n#25=IFCDIRECTION((0.,1.,0.));\n\
            #21=IFCARBITRARYCLOSEDPROFILEDEF(.AREA.,$,#26);\n#26=IFCPOLYLINE((#27,#28,#29,#30,#27));\n\
            #27=IFCCARTESIANPOINT((0.,0.));\n#28=IFCCARTESIANPOINT((0.4,0.));\n#29=IFCCARTESIANPOINT((0.2,3.));\n#30=IFCCARTESIANPOINT((0.,3.));\n";
        let hole = slab.to_owned() + &block(83, [0.0; 3], [1.6, 0.8, 1.1])
            + "#86=IFCSHAPEREPRESENTATION($,'Body','CSG',(#83));\n#87=IFCPRODUCTDEFINITIONSHAPE($,$,(#86));\n#88=IFCOPENINGELEMENT('o',$,'o',$,$,#82,#87,$,$);\n#89=IFCRELVOIDSELEMENT('v',$,$,$,#14,#88);\n";
        for place in [FLAT, TILTED] {
            let (n, whole, _) = one("IFCWALL", shape, 20, place, "");
            assert!(n == 0 && (whole - 0.3 * 3.0 * 4.0).abs() < 1e-4, "{n} {whole}");
            let (_, v, r) = one("IFCWALL", shape, 20, place, &hole);
            // 高さ z での厚さは 0.4 − 0.2 z / 3。高さ 0.9〜2.0 の平均の厚さを掛ける。
            let gone = 1.6 * 1.1 * (0.4 - 0.2 * 1.45 / 3.0);
            assert!((whole - v - gone).abs() < 1e-4, "{whole} {v} {gone}");
            assert!(!r.contains("開口をあけられなかった"), "{r}");
        }
    }

    /// 材料に付いた色、層の内と外、敷地の位置と真北、部材の情報を読む。Archicad の書き出しと同じ形にしてある。
    #[test]
    fn colors_layers_and_site_are_read() {
        let text = "ISO-10303-21;\nHEADER;\nFILE_SCHEMA(('IFC2X3'));\nENDSEC;\nDATA;\n\
            #1=IFCSIUNIT(*,.LENGTHUNIT.,$,.METRE.);\n#2=IFCUNITASSIGNMENT((#1));\n#3=IFCPROJECT('p',$,'p',$,$,$,$,(#60),#2);\n\
            #4=IFCCARTESIANPOINT((0.,0.,0.));\n#5=IFCAXIS2PLACEMENT3D(#4,$,$);\n#6=IFCAXIS2PLACEMENT2D(#4,$);\n#8=IFCDIRECTION((0.,0.,1.));\n#11=IFCLOCALPLACEMENT($,#5);\n\
            #60=IFCGEOMETRICREPRESENTATIONCONTEXT($,'Model',3,0.01,#5,#61);\n#61=IFCDIRECTION((0.5,0.8660254));\n\
            #62=IFCSITE('s',$,'敷地',$,$,#11,$,$,.ELEMENT.,(35,30,0,0),(139,-0,45,0),0.,$,$);\n\
            #20=IFCRECTANGLEPROFILEDEF(.AREA.,$,#21,4.,0.2);\n#21=IFCAXIS2PLACEMENT2D(#22,$);\n#22=IFCCARTESIANPOINT((2.,0.1));\n#23=IFCEXTRUDEDAREASOLID(#20,#5,#8,3.);\n\
            #12=IFCSHAPEREPRESENTATION($,'Body','SweptSolid',(#23));\n#13=IFCPRODUCTDEFINITIONSHAPE($,$,(#12));\n#14=IFCWALLSTANDARDCASE('w',$,'外壁A',$,$,#11,#13,'T1');\n\
            #30=IFCMATERIAL('れんが');\n#31=IFCMATERIAL('断熱材');\n#32=IFCMATERIAL('しっくい');\n#33=IFCMATERIALLAYER(#30,0.1,$);\n#34=IFCMATERIALLAYER(#31,0.08,$);\n#35=IFCMATERIALLAYER(#32,0.02,$);\n\
            #36=IFCMATERIALLAYERSET((#33,#34,#35),'W');\n#37=IFCMATERIALLAYERSETUSAGE(#36,.AXIS2.,.POSITIVE.,0.);\n#38=IFCRELASSOCIATESMATERIAL('m',$,$,$,(#14),#37);\n\
            #40=IFCCOLOURRGB($,0.6,0.3,0.2);\n#41=IFCSURFACESTYLERENDERING(#40,0.,$,$,$,$,$,$,.NOTDEFINED.);\n#42=IFCSURFACESTYLE('赤い面',.BOTH.,(#41));\n#43=IFCPRESENTATIONSTYLEASSIGNMENT((#42));\n\
            #44=IFCSTYLEDITEM($,(#43),$);\n#45=IFCSTYLEDREPRESENTATION(#60,'Style','Material',(#44));\n#46=IFCMATERIALDEFINITIONREPRESENTATION($,$,(#45),#30);\n\
            #50=IFCPROPERTYSINGLEVALUE('FireRating',$,IFCLABEL('1時間耐火'),$);\n#51=IFCPROPERTYSINGLEVALUE('ThermalTransmittance',$,IFCTHERMALTRANSMITTANCEMEASURE(0.45),$);\n\
            #52=IFCPROPERTYSET('q',$,'Pset_WallCommon',$,(#50,#51));\n#53=IFCRELDEFINESBYPROPERTIES('r',$,$,$,(#14),#52);\nENDSEC;\nEND-ISO-10303-21;\n";
        let i = read(File::parse(text.into()).unwrap(), How::View, &Rules::default()).unwrap();
        assert_eq!((i.site.latitude, i.site.longitude, i.site.north), (Some(35.5), Some(139.0125), -30.0));
        let [(ty, Body::Wall { a, b, .. })] = &i.elements[..] else { panic!("{:?}", i.elements) };
        let t = &i.types[*ty];
        let look = |p: Option<Id>| p.map(|p| &i.paints[p as usize]).map(|p| (p.name.as_str(), p.rgb, p.look().pattern as u32));
        // 層は +y の向きに並ぶので、-y の側がれんが、+y の側がしっくい
        let first = Some(("れんが／赤い面", Some([153, 77, 51]), crate::palette::Pattern::Brick as u32));
        let last = Some(("しっくい", None, crate::palette::Pattern::Stucco as u32));
        let left_is_up = b.x > a.x;
        assert_eq!((look(t.paint), look(t.inner_paint)), if left_is_up { (first, last) } else { (last, first) });
        let facts: Vec<&Fact> = i.told[0].iter().map(|k| &i.facts[*k as usize]).collect();
        assert_eq!(facts[1].1, [("れんが", "100 mm"), ("断熱材", "80 mm"), ("しっくい", "20 mm")].map(|(a, b)| (a.to_owned(), b.to_owned())));
        assert_eq!(facts[2].1[1], ("ThermalTransmittance".to_owned(), "0.45 W/(m²·K)".to_owned()));
        // 選び直した対応があれば、それを使う
        let rules: Rules = serde_json::from_str(r#"{"shared":{"しっくい":{"Whole":[30,[1,2,3]]}}}"#).unwrap();
        let i = read(File::parse(text.into()).unwrap(), How::View, &rules).unwrap();
        assert!(i.paints.iter().any(|p| p.name == "しっくい" && p.choice == 30 && p.tint == Some([1, 2, 3])));
    }

    /// 見るために読むと、窓とドアは IFC の形のまま、別の部材になる
    #[test]
    fn windows_keep_their_own_shape_for_viewing() {
        let mut d = Doc::open(&crate::doc::tests::temp("ifc-view")).unwrap();
        create(&mut d, Template::Home);
        let mut m = Model::default();
        m.rebuild(&d.data, &mut Scene::default());
        let text = crate::ifc::written(&d.data, &m, "x", 1, "2026-01-01T00:00:00");
        let count = |how: How| {
            let i = read(File::parse(text.clone().into()).unwrap(), how, &Rules::default()).unwrap();
            let fills: usize = i.elements.iter().map(|e| if let Body::Wall { openings, .. } = &e.1 { openings.iter().filter(|o| o.fill != Fill::Open).count() } else { 0 }).sum();
            let names = |n: &str| i.elements.iter().filter(|e| i.types[e.0].name == n).count();
            (fills, names("取込 窓") + names("取込 ドア"), i.elements.len())
        };
        let (edit, view) = (count(How::Edit), count(How::View));
        assert!(edit.0 > 10 && edit.1 == 0, "{edit:?}");
        assert_eq!((view.0, view.1, view.2), (0, edit.0, edit.2 + edit.0));
    }

    #[test]
    fn types_with_the_same_name_are_numbered_and_the_same_contents_are_shared() {
        let ty = |name: &str, t: f64| Type { name: name.into(), section: Section::Plate { t }, ..Default::default() };
        let mut types = Types::default();
        // 「壁 2」という名前が元からあれば、番号を飛ばす
        let list = [("壁", 100.0), ("壁 2", 100.0), ("壁", 120.0), ("壁", 100.0), ("壁", 150.0), ("壁 2", 200.0)].map(|(n, t)| types.find(ty(n, t)));
        assert_eq!(list, [0, 1, 2, 0, 3, 4]);
        assert_eq!(types.list.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["壁", "壁 2", "壁 3", "壁 4", "壁 2 2"]);
    }

    #[test]
    fn walls_are_read_from_rectangles_and_arcs() {
        let p = |v: &[[f64; 2]]| v.iter().map(|p| DVec2::from(*p)).collect::<Vec<_>>();
        let (a, b, bulge, t) = core(&p(&[[0.0, -100.0], [5000.0, -100.0], [5000.0, 100.0], [0.0, 100.0]])).unwrap();
        assert_eq!((a.distance(b), bulge, t), (5000.0, 0.0, 200.0));
        // L字や、壁にならない形は受け付けない
        assert!(core(&p(&[[0.0, 0.0], [3000.0, 0.0], [3000.0, 200.0], [200.0, 200.0], [200.0, 3000.0], [0.0, 3000.0]])).is_none());
        let arc = |r: f64| (0..=12).map(move |i| DVec2::from_angle(i as f64 / 12.0 * 1.5) * r);
        let ring: Vec<DVec2> = arc(5100.0).chain(arc(4900.0).collect::<Vec<_>>().into_iter().rev()).collect();
        let (a, b, bulge, t) = core(&ring).unwrap();
        let path = crate::path::Path::new(a, b, bulge);
        assert!((path.len() - 7500.0).abs() < 1.0 && (t - 200.0).abs() < 1e-6, "{} {t}", path.len());
    }
}
