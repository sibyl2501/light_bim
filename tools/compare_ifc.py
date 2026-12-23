"""2つの IFC の、種類ごとの体積の合計と建物の大きさを比べる。

使い方: .venv/bin/python tools/compare_ifc.py 元.ifc 読み込んで書き出し直したもの.ifc
"""
import sys, collections, multiprocessing
import ifcopenshell, ifcopenshell.geom, ifcopenshell.util.shape as sh

def total(path):
    f = ifcopenshell.open(path)
    s = ifcopenshell.geom.settings(); s.set('use-world-coords', True)
    v = collections.defaultdict(float); lo = [9e9] * 3; hi = [-9e9] * 3
    kinds = [k for k in ('IfcBuildingElement', 'IfcFurnishingElement', 'IfcDistributionElement') if f.by_type(k)]
    it = ifcopenshell.geom.iterator(s, f, 4, include=[e for k in kinds for e in f.by_type(k)])
    if it.initialize():
        while True:
            r = it.get(); e = f.by_id(r.id)
            if not e.is_a() in ('IfcWindow', 'IfcDoor'):
                v[e.is_a().replace('StandardCase', '')] += sh.get_volume(r.geometry)
            p = sh.get_vertices(r.geometry)
            for k in range(3): lo[k] = min(lo[k], p[:, k].min()); hi[k] = max(hi[k], p[:, k].max())
            if not it.next(): break
    return v, [float(h - l) for l, h in zip(lo, hi)]

if __name__ == '__main__':
    with multiprocessing.Pool(2) as pool:
        (a, sa), (b, sb) = pool.map(total, sys.argv[1:3])
    for k in sorted(set(a) | set(b)):
        print(f'{k:28} {a.get(k, 0):10.4f} {b.get(k, 0):10.4f}')
    x, y = sum(a.values()), sum(b.values())
    print(f'{"合計":26} {x:10.4f} {y:10.4f}  差 {y / x - 1:+.2%}')
    print('大きさ m', [round(v, 3) for v in sa], [round(v, 3) for v in sb])
