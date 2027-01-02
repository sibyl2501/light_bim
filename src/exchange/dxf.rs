//! DXF の読み書き。読むのは線と文字、書くのは図面1枚。長さは mm に直す。

use crate::asset::{Label, Lines};
use crate::path::Path;
use crate::sheet::{Dash, Page, Prim};
use anyhow::{Result, bail};
use encoding_rs::{Encoding, SHIFT_JIS, UTF_8};
use glam::{DAffine2, DMat2, DVec2};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::Write;

/// 要素1つ：種類と、番号の付いた値
#[derive(Clone, Default)]
struct Entity {
    kind: String,
    /// (番号, 値)。番号（グループコード）は、8 がレイヤー、10 と 20、11 と 21 が点の x と y、
    /// 40 が半径や文字の高さ、50 と 51 が角度、70 が種類ごとの印などを表す。
    values: Vec<(i32, String)>,
    /// 折れ線の頂点など、後に続く要素
    parts: Vec<Entity>,
}

impl Entity {
    fn text(&self, code: i32) -> Option<&str> {
        self.values.iter().find(|v| v.0 == code).map(|v| v.1.as_str())
    }
    fn num(&self, code: i32) -> Option<f64> {
        self.text(code)?.trim().parse().ok().filter(|v: &f64| v.is_finite())
    }
    fn at(&self, code: i32) -> Option<DVec2> {
        Some(DVec2::new(self.num(code)?, self.num(code + 10)?))
    }
    fn all(&self, code: i32) -> Vec<f64> {
        self.values.iter().filter(|v| v.0 == code).filter_map(|v| v.1.trim().parse().ok()).collect()
    }
    fn points(&self, code: i32) -> Vec<DVec2> {
        self.all(code).into_iter().zip(self.all(code + 10)).map(|(x, y)| DVec2::new(x, y)).collect()
    }
    /// 裏返しの座標系で書かれているか
    fn mirrored(&self) -> bool {
        self.num(230).is_some_and(|z| z < 0.0)
    }
}

/// 文字コードを、ファイルの先頭に書かれたバージョンと文字の種類から判断して読む
fn decode(bytes: &[u8]) -> String {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(8000)]).into_owned();
    let after = |key: &str| {
        let rest = &head[head.find(key)? + key.len()..];
        rest.lines().nth(2).map(|l| l.trim().to_owned())
    };
    let new = after("$ACADVER").is_some_and(|v| v.as_str() >= "AC1021");
    let page = after("$DWGCODEPAGE").unwrap_or_default().to_uppercase();
    let table: &'static Encoding = if new || std::str::from_utf8(bytes).is_ok() {
        UTF_8
    } else if let Some(n) = page.strip_prefix("ANSI_").filter(|n| *n != "932") {
        Encoding::for_label(format!("windows-{n}").as_bytes()).unwrap_or(SHIFT_JIS)
    } else {
        SHIFT_JIS
    };
    table.decode(bytes).0.into_owned()
}

/// 書式の指定を取り除いた文字列
fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut c = s.chars().peekable();
    while let Some(ch) = c.next() {
        match ch {
            '\\' => match c.next() {
                Some('P') => out.push('\n'),
                Some('~') => out.push(' '),
                Some('U') if c.peek() == Some(&'+') => {
                    c.next();
                    let hex: String = c.by_ref().take(4).collect();
                    out.extend(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32));
                }
                Some(k @ ('\\' | '{' | '}')) => out.push(k),
                // 字体や大きさの指定は ; まで続く
                Some('f' | 'F' | 'H' | 'W' | 'C' | 'c' | 'T' | 'Q' | 'A' | 'p') => while c.next().is_some_and(|k| k != ';') {},
                Some('S') => {
                    let frac: String = c.by_ref().take_while(|k| *k != ';').collect();
                    out += &frac.replace(['^', '#'], "/");
                }
                _ => {}
            },
            '{' | '}' => {}
            '%' if c.peek() == Some(&'%') => {
                c.next();
                match c.next().map(|k| k.to_ascii_lowercase()) {
                    Some('d') => out.push('°'),
                    Some('p') => out.push('±'),
                    Some('c') => out.push('φ'),
                    Some('%') => out.push('%'),
                    _ => {}
                }
            }
            _ => out.push(ch),
        }
    }
    out
}

/// DXF の要素をたどり、レイヤーごとの線と文字に直す
struct Reader {
    blocks: HashMap<String, (DVec2, Vec<Entity>)>,
    layers: Vec<String>,
    index: HashMap<String, u16>,
    paths: Vec<(u16, Vec<DVec2>)>,
    /// (レイヤー, 位置, 文字の高さの向き, 文字)
    texts: Vec<(u16, DVec2, DVec2, String)>,
    /// 調べた要素の数。ブロックの入れ子が深い図面でも、必ず終わるようにする。
    seen: usize,
    /// 出力した点の数。繰り返しの多い図面で際限なく増えないようにする。
    count: usize,
}

/// 読み込む点の数の上限
const MOST: usize = 5_000_000;

impl Reader {
    /// レイヤーの番号。初めて出てきた名前には、新しい番号を付ける。
    fn layer(&mut self, name: &str) -> u16 {
        if let Some(i) = self.index.get(name) {
            return *i;
        }
        let i = self.layers.len().min(u16::MAX as usize) as u16;
        self.layers.push(name.into());
        self.index.insert(name.into(), i);
        i
    }

    /// 折れ線を to で動かして加える。上限を超えた分と、値の壊れた線は加えない。
    fn path(&mut self, layer: u16, to: &DAffine2, p: impl IntoIterator<Item = DVec2>) {
        let p: Vec<DVec2> = p.into_iter().map(|p| to.transform_point2(p)).collect();
        if p.len() > 1 && p.iter().all(|p| p.is_finite()) && self.count < MOST {
            self.count += p.len();
            self.paths.push((layer, p));
        }
    }

    /// 中心 c、半径の軸 u, v の楕円の、角度 a0 から a1 まで
    fn arc(&mut self, layer: u16, to: &DAffine2, c: DVec2, u: DVec2, v: DVec2, a0: f64, a1: f64) {
        let turn = (a1 - a0).abs();
        let n = (turn / 5f64.to_radians()).ceil().clamp(2.0, 720.0) as usize;
        self.path(layer, to, (0..=n).map(|i| {
            let (s, k) = (a0 + (a1 - a0) * i as f64 / n as f64).sin_cos();
            c + u * k + v * s
        }));
    }

    /// 図形1つを線と文字に直して加える。ブロックの中の図形は、置いた位置に合わせながら順にたどる（depth は入れ子の深さ）。
    fn put(&mut self, e: &Entity, to: &DAffine2, parent: Option<u16>, depth: usize) {
        self.seen += 1;
        // 67 が 1 なら印刷用の用紙に置いた図形、60 が 1 なら非表示の図形なので、読まない
        if depth > 12 || self.count >= MOST || self.seen > MOST * 4 || e.num(67) == Some(1.0) || e.num(60) == Some(1.0) {
            return;
        }
        let name = e.text(8).unwrap_or("0").trim().to_owned();
        // ブロックの中のレイヤー0は、置いた側のレイヤーになる
        let layer = match parent {
            Some(p) if name == "0" => p,
            _ => self.layer(&name),
        };
        // 裏返しの座標系で書かれた図形は、x の向きが逆になる
        let flip = DAffine2::from_mat2(DMat2::from_diagonal(DVec2::new(if e.mirrored() { -1.0 } else { 1.0 }, 1.0)));
        let own = *to * flip;
        // (点, 膨らみ) の並びを折れ線に直す。膨らみは円弧の角度の4分の1の正接で、0 ならまっすぐ。
        let bent = |p: &[(DVec2, f64)], closed: bool| -> Vec<DVec2> {
            let n = p.len();
            let mut out: Vec<DVec2> = p.first().map(|p| p.0).into_iter().collect();
            for i in 0..if closed { n } else { n.saturating_sub(1) } {
                let (a, b) = (p[i], p[(i + 1) % n]);
                if a.1 == 0.0 { out.push(b.0) } else { out.extend(Path::new(a.0, b.0, a.1).points().into_iter().skip(1)) }
            }
            out
        };
        match e.kind.as_str() {
            "LINE" => {
                if let (Some(a), Some(b)) = (e.at(10), e.at(11)) {
                    self.path(layer, to, [a, b]);
                }
            }
            "LWPOLYLINE" => {
                // 膨らみの値は、直前の頂点のもの
                let mut p: Vec<(DVec2, f64)> = vec![];
                let mut x = 0.0;
                for (code, v) in &e.values {
                    let v: f64 = v.trim().parse().unwrap_or(0.0);
                    match code {
                        10 => x = v,
                        20 => p.push((DVec2::new(x, v), 0.0)),
                        42 => if let Some(l) = p.last_mut() { l.1 = v },
                        _ => {}
                    }
                }
                self.path(layer, &own, bent(&p, e.num(70).is_some_and(|f| f as i32 & 1 == 1)));
            }
            "POLYLINE" => {
                let flags = e.num(70).unwrap_or(0.0) as i32;
                // 立体の網目は線として描かない
                if flags & (16 | 64) == 0 {
                    let p: Vec<_> = e.parts.iter().filter(|v| v.num(70).unwrap_or(0.0) as i32 & 16 == 0).filter_map(|v| Some((v.at(10)?, v.num(42).unwrap_or(0.0)))).collect();
                    self.path(layer, &own, bent(&p, flags & 1 == 1));
                }
            }
            "CIRCLE" | "ARC" => {
                if let (Some(c), Some(r)) = (e.at(10), e.num(40)) {
                    let (a, mut b) = if e.kind == "ARC" { (e.num(50).unwrap_or(0.0).to_radians(), e.num(51).unwrap_or(360.0).to_radians()) } else { (0.0, std::f64::consts::TAU) };
                    if b <= a { b += std::f64::consts::TAU; }
                    self.arc(layer, &own, c, DVec2::X * r, DVec2::Y * r, a, b);
                }
            }
            "ELLIPSE" => {
                if let (Some(c), Some(u), Some(k)) = (e.at(10), e.at(11), e.num(40)) {
                    let (a, mut b) = (e.num(41).unwrap_or(0.0), e.num(42).unwrap_or(std::f64::consts::TAU));
                    if b <= a { b += std::f64::consts::TAU; }
                    let v = u.perp() * k * if e.mirrored() { -1.0 } else { 1.0 };
                    self.arc(layer, to, c, u, v, a, b);
                }
            }
            "SPLINE" => {
                let p = spline(e);
                self.path(layer, to, p);
            }
            "LEADER" => self.path(layer, to, e.points(10)),
            "SOLID" | "TRACE" | "3DFACE" => {
                let p: Vec<DVec2> = (10..14).filter_map(|c| e.at(c)).collect();
                if let [a, b, c, ..] = p[..] {
                    let d = p.get(3).copied().unwrap_or(c);
                    // 塗りつぶしだけは、3点目と4点目の順が入れ替わっている
                    let ring = if e.kind == "3DFACE" { [a, b, c, d, a] } else { [a, b, d, c, a] };
                    self.path(layer, if e.kind == "3DFACE" { to } else { &own }, ring);
                }
            }
            "TEXT" | "ATTRIB" | "MTEXT" => self.words(e, &own, layer),
            "INSERT" | "DIMENSION" => self.place(e, to, own, layer, depth),
            _ => {}
        }
    }

    /// 文字の図形を、1行ずつ `texts` に加える。下図では、位置、向き、高さを保った文字として表れる。
    /// h は文字の高さ。行の間隔は、DXF の決まりに合わせて高さの1.67倍とする。
    fn words(&mut self, e: &Entity, own: &DAffine2, layer: u16) {
        let (Some(p), Some(h)) = (e.at(10), e.num(40)) else { return };
        let multi = e.kind == "MTEXT";
        let long: String = e.values.iter().filter(|v| v.0 == 3).map(|v| v.1.as_str()).collect();
        let text = plain(&(long + e.text(1).unwrap_or("")));
        let dir = match e.at(11).filter(|_| multi) {
            Some(d) if d.length() > 1e-9 => d.normalize(),
            _ => DVec2::from_angle(e.num(50).unwrap_or(0.0).to_radians()),
        };
        let lines: Vec<&str> = text.lines().collect();
        // 複数行の文字では、基準点が枠の上・中・下のどこかを番号で表す
        let row = if multi { (e.num(71).unwrap_or(1.0) as i32 - 1).clamp(0, 8) / 3 } else { 2 };
        let tall = lines.len() as f64 * 1.67 * h;
        let start = [h, h - tall / 2.0, h - tall][row as usize];
        for (i, l) in lines.iter().enumerate().filter(|l| !l.1.trim().is_empty()) {
            let drop = if multi { start + i as f64 * 1.67 * h } else { 0.0 };
            let at = p - dir.perp() * drop;
            let (at, up) = (own.transform_point2(at), own.transform_vector2(dir.perp() * h));
            if at.is_finite() && self.count < MOST {
                self.count += 1;
                self.texts.push((layer, at, up, l.trim_end().to_owned()));
            }
        }
    }

    /// ブロック（名前を付けてまとめた図形）を、置いた位置、大きさ、向きに合わせて描く。縦横に並べる指定があれば、その数だけ繰り返す。
    /// 中の図形は `put` に戻して処理するので、ブロックの中のブロックも同じように表れる。
    fn place(&mut self, e: &Entity, to: &DAffine2, own: DAffine2, layer: u16, depth: usize) {
        let Some((base, list)) = e.text(2).and_then(|n| self.blocks.get(&n.trim().to_uppercase())).cloned() else { return };
        if e.kind == "DIMENSION" {
            return list.iter().for_each(|x| self.put(x, to, Some(layer), depth + 1));
        }
        // 41 と 42 が拡大の割合、50 が回転、70 と 71 が縦横に並べる数、44 と 45 が並べる間隔
        let k = |c: i32| e.num(c).unwrap_or(1.0);
        let size = DVec2::new(k(41), k(42));
        let turn = DMat2::from_angle(e.num(50).unwrap_or(0.0).to_radians());
        let (cols, rows) = (k(70).clamp(1.0, 500.0) as i32, k(71).clamp(1.0, 500.0) as i32);
        let gap = DVec2::new(e.num(44).unwrap_or(0.0), e.num(45).unwrap_or(0.0));
        for i in 0..cols {
            for j in 0..rows {
                let at = e.at(10).unwrap_or_default() + turn * (gap * DVec2::new(i as f64, j as f64));
                // ブロックの基点を原点に移してから、拡大、回転、配置の順に変換する
                let m = own * DAffine2::from_mat2_translation(turn * DMat2::from_diagonal(size), at) * DAffine2::from_translation(-base);
                list.iter().for_each(|x| self.put(x, &m, Some(layer), depth + 1));
            }
        }
    }
}

/// B スプライン曲線（重み付きも含む）を折れ線にする
fn spline(e: &Entity) -> Vec<DVec2> {
    let (p, knots) = (e.points(10), e.all(40));
    let d = e.num(71).unwrap_or(3.0).clamp(1.0, 10.0) as usize;
    let n = p.len();
    if n <= d || knots.len() < n + d + 1 {
        let fit = e.points(11);
        return if fit.len() > 1 { fit } else { p };
    }
    let w = e.all(41);
    let w: Vec<f64> = if w.len() == n { w } else { vec![1.0; n] };
    let steps = ((n - d) * 12).clamp(12, 2000);
    let (a, b) = (knots[d], knots[n]);
    (0..=steps)
        .map(|i| {
            let t = a + (b - a) * i as f64 / steps as f64;
            // t を含むノットの区間 k を探し、関係する制御点を順に内分して、曲線の上の点を求める（ドブールのアルゴリズム）
            let k = (d..n).rev().find(|k| t >= knots[*k] && knots[*k] < knots[*k + 1]).unwrap_or(d);
            let mut q: Vec<(DVec2, f64)> = (0..=d).map(|j| (p[k - d + j] * w[k - d + j], w[k - d + j])).collect();
            for r in 1..=d {
                for j in (r..=d).rev() {
                    let (l, h) = (knots[k - d + j], knots[k + 1 + j - r]);
                    let s = if h > l { (t - l) / (h - l) } else { 0.0 };
                    q[j] = (q[j - 1].0.lerp(q[j].0, s), q[j - 1].1 + (q[j].1 - q[j - 1].1) * s);
                }
            }
            q[d].0 / q[d].1.max(1e-12)
        })
        .collect()
}

/// 線と文字、初めに隠しておくレイヤーの番号
pub fn read(bytes: &[u8]) -> Result<(Lines, Vec<u16>)> {
    if bytes.starts_with(b"AutoCAD Binary DXF") {
        bail!("バイナリ形式のDXFは読めない。テキスト形式（ASCII）で保存し直してください");
    }
    if bytes.starts_with(b"AC10") {
        bail!("DWGは読めない。DXFに保存し直してください");
    }
    let text = decode(bytes);
    let mut rows = text.lines();
    // Rust の文法：iter::from_fn は、クロージャを繰り返し呼び、None が返るまでの値を順に出すイテレータを作る。中の ? は、行がなくなると None を返して終わらせる。
    let mut pairs = std::iter::from_fn(|| {
        let code = rows.next()?.trim().parse::<i32>().ok()?;
        Some((code, rows.next()?.to_owned()))
    });
    let mut r = Reader { blocks: HashMap::new(), layers: vec![], index: HashMap::new(), paths: vec![], texts: vec![], seen: 0, count: 0 };
    // まず、0 の行で区切られた要素の列にする
    let mut list: Vec<Entity> = vec![];
    for (code, v) in &mut pairs {
        if code == 0 {
            list.push(Entity { kind: v.trim().to_uppercase(), ..Entity::default() });
        } else if code != 999 {
            if let Some(e) = list.last_mut() {
                e.values.push((code, v));
            }
        }
    }
    if !list.iter().any(|e| e.kind == "SECTION") {
        bail!("DXFとして読めない");
    }
    // 次に、SECTION ごとに振り分ける。HEADER は単位、TABLES はレイヤー、BLOCKS は部品の定義、ENTITIES は図形。
    let mut unit = 1.0;
    let mut off = vec![];
    let mut section = String::new();
    let mut block: Option<(String, DVec2)> = None;
    let mut inside: Vec<Entity> = vec![];
    let mut model: Vec<Entity> = vec![];
    for e in list {
        match e.kind.as_str() {
            "SECTION" => {
                section = e.text(2).unwrap_or("").trim().to_uppercase();
                if section == "HEADER" {
                    let i = e.values.iter().position(|v| v.0 == 9 && v.1.trim() == "$INSUNITS");
                    let code = i.and_then(|i| e.values.get(i + 1)).and_then(|v| v.1.trim().parse::<i32>().ok());
                    // 1 インチ、2 フィート、5 cm、6 m。それ以外は mm とみなす。
                    unit = match code {
                        Some(1) => 25.4,
                        Some(2) => 304.8,
                        Some(5) => 10.0,
                        Some(6) => 1000.0,
                        _ => 1.0,
                    };
                }
            }
            "LAYER" if section == "TABLES" => {
                let name = e.text(2).unwrap_or("0").trim().to_owned();
                let i = r.layer(&name);
                // 色の番号が負なら非表示、70 の最下位ビットが立っていればフリーズされている
                if e.num(62).is_some_and(|c| c < 0.0) || e.num(70).unwrap_or(0.0) as i32 & 1 == 1 {
                    off.push(i);
                }
            }
            "BLOCK" if section == "BLOCKS" => block = Some((e.text(2).unwrap_or("").trim().to_uppercase(), e.at(10).unwrap_or_default())),
            "ENDBLK" => {
                if let Some((name, base)) = block.take() {
                    r.blocks.insert(name, (base, std::mem::take(&mut inside)));
                }
            }
            "VERTEX" => {
                let list = if section == "BLOCKS" { &mut inside } else { &mut model };
                if let Some(p) = list.last_mut() {
                    p.parts.push(e);
                }
            }
            "SEQEND" | "ENDSEC" | "EOF" => {}
            _ if section == "BLOCKS" => inside.push(e),
            _ if section == "ENTITIES" => model.push(e),
            _ => {}
        }
    }
    // 図形を線と文字に直す。座標は、f32 で精度が落ちないように、左下の角からの差で保存する。
    let to = DAffine2::from_scale(DVec2::splat(unit));
    for e in &model {
        r.put(e, &to, None, 0);
    }
    if r.paths.is_empty() && r.texts.is_empty() {
        bail!("DXFの中に、読める線や文字がない");
    }
    let lo = r.paths.iter().flat_map(|p| &p.1).chain(r.texts.iter().map(|t| &t.1)).fold(DVec2::MAX, |l, p| l.min(*p));
    let origin = lo.floor();
    let local = |p: DVec2| (p - origin).as_vec2().to_array();
    let paths = r.paths.iter().map(|(l, p)| (*l, p.iter().map(|p| local(*p)).collect())).collect();
    let texts = r
        .texts
        .iter()
        .map(|(layer, at, up, text)| Label { layer: *layer, at: local(*at), size: up.length() as f32, angle: (up.to_angle().to_degrees() - 90.0) as f32, text: text.clone() })
        .collect();
    Ok((Lines { origin: origin.into(), layers: r.layers, paths, texts }, off))
}

// ---- 書き出し ----

/// DXF の値
enum Value<'a> {
    Text(&'a str),
    Number(f64),
    Count(i32),
}

fn s(v: &str) -> Value<'_> {
    Value::Text(v)
}

/// 書き出す前の、番号と値の行
struct Rows(String);

impl Rows {
    /// DXF の決まりどおり、番号と値を1行ずつ交互に書く
    fn put(&mut self, rows: &[(i32, Value)]) {
        for (code, v) in rows {
            let _ = write!(self.0, "{code:>3}\r\n");
            let _ = match v {
                Value::Text(t) => self.0.write_str(t),
                Value::Number(n) => write!(self.0, "{}", crate::text::Fixed::<4>(*n)),
                Value::Count(n) => write!(self.0, "{n}"),
            };
            self.0.push_str("\r\n");
        }
    }
    /// full バイト以上たまっていれば、文字コードを直して書き出す
    fn flush(&mut self, full: usize, out: &mut impl Write) -> std::io::Result<()> {
        if self.0.len() >= full {
            out.write_all(&SHIFT_JIS.encode(&self.0).0)?;
            self.0.clear();
        }
        Ok(())
    }
}

/// 図面1枚を DXF（R12形式、Shift_JIS）にする。長さは実寸の mm で、平面図の座標は建物の座標と一致する。
/// 古い形式なので、AutoCAD だけでなく Jw_cad など多くのソフトで開ける。
/// 街並みの図面は数百MBになるので、少しずつ文字にして out へ書く。
pub fn write(page: &Page, out: &mut impl Write) -> std::io::Result<()> {
    let k = page.scale;
    let at = |p: DVec2| (p - page.shift) * k;
    let mut names: Vec<&str> = page.layers.iter().map(|l| l.1).collect();
    names.sort_unstable();
    names.dedup();
    // 1. HEADER と TABLES：線の種類、レイヤー、文字の種類
    let mut o = Rows(String::new());
    let n = |v: f64| Value::Number(if v.abs() < 5e-5 { 0.0 } else { v });
    o.put(&[(0, s("SECTION")), (2, s("HEADER")), (9, s("$ACADVER")), (1, s("AC1009")), (9, s("$DWGCODEPAGE")), (3, s("ansi_932")), (9, s("$INSUNITS")), (70, s("4")), (0, s("ENDSEC"))]);
    o.put(&[(0, s("SECTION")), (2, s("TABLES")), (0, s("TABLE")), (2, s("LTYPE")), (70, s("3"))]);
    o.put(&[(0, s("LTYPE")), (2, s("CONTINUOUS")), (70, s("0")), (3, s("Solid line")), (72, s("65")), (73, s("0")), (40, s("0.0"))]);
    let dash = [10.0, -1.5, 1.0, -1.5].map(|d| d * k);
    o.put(&[(0, s("LTYPE")), (2, s("CENTER")), (70, s("0")), (3, s("Center ____ _ ____")), (72, s("65")), (73, s("4")), (40, n(dash.iter().map(|d: &f64| d.abs()).sum()))]);
    dash.iter().for_each(|d| o.put(&[(49, n(*d))]));
    let dash = [2.5, -1.4].map(|d| d * k);
    o.put(&[(0, s("LTYPE")), (2, s("DASHED")), (70, s("0")), (3, s("Dashed __ __ __")), (72, s("65")), (73, s("2")), (40, n(dash.iter().map(|d: &f64| d.abs()).sum()))]);
    dash.iter().for_each(|d| o.put(&[(49, n(*d))]));
    o.put(&[(0, s("ENDTAB")), (0, s("TABLE")), (2, s("LAYER")), (70, Value::Count(names.len() as i32))]);
    for name in &names {
        let color = match *name { "通り芯" => 1, "寸法" => 3, "見える線" => 8, _ => 7 };
        o.put(&[(0, s("LAYER")), (2, s(name)), (70, s("0")), (62, Value::Count(color)), (6, s("CONTINUOUS"))]);
    }
    o.put(&[(0, s("ENDTAB")), (0, s("TABLE")), (2, s("STYLE")), (70, s("1")), (0, s("STYLE")), (2, s("STANDARD")), (70, s("0")), (40, s("0.0")), (41, s("1.0")), (50, s("0.0")), (71, s("0")), (42, s("2.5")), (3, s("txt")), (4, s("extfont2"))]);
    o.put(&[(0, s("ENDTAB")), (0, s("ENDSEC")), (0, s("SECTION")), (2, s("ENTITIES"))]);
    // 2. ENTITIES：図形を1つずつ書く。番号10〜30は1つ目の点の x、y、z、11〜31は2つ目の点を表す。
    let xy = |c: i32, p: DVec2| [(c, n(p.x)), (c + 10, n(p.y)), (c + 20, s("0.0"))];
    let mut layer = "0";
    let mut marks = page.layers.iter().peekable();
    for (i, prim) in page.prims.iter().enumerate() {
        o.flush(1 << 16, out)?;
        while let Some((_, name)) = marks.next_if(|m| m.0 <= i) {
            layer = *name;
        }
        match prim {
            Prim::Line { a, b, dash, .. } => {
                o.put(&[(0, s("LINE")), (8, s(layer))]);
                match dash {
                    Dash::Chain => o.put(&[(6, s("CENTER"))]),
                    Dash::Dashed => o.put(&[(6, s("DASHED"))]),
                    Dash::Solid => {}
                }
                o.put(&xy(10, at(*a)));
                o.put(&xy(11, at(*b)));
            }
            // 文字の下を白く抜くための塗りは、線の図面では要らない
            Prim::Fill { gray, width, .. } if *gray >= 1.0 && *width == 0.0 => {}
            Prim::Fill { rings, .. } => {
                for r in rings {
                    o.put(&[(0, s("POLYLINE")), (8, s(layer)), (66, s("1")), (10, s("0.0")), (20, s("0.0")), (30, s("0.0")), (70, s("1"))]);
                    for p in r {
                        o.put(&[(0, s("VERTEX")), (8, s(layer))]);
                        o.put(&xy(10, at(*p)));
                    }
                    o.put(&[(0, s("SEQEND")), (8, s(layer))]);
                }
            }
            Prim::Circle { c, r, .. } => {
                o.put(&[(0, s("CIRCLE")), (8, s(layer))]);
                o.put(&xy(10, at(*c)));
                o.put(&[(40, n(r * k))]);
            }
            Prim::Text { at: p, size, text, anchor, angle } => {
                let p = at(*p);
                // Shift_JIS にない文字は置き換える
                let text = text.replace("m²", "㎡").replace("m³", "㎥").replace('\u{2212}', "-");
                o.put(&[(0, s("TEXT")), (8, s(layer))]);
                o.put(&xy(10, p));
                o.put(&[(40, n(size * k * 0.9)), (1, s(&text)), (50, n(*angle)), (7, s("STANDARD")), (72, Value::Count((anchor * 2.0).round() as i32))]);
                o.put(&xy(11, p));
                o.put(&[(73, s("2"))]);
            }
        }
    }
    o.put(&[(0, s("ENDSEC")), (0, s("EOF"))]);
    o.flush(0, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dxf(header: &str, blocks: &str, entities: &str) -> String {
        let rows = |s: &str| s.split_whitespace().map(|w| format!("{}\n", w.replace('_', " "))).collect::<String>();
        rows(&format!("0 SECTION 2 HEADER {header} 0 ENDSEC 0 SECTION 2 BLOCKS {blocks} 0 ENDSEC 0 SECTION 2 ENTITIES {entities} 0 ENDSEC 0 EOF"))
    }
    fn world(l: &Lines, i: usize) -> Vec<[f64; 2]> {
        l.paths[i].1.iter().map(|p| [0, 1].map(|k| ((p[k] as f64 + l.origin[k]) * 10.0).round() / 10.0)).collect()
    }

    #[test]
    fn units_blocks_arcs_and_layers_are_read() {
        let text = dxf(
            "9 $INSUNITS 70 6",
            // 原点が (1, 0) の印。1m の横線1本。
            "0 BLOCK 2 mark 10 1.0 20 0.0 0 LINE 8 0 10 1.0 20 0.0 11 2.0 21 0.0 0 ENDBLK",
            "0 LINE 8 wall 10 0 20 0 11 5 21 0
             0 INSERT 8 door 2 MARK 10 2 20 3 41 2 42 1 50 90
             0 LWPOLYLINE 8 wall 90 2 70 0 10 0 20 0 42 1 10 2 20 0
             0 ARC 8 wall 10 0 20 0 40 1 50 270 51 90",
        );
        let (l, _) = read(text.as_bytes()).unwrap();
        assert_eq!(world(&l, 0), [[0.0, 0.0], [5000.0, 0.0]]);
        // 2倍に延ばし、90度回して (2, 3) に置く
        assert_eq!(world(&l, 1), [[2000.0, 3000.0], [2000.0, 5000.0]]);
        assert_eq!(l.layers[l.paths[1].0 as usize], "door", "レイヤー0は置いた側のレイヤーになる");
        // 膨らみ1は半円。左から右へ進むと下に膨らむ。
        let half = world(&l, 2);
        assert!(half.iter().any(|p| p[1] == -1000.0) && half.iter().all(|p| p[1] <= 0.0));
        let arc = world(&l, 3);
        assert!(arc.iter().any(|p| p[0] == 1000.0) && arc.iter().all(|p| p[0] >= -0.1));
    }

    #[test]
    fn splines_and_text_codes() {
        let e = Entity { kind: "SPLINE".into(), values: vec![], parts: vec![] };
        let v = |c: i32, x: f64| (c, x.to_string());
        let mut values = vec![v(71, 2.0)];
        values.extend([0.0, 0.0, 0.0, 1.0, 1.0, 1.0].map(|k| v(40, k)));
        // 重み √2/2 の2次曲線は四半円になる
        for (p, w) in [([1.0, 0.0], 1.0), ([1.0, 1.0], 0.5f64.sqrt()), ([0.0, 1.0], 1.0)] {
            values.extend([v(10, p[0]), v(20, p[1]), v(41, w)]);
        }
        let p = spline(&Entity { values, ..e });
        assert!(p.len() > 10 && p.iter().all(|p| (p.length() - 1.0).abs() < 1e-9));
        assert_eq!(plain(r"{\fMS Gothic|b0;居間}\P%%c90 \U+53F0"), "居間\nφ90 台");
    }

    #[test]
    fn sheet_survives_a_round_trip_in_shift_jis() {
        let shift = DVec2::new(50.0, 40.0);
        let prims = vec![
            Prim::Line { a: shift, b: shift + DVec2::new(91.0, 0.0), width: 0.1, dash: Dash::Chain },
            Prim::Text { at: shift + 10.0, size: 3.0, text: "居間 12.5 m²".into(), anchor: 0.0, angle: 90.0 },
            Prim::Fill { rings: vec![vec![shift, shift + DVec2::X * 5.0, shift + 5.0]], gray: 0.7, width: 0.4 },
        ];
        let page = Page { size: DVec2::new(420.0, 297.0), title: "平面図".into(), scale: 100.0, prims, shift, layers: vec![(0, "通り芯"), (1, "文字"), (2, "切り口")] };
        let mut bytes = vec![];
        write(&page, &mut bytes).unwrap();
        assert!(std::str::from_utf8(&bytes).is_err(), "日本語は Shift_JIS で書く");
        let (l, _) = read(&bytes).unwrap();
        assert_eq!(world(&l, 0), [[0.0, 0.0], [9100.0, 0.0]]);
        assert_eq!(l.layers[l.paths[1].0 as usize], "切り口");
        assert_eq!(world(&l, 1), [[0.0, 0.0], [500.0, 0.0], [500.0, 500.0], [0.0, 0.0]]);
        assert_eq!((l.texts[0].text.as_str(), l.texts[0].angle.round()), ("居間 12.5 ㎡", 90.0));
    }

    #[test]
    fn broken_files_are_refused() {
        for b in [&b"AutoCAD Binary DXF\r\n"[..], b"AC1032....", b"hello", b"", b"0\nSECTION\n2\nENTITIES\n0\nEOF\n"] {
            assert!(read(b).is_err());
        }
    }
}
