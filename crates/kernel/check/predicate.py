"""カーネルの表裏の判定を、Python の多倍長整数で計算し直して照合する。

使い方: target/release/examples/cases 250000 1 | python3 check/predicate.py
"""
import sys


def cross(a, b):
    return (a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0])


def dot(a, b):
    return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]


def meet(p, q, r):
    """平面3枚の交点。分母 w を正にそろえた同次座標。"""
    (n1, d1), (n2, d2), (n3, d3) = p, q, r
    m1, m2, m3 = cross(n2, n3), cross(n3, n1), cross(n1, n2)
    x = [-(d1 * m1[i] + d2 * m2[i] + d3 * m3[i]) for i in range(3)]
    w = dot(n1, m1)
    return [v if w > 0 else -v for v in (*x, w)]


def sign(v):
    return (v > 0) - (v < 0)


count, bad, kinds = 0, 0, {-1: 0, 0: 0, 1: 0}
pairs, turns = 0, {-1: 0, 0: 0, 1: 0}
for line in sys.stdin:
    v = list(map(int, line.split()))
    got, rest = v[36], v[37:]
    planes = []
    for i in range(0, 36, 9):
        a, b, c = v[i:i + 3], v[i + 3:i + 6], v[i + 6:i + 9]
        n = cross([q - p for p, q in zip(a, b)], [q - p for p, q in zip(a, c)])
        planes.append((n, -dot(n, a)))
    p1, p2, p3, (n4, d4) = planes
    m = meet(p1, p2, p3)
    want = sign(dot(n4, m) + d4 * m[3])
    count += 1
    bad += want != got
    kinds[want] += 1
    if rest:
        # 交点どうしの、回る向きと座標の大小
        k, turn, order = rest
        u, t = meet(p1, p2, planes[3]), meet(p1, p3, planes[3])
        a, b, c = [(p[(k + 1) % 3], p[(k + 2) % 3], p[3]) for p in (m, u, t)]
        want = sign(dot(a, cross(b, c)))
        bad += want != turn or sign(m[k] * u[3] - u[k] * m[3]) != order
        pairs += 1
        turns[want] += 1
print(f"{count}件 不一致{bad}件 内訳{kinds} 交点どうし{pairs}件 内訳{turns}")
sys.exit(bad > 0)
