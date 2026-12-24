# コードの読み方

約4万1千行のコードを、どこから、どの順に読めばよいかをまとめる。関数名は、エディタの検索でそのまま探せる。

## 全体の流れ

柱を1本動かしたとき、次の順に処理が進む。この流れを追うと、主なファイルを一通り通る。

```text
クリックやキー
   │  app/viewport.rs（クリックとドラッグ）、app/tools.rs（入力した点から部材を作る）
   ▼
App::commit ─── app/mod.rs
   │
   ├─▶ Doc::commit ─── doc.rs         データを書き換え、変更の前後を Change として記録する
   │       └─▶ save.rs（別スレッド）    同じ Change を SQLite に書く
   ▼
Model::update ─── derive.rs            変わった部材と、隣の部材を選ぶ
   │       ├─▶ joint.rs                取り合いを考えて、部材1つずつの立体を求める
   │       └─▶ geometry.rs             立体を三角形にする（pool.rs の別スレッド）
   ▼
Scene ─── scene.rs                     全部材の位置と寸法を並べた索引（1部材48バイト）
   ▼
Engine::render ─── engine.rs           見える部材を選び、GPUに描かせる（shader.wgsl）
```

大事な点は2つある。

- **保存するのは、寸法や位置などのパラメータだけ**。立体は、必要になるたびに計算する。そのため、元に戻す操作も、パラメータを前の値に戻すだけで済む
- **変更は `Change` の1種類だけ**。保存、元に戻す、立体の更新、部屋の輪郭の追従が、すべて同じ `Change` の並びを受け取る

## 読む順番

| 順 | ファイル | 見る所 |
|---|---|---|
| 1 | `doc.rs` | `Type`（符号）、`Element`（部材）、`Body`（部材の種類ごとの寸法）、`Data`、`Doc::commit` |
| 2 | `joint.rs` | 冒頭の説明（取り合いの決まり）、`Joiner::slice`（部材の種類ごとの入口）、`Joiner::trim`（梁の端） |
| 3 | `derive.rs` | `Model::update`、`Model::place` |
| 4 | `geometry.rs` | `Kind`、`build`、`solid`（断面を押し出す）、`clusters` |
| 5 | `scene.rs`、`engine.rs` | `Instance`、`Engine::cull`、`Engine::render` |
| 6 | `app/mod.rs` | `App`（`Input` 入力の途中、`Cache` 前に求めた結果、`Control` 操作の設定、`Notice` 知らせ）、`Action`、`App::run`、`App::commit` |
| 7 | `app/viewport.rs`、`app/tools.rs` | `viewport`、`snap`、`draft` |

ここまで読めば、残りは必要な所だけ拾い読みできる。レンダリングは `render/mod.rs` → `render/trace.wgsl` の `path`、図面は `sheet.rs` の `compose` → `drawing.rs` の `draw`、IFC は `ifc.rs` の `write` と `ifc_read.rs` の `read` から入る。幾何カーネル（`crates/kernel`）は本体から独立していて、[kernel-plan.md](kernel-plan.md) を先に読むと分かりやすい。

## 約束

- **長さの単位**：編集データ（`doc.rs`、`build.rs`、`edit.rs` など）は mm の `f64`。立体と表示（`geometry.rs`、`scene.rs`、`engine.rs`、`render/`、`parts/`）は m の `f32`。`joint.rs` が境目で、`/ 1000.0` はその変換
- **座標**：x が右、y が平面図の上、z が高さ。`DVec2`、`DVec3` は `f64`、`Vec3` は `f32`
- **番号（`Id`）**：部材、符号、階などに付ける通し番号。使い回さない
- **符号（`Type`）と部材（`Element`）**：断面や材料は符号が持ち、部材は符号の番号と位置だけを持つ。符号を1つ変えると、使っている部材がすべて変わる
- **短い名前**：`a`、`b` は線材や壁の始点と終点、`w`、`h` は断面の幅とせい、`t` は符号か厚さ、`e` は部材、`p`、`q` は点、`d` は向き、`z` は高さの範囲。使う範囲が数行のときだけ使っている

## よく出てくる Rust の書き方

| 書き方 | 意味 |
|---|---|
| `let Some(x) = … else { return };` | 値がなければ、ここで抜ける。以降は `x` が必ずある |
| `f()?` | 失敗か「値なし」なら、それを呼び出し元に返して抜ける |
| `x.is_some_and(\|v\| …)`、`is_none_or` | 値があり、条件を満たすか。値がないか、条件を満たすか |
| `matches!(e.body, Body::Wall { .. })` | 種類が合うかを true / false で返す |
| `list.iter().filter(…).map(…).collect()` | 順に、絞り込む、変換する、集める |
| `par_iter()` | 同じことを、複数のコアで並列に行う（rayon） |
| `(a, b) = (b, a);` | 複数の値をまとめて書き換える |
| `Arc<…>` | 複数の場所やスレッドから、複製せずに共有する |
| `&[T]` | 並びの一部を、複製せずに参照する |

## ファイルの地図

| 分担 | ファイル |
|---|---|
| 編集データ | `doc.rs` データと履歴、`save.rs` 保存、`ids.rs` 番号を鍵にする表、`asset.rs` 取り込んだ画像・線・立体と下図 |
| 部材を作る、直す | `build.rs` 一括配置と小屋組、`edit.rs` 延長・切断・分割、`group.rs` グループ、`trim.rs` 端の納まり、`samples/` 見本の建物 |
| 立体の計算 | `joint.rs` 取り合い、`derive.rs` 変更の反映、`geometry.rs` 三角形、`sash.rs` 窓とドア、`path.rs` 円弧、`roof.rs` 屋根、`region.rs` 多角形と部屋、`carve.rs` 立体の足し引き |
| 部品と材料 | `parts/` 部品の一覧と、分類ごとの形、`foliage.rs` レンダリング用の植栽、`palette.rs` 色と質感、`layers.rs` 層の材料 |
| 画面に描く | `scene.rs` 索引、`engine.rs` 1コマの処理、`pool.rs` 形状の用意、`occlusion.rs` 隠れた部材の判定、`pick.rs` 選択、`camera.rs` 視点、`shader.wgsl`、`shared.wgsl` 2つのシェーダーの共通部分 |
| 操作の画面 | `app/` 以下。`shell.rs` ウィンドウ、`panels.rs` 上下と左の欄、`editor.rs` 選んだ部材と符号の編集、`options.rs` 道具の設定、`viewport.rs` 平面と3D、`gestures.rs` 指の操作、`theme.rs` 見た目 |
| レンダリング | `render/` 以下。`bvh.rs` 交差計算の階層、`trace.wgsl` 光の計算、`finish.wgsl` 仕上げ、`worker.rs` 専用のスレッド |
| 図面と表 | `sheet.rs` 紙への割り付け、`drawing.rs` 切り口と見える線、`symbols.rs` 建具の記号、`tables.rs` 表 |
| ファイルの受け渡し | `text.rs` 数の書き方と日本語フォント、`export.rs`、`pdf.rs`、`dxf.rs`、`ifc.rs` 書き出し、`ifc_read.rs`・`ifc_geom.rs`・`step.rs` 読み込み |
| 確認と測定 | `scenario.rs` 操作の自動確認、`bench.rs` 速さとメモリ、`model.rs` 100万部材の検証用モデル |

## 変えたいときに触る所

| したいこと | 触る所 |
|---|---|
| 部品を1つ増やす | `parts/mod.rs` の `Part`、`PARTS`、`shape` と、形を作る関数（`parts/` の、分類のファイル）。平面と3D、レンダリング、IFC には自動で出る |
| 仕上げを増やす | `palette.rs` の `LOOKS`。新しい模様なら `Pattern` と、`trace.wgsl`、`shader.wgsl`。番号は `PAT_名前`、`MAT_名前` として自動で渡る |
| メニューの項目を増やす | `app/mod.rs` の `Action`、`Action::ALL`（名前、検索の言葉、キー）、`App::run` |
| 道具を増やす | `app/mod.rs` の `Tool`、`app/tools.rs` の `draft`、設定の欄は `app/options.rs`、記号は `app/theme.rs` の `marks` |
| 取り合いの決まりを変える | `joint.rs` の `Joiner`。変えたら、`derive.rs` の試験で確かめる |
| 図面の線や記号を変える | `sheet.rs` の `compose` |

保存する項目を増やすときは、`#[serde(default)]` を付けると前のファイルも読める。前の版では読めなくなる変更なら、`save.rs` の `FORMAT` を1つ上げる。

## 速さのための工夫

一見まわりくどい書き方には、次のような理由がある。

- **変わった所だけ求め直す**（`Model::update`）：部材を2m四方の区画に分けておき、変わった部材と同じ区画で、高さの範囲も重なる部材だけを求め直す
- **隣の部材を高さで先に絞る**（`Joiner::near`）：平面の位置だけで探すと、高層の建物では全階の部材が当たる。高さの範囲だけを1列に並べた表を二分探索し、関係のない部材は中身を読まずに飛ばす
- **同じ形は1つだけ持つ**（`Model::place` の `shape_ids`）：寸法が同じ部材は、形状を共有する
- **見えない所は調べない**（`Engine::cull`）：まとまり → 32個の組 → 部材の順に、視野の外と隠れた所を省く
- **遠くは直方体で描く**（`DETAIL_PX`）：画面で小さく見える部材には、正確な形を使わない
- **番号を付けて、前の結果を使い回す**（`Cache`、`Scene::version`）：番号が前と同じなら、求め直さない
- **使わなくなった形状は、まとめて捨てる**（`Model::bloated`、`renumber`）：1つずつ番号を使い回すと、別のスレッドで作りかけの形状と取り違えるおそれがある。不要な分が十分たまったときと、別の建物を開いたときに、番号を付け直す
- **メモリを一度に確保する**（`Vec::with_capacity`、`chunks`）：何万回も呼ばれる所では、確保のやり直しが計算より重い

## 遅い所の調べ方

推測で直すと、効果のない所に手間をかけることになる。先に測る。

変更で重くなっていないかは、次で確かめる。決まった作業で実行した命令の数を `docs/work.tsv` の記録と比べ、5%以上増えていれば失敗する。1つのスレッドで測るので、ほかの処理が動いていても値はほとんど変わらない。

```bash
target/release/light-bim work
```

意図して変わったときは、`--save` を付けて記録を更新する。単体テストなどと合わせた一連の確認は `scripts/check.sh` で行う。

操作ごとの時間は、次で測る。

```bash
target/release/light-bim ui-bench --skip 2 --limit 1 --out target/ui
```

`--skip` は 0 ねじれた高層ビル、1 高層ビル、2 高層ビル30棟（96,690部材）、3 と 4 は仕上げまで入った高層ビル2棟。動いている間に、別のターミナルで次を実行すると、どの関数に時間がかかっているかが分かる。

```bash
sample light-bim 5 -file target/sample.txt
```

ほかの処理が動いていると、時間は2倍以上ばらつく。前の版と今の版を交互に測り、いちばん短い回どうしを比べる。`/usr/bin/time -l` で出る「instructions retired」（実行した命令の数）は、負荷の影響をほとんど受けない。

結果が変わっていないことは、`light-bim export` で前の版と今の版のPDF、DXF、IFCを作り、同じ内容かどうかで確かめられる。
