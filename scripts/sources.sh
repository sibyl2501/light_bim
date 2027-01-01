#!/bin/sh
# 街並みの元データを、公開元から取得する。使い方：sh scripts/sources.sh [保存先のフォルダ]
# 保存先を省くと、再起動しても消えない ~/Library/Application Support/light-bim/sources に置く。すでにあるファイルは取り直さない。
# できるフォルダ：umeda、nakanoshima、roads、photo（light-bim-city osaka に渡す）、hakone（light-bim-city tokyo3 に渡す）。利用条件は docs/verification/36.md にある。
set -eu
out=${1:-$HOME/Library/Application Support/light-bim/sources}
mkdir -p "$out/umeda" "$out/nakanoshima" "$out/roads" "$out/hakone"
get() { # 保存先 URL [curl への追加の引数]
  [ -s "$1" ] && return
  to=$1 url=$2
  shift 2
  curl -sSf --retry 3 -m 280 -A "city-model-builder/1.0" "$@" -o "$to.part" "$url" && mv "$to.part" "$to"
}

# 3D都市モデル（Project PLATEAU、大阪市 2025年度）の建物と道路
city=https://assets.cms.plateau.reearth.io/assets/10/a0aecb-67d1-4463-92d5-d67c99f3b8b6/27100_osaka-shi_city_2025_citygml_1_op/udx
plateau() { # 保存先のフォルダ 区画の番号…
  dir=$1
  shift
  for code; do
    for kind in bldg tran; do
      get "$dir/${code}_${kind}_6697_op.gml.gz" "$city/$kind/${code}_${kind}_6697_op.gml" -H "Accept-Encoding: gzip"
      gzip -t "$dir/${code}_${kind}_6697_op.gml.gz"
    done
  done
}
plateau "$out/umeda" 52350339 52350349 52350430 52350440
plateau "$out/nakanoshima" 52350329 52350420

# 標高タイル（地理院タイル）
dem() { # 保存先のフォルダ 種類 縮尺 x y
  get "$1/dem_$3_$4_$5.png" "https://cyberjapandata.gsi.go.jp/xyz/$2/$3/$4/$5.png"
}
for x in 28716 28717; do for y in 13011 13012; do dem "$out/umeda" dem5a_png 15 $x $y; done; done
for t in "28716 13013" "28717 13013" "28718 13013" "28718 13012"; do dem "$out/nakanoshima" dem5a_png 15 $t; done
for x in $(seq 14515 14521); do for y in $(seq 6472 6479); do dem "$out/hakone" dem_png 14 $x $y; done; done
for x in $(seq 29034 29038); do for y in $(seq 12948 12953); do dem "$out/hakone" dem5a_png 15 $x $y; done; done

# 空中写真（地理院タイルの「写真」、1画素が約0.5m）。建物ごとの屋上の色を読むために使い、写真そのものはモデルに入れない。
# 大阪の遠景まで：北緯34.684〜34.712度、東経135.485〜135.516度、575枚。同時に4枚ずつ取得する。
mkdir -p "$out/photo"
for x in $(seq 229729 229751); do for y in $(seq 104090 104114); do echo "$x $y"; done; done | OUT=$out xargs -n 2 -P 4 sh -c '
  f="$OUT/photo/$1-$2.jpg"
  [ -s "$f" ] || { curl -sSf --retry 3 -m 60 -A "city-model-builder/1.0" -o "$f.part" "https://cyberjapandata.gsi.go.jp/xyz/seamlessphoto/18/$1/$2.jpg" && mv "$f.part" "$f"; }' get

# 地図（OpenStreetMap）。取得するたびに、その時点の内容になる。
osm() { # 保存先 問い合わせの文
  get "$1" https://overpass-api.de/api/interpreter --data-urlencode "data=$2"
}
osm "$out/umeda/umeda_osm.json" '[out:json][timeout:90][bbox:34.6975,135.4895,34.7090,135.5035];
(nwr["building"];nwr["building:part"];way["highway"];node["highway"];nwr["natural"];way["railway"];node["railway"];nwr["man_made"];nwr["leisure"];nwr["landuse"];way["area:highway"];nwr["barrier"];nwr["amenity"~"shelter|fountain"];nwr["place"="square"];);out body geom;'
near=34.6895,135.4975,34.6975,135.5105
wide=34.6850,135.4930,34.7020,135.5140
osm "$out/nakanoshima/naka_osm.json" "[out:json][timeout:90];
(nwr[\"building\"]($near);nwr[\"building:part\"]($near);way[\"highway\"]($near);node[\"highway\"]($near);nwr[\"natural\"]($wide);nwr[\"waterway\"]($wide);
nwr[\"landuse\"~\"grass|forest|village_green|flowerbed|recreation_ground\"]($near);nwr[\"leisure\"]($near);nwr[\"man_made\"]($near);nwr[\"bridge\"]($near);nwr[\"barrier\"]($near);nwr[\"historic\"]($near);nwr[\"amenity\"=\"fountain\"]($near););out body geom;"
osm "$out/roads/osaka_roads.json" '[out:json][timeout:60][bbox:34.6858,135.4848,34.7114,135.5165];
(way["highway"~"^(motorway|trunk|primary|secondary|tertiary|unclassified|residential|service|motorway_link|trunk_link|primary_link|secondary_link|tertiary_link)$"];way["highway"="footway"]["footway"="crossing"];node["highway"="traffic_signals"];node["crossing"="traffic_signals"];way["barrier"="guard_rail"];);out body geom;'
du -sh "$out"/*
