# light-bim

木造・RC・鉄骨の躯体と、曲面を含む外装を組み立てるBIMの試作。大規模なモデルを少ないメモリで扱うことと、操作の快適さを重視している。Rust、wgpu、egui で書いている。

![ねじれた高層ビルの見本](docs/images/editor-twisted.jpg)

- 設計案：[docs/design.md](docs/design.md)
- 検証1（100万部材の表示）：[docs/verification-1.md](docs/verification-1.md)
- 検証2（高さ100mのビルの編集）：[docs/verification-2.md](docs/verification-2.md)
- 検証3（曲面のあるビルの編集）：[docs/verification-3.md](docs/verification-3.md)
- 検証4（図面とIFCの書き出し）：[docs/verification-4.md](docs/verification-4.md)

## 起動

```bash
scripts/bundle.sh && open target/LightBIM.app
```

建物は `~/Documents/LightBIM/` に `.lbim`（SQLite）として保存する。変更は操作のたびに自動で保存され、開き直した後も元に戻せる。

## 操作

| 操作 | 方法 |
|---|---|
| 視点の回転（3D） | 左ドラッグ。カーソルの下の点を中心に回る |
| 平行移動 | 右ドラッグ |
| 拡大・縮小 | スクロール、ピンチ |
| 移動（3D） | W A S D、Q / E（Shift で速く） |
| 範囲選択 | 平面では左ドラッグ、3Dでは Shift＋左ドラッグ |
| 長さの指定 | 1点目の後に `3640`、`910*4`、`3640,910` などを打って Enter |
| 向きの固定、スナップの解除 | Shift、Alt |
| 取り消し | Esc、右クリック |
| 機能の検索 | ⌘K（ひらがなや英語でも探せる） |

ツールのキーは画面の左に表示される。

## 曲線と意匠

| 作りたいもの | 方法 |
|---|---|
| 円弧の壁・梁・カーテンウォール | ツールの設定で「円弧」を選び、始点・終点・通過点の順にクリックする。通過点の代わりに矢高を打ってもよい |
| アーチ | 梁か斜材の「上への反り」に矢高を入れる |
| 曲線の床 | 「円」で描くか、多角形の途中で「次の辺を円弧にする」を選ぶ |
| 寄棟、L字などの屋根 | 小屋組で「寄棟」を選ぶ。多角形では軒の角を順にクリックし、Enter で閉じる |
| ヴォールト | 小屋組で「ヴォールト」を選ぶ |
| 窓とドア | 開口ツールで建具を選び、壁をクリックする |
| ねじれた建物、上へ絞った建物 | 部材を選んで「上の階へ」を押し、1階あたりの回転と拡大率を入れる |
| 仕上げの色 | 符号の「仕上げ」で選ぶ |

![曲線の壁とL字の寄棟](docs/images/editor-curves.jpg)

## 書き出し

- **図面（⌘P）**：平面図、伏図（梁と柱の符号入り）、断面図、立面図をPDFにする。通り芯と階高の寸法は自動で入る
- **寸法ツール（M）**：2点と寸法線の位置をクリックすると、平面に寸法を書き込める。図面にも載る
- **IFC**：「ファイル」から IFC4 で書き出す

![図面の下見](docs/images/editor-sheets.jpg)

## 部材どうしの取り合い

部材は通り芯や端点に合わせて置くだけでよく、端の位置は自動で決まる。

- RC・鉄骨：柱が優先。梁は柱の面で止まる
- 木：梁が優先。管柱は梁の下端で止まり、通し柱では梁が止まる
- 小梁は大梁の側面で止まり、梁や壁の角は隙間なく納まる
- 梁の下の壁は、梁の下端で止まる
- 円弧の壁や梁、傾いた柱でも同じように納まる（アーチは柱でだけ止まる）

## ソースの構成

| ファイル | 内容 |
|---|---|
| `doc.rs` | 編集データ（符号、階、通り芯、部材）、自動保存、Undo |
| `derive.rs` | 部材の取り合いの計算、変更箇所だけの更新、躯体の点検 |
| `build.rs` | 一括配置、割付、小屋組、見本の建物 |
| `app/` | 画面。`tools.rs` が作図とスナップ、`viewport.rs` が平面と3D、`panels.rs` がパネル、`shell.rs` がウィンドウ |
| `scene.rs`、`pick.rs` | 表示用の索引、選択 |
| `path.rs`、`roof.rs` | 円弧の計算、多角形から屋根面を求める計算 |
| `geometry.rs` | 形状の生成、クラスタへの分割と量子化 |
| `engine.rs`、`occlusion.rs`、`pool.rs`、`streamer.rs`、`shader.wgsl` | 描画、隠れた部材の判定、上限付きの形状キャッシュ |
| `drawing.rs`、`sheet.rs`、`pdf.rs` | 切り口と隠線処理、図面の割り付け、PDFの書き出し |
| `ifc.rs`、`export.rs` | IFC4 の書き出し、書き出しの共通処理 |
| `scenario.rs` | 画面に出さずに、クリックとキー入力で操作を試す自動確認と計測 |
| `bench.rs`、`model.rs`、`store.rs` | 100万部材の検証 |

## テスト

```bash
cargo test --release
```

```bash
cargo run --release -- ui-test    # 操作の自動確認（画像は target/ui）
```

```bash
cargo run --release -- export --file 建物.lbim    # 画面を開かずに図面とIFCを書き出す
```

IFC の検査には `tools/check_ifc.py`（IfcOpenShell を使う）がある。
