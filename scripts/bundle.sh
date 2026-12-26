#!/bin/sh
# 起動用の LightBIM.app と、本体を入れた「LightBIM_内部」フォルダを作る（出力: target/dist）。
# 引数に desktop を付けると、デスクトップに置く。すでにあれば「LightBIM_内部」を差し替え、LightBIM.app はアイコンなどが変わったときだけ替える。
set -eu
cd "$(dirname "$0")/.."
cargo build --release
dist=target/dist
inner=LightBIM_内部
# iCloud の対象の場所では、付加情報が付いて署名できないので、別の場所で作ってから写す
made=$(mktemp -d)
trap 'rm -rf "$made"' EXIT

app=$made/LightBIM.app/Contents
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
  <key>CFBundleShortVersionString</key><string>2.0</string>
  <key>CFBundleDevelopmentRegion</key><string>ja</string>
  <key>CFBundleLocalizations</key><array><string>ja</string></array>
  <key>LSMinimumSystemVersion</key><string>27.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>UTExportedTypeDeclarations</key><array><dict>
    <key>UTTypeIdentifier</key><string>local.light-bim.building</string>
    <key>UTTypeDescription</key><string>LightBIM の建物</string>
    <key>UTTypeConformsTo</key><array><string>public.data</string></array>
    <key>UTTypeTagSpecification</key><dict><key>public.filename-extension</key><array><string>lbim</string></array></dict>
  </dict></array>
  <key>UTImportedTypeDeclarations</key><array><dict>
    <key>UTTypeIdentifier</key><string>org.buildingsmart.ifc</string>
    <key>UTTypeDescription</key><string>IFC</string>
    <key>UTTypeConformsTo</key><array><string>public.data</string></array>
    <key>UTTypeTagSpecification</key><dict><key>public.filename-extension</key><array><string>ifc</string></array></dict>
  </dict></array>
  <key>CFBundleDocumentTypes</key><array><dict>
    <key>CFBundleTypeName</key><string>LightBIM の建物</string>
    <key>CFBundleTypeRole</key><string>Editor</string>
    <key>CFBundleTypeIconFile</key><string>LightBIM</string>
    <key>LSHandlerRank</key><string>Owner</string>
    <key>LSItemContentTypes</key><array><string>local.light-bim.building</string></array>
  </dict><dict>
    <key>CFBundleTypeName</key><string>IFC</string>
    <key>CFBundleTypeRole</key><string>Viewer</string>
    <key>LSHandlerRank</key><string>Alternate</string>
    <key>LSItemContentTypes</key><array><string>org.buildingsmart.ifc</string></array>
  </dict></array>
  <key>NSDocumentsFolderUsageDescription</key><string>建物のファイルを、書類フォルダの LightBIM に保存します。</string>
</dict></plist>
P
xattr -cr "$made/LightBIM.app"
codesign --force --sign - "$made/LightBIM.app"

# 画面は Swift、処理は Rust で作る
sh scripts/swift.sh "$made/$inner" "${CARGO_TARGET_DIR:-target}/release/liblight_bim.dylib"
commit=$(git rev-parse --short HEAD 2>/dev/null || echo 不明)
[ -z "$(git status --porcelain -- src native Cargo.toml Cargo.lock 2>/dev/null)" ] || commit="$commit に未コミットの変更を加えたもの"
cat > "$made/$inner/このフォルダについて.txt" <<T
LightBIM の本体です。LightBIM.app が、このフォルダの liblight_bim.dylib（画面）と libLightBIM_core.dylib（処理）を読み込んで動きます。

作成日時：$(date '+%Y-%m-%d %H:%M')
元のコード：$commit

更新するとき：LightBIM を終了し、このフォルダを新しいものに丸ごと置き換えてください。LightBIM.app はそのままで構いません。
置く場所：LightBIM.app と同じ場所。フォルダの名前は変えないでください。
作った建物：書類フォルダの LightBIM にあります。このフォルダを差し替えても消えません。
T
mkdir -p "$dist"
rm -rf "$dist/LightBIM.app" "$dist/$inner"
ditto "$made/LightBIM.app" "$dist/LightBIM.app"
ditto "$made/$inner" "$dist/$inner"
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
  ditto "$made/LightBIM.app" "$to/LightBIM.app"
  touch "$to/LightBIM.app"
  echo "デスクトップの LightBIM.app を新しくしました"
fi
# 途中で失敗しても古い本体が残るよう、写し終えてから入れ替える。前の版は1つだけ残す。
new=$to/.$inner.new
rm -rf "$new"
ditto "$made/$inner" "$new"
if [ -e "$to/$inner" ]; then
  rm -rf "$dist/前の版"
  mv "$to/$inner" "$dist/前の版"
fi
mv "$new" "$to/$inner"
echo "デスクトップの $inner を差し替えました（前の版は $dist/前の版）"
