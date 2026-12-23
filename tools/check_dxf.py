"""書き出した DXF を ezdxf で検査し、画像にもする。

準備: .venv/bin/pip install ezdxf
使い方: .venv/bin/python tools/check_dxf.py フォルダー
"""
import sys, glob, collections
import ezdxf
bad = 0
for p in sorted(glob.glob(sys.argv[1] + '/*.dxf')):
    d = ezdxf.readfile(p); a = d.audit(); m = d.modelspace()
    bad += len(a.errors)
    if a.errors or '1F 平面図' in p or '建具表' in p:
        c = collections.Counter(e.dxftype() for e in m)
        text = [e.dxf.text for e in m.query('TEXT')][:4]
        print(p.split('/')[-1], d.dxfversion, d.encoding, '誤り', len(a.errors), '修正', len(a.fixes), dict(c), text, [l.dxf.name for l in d.layers][:9])
print('検査した図面', len(glob.glob(sys.argv[1] + '/*.dxf')), '誤り', bad)
