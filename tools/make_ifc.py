"""IFC の読み込みを試すためのファイルを IfcOpenShell で作る。

使い方: .venv/bin/python tools/make_ifc.py 出力先
light-bim の書き出しでは使わない書き方（フィート、複写した形、切り取り、面の集まり、円弧の曲線、
遠く離れた座標）を含む。
"""
import sys, math, os
import ifcopenshell, ifcopenshell.guid

def build(schema, path, unit, origin):
    f = ifcopenshell.file(schema=schema)
    new = lambda: ifcopenshell.guid.new()
    k = 1.0 / unit  # m からファイルの単位へ
    P = lambda *v: f.createIfcCartesianPoint([float(x) * k for x in v])
    D = lambda *v: f.createIfcDirection([float(x) for x in v])
    A = lambda o=(0, 0, 0), z=(0, 0, 1), x=(1, 0, 0): f.createIfcAxis2Placement3D(P(*o), D(*z), D(*x))
    if schema == 'IFC2X3':
        person = f.createIfcPerson(None, 'x'); org = f.createIfcOrganization(None, 'x')
        app = f.createIfcApplication(org, '1', 'test', 'test')
        own = f.createIfcOwnerHistory(f.createIfcPersonAndOrganization(person, org), app, None, 'ADDED', None, None, None, 0)
    else:
        own = None
    if unit == 1.0:
        length = f.createIfcSIUnit(None, 'LENGTHUNIT', None, 'METRE')
    else:
        metre = f.createIfcSIUnit(None, 'LENGTHUNIT', None, 'METRE')
        dims = f.createIfcDimensionalExponents(1, 0, 0, 0, 0, 0, 0)
        length = f.createIfcConversionBasedUnit(dims, 'LENGTHUNIT', 'FOOT', f.createIfcMeasureWithUnit(f.createIfcLengthMeasure(unit), metre))
    degree = f.createIfcConversionBasedUnit(f.createIfcDimensionalExponents(0, 0, 0, 0, 0, 0, 0), 'PLANEANGLEUNIT', 'DEGREE',
        f.createIfcMeasureWithUnit(f.createIfcPlaneAngleMeasure(math.pi / 180), f.createIfcSIUnit(None, 'PLANEANGLEUNIT', None, 'RADIAN')))
    ctx = f.createIfcGeometricRepresentationContext(None, 'Model', 3, 1e-5, A(), None)
    project = f.createIfcProject(new(), own, '試験', None, None, None, None, [ctx], f.createIfcUnitAssignment([length, degree]))
    def place(parent, *a): return f.createIfcLocalPlacement(parent, A(*a))
    base = place(None, origin)
    site = f.createIfcSite(new(), own, 'Site', None, None, base, None, None, 'ELEMENT', None, None, None, None, None)
    bldg = f.createIfcBuilding(new(), own, 'B', None, None, place(base), None, None, 'ELEMENT', None, None, None)
    storeys = [f.createIfcBuildingStorey(new(), own, n, None, None, place(bldg.ObjectPlacement, (0, 0, z)), None, None, 'ELEMENT', z * k) for n, z in [('Level 1', 0.0), ('Level 2', 3.0)]]
    f.createIfcRelAggregates(new(), own, None, None, project, [site]); f.createIfcRelAggregates(new(), own, None, None, site, [bldg])
    f.createIfcRelAggregates(new(), own, None, None, bldg, storeys)
    body = lambda items, kind='SweptSolid': f.createIfcProductDefinitionShape(None, None, [f.createIfcShapeRepresentation(ctx, 'Body', kind, items)])
    a2 = lambda x=0, y=0, d=(1, 0): f.createIfcAxis2Placement2D(P(x, y), D(*d))
    rect = lambda w, h, x=0, y=0: f.createIfcRectangleProfileDef('AREA', None, a2(x, y), w * k, h * k)
    ext = lambda p, h, at=None, d=(0, 0, 1): f.createIfcExtrudedAreaSolid(p, at or A(), D(*d), h * k)
    poly = lambda pts: f.createIfcArbitraryClosedProfileDef('AREA', None, f.createIfcPolyline([P(*p) for p in pts] + [P(*pts[0])]))
    items = {0: [], 1: []}
    def add(kind, name, at, shape, level=0, **more):
        args = dict(GlobalId=new(), OwnerHistory=own, Name=name, ObjectPlacement=at, Representation=shape); args.update(more)
        e = f.create_entity(kind, **args); items[level].append(e); return e
    s0 = storeys[0].ObjectPlacement
    c, s = math.cos(math.radians(30)), math.sin(math.radians(30))
    # 30度傾いた壁と、窓、ドア
    at = place(s0, (1, 2, 0), (0, 0, 1), (c, s, 0))
    w = add('IfcWallStandardCase' if schema == 'IFC2X3' else 'IfcWall', 'Basic Wall', at, body([ext(rect(6.0, 0.2, 3.0, 0.0), 3.0)]))
    for x, z, ww, hh, kind in [(1.0, 0.9, 1.6, 1.2, 'IfcWindow'), (4.0, 0.0, 0.9, 2.1, 'IfcDoor')]:
        oat = place(at, (x, 0, z))
        o = f.create_entity('IfcOpeningElement', GlobalId=new(), OwnerHistory=own, Name='o', ObjectPlacement=oat, Representation=body([ext(rect(ww, 0.4, ww / 2, 0), hh)]))
        f.createIfcRelVoidsElement(new(), own, None, None, w, o)
        d = add(kind, kind[3:], place(oat), body([ext(rect(ww, 0.05, ww / 2, 0), hh)]), OverallHeight=hh * k, OverallWidth=ww * k)
        f.createIfcRelFillsElement(new(), own, None, None, o, d)
    # 斜めの面で切り取った壁（屋根がないので、立体のまま残る）
    half = f.createIfcHalfSpaceSolid(f.createIfcPlane(A((0, 0, 3.0), (-0.5, 0, 1.0), (1, 0, 0.5))), False)
    add('IfcWall', 'Clipped', place(s0, (0, 10, 0)), body([f.createIfcBooleanClippingResult('DIFFERENCE', ext(rect(4.0, 0.2, 2.0, 0), 4.0), half)], 'Clipping'))
    # 同じ形を複写した H 形の柱
    shape = f.createIfcShapeRepresentation(ctx, 'Body', 'SweptSolid', [ext(f.createIfcIShapeProfileDef('AREA', None, a2(), 0.3 * k, 0.6 * k, 0.012 * k, 0.02 * k, None), 3.0)])
    source = f.createIfcRepresentationMap(A(), shape)
    for i in range(4):
        m = f.createIfcMappedItem(source, f.createIfcCartesianTransformationOperator3D(None, None, P(0, 0, 0), 1.0, None))
        add('IfcColumn', 'H-600', place(s0, (6.0 * i, -3, 0), (0, 0, 1), (0, 1, 0) if i % 2 else (1, 0, 0)), body([m], 'MappedRepresentation'))
    # 水平の梁（断面の上が鉛直上向き）と、勾配のある梁
    add('IfcBeam', 'Beam', place(s0, (0, -3, 2.7), (1, 0, 0), (0, 1, 0)), body([ext(rect(0.3, 0.6), 6.0)]), 1)
    add('IfcBeam', 'Sloped', place(s0, (0, -6, 3), (0.8, 0, 0.6), (0, 1, 0)), body([ext(rect(0.2, 0.4), 5.0)]), 1)
    # 穴のある床と、傾いた屋根
    sl = add('IfcSlab', 'Floor', place(storeys[1].ObjectPlacement, (0, -8, 0)), body([ext(poly([(0, 0), (8, 0), (8, 3), (5, 3), (5, 6), (0, 6)]), 0.2, A((0, 0, -0.2)))]), 1, PredefinedType='FLOOR')
    o = f.create_entity('IfcOpeningElement', GlobalId=new(), OwnerHistory=own, Name='o', ObjectPlacement=place(sl.ObjectPlacement, (1, 1, -0.5)), Representation=body([ext(rect(2.0, 1.0, 1.0, 0.5), 1.0)]))
    f.createIfcRelVoidsElement(new(), own, None, None, sl, o)
    add('IfcSlab', 'Sloped slab', place(s0, (20, 0, 5), (0, -0.6, 0.8), (1, 0, 0)), body([ext(rect(4.0, 5.0), 0.15)]), 1, PredefinedType='FLOOR')
    # 面の集まりで表した四角すい
    p = [P(*q) for q in [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0), (0.5, 0.5, 1.5)]]
    face = lambda ids: f.createIfcFace([f.createIfcFaceOuterBound(f.createIfcPolyLoop([p[i] for i in ids]), True)])
    brep = f.createIfcFacetedBrep(f.createIfcClosedShell([face(i) for i in [(0, 3, 2, 1), (0, 1, 4), (1, 2, 4), (2, 3, 4), (3, 0, 4)]]))
    add('IfcBuildingElementProxy', 'Pyramid', place(s0, (12, 6, 0)), body([brep], 'Brep'))
    # 回転体
    rev = f.createIfcRevolvedAreaSolid(rect(0.2, 1.0, 0.5, 0.0), A(), f.createIfcAxis1Placement(P(0, 0, 0), D(0, 1, 0)), 360.0)
    add('IfcBuildingElementProxy', 'Ring', place(s0, (15, 6, 1)), body([rev]))
    if schema != 'IFC2X3':
        # 円弧の壁（輪郭に円弧を使う）
        q = lambda r, a: [r * math.cos(a) * k, r * math.sin(a) * k]
        t = math.radians(90)
        pts = f.createIfcCartesianPointList2D([q(5.1, 0), q(5.1, t / 2), q(5.1, t), q(4.9, t), q(4.9, t / 2), q(4.9, 0)])
        seg = [f.createIfcArcIndex([1, 2, 3]), f.createIfcLineIndex([3, 4]), f.createIfcArcIndex([4, 5, 6]), f.createIfcLineIndex([6, 1])]
        prof = f.createIfcArbitraryClosedProfileDef('AREA', None, f.createIfcIndexedPolyCurve(pts, seg, False))
        add('IfcWall', 'Arc', place(s0, (25, 5, 0)), body([ext(prof, 3.0)]))
    # 部屋
    sp = f.create_entity('IfcSpace', GlobalId=new(), OwnerHistory=own, Name='101', LongName='居間', ObjectPlacement=place(s0), Representation=body([ext(rect(4.0, 3.0, 2.0, 1.5), 2.5)]), CompositionType='ELEMENT')
    f.createIfcRelAggregates(new(), own, None, None, storeys[0], [sp])
    for i, st in enumerate(storeys):
        f.createIfcRelContainedInSpatialStructure(new(), own, None, None, items[i], st)
    f.write(path)

out = sys.argv[1]
os.makedirs(out, exist_ok=True)
build('IFC2X3', f'{out}/feet-2x3.ifc', 0.3048, (0, 0, 0))
build('IFC4', f'{out}/metre-far.ifc', 1.0, (-7000.0, -35000.0, 0))
