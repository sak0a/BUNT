"""Mutation controls for the readback oracle. Originals stay untouched."""
from pathlib import Path
import sys
import tempfile

import oracle


def corrupt(path, offset, expected, validate):
    raw = path.read_bytes()
    validate()
    path.write_bytes(raw[:offset] + bytes([raw[offset] ^ 1]) + raw[offset+1:])
    try:
        validate()
    except ValueError as exc:
        if expected not in str(exc):
            raise
    else:
        raise AssertionError(('undetected', path.name, expected))
    finally:
        path.write_bytes(raw)


def check(out):
    with tempfile.TemporaryDirectory(dir=out) as folder:
        tmp = Path(folder)
        # Reversed Z, moving mesh, nonconstant w and two depth gradients.
        tag = '3-3-1-covered'
        data = oracle.meshes(3, 1)
        records = oracle.expected_records(data, True)
        path = tmp / (tag + '.buf')
        path.write_bytes((out / path.name).read_bytes())

        def read():
            return oracle.verify_buffer(tmp, tag, 'covered', True, records)

        for offset, expected in ((3*16+12, 'clip position'), (48*16, 'projected range'),
                                 (60*16, 'remap'), (72*16+4, 'sample range')):
            corrupt(path, offset, expected, read)
        colors, depths, _ = oracle.render(data, read(), True, True)
        first_hit = next(i for i, c in enumerate(colors) if c >> 24)
        for ext, image in (('.r32', colors), ('.d32', depths)):
            path = tmp / (tag + ext)
            path.write_bytes((out / path.name).read_bytes())
            corrupt(path, 4*first_hit, ext, lambda: oracle.verify_image(tmp, tag, ext, image))
    try:
        oracle.check_query(1, 0, 'mutation')
    except ValueError as exc:
        if 'fixture query' not in str(exc):
            raise
    else:
        raise AssertionError('undetected query corruption')
    print('7 mutations detected across clip position, ranges, remap, color, depth and query')


if __name__ == '__main__':
    check(Path(sys.argv[1]))
