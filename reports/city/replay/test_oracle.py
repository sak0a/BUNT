"""Mutation checks against trusted scratch readbacks. No writes to the originals."""
from pathlib import Path
import tempfile
import sys
import oracle


def reject(reason, func, *args):
    try:
        func(*args)
    except ValueError as exc:
        if reason in str(exc):
            return
        raise
    raise AssertionError('mutation undetected: ' + reason)


def check(src):
    reject('reversal', oracle.validate_order, 1, '0123456789ab')
    reject('tie', oracle.validate_order, 2, 'ba9876543210')
    reject('overlap', oracle.validate_order, 5, 'ba9876543210')
    reject('permutation', oracle.validate_order, 5, 'aa9876543210')
    with tempfile.TemporaryDirectory(dir=src) as scratch:
        here = Path(scratch)
        for file in ('run.log', '0-0-0-ref.r32', '0-0-0-ref.d32',
                     '0-0-0-owner.r32', '0-0-0-owner.d32', '0-0-0-owner.r8'):
            (here / file).write_bytes((src / file).read_bytes())
        for ext, failure in (('r8', 'intermediate visibility'), ('d32', 'D32'), ('r32', '0-0-0-owner')):
            target = here / ('0-0-0-owner.' + ext)
            original = target.read_bytes()
            target.write_bytes(bytes([original[0] ^ 1]) + original[1:])
            reject(failure, oracle.check, here)
            target.write_bytes(original)
    print('7 mutations detected, including a false owner at an uncovered pixel')


if __name__ == '__main__':
    check(Path(sys.argv[1]))
