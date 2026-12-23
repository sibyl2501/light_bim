#!/bin/sh
# 起動用の LightBIM.app と、本体を入れた「LightBIM_内部」フォルダを作る（出力: target/dist）。
# 引数に desktop を付けると、デスクトップに置く。すでにあれば「LightBIM_内部」を差し替え、LightBIM.app はアイコンなどが変わったときだけ替える。
set -eu
cd "$(dirname "$0")/.."
cargo build --release
dist=target/dist
inner=LightBIM_内部

app=$dist/LightBIM.app/Contents
mkdir -p "$app/MacOS" "$app/Resources"
# アイコンは scripts/icon.swift で描いたもの
cp scripts/LightBIM.icns "$app/Resources/LightBIM.icns"
cc -O2 -Wall -framework CoreFoundation scripts/launcher.c -o "$app/MacOS/LightBIM"
cat > "$app/Info.plist" <<'P'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleExecutable</key><string>LightBIM</string>
  <key>CFBundleIconFile</key><string>LightBIM</string>
  <key>CFBundleIdentifier</key><string>local.light-bim</string>
  <key>CFBundleName</key><string>LightBIM</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>1.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSDocumentsFolderUsageDescription</key><string>建物のファイルを、書類フォルダの LightBIM に保存します。</string>
</dict></plist>
P
# 一度開くとmacOSが付加情報を付け、再署名に失敗するので取り除く
xattr -cr "$dist/LightBIM.app"
codesign --force --sign - "$dist/LightBIM.app"

mkdir -p "$dist/$inner"
cp target/release/liblight_bim.dylib "$dist/$inner/liblight_bim.dylib"
commit=$(git rev-parse --short HEAD 2>/dev/null || echo 不明)
[ -z "$(git status --porcelain -- src Cargo.toml Cargo.lock 2>/dev/null)" ] || commit="$commit に未コミットの変更を加えたもの"
cat > "$dist/$inner/このフォルダについて.txt" <<T
LightBIM の本体です。LightBIM.app が、このフォルダの liblight_bim.dylib を読み込んで動きます。

作成日時：$(date '+%Y-%m-%d %H:%M')
元のコード：$commit

更新するとき：LightBIM を終了し、このフォルダを新しいものに丸ごと置き換えてください。LightBIM.app はそのままで構いません。
置く場所：LightBIM.app と同じ場所。フォルダの名前は変えないでください。
作った建物：書類フォルダの LightBIM にあります。このフォルダを差し替えても消えません。
T
echo "$dist に LightBIM.app と $inner を作成"

[ "${1:-}" = desktop ] || exit 0
to=$HOME/Desktop
if pgrep -x LightBIM >/dev/null; then
  echo "LightBIM が起動しています。終了してから、もう一度実行してください。" >&2
  exit 1
fi
# 起動用のアプリは、アイコンや設定が変わったときだけ入れ替える。毎回替えると、書類フォルダの使用の許可を聞き直される。
same() { cmp -s "$app/$1" "$to/LightBIM.app/Contents/$1"; }
if ! { same Info.plist && same Resources/LightBIM.icns; }; then
  rm -rf "$to/LightBIM.app"
  ditto "$dist/LightBIM.app" "$to/LightBIM.app"
  touch "$to/LightBIM.app"
  echo "デスクトップの LightBIM.app を新しくしました"
fi
# 途中で失敗しても古い本体が残るよう、写し終えてから入れ替える。前の版は1つだけ残す。
new=$to/.$inner.new
rm -rf "$new"
ditto "$dist/$inner" "$new"
if [ -e "$to/$inner" ]; then
  rm -rf "$dist/前の版"
  mv "$to/$inner" "$dist/前の版"
fi
mv "$new" "$to/$inner"
echo "デスクトップの $inner を差し替えました（前の版は $dist/前の版）"
