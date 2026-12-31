//! STEP（IFC のファイル形式）の解析。
//! 大きなファイルでもメモリを使いすぎないように、各行の位置だけを記録し、中身は使うときに読む。

use anyhow::{Result, bail};
use std::collections::HashMap;

/// STEP の行の番号（#123 の 123）
pub type Ref = u32;

/// 引数1つの値。num や text などの関数は、型の付いた値なら中身を取り出し、種類が合わなければ None を返す。
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Ref(Ref),
    Num(f64),
    Text(String),
    Enum(String),
    List(Vec<Val>),
    /// IFCLABEL('...') のように、型の付いた値
    Typed(String, Vec<Val>),
    Null,
}

impl Val {
    pub fn num(&self) -> Option<f64> {
        match self {
            Val::Num(v) => Some(*v),
            Val::Typed(_, v) => v.first()?.num(),
            _ => None,
        }
    }
    pub fn link(&self) -> Option<Ref> {
        if let Val::Ref(r) = self { Some(*r) } else { None }
    }
    pub fn text(&self) -> Option<&str> {
        match self {
            Val::Text(s) | Val::Enum(s) => Some(s),
            Val::Typed(_, v) => v.first()?.text(),
            _ => None,
        }
    }
    pub fn list(&self) -> &[Val] {
        if let Val::List(v) = self { v } else { &[] }
    }
    pub fn links(&self) -> Vec<Ref> {
        self.list().iter().filter_map(Val::link).collect()
    }
    pub fn nums(&self) -> Vec<f64> {
        self.list().iter().filter_map(Val::num).collect()
    }
}

/// 1行の内容
pub struct Row {
    /// 大文字の種類の名前
    pub name: String,
    args: Vec<Val>,
}

static NULL: Val = Val::Null;

impl Row {
    /// i 番目の引数（0 から数える）。足りなければ Null とみなし、古い版や省略のあるファイルも読めるようにする。
    pub fn at(&self, i: usize) -> &Val {
        self.args.get(i).unwrap_or(&NULL)
    }
    pub fn link(&self, i: usize) -> Option<Ref> {
        self.at(i).link()
    }
    pub fn num(&self, i: usize) -> Option<f64> {
        self.at(i).num()
    }
    pub fn text(&self, i: usize) -> Option<&str> {
        self.at(i).text().filter(|s| !s.is_empty())
    }
}

/// 読み込んだファイル。rows は、行の番号から、中身のバイトの範囲を引く表。
pub struct File {
    bytes: Vec<u8>,
    rows: HashMap<Ref, (usize, usize)>,
    /// 種類ごとの行の番号
    kinds: HashMap<String, Vec<Ref>>,
}

impl File {
    #[cfg(test)]
    pub fn parse(bytes: Vec<u8>) -> Result<File> {
        File::parse_watched(bytes, &|_| Ok(()))
    }

    /// ファイル全体を読む。各行の中身は、使うときに読む。
    /// 読み終えた割合を told に渡しながら読む。told が失敗を返したら、そこでやめる。
    pub fn parse_watched(bytes: Vec<u8>, told: &dyn Fn(f64) -> Result<()>) -> Result<File> {
        if !bytes.trim_ascii_start().starts_with(b"ISO-10303-21") {
            bail!("IFC（STEP形式）のファイルではない。ifcZIP や ifcXML は、IFC に保存し直してください");
        }
        let (mut rows, mut kinds) = (HashMap::new(), HashMap::<String, Vec<Ref>>::new());
        let n = bytes.len();
        let (mut i, mut next) = (0, 0);
        // 1周で1行を処理する。前の空白とコメントを飛ばし、; までを切り出してから、「#番号=種類(」の部分だけを読む。
        // 文字列とコメントの中の記号を区切りと取り違えないように、; までを順にたどる
        while i < n {
            if i >= next {
                told(i as f64 / n as f64)?;
                next = i + (n / 100).max(1 << 20);
            }
            while i < n && (bytes[i].is_ascii_whitespace() || bytes[i..].starts_with(b"/*")) {
                if bytes[i] == b'/' {
                    // 閉じられていないコメントは、ファイルの終わりまで続くとみなす
                    i = bytes[i + 2..].windows(2).position(|w| w == b"*/").map_or(n, |k| i + 2 + k + 2);
                } else {
                    i += 1;
                }
            }
            let start = i;
            while i < n && bytes[i] != b';' {
                match bytes[i] {
                    b'\'' => {
                        i += 1;
                        while i < n && bytes[i] != b'\'' {
                            i += 1;
                        }
                        i += 1;
                    }
                    b'/' if bytes.get(i + 1) == Some(&b'*') => {
                        i += 2;
                        while i + 1 < n && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                            i += 1;
                        }
                        i += 2;
                    }
                    _ => i += 1,
                }
            }
            let row = &bytes[start..i.min(n)];
            i += 1;
            if row.first() != Some(&b'#') {
                continue;
            }
            let Some(eq) = row.iter().position(|b| *b == b'=') else { continue };
            let Some(id) = std::str::from_utf8(&row[1..eq]).ok().and_then(|s| s.trim().parse::<Ref>().ok()) else { continue };
            let open = row.iter().position(|b| *b == b'(').unwrap_or(row.len());
            if open <= eq {
                continue;
            }
            let name = String::from_utf8_lossy(&row[eq + 1..open]).trim().to_uppercase();
            kinds.entry(name).or_default().push(id);
            rows.insert(id, (start + eq + 1, start + row.len()));
        }
        if rows.is_empty() {
            bail!("IFC の中身が空か、途中で切れている");
        }
        Ok(File { bytes, rows, kinds })
    }

    /// 番号の行を読み取る。なければ None。
    pub fn row(&self, id: Ref) -> Option<Row> {
        let (a, b) = *self.rows.get(&id)?;
        let mut p = Parser { s: &self.bytes[a..b], i: 0 };
        match p.value()? {
            Val::Typed(name, args) => Some(Row { name, args }),
            _ => None,
        }
    }

    /// 含まれる種類の名前。順番は決まっていない。
    pub fn kinds(&self) -> impl Iterator<Item = &str> {
        self.kinds.keys().map(String::as_str)
    }

    /// 種類の名前（大文字）が kind の行の番号。ファイルに出てきた順に並ぶ。
    pub fn of(&self, kind: &str) -> &[Ref] {
        self.kinds.get(kind).map_or(&[], Vec::as_slice)
    }
}

/// 1行の文字を先頭から読み取る。i は、次に読む位置。
struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    /// 空白とコメントを飛ばして、次の文字を見る
    fn peek(&mut self) -> Option<u8> {
        loop {
            let c = *self.s.get(self.i)?;
            if c.is_ascii_whitespace() {
                self.i += 1;
            } else if c == b'/' && self.s.get(self.i + 1) == Some(&b'*') {
                self.i += 2;
                while self.i + 1 < self.s.len() && &self.s[self.i..self.i + 2] != b"*/" {
                    self.i += 1;
                }
                self.i += 2;
            } else {
                return Some(c);
            }
        }
    }

    fn take(&mut self, f: impl Fn(u8) -> bool) -> &str {
        let a = self.i;
        while self.s.get(self.i).is_some_and(|c| f(*c)) {
            self.i += 1;
        }
        std::str::from_utf8(&self.s[a..self.i]).unwrap_or("")
    }

    /// かっこで囲まれた値の並び
    fn list(&mut self) -> Option<Vec<Val>> {
        self.i += 1;
        let mut v = vec![];
        loop {
            match self.peek()? {
                b')' => {
                    self.i += 1;
                    return Some(v);
                }
                b',' => self.i += 1,
                _ => v.push(self.value()?),
            }
        }
    }

    /// 値を1つ読む
    fn value(&mut self) -> Option<Val> {
        match self.peek()? {
            b'#' => {
                self.i += 1;
                Some(Val::Ref(self.take(|c| c.is_ascii_digit()).parse().ok()?))
            }
            b'$' | b'*' => {
                self.i += 1;
                Some(Val::Null)
            }
            b'(' => Some(Val::List(self.list()?)),
            b'\'' => {
                let mut raw = vec![];
                self.i += 1;
                while let Some(c) = self.s.get(self.i) {
                    self.i += 1;
                    if *c == b'\'' {
                        if self.s.get(self.i) != Some(&b'\'') {
                            break;
                        }
                        self.i += 1;
                    }
                    raw.push(*c);
                }
                Some(Val::Text(decode(&raw)))
            }
            b'.' => {
                self.i += 1;
                let name = self.take(|c| c != b'.').to_uppercase();
                self.i += 1;
                Some(Val::Enum(name))
            }
            b'"' => {
                self.i += 1;
                self.take(|c| c != b'"');
                self.i += 1;
                Some(Val::Null)
            }
            c if c.is_ascii_digit() || c == b'-' || c == b'+' => {
                let v: f64 = self.take(|c| c.is_ascii_digit() || b"+-.eE".contains(&c)).trim_start_matches('+').parse().ok()?;
                v.is_finite().then_some(Val::Num(v))
            }
            c if c.is_ascii_alphabetic() => {
                let name = self.take(|c| c.is_ascii_alphanumeric() || c == b'_').to_uppercase();
                (self.peek()? == b'(').then(|| self.list()).flatten().map(|v| Val::Typed(name, v))
            }
            _ => None,
        }
    }
}

/// \X2\ などの書き方を文字に戻す
fn decode(raw: &[u8]) -> String {
    // 規格に反して UTF-8 や Shift_JIS をそのまま書くソフトもある
    let s = match std::str::from_utf8(raw) {
        Ok(s) => s.to_owned(),
        Err(_) => encoding_rs::SHIFT_JIS.decode(raw).0.into_owned(),
    };
    if !s.contains('\\') {
        return s;
    }
    let mut out = String::new();
    let mut rest = s.as_str();
    while let Some(k) = rest.find('\\') {
        out += &rest[..k];
        rest = &rest[k..];
        let wide = |tag: &str, n: usize| -> Option<(String, usize)> {
            let body = rest.strip_prefix(tag)?;
            let end = body.find("\\X0\\")?;
            let codes: Vec<u32> = body.as_bytes()[..end].chunks(n).filter_map(|c| u32::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok()).collect();
            let text = if n == 4 {
                String::from_utf16_lossy(&codes.iter().map(|c| *c as u16).collect::<Vec<_>>())
            } else {
                codes.into_iter().filter_map(char::from_u32).collect()
            };
            Some((text, tag.len() + end + 4))
        };
        if let Some((t, n)) = wide("\\X2\\", 4).or_else(|| wide("\\X4\\", 8)) {
            out += &t;
            rest = &rest[n..];
        } else if let Some(h) = rest.strip_prefix("\\X\\").and_then(|b| b.get(..2)).and_then(|h| u8::from_str_radix(h, 16).ok()) {
            out.push(h as char);
            rest = &rest[5..];
        } else if let Some(c) = rest.strip_prefix("\\S\\").and_then(|b| b.chars().next()) {
            out.extend(char::from_u32(c as u32 + 128));
            rest = &rest[3 + c.len_utf8()..];
        } else if rest.starts_with("\\\\") {
            out.push('\\');
            rest = &rest[2..];
        } else {
            out.push('\\');
            rest = &rest[1..];
        }
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_with_strings_comments_and_nested_lists() {
        let text = "ISO-10303-21;\nHEADER;\nENDSEC;\nDATA;\n#1= IFCWALL('a;b''c',$,'\\X2\\58C1\\X0\\ A\\X\\B2',(1.,-2.5E-1,(#2,#3)),.T.,IFCLABEL('x'),*);\n/* #9=IFCDOOR(); */ #2=ifcdoor(#1);\nENDSEC;\nEND-ISO-10303-21;\n";
        let f = File::parse(text.into()).unwrap();
        let r = f.row(1).unwrap();
        assert_eq!((r.name.as_str(), r.text(0), r.text(2)), ("IFCWALL", Some("a;b'c"), Some("壁 A²")));
        assert_eq!(r.at(3).nums(), [1.0, -0.25]);
        assert_eq!(r.at(3).list()[2].links(), [2, 3]);
        assert_eq!((r.text(4), r.text(5), r.at(6)), (Some("T"), Some("x"), &Val::Null));
        assert_eq!(f.of("IFCDOOR"), [2]);
        assert!(f.row(9).is_none());
        assert!(File::parse(b"PK\x03\x04".to_vec()).is_err());
        assert!(File::parse(b"ISO-10303-21;\nDATA;\n".to_vec()).is_err());
    }

    /// 閉じられていないコメントがあっても異常終了せず、その前の行は読める
    #[test]
    fn unclosed_comments_end_with_the_file() {
        for end in ["/*", "/* x", "/* x *", "/*/", " \n/* x"] {
            assert!(File::parse(format!("ISO-10303-21;{end}").into()).is_err(), "{end}");
            let f = File::parse(format!("ISO-10303-21;\n#1=IFCWALL('a');{end}").into()).unwrap();
            assert_eq!((f.rows.len(), f.row(1).unwrap().text(0)), (1, Some("a")), "{end}");
        }
        let f = File::parse(b"ISO-10303-21;/**//* a */ /***/#1=IFCWALL('a');/* b */".to_vec()).unwrap();
        assert_eq!(f.of("IFCWALL"), [1]);
    }
}
