# light-bim

IFC の建物をリアルに見ることと、木造・RC・鉄骨の建物を自分で組み立てることができる BIM の試作。大規模なモデルを少ないメモリで扱うことと、操作の快適さを重視している。画面は Swift、処理と描画は Rust と wgpu で書いている。macOS 27 以降で動く。

- 見る：IFC を開くと、色と材料の名前から仕上げを選び、実際の日差しと周辺を加えて表示する
- 作る：躯体、曲面の外装、建具、家具を組み立て、図面、IFC、レンダリング画像にする

![見本の図書館のレンダリング](docs/images/library-dusk.jpg)

| 文書 | 内容 |
|---|---|
| [使い方](docs/usage.md) | 画面、操作、編集、レンダリング、書き出し、画面を開かずに使うコマンド |
| [コードの読み方](docs/reading-guide.md) | 処理の流れの図、読む順番、ファイルの分担 |
| [設計案](docs/design.md) | 目標、メモリの使い方、UIの方針 |
| [改善点の一覧](docs/improvements.md) | 見つかった問題と対応の状況 |
| [検証の記録](docs/verification/README.md) | 機能を加えたり速くしたりしたときに、調べたことと測った結果（45件） |
| [幾何カーネルの計画](docs/kernel-plan.md)、[検証](docs/kernel-verification.md) | 立体の足し引きをする計算の仕組みと、正しさ、速さ |
| [テクスチャのメモリを減らす案](docs/texture-memory.md) | 画質を保ったまま、画像の転送に使うメモリを減らす方法の検討 |

## できること

![作図の画面](docs/images/screen-split.jpg)

- IFC2X3 と IFC4 を開き、材料の名前から仕上げを選んで表示する。約20万部材（263MB）の街並みは約4秒で読み込む
- 木造、RC、鉄骨の躯体、曲面の壁と屋根、建具、家具を組み立てる。部材の端の位置は、取り合いの決まりから自動で決まる
- 太陽と空の光、照明、素材の反射を計算した画像を作る
- 平面図、伏図、断面図、立面図、表を PDF と DXF に、建物を IFC4 に書き出す
- glTF の3Dモデルを部品として置く

操作の方法は [使い方](docs/usage.md) にある。

## 起動

```bash
scripts/bundle.sh desktop && open ~/Desktop/LightBIM.app
```

デスクトップに次の2つを置く。

- `LightBIM.app`：起動だけを受け持つ小さなアプリ（`scripts/launcher.c`）。同じ場所かデスクトップにある `LightBIM_内部` を読み込む
- `LightBIM_内部`：プログラム本体。更新するときはアプリを終了して、このフォルダだけを差し替える

ビルドには rustup と、macOS 27 に対応した Xcode が要る。Rust の版は `rust-toolchain.toml` で決めてあり、rustup が自動で用意する。もう一度 `scripts/bundle.sh desktop` を実行すると、`LightBIM_内部` が新しくなる。`LightBIM.app` はアイコンや設定が変わったときだけ入れ替わる。前のバージョンは `target/dist/前の版` に1つ残るので、戻したいときはその中身を使う。

## ソースの構成

| フォルダ | 内容 |
|---|---|
| `src/` | 本体（Rust とシェーダー）。編集データ、立体の計算、描画、操作、ファイルの受け渡し |
| `native/` | Swift の画面 |
| `crates/kernel/` | 立体の足し引きをする幾何カーネル。本体からは独立している |
| `crates/city/` | 実在する街並みと架空の都市を組み立てるコマンド（`light-bim-city`）。アプリには含まれない |
| `scripts/` | アプリの組み立て（`bundle.sh`）、一連の確認（`check.sh`）、街並みの元のデータの取得（`sources.sh`） |
| `tools/` | IFC と DXF を外から調べる Python のスクリプト |
| `examples/` | テクスチャのメモリを測る試験用のコード |
| `docs/` | 文書、画像、検証の記録、処理の重さの記録（`work.tsv`） |

処理の流れの図、読む順番、ファイルの分担、単位などの約束は [コードの読み方](docs/reading-guide.md) にまとめた。コーディングエージェントに作業を頼むときの決まりは [AGENTS.md](AGENTS.md) にある（`CLAUDE.md` は、これを読み込むだけのファイル）。

## テスト

コードを変えたら、次の一連の確認を行う。clippy、本体と Swift の画面のビルド、単体テスト、幾何カーネルのテスト、処理の重さの確認、操作の自動確認を順に進め、数分から十数分かかる。

```bash
sh scripts/check.sh
```

`quick` を付けると、最後の操作の自動確認を省く。

```bash
sh scripts/check.sh quick
```

1つずつ行うときは次のコマンドを使う。1つ目は単体テスト、2つ目は操作の自動確認である。操作の自動確認は、ウィンドウを開かずに作図面を動かし、設定には Swift の画面と同じ指示を送って確かめる。画像は `target/ui` に残る。`--only basics` のように題材を指定すると、その題材だけを確かめる。

```bash
cargo test --release --workspace
```

```bash
cargo run --release -- ui-test
```

`tools/` には、IFC を調べる `check_ifc.py`、読み込みの試験用に IFC を作る `make_ifc.py`、2つの IFC を比べる `compare_ifc.py`（どれも IfcOpenShell を使う）と、DXF を調べる `check_dxf.py`（ezdxf を使う）がある。

## ライセンスと出典

コードは [MIT ライセンス](LICENSE) で公開している。

街並みの元のデータと、組み立てた街並みのファイルは、リポジトリに入れていない。文書に載せた実在する街並みの画像は、次のデータを加工して作成した。データごとの使い方は、[霞が関](docs/verification/22.md#出典)、[大阪](docs/verification/36.md#元のデータ)の記録にある。

| データ | 使った内容 | 利用条件 |
|---|---|---|
| [3D都市モデル（Project PLATEAU）](https://www.mlit.go.jp/plateau/) 千代田区・大阪市（2025年度） | 建物の外形、道路 | [PLATEAU のサイトポリシー](https://www.mlit.go.jp/plateau/site-policy/) |
| [国土地理院の地理院タイル](https://maps.gsi.go.jp/development/ichiran.html)（標高タイル、写真） | 地面の高さ、屋上の色 | 出典の記載 |
| [© OpenStreetMap contributors](https://www.openstreetmap.org/copyright/ja) | 道路、橋、川、樹木、新しい建物 | ODbL |

`light-bim-city` で組み立てた実在する街並みのファイルや、そこから書き出した IFC を配るときは、OpenStreetMap のデータを含むので、ODbL にして上の出典を書く。
