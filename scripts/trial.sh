#!/bin/sh
# Swift の画面の試作を、今の LightBIM とは別のアプリとして作る。
# 使い方：sh scripts/trial.sh 出力先のフォルダ [Rust の本体（.dylib）]
set -eu
cd "$(dirname "$0")/.."
to=$1
core=${2:-target/release/liblight_bim.dylib}
name="LightBIM 試作"
# iCloud の対象の場所では、付加情報が付いて署名できないので、別の場所で作ってから写す
out=$(mktemp -d)
inner=$out/LightBIM_内部
if pgrep -x LightBIM_trial >/dev/null; then
  echo "$name が起動しています。終了してから、もう一度実行してください。" >&2
  exit 1
fi
app="$out/$name.app/Contents"
mkdir -p "$app/MacOS" "$app/Resources" "$inner"
cp scripts/LightBIM.icns "$app/Resources/LightBIM.icns"
cc -O2 -Wall -framework CoreFoundation scripts/launcher.c -o "$app/MacOS/LightBIM_trial"
cat > "$app/Info.plist" <<P
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleExecutable</key><string>LightBIM_trial</string>
  <key>CFBundleIconFile</key><string>LightBIM</string>
  <key>CFBundleIdentifier</key><string>local.light-bim-swift</string>
  <key>CFBundleName</key><string>$name</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>1.0</string>
  <key>CFBundleDevelopmentRegion</key><string>ja</string>
  <key>CFBundleLocalizations</key><array><string>ja</string></array>
  <key>LSMinimumSystemVersion</key><string>27.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSDocumentsFolderUsageDescription</key><string>建物のファイルを、書類フォルダの LightBIM に保存します。</string>
</dict></plist>
P
xattr -cr "$out/$name.app"
codesign --force --sign - "$out/$name.app"
sh scripts/swift.sh "$inner" "$core"
mkdir -p "$to"
# 起動用のアプリは、中身が変わったときだけ替える。毎回替えると、書類フォルダの使用の許可を聞き直される。
same() { cmp -s "$app/$1" "$to/$name.app/Contents/$1"; }
if ! { same Info.plist && same Resources/LightBIM.icns && codesign --verify "$to/$name.app" 2>/dev/null; }; then
  ditto "$out/$name.app" "$to/$name.app"
fi
ditto "$inner" "$to/LightBIM_内部"
echo "$to に $name.app と LightBIM_内部 を作成（元のコード：$(git rev-parse --short HEAD)）"
