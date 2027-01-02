# コードの読み方

約8万3千行のコードを、どこからどの順に読めばよいかをまとめる。関数名はエディタの検索でそのまま探せる。

| 知りたいこと | 読む所 |
|---|---|
| 全体のつながり | [全体の流れ](#全体の流れ) |
| どのファイルから読むか | [読む順番](#読む順番) |
| 単位、座標、変数名の決まり | [約束](#約束) |
| ある機能がどのファイルにあるか | [ファイルの地図](#ファイルの地図) |
| 機能を足したいとき | [変えたいときに直す所](#変えたいときに直す所) |
| 遅い所を探したいとき | [遅い所の調べ方](#遅い所の調べ方) |

## 全体の流れ

### 部材を1つ動かしたとき

柱を1本動かすと、次の順に処理が進む。この流れを追うと、主なファイルに一通り目を通せる。

```mermaid
flowchart TD
    input["指の操作、クリック、キー<br/>native/Canvas.swift → app/native.rs"]
    tools["どの部材をどう変えるかを決める<br/>app/viewport.rs、app/tools.rs"]
    commit["App::commit<br/>app/mod.rs"]
    doc["Doc::commit<br/>データを書き換える<br/>doc.rs"]
    save[("SQLite のファイル<br/>save.rs")]
    update["Model::update<br/>影響を受ける部材を選ぶ<br/>derive.rs"]
    joint["部材1つずつの立体を求める<br/>joint.rs"]
    geometry["立体を三角形にする<br/>geometry.rs"]
    scene["Scene<br/>全部材の位置と寸法の索引<br/>scene.rs"]
    engine["Engine::render<br/>見える部材を選んで描く<br/>engine.rs、shader.wgsl"]

    input --> tools -->|部材の番号と新しい内容| commit --> doc
    doc -.->|Change を別のスレッドで保存| save
    doc -->|Change の並び| update
    update --> joint -->|位置、寸法、形状の番号| scene --> engine
    engine -.->|足りない形状を別のスレッドで作る| geometry
    geometry -.->|できた形状| engine
```

実線は順に進む処理、点線は別のスレッドで進む処理を表す。

大事な点が2つある。

- 保存するのは、寸法や位置などのパラメータだけ。立体は必要になるたびに計算する。そのため、元に戻す操作もパラメータを前の値に戻すだけで済む
- 変更を表す型は `Change` の1種類だけ。保存、元に戻す、立体の更新、部屋の輪郭の追従が、すべて同じ `Change` の並びを受け取る

### 画面と本体のつながり

ふだん使う画面は Swift で、`native/` にある。道具、設定、メニュー、一覧は Swift が表示し、作図面の中の描画と操作の処理は Rust が受け持つ。

```mermaid
flowchart LR
    menu["メニュー、道具、一覧<br/>Main.swift、Views.swift、Layers.swift"]
    page["設定の欄<br/>Page.swift"]
    canvas["作図面<br/>Canvas.swift"]
    engine["Engine.swift"]
    bridge["app/native.rs"]
    rows["項目を並べる<br/>page.rs、pages.rs、asks.rs など"]
    app["App<br/>app/mod.rs"]

    menu -->|操作の名前| engine
    page -->|項目の名前と値| engine
    canvas -->|指とキーの入力| engine
    engine <-->|"C の関数（light_bim.h）<br/>操作と状態は JSON"| bridge
    bridge --> rows --> app
    bridge --> app
```

- 設定の欄：Rust の関数が項目を上から順に並べ、Swift の `PageView` が表示する。値を変えると、変わった項目の名前と値を渡して、同じ関数をもう一度呼ぶ。項目を増やすときは Rust に1行足すだけで済む
- 作図面：平面と3D、図面の下見、レンダリングの画像は、Rust が egui の描画の機能で描く（`viewport.rs`、`tools.rs`、`gestures.rs`）。入力欄やボタンは置かず、すべて Swift が表示する
- 操作の自動確認（`light-bim ui-test`）：`shell.rs` の `Headless` が、ウィンドウを開かずに作図面を動かす。作図面にはクリックとキーを送り、設定やメニューには Swift と同じ指示（`App::command`）を送る

### IFC を開いて見るとき

```mermaid
flowchart TD
    file["IFC のファイル"]
    step["行に分ける<br/>step.rs"]
    geom["形と、面の色を読む<br/>ifc_geom.rs"]
    info["材料、層、敷地の位置、性能の情報を読む<br/>ifc_info.rs"]
    read["部材に直す<br/>read_watched<br/>ifc_read.rs"]
    paint["名前から仕上げを選ぶ<br/>guess<br/>paint.rs"]
    doc["新しい建物のファイル<br/>doc.rs"]
    sights["視点の候補を選ぶ<br/>sights.rs"]
    viewer["見る画面<br/>app/viewer.rs"]

    file --> step
    step --> geom --> read
    step --> info --> read
    read <-->|色と材料の名前| paint
    read --> doc --> sights --> viewer
```

まっすぐな壁や柱は、寸法を読み取って普通の部材にする。読み取れない形は、三角形の立体（`Body::Mesh`）のまま取り込む。色と材料はどちらも `Paint` という項目を参照するので、仕上げを選び直しても立体は作り直さない。

### レンダリングするとき

```mermaid
flowchart LR
    scene["Scene と Model"]
    town["街の外側の建物を加える<br/>render/town.rs"]
    fine["細かい形に差し替える<br/>foliage.rs、parts/figure.rs"]
    world["World<br/>光線との交差を速く求める階層<br/>render/mod.rs、render/rays.rs"]
    worker["Worker<br/>専用のスレッドで計算を送る<br/>render/worker.rs"]
    trace["光の経路を計算する<br/>render/trace.wgsl"]
    finish["ノイズを除き、画像にする<br/>render/finish.wgsl"]

    scene --> world --> worker --> trace --> finish
    fine --> world
    town --> world
    trace -->|標本を足していく| worker
```

「レンダリング」のタブは `app/render.rs`、3Dの視点を止めたときに表示を替える処理は `app/viewer.rs` の `live` にある。どちらも同じ `World` と `Worker` を使う。`World` の形状は `render/mod.rs` の `Stock` が別のスレッドで作り、部材を隠したときや戻したときは変わった分だけを直す。

## 値の行き先

主な構造体について、どこで作られ、どこへ渡り、画面や書き出しの何が変わるかをまとめる。ある値を変えると何に影響するかを知りたいときに使う。

| 構造体 | 作る所 | 渡す先 | 変わるもの |
|---|---|---|---|
| `Change`（1つの項目の、変更前と変更後） | `Doc::commit` | `save.rs`、`Model::update` | 保存する内容、履歴、変わった部材とその隣の部材の立体 |
| `Solid`（取り合いを済ませた立体） | `joint.rs` の `Joiner` | `derive.rs`、`drawing.rs`、`ifc.rs` | 画面、図面、IFC での部材の形 |
| `Net`（仕口で切り詰めた後の数量） | `joint.rs` | `paper/tables.rs`、`ifc.rs` | 数量表と、IFC の数量の項目。形には影響しない |
| `Instance`（部材1つの位置、寸法、素材の番号） | `derive.rs` | `engine.rs` から `shader.wgsl` と `real.wgsl` | 3Dと平面での位置、大きさ、色、選択中の表示 |
| `Mesh`（三角形） | `geometry.rs` の `build` | `clusters`、`drawing.rs`、`ifc.rs`、レンダリング | 部材の細かい形 |
| `Cluster`、`Bounds`（三角形64個までのまとまりと、その範囲） | `geometry.rs` の `clusters`、`Cluster::bounds` | `pool.rs`、`engine.rs` | 画面に描く三角形。`Bounds` は、画面の外や裏を向いたものを省くために使う |
| `palette.rs` の `Look`、`Row`（色、粗さ、模様） | `palette.rs` の `LOOKS`、`Skins` | 各シェーダーの `Look` | 素材の見え方。`Instance::style` の番号で行を選ぶ |
| `Camera`（視点） | `app/` の操作 | `CameraUniform`、`cull`、`pick.rs` | 見える範囲、描く部材の選び方、クリックした部材の判定 |
| `render::Settings`（日時、天気、露出など） | 設定の欄 | 3Dは `Daylight` から `daylight.rs` の `Setup`、レンダリングは `render/mod.rs` の `Setup` | リアルな表示とレンダリングの、光、空、明るさ |
| `Drawing`（切り口と見える線） | `drawing.rs` の `draw` | `sheet.rs` の `compose` | 図面の線と塗り |
| `Page`（紙の上の図形） | `sheet.rs` の `compose` | `pdf.rs`、`dxf.rs`、画面の下見 | 書き出した図面 |

## 読む順番

初めて読むときは、次の順に読むことをお勧めする。1〜3で、データがどのように立体になるかが分かる。

| 順 | ファイル | 見る所 |
|---|---|---|
| 1 | `doc.rs` | `Type`（符号）、`Element`（部材）、`Body`（部材の種類ごとの寸法）、`Data`、`Doc::commit` |
| 2 | `joint.rs` | 冒頭の説明（取り合いの決まり）、`Joiner::slice`（部材の種類ごとの処理への振り分け）、`Joiner::trim`（梁の端） |
| 3 | `derive.rs` | `Model::update`、`Model::place` |
| 4 | `geometry.rs` | `Kind`、`build`、`solid`（断面を押し出す）、`clusters` |
| 5 | `scene.rs`、`engine.rs` | `Instance`、`Engine::cull`、`Engine::render` |
| 6 | `app/mod.rs`、`app/actions.rs` | `App`、`App::run`、`App::commit`、`Action` |
| 7 | `app/viewport.rs`、`app/tools.rs` | `viewport`、`snap`、`draft` |
| 8 | `app/native.rs`、`native/Engine.swift`、`native/Page.swift` | `command`、`page`、`PageModel` |

長い関数には、処理の段階ごとに「1. 〜」「2. 〜」のような番号付きのコメントがある。先にコメントだけを読むと、全体の流れが分かる。

`App` の項目は、`Input`（入力の途中）、`Cache`（前に求めた結果）、`Control`（操作の設定）、`Notice`（知らせ）、`Viewer`（見る画面）に分けてある。

`load_watched` のように `watched` の付く関数は、同じ処理をしながら進み具合を `Watch` に書き、途中で中止もできる。

残りは必要な所だけを読めばよい。最初に見る関数は次のとおり。

| 分野 | 最初に見る関数 |
|---|---|
| IFC の読み込み | `ifc_read.rs` の `load_watched`、`read_watched`。部材ごとの変換は `convert`、見た目と立体は `dress`、階からの高さは `Floors`、符号は `Types` |
| IFC の書き出し | `ifc.rs` の `write` |
| レンダリング | `render/mod.rs` の `Stock::send` と `Render::new`、`render/trace.wgsl` の `path` |
| glTF の読み込み | `gltf.rs` の `open` → `Model::pose` → `Model::make`、部品にするのは `app/models.rs` の `add_model` |
| 図面 | `sheet.rs` の `compose`、`drawing.rs` の `draw`。ファイルへの書き出しは `export.rs` の `drawings` |
| 立体の足し引き | `carve.rs`。計算の中身は、本体から独立した `crates/kernel` にある。先に [kernel-plan.md](kernel-plan.md) を読むと分かりやすい |

## 約束

- 長さの単位：編集データ（`doc.rs`、`build.rs`、`edit.rs` など）は mm の `f64`。立体と表示（`geometry.rs`、`scene.rs`、`engine.rs`、`render/`、`parts/`）は m の `f32`。`joint.rs` が境目で、`/ 1000.0` はその変換
- 座標：x が右、y が平面図の上、z が高さ。`DVec2`、`DVec3` は `f64`、`Vec3` は `f32`
- 番号（`Id`）：部材、符号、階などに付ける通し番号。使い回さない
- 符号（`Type`）と部材（`Element`）：断面や材料は符号が持ち、部材は符号の番号と位置だけを持つ。符号を1つ変えると、使っている部材がすべて変わる
- 短い名前：`a`、`b` は線材や壁の始点と終点、`w`、`h` は断面の幅とせい、`t` は符号か厚さ、`e` は部材、`p`、`q` は点、`d` は向き、`z` は高さの範囲。使う範囲が数行のときだけ使っている

## よく出てくる Rust の書き方

| 書き方 | 意味 |
|---|---|
| `let Some(x) = … else { return };` | 値がなければ、ここで抜ける。以降は `x` が必ずある |
| `f()?` | 失敗か「値なし」なら、それを呼び出し元に返して抜ける |
| `x.is_some_and(\|v\| …)`、`is_none_or` | 値があり、条件を満たすか。値がないか、条件を満たすか |
| `matches!(e.body, Body::Wall { .. })` | 種類が合うかを true / false で返す |
| `list.iter().filter(…).map(…).collect()` | 順に、絞り込む、変換する、集める |
| `par_iter()` | `iter()` と同じことを、複数のコアで並列に行う（rayon） |
| `(a, b) = (b, a);` | 複数の値をまとめて書き換える |
| `Arc<…>` | 複数の場所やスレッドから複製せずに共有する |
| `&[T]` | 並びの一部を複製せずに参照する |

ほかの言語であまり見ない書き方には、使っている所に「Rust の文法：」で始まるコメントを付けてある。エディタでこの言葉を検索すると、すべての解説を順に読める。同じ書き方が何度も出てくるときは、次の1か所だけで解説している。

| 書き方 | 解説のある所 |
|---|---|
| 関数やクロージャを渡す `impl Fn`、`FnMut`、`FnOnce` | `solid/geometry.rs` の `Mesh::extrude` |
| クロージャを返す `-> impl Fn(…) + '_` | `solid/geometry.rs` の `is_soft` |
| 実行の時に型が決まる `Box<dyn FnMut(…) + Send>`、`&mut dyn FnMut` | `view/pool.rs` の `Source`、`solid/sash.rs` の `Put` |
| 関数を指す型 `fn(&T) -> bool` | `crates/city/src/roof/gear.rs` の `arrange` |
| 参照の有効な範囲 `'a` | `solid/joint.rs` の `Joiner` |
| 型に付ける条件 `T: Send + 'static` | `app/later.rs` の `Later` |
| 型の一部になる数 `const N: usize` | `crates/kernel/src/int.rs` の `Int`、`data/ids.rs` の `Selection` |
| 演算子の実装 `impl Add for …` | `crates/kernel/src/int.rs` の `Int` |
| 自分で決める `trait` | `app/lines.rs` の `Cross` |
| `Deref`、`Drop`、`Iterator` の実装 | `data/ids.rs` の `Selection`、`view/pool.rs` の `Streamer`、`check/model.rs` の `Generator` |
| 順に出す `impl Iterator`、`iter::from_fn`、`scan`、`chunk_by` | `crates/city/src/roof/gear.rs` の `Face::edges`、`exchange/dxf.rs` の `pairs`、`paper/sheet.rs` の `table`、`view/scene.rs` の `group` |
| 失敗をまとめる `collect::<Result<Vec<_>>>()?` | `solid/carve.rs` の `body` |
| 条件から値を作る `then`、`then_some` | `crates/city/src/roof/gear.rs` の `Face::new` |
| 表に入れるか直す `entry(…).and_modify(…).or_insert(…)` | `view/engine.rs` の `largest_first` |
| 中身を取り出す `std::mem::take` | `view/scene.rs` の `Scene::compact` |
| 分解して名前を付ける `if let [a, b] = …`、`名前 @ パターン`、`1..` | `make/build.rs` の `stair_void`、`crates/city/src/main.rs` の `name`、`data/save.rs` の `version` |
| 構造体を分解して写す `let &mut Sash { a, b, .. } = self` | `solid/sash.rs` の `Sash::sash` |
| 引数の所で分解する `(w, d): (f64, f64)` | `samples/house.rs` の `villa_frame` |
| 可変の参照を借り直す `&mut *x` | `crates/city/src/building/window.rs` の `sash` |
| `if let … && 条件` | `crates/kernel/src/tree.rs` の `join` |
| 名前を付けた繰り返し `'find: for` | `crates/city/src/building/shell.rs` |
| コードを作る `macro_rules!` | `solid/geometry.rs` の `materials!` |
| コンパイルの時に計算する `const fn`、`include_str!` | `solid/geometry.rs` の `cluster_verts`、`look/palette.rs` の `shared` |
| 1度だけ作る `OnceLock`、`LazyLock`、`static` | `exchange/text.rs` の `japanese_font`、`solid/carve.rs` の `KEPT`、`parts/figure.rs` の `figure` |
| スレッドで共有する `Arc`、`Mutex`、`Condvar`、`Atomic…` | `view/pool.rs` の `Streamer`、`view/engine.rs` の `count`、`render/worker.rs` の `Share` |
| 並列の処理 `par_iter`、`thread::scope` | `view/engine.rs` の `Engine::cull`、`exchange/export.rs` の `drawings` |
| 異常終了を受け止める `catch_unwind` | `app/later.rs` の `Later::start` |
| 最後まで残す `Box::leak` | `exchange/text.rs` の `system_font` |
| メモリの並びの指定 `#[repr(C)]`、`Pod`、`align` | `view/scene.rs` の `Instance`、`solid/geometry.rs` の `Cluster` |
| 環境ごとに分ける `#[cfg(…)]` と、`unsafe` | `view/pool.rs` の `Streamer::new` |
| Swift や C とつなぐ `extern "C"`、`no_mangle`、`Box::into_raw` | `app/native.rs` の `lb_open` |

## ファイルの地図

場所は `src/` から書く。フォルダの中のファイルも、コードでは `crate::doc` のように短い名前で参照する（`lib.rs` の先頭でまとめて読み込んでいる）。

| 分担 | ファイル |
|---|---|
| 編集データ | `data/` 以下。`doc.rs` データと履歴、`save.rs` 保存、`ids.rs` 番号を鍵にする表、`asset.rs` 取り込んだ画像・線・立体と下図 |
| 部材を作る、直す | `make/` 以下。`presets.rs` 初めから入れておく符号、`template.rs` 新しい建物の作成、`build.rs` 一括配置と小屋組、`edit.rs` 延長・切断・分割、`group.rs` グループ、`trim.rs` 端の納まり |
| 見本の建物 | `samples/` 以下。建物ごとのファイルと、`types.rs` 見本だけで使う符号、`frames.rs` 躯体だけの見本、`around.rs` 取り込んだ建物の周辺 |
| 街並み | `crates/city/src/` 以下。本体とは別のクレートで、`light-bim-city` というコマンドになる。`main.rs` 引数の受け付けと、緯度と経度の変換、`site.rs` 仕上げの指定と部材の配置、`soup.rs` 面から三角形の立体を作る処理、`night.rs` 夜の照明。ほかは次のフォルダに分けてある |
| 　元のデータ | `crates/city/src/load/`：`gml.rs` 3D都市モデル（CityGML）、`osm.rs` OpenStreetMap、`land.rs` 標高と道路、`aerial.rs` 空中写真から読む屋上の色、`source.rs` 読み込みの手順 |
| 　道路、川、鉄道 | `crates/city/src/road/`：`roads.rs` 中心線から作る道路、`street.rs` 街路樹、白線、人、車、`deck.rs` 歩行者デッキと高架、`overpass.rs` 歩道橋、`viaduct.rs` 高速道路、`bridge.rs` 川を渡る橋、`river.rs` 水面と護岸、`train.rs` 電車 |
| 　建物の外観と躯体 | `crates/city/src/building/`：`shell.rs` 外形と窓割り、`frame.rs` 躯体、`landmark.rs` 図面と写真を参照した建物、`small.rs` 小さいビルの外壁、店先、看板、`window.rs` 小さいビルの窓、`classic.rs` 歴史的建築、`station.rs` 大阪駅、`canopy.rs` 公園の大屋根、`wheel.rs` 観覧車、`tower.rs` 1棟ずつのファイルと図面 |
| 　屋上 | `crates/city/src/roof/`：`rooftop.rs` 主な建物の塔屋、設備、ゴンドラ、`gear.rs` どの建物の屋上にも置く物（面積から種類と数を決める）、`garden.rs` 屋上の広場、`photo.rs` 空中写真から読み取った配置 |
| 　建物の内部 | `crates/city/src/inside/`：`program.rs` 階ごとの用途、`plan.rs` 1区画の設計、`interior.rs` 割り付けと内装の部材、`plaza.rs` ガラス屋根の吹き抜け |
| 　街ごとの組み立て | `crates/city/src/town/`：`common.rs` どの街でも同じ処理、`far.rs` 範囲の外の街、`kasumigaseki.rs`、`umeda.rs`、`nakanoshima.rs`、`osaka.rs` 梅田から中之島までをつないだ街並み、`tokyo3.rs` 架空の第3新東京市、`urban_demo.rs` 道路と水辺の部品を並べた街区 |
| 　架空の都市だけで使う物 | `crates/city/src/fiction/`：`terrain.rs` 広い地形、`hills.rs` 周りの山と湖と高架道路、`suburb.rs` 六角形の街区の低層の街、`blocks.rs` 動かない建物、`spire.rs` 塔、`lift.rs` 縦穴と扉、`geofront.rs` 地下の空洞、`mono.rs` モノレール、`wires.rs` 電柱と鉄塔 |
| 立体の計算 | `solid/` 以下。`joint.rs` 取り合い、`derive.rs` 変更の反映、`geometry.rs` 三角形、`sash.rs` 窓とドア、`reduce.rs` 遠くの部材の三角形を減らす、`path.rs` 円弧、`roof.rs` 屋根、`region.rs` 多角形と部屋、`carve.rs` 立体の足し引き |
| 部品と材料 | `parts/` 部品の一覧（`mod.rs`）と、分類ごとの形（`figure.rs` は人、ほかは家具、水まわり、設備、外構、道路、店舗など）、`look/` の `foliage.rs` レンダリング用の植栽、`palette.rs` 色と質感、`paint.rs` 取り込んだ材料と仕上げの対応、`layers.rs` 層の材料、`shared.wgsl` すべてのシェーダーの共通部分、`surface.wgsl`、`sky.wgsl`、`tone.wgsl` 素材、空、階調の計算（レンダリングと3Dで共通） |
| 画面に描く | `view/` 以下。`scene.rs` 索引、`engine.rs` 1コマの処理、`pool.rs` 形状の用意、`occlusion.rs` 隠れた部材の判定、`pick.rs` 選択、`camera.rs` 視点、`shader.wgsl` 画面のシェーダー、`shadow.rs` 影の画像と、ふだんの3Dに付ける影（`cast.wgsl` 影の画像、`sunlit.wgsl` 影の読み取り、`shade.wgsl` 影の付いた面）、`daylight.rs` レンダリングに近い見た目の3D（`real.wgsl` 素材と光、`weld.wgsl` 頂点の並び、`probe.wgsl` 空からの光、`develop.wgsl` 仕上げ）、`clock.rs` GPU の時間 |
| 画面（Swift） | `native/` 以下。`Main.swift` 起動とメニュー、`Engine.swift` Rust の呼び出しと画面の状態、`Canvas.swift` 作図面、`Views.swift` 道具とタブとナビゲータ、`Layers.swift` レイヤー、`Page.swift` 設定の欄、`Settings.swift` 仕上げと検索、`Table.swift` 一覧表、`Icons.swift` 道具のアイコン、`light_bim.h` Rust の関数の一覧 |
| 操作の処理 | `app/` 以下。`mod.rs` 状態と操作の実行、`actions.rs` 道具と操作の一覧と作図の設定、`native.rs` Swift とのつなぎ、`viewport.rs` 平面と3D、`tools.rs` 作図とスナップ、`gestures.rs` 指の操作、`groups.rs` 移動・複写と保存した視点、`lines.rs` 平面の線、`underlay.rs` 下図と読み込み、`pace.rs` 描き直す頻度、`later.rs` 重い計算を別のスレッドで進める仕組み、`choices.rs` 設定で選べるものの一覧 |
| 設定の項目 | `app/` の `page.rs` 項目を並べる部品、`pages.rs` 道具と部材、`asks.rs` 小さなウィンドウ、`drawings.rs` 図面、`tables.rs` 表、`render.rs` レンダリング、`viewer.rs` 見る画面、`models.rs` 3Dモデル |
| コマンド | `lib.rs` 引数の受け付け、`commands.rs` 画面を開かずに行う読み込みや画像の作成 |
| 作図面の土台 | `app/` の `shell.rs` 1コマの描画と、画面に出さない実行（`Headless`）、`keys.rs` 1コマの処理の流れとキーボードの操作、`theme.rs` 作図面の色と書体 |
| レンダリング | `render/` 以下。`mod.rs` 計算の準備と設定、`mesh.rs` 形を計算用の三角形に直す処理、`lamps.rs` 照明の選び方、`upload.rs` GPU への転送、`rays.rs` と `rays.wgsl` Metal の光線追跡による当たり判定、`bvh.rs` と `search.wgsl` それに対応しない環境での当たり判定、`sun.rs` 太陽と空、`town.rs` 街の外側の建物、`trace.wgsl` 光の計算、`finish.wgsl` 仕上げ、`worker.rs` 専用のスレッド。`sights.rs` は視点の候補を選ぶ |
| 幾何カーネル | `crates/kernel` 以下。ファイルの分担は [kernel-plan.md](kernel-plan.md#構成) にある |
| 図面と表 | `paper/` 以下。`sheet.rs` 紙への割り付け、`drawing.rs` 切り口と見える線、`symbols.rs` 建具の記号、`tables.rs` 表 |
| ファイルの受け渡し | `exchange/` 以下。`text.rs` 数の書き方と日本語フォント、`export.rs`、`pdf.rs`、`dxf.rs`、`ifc.rs` 書き出し、`step.rs`・`ifc_geom.rs`・`ifc_info.rs`・`ifc_forms.rs`・`ifc_read.rs` 読み込み（`ifc_forms.rs` は、立体の形から壁、線材、板を読み取る）、`gltf.rs` glTF の3Dモデルの読み込み |
| 確認と測定 | `check/` 以下。`scenario/` 操作の自動確認（題材ごとのファイル）、`measure.rs` 操作の速さと待ち時間、`bench.rs` 速さとメモリ、`model.rs` 100万部材の検証用モデル |

## 変えたいときに直す所

| したいこと | 直す所 |
|---|---|
| 部品を1つ増やす | `parts/mod.rs` の `Part`、`PARTS`、`shape` と、形を作る関数（`parts/` の、分類のファイル）。平面と3D、レンダリング、IFC には自動で反映される |
| 仕上げを増やす | `palette.rs` の `LOOKS`。新しい模様なら `Pattern` と、`surface.wgsl`、`shader.wgsl`。番号は `PAT_名前`、`MAT_名前` としてシェーダーに自動で渡される |
| メニューの項目を増やす | `app/actions.rs` の `Action`、`Action::ALL`（名前、検索の言葉、キー）、`app/mod.rs` の `App::run`。メニューバーの並びは `native/Main.swift` の `menu` |
| 道具を増やす | `app/actions.rs` の `Tool`、`app/tools.rs` の `draft`、設定の項目は `app/pages.rs`。左に並べる順は `native/Views.swift` の `TOOLS`、アイコンは `native/Icons.swift` |
| 設定の項目を増やす | `app/pages.rs` か、その画面のファイルの末尾（`render_page` など）。Swift のコードは直さなくてよい |
| レンダリングの設定を増やす | `render/mod.rs` の `Settings`。GPU で使う値は `Setup` にも加え、`trace.wgsl` と `finish.wgsl` にある同じ名前の構造体と、項目の順と大きさをそろえる |
| 取り合いの決まりを変える | `joint.rs` の `Joiner`。変えたら `derive.rs` の試験で確かめる |
| 図面の線や記号を変える | `sheet.rs` の `compose` |
| IFC の材料の名前から選ばれる仕上げを変える | `paint.rs` の `RULES`。上から順に調べるので、長い言葉を先に置く |
| 読める IFC の形を増やす | `ifc_geom.rs` の `Reader::item`。形の置き方を増やしたら、同じ形を見分ける `Reader::origin` も直す |
| 選び直した仕上げの引き継ぎ方を変える | `paint.rs` の `Rules` |

保存する項目を増やすときは、`#[serde(default)]` を付けると前に作ったファイルも読める。前のバージョンでは読めなくなる変更なら、`save.rs` の `FORMAT` を1つ上げる。

## 速さのための工夫

一見まわりくどい書き方には、次のような理由がある。

- 変わった所だけ求め直す（`Model::update`）：部材を2m四方の区画に分けておき、変わった部材と同じ区画で、高さの範囲も重なる部材だけを求め直す
- 隣の部材を高さで先に絞る（`Joiner::near`）：平面の位置だけで探すと、高層の建物では全階の部材が当たる。高さの範囲だけを1列に並べた表を二分探索し、関係のない部材は中身を読まずに飛ばす
- 同じ形は1つだけ持つ（`Model::place` の `shape_ids`）：寸法が同じ部材は形状を共有する
- 見えない所は調べない（`Engine::cull`）：まとまり → 32個の組 → 部材の順に、視野の外と隠れた所を省く
- 遠くは直方体で描く（`DETAIL_PX`）：画面で小さく見える部材には正確な形を使わない
- 3Dは、三角形を減らした段を使って形を保つ（`Pool::level`、`Look::chain`）：画面での大きさから段を選ぶので、大きな建物は遠くからでも箱にならない。ふだんの3Dは、葉を塊にまとめた段を使い、視点を動かしている間も解像度を下げない。リアルな表示（`Look::light`）のときだけ、動かしている間の解像度をGPUの時間に合わせて下げる（`View::pace`）
- 描くものの選び出しを並列に進める（`Engine::cull` の `Sorted`）：範囲ごとに別のスレッドで選び、元の順につなぐ。30万部材の街並みで、1コマの時間が約5ms 短くなった
- 重い計算は別のスレッドで進める（`Later`、`Model::share`）：建物のデータは複製せずに共有し、計算中に編集したときだけ複製する。図面の下見、数量表、視点の候補、レンダリング用の形状、IFC の書き出しに使う
- 番号を付けて、前の結果を使い回す（`Cache`、`Scene::version`）：番号が前と同じなら求め直さない
- 使わなくなった形状はまとめて捨てる（`Model::bloated`、`renumber`）：1つずつ番号を使い回すと、別のスレッドで作りかけの形状と取り違えるおそれがある。不要な分が十分たまったときと、別の建物を開いたときに、番号を付け直す
- レンダリング用の形状はGPUにだけ置く（`World::load`）：送り終えたら手元の並びを捨てる。視点を変えても送り直さない
- 取り込んだ3Dモデルは形を2つ持つ（`Shape3::coarse`）：画面、選択、図面には、画像の色を頂点に写した粗い形（1万2千三角形まで）を使い、元の細かい形と画像はレンダリングだけで使う
- レンダリングの計算は4通り用意する（`Programs::trace`）：画像を貼った形の有無と、街の外側の建物の有無の組み合わせごとに、使わない処理を含まないものを使う。1つにまとめると、画像を使わない建物でも約5%遅くなった
- 重い判定の前に、簡単な判定で候補を減らす（`ifc_forms.rs` の `six_faced`）：IFC の壁が傾いた壁かを調べるには、立体の角を誤差なしで求める必要があり、窓の多い外壁では1つに数秒かかる。先に面の数を数えて除くと、梅田の IFC の読み込みが約80秒から約4秒になった
- 重い形は1度だけ作る（`parts/figure.rs` の `figure`）：人の形は計算が重いので姿勢ごとに保存しておき、大きさだけを合わせる。この計算の中で rayon を使うと、同じ形を待ち合って止まることがあるので、専用のスレッドに分けている
- 近い照明を階層から選ぶ（`render/lamps.rs` の `Lamps`）：照明を近いものどうしでまとめ、まとまりごとに明るさの上限を求める。すでに選んだ24個より暗いまとまりは、中を調べずに除く
- 図面を1枚ずつ書き、メモリから除く（`export.rs` の `drawings`）：街並みの平面図では線が数百万本になる。全部の図面を計算してから書くと、その分のメモリが要る。1枚の中でも、同じ形の部材は三角形を共有する（`drawing.rs` の `Form`）
- メモリを一度に確保する（`Vec::with_capacity`、`chunks`）：何万回も呼ばれる所では、確保のやり直しが計算より重い

## 遅い所の調べ方

推測で直すと、効果のない所に手間をかけることになる。先に測ること。

変更で重くなっていないかは次のコマンドで確かめる。「レンダリングの準備」は、アプリと同じように GPU へ送るところまでを測る。決まった作業で実行した命令の数を `docs/work.tsv` の記録と比べ、5%以上増えていれば失敗とする。1つのスレッドで測るので、ほかの処理が動いていても値はほとんど変わらない。

```bash
target/release/light-bim work
```

意図した変更で重くなったときは、`--save` を付けて記録を更新する。単体テストなどと合わせた一連の確認は `scripts/check.sh` で行う。

操作ごとの時間は次のコマンドで測る。

```bash
target/release/light-bim ui-bench --skip 2 --limit 1 --out target/ui
```

`--skip` は 0 ねじれた高層ビル、1 高層ビル、2 高層ビル30棟（96,690部材）、3 と 4 は仕上げまで入った高層ビル2棟。動いている間に別のターミナルで次を実行すると、どの関数に時間がかかっているかが分かる。

```bash
sample light-bim 5 -file target/sample.txt
```

大きな建物で画面が止まる時間と、結果が出るまでの時間は次のコマンドで測る。視点を動かすときの1コマの時間は `navigate` で測る。

```bash
target/release/light-bim waits --file 建物.lbim
```

ほかの処理が動いていると、時間は2倍以上ばらつく。前のバージョンと今のバージョンを交互に測り、いちばん短い回どうしを比べる。`/usr/bin/time -l` で出る「instructions retired」（実行した命令の数）は、負荷の影響をほとんど受けない。

結果が変わっていないことは、`light-bim export` で前のバージョンと今のバージョンのPDF、DXF、IFCを作り、同じ内容かどうかで確かめられる。
