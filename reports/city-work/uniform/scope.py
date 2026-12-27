"""Additional fixed-city rejection cases for group sizes and declared maxima."""
from matrix import HERE, harness
import subprocess as sp
import sys
from pathlib import Path

SIZES = [(32, 32, 32), (64, 64, 64), (128, 64, 128), (128, 128, 64),
         (128, 256, 128), (128, 128, 256)]


def configure(build):
    src = (HERE / 'guest.rs').read_text()
    i = src.index('    for width in [')
    j = src.index('                let p = crate::spill::build', i)
    k = src.index('                assert!(names.contains', j)
    stop = src.index('                let shader =', k)
    head = src[:i]
    mid = src[j:k]
    tail = src[stop:src.index('            }\n        }\n    }', stop)]
    code = head + """
    for (threads, verts, prims) in """ + repr(SIZES) + """ {
        let wide = true;
        let name = format!("w64-v{verts}p{prims}-{threads}");
        let mut native = guest("branch", wide, threads);
        let StageIo::Ms(io) = &mut native.io else { unreachable!() };
        io.max_vertices = verts;
        io.max_primitives = prims;
""" + mid + tail + '    }\n}\n'
    code = code.replace('                let names: Vec<_>', '                let _names: Vec<_>')
    (build / 'crates/jaxe-shader/src/emit/wave_guest.rs').write_text(code)


def run(r, build, out, order=('a', 'b')):
    r.EXPECTED = {f'w64-v{v}p{p}-{t}.dxil' for t, v, p in SIZES}
    configure(build)
    for arm in order:
        if arm == order[1]:
            cmd = ['git', 'apply'] + (['-R'] if arm == 'a' else [])
            sp.run(cmd + [HERE / 'typed-city.patch'], check=True, cwd=build)
        r.emit(build, out / arm, 'fixed', 16712191, overrides={'JAXE_TEST_WAVE_BFE': '4'})
    for name in sorted(r.EXPECTED):
        a, b = [out / arm / name for arm in ('a', 'b')]
        x, y = map(r.inspect, (a, b))
        r.require(x['dxv'] == y['dxv'] == 'accept' and x['waves'] > 0, (a, b))
        r.require(a.read_bytes() == b.read_bytes(), ('scope regression', name))
    print(len(SIZES), 'out-of-scope meshes unchanged')


if __name__ == '__main__':
    source, out = [Path(p).resolve() for p in sys.argv[1:]]
    if out.exists() or out.is_relative_to(source):
        raise SystemExit('Use a fresh scratch path outside the source tree')
    r = harness(source)
    build = out / 'build'
    r.prepare(source, build)
    run(r, build, out)
