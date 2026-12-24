"""カーネルの表裏の判定を、Python の多倍長整数で計算し直して照合する。

使い方: target/release/examples/cases 250000 1 | python3 check/predicate.py
"""
import sys


def cross(a, b):
    return (a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0])


def dot(a, b):
    return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]


count, bad, kinds = 0, 0, {-1: 0, 0: 0, 1: 0}
for line in sys.stdin:
    *v, got = map(int, line.split())
    planes = []
    for i in range(0, 36, 9):
        a, b, c = v[i:i + 3], v[i + 3:i + 6], v[i + 6:i + 9]
        n = cross([q - p for p, q in zip(a, b)], [q - p for p, q in zip(a, c)])
        planes.append((n, -dot(n, a)))
    (n1, d1), (n2, d2), (n3, d3), (n4, d4) = planes
    m1, m2, m3 = cross(n2, n3), cross(n3, n1), cross(n1, n2)
    x = [-(d1 * m1[i] + d2 * m2[i] + d3 * m3[i]) for i in range(3)]
    w = dot(n1, m1)
    e = (dot(n4, x) + d4 * w) * (1 if w > 0 else -1)
    want = (e > 0) - (e < 0)
    count += 1
    bad += want != got
    kinds[want] += 1
print(f"{count}件 不一致{bad}件 内訳{kinds}")
sys.exit(bad > 0)
