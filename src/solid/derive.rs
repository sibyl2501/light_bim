//! 建物全体の立体と、変更した部材の反映。
//!
//! 部材1つの立体の求め方（取り合い）は joint.rs にある。結果は保存せず、部材を変更したら、近くの部材だけを求め直す。
//!
//! Model の主な関数
//! - rebuild：全部材を求め直す。ファイルを開いたときなどに使う
//! - update：変更（Change）から、影響を受ける部材を選んで求め直す
//! - place：選んだ部材の立体を求め、表示用の索引（Scene）に入れる。rebuild と update は、最後にこれを呼ぶ
//! - repaint、veil、highlight、advance：立体は求め直さず、索引の色、印、位置だけを書き換える
//! - check：支えのない梁など、構造として不自然な所を探す

use crate::asset::{Asset, Content, Texture};
use crate::doc::{Body, Change, Data, Element, Id, Item, Point, Role, Type};
use crate::geometry::Kind;
use crate::ids::{Build, CellMap, IdMap, IdSet, Selection};
use crate::joint::*;
use crate::layers::Layer;
use crate::model::Shape;
use crate::palette::Skins;
use crate::pool::Source;
use crate::roof::Cover;
use crate::scene::{BOX, CATEGORY_SHIFT, HOVERED, Instance, LOOSE, SELECTED, Scene, TONED, VEILED, group_key};
use glam::{DVec2, DVec3, Vec3};
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, RwLock};

/// 使わなくなった形状を、この数までは残しておく。元に戻す操作で、また使うことが多いため。
const SPARE: usize = 4096;

/// 敷地の面の分類番号。Role の番号の次。
pub const GROUND: u32 = Role::ALL.len() as u32;

/// 素材の表の位置と、表示を切り替えるための分類
fn style(skins: &Skins, veiled: &HashSet<Id>, data: &Data, e: &Element) -> Option<u32> {
    let t = data.types.get(&e.ty)?;
    // 敷地の面は、植栽とは別に表示を切り替える
    let ground = t.role == Role::Site && matches!(e.body, Body::Slab { .. });
    let category = if veiled.contains(&e.ty) { VEILED } else if ground { GROUND } else { t.role as u32 };
    // 頂点が色を持つのは、開口をあけていない、画像付きの立体だけ
    let toned = matches!(&e.body, Body::Mesh { shape, cuts, .. } if cuts.is_empty() && matches!(data.assets.get(shape), Some(Asset { content: Content::Shape(s), .. }) if !s.tone.is_empty()));
    let loose = matches!(&e.body, Body::Mesh { shape, .. } if matches!(data.assets.get(shape), Some(Asset { content: Content::Shape(s), .. }) if s.is_loose()));
    // 下位8ビットが素材の番号、12ビット目が頂点の色の印、13ビット目が直方体で代用しない印、16ビット目からが分類（scene.rs の Instance::style）
    Some(skins.of(e.ty) | category << CATEGORY_SHIFT | if toned { TONED } else { 0 } | if loose { LOOSE } else { 0 })
}

/// 時刻に合わせて動かす部材。1つの動きの部材は、位置によらず1つのまとまりに入れ、まとめて書き換える。
struct Rider {
    chunk: usize,
    /// 今のずれ（m）
    shift: Vec3,
    /// 動く前の中心。まとまりの中の並びと同じ順。
    base: Vec<Vec3>,
}

/// 動きの部材を入れるまとまりの、chunk_ids での x。位置から決まる番号とは重ならない。
const RIDERS: i32 = i32::MIN;

/// 建物全体の立体と、それを表示用の索引へ反映する処理。
/// 編集データの変更を受け取り、変わった部材の Instance を scene.rs の Scene に書き込む。画面は、その Scene だけを見て描く。
#[derive(Default)]
pub struct Model {
    /// plan と net は、別のスレッドの計算と共有する（share）。共有している間に編集したら、そのときに複製する。
    plan: Arc<Plan>,
    shapes: Arc<RwLock<Vec<Arc<Shape>>>>,
    /// 種類ごとに、パラメータ（f32 のビット列）から形状の番号を引く表
    shape_ids: HashMap<Kind, HashMap<Vec<u32>, u32, Build>>,
    /// 形状がこの数になったら、使っていないものを数える
    recount: usize,
    chunk_ids: HashMap<(i32, i32, i32), usize, Build>,
    /// 部材が入っているまとまり
    home: IdMap<usize>,
    pub net: Arc<IdMap<Net>>,
    /// 選択中の部材の印と、それを求めたときの選択の番号、指している部材
    flags: IdMap<u32>,
    shown: u64,
    hovered: Option<Id>,
    pub skins: Skins,
    /// 隠している符号
    pub veiled: HashSet<Id>,
    /// 動く部材と、その動きの番号
    rides: IdMap<Id>,
    riders: BTreeMap<Id, Rider>,
    /// 部材を動かした時刻（秒）
    time: f64,
}

/// 変わった部材の番号と、変更前、変更後の内容
type Move<'a> = (Id, Option<&'a Element>, Option<&'a Element>);

/// 変更の並びから集めた、部材そのもの以外の変わったもの。これらを使っている部材も、立体を求め直す。
struct Altered<'a> {
    /// 断面や材料の変わった符号と、変更前の内容（新しく加えた符号なら None）。色だけの変更は含めない
    types: HashMap<Id, Option<&'a Type>>,
    /// 高さの変わった階
    levels: HashSet<Id>,
    /// 差し替わった素材（取り込んだ立体など）
    assets: HashSet<Id>,
}

/// `reindex` で調べた、影響の及ぶ範囲
struct Reach {
    /// 立体を求め直す部材
    touched: IdSet,
    /// 影響を調べる平面の区画と、その中で変わった部材の高さの範囲
    hit: CellMap<(f64, f64)>,
    /// 変わった屋根の、平面での範囲。上端を屋根に合わせている壁も求め直すために使う
    roofs: Vec<(DVec2, DVec2)>,
    /// 大半の部材が変わるので、隣を探さずに全部材を求め直すか
    most: bool,
}

impl<'a> Altered<'a> {
    fn new(changes: &'a [Change]) -> Self {
        let (mut types, mut levels, mut assets) = (HashMap::new(), HashSet::new(), HashSet::new());
        for c in changes {
            match (&c.before, &c.after) {
                (Some(Item::Type(a)), Some(Item::Type(b))) => {
                    // カーテンウォールは、枠の色とガラスの種類も形に含まれる
                    let glazing = a.role == Role::Curtain && (a.finish, a.inner) != (b.finish, b.inner);
                    if glazing || (a.role, a.material, a.section, a.part) != (b.role, b.material, b.section, b.part) {
                        types.insert(c.id, Some(a));
                    }
                }
                (Some(Item::Type(a)), _) => drop(types.insert(c.id, Some(a))),
                (_, Some(Item::Type(_))) => drop(types.insert(c.id, None)),
                (Some(Item::Level(a)), Some(Item::Level(b))) if a.z == b.z => {}
                (Some(Item::Level(_)), _) | (_, Some(Item::Level(_))) => drop(levels.insert(c.id)),
                (Some(Item::Asset(_)), _) | (_, Some(Item::Asset(_))) => drop(assets.insert(c.id)),
                _ => {}
            }
        }
        Altered { types, levels, assets }
    }

    /// 形や位置の変わる部材と、変更前後の内容。direct は部材そのものを変更した番号で、残りは、符号、階、素材を変えたために形が変わる部材。
    fn moves<'b>(&self, data: &'b Data, changes: &'b [Change], direct: &IdSet) -> Vec<Move<'b>> {
        let Altered { types, levels, assets } = self;
        let mut moves: Vec<Move> = changes
            .iter()
            .filter(|c| direct.contains(&c.id))
            .map(|c| (c.id, c.before.as_ref().and_then(Item::element), c.after.as_ref().and_then(Item::element)))
            .collect();
        if !types.is_empty() || !levels.is_empty() || !assets.is_empty() {
            let hit: Vec<(&Id, &Element)> = data
                .elements
                .par_iter()
                .filter(|(id, e)| {
                    let shape = matches!(&e.body, Body::Mesh { shape, .. } if assets.contains(shape));
                    (shape || types.contains_key(&e.ty) || e.points().iter().any(|p| levels.contains(&p.level))) && !direct.contains(*id)
                })
                .collect();
            moves.extend(hit.into_iter().map(|(id, e)| (*id, Some(e), Some(e))));
        }
        moves
    }
}

impl Model {
    /// 別のスレッドの計算に渡す、今の状態の写し。大きな表は共有するので、すぐに作れる。編集を反映するための表は含まない。
    pub fn share(&self) -> Arc<Model> {
        let shapes = Arc::new(RwLock::new(self.shapes.read().unwrap().clone()));
        Arc::new(Model { plan: self.plan.clone(), shapes, net: self.net.clone(), skins: self.skins.clone(), veiled: self.veiled.clone(), ..Default::default() })
    }

    pub fn source(&self) -> Source {
        let shapes = self.shapes.clone();
        Box::new(move |id| {
            let s = shapes.read().unwrap()[id as usize].clone();
            Ok(Shape { kind: s.kind, params: s.params.clone() })
        })
    }

    /// 点 p から r（mm）以内に、端点・中点・角・円弧の中心・軸線のどれかがある部材。
    /// 少し遠いものも含む。範囲が広すぎて、全部を調べた方が早いときは None。
    pub fn near(&self, p: DVec2, r: f64) -> Option<Vec<Id>> {
        // 索引は線を約1mごとに区切って作るので、その分だけ広く探す
        let r = r + CELL / 2.0;
        if r > 60_000.0 {
            return None;
        }
        let (lo, hi) = (cell(p - r), cell(p + r));
        let mut out: Vec<Id> = vec![];
        for x in lo.0..=hi.0 {
            for y in lo.1..=hi.1 {
                out.extend([&self.plan.cells, &self.plan.spots].iter().filter_map(|m| m.get(&(x, y))).flatten());
            }
        }
        out.sort_unstable();
        out.dedup();
        Some(out)
    }

    /// 使わなくなった形状が、使っている形状よりずっと多くなったか。
    /// 数えるのに全部材を調べるので、前に数えたときの2倍に増えるまでは数え直さない。
    pub fn bloated(&mut self, scene: &Scene) -> bool {
        let all = self.shape_count();
        if all < self.recount.max(SPARE) {
            return false;
        }
        self.recount = all * 2;
        let used: HashSet<u32, Build> = scene.instances.iter().map(|i| i.shape).collect();
        all > used.len() * 2 + SPARE
    }

    /// 形状をすべて捨て、使っているものだけを作り直す。形状の番号が変わるので、
    /// 番号ごとに形状を保存している Engine も、続けて renew で作り直す。
    pub fn renumber(&mut self, data: &Data, scene: &mut Scene) {
        self.shapes = Default::default();
        self.shape_ids.clear();
        self.recount = 0;
        self.rebuild(data, scene);
    }

    pub fn shape_count(&self) -> usize {
        self.shapes.read().unwrap().len()
    }

    pub fn shape(&self, id: u32) -> Arc<Shape> {
        self.shapes.read().unwrap()[id as usize].clone()
    }

    /// 置いてある部材1つの立体。続けて多く求めるときは joiner を使う。
    #[cfg(test)]
    pub fn solid(&self, data: &Data, id: Id) -> Option<Solid> {
        Joiner::new(data, &self.plan).solid(id, data.elements.get(&id)?)
    }

    /// 多くの部材の立体を続けて求めるための準備。1つずつ solid を呼ぶより速い。
    pub fn joiner<'a>(&'a self, data: &'a Data) -> Joiner<'a> {
        Joiner::prepared(data, &self.plan)
    }

    /// 複数の部材の立体。形のない部材は省く。
    pub fn solids(&self, data: &Data, ids: &[Id]) -> Vec<(Id, Solid)> {
        let joiner = self.joiner(data);
        ids.par_iter().filter_map(|i| Some((*i, joiner.solid(*i, data.elements.get(i)?)?))).collect()
    }

    /// 層ごとの立体。層のない部材や、分けられない形では空。
    pub fn layers(&self, data: &Data, id: Id) -> Vec<(Layer, Solid)> {
        let Some((e, t)) = data.elements.get(&id).and_then(|e| Some((e, data.types.get(&e.ty)?))) else { return vec![] };
        if t.layers.len() < 2 || !matches!(e.body, Body::Wall { .. } | Body::Slab { .. }) {
            return vec![];
        }
        let joiner = Joiner::new(data, &self.plan);
        let mut from = 0.0;
        t.layers
            .iter()
            .filter_map(|l| {
                let s = joiner.slice(id, e, Some((from, l.t)));
                from += l.t;
                Some((*l, s?))
            })
            .collect()
    }

    /// まだ置いていない部材の立体
    pub fn preview(&self, data: &Data, e: &Element) -> Option<Solid> {
        Joiner::new(data, &self.plan).solid(Id::MAX, e)
    }

    /// 全部材を求め直す
    pub fn rebuild(&mut self, data: &Data, scene: &mut Scene) {
        let mut plan = Plan::default();
        for (id, e) in &data.elements {
            plan.insert(*id, e, data);
        }
        self.plan = plan.into();
        self.dress(data, scene);
        self.board(data);
        let all: IdSet = data.elements.keys().chain(self.home.keys()).copied().collect();
        self.place(data, scene, &all);
    }

    /// 符号の仕上げから、素材の表を作り直す。戻り値は前の表。
    fn dress(&mut self, data: &Data, scene: &mut Scene) -> Skins {
        let old = std::mem::replace(&mut self.skins, Skins::new(&data.types, &data.paints));
        if scene.looks != self.skins.rows {
            scene.looks.clone_from(&self.skins.rows);
            let image = |id: &Id| if let Content::Texture(t) = &data.assets.get(id)?.content { Some(t.clone()) } else { None };
            // 画像が見つからないときも、番号がずれないようにする
            let blank = || Arc::new(Texture::blank());
            scene.images = self.skins.images.iter().map(|i| image(i).unwrap_or_else(blank)).collect();
            scene.looks_version += 1;
            scene.version += 1;
        }
        old
    }

    /// どの部材がどの動きに入っているかを、索引にまとめ直す。2つの動きに入っている部材は、番号の小さい方で動かす。
    fn board(&mut self, data: &Data) {
        self.rides.clear();
        for (id, m) in data.motions.iter().rev() {
            self.rides.extend(m.members.iter().map(|i| (*i, *id)));
        }
        self.riders.clear();
    }

    /// 部材を、時刻 t（秒）の位置に動かす。立体は求め直さず、表示用の索引の中心だけを書き換える。
    pub fn advance(&mut self, data: &Data, scene: &mut Scene, t: f64) {
        self.time = t;
        let mut old = vec![];
        for (id, r) in &mut self.riders {
            let shift = data.motions.get(id).map_or(Vec3::ZERO, |m| (m.shift(t) / 1000.0).as_vec3());
            if shift != r.shift {
                r.shift = shift;
                old.push(scene.carry(r.chunk, &r.base, shift));
            }
        }
        if !old.is_empty() {
            (scene.shifts, scene.moment) = (scene.shifts + 1, (t as f32).to_bits());
            scene.vacate(old);
        }
    }

    /// 変更した部材と、その影響を受ける部材だけを求め直す
    ///
    /// 1. 変更の内容から、変わった符号、階、素材を集める
    /// 2. それを使っている部材も含めて、形や位置の変わる部材（moves）を決める
    /// 3. moves の、変更前と変更後の両方の位置で、周りの区画と高さの範囲（hit）を集める
    /// 4. hit に掛かる部材も touched に加える。柱を動かすと、そこで止まっていた梁の長さも変わるため
    /// 5. touched の部材を place で求め直す
    pub fn update(&mut self, data: &Data, scene: &mut Scene, changes: &[Change]) {
        // 形の変わる符号（変更前の内容）、色だけが変わる符号、高さの変わる階、差し替わった素材
        let altered = Altered::new(changes);
        // 仕上げの変わった符号は、表の位置が変わったときだけ部材に書き込む
        let paints: HashSet<Id> = if changes.iter().any(|c| matches!((&c.before, &c.after), (Some(Item::Type(_) | Item::Paint(_)), _) | (_, Some(Item::Type(_) | Item::Paint(_))))) {
            let old = self.dress(data, scene);
            self.skins.moved(&old).collect()
        } else {
            HashSet::new()
        };
        // direct は、部材そのものを変更した番号。残りの moves は、符号、階、素材を変えたために形が変わる部材。
        let direct: IdSet = changes.iter().filter(|c| matches!((&c.before, &c.after), (Some(Item::Element(_)), _) | (_, Some(Item::Element(_))))).map(|c| c.id).collect();
        let moves = altered.moves(data, changes, &direct);

        let Reach { mut touched, hit, roofs, most } = self.reindex(data, &moves, &direct, &altered);
        if !roofs.is_empty() {
            touched.extend(data.elements.iter().filter_map(|(id, e)| {
                let Body::Wall { a, b, attach: true, .. } = &e.body else { return None };
                let r = 1000.0 + a.xy().distance(b.xy()) / 2.0;
                let mid = (a.xy() + b.xy()) / 2.0;
                roofs.iter().any(|(lo, hi)| (mid - r).cmple(*hi).all() && (mid + r).cmpge(*lo).all()).then_some(*id)
            }));
        }
        // 同じ区画にあっても、高さの重ならない部材（別の階の梁など）は取り合わないので除く
        for (c, z) in hit.into_iter().filter(|_| !most) {
            touched.extend(self.plan.cells.get(&c).into_iter().flatten().filter(|i| {
                data.elements.get(i).is_none_or(|e| {
                    let s = span(e, section_size(e, data).1, data);
                    s.0 <= z.1 && s.1 >= z.0
                })
            }));
        }
        if changes.iter().any(|c| matches!((&c.before, &c.after), (Some(Item::Motion(_)), _) | (_, Some(Item::Motion(_))))) {
            // 動きに入れた部材と外した部材を、まとまりに入れ直す
            touched.extend(self.rides.keys());
            self.board(data);
            touched.extend(self.rides.keys());
        }
        // 視点、寸法、部屋などの変更では立体が変わらないので、図やレンダリングを作り直させない
        if !touched.is_empty() {
            self.place(data, scene, &touched);
        }
        if !paints.is_empty() {
            self.repaint(data, scene, &paints, &touched);
        }
    }

    /// 変わった部材 moves について、平面の区画の索引（self.plan）を直し、影響の及ぶ範囲を調べる。
    /// 変更前の位置も範囲に入れるのは、部材がなくなった所で、隣の部材が元の長さに戻るため。
    fn reindex(&mut self, data: &Data, moves: &[Move], direct: &IdSet, altered: &Altered) -> Reach {
        let Altered { types, levels, .. } = altered;
        // 変更前の断面は、索引から外す位置を決めるのに使う
        let size = |ty: Id| match types.get(&ty) {
            Some(before) => before.map(|t: &Type| t.section.size()),
            None => data.types.get(&ty).map(|t| t.section.size()),
        }.unwrap_or_default();
        let mut touched: IdSet = IdSet::with_capacity_and_hasher(moves.len() * 2, Build::default());
        // 影響を調べる区画と、その中で変わった部材の高さの範囲
        let mut hit: CellMap<(f64, f64)> = CellMap::default();
        // 屋根が変わったら、上端を屋根に合わせている壁も求め直す
        let mut roofs = vec![];
        // 大半の部材が変わるなら、隣を探さずに全部材を求め直す
        let solid = |m: &Move| [m.1, m.2].into_iter().flatten().any(|e| !e.is_line());
        let most = moves.iter().filter(|m| solid(m)).count() * 3 > data.elements.len();
        if most {
            touched.extend(data.elements.keys());
        }
        let plan = Arc::make_mut(&mut self.plan);
        for m in moves {
            let (id, before, after) = m;
            // 平面の線には立体がないので、索引だけを直す
            if solid(m) {
                touched.insert(*id);
            }
            // 高さだけが変わった部材は、平面の索引はそのままでよい
            let still = !direct.contains(id) && after.is_some_and(|e| !types.contains_key(&e.ty));
            if still && most && plan.roofs.is_empty() {
                continue;
            }
            let (old, new) = (before.map(|e| cells(e, size(e.ty))).unwrap_or_default(), after.map(|e| cells(e, section_size(e, data))).unwrap_or_default());
            replace(&mut plan.cells, *id, &old, &new);
            replace(&mut plan.spots, *id, &before.map(spots).unwrap_or_default(), &after.map(spots).unwrap_or_default());
            // 階の高さが変わったときは、前の高さが分からないので、全部の高さを対象にする
            let tall = |e: &Element, h: f64| if levels.is_empty() { span(e, h, data) } else { (f64::MIN, f64::MAX) };
            let (was, now) = (before.map(|e| tall(e, size(e.ty).1)), after.map(|e| tall(e, section_size(e, data).1)));
            for (cells, z) in [(old, was), (new, now)] {
                for (c, z) in cells.into_iter().filter_map(|c| Some((c, z?))) {
                    let h = hit.entry(c).or_insert(z);
                    *h = (h.0.min(z.0), h.1.max(z.1));
                }
            }
            roofs.extend(plan.roofs.remove(id));
            if let Some(c) = after.and_then(|e| Cover::new(e, data)) {
                roofs.push(c.bounds());
                plan.roofs.insert(*id, c.bounds());
            }
        }
        Reach { touched, hit, roofs, most }
    }

    /// 形はそのままで、色だけを変える
    fn repaint(&self, data: &Data, scene: &mut Scene, types: &HashSet<Id>, done: &IdSet) {
        let ids: IdSet = data.elements.iter().filter(|(i, e)| types.contains(&e.ty) && !done.contains(*i)).map(|e| *e.0).collect();
        let homes: HashSet<usize> = ids.iter().filter_map(|i| self.home.get(i)).copied().collect();
        for c in homes {
            let range = scene.chunk_range(c);
            for k in range.clone() {
                let Some(e) = Some(scene.ids[k]).filter(|i| ids.contains(i)).and_then(|i| data.elements.get(&i)) else { continue };
                let s = &mut scene.instances[k].style;
                // 素材の番号（下位8ビット）だけを書き換え、分類や選択の印は残す
                *s = *s & !0xFF | style(&self.skins, &self.veiled, data, e).unwrap_or(0) & 0xFF;
            }
            scene.dirty.push(range.start as u32..range.end as u32);
            scene.version += 1;
        }
    }

    /// ids の部材の立体を求め直し、表示用の索引（Scene）に反映する。
    /// 求める → 形状に番号を付ける → 24×24×8m のまとまりに分ける → 変わったまとまりだけ差し替える、の順に進む。
    fn place(&mut self, data: &Data, scene: &mut Scene, ids: &IdSet) {
        // 動く部材が変わったら、同じ動きの部材もまとめて置き直す。動く前の中心を、いつも正確に求めるため。
        let hit: HashSet<Id> = if self.rides.is_empty() { HashSet::new() } else { ids.iter().filter_map(|i| self.rides.get(i)).copied().collect() };
        let whole: IdSet;
        let ids = if hit.is_empty() { ids } else {
            whole = ids.iter().copied().chain(self.rides.iter().filter(|r| hit.contains(r.1)).map(|r| *r.0)).collect();
            &whole
        };
        let shifts: HashMap<Id, Vec3> = hit.iter().filter_map(|m| Some((*m, (data.motions.get(m)?.shift(self.time) / 1000.0).as_vec3()))).collect();
        let mut bases: IdMap<Vec3> = IdMap::default();
        // ごく一部だけなら、必要な線材をその都度求める方が速い。境目は `light-bim work` で測って決めた。
        let joiner = if ids.len() * 50 > data.elements.len() { Joiner::prepared(data, &self.plan) } else { Joiner::new(data, &self.plan) };
        let mut list: Vec<Id> = ids.iter().copied().collect();
        list.par_sort_unstable();
        let mut groups: HashMap<usize, Vec<(Instance, Id)>> = HashMap::new();
        let net = Arc::make_mut(&mut self.net);
        // 求め直す部材を、入っていたまとまりから外す。外すだけで新しい部材が入らないまとまりも作り直すので、
        // 空の一覧を groups に入れておく。
        for id in ids {
            if let Some(c) = self.home.remove(id) {
                groups.entry(c).or_default();
            }
            net.remove(id);
        }
        // 立体は少しずつ求め、一時的に使うメモリを抑える
        for part in list.chunks(1 << 14) {
            let made: Vec<(Id, Solid, u32)> = part
                .par_iter()
                .filter_map(|id| {
                    let e = data.elements.get(id)?;
                    Some((*id, joiner.solid(*id, e)?, style(&self.skins, &self.veiled, data, e)?))
                })
                .collect();
            for (id, s, style) in made {
                let boxed = s.params.is_none();
                // 同じ寸法の形状は1つだけ持つ。大半は登録済みなので、キーを複製せずに探す。
                let shape = s.params.map_or(0, |(kind, params)| {
                    let (known, key): (_, &[u32]) = (self.shape_ids.entry(kind).or_default(), bytemuck::cast_slice(&params));
                    if let Some(n) = known.get(key) {
                        return *n;
                    }
                    let mut list = self.shapes.write().unwrap();
                    let n = list.len() as u32;
                    known.insert(key.to_vec(), n);
                    list.push(Arc::new(Shape { kind, params }));
                    n
                });
                // 床と梁の上面が同じ高さだと、面が重なってちらつくので、表示だけ床を2mm上げる
                let mut center = (s.center + DVec3::Z * if style >> CATEGORY_SHIFT == Role::Floor as u32 { 0.002 } else { 0.0 }).as_vec3();
                // どのまとまりに入れるかは、中心が入る 24×24×8m の区画で決める。動く部材だけは、動きごとに1つにまとめる。
                let k = (s.center / DVec3::new(24.0, 24.0, 8.0)).floor().as_ivec3();
                let ride = self.rides.get(&id).and_then(|m| Some((*m, *shifts.get(m)?)));
                if let Some((_, shift)) = ride {
                    bases.insert(id, center);
                    center += shift;
                }
                let next = self.chunk_ids.len();
                let c = *self.chunk_ids.entry(ride.map_or((k.x, k.y, k.z), |(m, _)| (RIDERS, m as i32, 0))).or_insert(next);
                let hovered = if self.hovered == Some(id) { HOVERED } else { 0 };
                let flags = self.flags.get(&id).copied().unwrap_or(0) | hovered;
                let i = Instance {
                    center: center.into(),
                    shape,
                    half: s.half.into(),
                    style: style | flags | if boxed { BOX } else { 0 },
                    rot: s.rot.as_quat().to_array(),
                };
                groups.entry(c).or_default().push((i, id));
                self.home.insert(id, c);
                net.insert(id, s.net);
            }
        }
        let mut order: Vec<_> = groups.into_iter().collect();
        order.sort_by_key(|g| g.0);
        // 部材が動いたり消えたりすると、その奥の部材が見えるようになる。
        // 前にあった範囲を Scene に渡し、その範囲だけ、隠れた部材の判定をやり直せるようにする。
        let vacated = if ids.len() > 4096 { vec![] } else { vacated(scene, ids, &order) };
        // 変わったまとまりごとに、求め直した部材と、影響を受けなかった部材を合わせ、視野判定の組の順に並べる
        let ready = merged(scene, ids, order);
        for (c, items) in ready {
            scene.set_chunk(c, items);
        }
        for (m, shift) in shifts {
            if let Some(&chunk) = self.chunk_ids.get(&(RIDERS, m as i32, 0)) {
                let base = scene.chunk_range(chunk).map(|k| bases[&scene.ids[k]]).collect();
                self.riders.insert(m, Rider { chunk, shift, base });
            }
        }
        if ids.len() > 4096 {
            // 一度に大きく変わったときは、隠れた部材の判定を初めからやり直す
            scene.vacated.clear();
            scene.version += 1;
            scene.forgotten = scene.version;
        } else {
            scene.vacate(vacated.concat());
        }
    }

    /// 隠す符号を替える。形はそのままで、部材の分類番号だけを書き換える。
    pub fn veil(&mut self, data: &Data, scene: &mut Scene, types: HashSet<Id>) {
        if types == self.veiled {
            return;
        }
        let changed: HashSet<Id> = self.veiled.symmetric_difference(&types).copied().collect();
        self.veiled = types;
        for c in 0..scene.chunks.len() {
            let range = scene.chunk_range(c);
            let mut hit = false;
            for k in range.clone() {
                let Some(e) = data.elements.get(&scene.ids[k]).filter(|e| changed.contains(&e.ty)) else { continue };
                // 分類の5ビットだけを書き換える
                let mask = 31 << CATEGORY_SHIFT;
                let s = &mut scene.instances[k].style;
                *s = *s & !mask | style(&self.skins, &self.veiled, data, e).unwrap_or(0) & mask;
                hit = true;
            }
            if hit {
                scene.dirty.push(range.start as u32..range.end as u32);
            }
        }
        // 隠した部材の奥が見えるように、隠れた部材の判定を初めからやり直させる
        (scene.version, scene.veils) = (scene.version + 1, scene.veils + 1);
        scene.vacated.clear();
        scene.forgotten = scene.version;
    }

    fn flag(&self, id: Id) -> u32 {
        let hovered = if self.hovered == Some(id) { HOVERED } else { 0 };
        self.flags.get(&id).copied().unwrap_or(0) | hovered
    }

    /// 選択中・指している部材の印を付け替える。選択が前と同じなら、指している部材だけを調べる。
    pub fn highlight(&mut self, scene: &mut Scene, selected: &Selection, hovered: Option<Id>) {
        let mut changed = IdSet::default();
        // 選択から外れた部材と、新しく選択した部材だけを changed に集める
        if self.shown != selected.stamp() {
            self.shown = selected.stamp();
            changed.extend(self.flags.keys().filter(|i| !selected.contains(i)));
            changed.extend(selected.iter().filter(|i| !self.flags.contains_key(i)));
            for id in &changed {
                if self.flags.remove(id).is_none() {
                    self.flags.insert(*id, SELECTED);
                }
            }
        }
        if self.hovered != hovered {
            changed.extend(self.hovered.into_iter().chain(hovered));
            self.hovered = hovered;
        }
        if changed.is_empty() {
            return;
        }
        let homes: HashSet<usize> = changed.iter().filter_map(|i| self.home.get(i)).copied().collect();
        for c in homes {
            // 転送の回数を減らすため、まとまりごとに1つの範囲にする
            let (mut lo, mut hi) = (usize::MAX, 0);
            for k in scene.chunk_range(c) {
                if changed.contains(&scene.ids[k]) {
                    let flag = self.flag(scene.ids[k]);
                    let s = &mut scene.instances[k].style;
                    *s = *s & !(SELECTED | HOVERED) | flag;
                    (lo, hi) = (lo.min(k), k + 1);
                }
            }
            if lo < hi {
                scene.dirty.push(lo as u32..hi as u32);
            }
        }
    }

    /// 構造として不自然な箇所を探す
    pub fn check(&self, data: &Data) -> Vec<(Id, String)> {
        self.examine(data, &Boards::new(data))
    }

    /// 点検の本体。boards は、柱や梁の端を支える壁と床を探すための索引。
    fn examine(&self, data: &Data, boards: &Boards) -> Vec<(Id, String)> {
        let joiner = Joiner::prepared(data, &self.plan);
        let mut out: Vec<(Id, String)> = data
            .elements
            .par_iter()
            .filter_map(|(id, e)| {
                let name = &data.types.get(&e.ty)?.name;
                if e.is_line() {
                    return None;
                }
                if !self.net.contains_key(id) {
                    return Some((*id, format!("{name}：長さや面積が0、または他の部材に隠れて形がない")));
                }
                if let Body::Mesh { shape, cuts, .. } = &e.body {
                    let Content::Shape(m) = &data.assets.get(shape)?.content else { return None };
                    let e = (!cuts.is_empty()).then(|| crate::carve::pierced(m, cuts).err()).flatten()?;
                    return Some((*id, format!("{name}：開口をあけられず、切る前の形を表示している（{e}）")));
                }
                let m = joiner.bar(*id)?;
                let near = |p: DVec3, m: &Bar| joiner.touching(p, m, boards);
                // 柱は下端、梁は両端が、ほかの部材に接しているかを調べる
                if m.role == Role::Column && !near(m.a, &m) {
                    return Some((*id, format!("{name}：柱の下に支える部材がない")));
                }
                if matches!(m.role, Role::Girder | Role::Beam | Role::Purlin) && !(near(m.a, &m) && near(m.b, &m)) {
                    return Some((*id, format!("{name}：梁の端に支える部材がない")));
                }
                // 役割と両端の位置が同じ部材（始点と終点は逆でもよい）を探す。番号の大きい方だけを知らせる。
                let twin = joiner.bars(m.a.truncate(), *id, (m.a.z, m.a.z)).any(|o| {
                    o.id < *id && o.role == m.role
                        && (o.a.distance(m.a) < EPS && o.b.distance(m.b) < EPS || o.a.distance(m.b) < EPS && o.b.distance(m.a) < EPS)
                });
                twin.then(|| (*id, format!("{name}：同じ位置に部材が重なっている")))
            })
            .collect();
        out.sort();
        out
    }
}

/// 形か位置の変わった部材が、前にあった範囲（最小と最大の角）。まとまりごとに分けて返す。
/// `Scene::vacate` に渡すと、engine.rs がその範囲だけ、隠れた部材の判定をやり直す。これがないと、消した壁の奥の部材が、しばらく画面に出ない。
fn vacated(scene: &Scene, ids: &IdSet, order: &[(usize, Vec<(Instance, Id)>)]) -> Vec<Vec<(Vec3, Vec3)>> {
    // 形か位置の変わった部材が、前にあった範囲
    let next: IdMap<&Instance> = order.iter().flat_map(|g| &g.1).map(|(i, id)| (*id, i)).collect();
    order
        .iter()
        .filter(|(c, _)| *c < scene.chunks.len())
        .map(|(c, _)| {
            let old = scene.chunk_range(*c).filter(|k| ids.contains(&scene.ids[*k])).map(|k| (&scene.instances[k], scene.ids[k]));
            let moved = old.filter(|(i, id)| next.get(id).is_none_or(|n| (n.center, n.shape, n.half, n.rot) != (i.center, i.shape, i.half, i.rot)));
            moved.map(|(i, _)| (Vec3::from(i.center) - i.world_half(), Vec3::from(i.center) + i.world_half())).collect()
        })
        .collect()
}

/// まとまりごとに、求め直した部材と、影響を受けなかった部材を合わせる。
/// 並べる順（`group_key`）は、engine.rs の `cull` が32個ずつまとめて視野の外かを調べる組に合わせてある。
fn merged(scene: &Scene, ids: &IdSet, order: Vec<(usize, Vec<(Instance, Id)>)>) -> Vec<(usize, Vec<(Instance, Id)>)> {
    order
        .into_par_iter()
        .map(|(c, mut items)| {
            if c < scene.chunks.len() {
                items.extend(scene.chunk_range(c).filter(|k| !ids.contains(&scene.ids[*k])).map(|k| (scene.instances[k], scene.ids[k])));
            }
            items.sort_by_key(|i| group_key(&i.0));
            (c, items)
        })
        .collect()
}

/// 高さを決める点を、同じ高さのまま別の階の基準に付け替える
pub fn shift_level(data: &Data, p: &mut Point, n: i32) -> bool {
    match data.level_above(p.level, n) {
        Some(l) => {
            p.level = l;
            true
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::{Template, create};
    use crate::doc::{Motion, Pose, Doc, Fill, Level, Material, Opening, Section};
    use crate::geometry;

    struct Fixture {
        data: Data,
        next: Id,
    }

    impl Fixture {
        /// 階1（高さ0）と階2（高さ3000）
        fn new() -> Self {
            let mut data = Data::default();
            data.levels.insert(1, Level { name: "1F".into(), z: 0.0 });
            data.levels.insert(2, Level { name: "2F".into(), z: 3000.0 });
            Fixture { data, next: 100 }
        }
        fn ty(&mut self, role: Role, material: Material, section: Section) -> Id {
            self.next += 1;
            self.data.types.insert(self.next, Type { name: "T".into(), role, material, section, ..Default::default() });
            self.next
        }
        fn bar(&mut self, ty: Id, a: [f64; 3], b: [f64; 3]) -> Id {
            self.next += 1;
            let p = |v: [f64; 3]| Point { x: v[0], y: v[1], level: 1, dz: v[2] };
            let align = self.data.types[&ty].role.align();
            self.data.elements.insert(self.next, Element { ty, body: Body::Member { a: p(a), b: p(b), roll: 0.0, align, bulge: 0.0, arch: 0.0 } });
            self.next
        }
        fn wall(&mut self, ty: Id, a: [f64; 2], b: [f64; 2], openings: Vec<Opening>) -> Id {
            self.next += 1;
            let p = |v: [f64; 2], level| Point { x: v[0], y: v[1], level, dz: 0.0 };
            let body = Body::Wall { a: p(a, 1), b: p(b, 1), top: p(a, 2), offset: 0.0, openings, bulge: 0.0, attach: false, lean: 0.0 };
            self.data.elements.insert(self.next, Element { ty, body });
            self.next
        }
        fn solid(&self, id: Id) -> Solid {
            let mut plan = Plan::default();
            for (id, e) in &self.data.elements {
                plan.insert(*id, e, &self.data);
            }
            Joiner::new(&self.data, &plan).solid(id, &self.data.elements[&id]).unwrap()
        }
        /// 立体が占める範囲（mm、丸め済み）
        fn range(&self, id: Id) -> ([i32; 3], [i32; 3]) {
            let s = self.solid(id);
            let m = match &s.params {
                Some((k, p)) => geometry::build(*k, p).pos,
                None => {
                    let h = s.half;
                    (0..8).map(|i| [(i & 1) as f32 * 2.0 - 1.0, (i >> 1 & 1) as f32 * 2.0 - 1.0, (i >> 2) as f32 * 2.0 - 1.0])
                        .map(|c| (Vec3::from(c) * h).into())
                        .collect()
                }
            };
            let pts = m.iter().map(|p| (s.rot * Vec3::from(*p).as_dvec3() + s.center) * 1000.0);
            let (lo, hi) = pts.fold((DVec3::MAX, DVec3::MIN), |(l, h), p| (l.min(p), h.max(p)));
            (lo.round().as_ivec3().into(), hi.round().as_ivec3().into())
        }
    }

    const RC: Material = Material::Concrete;
    const WOOD: Material = Material::Timber;

    #[test]
    fn rc_beam_stops_at_column_faces() {
        let mut f = Fixture::new();
        let c = f.ty(Role::Column, RC, Section::Rect { b: 800.0, h: 600.0 });
        let g = f.ty(Role::Girder, RC, Section::Rect { b: 400.0, h: 700.0 });
        let c1 = f.bar(c, [0.0, 0.0, 0.0], [0.0, 0.0, 3000.0]);
        f.bar(c, [6000.0, 0.0, 0.0], [6000.0, 0.0, 3000.0]);
        let g1 = f.bar(g, [0.0, 0.0, 3000.0], [6000.0, 0.0, 3000.0]);
        assert_eq!(f.range(g1), ([400, -200, 2300], [5600, 200, 3000]));
        assert_eq!(f.range(c1), ([-400, -300, 0], [400, 300, 3000]));
        assert!((f.solid(g1).net.volume - 5.2 * 0.4 * 0.7).abs() < 1e-6);
    }

    #[test]
    fn timber_beam_runs_over_short_posts_and_stops_at_through_posts() {
        let mut f = Fixture::new();
        let c = f.ty(Role::Column, WOOD, Section::Rect { b: 120.0, h: 120.0 });
        let g = f.ty(Role::Girder, WOOD, Section::Rect { b: 120.0, h: 240.0 });
        let sill = f.ty(Role::Sill, WOOD, Section::Rect { b: 120.0, h: 120.0 });
        let short = f.bar(c, [3640.0, 0.0, 0.0], [3640.0, 0.0, 3000.0]);
        f.bar(c, [0.0, 0.0, 0.0], [0.0, 0.0, 6000.0]);
        let upper = f.bar(c, [3640.0, 0.0, 3000.0], [3640.0, 0.0, 6000.0]);
        let g1 = f.bar(g, [0.0, 0.0, 3000.0], [7280.0, 0.0, 3000.0]);
        f.bar(sill, [0.0, 0.0, 0.0], [7280.0, 0.0, 0.0]);
        assert_eq!(f.range(g1).0[0], 60, "通し柱の面で止まる");
        assert_eq!(f.range(short), ([3580, -60, 0], [3700, 60, 2760]), "管柱は梁の下端まで");
        assert_eq!(f.range(upper).0[2], 3000, "上階の管柱は梁の上端から");
    }

    #[test]
    fn beams_meet_without_gap_or_overlap_at_corner_and_tee() {
        let mut f = Fixture::new();
        let g = f.ty(Role::Sill, WOOD, Section::Rect { b: 120.0, h: 120.0 });
        let x = f.bar(g, [0.0, 0.0, 0.0], [5000.0, 0.0, 0.0]);
        let y = f.bar(g, [0.0, 0.0, 0.0], [0.0, 4000.0, 0.0]);
        let tee = f.bar(g, [2000.0, 0.0, 0.0], [2000.0, 4000.0, 0.0]);
        assert_eq!(f.range(x).0[0], -60, "先に置いた方が角まで伸びる");
        assert_eq!(f.range(y).0[1], 60, "もう一方は側面で止まる");
        assert_eq!(f.range(tee).0[1], 60);
        // 十字の交点では、一方の組だけが通る
        let mut f = Fixture::new();
        let g = f.ty(Role::Girder, WOOD, Section::Rect { b: 120.0, h: 120.0 });
        let e = f.bar(g, [0.0, 0.0, 0.0], [5000.0, 0.0, 0.0]);
        let w = f.bar(g, [-5000.0, 0.0, 0.0], [0.0, 0.0, 0.0]);
        let n = f.bar(g, [0.0, 0.0, 0.0], [0.0, 4000.0, 0.0]);
        let s = f.bar(g, [0.0, -4000.0, 0.0], [0.0, 0.0, 0.0]);
        assert_eq!((f.range(e).0[0], f.range(w).1[0]), (0, 0));
        assert_eq!((f.range(n).0[1], f.range(s).1[1]), (60, -60));
    }

    #[test]
    fn walls_are_mitred_and_stop_at_columns_and_beams() {
        let mut f = Fixture::new();
        let w = f.ty(Role::Wall, RC, Section::Plate { t: 200.0 });
        let a = f.wall(w, [0.0, 0.0], [5000.0, 0.0], vec![Opening { at: 1000.0, sill: 0.0, w: 900.0, h: 2100.0, fill: Fill::Open, flip: 0 }]);
        let b = f.wall(w, [0.0, 0.0], [0.0, 4000.0], vec![]);
        assert_eq!(f.range(a), ([-100, -100, 0], [5000, 100, 3000]));
        assert_eq!(f.range(b), ([-100, -100, 0], [100, 4000, 3000]));
        // 留めなので、2枚の体積の合計は角の正方形をちょうど1回だけ数えた値になる
        let mesh = |id| {
            let (k, p) = f.solid(id).params.unwrap();
            geometry::build(k, &p).volume()
        };
        let door = 0.9 * 2.1 * 0.2;
        assert!((mesh(a) + mesh(b) + door - (5.0 + 4.0) * 0.2 * 3.0).abs() < 1e-3);
        // 開口の側面は、角が留めの壁でも壁に直角
        let (k, p) = f.solid(a).params.unwrap();
        let m = geometry::build(k, &p);
        let shift = f.solid(a).center.x as f32;
        for x in [1.0, 1.9] {
            let jamb = m.pos.iter().filter(|q| (q[0] + shift - x).abs() < 0.02).map(|q| q[0] + shift).collect::<Vec<_>>();
            assert!(jamb.len() >= 4 && jamb.iter().all(|v| (v - x).abs() < 1e-4), "開口の側面が斜め: {jamb:?}");
        }
        let c = f.ty(Role::Column, RC, Section::Rect { b: 600.0, h: 600.0 });
        f.bar(c, [5000.0, 0.0, 0.0], [5000.0, 0.0, 3000.0]);
        let g = f.ty(Role::Girder, RC, Section::Rect { b: 400.0, h: 700.0 });
        f.bar(g, [0.0, 0.0, 3000.0], [5000.0, 0.0, 3000.0]);
        assert_eq!(f.range(a).1, [4700, 100, 2300]);
    }

    #[test]
    fn sloped_members_and_roofs_share_the_same_plane() {
        let mut f = Fixture::new();
        // 4寸勾配の垂木（下端基準）と、その上に載る野地板
        let r = f.ty(Role::Rafter, WOOD, Section::Rect { b: 45.0, h: 60.0 });
        let rafter = f.bar(r, [0.0, 0.0, 0.0], [0.0, 3000.0, 1200.0]);
        let (lo, hi) = f.range(rafter);
        let v = 60.0 * (1.0f64 + 0.16).sqrt();
        assert_eq!((lo[1], hi[1], lo[2]), (0, 3000, 0), "両端は鉛直に切る");
        assert!((hi[2] as f64 - 1200.0 - v).abs() < 2.0);
        let p = f.ty(Role::Roof, Material::Panel, Section::Plate { t: 12.0 });
        f.data.elements.insert(1, Element { ty: p, body: Body::Slab {
            at: Point { x: 0.0, y: 0.0, level: 1, dz: 0.0 },
            outline: vec![[-500.0, 0.0], [500.0, 0.0], [500.0, 3000.0], [-500.0, 3000.0]],
            holes: vec![], slope: [0.0, 0.4],
        }});
        assert_eq!(f.range(1).1[2], 1200);
    }

    #[test]
    fn curved_members_follow_the_arc_and_stop_at_columns() {
        let mut f = Fixture::new();
        let c = f.ty(Role::Column, RC, Section::Rect { b: 600.0, h: 600.0 });
        let g = f.ty(Role::Girder, RC, Section::Rect { b: 400.0, h: 700.0 });
        f.bar(c, [0.0, 0.0, 0.0], [0.0, 0.0, 3000.0]);
        f.bar(c, [10_000.0, 0.0, 0.0], [10_000.0, 0.0, 3000.0]);
        let beam = f.bar(g, [0.0, 0.0, 3000.0], [10_000.0, 0.0, 3000.0]);
        let Body::Member { bulge, .. } = &mut f.data.elements.get_mut(&beam).unwrap().body else { unreachable!() };
        *bulge = 1.0; // 半円
        let (lo, hi) = f.range(beam);
        assert_eq!((lo[1], lo[2], hi[2]), (-5200, 2300, 3000), "外側の縁は半径5.2m、上端は階の高さ");
        assert!((hi[1] + 300).abs() < 40, "柱の面で止まる: {}", hi[1]);
        assert!((f.solid(beam).net.length - (std::f64::consts::PI * 5.0 - 0.6)).abs() < 0.02);

        // 途中に当たる小梁は、曲線の梁の側面で止まる
        let small = f.bar(g, [5000.0, 0.0, 3000.0], [5000.0, -5000.0, 3000.0]);
        assert_eq!(f.range(small).0[1], -4800);

        // 円弧の壁も、下にある梁の下端まで
        let w = f.ty(Role::Wall, RC, Section::Plate { t: 200.0 });
        let wall = f.wall(w, [0.0, 0.0], [10_000.0, 0.0], vec![]);
        let Body::Wall { bulge, .. } = &mut f.data.elements.get_mut(&wall).unwrap().body else { unreachable!() };
        *bulge = 1.0;
        let (lo, hi) = f.range(wall);
        assert_eq!((lo[1], lo[2], hi[2]), (-5100, 0, 2300));
    }

    #[test]
    fn arches_rise_by_the_given_ratio() {
        let mut f = Fixture::new();
        let g = f.ty(Role::Brace, WOOD, Section::Rect { b: 120.0, h: 200.0 });
        let id = f.bar(g, [0.0, 0.0, 0.0], [8000.0, 0.0, 0.0]);
        let Body::Member { arch, .. } = &mut f.data.elements.get_mut(&id).unwrap().body else { unreachable!() };
        *arch = 0.5; // 矢高 = 0.5 × スパンの半分 = 2000
        let (lo, hi) = f.range(id);
        assert_eq!((hi[2], lo[1], hi[1]), (2100, -60, 60));
        // 板（ヴォールト）も同じ曲線になり、下面が基準になる
        let t = f.ty(Role::Roof, RC, Section::Plate { t: 150.0 });
        let p = |x| Point { x, y: 0.0, level: 1, dz: 0.0 };
        f.data.elements.insert(1, Element { ty: t, body: Body::Shell { a: p(0.0), b: p(8000.0), width: 6000.0, arch: 0.5 } });
        let (lo, hi) = f.range(1);
        assert_eq!((hi[2], lo[1], hi[1]), (2150, -3000, 3000));
    }

    /// 平面の線は索引で見つかり、立体と3Dの表示には影響しない
    #[test]
    fn plan_lines_are_found_but_make_no_solid() {
        let mut f = Fixture::new();
        let w = f.ty(Role::Column, WOOD, Section::Rect { b: 120.0, h: 120.0 });
        let t = f.ty(Role::Line, WOOD, Section::Rect { b: 0.0, h: 0.0 });
        f.bar(w, [0.0, 0.0, 0.0], [0.0, 0.0, 3000.0]);
        let (mut model, mut scene) = (Model::default(), Scene::default());
        model.rebuild(&f.data, &mut scene);
        let before = scene.version;
        let p = |x, y| Point { x, y, level: 1, dz: 0.0 };
        let line = |a, b| Element { ty: t, body: Body::Line { a, b, bulge: 0.0, style: 0, width: 0.25 } };
        for (id, e) in [(900, line(p(0.0, 0.0), p(4000.0, 0.0))), (901, line(p(2500.0, -900.0), p(2500.0, 900.0)))] {
            f.data.elements.insert(id, e.clone());
            model.update(&f.data, &mut scene, &[Change { id, before: None, after: Some(Item::Element(e)) }]);
        }
        assert_eq!((scene.version, model.net.len()), (before, 1), "線を描いただけでは、3Dやレンダリングを作り直さない");
        assert!(model.near(DVec2::new(3500.0, 0.0), 50.0).unwrap().contains(&900));
        assert!(model.check(&f.data).iter().all(|c| c.0 < 900), "線は点検の対象にしない");
        // もう1本の線までトリムする
        let border = f.data.elements[&901].path().unwrap();
        let cut = crate::edit::trim(&f.data, 900, DVec2::new(500.0, 0.0), &border).unwrap();
        assert_eq!(cut.path().unwrap().b, DVec2::new(2500.0, 0.0));
        // 短い線を延ばす
        f.data.elements.insert(900, line(p(0.0, 0.0), p(1000.0, 0.0)));
        assert_eq!(crate::edit::trim(&f.data, 900, DVec2::new(500.0, 0.0), &border).unwrap().path().unwrap().len(), 2500.0);
    }

    /// 符号ごとに隠し、編集した後も隠れたままで、出せば元と同じになる
    #[test]
    fn hidden_types_stay_hidden_through_edits() {
        let mut f = Fixture::new();
        let (a, b) = (f.ty(Role::Column, WOOD, Section::Rect { b: 120.0, h: 120.0 }), f.ty(Role::Column, WOOD, Section::Rect { b: 90.0, h: 90.0 }));
        let one = f.bar(a, [0.0, 0.0, 0.0], [0.0, 0.0, 3000.0]);
        let two = f.bar(b, [1000.0, 0.0, 0.0], [1000.0, 0.0, 3000.0]);
        let (mut model, mut scene) = (Model::default(), Scene::default());
        model.rebuild(&f.data, &mut scene);
        let styles = |s: &Scene| { let mut v: Vec<_> = (0..s.chunks.len()).flat_map(|c| s.chunk_range(c)).map(|k| (s.ids[k], s.instances[k].category())).collect(); v.sort(); v };
        let first = styles(&scene);
        model.veil(&f.data, &mut scene, HashSet::from([b]));
        assert_eq!(styles(&scene), [(one, Role::Column as u32), (two, VEILED)]);
        let before = f.data.elements[&two].clone();
        f.data.elements.get_mut(&two).unwrap().map_xy(|p| p + DVec2::X * 500.0);
        let after = f.data.elements[&two].clone();
        model.update(&f.data, &mut scene, &[Change { id: two, before: Some(Item::Element(before)), after: Some(Item::Element(after)) }]);
        assert_eq!(styles(&scene)[1], (two, VEILED));
        model.veil(&f.data, &mut scene, HashSet::new());
        assert_eq!(styles(&scene), first);
    }

    /// 時刻に合わせて動かした位置、編集した後の位置、作り直したときの位置が一致し、元の時刻に戻すと元の位置に戻る
    #[test]
    fn motions_move_members_and_survive_edits() {
        let mut f = Fixture::new();
        let c = f.ty(Role::Column, WOOD, Section::Rect { b: 120.0, h: 120.0 });
        let ids: Vec<Id> = (0..40).map(|i| f.bar(c, [i as f64 * 3000.0, 0.0, 0.0], [i as f64 * 3000.0, 0.0, 3000.0])).collect();
        let still = |t: f64, z: f64| Pose { at: t, shift: [0.0, 0.0, z] };
        f.data.motions.insert(9001, Motion { name: "昇降".into(), members: ids[..20].to_vec(), poses: vec![still(1.0, 0.0), still(3.0, -8000.0), still(5.0, -8000.0)] });
        f.data.motions.insert(9002, Motion { name: "横".into(), members: ids[20..30].to_vec(), poses: vec![still(0.0, 0.0), Pose { at: 4.0, shift: [2000.0, 0.0, 0.0] }] });
        let (mut model, mut scene) = (Model::default(), Scene::default());
        model.rebuild(&f.data, &mut scene);
        let places = |s: &Scene| {
            s.check();
            let mut v: Vec<_> = (0..s.chunks.len()).flat_map(|c| s.chunk_range(c)).map(|k| (s.ids[k], s.instances[k].center.map(f32::to_bits), s.instances[k].style)).collect();
            v.sort();
            v
        };
        let z = |s: &Scene, id: Id| (0..s.chunks.len()).flat_map(|c| s.chunk_range(c)).find(|k| s.ids[*k] == id).map(|k| s.instances[k].center[2]).unwrap();
        let (first, edits, state) = (places(&scene), scene.edits(), scene.state());
        model.advance(&f.data, &mut scene, 2.0);
        assert!((z(&scene, ids[0]) - (1.5 - 4.0)).abs() < 1e-4, "半分の時刻では、半分の距離だけ動く");
        assert_eq!(z(&scene, ids[35]), 1.5, "動きのない部材は動かない");
        assert_eq!(scene.edits(), edits, "動かしただけでは、建物の内容は変わらない");
        // 動かしたまま、動く部材を消し、動かない部材を動きに加える
        let mut change = |f: &mut Fixture, scene: &mut Scene, id: Id, after: Option<Item>| {
            let before = f.data.motions.get(&id).cloned().map(Item::Motion).or_else(|| f.data.elements.get(&id).cloned().map(Item::Element));
            match &after {
                Some(Item::Motion(m)) => drop(f.data.motions.insert(id, m.clone())),
                Some(Item::Element(e)) => drop(f.data.elements.insert(id, e.clone())),
                _ => drop((f.data.elements.remove(&id), f.data.motions.remove(&id))),
            }
            model.update(&f.data, scene, &[Change { id, before, after }]);
            let (mut fresh, mut whole) = (Model::default(), Scene::default());
            fresh.rebuild(&f.data, &mut whole);
            fresh.advance(&f.data, &mut whole, 2.0);
            assert_eq!(places(scene), places(&whole));
        };
        let gone = f.data.elements[&ids[3]].clone();
        change(&mut f, &mut scene, ids[3], None);
        change(&mut f, &mut scene, ids[3], Some(Item::Element(gone)));
        let old = f.data.motions[&9001].clone();
        let mut more = old.clone();
        more.members.push(ids[35]);
        change(&mut f, &mut scene, 9001, Some(Item::Motion(more)));
        assert!((z(&scene, ids[35]) - (1.5 - 4.0)).abs() < 1e-4);
        change(&mut f, &mut scene, 9001, None);
        assert_eq!(z(&scene, ids[0]), 1.5, "動きを消すと、元の位置に戻る");
        change(&mut f, &mut scene, 9001, Some(Item::Motion(old)));
        model.advance(&f.data, &mut scene, 0.0);
        assert_eq!(places(&scene), first);
        assert_eq!(scene.moment, state.1);
    }

    #[test]
    fn incremental_update_equals_full_rebuild() {
        let mut f = Fixture::new();
        let c = f.ty(Role::Column, WOOD, Section::Rect { b: 120.0, h: 120.0 });
        let g = f.ty(Role::Girder, WOOD, Section::Rect { b: 120.0, h: 240.0 });
        let mut ids = vec![];
        for i in 0..8 {
            for j in 0..8 {
                let (x, y) = (i as f64 * 1820.0, j as f64 * 1820.0);
                ids.push(f.bar(c, [x, y, 0.0], [x, y, 3000.0]));
                ids.push(f.bar(g, [x, y, 3000.0], [x + 1820.0, y, 3000.0]));
            }
        }
        let (mut model, mut scene) = (Model::default(), Scene::default());
        model.rebuild(&f.data, &mut scene);
        for step in 0..60usize {
            let id = ids[step * 31 % ids.len()];
            let before = f.data.elements.get(&id).cloned();
            let after = if step % 3 == 0 { None } else {
                before.clone().map(|mut e| { e.map_xy(|p| p + DVec2::new(910.0, 0.0)); e })
            };
            match &after {
                Some(e) => drop(f.data.elements.insert(id, e.clone())),
                None => drop(f.data.elements.remove(&id)),
            }
            let change = Change { id, before: before.map(Item::Element), after: after.map(Item::Element) };
            model.update(&f.data, &mut scene, &[change]);
        }
        scene.check();
        let (mut full, mut expect) = (Model::default(), Scene::default());
        full.rebuild(&f.data, &mut expect);
        let list = |s: &Scene| {
            let mut v: Vec<_> = (0..s.chunks.len()).flat_map(|c| s.chunk_range(c)).map(|k| {
                let i = &s.instances[k];
                (s.ids[k], i.center.map(f32::to_bits), i.half.map(f32::to_bits))
            }).collect();
            v.sort();
            v
        };
        assert_eq!(list(&scene), list(&expect));
        assert_eq!(list(&scene).len(), f.data.elements.len());
    }

    /// 6m×4m の切妻屋根（棟は y = 2000、勾配 0.5、桁の高さ 3000）
    fn gable(f: &mut Fixture) -> [Id; 2] {
        let board = f.ty(Role::Roof, Material::Panel, Section::Plate { t: 12.0 });
        let v = 12.0 * 1.25f64.sqrt();
        [(-500.0, 2000.0, 0.5), (4500.0, 2000.0, -0.5)].map(|(eave, ridge, g)| {
            f.next += 1;
            // 下面が、桁の芯でちょうど 3000 になる高さ
            let at = Point { x: 0.0, y: if g > 0.0 { 0.0 } else { 4000.0 }, level: 2, dz: v };
            let outline = vec![[-500.0, eave], [6500.0, eave], [6500.0, ridge], [-500.0, ridge]];
            f.data.elements.insert(f.next, Element { ty: board, body: Body::Slab { at, outline, holes: vec![], slope: [0.0, g] } });
            f.next
        })
    }

    fn attach_all(f: &mut Fixture) {
        for e in f.data.elements.values_mut() {
            if let Body::Wall { attach, .. } = &mut e.body {
                *attach = true;
            }
        }
    }

    #[test]
    fn walls_follow_the_underside_of_the_roof() {
        let mut f = Fixture::new();
        let w = f.ty(Role::Wall, RC, Section::Plate { t: 200.0 });
        gable(&mut f);
        let door = Opening { at: 1000.0, sill: 0.0, w: 900.0, h: 2000.0, fill: Fill::Open, flip: 0 };
        let end = f.wall(w, [0.0, 0.0], [0.0, 4000.0], vec![door]);
        let side = f.wall(w, [0.0, 0.0], [6000.0, 0.0], vec![]);
        let mid = f.wall(w, [3000.0, 0.0], [3000.0, 4000.0], vec![]);
        // 屋根の外まで続く壁は、屋根のない部分だけ階の高さのまま
        let long = f.wall(w, [4000.0, 1000.0], [8000.0, 1000.0], vec![]);
        let flat = f.solid(long).net.area;
        attach_all(&mut f);
        // 妻壁：高さ3m＋棟までの三角形（底辺4m、高さ1m）－ドア
        let s = f.solid(end);
        assert!((s.net.area - (12.0 + 2.0 - 1.8)).abs() < 1e-6, "{}", s.net.area);
        let (kind, p) = s.params.as_ref().unwrap();
        let m = geometry::build(*kind, p);
        assert!((m.volume() as f64 / s.net.volume - 1.0).abs() < 2e-3, "{} {}", m.volume(), s.net.volume);
        let (_, hi) = m.bounds();
        assert!((hi.z * 2.0 - 4.0).abs() < 1e-3, "頂点は棟の下面");
        // 閉じた立体になっていること
        let mut edges = HashMap::<(u32, u32), i32>::new();
        for t in m.idx.chunks_exact(3) {
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                *edges.entry((a.min(b), a.max(b))).or_default() += if a < b { 1 } else { -1 };
            }
        }
        assert!(edges.values().all(|v| *v == 0));
        // 桁側の壁は、外の面が内の面より 200mm×0.5 だけ低い
        let (_, hi) = f.range(side);
        assert_eq!(hi[2], 3050);
        assert!((f.solid(mid).net.area - 13.8 * 14.0 / 14.0).abs() < 0.5);
        let grown = f.solid(long).net.area - flat;
        assert!((grown - 2.5 * 0.5).abs() < 0.01, "{grown}");
    }

    #[test]
    fn walls_are_updated_when_the_roof_changes() {
        let mut f = Fixture::new();
        let w = f.ty(Role::Wall, RC, Section::Plate { t: 200.0 });
        let roof = gable(&mut f);
        let end = f.wall(w, [0.0, 0.0], [0.0, 4000.0], vec![]);
        attach_all(&mut f);
        let (mut model, mut scene) = (Model::default(), Scene::default());
        model.rebuild(&f.data, &mut scene);
        let area = |m: &Model| (m.net[&end].area * 1000.0).round() / 1000.0;
        assert_eq!(area(&model), 14.0);
        let mut edit = |after: Option<Element>, model: &mut Model| {
            let before = f.data.elements.remove(&roof[1]);
            if let Some(e) = &after {
                f.data.elements.insert(roof[1], e.clone());
            }
            let c = Change { id: roof[1], before: before.clone().map(Item::Element), after: after.map(Item::Element) };
            model.update(&f.data, &mut scene, &[c]);
            before
        };
        // 片方の屋根を消すと、その側は階の高さに戻り、元に戻すと再び合う
        let old = edit(None, &mut model);
        assert_eq!(area(&model), 13.0);
        edit(old.clone(), &mut model);
        assert_eq!(area(&model), 14.0);
        let mut up = old.unwrap();
        up.points_mut()[0].dz += 200.0;
        edit(Some(up), &mut model);
        assert_eq!(area(&model), 14.4);
    }

    #[test]
    fn layers_fill_the_whole_thickness() {
        let mut f = Fixture::new();
        let w = f.ty(Role::Wall, Material::Panel, Section::Plate { t: 160.5 });
        f.data.types.get_mut(&w).unwrap().layers = crate::layers::set(0);
        let window = Opening { at: 1000.0, sill: 900.0, w: 1600.0, h: 1200.0, fill: Fill::Window, flip: 0 };
        let a = f.wall(w, [0.0, 0.0], [5000.0, 0.0], vec![window]);
        f.wall(w, [5000.0, 0.0], [5000.0, 4000.0], vec![]);
        let (mut model, mut scene) = (Model::default(), Scene::default());
        model.rebuild(&f.data, &mut scene);
        let list = model.layers(&f.data, a);
        assert_eq!(list.len(), 5);
        let volume = |s: &Solid| s.params.as_ref().map_or(8.0 * s.half.element_product() as f64, |(k, p)| geometry::build(*k, p).volume() as f64);
        let sum: f64 = list.iter().map(|l| volume(&l.1)).sum();
        assert!((sum / model.net[&a].volume - 1.0).abs() < 0.01, "{sum} {}", model.net[&a].volume);
        // 1層目は進行方向の右（y が負の側）
        assert!((list[0].1.center.y + (160.5 / 2.0 - 8.0) / 1000.0).abs() < 1e-6);
    }

    #[test]
    fn type_and_level_changes_equal_full_rebuild() {
        use crate::build::{Template, create};
        use crate::doc::Doc;
        let list = |s: &Scene, m: &Model| {
            let mut v: Vec<_> = (0..s.chunks.len()).flat_map(|c| s.chunk_range(c)).map(|k| {
                let i = &s.instances[k];
                (s.ids[k], i.center.map(f32::to_bits), i.half.map(f32::to_bits), i.rot.map(f32::to_bits), i.style, (!i.is_box()).then(|| m.shape(i.shape).params.clone()).map(|p| p.iter().map(|v| v.to_bits()).collect::<Vec<_>>()))
            }).collect();
            v.sort();
            v
        };
        for (n, t) in [Template::House, Template::Home, Template::Concrete, Template::Twisted].into_iter().enumerate() {
            let mut d = Doc::open(&crate::doc::tests::temp(&format!("derive-types-{n}"))).unwrap();
            create(&mut d, t);
            let (mut model, mut scene) = (Model::default(), Scene::default());
            model.rebuild(&d.data, &mut scene);
            let types: Vec<Id> = { let used: HashSet<Id> = d.data.elements.values().map(|e| e.ty).collect(); d.data.types.keys().filter(|i| used.contains(i)).copied().collect() };
            let levels: Vec<Id> = d.data.sorted_levels().iter().map(|l| l.0).collect();
            for step in 0..types.len() * 3 + levels.len() * 2 {
                let mut items = vec![];
                if step < types.len() * 3 {
                    // 仕上げ、断面の順に変える
                    let id = types[step / 3];
                    let mut t = d.data.types[&id].clone();
                    if step % 3 == 0 {
                        t.finish = (t.finish + 3) % 12;
                    } else {
                        let k = if step % 3 == 1 { 1.5 } else { 0.7 };
                        match &mut t.section {
                            Section::Rect { b, h } => (*b, *h) = (*b * k, *h * k),
                            Section::Plate { t } => *t *= k,
                            Section::Round { d, .. } | Section::Gutter { d, .. } => *d *= k,
                            Section::H { h, b, .. } | Section::Tube { b, h, .. } | Section::Angle { h, b, .. } | Section::Channel { h, b, .. } | Section::Lip { h, b, .. } | Section::Tee { h, b, .. } => (*b, *h) = (*b * k, *h * k),
                            Section::Block { w, .. } => *w *= k,
                        }
                    }
                    items.push((id, Some(Item::Type(t))));
                } else {
                    // ある階から上を上げる。2回に1回は、同時に部材も1つ動かす。
                    let from = (step - types.len() * 3) % levels.len();
                    for l in &levels[from..] {
                        let mut v = d.data.levels[l].clone();
                        v.z += 150.0;
                        items.push((*l, Some(Item::Level(v))));
                    }
                    if step % 2 == 0 {
                        let id = *d.data.elements.keys().min().unwrap();
                        let mut e = d.data.elements[&id].clone();
                        e.map_xy(|p| p + 300.0);
                        items.push((id, Some(Item::Element(e))));
                    }
                }
                let changes = d.commit("変更", items);
                model.update(&d.data, &mut scene, &changes);
                scene.check();
                let (mut full, mut expect) = (Model::default(), Scene::default());
                full.rebuild(&d.data, &mut expect);
                assert!(list(&scene, &model) == list(&expect, &full), "{t:?} の {step} 回目の変更で違いが出た");
            }
            // まとめて元に戻しても一致する
            while let Ok(c) = d.travel(false) {
                if c.is_empty() || d.data.elements.is_empty() { break; }
                model.update(&d.data, &mut scene, &c);
            }
        }
    }

    /// 壁と床を階層で探しても、全部を調べたときと同じ点検の結果になる
    #[test]
    fn supports_are_found_like_a_full_search() {
        let mut total = 0;
        for (n, template) in [Template::Concrete, Template::Villa, Template::Office, Template::HighRise].into_iter().enumerate() {
            let path = std::env::temp_dir().join(format!("light-bim-check-{n}-{}.lbim", std::process::id()));
            let _ = std::fs::remove_file(&path);
            let mut d = Doc::open(&path).unwrap();
            create(&mut d, template);
            // 柱と梁の一部を消して、支えのない部材を作る
            let gone = d.data.elements.iter().filter(|(id, e)| *id % 3 == 0 && matches!(e.body, Body::Member { .. })).map(|e| (*e.0, None)).collect();
            d.commit("消す", gone);
            let mut m = Model::default();
            m.rebuild(&d.data, &mut Scene::default());
            let found = m.check(&d.data);
            total += found.len();
            assert_eq!(found, m.examine(&d.data, &Boards::all(&d.data)), "{template:?}");
            drop(d);
            let _ = std::fs::remove_file(&path);
        }
        assert!(total > 15, "支えのない部材が少なすぎて、確かめられない: {total}");
    }

    /// 番号を付け直すと、使っている形状だけが残り、立体は変わらない
    /// 別のスレッドの計算に渡した写しは、その後で編集しても変わらない
    #[test]
    fn shared_model_keeps_the_state_before_editing() {
        let mut d = Doc::open(&crate::doc::tests::temp("share")).unwrap();
        crate::build::create(&mut d, crate::build::Template::House);
        let (mut m, mut s) = (Model::default(), Scene::default());
        m.rebuild(&d.data, &mut s);
        let (data, old) = (d.data.clone(), m.share());
        let ids: Vec<Id> = data.elements.keys().copied().collect();
        let volume = |m: &Model, data: &Data| m.solids(data, &ids).iter().map(|s| s.1.net.volume).sum::<f64>();
        let (count, net, was) = (old.shape_count(), old.net.len(), volume(&old, &data));
        let gone = ids.iter().take(ids.len() / 2).map(|i| (*i, None)).collect();
        let changes = d.commit("消す", gone);
        m.update(&d.data, &mut s, &changes);
        m.renumber(&d.data, &mut s);
        assert!(m.net.len() < net);
        assert_eq!((old.shape_count(), old.net.len(), volume(&old, &data)), (count, net, was));
    }

    #[test]
    fn renumbering_drops_unused_shapes() {
        let path = std::env::temp_dir().join(format!("light-bim-renumber-{}.lbim", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut d = Doc::open(&path).unwrap();
        create(&mut d, Template::Tower);
        let (mut m, mut scene) = (Model::default(), Scene::default());
        m.rebuild(&d.data, &mut scene);
        let start = m.shape_count();
        let ty = *d.data.types.iter().find(|t| t.1.role == Role::Column && matches!(t.1.section, Section::Tube { .. })).unwrap().0;
        for i in 0..30 {
            let t = Type { section: Section::Tube { b: 500.0 + i as f64, h: 500.0, t: 22.0 }, ..d.data.types[&ty].clone() };
            let changes = d.commit("断面", vec![(ty, Some(Item::Type(t)))]);
            m.update(&d.data, &mut scene, &changes);
        }
        let look = |m: &Model, s: &Scene| {
            let mut v: Vec<String> = s.instances.iter().zip(&s.ids).filter(|(i, _)| i.half != [0.0; 3]).map(|(i, id)| format!("{id} {:?} {:?} {:?}", i.center, i.half, (!i.is_box()).then(|| m.shape(i.shape).params.clone()))).collect();
            v.sort();
            v
        };
        let (many, before) = (m.shape_count(), look(&m, &scene));
        assert!(many > start + 25);
        m.renumber(&d.data, &mut scene);
        assert!(m.shape_count() <= start + 1, "{} → {many} → {}", start, m.shape_count());
        assert_eq!(look(&m, &scene), before);
        drop(d);
        let _ = std::fs::remove_file(&path);
    }

    /// 隣の部材を高さで絞っても、絞らずに全階を調べたときと同じ立体になる
    #[test]
    fn narrowing_by_height_does_not_change_solids() {
        for (n, template) in [Template::Villa, Template::Office, Template::Spiral, Template::Library].into_iter().enumerate() {
            let path = std::env::temp_dir().join(format!("light-bim-narrow-{n}-{}.lbim", std::process::id()));
            let _ = std::fs::remove_file(&path);
            let mut d = Doc::open(&path).unwrap();
            create(&mut d, template);
            let mut m = Model::default();
            m.rebuild(&d.data, &mut Scene::default());
            let (narrow, single) = (m.joiner(&d.data), Joiner::new(&d.data, &m.plan));
            let mut all = m.joiner(&d.data);
            let r = all.ready.as_mut().unwrap();
            r.rows.iter_mut().for_each(|r| (r.lo, r.hi) = (f32::MIN, f32::MAX));
            r.cells.values_mut().for_each(|c| c.tall = f32::INFINITY);
            for (id, e) in &d.data.elements {
                let show = |j: &Joiner| format!("{:?}", j.solid(*id, e));
                let want = show(&all);
                assert_eq!(show(&narrow), want, "{template:?} {id}");
                assert_eq!(show(&single), want, "{template:?} {id}");
            }
            drop(d);
            let _ = std::fs::remove_file(&path);
        }
    }

    #[test]
    fn near_finds_every_snap_point_and_axis() {
        use crate::build::{Template, create};
        use crate::doc::Doc;
        let mut x = 88172645463325252u64;
        let mut rand = || { x ^= x << 13; x ^= x >> 7; x ^= x << 17; (x % 10_000) as f64 / 10_000.0 };
        for (n, t) in [Template::Home, Template::Twisted].into_iter().enumerate() {
            let mut d = Doc::open(&crate::doc::tests::temp(&format!("derive-near-{n}"))).unwrap();
            create(&mut d, t);
            let (mut model, mut scene) = (Model::default(), Scene::default());
            model.rebuild(&d.data, &mut scene);
            let ids: Vec<Id> = { let mut v: Vec<Id> = d.data.elements.keys().copied().collect(); v.sort(); v };
            for step in 0..300 {
                if step % 3 == 0 {
                    // 編集しながらでも、索引がずれないこと
                    let id = ids[(rand() * ids.len() as f64) as usize];
                    let after = d.data.elements.get(&id).cloned().filter(|_| rand() > 0.2).map(|mut e| { let v = DVec2::new(rand(), rand()) * 4000.0; e.map_xy(|p| p + v); Item::Element(e) });
                    let c = d.commit("動かす", vec![(id, after)]);
                    model.update(&d.data, &mut scene, &c);
                }
                let (p, r) = (DVec2::new(rand() * 60_000.0 - 10_000.0, rand() * 60_000.0 - 10_000.0), 50.0 + rand() * 900.0);
                let found: HashSet<Id> = model.near(p, r).unwrap().into_iter().collect();
                for (id, e) in &d.data.elements {
                    let mut points = vec![];
                    let mut line = f64::MAX;
                    match &e.body {
                        Body::Slab { outline, slope: [0.0, 0.0], .. } => points.extend(outline.iter().map(|p| DVec2::from(*p))),
                        Body::Member { a, b, .. } | Body::Wall { a, b, .. } | Body::Curtain { a, b, .. } => {
                            let path = e.path().unwrap();
                            points.extend([a.xy(), b.xy()]);
                            points.push(if path.theta == 0.0 { (a.xy() + b.xy()) / 2.0 } else { path.point(path.len() / 2.0) });
                            points.extend(path.center());
                            line = path.nearest(p).0;
                        }
                        Body::Stair { a, b, .. } | Body::Shell { a, b, .. } => points.extend([a.xy(), b.xy(), (a.xy() + b.xy()) / 2.0]),
                        _ => {}
                    }
                    if line <= r || points.iter().any(|q| q.distance(p) <= r) {
                        assert!(found.contains(id), "{t:?}：{id} が見つからない {e:?}");
                    }
                }
            }
        }
    }

    impl Fixture {
        /// 傾いた壁。1階の床から2階の床まで。
        fn leaning(&mut self, ty: Id, a: [f64; 2], b: [f64; 2], lean: f64, openings: Vec<Opening>) -> Id {
            let id = self.wall(ty, a, b, openings);
            let Body::Wall { lean: l, .. } = &mut self.data.elements.get_mut(&id).unwrap().body else { unreachable!() };
            *l = lean;
            id
        }
        /// 壁を、幾何カーネルの立体にする
        fn kernel(&self, id: Id) -> bim_kernel::Body {
            let s = self.solid(id);
            let b = crate::carve::solid(&s, DVec3::ZERO).unwrap_or_else(|e| panic!("{id}: {e}"));
            assert!((b.volume() / s.net.volume - 1.0).abs() < 1e-4, "数量と形の体積が違う: {} {}", s.net.volume, b.volume());
            b
        }
    }

    #[test]
    fn leaning_walls_have_expected_size() {
        let mut f = Fixture::new();
        let w = f.ty(Role::Wall, Material::Concrete, Section::Plate { t: 200.0 });
        let window = Opening { at: 2000.0, sill: 900.0, w: 1600.0, h: 1200.0, fill: Fill::Open, flip: 0 };
        let id = f.leaning(w, [1000.0, 2000.0], [7000.0, 2000.0], 20.0, vec![window]);
        let (tan, cos) = (20f64.to_radians().tan(), 20f64.to_radians().cos());
        let net = f.solid(id).net;
        // 厚さは壁に直角に測る。面積は壁の面に沿って測る。
        assert!((net.area - (6.0 * 3.0 - 1.6 * 1.2) / cos).abs() < 1e-9);
        assert!((net.volume - net.area * 0.2).abs() < 1e-9);
        let (lo, hi) = f.kernel(id).bounds().unwrap();
        let wide = 0.1 / cos;
        for (got, want) in lo.into_iter().chain(hi).zip([1.0, 2.0 - wide, 0.0, 7.0, 2.0 + wide + 3.0 * tan, 3.0]) {
            assert!((got - want).abs() < 2e-5, "{lo:?} {hi:?}");
        }
        // 層の体積の合計は、全体と同じ
        let e = f.data.elements[&id].clone();
        let mut plan = Plan::default();
        f.data.elements.iter().for_each(|(i, e)| plan.insert(*i, e, &f.data));
        let j = Joiner::new(&f.data, &plan);
        let parts: f64 = [(0.0, 50.0), (50.0, 120.0), (170.0, 30.0)].iter().map(|s| j.slice(id, &e, Some(*s)).unwrap().net.volume).sum();
        assert!((parts - net.volume).abs() < 1e-9);
    }

    /// 傾きも厚さも違う壁の角と、突き当たりで、隙間も重なりもないこと
    #[test]
    fn leaning_corners_fit_exactly() {
        use bim_kernel::Op;
        let (a, b, c) = ([0.0, 0.0], [6000.0, 0.0], [6000.0, 5000.0]);
        let slanting = [8500.0, 4000.0];
        for (name, p, q, first, second, thick) in [
            ("内へ", b, c, 15.0, 15.0, [200.0, 200.0]),
            ("外へ", b, c, -15.0, -15.0, [200.0, 200.0]),
            ("片方だけ", b, c, 0.0, 25.0, [200.0, 200.0]),
            ("片方だけ（逆）", b, c, -25.0, 0.0, [200.0, 200.0]),
            ("傾きと厚さが違う", b, c, 10.0, -20.0, [250.0, 150.0]),
            ("直角でない角", b, slanting, 12.0, 20.0, [200.0, 200.0]),
            ("向きが逆の壁", c, b, 15.0, -15.0, [200.0, 200.0]),
        ] {
            let mut f = Fixture::new();
            let [t, u] = thick.map(|t| f.ty(Role::Wall, Material::Concrete, Section::Plate { t }));
            let (i, j) = (f.leaning(t, a, b, first, vec![]), f.leaning(u, p, q, second, vec![]));
            let (x, y) = (f.kernel(i), f.kernel(j));
            let both = x.combine(&y, Op::Intersect).unwrap();
            assert!(both.volume() < 1e-5, "{name}: 重なり {}", both.volume());
            // 角の面が一致する：2つの壁の頂点のうち、相手にもあるものがちょうど4つ
            let points = |b: &bim_kernel::Body| b.shell().unwrap().verts;
            let near = |p: &[f64; 3], v: &[[f64; 3]]| v.iter().any(|q| DVec3::from(*p).distance(DVec3::from(*q)) < 3e-5);
            let (v, w) = (points(&x), points(&y));
            assert_eq!(v.iter().filter(|p| near(p, &w)).count(), 4, "{name}: {v:?} {w:?}");
        }
    }

    /// 四方が内へ倒れた壁。外側と内側の、四角錐台の体積の差になる。
    #[test]
    fn four_leaning_walls_make_a_frustum() {
        let mut f = Fixture::new();
        let w = f.ty(Role::Wall, Material::Concrete, Section::Plate { t: 200.0 });
        let ring = [[0.0, 0.0], [8000.0, 0.0], [8000.0, 6000.0], [0.0, 6000.0]];
        let ids: Vec<Id> = (0..4).map(|i| f.leaning(w, ring[i], ring[(i + 1) % 4], 18.0, vec![])).collect();
        let k = 18f64.to_radians().tan();
        let half = 0.1 / 18f64.to_radians().cos();
        // 高さ z での外周の面積を、0 から 3 まで積分する
        let solid = |out: f64| {
            let side = |l: f64, z: f64| l + 2.0 * out - 2.0 * k * z;
            [(0.0, 1.0), (1.5, 4.0), (3.0, 1.0)].iter().map(|(z, w)| side(8.0, *z) * side(6.0, *z) * w).sum::<f64>() * 3.0 / 6.0
        };
        let want = solid(half) - solid(-half);
        let sum: f64 = ids.iter().map(|i| f.solid(*i).net.volume).sum();
        assert!((sum - want).abs() < 1e-6, "{sum} {want}");
        let mut all = f.kernel(ids[0]);
        for i in &ids[1..] {
            all = all.combine(&f.kernel(*i).align(&all).unwrap().body, bim_kernel::Op::Union).unwrap();
        }
        assert!((all.volume() - want).abs() < 1e-3, "{} {want}", all.volume());
        // 途中に突き当たる壁は、傾いた面で止まる
        let t = f.wall(w, [4000.0, 0.0], [4000.0, 6000.0], vec![]);
        for i in [ids[0], ids[2]] {
            let both = f.kernel(t).combine(&f.kernel(i), bim_kernel::Op::Intersect).unwrap();
            assert!(both.volume() < 1e-5, "突き当たりの重なり {}", both.volume());
        }
        let inner = 6.0 * 3.0 - 2.0 * (half * 3.0 + k * 4.5);
        assert!((f.solid(t).net.volume - inner * 0.2).abs() < 1e-6, "{} {inner}", f.solid(t).net.volume);
    }

    /// 傾きを変えたとき、隣の壁も合わせて直り、全体を求め直した結果と同じになる
    #[test]
    fn leaning_updates_neighbours_and_survives_transforms() {
        let mut f = Fixture::new();
        let w = f.ty(Role::Wall, Material::Concrete, Section::Plate { t: 200.0 });
        let door = Opening { at: 3000.0, sill: 0.0, w: 900.0, h: 2000.0, fill: Fill::Open, flip: 0 };
        let i = f.leaning(w, [0.0, 0.0], [6000.0, 0.0], 0.0, vec![door]);
        let j = f.wall(w, [6000.0, 0.0], [6000.0, 5000.0], vec![]);
        let (mut m, mut scene) = (Model::default(), Scene::default());
        m.rebuild(&f.data, &mut scene);
        let before = f.data.elements[&i].clone();
        let mut after = before.clone();
        let Body::Wall { lean, .. } = &mut after.body else { unreachable!() };
        *lean = 14.0;
        f.data.elements.insert(i, after.clone());
        m.update(&f.data, &mut scene, &[Change { id: i, before: Some(Item::Element(before)), after: Some(Item::Element(after.clone())) }]);
        let mut full = Model::default();
        full.rebuild(&f.data, &mut Scene::default());
        assert_eq!((m.net[&i], m.net[&j]), (full.net[&i], full.net[&j]));
        assert_ne!(m.net[&j].volume, 5.0 * 3.0 * 0.2, "鉛直な隣の壁も、角に合わせて変わる");
        // 始点と終点の入れ替え、鏡映では、倒れる向きが建物の中で保たれる
        let shape = |f: &Fixture| f.kernel(i).bounds().unwrap();
        let old = shape(&f);
        f.data.elements.insert(i, crate::edit::reverse(&after));
        let new = shape(&f);
        assert!((0..3).all(|k| (old.0[k] - new.0[k]).abs() < 2e-5 && (old.1[k] - new.1[k]).abs() < 2e-5), "{old:?} {new:?}");
        f.data.elements.remove(&j);
        f.data.elements.insert(i, after.clone());
        let old = shape(&f);
        f.data.elements.insert(i, crate::edit::moved(&after, |p| DVec2::new(p.x, -p.y)));
        let new = shape(&f);
        assert!((old.0[1] + new.1[1]).abs() < 2e-5 && (old.1[1] + new.0[1]).abs() < 2e-5, "{old:?} {new:?}");
        // 円弧の壁と、屋根に合わせる壁では、傾きを使わない
        let Body::Wall { bulge, .. } = &mut after.body else { unreachable!() };
        *bulge = 0.3;
        assert_eq!(after.lean(), 0.0);
    }

}
