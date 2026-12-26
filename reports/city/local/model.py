"""Exact rational reference for the eight-slot synthetic mesh."""
from fractions import Fraction as F


def geometry(scene, reverse):
    if scene not in range(9) or reverse not in (0, 1):
        raise ValueError('unknown scene or depth direction')
    vertices, triangles = [], []
    for layer in range(8):
        n = len(vertices)
        for i, (x, y) in enumerate([(-3, -3), (3, -3), (-3, 3)]):
            w = 2 ** i
            z = F(7 + layer if scene == 1 else 14 - layer, 16)
            if scene == 2:
                z = F(1, 2)
            if scene == 7 and layer == 2:
                z += F(1, 32)
            if scene == 8 and n + i == 6:
                z = F(1, 4)
            if scene == 6 and n + i == 6:
                x = -8
            vertices.append((F(x * w, 4), F(y * w, 4), (1 - z if reverse else z) * w,
                             -w if scene == 5 and n + i == 6 else w))
        triangles.append((n, n + 1, n + 2))
    if scene == 3:
        triangles[2] = (0, 0, 0)
    if scene == 4:
        triangles[1] = (0, 4, 5)
    return vertices, triangles


def depth(vertices, triangle):
    if len(set(triangle)) != 3:
        return None
    values = set()
    for i in triangle:
        x, y, z, w = vertices[i]
        if w not in (1, 2, 4) or max(abs(x), abs(y)) > w or not 0 <= z <= w:
            return None
        values.add(z / w)
    if len(values) == 1:
        value = values.pop()
        if (16 * value).denominator == 1:
            return value
    return None


def permute(keys, phases, reverse):
    # Compare each disjoint pair once. Unknowns are immovable separators.
    ids = list(range(1, len(keys) + 1))
    for phase in range(phases):
        for i in range(phase % 2, len(ids) - 1, 2):
            a, b = ids[i:i+2]
            x, y = keys[a - 1], keys[b - 1]
            if x is not None and y is not None and (x < y if reverse else x > y):
                ids[i:i+2] = b, a
    return ids


def order(scene, phases, reverse):
    vertices, triangles = geometry(scene, reverse)
    keys = [depth(vertices, t) for t in triangles]
    return permute(keys, min(8, phases), reverse)
