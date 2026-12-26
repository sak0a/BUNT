"""Independent geometry checks. Exact rationals and an illustrative float32 model only."""
from fractions import Fraction as F
from random import Random
from struct import pack, unpack


def round32(x):
    return unpack('<f', pack('<f', x))[0]


def bits(x):
    return unpack('<I', pack('<f', x))[0]


def cut(poly, plane):
    if not poly:
        return []
    result = []
    a = poly[-1]
    for b in poly:
        da, db = plane(a), plane(b)
        if (da < 0) != (db < 0):
            t = F(da, da-db)
            result.append(tuple(x + t*(y-x) for x, y in zip(a, b)))
        if db >= 0:
            result.append(b)
        a = b
    return result


def clip(poly):
    for axis in (0, 1):
        for s in (1, -1):
            poly = cut(poly, lambda p: p[3] + s*p[axis])
    poly = cut(poly, lambda p: p[2])
    return cut(poly, lambda p: p[3]-p[2])


def ratio(p):
    return F(p[2], p[3])


def check():
    rng = Random(7)
    live = changed = samples = 0
    for trial in range(2048):
        tri = []
        for _ in range(3):
            w = rng.randrange(1, 257)
            tri.append(tuple(rng.randint(-2*w, 2*w) for _ in range(3)) + (w,))
        clipped = clip(tri)
        if len(clipped) < 3:
            continue
        live += 1
        changed += clipped != tri
        near, far = rng.randrange(17), rng.randrange(17)
        def window(z):
            return (near + (far-near)*z) / 16
        bounds = [window(max(F(0), min(F(1), ratio(p)))) for p in tri]
        for i in range(1, len(clipped)-1):
            verts = (clipped[0], clipped[i], clipped[i+1])
            assert all(v[3] > 0 and 0 <= ratio(v) <= 1 for v in verts)
            weights = [rng.randint(1, 17) for _ in range(3)]
            z = sum(window(ratio(v))*b for v, b in zip(verts, weights)) / sum(weights)
            assert min(bounds) <= z <= max(bounds)
            samples += 1
    print('exact positive-w cases, surviving polygons, modified, samples', 2048, live, changed, samples)


def adversaries():
    tri = [(-2,-2,1,4), (4,0,-3,-4), (-2,2,1,4)]
    inside = tuple(F(2*x+y+2*z,5) for x,y,z in zip(*tri))
    assert max(abs(inside[0]),abs(inside[1]),inside[2]) < inside[3] and inside[2]>0
    assert min(map(ratio,tri)) == F(1,4) and ratio(inside) == F(1,12)
    assert min(map(ratio,clip(tri))) == 0
    print('mixed w, naive minimum, inside, clipped minimum', F(1,4), ratio(inside), 0)
    gap = F(1,2**23)
    a,b = F(2,3), (1+gap)/(F(3,2)+gap)
    assert a < b and round32(a) == round32(b)
    print('distinct z/w, coincident D32', a,b,round32(a))
    x,y = F(1,2), F(1,2)+F(1,2**24)
    n,f = F(1,2),F(3,4)
    assert round32(x) != round32(y) and round32(n+(f-n)*x)==round32(n+(f-n)*y)
    print('narrow viewport, coincident D32', round32(n+(f-n)*x))
    # Triangle spans (0,0),(5,0),(0,5). Evaluate the pixel center (.5,.5).
    z = 13/16
    u,v,w = map(round32,[.1,.1,.8])
    assert round32(round32(u+v)+w)==1
    sample = round32(round32(round32(u*z)+round32(v*z))+round32(w*z))
    assert bits(sample)-bits(z)==1
    print('flat depth, rounded dot model',z,sample)
    # Homogeneous edge A=(0,0,208,256), B=(2,0,13/16,1), crossing x=w.
    # Illustrative arithmetic only. This is not an observed driver implementation.
    t = round32(256/257)
    def mix(a,b):
        return round32(a+round32(t*round32(b-a)))
    approx = round32(mix(208,13/16)/mix(256,1))
    print('flat positive-w edge, rounded a+t*(b-a) model, ULP delta',z,approx,bits(approx)-bits(z))
    assert bits(approx)-bits(z)>1


if __name__ == '__main__':
    check()
    adversaries()
