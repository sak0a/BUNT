"""Static #69 screen. Input is a trusted frozen DXIL capture. CLI emits aggregates only."""
from collections import Counter, defaultdict
from hashlib import sha256
from pathlib import Path
import argparse
import json
import re
import subprocess as sp


class Reject(Exception):
    pass


def require(cond, reason):
    if not cond:
        raise Reject(reason)


# DXC -dumpbin form emitted by BUNT. Do not equate distinct offset SSA IDs.
ID = r'%[-.\w$]+'
RAW = re.compile(r'call %dx\.types\.ResRet\.(i32|f32) @dx\.op\.rawBufferLoad\.\1\(i32 139, %dx\.types\.Handle ('+ID+r'), i32 ('+ID+r'|\d+), i32 undef, i8 1, i32 4\)')
HANDLE = 'call %dx.types.Handle @dx.op.'
CB = 'extractvalue %dx.types.CBufRet.i32 '
LOAD = 'extractvalue %dx.types.ResRet.f32 '
PURE = re.compile(r'(?:add|sub|mul|[fsu]div|[fsu]rem|fadd|fsub|fmul|shl|lshr|ashr|and|or|xor|bitcast|trunc|zext|sext|[us]itofp|fpto[us]i|fpext|fptrunc|select|icmp|fcmp|extractvalue) |call [^ ]+ @dx\.op\.(?:unary|unaryBits|binary|tertiary|loadInput)\.')


def binding(register):
    space, kind = (0, 2) if register == 0 else (1, 0)
    return (HANDLE + 'createHandleFromBinding(i32 217, %dx.types.ResBind '
            f'{{ i32 {register}, i32 {register}, i32 {space}, i8 {kind} }}, i32 {register}, i1 false)')


def annotation(source, props='11, i32 0'):
    return (HANDLE + f'annotateHandle(i32 216, %dx.types.Handle {source}, '
            f'%dx.types.ResourceProperties {{ i32 {props} }})')


def row(source):
    return f'call %dx.types.CBufRet.i32 @dx.op.cbufferLoadLegacy.i32(i32 59, %dx.types.Handle {source}, i32 0)'


class Listing:
    def __init__(self, text):
        text = text.replace('\r', '')
        require(re.search(r'^;\s*Pixel Shader\s*$', text, re.M), 'non_ps')
        bodies = re.findall(r'^define void @[^ (]+\(\) \{\n(.*?)^\}', text, re.M | re.S)
        require(len(bodies) == 1 and len(re.findall(r'^define ', text, re.M)) == 1, 'unsupported')
        # Signature element order follows the guest. The mask reads SV_Position
        # even when an interpolator precedes it. Match semantic kind 3.
        self.positions = re.findall(
            r'^!\d+ = !\{i32 (\d+), !"(?i:SV_Position)", i8 9, i8 3, ', text, re.M)
        self.ops, self.blocks, self.by_op = {}, ['%0'], defaultdict(list)
        self.block, self.uses = {}, defaultdict(list)
        for i, line in enumerate(bodies[0].splitlines()):
            if label := re.match(r'\s*;\s*<label>:(\d+)\b', line):
                self.blocks.append('%' + label[1])
            line = line.partition(';')[0].strip()
            if not line:
                continue
            dst, _, op = line.rpartition(' = ')
            require(not dst or re.fullmatch(ID, dst), 'unsupported')
            k = dst or f'!{i}'
            require(k not in self.ops, 'unsupported')
            self.ops[k], self.block[k] = op, self.blocks[-1]
            self.by_op[op].append(k)
            for ref in re.findall(ID, op):
                self.uses[ref].append(k)
        require(self.ops and 'ret void' in self.by_op, 'unsupported')

    def broad(self, result):
        """Loose read pairs. No execution frequency or safety implied."""
        table = {}
        for reg in (253, 255):
            for handle in self.by_op[binding(reg)]:
                for ann in self.by_op[annotation(handle)]:
                    table[ann] = reg
        cb = set()
        for handle in self.by_op[binding(0)]:
            for ann in self.by_op[annotation(handle, '13, i32 16')]:
                cb.update(self.by_op[row(ann)])
        elem, offsets = {}, {}
        for load in cb:
            elem.update((u, load) for u in self.by_op[CB + load + ', 0'])
            for word in self.by_op[CB + load + ', 1']:
                for slot in self.by_op[f'and i32 {word}, 1023']:
                    offsets.update((u, load) for u in self.by_op[f'shl i32 {slot}, 2'])
        tally = defaultdict(Counter)
        for k, op in self.ops.items():
            if '@dx.op.rawBufferLoad.' not in op:
                continue
            result['raw_sites'] += 1
            m = RAW.fullmatch(op)
            if not m or m[2] not in table:
                continue
            reg, off = table[m[2]], m[3]
            counts = tally[self.block[k], off]
            counts[reg] += 1
            if reg != 255 or off not in offsets:
                continue
            if m[1] == 'i32':
                strides = self.by_op[f'extractvalue %dx.types.ResRet.i32 {k}, 0']
            else:
                strides = [b for v in self.by_op[LOAD + k + ', 0']
                           for b in self.by_op[f'bitcast float {v} to i32']]
            if any(self.by_op.get(f'mul i32 {e}, {s}') for s in strides
                   for e in elem if elem[e] == offsets[off]):
                counts['root'] += 1
        for counts in tally.values():
            result['pairs'] += min(counts[253], counts[255])
            result['root_pairs'] += min(counts[253], counts['root'])

    def strict(self, result):
        # Follow SSA edges, not instruction numbers, filenames or widths.
        require(result['pairs'], 'no_pair')
        require(result['root_pairs'], 'no_root')
        require(result['raw_sites'] == 3 and result['pairs'] == 1, 'multiple')
        used = set()

        def one(op, reason='address', block='%0'):
            ids = self.by_op.get(op, [])
            require(len(ids) == 1 and self.block[ids[0]] == block, reason)
            used.add(ids[0])
            return ids[0]

        def read(handle, offset, block='%0'):
            v = one('call %dx.types.ResRet.f32 @dx.op.rawBufferLoad.f32('
                    f'i32 139, %dx.types.Handle {handle}, i32 {offset}, i32 undef, i8 1, i32 4)',
                    'payload', block)
            return one(LOAD + v + ', 0', 'payload', block)

        cb_source = one(binding(0), 'root_alias')
        cb = one(annotation(cb_source, '13, i32 16'), 'root_alias')
        packet = one(row(cb), 'root_alias')
        x = one(CB + packet + ', 0', 'root_alias')
        y = one(CB + packet + ', 1', 'root_alias')
        slot = one(f'and i32 {y}, 1023')
        index = one(f'shl i32 {slot}, 2')

        def metadata(reg):
            h = one(annotation(one(binding(reg))))
            return one('bitcast float ' + read(h, index) + ' to i32')

        stride, shift = metadata(255), metadata(253)
        prod = one(f'mul i32 {x}, {stride}')
        summed = one(f'add i32 {prod}, {shift}')
        wrap = one(f'icmp ult i32 {summed}, {shift}')
        offset = one(f'select i1 {wrap}, i32 {prod}, i32 {summed}')
        nonzero = one(f'icmp ne i32 {stride}, 0', 'guard')
        raw = one(f'icmp ne i32 {stride}, 1073741823', 'guard')
        accept = one(f'and i1 {nonzero}, {raw}', 'guard')
        require(len(self.blocks) == 3 and len(set(self.blocks)) == 3, 'guard')
        _, fetch, end = self.blocks
        one(f'br i1 {accept}, label {fetch}, label {end}', 'guard')
        one('br label ' + end, 'guard', fetch)
        heap = one(HANDLE + f'createHandleFromHeap(i32 218, i32 {slot}, i1 false, i1 false)', 'payload', fetch)
        payload = one(annotation(heap), 'payload', fetch)
        limit = one(f'call i32 @dx.op.binary.i32(i32 40, i32 {offset}, i32 2147483584)', 'payload', fetch)
        value = read(payload, limit, fetch)
        merged = one(f'phi float [ {value}, {fetch} ], [ 0.000000e+00, %0 ]', 'guard', end)
        one('ret void', 'unsupported', end)

        if result['masked']:
            require(len(self.positions) == 1, 'mask')
            sig = self.positions[0]
            mask = one(CB + packet + ', 3', 'mask')
            bits = []
            for ch in range(2):
                v = one(f'call float @dx.op.loadInput.f32(i32 4, i32 {sig}, i32 0, i8 {ch}, i32 undef)', 'mask')
                cast = one(f'fptoui float {v} to i32', 'mask')
                bits.append(one(f'and i32 {cast}, 1', 'mask'))
            high = one(f'shl i32 {bits[1]}, 1', 'mask')
            bit = one(f'or i32 {bits[0]}, {high}', 'mask')
            enabled = one(f'call i32 @dx.op.tertiary.i32(i32 52, i32 1, i32 {bit}, i32 {mask})', 'mask')
            discard = one(f'icmp eq i32 {enabled}, 0', 'mask')
            one(f'call void @dx.op.discard(i32 82, i1 {discard})', 'mask')

        # Unknown calls, alternate resources, extra control flow and all
        # non-output side effects fail closed. No escaping folded inputs.
        allowed = {merged} | {k for k in used if '@dx.op.loadInput.' in self.ops[k]}
        for k in used - allowed:
            require(all(u in used for u in self.uses[k]), 'escape')
        visible = {merged}
        output = False
        for k, op in self.ops.items():
            if k in used:
                continue
            if op.startswith('call void @dx.op.storeOutput.f32('):
                require(self.block[k] == end, 'effect')
                output |= any(v in visible for v in re.findall(ID, op))
                continue
            require(PURE.match(op) and not k.startswith('!'), 'effect')
            if any(v in visible for v in re.findall(ID, op)):
                visible.add(k)
        require(output, 'payload')


def classify(text):
    result = dict(raw_sites=0, pairs=0, root_pairs=0, masked=False)
    try:
        g = Listing(text)
        result['masked'] = any('@dx.op.discard(' in op for op in g.ops.values())
        g.broad(result)
        g.strict(result)
        result['reason'] = 'shape'
    except Reject as err:
        result['reason'] = str(err)
    return result


def scan(path, dxc='dxc'):
    """Keep the per-program return private. Require a quiescent capture directory."""
    path = Path(path).resolve()
    try:
        digest = sha256(path.read_bytes()).hexdigest()
        p = sp.run([str(dxc), '-dumpbin', str(path)], check=True, stdout=sp.PIPE,
                   stderr=sp.DEVNULL, timeout=60)
        if sha256(path.read_bytes()).hexdigest() != digest:
            raise ValueError
        return dict(classify(p.stdout.decode('utf-8-sig')), sha256=digest)
    except (OSError, ValueError, sp.SubprocessError):
        raise ValueError('unreadable or changing shader input') from None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('capture', type=Path)
    parser.add_argument('--dxc', default='dxc')
    parser.add_argument('--glob', default='*.dxil')
    args = parser.parse_args()
    seen = set()
    counts = Counter()
    try:
        for path in args.capture.glob(args.glob):
            counts['files'] += 1
            item = scan(path, args.dxc)
            if item['sha256'] in seen:
                continue
            seen.add(item['sha256'])
            counts['unique_dxil'] += 1
            counts[item['reason']] += 1
            for key in ('raw_sites', 'pairs', 'root_pairs'):
                counts[key] += item[key]
            counts['has_pair'] += bool(item['pairs'])
            counts['has_root_pair'] += bool(item['root_pairs'])
    except (ValueError, OSError):
        raise SystemExit('Capture unreadable. No complete score.') from None
    if not seen or counts['non_ps'] or counts['unsupported']:
        raise SystemExit('Empty or unsupported pixel capture. No complete score.')
    print(json.dumps(counts, sort_keys=True))


if __name__ == '__main__':
    main()
