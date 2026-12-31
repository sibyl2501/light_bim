//! 川に架かる橋：石やコンクリートのアーチ、鋼のアーチ、鋼の桁の躯体と、橋脚、高欄、灯具。長さは m。多角形の演算だけは mm で行う。
//!
//! 橋の輪郭は OpenStreetMap の面から決める。面のない橋は、道の線と幅員から長方形を作る。橋ごとの形（Form）は、都市の側の表で与える。

use crate::city::classic::lathe;
use crate::city::deck::rings;
use crate::city::land::{Dem, Span, inside};
use crate::city::night::{Glow, Night};
use crate::city::osm::Way;
use crate::city::river::{LEVEL, beam};
use crate::city::site::mm;
use crate::city::soup::Soup;
use crate::geometry::BASE;
use crate::region::{self, Region};
use glam::{DVec2, DVec3, dvec2, dvec3};
use std::f64::consts::{PI, TAU};

/// 径間の構造
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// 石やコンクリートの、中の詰まったアーチ
    Stone,
    /// 並んだ鋼のアーチの上に、細い柱で床を載せる
    Rib,
    /// 鋼の桁。値は、橋脚の上で桁を深くする割合。
    Girder(f64),
}

/// 高欄の形
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rail {
    /// 小さいアーチの開口が並ぶ石の壁
    Arcade,
    /// 石の小柱
    Baluster,
    /// 石の親柱の間の、輪の飾りの付いた鉄の格子
    Crest,
    /// 鉄の縦の格子
    Picket,
    /// 鉄の横桟
    Bars,
    /// 明るい金属の横桟。いちばん上の管の下が光る。
    Tube,
}

/// 高欄に並べる灯具
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lamp {
    /// 角形の灯具の付いた低い柱
    Post,
    /// 3つの丸い灯具の付いた柱
    Globes,
    /// 明るい金属の、細長い柱
    Pole,
    /// 灯具の代わりの、擬宝珠の付いた親柱
    Onion,
}

/// 橋の端に置く飾り
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    None,
    /// 大きな灯籠
    Lantern,
    /// 台の上の、座ったライオンの石像。橋の端のうち、この点から遠い方だけに置く。
    Lion(f64, f64),
}

/// 橋の作り方
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Form {
    pub name: &'static str,
    /// 橋の中の1点。地図に橋の名前がないときに、名前の代わりに使う。
    pub at: Option<(f64, f64)>,
    /// 地図に面も線もない橋の、両端
    pub ends: Option<[(f64, f64); 2]>,
    /// 面のない橋の幅員
    pub wide: f64,
    /// 径間の長さの比と構造
    pub bays: &'static [(f64, Kind)],
    /// 路面の中央の高まり
    pub rise: f64,
    /// 石やコンクリートの色と、鋼の色
    pub tint: [u8; 3],
    pub steel: [u8; 3],
    pub rail: Rail,
    pub lamp: Lamp,
    /// 灯具の間隔
    pub every: f64,
    pub mark: Mark,
    /// アーチの上に並べる、小さなアーチの数
    pub comb: usize,
    /// 高欄の外側から水面を照らす光
    pub glow: Option<Glow>,
    /// 歩く人だけの橋
    pub foot: bool,
}

/// 3径間の鋼の桁橋
pub const PLAIN: Form = Form {
    name: "", at: None, ends: None, wide: 0.0, bays: &[(1.0, Kind::Girder(0.3)), (1.2, Kind::Girder(0.3)), (1.0, Kind::Girder(0.3))], rise: 0.5,
    tint: [172, 169, 162], steel: [150, 158, 160], rail: Rail::Bars, lamp: Lamp::Pole, every: 18.0, mark: Mark::None, comb: 0, glow: None, foot: false,
};

/// 橋1本：外観の指定、輪郭、軸と路面の高さ
pub struct Bridge {
    pub form: Form,
    /// 橋の輪郭。span.ring は、縁に載る点も路面の高さになるように、これを少し広げたもの。
    pub ring: Vec<DVec2>,
    pub span: Span,
}

/// 橋の部分ごとの立体
#[derive(Default)]
pub struct Works {
    pub stone: Soup,
    pub steel: Soup,
    /// 灯具と鉄の高欄
    pub iron: Soup,
    /// 明るい金属の高欄
    pub bright: Soup,
    /// 小さなアーチの奥
    pub dark: Soup,
    /// 車道の下地。道路のデータのある所では、その舗装の下に隠れる。
    pub road: Soup,
}

/// 径間のうち、橋脚と橋台を除いた範囲
#[derive(Clone, Copy, Debug, PartialEq)]
struct Bay {
    from: f64,
    to: f64,
    kind: Kind,
}

/// 地図の橋の面と線から、橋の輪郭、軸、路面の高さを決める
pub fn bridges(ways: &[Way], forms: &[Form], other: Form, dem: &Dem) -> Vec<Bridge> {
    let named = |name: &str, hit: &dyn Fn(DVec2) -> bool| {
        let by = |f: &&Form| f.at.map_or(!f.name.is_empty() && name.contains(f.name), |p| hit(dvec2(p.0, p.1)));
        *forms.iter().filter(|f| f.ends.is_none()).find(by).unwrap_or(&other)
    };
    let road = |w: &&Way| !w.tag("highway").is_empty() && !w.tag("bridge").is_empty() && w.line.len() > 1 && !w.tag("highway").starts_with("motorway");
    let mut out: Vec<Bridge> = vec![];
    for w in ways.iter().filter(|w| w.tag("man_made") == "bridge") {
        let Some(ring) = w.ring() else { continue };
        // 輪郭から出た細いひげを除く
        let slim = [Region { outline: mm(&ring), holes: vec![] }];
        let Some(r) = region::grow(&region::grow(&slim, -1200.0), 1200.0).into_iter().max_by(|a, b| a.area().total_cmp(&b.area())) else { continue };
        let ring = rings(&r).remove(0);
        // 橋を渡る道のうち、いちばん長いものの向きを軸とする
        let ends = |w: &Way| (w.line[0], w.line[w.line.len() - 1]);
        let on = ways.iter().filter(road).map(ends).filter(|(a, b)| inside(a.midpoint(*b), &ring));
        let Some((a, b)) = on.max_by(|a, b| a.0.distance(a.1).total_cmp(&b.0.distance(b.1))) else { continue };
        out.extend(Bridge::new(named(w.tag("name"), &|p| inside(p, &ring)), ring, (b - a).normalize_or_zero(), dem));
    }
    // 面のない橋は、車道の線と幅員から作る
    let strip = |a: DVec2, b: DVec2, wide: f64| { let n = (b - a).normalize_or_zero().perp() * wide / 2.0; vec![a - n, b - n, b + n, a + n] };
    for w in ways.iter().filter(road).filter(|w| w.num("layer").unwrap_or(0.0) < 2.0 && !matches!(w.tag("highway"), "footway" | "path" | "steps" | "cycleway" | "pedestrian" | "service" | "construction")) {
        let (a, b) = (w.line[0], w.line[w.line.len() - 1]);
        if out.iter().any(|o| inside(a.midpoint(b), &o.ring)) {
            continue;
        }
        let near = |p: DVec2| { let d = (b - a).normalize_or_zero(); (p - a).dot(d) > 0.0 && (b - p).dot(d) > 0.0 && (p - a).dot(d.perp()).abs() < 4.0 };
        let form = named(w.tag("name"), &near);
        let wide = if form.wide > 0.0 { form.wide } else { w.num("lanes").unwrap_or(2.0) * 3.25 + 5.0 };
        out.extend(Bridge::new(form, strip(a, b, wide), (b - a).normalize_or_zero(), dem));
    }
    for (f, [a, b]) in forms.iter().filter_map(|f| Some((f, f.ends?.map(|p| dvec2(p.0, p.1))))) {
        out.extend(Bridge::new(*f, strip(a, b, f.wide), (b - a).normalize_or_zero(), dem));
    }
    out
}

/// 橋を軸に沿って切る幅
const SLICE: f64 = 1.0;
/// 橋脚の幅の半分と、岸の橋台の長さ
const PIER: f64 = 1.3;
const END: f64 = 2.5;
/// 鋼の桁の上の床の厚さと、石のアーチの頂部の厚さ
const SLAB: f64 = 0.45;
const CROWN: f64 = 0.9;
/// 石のアーチの始まる高さと、躯体の下端
const SPRING: f64 = LEVEL + 0.5;
const BED: f64 = LEVEL - 1.5;

impl Bridge {
    /// 輪郭 ring と、軸の向き d から橋を作る。両端の高さは岸の地面に合わせる。長さが 12m より短ければ None。
    fn new(form: Form, ring: Vec<DVec2>, d: DVec2, dem: &Dem) -> Option<Bridge> {
        let c = ring.iter().sum::<DVec2>() / ring.len() as f64;
        let (lo, hi) = ring.iter().map(|p| (*p - c).dot(d)).fold((f64::MAX, f64::MIN), |(l, h), t| (l.min(t), h.max(t)));
        if hi - lo < 12.0 {
            return None;
        }
        let (a, b) = (c + d * lo, c + d * hi);
        let z = (dem.z(a - d * 5.0).max(3.0), dem.z(b + d * 5.0).max(3.0));
        let wide = region::grow(&[Region { outline: mm(&ring), holes: vec![] }], 350.0).iter().flat_map(rings).next().unwrap_or_else(|| ring.clone());
        Some(Bridge { form, ring, span: Span { ring: wide, a, b, z, rise: form.rise } })
    }

    fn long(&self) -> f64 {
        self.span.a.distance(self.span.b)
    }

    /// 橋の向き
    fn axis(&self) -> DVec2 {
        (self.span.b - self.span.a) / self.long()
    }

    /// 軸に沿って s、左へ y の点
    fn at(&self, s: f64, y: f64, z: f64) -> DVec3 {
        let d = self.axis();
        (self.span.a + d * s + d.perp() * y).extend(z)
    }

    /// 路面の高さ
    fn top(&self, s: f64) -> f64 {
        self.span.top((s / self.long()).clamp(0.0, 1.0))
    }

    /// 軸に沿って s の所の、右の縁と左の縁の位置
    fn sides(&self, s: f64) -> (f64, f64) {
        let d = self.axis();
        let s = s.clamp(0.05, self.long() - 0.05);
        let local = |p: DVec2| dvec2((p - self.span.a).dot(d), (p - self.span.a).dot(d.perp()));
        let hits = (0..self.ring.len()).filter_map(|i| {
            let (p, q) = (local(self.ring[i]), local(self.ring[(i + 1) % self.ring.len()]));
            ((p.x > s) != (q.x > s)).then(|| p.y + (q.y - p.y) * (s - p.x) / (q.x - p.x))
        });
        hits.fold((f64::MAX, f64::MIN), |(l, h), y| (l.min(y), h.max(y)))
    }

    /// from〜to の間で、どこでも橋の内側になる幅
    fn core(&self, from: f64, to: f64) -> (f64, f64) {
        (0..=8).map(|i| self.sides(from + (to - from) * i as f64 / 8.0)).fold((f64::MIN, f64::MAX), |(l, h), (a, b)| (l.max(a), h.min(b)))
    }

    /// 径間を、form の比率で割り付ける。間には橋脚の幅を空ける。
    fn bays(&self) -> Vec<Bay> {
        let total: f64 = self.form.bays.iter().map(|b| b.0).sum();
        let (n, mut at) = (self.form.bays.len(), END);
        self.form.bays.iter().enumerate().map(|(i, (r, kind))| {
            let from = at + if i > 0 { PIER } else { 0.0 };
            at += (self.long() - END * 2.0) * r / total;
            Bay { from, to: at - if i + 1 < n { PIER } else { 0.0 }, kind: *kind }
        }).collect()
    }

    /// 床と石の躯体の、下面の高さ。s は a からの距離。石の橋脚の所では、水面の下まで続く。
    fn soffit(&self, bays: &[Bay], s: f64) -> f64 {
        if s < END || s > self.long() - END {
            return BED;
        }
        match bays.iter().find(|b| (b.from..=b.to).contains(&s)) {
            Some(b) if b.kind == Kind::Stone => {
                // u は、径間の中央を 0、両端を -1 と 1 とした位置。sqrt(1 - u²) を高さに掛けると、半楕円のアーチになる。
                let u = (s - (b.from + b.to) / 2.0) / ((b.to - b.from) / 2.0);
                SPRING + (self.top(s) - CROWN - SPRING) * (1.0 - u * u).max(0.0).sqrt()
            }
            Some(_) => self.top(s) - SLAB,
            None => if self.solid(bays, s) { BED } else { self.top(s) - SLAB },
        }
    }

    /// s の所の橋脚が、石のアーチを支える、中の詰まった橋脚か
    fn solid(&self, bays: &[Bay], s: f64) -> bool {
        bays.windows(2).any(|w| (w[0].to..=w[1].from).contains(&s) && w.iter().any(|b| b.kind == Kind::Stone))
    }

    /// 躯体：床、アーチ、桁、橋脚
    pub fn body(&self, out: &mut Works) {
        let bays = self.bays();
        self.shell(&bays, &mut out.stone);
        for b in &bays {
            match b.kind {
                Kind::Stone => self.arch(b, out),
                Kind::Rib => self.ribs(b, &mut out.steel),
                Kind::Girder(_) => self.girders(b, &mut out.steel),
            }
        }
        if !self.form.foot {
            let (l, h) = self.core(1.0, self.long() - 1.0);
            let walk = ((h - l) * 0.14).min(3.5);
            let n = (self.long() / 4.0).ceil() as usize;
            for i in 0..n {
                let (s, t) = (self.long() * i as f64 / n as f64, self.long() * (i + 1) as f64 / n as f64);
                let q = [(s, l + walk), (t, l + walk), (t, h - walk), (s, h - walk)].map(|(s, y)| self.at(s, y, self.top(s) - 0.06));
                out.road.face(&[q.to_vec()], BASE);
            }
        }
        for w in bays.windows(2) {
            let s = (w[0].to + w[1].from) / 2.0;
            let (y0, y1) = self.core(s - PIER, s + PIER);
            if w.iter().any(|b| b.kind == Kind::Stone) {
                self.nose(s, &mut out.stone);
                continue;
            }
            let deep = w.iter().map(|b| self.depth(b, 1.0)).fold(0.0, f64::max);
            let high = if w.iter().any(|b| b.kind == Kind::Rib) { LEVEL + 1.4 } else { self.top(s) - SLAB - deep - 0.2 };
            stadium(&mut out.stone, self, s, (y0 + 0.5, y1 - 0.5), 0.85, (BED, high - 0.7));
            stadium(&mut out.stone, self, s, (y0 + 0.35, y1 - 0.35), 1.05, (high - 0.7, high));
        }
    }

    /// 床の板と、石の躯体。軸に沿って細く切り、切れ端ごとに下面の高さを変える。
    fn shell(&self, bays: &[Bay], out: &mut Soup) {
        let (s, long, d) = (&self.span, self.long(), self.axis());
        let n = (long / SLICE).round() as usize;
        let step = long / n as f64;
        let ring = mm(&self.ring);
        let along = |p: DVec2| (p - s.a).dot(d);
        for i in 0..n {
            let (t0, t1) = (i as f64 * step, (i + 1) as f64 * step);
            // 端の値の代わりに、切れ目のすぐ内側の高さを使い、橋脚の角を立てる
            let (z0, z1) = (self.soffit(bays, t0 + 0.02), self.soffit(bays, t1 - 0.02));
            let low = |p: DVec2| z0 + (z1 - z0) * ((along(p) - t0) / step).clamp(0.0, 1.0);
            let top = |p: DVec2| self.top(along(p)) - 0.12;
            let side = d.perp() * 60.0;
            let strip = mm(&[s.a + d * t0 - side, s.a + d * t1 - side, s.a + d * t1 + side, s.a + d * t0 + side]);
            for r in region::common(&ring, &[], &strip) {
                let r = rings(&r).remove(0);
                out.face(&[r.iter().rev().map(|p| p.extend(low(*p))).collect()], BASE);
                out.face(&[r.iter().map(|p| p.extend(top(*p))).collect()], BASE);
                for k in 0..r.len() {
                    let (p, q) = (r[k], r[(k + 1) % r.len()]);
                    let cut = |t: f64| (along(p) - t).abs() < 0.01 && (along(q) - t).abs() < 0.01;
                    let quad = |h: &dyn Fn(DVec2) -> f64| vec![p.extend(low(p)), q.extend(low(q)), q.extend(h(q)), p.extend(h(p))];
                    if !(cut(t0) || cut(t1)) || i == 0 && cut(t0) || i + 1 == n && cut(t1) {
                        out.face(&[quad(&top)], BASE);
                        continue;
                    }
                    // 隣の切れ端の下面の方が高ければ、その間が橋脚の面になる
                    let next = if cut(t0) { self.soffit(bays, t0 - 0.02) } else { self.soffit(bays, t1 + 0.02) };
                    if next > low(p) + 0.05 {
                        out.face(&[quad(&|_| next)], BASE);
                    }
                }
            }
        }
    }

    /// 石のアーチの側面：縁の帯、要石、上の小さなアーチ
    fn arch(&self, b: &Bay, out: &mut Works) {
        // アーチの縁に付ける帯の幅（m）
        const BAND: f64 = 0.6;
        const N: usize = 18;
        let (c, half) = ((b.from + b.to) / 2.0, (b.to - b.from) / 2.0);
        let tall = self.top(c) - CROWN - SPRING;
        // 帯の内側と外側の、軸に沿った位置と高さ
        let line = |i: usize, more: f64| {
            let t = i as f64 / N as f64 * PI;
            (c - t.cos() * (half + more), (SPRING + t.sin() * (tall + more)).min(self.top(c) - 0.35))
        };
        for side in [-1.0, 1.0] {
            let edge = |s: f64| { let (l, h) = self.sides(s); if side > 0.0 { h } else { l } };
            let at = |(s, z): (f64, f64), more: f64| self.at(s, edge(s) + side * more, z);
            // 左の側面は、外から見て、軸の向きが右から左になる
            let face = |out: &mut Soup, mut q: Vec<DVec3>| {
                if side > 0.0 {
                    q.reverse();
                }
                out.face(&[q], BASE);
            };
            for i in 0..N {
                let (a, b) = (line(i, 0.0), line(i + 1, 0.0));
                let (p, q) = (line(i, BAND), line(i + 1, BAND));
                face(&mut out.stone, vec![at(a, 0.12), at(b, 0.12), at(q, 0.12), at(p, 0.12)]);
                face(&mut out.stone, vec![at(p, 0.0), at(p, 0.12), at(q, 0.12), at(q, 0.0)]);
                face(&mut out.stone, vec![at(a, 0.12), at(a, 0.0), at(b, 0.0), at(b, 0.12)]);
            }
            let d = self.axis();
            let key = self.at(c, edge(c), 0.0);
            out.stone.block(key, d, dvec3(-0.45, -0.24, SPRING + tall - 0.12), dvec3(0.45, 0.24, self.top(c) - 0.35), BASE);
            // 小さなアーチの奥は、暗い色の面で表す
            let n = self.form.comb;
            for k in 0..n {
                let w = (b.to - b.from) / n as f64;
                let (x, r) = (b.from + w * (k as f64 + 0.5), w * 0.33);
                let over = |s: f64| { let u = (s - c) / (half + BAND); SPRING + (tall + BAND) * (1.0 - u * u).max(0.0).sqrt() + 0.15 };
                let spring = self.top(x) - 0.65 - r;
                let mut q = vec![(x - r, over(x - r).min(spring)), (x + r, over(x + r).min(spring))];
                if q.iter().all(|p| spring - p.1 < 0.12) {
                    continue;
                }
                q.extend((0..=8).map(|i| i as f64 / 8.0 * PI).map(|t| (x + r * t.cos(), spring + r * t.sin())));
                face(&mut out.dark, q.into_iter().map(|p| at(p, 0.03)).collect());
            }
        }
    }

    /// 石の橋脚の両側の、船や流れから守る丸い張り出しと、その上の柱形
    fn nose(&self, s: f64, out: &mut Soup) {
        let (l, h) = self.sides(s);
        for y in [l, h] {
            let c = self.at(s, y, 0.0);
            lathe(out, c.truncate(), 0.0, 16, &[(PIER, BED), (PIER, LEVEL + 1.2), (PIER + 0.15, LEVEL + 1.25), (PIER + 0.15, LEVEL + 1.5), (0.7, LEVEL + 2.0), (0.0, LEVEL + 2.1)]);
            out.block(c, self.axis(), dvec3(-0.85, -0.28, LEVEL + 1.3), dvec3(0.85, 0.28, self.top(s) - 0.05), BASE);
        }
    }

    /// 桁やアーチの部材を並べる位置
    fn rows(&self, b: &Bay, gap: f64) -> Vec<f64> {
        let (l, h) = self.core(b.from, b.to);
        let n = ((h - l - 1.8) / gap).ceil().max(1.0);
        (0..=n as usize).map(|i| l + 0.9 + (h - l - 1.8) * i as f64 / n).collect()
    }

    /// 桁の深さ。u は、径間の中央で 0、橋脚の所で 1。
    fn depth(&self, b: &Bay, u: f64) -> f64 {
        let Kind::Girder(deep) = b.kind else { return 0.0 };
        let base = ((b.to - b.from) / 21.0).clamp(1.0, 1.9);
        // 船が通れるように、水面から 1.8m は空ける
        (base * (0.85 + deep * u * u)).min(self.top((b.from + b.to) / 2.0) - SLAB - LEVEL - 1.8).max(0.6)
    }

    /// 並んだ鋼の桁：腹板、下の縁、いちばん外の桁の補剛材、桁の間をつなぐ梁
    fn girders(&self, b: &Bay, out: &mut Soup) {
        const N: usize = 12;
        let (d, rows) = (self.axis(), self.rows(b, 2.6));
        // 橋脚の上では、隣の径間の桁につなげる
        let (from, to) = (if b.from > END { b.from - PIER } else { b.from }, if b.to < self.long() - END { b.to + PIER } else { b.to });
        let mid = (b.from + b.to) / 2.0;
        // 桁の下端の高さ。中央からの位置を -1〜1 に直して、桁の深さ（depth）を求める。
        let low = |s: f64| self.top(s) - SLAB - self.depth(b, ((s - mid) / (b.to - mid)).clamp(-1.0, 1.0));
        for (k, y) in rows.iter().enumerate() {
            for i in 0..N {
                let (s, t) = (from + (to - from) * i as f64 / N as f64, from + (to - from) * (i + 1) as f64 / N as f64);
                plank(out, self, (s, t), *y, 0.12, (low(s), low(t)), (self.top(s) - SLAB, self.top(t) - SLAB));
                plank(out, self, (s, t), *y, 0.3, (low(s) - 0.05, low(t) - 0.05), (low(s) + 0.04, low(t) + 0.04));
            }
            let side = if k == 0 { -1.0 } else if k + 1 == rows.len() { 1.0 } else { continue };
            let n = ((to - from) / 1.6).round().max(1.0) as usize;
            for i in 1..n {
                let s = from + (to - from) * i as f64 / n as f64;
                out.block(self.at(s, y + side * 0.18, 0.0), d, dvec3(-0.03, -0.09, low(s)), dvec3(0.03, 0.09, self.top(s) - SLAB), BASE);
            }
        }
        let n = ((b.to - b.from) / 5.0).round().max(1.0) as usize;
        for i in 1..n {
            let s = b.from + (b.to - b.from) * i as f64 / n as f64;
            let z = low(s);
            out.block(self.at(s, 0.0, 0.0), d, dvec3(-0.08, rows[0], z + (self.top(s) - SLAB - z) * 0.3), dvec3(0.08, rows[rows.len() - 1], z + (self.top(s) - SLAB - z) * 0.85), BASE);
        }
    }

    /// 並んだ鋼のアーチと、床を支える細い柱
    fn ribs(&self, b: &Bay, out: &mut Soup) {
        const N: usize = 14;
        // アーチの部材の、上下の厚さ（m）
        const DEEP: f64 = 0.75;
        let (mid, half) = ((b.from + b.to) / 2.0, (b.to - b.from) / 2.0);
        let (foot, crown) = (LEVEL + 1.0, self.top(mid) - SLAB - 0.5);
        // アーチの上端の高さ。端の foot から中央の crown まで、放物線を描いて上がる。
        let z = |s: f64| { let u = (s - mid) / half; foot + (crown - foot) * (1.0 - u * u) };
        for y in self.rows(b, 3.0) {
            for i in 0..N {
                let (s, t) = (b.from + 2.0 * half * i as f64 / N as f64, b.from + 2.0 * half * (i + 1) as f64 / N as f64);
                plank(out, self, (s, t), y, 0.28, (z(s) - DEEP, z(t) - DEEP), (z(s), z(t)));
                let up = |s: f64| self.top(s) - SLAB;
                plank(out, self, (s, t), y, 0.16, (up(s) - 0.45, up(t) - 0.45), (up(s), up(t)));
                if i > 0 && up(s) - 0.45 - z(s) > 0.2 {
                    out.block(self.at(s, y, 0.0), self.axis(), dvec3(-0.14, -0.14, z(s) - 0.1), dvec3(0.14, 0.14, up(s) - 0.4), BASE);
                }
            }
        }
    }

    /// 高欄と灯具
    pub fn parapet(&self, out: &mut Works, night: &mut Night) {
        let (s, d) = (&self.span, self.axis());
        let z = |p: DVec2| s.top(s.along(p)) + 0.15;
        for i in 0..self.ring.len() {
            let (a, b) = (self.ring[i], self.ring[(i + 1) % self.ring.len()]);
            let (e, l) = ((b - a).normalize_or_zero(), a.distance(b));
            // 橋の入口は空けておく
            let t = s.along((a + b) / 2.0);
            if e.dot(d).abs() < 0.6 && !(0.06..0.94).contains(&t) || l < 0.8 {
                continue;
            }
            let at = |x: f64| { let p = a + e * x; p.extend(z(p)) };
            let n = (l / 3.0).ceil() as usize;
            for k in 0..n {
                let (p, q) = (at(l * k as f64 / n as f64), at(l * (k + 1) as f64 / n as f64));
                // 高欄の外側の足元に張り出した縁と、その下で水面を照らす細い光
                let side = e.perp().extend(0.0);
                beam(&mut out.stone, p - side * 0.22, q - side * 0.22, 0.5, (-0.45, -0.12));
                if let Some(g) = self.form.glow {
                    let o = side * -0.1 - DVec3::Z * 0.5;
                    beam(night.of(g), p + o, q + o, 0.07, (0.0, 0.05));
                }
                rail(self.form.rail, out, night, p, q);
            }
            if l < 6.0 {
                continue;
            }
            let m = (l / self.form.every).round().max(1.0) as usize;
            for k in 0..=m {
                let c = at((l * k as f64 / m as f64).clamp(0.6, l - 0.6)) + (e.perp() * 0.21).extend(0.0);
                if self.form.mark == Mark::Lantern && !(0.12..0.88).contains(&s.along(c.truncate())) {
                    lantern(&mut out.stone, &mut out.iron, night, c, e);
                } else {
                    lamp(self.form.lamp, out, night, c, e);
                }
            }
        }
        if let Mark::Lion(x, y) = self.form.mark {
            let from = dvec2(x, y);
            // 橋の端が斜めなら、幅がそろう所まで内側に寄せる
            let full = { let (l, h) = self.core(self.long() * 0.3, self.long() * 0.7); h - l };
            let wide = |s: f64| { let (l, h) = self.sides(s); h - l > full * 0.97 };
            let first = |of: &dyn Fn(f64) -> f64| (2..60).map(|k| of(k as f64 * 0.5)).find(|s| wide(*s)).unwrap_or(of(1.0));
            let (at, face) = if s.a.distance(from) > s.b.distance(from) { (first(&|x| x), -d) } else { (first(&|x| self.long() - x), d) };
            let (l, h) = self.sides(at);
            for y in [l - 0.35, h + 0.35] {
                lion(&mut out.stone, self.at(at, y, self.top(at)), face);
            }
        }
    }
}

/// 軸に沿った細長い板。s は軸に沿った範囲、half は厚さの半分、low と high は両端の下と上の高さ。
fn plank(out: &mut Soup, b: &Bridge, s: (f64, f64), y: f64, half: f64, low: (f64, f64), high: (f64, f64)) {
    let p = |i: usize, k: f64, z: (f64, f64)| if i == 0 { b.at(s.0, y + half * k, z.0) } else { b.at(s.1, y + half * k, z.1) };
    let (r, l) = (-1.0, 1.0);
    out.face(&[vec![p(0, r, low), p(1, r, low), p(1, r, high), p(0, r, high)]], BASE);
    out.face(&[vec![p(1, l, low), p(0, l, low), p(0, l, high), p(1, l, high)]], BASE);
    out.face(&[vec![p(0, l, low), p(1, l, low), p(1, r, low), p(0, r, low)]], BASE);
    out.face(&[vec![p(0, r, high), p(1, r, high), p(1, l, high), p(0, l, high)]], BASE);
}

/// 流れの向きに長い、両端の丸い橋脚。y は両端の位置、r は厚さの半分、z は下と上の高さ。
fn stadium(out: &mut Soup, b: &Bridge, s: f64, y: (f64, f64), r: f64, z: (f64, f64)) {
    const N: usize = 8;
    let arc = |c: f64, from: f64| (0..=N).map(move |i| from + PI * i as f64 / N as f64).map(move |t| (r * t.cos(), c + r * t.sin()));
    let ring: Vec<(f64, f64)> = arc(y.1 - r, 0.0).chain(arc(y.0 + r, PI)).collect();
    let at = |p: (f64, f64), z: f64| b.at(s + p.0, p.1, z);
    for i in 0..ring.len() {
        let (p, q) = (ring[i], ring[(i + 1) % ring.len()]);
        out.face(&[vec![at(p, z.0), at(q, z.0), at(q, z.1), at(p, z.1)]], BASE);
    }
    out.face(&[ring.iter().map(|p| at(*p, z.1)).collect()], BASE);
    out.face(&[ring.iter().rev().map(|p| at(*p, z.0)).collect()], BASE);
}

/// p から q までの高欄。川は右にある。
fn rail(of: Rail, out: &mut Works, night: &mut Night, p: DVec3, q: DVec3) {
    let e = (q - p).truncate().normalize_or_zero();
    let l = p.truncate().distance(q.truncate());
    let to = |x: f64| p.lerp(q, x / l);
    let up = (e.perp() * 0.14).extend(0.0);
    match of {
        Rail::Arcade => arcade(&mut out.stone, &mut out.iron, p, q),
        Rail::Baluster => {
            beam(&mut out.stone, p, q, 0.42, (-0.2, 0.28));
            beam(&mut out.stone, p, q, 0.42, (0.86, 1.06));
            let m = (l / 0.42).floor().max(1.0) as usize;
            for j in 0..m {
                out.stone.block(to(l * (j as f64 + 0.5) / m as f64), e, dvec3(-0.09, 0.11, 0.28), dvec3(0.09, 0.31, 0.86), BASE);
            }
        }
        Rail::Crest => {
            beam(&mut out.stone, p, q, 0.42, (-0.2, 0.3));
            out.stone.block(p, e, dvec3(-0.24, -0.03, 0.3), dvec3(0.24, 0.45, 1.12), BASE);
            let line = up + (e.perp() * 0.04).extend(0.0);
            for (z0, z1) in [(0.36, 0.42), (0.97, 1.06)] {
                beam(&mut out.iron, p + line, q + line, 0.07, (z0, z1));
            }
            let m = (l / 0.24).round().max(1.0) as usize;
            for j in 1..m {
                out.iron.block(to(l * j as f64 / m as f64) + line, e, dvec3(-0.015, 0.02, 0.42), dvec3(0.015, 0.05, 0.97), BASE);
            }
            // 格子の中央の輪
            let c = to(l / 2.0) + line + DVec3::Z * 0.695;
            let on = |k: usize, r: f64| { let t = k as f64 / 14.0 * TAU; c + e.extend(0.0) * (t.cos() * r) + DVec3::Z * (t.sin() * r) };
            for k in 0..14 {
                let q = [on(k, 0.19), on(k + 1, 0.19), on(k + 1, 0.25), on(k, 0.25)];
                let w = e.perp().extend(0.0) * 0.08;
                out.iron.face(&[q.iter().map(|p| *p + w).collect()], BASE);
                out.iron.face(&[q.iter().rev().copied().collect()], BASE);
                out.iron.face(&[vec![q[2], q[3], q[3] + w, q[2] + w]], BASE);
            }
        }
        Rail::Picket => {
            beam(&mut out.stone, p, q, 0.35, (-0.2, 0.2));
            beam(&mut out.iron, p + up, q + up, 0.05, (0.28, 0.33));
            beam(&mut out.iron, p + up, q + up, 0.1, (1.06, 1.15));
            out.iron.block(p + up, e, dvec3(-0.06, -0.02, 0.2), dvec3(0.06, 0.1, 1.2), BASE);
            let m = (l / 0.2).round().max(1.0) as usize;
            for j in 1..m {
                out.iron.block(to(l * j as f64 / m as f64) + up, e, dvec3(-0.012, 0.01, 0.33), dvec3(0.012, 0.035, 1.06), BASE);
            }
        }
        Rail::Bars => {
            beam(&mut out.stone, p, q, 0.35, (-0.2, 0.2));
            for h in [0.42, 0.64, 0.86] {
                beam(&mut out.iron, p + up, q + up, 0.05, (h, h + 0.05));
            }
            beam(&mut out.iron, p + up - (e.perp() * 0.02).extend(0.0), q + up, 0.1, (1.08, 1.16));
            out.iron.block(p + up, e, dvec3(-0.05, -0.02, 0.2), dvec3(0.05, 0.08, 1.1), BASE);
        }
        Rail::Tube => {
            beam(&mut out.stone, p, q, 0.35, (-0.2, 0.2));
            for h in [0.36, 0.56, 0.76] {
                beam(&mut out.bright, p + up, q + up, 0.045, (h, h + 0.045));
            }
            beam(&mut out.bright, p + up - (e.perp() * 0.04).extend(0.0), q + up - (e.perp() * 0.04).extend(0.0), 0.13, (1.03, 1.16));
            beam(night.of(Glow::White), p + up, q + up, 0.05, (0.985, 1.03));
            for x in [0.0, l / 2.0] {
                out.bright.block(to(x) + up, e, dvec3(-0.025, -0.05, 0.2), dvec3(0.025, 0.11, 1.03), BASE);
            }
        }
    }
}

/// 高欄の上に立つ灯具。c は足元、e は高欄の向き。
fn lamp(of: Lamp, out: &mut Works, night: &mut Night, c: DVec3, e: DVec2) {
    let (at, z, turn) = (c.truncate(), c.z, e.to_angle());
    let mut base = |half: f64, tall: f64| out.stone.block(c, e, dvec3(-half, -half, -0.2), dvec3(half, half, tall), BASE);
    match of {
        Lamp::Post => {
            base(0.3, 1.3);
            out.iron.column(c + DVec3::Z * 1.3, 0.06, 2.0, BASE);
            out.iron.block(c, e, dvec3(-0.2, -0.2, 3.3), dvec3(0.2, 0.2, 3.38), BASE);
            night.of(Glow::White).block(c, e, dvec3(-0.16, -0.16, 3.38), dvec3(0.16, 0.16, 3.85), BASE);
            out.iron.block(c, e, dvec3(-0.22, -0.22, 3.85), dvec3(0.22, 0.22, 3.95), BASE);
        }
        Lamp::Globes => {
            base(0.42, 1.35);
            lathe(&mut out.iron, at, turn, 10, &[(0.24, z + 1.35), (0.16, z + 1.6), (0.09, z + 1.75), (0.07, z + 4.2), (0.14, z + 4.3), (0.0, z + 4.4)]);
            beam(&mut out.iron, c - (e * 0.6).extend(0.0), c + (e * 0.6).extend(0.0), 0.06, (3.72, 3.8));
            for (x, h) in [(0.0, 4.62), (-0.6, 4.02), (0.6, 4.02)] {
                ball(night.of(Glow::White), c + (e * x).extend(h), e, DVec3::splat(0.23));
            }
        }
        Lamp::Pole => {
            lathe(&mut out.bright, at, turn, 10, &[(0.09, z - 0.1), (0.055, z + 5.2), (0.0, z + 5.25)]);
            let d = e.perp();
            out.bright.block(c, d, dvec3(0.0, -0.07, 5.05), dvec3(1.1, 0.07, 5.14), BASE);
            night.strip(Glow::White, c + (d * 0.35).extend(5.03), c + (d * 1.05).extend(5.03), 0.12);
        }
        Lamp::Onion => {
            base(0.24, 1.35);
            lathe(&mut out.iron, at, turn, 12, &[(0.22, z + 1.35), (0.22, z + 1.5), (0.12, z + 1.56), (0.2, z + 1.68), (0.21, z + 1.78), (0.13, z + 1.92), (0.03, z + 2.02), (0.0, z + 2.06)]);
        }
    }
}

/// 楕円体。u は長い方の向き、r は3方向の半径。
fn ball(out: &mut Soup, c: DVec3, u: DVec2, r: DVec3) {
    const N: usize = 6;
    let at = |i: usize, k: usize| {
        let (a, t) = (k as f64 / 12.0 * TAU, i as f64 / N as f64 * PI - PI / 2.0);
        c + (u.rotate(dvec2(a.cos() * r.x, a.sin() * r.y)) * t.cos()).extend(t.sin() * r.z)
    };
    for i in 0..N {
        for k in 0..12 {
            let q = match i {
                0 => vec![at(0, 0), at(1, k + 1), at(1, k)],
                i if i + 1 == N => vec![at(i, k), at(i, k + 1), at(N, 0)],
                _ => vec![at(i, k), at(i, k + 1), at(i + 1, k + 1), at(i + 1, k)],
            };
            out.face(&[q], BASE);
        }
    }
}

/// 石の台に座ったライオン。c は足元、d は顔の向き。
fn lion(out: &mut Soup, c: DVec3, d: DVec2) {
    const STAND: f64 = 2.1;
    out.block(c, d, dvec3(-1.35, -0.85, -0.5), dvec3(1.35, 0.85, 0.5), BASE);
    out.block(c, d, dvec3(-1.2, -0.72, 0.5), dvec3(1.2, 0.72, STAND - 0.2), BASE);
    out.block(c, d, dvec3(-1.32, -0.82, STAND - 0.2), dvec3(1.32, 0.82, STAND), BASE);
    let at = |x: f64, y: f64, z: f64| c + d.rotate(dvec2(x, y)).extend(STAND + z);
    // 胴、胸、たてがみ、頭、鼻先
    for (p, r) in [
        (at(-0.35, 0.0, 0.75), dvec3(0.85, 0.5, 0.62)),
        (at(0.2, 0.0, 1.15), dvec3(0.52, 0.48, 0.85)),
        (at(0.3, 0.0, 1.95), dvec3(0.5, 0.6, 0.66)),
        (at(0.55, 0.0, 2.08), dvec3(0.4, 0.38, 0.42)),
        (at(0.92, 0.0, 1.95), dvec3(0.24, 0.22, 0.2)),
    ] {
        ball(out, p, d, r);
    }
    for y in [-1.0, 1.0] {
        // 前脚と足先、後ろ脚、耳
        ball(out, at(0.6, y * 0.27, 0.55), d, dvec3(0.17, 0.16, 0.72));
        ball(out, at(0.74, y * 0.27, 0.08), d, dvec3(0.27, 0.17, 0.13));
        ball(out, at(-0.55, y * 0.42, 0.42), d, dvec3(0.55, 0.24, 0.46));
        ball(out, at(0.42, y * 0.34, 2.5), d, dvec3(0.1, 0.12, 0.14));
    }
}

/// p から q までの、小さいアーチの開口が並ぶ石の高欄。開口には、青銅の細い棒を立てる。
fn arcade(stone: &mut Soup, iron: &mut Soup, p: DVec3, q: DVec3) {
    const THICK: f64 = 0.42;
    let l = p.truncate().distance(q.truncate());
    let e = (q - p) / l;
    let n = e.truncate().perp().normalize_or_zero().extend(0.0) * THICK;
    beam(stone, p, q, THICK, (-0.2, 0.36));
    beam(stone, p - n * 0.1, q - n * 0.1, THICK * 1.2, (1.04, 1.24));
    let m = (l / 1.45).round().max(1.0) as usize;
    let step = l / m as f64;
    // 開口の幅の半分、アーチの始まる高さ、壁の上端
    let (r, spring, top) = (0.27, 0.72, 1.04);
    for k in 0..m {
        let c = p + e * step * (k as f64 + 0.5);
        for (a, b) in [(-step / 2.0, -r), (r, step / 2.0)] {
            beam(stone, c + e * a, c + e * b, THICK, (0.36, top));
        }
        let arc: Vec<DVec3> = (0..=8).map(|i| { let t = i as f64 / 8.0 * std::f64::consts::PI; c - e * (t.cos() * r) + DVec3::Z * (spring + t.sin() * r) }).collect();
        let mut face = arc.clone();
        face.extend([c + e * r + DVec3::Z * top, c - e * r + DVec3::Z * top]);
        // 川の側と道の側の面と、アーチの内側
        stone.face(&[face.iter().map(|p| *p + n).collect()], BASE);
        stone.face(&[face.iter().rev().copied().collect()], BASE);
        for w in arc.windows(2) {
            stone.face(&[vec![w[0], w[1], w[1] + n, w[0] + n]], BASE);
        }
        for x in [-0.09, 0.09] {
            iron.column(c + e * x + n * 0.5 + DVec3::Z * 0.36, 0.035, 0.6, BASE);
        }
    }
}

/// 橋の端の親柱：石の台と八角の柱の上に、青銅の六角の灯籠を載せる。c は足元、e は橋の向き。
fn lantern(stone: &mut Soup, iron: &mut Soup, night: &mut Night, c: DVec3, e: DVec2) {
    let (at, z, turn) = (c.truncate(), c.z, e.to_angle());
    stone.block(c, e, DVec3::new(-0.6, -0.6, -0.2), DVec3::new(0.6, 0.6, 1.3), BASE);
    lathe(stone, at, turn, 8, &[(0.48, z + 1.3), (0.44, z + 1.5), (0.33, z + 1.6), (0.31, z + 3.3), (0.42, z + 3.4), (0.42, z + 3.5), (0.0, z + 3.5)]);
    lathe(iron, at, turn, 6, &[(0.3, z + 3.5), (0.62, z + 3.72), (0.62, z + 3.8), (0.0, z + 3.8)]);
    lathe(night.of(Glow::White), at, turn, 6, &[(0.46, z + 3.8), (0.52, z + 4.55)]);
    lathe(iron, at, turn, 6, &[(0.5, z + 4.5), (0.66, z + 4.55), (0.66, z + 4.64), (0.4, z + 4.85), (0.12, z + 5.0), (0.05, z + 5.35), (0.0, z + 5.4)]);
    for i in 0..6 {
        let d = DVec2::from_angle(turn + i as f64 / 6.0 * std::f64::consts::TAU);
        iron.block((at + d * 0.52).extend(z), d, DVec3::new(-0.04, -0.04, 3.8), DVec3::new(0.04, 0.04, 4.55), BASE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::corners;

    const ARCH: Form = Form { bays: &[(1.0, Kind::Stone), (1.0, Kind::Stone)], rise: 1.0, rail: Rail::Baluster, lamp: Lamp::Post, every: 10.0, ..PLAIN };

    fn bridge(form: Form) -> Bridge {
        let ring = corners(dvec2(0.0, -5.0), dvec2(65.0, 5.0));
        Bridge { form, ring: ring.clone(), span: Span { ring, a: DVec2::ZERO, b: dvec2(65.0, 0.0), z: (3.0, 4.0), rise: form.rise } }
    }

    fn works(b: &Bridge) -> Works {
        let mut w = Works::default();
        b.body(&mut w);
        w
    }

    #[test]
    fn bridges_leave_room_for_boats_and_stand_on_piers() {
        let b = bridge(ARCH);
        // 路面は、両端で岸の高さ、中央で高まりの分だけ高い
        assert!((b.span.top(0.0) - 3.0).abs() < 1e-9 && (b.span.top(1.0) - 4.0).abs() < 1e-9 && (b.span.top(0.5) - 4.5).abs() < 1e-9);
        // 径間の中央は高く、橋脚と橋台は水面の下まで続く
        let low = |s: f64| b.soffit(&b.bays(), s);
        assert!(low(17.5) > LEVEL + 2.0 && low(32.5) < LEVEL && low(1.0) < LEVEL);
        // 上の面が、橋の輪郭をちょうど覆う
        let mut s = Soup::default();
        b.shell(&b.bays(), &mut s);
        assert!((s.seen_from_above() - 650.0).abs() < 1.0, "{}", s.seen_from_above());
        // 帯や橋脚の張り出しは、縁から 1.5m まで。路面より上には出ない。
        assert!(works(&b).stone.pos.iter().all(|p| p.z < b.span.top(b.span.along(p.truncate())) && p.y.abs() < 5.0 + PIER + 0.2));
    }

    #[test]
    fn arcaded_parapets_have_lanterns_at_the_ends() {
        let b = bridge(Form { rail: Rail::Arcade, mark: Mark::Lantern, ..ARCH });
        let (mut w, mut night) = (Works::default(), Night::default());
        b.parapet(&mut w, &mut night);
        // 灯籠は、橋の両端だけにある。中ほどの灯具は、路面から 4.2m より低い。
        let high: Vec<&DVec3> = w.iron.pos.iter().filter(|p| p.z - b.span.top(b.span.along(p.truncate())) > 4.7).collect();
        assert!(!high.is_empty() && high.iter().all(|p| p.x < 8.0 || p.x > 57.0));
        assert!(w.stone.pos.iter().chain(&w.iron.pos).all(|p| p.is_finite() && p.y.abs() < 6.0));
    }

    #[test]
    fn steel_spans_clear_the_water_and_rest_on_their_piers() {
        for kind in [Kind::Girder(0.4), Kind::Rib] {
            let b = Form { bays: Box::leak(Box::new([(1.0, kind), (1.0, kind)])), ..PLAIN };
            let b = bridge(b);
            let w = works(&b);
            assert!(!w.steel.pos.is_empty() && w.steel.pos.iter().all(|p| p.z > LEVEL && p.z < b.top(p.x) - SLAB + 0.02 && p.y.abs() < 5.0));
            // 橋脚の上端は、桁の下にある
            let pier = w.stone.pos.iter().filter(|p| (p.x - 32.5).abs() < 1.1 && p.z < b.top(p.x) - SLAB - 0.01).map(|p| p.z).fold(f64::MIN, f64::max);
            assert!((LEVEL + 1.0..b.top(32.5) - SLAB).contains(&pier), "{kind:?} {pier}");
        }
    }

    #[test]
    fn bridges_without_an_outline_use_the_width_of_the_form() {
        let way = |tags: &[(&str, &str)], line: &[(f64, f64)]| Way { tags: tags.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), line: line.iter().map(|p| dvec2(p.0, p.1)).collect() };
        let ways = [
            way(&[("highway", "primary"), ("bridge", "yes"), ("name", "川上筋")], &[(0.0, 0.0), (0.0, 60.0)]),
            way(&[("highway", "footway"), ("bridge", "yes")], &[(8.0, 0.0), (8.0, 60.0)]),
        ];
        let forms = [Form { name: "川上橋", at: Some((0.5, 30.0)), wide: 14.0, ..PLAIN }, Form { name: "川下橋", ends: Some([(50.0, 0.0), (50.0, 40.0)]), wide: 4.0, foot: true, ..PLAIN }];
        let list = bridges(&ways, &forms, PLAIN, &Dem::flat(5.0));
        let size: Vec<f64> = list.iter().map(|b| crate::roof::area(&b.ring).abs()).collect();
        assert!(list.len() == 2 && list[0].form.name == "川上橋" && (size[0] - 840.0).abs() < 1.0 && (size[1] - 160.0).abs() < 1.0, "{size:?}");
    }
}
