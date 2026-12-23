"""書き出した IFC を IfcOpenShell で検査する。

準備: python3 -m venv .venv && .venv/bin/pip install ifcopenshell pytest
使い方: .venv/bin/python tools/check_ifc.py 建物.ifc [rules]
rules を付けると、書式だけでなく EXPRESS の規則も調べる。
部材ごとに、形状から求めた体積と、書き出した数量（NetVolume）を比べる。
"""
import sys, collections
import ifcopenshell, ifcopenshell.validate, ifcopenshell.geom, ifcopenshell.util.element as el
import ifcopenshell.util.shape as sh
p=sys.argv[1]; f=ifcopenshell.open(p)
print('==', p.split('/')[-1], f.schema, len(list(f)), '行')
log=ifcopenshell.validate.json_logger(); ifcopenshell.validate.validate(f, log, express_rules=len(sys.argv)>2)
c=collections.Counter(str(s.get('message',''))[:260] for s in log.statements)
print('規格違反', len(log.statements)); [print('  ',n,m) for m,n in c.most_common(6)]
print({k:len(f.by_type(k)) for k in ['IfcBuildingStorey','IfcColumn','IfcBeam','IfcMember','IfcWall','IfcSlab','IfcFooting','IfcStairFlight','IfcCurtainWall','IfcOpeningElement','IfcWindow','IfcDoor','IfcGrid']})
s=ifcopenshell.geom.settings(); s.set('use-world-coords', True)
it=ifcopenshell.geom.iterator(s, f, 4, include=f.by_type('IfcBuildingElement'))
bad=[]; n=0; worst=collections.defaultdict(float); lo=[9e9]*3; hi=[-9e9]*3
if it.initialize():
    while True:
        r=it.get(); e=f.by_id(r.id); n+=1
        v=sh.get_volume(r.geometry); q=el.get_psets(e, qtos_only=True); want=next((x['NetVolume'] for x in q.values() if 'NetVolume' in x), None)
        vs=sh.get_vertices(r.geometry)
        for k in range(3): lo[k]=min(lo[k],float(vs[:,k].min())); hi[k]=max(hi[k],float(vs[:,k].max()))
        if want:
            d=abs(v/want-1); worst[e.is_a()]=max(worst[e.is_a()],d)
            if d>0.02: bad.append((e.is_a(), e.Name, round(v,4), round(want,4), e.Representation.Representations[0].RepresentationType))
        if not it.next(): break
products=[e for e in f.by_type('IfcBuildingElement') if e.Representation]
print('形状を読めた部材', n, '/', len(products), ' 範囲 m', [round(x,2) for x in lo], [round(x,2) for x in hi])
print('体積の差（種類ごとの最大）', {k:f'{v:.2%}' for k,v in worst.items()})
print('2%を超える部材', len(bad), collections.Counter((b[0],b[1],b[4]) for b in bad).most_common(6), bad[:3])
