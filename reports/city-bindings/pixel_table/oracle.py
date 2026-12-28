"""Replay addresses in the synthetic straight-line DXIL subset. No live inputs."""
from pathlib import Path
import random
import re
import subprocess as sp
import sys


def load(path):
    sp.run(['dxv', path], capture_output=True, check=True)
    text = sp.check_output(['dxc', '-dumpbin', path], text=True)
    body = text.split('define void @main() {')[1].split('\n}')[0]
    ops = []
    for line in body.splitlines():
        line = line.strip().partition(';')[0]
        if not line:
            continue
        result, _, rhs = line.rpartition(' = ')
        op = rhs.split('@dx.op.')[-1].split('(')[0] if '@dx.op.' in rhs else rhs.split()[0]
        operands = re.findall(r'(?<![a-zA-Z0-9.])(%[0-9]+|-?[0-9]+)(?![a-zA-Z0-9.])', rhs)
        ops.append((op, result, operands, rhs))
    assert ops and ops[-1][0] == 'ret'
    return ops


def execute(ops, packet, word, bias):
    # Raw memory is an uninterpreted DWORD token. A payload read yields
    # (slot, byte address) so a wrong address cannot hide behind equal data.
    regs = {}
    outputs = []
    for op, result, operands, rhs in ops:
        values = [regs[x] if x.startswith('%') else int(x) for x in operands]
        a = values[0] if values else None
        b = values[1] if len(values) > 1 else None
        if op == 'ret':
            continue
        if op == 'loadInput.f32':
            value = [255, 416, 46, 15][values[-1]]
        elif op == 'createHandleFromBinding':
            value = ('cb', b) if not b else ('table', b)
        elif op == 'createHandleFromHeap':
            value = ('heap', b)
        elif op == 'annotateHandle':
            value = b
        elif op == 'cbufferLoadLegacy.i32':
            assert b == ('cb', 0) and values[2] == 0
            value = packet
        elif op == 'extractvalue':
            value = a[b]
        elif op == 'binary.i32':
            assert a == 40
            value = min(b, values[2])
        elif op == 'tertiary.i32':
            assert a == 52 and b == 1
            value = (values[3] >> values[2]) & 1
        elif op == 'rawBufferLoad.f32':
            if b == ('table', 252):
                outputs.append(('lookup', values[2]))
                value = (word,)
            elif b == ('table', 253):
                assert values[2] == 4 * min(word, 2097151)
                value = (bias,)
            else:
                assert b[0] == 'heap'
                value = ((b[1], values[2]),)
        elif op == 'storeOutput.f32':
            outputs.append(('store', values[3], values[4]))
            continue
        elif op == 'discard':
            outputs.append(('discard', b))
            continue
        elif op in ['fptoui', 'bitcast']:
            # Inputs are integral and bitcasts retain the raw dword.
            value = a
        elif op == 'waveReadLaneFirst.i32':
            # Assume coherent scalar input in every lane.
            value = b
        elif op == 'shl':
            value = (a << b) & 0xffff_ffff
        elif op == 'add':
            value = (a + b) & 0xffff_ffff
        elif op == 'or':
            value = a | b
        elif op == 'and':
            value = a & b
        elif op == 'lshr':
            value = a >> b
        elif op == 'icmp':
            value = {'ult': a < b, 'eq': a == b, 'ne': a != b}[rhs.split()[1]]
        elif op == 'select':
            value = values[1] if a else values[2]
        else:
            raise ValueError('unsupported instruction')
        regs[result] = value
    assert sum(x[0] == 'lookup' for x in outputs) == 1
    assert sum(x[0] == 'store' for x in outputs) == 4
    return outputs


def check(out):
    rng = random.Random(2867)
    count = sensitive = controls = 0
    for profile in ('amd', 'generic', 'rdna2'):
        for width in (32, 64):
            for variant in ('plain', 'masked'):
                for case in range(4):
                    name = f'w{width}-{variant}-{case}.dxil'
                    old, new = (out / profile / arm / name for arm in ('control', 'aligned'))
                    lhs, rhs = load(old), load(new)
                    if case == 3:
                        assert old.read_bytes() == new.read_bytes()
                        controls += 1
                        continue
                    for _ in range(512):
                        src = rng.choice([0, (1 << 32) - 4, rng.randrange(2**32)])
                        packet = (src, rng.randrange(2**32), rng.randrange(1 << 15)*32, rng.randrange(16))
                        word = rng.choice([rng.randrange(606782), 0x80000000 | rng.randrange(1 << 28)])
                        shift = 0 if word < 2**31 else rng.choice([0, 4, 8, 12])
                        assert execute(lhs, packet, word, shift) == execute(rhs, packet, word, shift)
                        count += 1
                    # An unaligned slot must affect the baseline. A failed
                    # guard on this slot would give a wrong payload address.
                    for shift in (4, 8, 12):
                        packet = (4, 0, 4 * 32, 15)
                        assert execute(lhs, packet, 1, shift) != execute(rhs, packet, 1, shift)
                        sensitive += 1
    assert (count, sensitive, controls) == (18432, 108, 12)
    print(count, 'aligned or inline matches,', sensitive, 'unaligned differences,', controls, 'heap controls')


if __name__ == '__main__':
    if not __debug__ or len(sys.argv) != 2:
        sys.exit('Run python3 -B oracle.py SCRATCH without -O')
    check(Path(sys.argv[1]).resolve())
