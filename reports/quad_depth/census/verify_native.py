"""Exercise recognition and mask routing on #38's real synthetic BUNT DXIL."""
import argparse
import hashlib
import json
from pathlib import Path
import tempfile

import census
import pattern
from test_census import Controller, RD


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('native', type=Path, help='output directory of ../run.py')
    args = parser.parse_args()
    hashes = json.loads((args.native/'results.json').read_bytes())
    passed = 0
    with tempfile.TemporaryDirectory() as work:
        for wave in (32, 64):
            for db in (0, 4096, 4097, 4098, 4100, 4352):
                key = f'{wave}-{db}'
                for kind in ('plain', 'masked', 'early'):
                    code = (args.native/'samples'/f'{key}-{kind}.dxil').read_bytes()
                    pattern.require(hashlib.sha256(code).hexdigest() == hashes[key][kind],
                                    'changed shader')
                    dump = pattern.disassemble(code, 'dxc', work)
                    c = Controller()
                    c.events = c.events[:1]
                    get = c.GetShaderReflection

                    def reflection(stage):
                        result = get(stage)
                        if stage == RD.ShaderStage.Pixel:
                            result.rawBytes = code
                        return result

                    c.GetShaderReflection = reflection
                    for bits in range(16):
                        c.params[1].constants = bits.to_bytes(4, 'little')
                        row, = census.survey(RD, c, lambda b: dump if b == code else '')
                        expect = kind != 'plain' and 0 < bits < 15
                        blocked = not expect or (kind == 'early' and db == 4096)
                        pattern.require(row['mask'] == (bits if expect else None)
                                        and bool(row['blockers']) == blocked, 'unexpected route')
                        passed += 1
                    if kind == 'masked':
                        for old, new in [('i8 1, i32 undef', 'i8 0, i32 undef'),
                                         ('i32 0, i8 2 }', 'i32 1, i8 2 }'),
                                         ('icmp eq i32', 'icmp ne i32')]:
                            try:
                                pattern.inspect(dump.replace(old, new))
                            except ValueError:
                                continue
                            raise ValueError('accepted mutated input, space or predicate')
                        changed = dump.replace('call void @dx.op.discard',
                                               'call void @dx.op.discard(i32 82, i1 true)\n'
                                               '  call void @dx.op.discard')
                        pattern.require('additional discard' in pattern.inspect(changed)[1],
                                        'missing extra kill veto')
    print(f'{passed} routes from 36 native modules and 16 root masks, 48 mutated IR controls passed')


if __name__ == '__main__':
    main()
