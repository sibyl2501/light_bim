//! 建物のファイルへの書き込み。編集を待たせないように、別のスレッドで順番に行う。
//!
//! 書けなかった変更は捨てず、書けるまで順番を保って待たせる。その間に終了しても失わないように、
//! 待っている変更は「建物.lbim.pending」に控えておき、次に開いたときに書き込む。
//!
//! SQLite は、変更をまず隣の「建物.lbim-wal」に書き、後で本体にまとめる。まとめる前に本体だけを写すと、
//! 写しには変更が入らない。そのため、編集が止まるたびに本体へまとめ、本体だけでも中身がそろうようにする。

use crate::doc::{Body, Change, Element, Id, Item};
use anyhow::{Context, Result, anyhow, bail};
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use rayon::prelude::*;
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufWriter, Read};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// ファイルの形式のバージョン。前のバージョンで読めなくなる変更（項目の種類の追加など）をしたら増やす。
pub const FORMAT: i64 = 15;
/// 開いたファイルに付ける形式のバージョン。新しい形式で加えた内容（`version`）を書くまでは、前のバージョンの LightBIM でも開ける。
const BASE: i64 = 9;

/// 内容を読める最も古い形式。それより前のバージョンでは、読めないか、保存し直すと失われる。
/// 形式10は道路や水辺の部品と敷地の出典や説明、形式11は平面に描く線、形式12は仕上げの「発光面」、
/// 形式13は店舗や施設の部品と、道路、橋、植栽の区画、形式14は部材の動きと昼白色の照明、
/// 形式15は階段の段数の指定を加えた。
fn version(i: &Item) -> i64 {
    // 仕上げ「発光面」の番号
    const GLOW: u8 = 41;
    match i {
        // Rust の文法：パターンの中の steps: 1.. は「1以上」、| は「または」、最後の .. は「ほかの項目は何でもよい」
        Item::Element(Element { body: Body::Stair { steps: 1.., .. } | Body::Spiral { steps: 1.., .. }, .. }) => 15,
        Item::Motion(_) => 14,
        Item::Type(t) if t.part.is_some_and(crate::parts::Part::latest) => 14,
        Item::Type(t) if t.part.is_some_and(crate::parts::Part::newest) => 13,
        Item::Type(t) if t.finish == GLOW || t.inner == GLOW => 12,
        Item::Type(t) if t.role == crate::doc::Role::Line => 11,
        Item::Element(e) if e.is_line() => 11,
        Item::Type(t) if t.part.is_some_and(crate::parts::Part::later) => 10,
        Item::Site(s) if !(s.note.is_empty() && s.file.is_empty() && s.project.is_empty()) => 10,
        _ => BASE,
    }
}

/// 1回分の変更の JSON がこの大きさ（バイト）以上なら、履歴には圧縮して書く。
/// 圧縮した分は文字列ではなくバイト列になる。形式のバージョンは上げない。前のバージョンでも建物は開けて、
/// その操作を元に戻すときだけ「読めない」というエラーになり、内容は変わらない。
const LARGE: usize = 64 << 10;
/// 圧縮するときに、まとめて1つにする変更の数。分けておくと、書くときも元に戻すときも並列に処理できる。
const PART: usize = 2048;

/// 書けないときに、やり直すまでの間隔
const RETRY: Duration = Duration::from_millis(400);
/// 編集が止まってから、変更を本体のファイルへまとめるまでの時間
const SETTLE: Duration = Duration::from_millis(if cfg!(test) { 100 } else { 5000 });
/// 終了するときに、書けるのを待つ時間の上限
const LAST: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 8 });

/// 1回分の変更。history の位置を cursor にする。label が None なら Undo/Redo。
#[derive(Clone, Serialize, Deserialize)]
pub struct Record {
    /// 画面側の処理と共有し、大きな変更でも写しを作らない
    pub changes: Arc<Vec<Change>>,
    pub label: Option<String>,
    pub cursor: i64,
    pub next: Id,
}

/// 編集の側から、保存するスレッドへ送る依頼
pub enum Message {
    Apply(Record),
    Load { seq: i64, reply: Sender<Result<Vec<Change>>> },
    Copy { to: PathBuf, reply: Sender<Result<()>> },
    /// 隠している分類と符号。編集ではないので、履歴には残さない。
    Hide(u32, Vec<Id>),
}

/// 保存できていないときの理由。保存できたら None に戻る。
pub type Status = Arc<Mutex<Option<String>>>;

/// まだ書いていない変更の控え
#[derive(Serialize, Deserialize)]
struct Pending {
    /// 控えたときの、ファイルに書き終えた回数。合わなければ、控えは古い。
    writes: i64,
    records: Vec<Record>,
}

/// 控えのファイルの場所。建物のファイル名の後ろに .pending を付ける。
fn pending_path(path: &Path) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(".pending");
    p.into()
}

/// meta の表から整数を1つ読む。なければ None。
fn meta(db: &Connection, key: &str) -> rusqlite::Result<Option<i64>> {
    db.query_row("SELECT value FROM meta WHERE key = ?", [key], |r| r.get(0)).optional()
}

/// meta の表で、隠している符号に付ける名前の始まり
const VEIL: &str = "veil:";

/// 隠している分類（ビットの並び）と符号を保存する。前の内容は消し、一度にすべて書き換える。
fn hide(db: &mut Connection, roles: u32, types: &[Id]) -> rusqlite::Result<()> {
    let tx = db.transaction()?;
    tx.execute("DELETE FROM meta WHERE key = 'hidden' OR key LIKE 'veil:%'", [])?;
    if roles != 0 {
        tx.execute("INSERT INTO meta VALUES ('hidden', ?)", [roles])?;
    }
    for t in types {
        tx.execute("INSERT INTO meta VALUES (?, 1)", [format!("{VEIL}{t}")])?;
    }
    tx.commit()
}

/// 前に開いていたときに隠していた、分類と符号
pub fn hidden(db: &Connection) -> rusqlite::Result<(u32, Vec<Id>)> {
    let mut q = db.prepare("SELECT key FROM meta WHERE key LIKE 'veil:%'")?;
    let mut types: Vec<Id> = q.query_map([], |r| r.get::<_, String>(0))?.filter_map(|k| k.ok()?.strip_prefix(VEIL)?.parse().ok()).collect();
    types.sort_unstable();
    Ok((meta(db, "hidden")?.unwrap_or(0) as u32, types))
}

/// ファイルを使っている間、ほかの画面で開けないようにする印。閉じるか、異常終了すれば自動で外れる。
pub struct Lock {
    _file: File,
}

impl Lock {
    /// ファイルを、この画面だけで使う印を付ける。すでに別の画面で開いていれば失敗する。
    pub fn take(path: &Path) -> Result<Lock> {
        // 建物の隣に余分なファイルを作らないように、一時フォルダに、場所から決まる名前で置く
        let dir = std::env::temp_dir().join("light-bim-locks");
        std::fs::create_dir_all(&dir)?;
        let name = path.file_name().context("ファイルの名前がない")?;
        let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let full = std::fs::canonicalize(path).or_else(|_| std::fs::canonicalize(parent).map(|p| p.join(name)))?;
        let key = full.as_os_str().as_encoded_bytes().iter().fold(0xCBF2_9CE4_8422_2325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01B3));
        let file = File::options().create(true).truncate(false).write(true).open(dir.join(format!("{key:016x}.lock")))?;
        match file.try_lock() {
            Ok(()) => Ok(Lock { _file: file }),
            Err(std::fs::TryLockError::WouldBlock) => bail!("「{}」は、ほかの LightBIM で開いています。変更が失われないように、先にそちらを閉じてください", name.to_string_lossy()),
            // 排他の仕組みがない場所では、開けなくなるのを避けるため、印を付けずに開く
            Err(std::fs::TryLockError::Error(_)) => Ok(Lock { _file: file }),
        }
    }
}

/// 形式を確かめて、書き込める状態で開く。控えがあれば、先に書き込む。
pub fn open(path: &Path) -> Result<Connection> {
    let mut db = connect(path)?;
    db.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA cache_size = -8192;
         CREATE TABLE IF NOT EXISTS items (id INTEGER PRIMARY KEY, json TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS history (seq INTEGER PRIMARY KEY, label TEXT NOT NULL, changes TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value INTEGER NOT NULL);",
    )
    .with_context(|| format!("{} に書き込めない", path.display()))?;
    // 開いただけでは、前のバージョンで読めなくしない
    if db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? < BASE {
        db.pragma_update(None, "user_version", BASE)?;
    }
    recover(&mut db, path)?;
    Ok(db)
}

/// 操作の履歴を消して、ファイルを小さくする。街並みのように、コマンドで組み立てたばかりのファイルに使う。
/// 組み立てる途中には戻れなくなるが、開いた後の操作は、これまでどおり元に戻せる。
pub fn forget(path: &Path) -> Result<()> {
    let db = connect(path)?;
    db.execute_batch("DELETE FROM history; INSERT OR REPLACE INTO meta VALUES ('cursor', 0); VACUUM;")?;
    Ok(())
}

/// 形式を確かめて開く。書き込みはしない。
pub fn connect(path: &Path) -> Result<Connection> {
    let db = Connection::open(path).with_context(|| format!("{} を開けない", path.display()))?;
    // 長く待つと、その間は保存できていないことを知らせられない
    db.busy_timeout(RETRY)?;
    let strange = || format!("{} は LightBIM のファイルではない", path.display());
    let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0)).with_context(strange)?;
    let (tables, ours): (i64, i64) = db
        .query_row("SELECT COUNT(*), COALESCE(SUM(name IN ('items', 'history', 'meta')), 0) FROM sqlite_master WHERE type = 'table'", [], |r| Ok((r.get(0)?, r.get(1)?)))
        .with_context(strange)?;
    if tables > 0 && ours < 3 {
        bail!(strange());
    }
    // 作ったばかりのファイルは0バイト。表がないのに大きさがあれば、中身が隣の -wal にあるまま、本体だけを写したもの。
    // 開くと空の建物になり、元のデータが失われたように見えるので、開かずに理由を伝える。
    if tables == 0 && db.query_row("PRAGMA page_count", [], |r| r.get::<_, i64>(0))? > 0 {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        bail!("「{name}」には建物のデータが入っていません。古い版で編集した建物を、付属の「-wal」のファイルなしでコピーした可能性があります。元のファイルを開き、「ファイル」の「写しを保存」でコピーし直してください");
    }
    if version > FORMAT {
        bail!("このファイルは、新しいバージョンの LightBIM で作られています（形式 {version}、このバージョンで読めるのは {FORMAT} まで）。「LightBIM_内部」フォルダを新しいものに差し替えてください");
    }
    Ok(db)
}

/// 前回、ファイルに書けないまま終わった変更（控え）があれば、書き戻す
fn recover(db: &mut Connection, path: &Path) -> Result<()> {
    let file = pending_path(path);
    let Ok(text) = std::fs::read(&file) else { return Ok(()) };
    let kept = || file.with_extension("pending-old");
    let Ok(p) = serde_json::from_slice::<Pending>(&text) else {
        // 読めない控えは消さずに残し、次からは読まない
        let _ = std::fs::rename(&file, kept());
        return Ok(());
    };
    let done = meta(db, "writes")?.unwrap_or(0) - p.writes;
    // 途中まで書けていれば、残りだけを書く。回数が合わない控えは、古いので使わない。
    if (0..=p.records.len() as i64).contains(&done) {
        for r in &p.records[done as usize..] {
            write(db, r).context("前回保存できなかった変更を書き込めない")?;
        }
    }
    let _ = std::fs::remove_file(&file);
    Ok(())
}

/// 隣の -wal にある変更を、すべて本体のファイルへまとめる。ほかの処理が読んでいて終わらなければ false。
fn settle(db: &Connection) -> bool {
    db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get::<_, i64>(0)).is_ok_and(|busy| busy == 0)
}

/// 保存のスレッドの本体。書けない間は控えに残し、書けるまでやり直す。
pub fn write_loop(mut db: Connection, path: PathBuf, rx: Receiver<Message>, status: &Status) {
    let mut queue: VecDeque<Message> = VecDeque::new();
    let mut closing: Option<Instant> = None;
    // 控えに入っている変更の数
    let mut noted = 0;
    // 本体へまとめていない変更があるかもしれないか。前回の異常終了で残った分もあるので、開いた後にも1度まとめる。
    let mut loose = true;
    loop {
        // 送られてきた分を受け取る。書けていない間は、次に試すまで待ちながら受け取る。
        let stuck = status.lock().unwrap().is_some();
        if closing.is_none() {
            let first = if queue.is_empty() && loose {
                rx.recv_timeout(SETTLE)
            } else if queue.is_empty() {
                rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else if stuck {
                rx.recv_timeout(RETRY)
            } else {
                Err(RecvTimeoutError::Timeout)
            };
            match first {
                Ok(m) => queue.push_back(m),
                Err(RecvTimeoutError::Timeout) if queue.is_empty() => loose = !settle(&db),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => closing = Some(Instant::now()),
            }
            loop {
                match rx.try_recv() {
                    Ok(m) => queue.push_back(m),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        closing.get_or_insert_with(Instant::now);
                        break;
                    }
                }
            }
        } else if stuck {
            std::thread::sleep(RETRY);
        }
        while let Some(m) = queue.pop_front() {
            loose |= matches!(m, Message::Apply(_) | Message::Hide(..));
            match m {
                Message::Apply(r) => match write(&mut db, &r) {
                    Ok(()) => {
                        if status.lock().unwrap().take().is_some() && queue.is_empty() {
                            let _ = std::fs::remove_file(pending_path(&path));
                            noted = 0;
                        }
                    }
                    Err(e) => {
                        *status.lock().unwrap() = Some(format!("保存できません（{e}）。保存できるまで自動でやり直します"));
                        queue.push_front(Message::Apply(r));
                        break;
                    }
                },
                Message::Load { seq, reply } => {
                    let read = || -> Result<Vec<Change>> {
                        let v: Value = db.query_row("SELECT changes FROM history WHERE seq = ?", [seq], |r| r.get(0))?;
                        unpack(v)
                    };
                    let _ = reply.send(read());
                }
                Message::Copy { to, reply } => {
                    let _ = reply.send(copy(&db, &to));
                }
                // 書けなくても、失うのは表示の状態だけなので、やり直さない
                Message::Hide(roles, types) => drop(hide(&mut db, roles, &types)),
            }
        }
        if noted > 0 && queue.is_empty() {
            let _ = std::fs::remove_file(pending_path(&path));
            noted = 0;
        }
        if !queue.is_empty() {
            // 書けない間に頼まれた読み出しは、画面を待たせないように、すぐに失敗を返す
            queue.retain(|m| match m {
                Message::Apply(_) | Message::Hide(..) => true,
                Message::Load { reply, .. } => {
                    let _ = reply.send(Err(refused()));
                    false
                }
                Message::Copy { reply, .. } => {
                    let _ = reply.send(Err(refused()));
                    false
                }
            });
            if queue.len() != noted && note(&db, &path, &queue).is_ok() {
                noted = queue.len();
            }
        }
        match closing {
            Some(_) if queue.is_empty() => return,
            // 控えが残っていれば、次に開いたときに書き込まれる
            Some(t) if t.elapsed() > LAST => return,
            _ => {}
        }
    }
}

pub fn refused() -> anyhow::Error {
    anyhow!("前の変更を保存できていないため、今は実行できません")
}

/// 書けていない変更を控える
fn note(db: &Connection, path: &Path, queue: &VecDeque<Message>) -> Result<()> {
    let records = queue.iter().filter_map(|m| if let Message::Apply(r) = m { Some(r.clone()) } else { None }).collect();
    let p = Pending { writes: meta(db, "writes")?.unwrap_or(0), records };
    let (to, tmp) = (pending_path(path), path.with_extension("pending-tmp"));
    std::fs::write(&tmp, serde_json::to_vec(&p)?)?;
    std::fs::rename(&tmp, &to)?;
    Ok(())
}

/// 建物のファイルの写しを作る。VACUUM INTO を使うので、使っていない領域は写らない。
fn copy(db: &Connection, to: &Path) -> Result<()> {
    // 途中で失敗しても元のファイルを残せるように、別名で作ってから置き換える
    let tmp = to.with_extension("lbim-tmp");
    let _ = std::fs::remove_file(&tmp);
    db.execute("VACUUM INTO ?", [tmp.to_string_lossy()])?;
    std::fs::rename(&tmp, to)?;
    Ok(())
}

/// 履歴に書く値にする。大きな変更は PART 個ずつ JSON にして圧縮し、
/// 「長さ（4バイト）、中身」の順につなぐ。
/// 先に長さを数えて、小さな変更では必要な分だけの領域を使い、大きな変更では JSON の全体をメモリに置かない。
fn pack(changes: &[Change]) -> Result<Value> {
    struct Count(usize);
    impl std::io::Write for Count {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0 += b.len();
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut n = Count(0);
    serde_json::to_writer(&mut n, changes)?;
    if n.0 >= LARGE {
        let parts: Vec<Vec<u8>> = changes
            .par_chunks(PART)
            .map(|c| {
                let mut out = BufWriter::with_capacity(LARGE, ZlibEncoder::new(vec![], Compression::fast()));
                serde_json::to_writer(&mut out, c)?;
                Ok(out.into_inner().map_err(|e| e.into_error())?.finish()?)
            })
            .collect::<Result<_>>()?;
        return Ok(Value::Blob(parts.iter().flat_map(|p| [&(p.len() as u32).to_le_bytes(), p.as_slice()].concat()).collect()));
    }
    let mut out = Vec::with_capacity(n.0);
    serde_json::to_writer(&mut out, changes)?;
    Ok(Value::Text(String::from_utf8(out)?))
}

/// 履歴の値を変更の一覧に戻す
fn unpack(v: Value) -> Result<Vec<Change>> {
    match v {
        Value::Text(json) => Ok(serde_json::from_str(&json)?),
        Value::Blob(packed) => {
            let (mut parts, mut rest) = (vec![], packed.as_slice());
            while let Some((n, after)) = rest.split_first_chunk() {
                let (part, next) = after.split_at_checked(u32::from_le_bytes(*n) as usize).context("履歴が途中で切れている")?;
                parts.push(part);
                rest = next;
            }
            let read = |part: &&[u8]| -> Result<Vec<Change>> {
                let mut json = vec![];
                ZlibDecoder::new(*part).read_to_end(&mut json)?;
                Ok(serde_json::from_slice(&json)?)
            };
            Ok(parts.par_iter().map(read).collect::<Result<Vec<_>>>()?.into_iter().flatten().collect())
        }
        _ => bail!("履歴の内容が正しくない"),
    }
}

/// 1回の操作を、履歴と一緒に1つのまとまり（トランザクション）として書く
fn write(db: &mut Connection, r: &Record) -> Result<()> {
    let tx = db.transaction()?;
    // 元に戻しても、履歴には新しい内容が残るので、形式のバージョンは下げない
    let need = r.changes.iter().filter_map(|c| c.after.as_ref()).map(version).max().unwrap_or(BASE);
    if need > BASE && need > tx.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? {
        tx.pragma_update(None, "user_version", need)?;
    }
    {
        let mut put = tx.prepare_cached("INSERT OR REPLACE INTO items VALUES (?, ?)")?;
        let mut del = tx.prepare_cached("DELETE FROM items WHERE id = ?")?;
        for c in r.changes.iter() {
            match &c.after {
                Some(i) => put.execute(params![c.id, serde_json::to_string(i)?])?,
                None => del.execute([c.id])?,
            };
        }
        if let Some(label) = &r.label {
            tx.execute("DELETE FROM history WHERE seq >= ?", [r.cursor])?;
            tx.execute("INSERT INTO history VALUES (?, ?, ?)", params![r.cursor, label, pack(&r.changes)?])?;
        }
        let writes = meta(&tx, "writes")?.unwrap_or(0) + 1;
        tx.execute("INSERT OR REPLACE INTO meta VALUES ('cursor', ?), ('next', ?), ('writes', ?)", params![r.cursor, r.next, writes])?;
    }
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::{Doc, Item, Level};

    fn level(name: &str) -> Option<Item> {
        Some(Item::Level(Level { name: name.into(), z: 0.0 }))
    }
    fn names(d: &Doc) -> Vec<String> {
        d.data.levels.values().map(|l| l.name.clone()).collect()
    }
    /// 隠したレイヤーは開き直しても残り、履歴には入らない
    #[test]
    fn hidden_layers_are_kept_with_the_building() {
        let p = std::env::temp_dir().join(format!("light-bim-hidden-{}.lbim", std::process::id()));
        let _ = std::fs::remove_file(&p);
        let mut d = Doc::open(&p).unwrap();
        assert_eq!(d.veil, (0, vec![]));
        add(&mut d, "1階");
        d.keep_hidden(5, vec![7, 12]);
        drop(d);
        let mut d = Doc::open(&p).unwrap();
        assert_eq!(d.veil, (5, vec![7, 12]));
        d.keep_hidden(0, vec![]);
        d.travel(false).unwrap();
        assert!(names(&d).is_empty());
        drop(d);
        assert_eq!(Doc::open(&p).unwrap().veil, (0, vec![]));
    }

    #[test]
    fn a_built_file_can_drop_its_history() {
        let p = std::env::temp_dir().join(format!("light-bim-forget-{}.lbim", std::process::id()));
        let _ = std::fs::remove_file(&p);
        let mut d = Doc::open(&p).unwrap();
        add(&mut d, "1階");
        add(&mut d, "2階");
        drop(d);
        forget(&p).unwrap();
        let mut d = Doc::open(&p).unwrap();
        assert_eq!(names(&d), ["1階", "2階"]);
        assert!(d.undo_label().is_none());
        // 開いた後の操作は、元に戻せる
        add(&mut d, "3階");
        d.travel(false).unwrap();
        assert_eq!(names(&d), ["1階", "2階"]);
        drop(d);
        let _ = std::fs::remove_file(&p);
    }
    /// 大きな変更は圧縮して書き、開き直しても、元に戻す操作とやり直しで同じ内容になる。圧縮していない前の履歴も読める。
    #[test]
    fn large_changes_are_packed_and_can_be_undone() {
        let p = crate::doc::tests::temp("save-packed");
        let mut d = Doc::open(&p).unwrap();
        crate::build::create(&mut d, crate::build::Template::HighRise);
        let start = format!("{:?}", d.data.elements.iter().collect::<std::collections::BTreeMap<_, _>>());
        let shifted: Vec<_> = d.data.elements.iter().map(|(i, e)| {
            let mut e = e.clone();
            e.map_xy(|p| p + glam::DVec2::new(123.456, 0.1));
            (*i, Some(Item::Element(e)))
        }).collect();
        let count = d.commit("全体を動かす", shifted).len();
        let end = format!("{:?}", d.data.elements.iter().collect::<std::collections::BTreeMap<_, _>>());
        add(&mut d, "小さな変更");
        drop(d);
        let db = Connection::open(&p).unwrap();
        let row = |back: i64| db.query_row("SELECT changes FROM history ORDER BY seq DESC LIMIT 1 OFFSET ?", [back], |r| r.get::<_, Value>(0)).unwrap();
        assert!(matches!(row(0), Value::Text(_)));
        let Value::Blob(packed) = row(1) else { panic!("圧縮していない") };
        let changes = unpack(Value::Blob(packed.clone())).unwrap();
        let plain = serde_json::to_string(&changes).unwrap();
        assert!(changes.len() == count && packed.len() * 5 < plain.len(), "{} → {}", plain.len(), packed.len());
        let mut d = Doc::open(&p).unwrap();
        for (forward, want) in [(false, &end), (false, &start), (true, &end)] {
            d.travel(forward).unwrap();
            assert_eq!(&format!("{:?}", d.data.elements.iter().collect::<std::collections::BTreeMap<_, _>>()), want);
        }
        drop(d);
        // 前のバージョンが書いた、圧縮していない大きな履歴
        db.execute("UPDATE history SET changes = ?1 WHERE label = '全体を動かす'", [plain]).unwrap();
        drop(db);
        let mut d = Doc::open(&p).unwrap();
        d.travel(false).unwrap();
        assert_eq!(format!("{:?}", d.data.elements.iter().collect::<std::collections::BTreeMap<_, _>>()), start);
    }

    fn add(d: &mut Doc, name: &str) {
        let id = d.new_id();
        d.commit(name, vec![(id, level(name))]);
    }
    fn wait(d: &Doc, stuck: bool) {
        let t = Instant::now();
        while d.trouble().is_some() != stuck && t.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(d.trouble().is_some(), stuck, "{:?}", d.trouble());
    }
    /// ほかの処理がファイルを使っている状態にする
    fn block(p: &Path) -> Connection {
        let c = Connection::open(p).unwrap();
        c.busy_timeout(Duration::from_secs(5)).unwrap();
        c.execute_batch("BEGIN IMMEDIATE").unwrap();
        c
    }

    #[test]
    fn failed_writes_are_retried_in_order() {
        let p = crate::doc::tests::temp("save-retry");
        let mut d = Doc::open(&p).unwrap();
        add(&mut d, "A");
        d.sync();
        let other = block(&p);
        add(&mut d, "B");
        add(&mut d, "C");
        wait(&d, true);
        // 待たせずに失敗を返し、画面の内容は変えない
        assert!(d.travel(false).is_err());
        assert_eq!(names(&d), ["A", "B", "C"]);
        add(&mut d, "D");
        other.execute_batch("COMMIT").unwrap();
        wait(&d, false);
        d.sync();
        assert!(!pending_path(&p).exists(), "書き終えた控えは消える");
        assert_eq!(d.travel(false).unwrap().len(), 1);
        drop(d);
        let mut d = Doc::open(&p).unwrap();
        assert_eq!(names(&d), ["A", "B", "C"]);
        for _ in 0..3 {
            d.travel(false).unwrap();
        }
        assert!(names(&d).is_empty());
    }

    #[test]
    fn changes_left_at_exit_are_recovered_on_next_open() {
        let p = crate::doc::tests::temp("save-exit");
        let mut d = Doc::open(&p).unwrap();
        add(&mut d, "A");
        d.sync();
        let other = block(&p);
        add(&mut d, "B");
        add(&mut d, "C");
        wait(&d, true);
        drop(d); // 書けないまま終了する
        assert!(pending_path(&p).exists());
        other.execute_batch("COMMIT").unwrap();
        drop(other);
        let mut d = Doc::open(&p).unwrap();
        assert_eq!((names(&d), d.undo_label()), (vec!["A".into(), "B".into(), "C".into()], Some("C")));
        assert!(!pending_path(&p).exists());
        d.travel(false).unwrap();
        assert_eq!(names(&d), ["A", "B"]);
    }

    #[test]
    fn stale_notes_do_not_overwrite_newer_changes() {
        let p = crate::doc::tests::temp("save-stale");
        let mut d = Doc::open(&p).unwrap();
        add(&mut d, "A");
        d.sync();
        let r = Record { changes: Default::default(), label: Some("古い".into()), cursor: 1, next: 9 };
        std::fs::write(pending_path(&p), serde_json::to_vec(&Pending { writes: 0, records: vec![] }).unwrap()).unwrap();
        add(&mut d, "B");
        drop(d);
        let d = Doc::open(&p).unwrap();
        assert_eq!((names(&d), d.undo_label()), (vec!["A".into(), "B".into()], Some("B")));
        drop(d);
        // 1つ目だけ書けた後に終わった控えでは、書けていない2つ目だけを書く
        let two = Record { changes: Default::default(), label: Some("続き".into()), cursor: 3, next: 9 };
        std::fs::write(pending_path(&p), serde_json::to_vec(&Pending { writes: 1, records: vec![r, two] }).unwrap()).unwrap();
        assert_eq!(Doc::open(&p).unwrap().undo_label(), Some("続き"));
    }

    #[test]
    fn the_main_file_alone_holds_everything_once_editing_stops() {
        let p = crate::doc::tests::temp("save-settle");
        let alone = crate::doc::tests::temp("save-settle-copy");
        let wal = |p: &Path| std::fs::metadata(format!("{}-wal", p.display())).map_or(0, |m| m.len());
        let mut d = Doc::open(&p).unwrap();
        for name in ["A", "B"] {
            add(&mut d, name);
            d.sync();
            // 開いたまま待つと、本体だけの写しにも、ここまでの変更が入る
            let t = Instant::now();
            while wal(&p) > 0 && t.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(20));
            }
            assert_eq!(wal(&p), 0);
            std::fs::copy(&p, &alone).unwrap();
            assert_eq!(names(&Doc::view(&alone).unwrap()), names(&d));
        }
        // まとめた後も、元に戻せる
        d.travel(false).unwrap();
        assert_eq!(names(&d), ["A"]);
    }

    #[test]
    fn a_copy_without_its_contents_is_refused() {
        let (p, alone) = (crate::doc::tests::temp("save-hollow"), crate::doc::tests::temp("save-hollow-copy"));
        // 本体へまとめる前に本体だけを写した状態を作る
        let db = open(&p).unwrap();
        std::fs::copy(&p, &alone).unwrap();
        assert!(std::fs::metadata(&alone).unwrap().len() > 0);
        let e = Doc::open(&alone).err().unwrap().to_string();
        assert!(e.contains("建物のデータが入っていません"), "{e}");
        drop(db);
        // 元のファイルと、作ったばかりの0バイトのファイルは開ける
        Doc::open(&p).unwrap();
        std::fs::remove_file(&alone).unwrap();
        std::fs::write(&alone, b"").unwrap();
        Doc::open(&alone).unwrap();
    }

    #[test]
    fn a_file_cannot_be_opened_twice_but_can_be_viewed() {
        let p = crate::doc::tests::temp("save-twice");
        let mut a = Doc::open(&p).unwrap();
        add(&mut a, "A");
        a.sync();
        let e = Doc::open(&p).err().expect("2つ目が開けてしまう").to_string();
        assert!(e.contains("ほかの LightBIM で開いています"), "{e}");
        let mut v = Doc::view(&p).unwrap();
        assert_eq!(names(&v), ["A"]);
        // 読むだけで開いたものへの変更は、ファイルに書かれない
        add(&mut v, "X");
        drop(v);
        drop(a);
        assert_eq!(names(&Doc::open(&p).unwrap()), ["A"]);
    }

    /// 前のバージョンで読めない内容を書いたときだけ、形式を上げる
    #[test]
    fn the_format_rises_only_with_new_contents() {
        use crate::doc::Site;
        let p = crate::doc::tests::temp("save-format");
        let mut d = Doc::open(&p).unwrap();
        let mut put = |i: Item| {
            let id = d.new_id();
            d.commit("内容", vec![(id, Some(i))]);
            d.sync();
            connect(&p).unwrap().pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0)).unwrap()
        };
        assert_eq!(put(Item::Site(Site { source: "出典".into(), ..Default::default() })), BASE);
        assert_eq!(put(Item::Site(Site { note: "角地".into(), ..Default::default() })), 10);
        let at = crate::doc::Point { x: 0.0, y: 0.0, level: 1, dz: 0.0 };
        let line = crate::doc::Body::Line { a: at, b: at, bulge: 0.0, style: 1, width: 0.25 };
        assert_eq!(put(Item::Element(crate::doc::Element { ty: 0, body: line })), 11);
        assert_eq!(put(Item::Site(Site::default())), 11);
        assert_eq!(put(Item::Motion(crate::doc::Motion::default())), 14);
        // 階段は、段数を指定したときだけ新しい形式になる
        let stair = |steps| Item::Element(crate::doc::Element { ty: 0, body: crate::doc::Body::Stair { a: at, b: at, width: 900.0, steps } });
        assert_eq!([version(&stair(0)), version(&stair(18))], [BASE, 15]);
        assert!(!serde_json::to_string(&stair(0)).unwrap().contains("steps"), "自動の階段の書き方が変わった");
        // 部品の種類も、加えたときの形式になる
        let of = |p: crate::parts::Part| version(&Item::Type(crate::make::presets::part_type(p.info())));
        use crate::parts::Part;
        assert_eq!([Part::TrafficSignal, Part::Gondola, Part::LightGrid, Part::CoolBollard, Part::CoolDownlight].map(of), [10, 13, 13, 14, 14]);
    }

    #[test]
    fn newer_or_unrelated_files_are_refused() {
        let p = crate::doc::tests::temp("save-newer");
        drop(Doc::open(&p).unwrap());
        Connection::open(&p).unwrap().pragma_update(None, "user_version", FORMAT + 1).unwrap();
        let e = Doc::open(&p).err().unwrap().to_string();
        assert!(e.contains("新しいバージョン"), "{e}");
        let p = crate::doc::tests::temp("save-other");
        Connection::open(&p).unwrap().execute_batch("CREATE TABLE photos (id INTEGER)").unwrap();
        assert!(Doc::open(&p).is_err());
        let tables: i64 = Connection::open(&p).unwrap().query_row("SELECT COUNT(*) FROM sqlite_master", [], |r| r.get(0)).unwrap();
        assert_eq!(tables, 1, "関係のないファイルを書き換えない");
    }

    #[test]
    fn files_damaged_by_older_versions_can_still_be_undone() {
        let p = crate::doc::tests::temp("save-gap");
        let mut d = Doc::open(&p).unwrap();
        for n in ["A", "B", "C", "D"] {
            add(&mut d, n);
        }
        drop(d);
        // 以前のバージョンで保存に失敗したファイルでは、履歴の途中が抜けている
        Connection::open(&p).unwrap().execute("DELETE FROM history WHERE seq = 2", []).unwrap();
        let mut d = Doc::open(&p).unwrap();
        assert_eq!(d.undo_label(), Some("D"));
        d.travel(false).unwrap();
        d.travel(false).unwrap();
        assert_eq!((names(&d), d.undo_label()), (vec!["A".into(), "B".into()], None), "抜けた所より前へは戻さない");
        add(&mut d, "E");
        d.travel(false).unwrap();
        d.travel(true).unwrap();
        drop(d);
        assert_eq!(names(&Doc::open(&p).unwrap()), ["A", "B", "E"]);
    }
}
