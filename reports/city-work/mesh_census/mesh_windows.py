"""Aggregate-only census of trusted BUNT mesh disassemblies. No game files needed."""
import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path
import re
import subprocess as sp

V = r'%[-.\w$]+'
ID = rf'({V})'
SSR = re.compile(ID + r' = (.+)')
CB = re.compile(r'call %dx\.types\.CBufRet\.i32 @dx\.op\.cbufferLoadLegacy\.i32'
                rf'\(i32 59, %dx\.types\.Handle {ID}, i32 (\d+)\)')
COMP = re.compile(rf'extractvalue %dx\.types\.CBufRet\.i32 {ID}, ([0-3])')
FIRST = re.compile(rf'call i32 @dx\.op\.waveReadLaneFirst\.i32\(i32 118, i32 {ID}\)')
ANN = re.compile(r'call %dx\.types\.Handle @dx\.op\.annotateHandle\(i32 216, '
                 rf'%dx\.types\.Handle {ID}, %dx\.types\.ResourceProperties '
                 r'\{ i32 (\d+), i32 (\d+) \}\)')
ROOT = ('call %dx.types.Handle @dx.op.createHandleFromBinding(i32 217, '
        '%dx.types.ResBind { i32 0, i32 0, i32 0, i8 2 }, i32 0, i1 false)')
LOAD = re.compile(r'call %dx\.types\.ResRet\.f32 @dx\.op\.bufferLoad\.f32'
                  rf'\(i32 68, %dx\.types\.Handle {ID}, i32 {ID}, i32 undef\)')
HEAP = re.compile(r'call %dx\.types\.Handle @dx\.op\.createHandleFromHeap'
                  rf'\(i32 218, i32 {ID}, i1 false, i1 false\)')


def literal(op, expr, number):
    m = re.fullmatch(rf'{op} i32 ({V}|\d+), ({V}|\d+)', expr)
    if m:
        if m[2] == str(number):
            return m[1]
        if op in ('and', 'add') and m[1] == str(number):
            return m[2]
    return None


class Mesh:
    def __init__(self, body):
        self.ins = {}
        self.block = {}
        self.uses = defaultdict(list)
        self.preds = defaultdict(list)
        self.cb = {}
        self.unknown_cb = False
        self.sizes = set()
        self.waves = []
        block = '%0'
        self.blocks = {block}
        for raw in body.splitlines():
            label = re.match(r'\s*; <label>:(\d+)', raw) or re.match(r'^([-.\w$]+):', raw)
            if label:
                block = '%' + label[1]
                if block in self.blocks and self.ins:
                    raise ValueError()
                self.blocks.add(block)
                continue
            line = ' '.join(raw.partition(';')[0].split())
            if not line:
                continue
            m = SSR.fullmatch(line)
            dst, rhs = m.groups() if m else (None, line)
            if dst:
                if dst in self.ins:
                    raise ValueError()
                self.ins[dst] = rhs
                self.block[dst] = block
            for src in set(re.findall(V, rhs)):
                self.uses[src].append((dst, rhs))
            if '@dx.op.waveReadLaneFirst.' in rhs:
                self.waves.append((dst, rhs))
            if line.startswith('br '):
                for target in re.findall(r'label ' + ID, line):
                    self.preds[target].append((block, line))
            if '@dx.op.cbufferLoad' in rhs and not CB.fullmatch(rhs):
                self.unknown_cb = True
        for load, expr in self.ins.items():
            m = CB.fullmatch(expr)
            if not m:
                continue
            ann = ANN.fullmatch(self.get(m[1]))
            row = int(m[2])
            if not ann or ann[2] != '13' or self.get(ann[1]) != ROOT:
                self.unknown_cb = True
                continue
            size = int(ann[3])
            self.sizes.add(size)
            if not (0 < size <= 65536 and 16*row < size):
                self.unknown_cb = True
                continue
            for dst, rhs in self.uses[load]:
                ex = COMP.fullmatch(rhs)
                if dst and ex and ex[1] == load and 16*row+4*int(ex[2])+4 <= size:
                    self.cb[dst] = (row, int(ex[2]))
                else:
                    self.unknown_cb = True

    def get(self, ref):
        return self.ins.get(ref, '')

    def padding(self, word):
        if word not in self.cb or self.unknown_cb or len(self.sizes) != 1:
            return 'unknown','unknown'
        row = self.cb[word][0]
        words = min(4, next(iter(self.sizes))//4-4*row)
        touched = {i for r,i in self.cb.values() if r == row}
        return str(words-len(touched)), ''.join(ch for i,ch in enumerate('xyzw'[:words]) if i not in touched)

    def guard(self, dst, word):
        block = self.block[dst]
        if block == '%0' and not self.preds[block]:
            return 'entry'
        preds = self.preds[block]
        if len(preds) == 1:
            br = re.fullmatch(rf'br i1 {ID}, label {V}, label {V}', preds[0][1])
            if br:
                cond = self.get(br[1])
                cmp = re.fullmatch(rf'icmp (?:eq|ne) i32 {ID}, -?\d+', cond)
                if cmp is None:
                    cmp = re.fullmatch(rf'icmp (?:eq|ne) i32 -?\d+, {ID}', cond)
                if cmp:
                    mask = re.fullmatch(rf'and i32 ({V}|\d+), ({V}|\d+)', self.get(cmp[1]))
                    if mask and mask[1].isdigit() != mask[2].isdigit():
                        src = mask[2] if mask[1].isdigit() else mask[1]
                        if src in self.cb:
                            return 'same_masked_b0' if self.cb[src] == self.cb.get(word) else 'masked_b0'
                        return 'masked_other'
        return 'unknown'

    def suffix(self, dst):
        uses = self.uses[dst]
        masked = [d for d,e in uses if literal('and', e, 65535) == dst and d]
        if not masked:
            return 'unknown'
        if len(uses) != 1:
            return 'mixed_users'
        low = masked[0]
        # Check for at least one path to the address operand of a raw load.
        vals = [low] + [d for d,e in self.uses[low] if d and e.startswith('phi i32 ')]
        scaled = {d for v in vals for d,e in self.uses[v] if d and literal('shl',e,4) == v}
        adds = {d for v in scaled for d,e in self.uses[v] if d and literal('add',e,12) == v}
        if not adds:
            return 'low16'
        work = list(adds)
        seen = set()
        while work and len(seen) < 32:
            v = work.pop()
            if v in seen:
                continue
            seen.add(v)
            for d,e in self.uses[v]:
                if re.search(rf'@dx\.op\.rawBufferLoad\.\w+\(i32 139, %dx\.types\.Handle {V}, i32 {re.escape(v)},', e):
                    return 'low16_stride16_offset12_raw'
                if d and (e.startswith('add i32 ') or '@dx.op.binary.i32(i32 40,' in e):
                    work.append(d)
        return 'low16_stride16_offset12'

    def shape(self, index, word):
        pair = re.fullmatch(rf'add i32 {ID}, {ID}', self.get(index))
        if pair:
            for a,b in (pair.groups(), pair.groups()[::-1]):
                shift = literal('and', self.get(a), 2097136)
                source = literal('lshr', self.get(shift), 6)
                group = literal('and', self.get(b), 33554431)
                if (source in self.cb and self.cb[source] == self.cb.get(word)
                        and self.get(group) == 'call i32 @dx.op.groupId.i32(i32 94, i32 0)'):
                    return True
        return False

    def profile(self, dst, expr):
        wave = FIRST.fullmatch(expr)
        if not wave or not dst:
            return ('other_wave',)
        cast = re.fullmatch(rf'bitcast float {ID} to i32', self.get(wave[1]))
        lane = cast and re.fullmatch(rf'extractvalue %dx\.types\.ResRet\.f32 {ID}, 0', self.get(cast[1]))
        load = lane and LOAD.fullmatch(self.get(lane[1]))
        if not load:
            return ('other_source',)
        ann = ANN.fullmatch(self.get(load[1]))
        if not ann or (ann[2],ann[3]) != ('10','1033'):
            return ('typed_bitcast_other_props',)
        heap = HEAP.fullmatch(self.get(ann[1]))
        slot_expr = self.get(heap[1]) if heap else ''
        clamp = re.fullmatch(rf'call i32 @dx\.op\.binary\.i32\(i32 40, i32 {ID}, i32 (\d+)\)', slot_expr)
        if clamp and int(clamp[2]) >= 1023:
            slot_expr = self.get(clamp[1])
        word = literal('and', slot_expr, 1023)
        slot = 'low10' if word else ('other_slot' if heap else 'other_handle')
        root = 'unknown'
        if word in self.cb:
            row,chan = self.cb[word]
            root = f'b0[{row}].{"xyzw"[chan]}'
        elif word and self.get(word).startswith(('phi ', 'select ')):
            root = 'ambiguous'
        unused, channels = self.padding(word)
        return ('typed_bitcast_10_1033', slot, root, unused,
                'group_address' if self.shape(load[2],word) else 'unknown',
                self.guard(lane[1],word), self.suffix(dst),
                'same_block' if self.block[lane[1]] == self.block[dst] else 'different_blocks', channels)


def analyze(text):
    if not re.search(r'^;\s*Mesh Shader\s*$|^target triple = "dxil-ms-dx"', text, re.M):
        if re.search(r'^;\s*(?:Pixel|Vertex|Compute|Geometry|Domain|Hull|Amplification) Shader\s*$', text, re.M):
            return None
        raise ValueError()
    funcs = re.findall(r'^define void @[^\s(]+\(\) [^{\n]*\{\s*\n(.*?)^\}',text,re.M|re.S)
    if len(funcs) != 1 or len(re.findall(r'^define ',text,re.M)) != 1:
        raise ValueError()
    mesh = Mesh(funcs[0])
    if '@dx.op.setMeshOutputCounts(' not in funcs[0] or 'ret void' not in funcs[0]:
        raise ValueError()
    if len(mesh.waves) != funcs[0].count('@dx.op.waveReadLaneFirst.'):
        raise ValueError()
    return [mesh.profile(d,e) for d,e in mesh.waves]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('paths',nargs='+',type=Path)
    parser.add_argument('--dxc',help='Use a trusted DXC binary on DXIL containers instead of .ll text')
    parser.add_argument('--glob',help='Recursive directory glob, defaults to *.ll or *.dxil')
    args = parser.parse_args()
    pattern = args.glob or ('*.dxil' if args.dxc else '*.ll')
    stats = Counter(files=0,unreadable=0,non_mesh=0,mesh=0,mesh_with_waves=0,
                    broadcasts=0,group_address=0,mesh_with_group_address=0,guarded_chain=0,mesh_with_guarded_chain=0)
    counts = Counter()
    paths = set()
    for path in args.paths:
        try:
            if path.is_dir():
                found = {q.resolve() for q in path.rglob(pattern) if q.is_file()}
                if not found:
                    stats['unreadable'] += 1
                paths.update(found)
            else:
                paths.add(path.resolve())
        except (OSError,ValueError,RuntimeError):
            stats['unreadable'] += 1
    for p in paths:
        stats['files'] += 1
        try:
            if args.dxc:
                text = sp.check_output([args.dxc,'-dumpbin',str(p)],stderr=sp.DEVNULL,
                                       encoding='utf8',timeout=30)
            else:
                data = p.read_bytes()
                text = data.decode('utf-16' if data.startswith((b'\xff\xfe', b'\xfe\xff')) else 'utf-8-sig')
                text = text.replace('\r\n','\n')
            profiles = analyze(text)
        except (OSError,ValueError,sp.SubprocessError):
            stats['unreadable'] += 1
            continue
        if profiles is None:
            stats['non_mesh'] += 1
            continue
        stats['mesh'] += 1
        stats['mesh_with_waves'] += bool(profiles)
        stats['broadcasts'] += len(profiles)
        hits = sum('group_address' in row for row in profiles)
        stats['group_address'] += hits
        stats['mesh_with_group_address'] += bool(hits)
        chains = sum('group_address' in row and 'low16_stride16_offset12_raw' in row
                     and 'same_block' in row and ('masked_b0' in row or 'same_masked_b0' in row)
                     for row in profiles)
        stats['guarded_chain'] += chains
        stats['mesh_with_guarded_chain'] += bool(chains)
        counts.update(profiles)
    fields = ('source','heap','cbuffer','row_unobserved_dwords','address','immediate_guard','downstream','load_to_read','row_unobserved_channels')
    data = [dict(count=n,**dict(zip(fields,group))) for group,n in sorted(counts.items())]
    print(json.dumps(dict(stats,profiles=data),sort_keys=True))
    return int(not stats['mesh'] or stats['unreadable'] > 0)


if __name__ == '__main__':
    raise SystemExit(main())
