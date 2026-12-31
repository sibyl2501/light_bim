# 道路・交通と橋・水辺の部品

「部品」（N）を開き、右欄で部品名を検索して配置する。正面は −Y、原点は平面の中心で、高さは下端を指定する。「複写」（P）を使うと、柵や舗装材を等間隔に並べられる。

| 分類 | 部品 |
|---|---|
| 道路・交通 | 車両用信号機、歩行者用信号機、車両進入禁止標識、ガードレール、誘導ブロック、警告ブロック、バス停上屋、視線誘導柱、側溝グレーチング |
| 橋・水辺 | トラス歩道橋、橋脚、遊歩道デッキ、岸壁、係船柱、岸壁防舷材、水辺の転落防止柵 |

## 旧バージョンと併用するとき

新しく作った建物は形式10になり、形式9までのバージョンでは開けない。前からある形式9の建物は、開いて編集しただけでは形式が上がらない。「道路・交通と橋・水辺の部品を追加」を押すと、足りない部品の符号が加わり、形式が10になる。元に戻しても履歴に新しい符号が残るので、形式は下がらない。前のバージョンでも使う建物は、複写してから試す。

## 架空の街区で試す

リポジトリのルートで実行する。実在する地区のデータや追加の画像は不要。見本の出力先には未使用のファイル名を指定する。

```sh
cargo build --locked --release --workspace
target/release/light-bim-city urban-demo --out target/urban.lbim
target/release/light-bim render --file target/urban.lbim --scene 運河の上から --samples 8 --out target/canal.png
target/release/light-bim render --file target/urban.lbim --scene バス停と横断歩道 --samples 8 --out target/bus.png
target/release/light-bim render --file target/urban.lbim --scene 橋の上 --samples 8 --out target/bridge.png
```

水面から歩道までの高さは3m。長さ12mのトラス歩道橋を2つ置き、中央の橋脚で支える。標準寸法では橋とデッキの下端から歩行面までが320mmなので、下端を水面から2,680mmの位置に置く。

## 形状の共有と検査

```sh
cargo test --locked --release --workspace urban -- --nocapture --test-threads=1
cargo test --locked --release --workspace
```

- 符号だけの空の建物では形状を作らない。同じ寸法の16種類を1組と100組置き、向きを変えても通常表示の形状数とレンダリングの三角形数が増えないことを検査する。
- `World::bytes()` の集計対象は探索用の階層、配置情報、三角形。実行中のアプリ全体のメモリとは区別する。配置ごとのデータは個数に応じて増える。
- 既存の92部品の順序を維持する。新しい部品の番号は92〜107。
- 信号は赤で固定し、照明計算の対象に含めない。部品は景観検討用の簡略形状で、寸法を変えると構成材も全体に合わせて伸縮する。道路からの自動配置や構造設計は対象外。
