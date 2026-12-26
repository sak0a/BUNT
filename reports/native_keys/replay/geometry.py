"""Measure the #36 predicate on RenderDoc's final D3D12 MeshOut buffers."""
from collections import Counter
import hashlib
import math
import struct


def require(ok, message):
    if not ok:
        raise ValueError(message)


def key(p):
    x, y, z, w = p
    if w not in (1, 2, 4, 8) or not (abs(x) <= w and abs(y) <= w and 0 < z <= w):
        return None
    # Binary32 promoted exactly. Both scalings are exact powers of two.
    k = (z * 16) / w
    return int(k) if k.is_integer() else None


def box(points, corners):
    a, b, c = [(points[i][0] / points[i][3], points[i][1] / points[i][3]) for i in corners]
    if (b[0]-a[0])*(c[1]-a[1]) == (c[0]-a[0])*(b[1]-a[1]):
        return None
    return [(min(v), max(v)) for v in zip(a, b, c)]


def classify(points, indices, direction):
    """No sorting across groups or holes. Count candidates before testing projected boxes."""
    keys = list(map(key, points))
    counts = Counter(groups=1, vertices=len(keys), valid_keys=sum(k is not None for k in keys),
                     triangles=len(indices), tail=len(indices) % 2, pairs=len(indices)//2,
                     repeated=0, unknown=0, sloped=0, ties=0, separated=0, ordered=0, swaps=0,
                     zero_area=0, disjoint_boxes=0, overlapping_boxes=0)
    out = list(indices)
    for i in range(0, len(out)-1, 2):
        a, b = indices[i:i+2]
        if len(set(a)) < 3 or len(set(b)) < 3:
            counts['repeated'] += 1
            continue
        x, y = ({keys[c] for c in tri} for tri in (a, b))
        if None in x or None in y:
            counts['unknown'] += 1
        elif len(x) != 1 or len(y) != 1:
            counts['sloped'] += 1
        elif x == y:
            counts['ties'] += 1
        else:
            counts['separated'] += 1
            if direction is None:
                continue
            if (x.pop() > y.pop()) != (direction == 'lt'):
                counts['ordered'] += 1
                continue
            out[i], out[i+1] = b, a
            counts['swaps'] += 1
            left, right = box(points, a), box(points, b)
            if left is None or right is None:
                counts['zero_area'] += 1
            elif any(r < u or v < l for (l, r), (u, v) in zip(left, right)):
                counts['disjoint_boxes'] += 1
            else:
                counts['overlapping_boxes'] += 1
    counts.update(groups_with_swaps=int(counts['swaps'] > 0),
                  groups_with_overlap=int(counts['overlapping_boxes'] > 0))
    return counts, out


def inspect(rd, controller, action, direction):
    dims = tuple(action.dispatchDimension)
    require(len(dims) == 3 and all(0 < n <= 65535 for n in dims) and
            math.prod(dims) <= 65536, 'invalid or oversized dispatch')
    fmt = controller.GetPostVSData(0, 0, rd.MeshDataStage.MeshOut)
    require(not fmt.status and fmt.topology == rd.Topology.TriangleList and fmt.unproject,
            'no usable triangle mesh output')
    require(tuple(fmt.dispatchSize) == dims, 'dispatch dimensions changed')
    require(fmt.indexByteStride == 4 and fmt.baseVertex == 0 and
            fmt.meshletOffset == fmt.meshletIndexOffset == 0, 'unexpected index layout')
    sizes = [(g.numVertices, g.numIndices) for g in fmt.meshletSizes]
    require(len(sizes) == math.prod(dims),
            'meshlet and dispatch counts disagree or exceed the analysis limit')
    require(all(0 <= v <= 256 and 0 <= n <= 768 and n % 3 == 0 for v, n in sizes),
            'invalid output counts')
    stride = fmt.vertexByteStride
    nv = sum(v for v, _ in sizes)
    ni = sum(n for _, n in sizes)
    require(ni == fmt.numIndices and stride >= 16 and nv*stride + ni*4 <= 128 << 20,
            'inconsistent or oversized mesh output')

    def read(resource, offset, length):
        if not length:
            return b''
        require(resource != rd.ResourceId.Null() and offset >= 0, 'missing output buffer')
        data = bytes(controller.GetBufferData(resource, offset, length))
        require(len(data) == length, 'partial output buffer')
        return data

    vertices = read(fmt.vertexResourceId, fmt.vertexByteOffset, nv*stride)
    indices = read(fmt.indexResourceId, fmt.indexByteOffset, ni*4)
    predicted = bytearray(indices)
    counts = Counter()
    base = start = 0
    for v, n in sizes:
        # D3D12 postvs puts SV_Position first, concatenates meshlets and rebases all indices.
        points = [struct.unpack_from('<4f', vertices, (base+j)*stride) for j in range(v)]
        triangles = [tuple(x-base for x in struct.unpack_from('<3I', indices, (start+j)*4))
                     for j in range(0, n, 3)]
        require(all(0 <= i < v for tri in triangles for i in tri), 'cross-group index')
        stats, order = classify(points, triangles, direction)
        counts.update(stats)
        for j, tri in enumerate(order):
            struct.pack_into('<3I', predicted, start*4+j*12, *(i+base for i in tri))
        start += n
        base += v
    def digest(data):
        return hashlib.sha256(data).hexdigest()
    layout = digest(b''.join(struct.pack('<II', v, n) for v, n in sizes))
    fixed = (stride == 16 and fmt.perPrimitiveStride == 0 and
             all(v == sizes[0][0] and v in (32, 64, 128) and n == 3*v for v, n in sizes))
    return dict(counts=dict(counts), fixed=fixed, layout=layout, vertices=digest(vertices),
                original=digest(indices), predicted=digest(predicted))
