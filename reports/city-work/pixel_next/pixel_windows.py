"""Aggregate read windows in PS DXIL. Output contains no paths or shader contents."""
import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path
import re
import subprocess as sp
from pixel_reads import ANN, BIND, HEAP, HOST, ID, RAW, USE

# Only arithmetic and tuple extraction may separate candidates.
BETWEEN = re.compile(r'(?:add|sub|mul|[fsu]div|[fsu]rem|fadd|fsub|fmul|shl|lshr|ashr|and|or|xor|bitcast|trunc|zext|sext|[us]itofp|fpto[us]i|fpext|fptrunc|select|icmp|fcmp|extractvalue) ')
LIMITS = {'host_memory': 16 << 20, 'host_shifts': 8 << 20, 'host_strides': 8 << 20}
PS = re.compile(r'^;\s*Pixel Shader\s*$', re.M)
PAIR = {'host_strides', 'host_shifts'}


def analyze(text):
    if not PS.search(text):
        return Counter(non_pixel_or_no_runtime_info=1)
    bodies = re.findall(r'^define void @[^\s(]+\(\) \{\r?\n(.*?)^\}',text,re.S|re.M)
    if len(bodies) != 1:
        return Counter(malformed_pixel=1)
    info = Counter(pixel=1)
    uses = defaultdict(list)
    creators, handles, ir = {}, {}, []
    for line in bodies[0].splitlines():
        if re.match(r'^\s*;\s*<label>:',line):
            ir.append(('', 'block:'))
        line = line.partition(';')[0].strip()
        if not line:
            continue
        dst, _, op = line.rpartition(' = ')
        ir.append((dst, op))
        if m := BIND.fullmatch(op):
            low,high,space,index = map(int,m.groups('0'))
            if low == high == index:
                creators[dst] = HOST.get(index,'binding') if space == 1 else 'binding'
        if m := HEAP.fullmatch(op):
            creators[dst] = 'nonuniform_heap' if m[1]=='true' else 'heap'
        if m := ANN.fullmatch(op):
            handles[dst] = creators.get(m[1],'unresolved') if m.groups()[1:] == ('11','0') else 'other_properties'
        for ref in re.findall(ID,op):
            uses[ref].append(op)
    previous = None
    joined = set()
    for dst,op in ir:
        if BETWEEN.match(op):
            continue
        prior, previous = previous, None
        if '@dx.op.rawBufferLoad.' not in op:
            if op == 'block:' or op.endswith(':') or op.startswith(('br ', 'switch ')):
                joined.clear()
            continue
        info['raw_sites'] += 1
        m = RAW.fullmatch(op)
        if not m or not dst:
            info['unparsed_or_structured'] += 1
            continue
        kind,h,at,mask,align = m.groups()
        width = int(mask).bit_count()
        source = handles.get(h,'unresolved')
        info['source.'+source] += 1
        info['width.'+str(width)] += 1
        if source in ('unresolved','other_properties','nonuniform_heap'):
            info['excluded_source'] += 1
            continue
        if not uses[dst] or any(not (u:=USE.fullmatch(expr)) or u[1]!=dst or int(u[2])>=width for expr in uses[dst]):
            info['excluded_usage'] += 1
            continue
        used = max(int(USE.fullmatch(expr)[2]) for expr in uses[dst])+1
        if used < width:
            info['trailing_sites'] += 1
            info['trailing_words'] += width-used
        if source in PAIR and width == 1:
            joined.add((source,at))
            if len({s for s in PAIR if (s,at) in joined}) == 2:
                info['stride_shift_same_offset_in_block'] += 1
                joined.difference_update((s,at) for s in PAIR)
        if at.startswith('%'):
            info['dynamic'] += 1
            continue
        start = int(at)
        end = start+4*width
        if align!='4' or start%4 or end>1<<32:
            info['excluded_alignment_or_wrap'] += 1
            continue
        info['literal'] += 1
        if source not in LIMITS or end > LIMITS[source] or width not in (2,3):
            continue
        info['eligible_literal_windows'] += 1
        if prior:
            ty,handle,base,limit = prior
            if (ty,handle)==(kind,h) and base < start < limit < end <= base+16:
                info['host_overlap_pairs'] += 1
                info['host_overlap_words'] += (limit-start)//4
                continue
        previous = kind,h,start,end
    if info['host_overlap_pairs']:
        info['matched_pixel'] = 1
    if info['stride_shift_same_offset_in_block']:
        info['dual_table_pixels'] = 1
    return info


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('paths',nargs='+',type=Path)
    parser.add_argument('--dxc',help='Use a trusted DXC binary and .dxil files instead of .ll text')
    parser.add_argument('--glob',help='Directory name pattern, e.g. *.ps.bin')
    opt = parser.parse_args()
    glob = opt.glob or ('*.dxil' if opt.dxc else '*.ll')
    paths = {q.resolve() for p in opt.paths for q in (p.rglob(glob) if p.is_dir() else [p]) if q.is_file()}
    if not paths or any(not p.exists() for p in opt.paths):
        parser.error('No files selected or a path is missing')
    stats = Counter(files=len(paths))
    for p in sorted(paths):
        try:
            txt = (sp.check_output([opt.dxc,'-dumpbin',str(p)],stderr=sp.DEVNULL,text=True)
                   if opt.dxc else p.read_text(encoding='utf-8-sig'))
            stats.update(analyze(txt))
        except (OSError,ValueError,sp.CalledProcessError):
            stats['unreadable'] += 1
    for key in ('pixel','matched_pixel','raw_sites','trailing_sites','host_overlap_pairs','stride_shift_same_offset_in_block'):
        stats[key] += 0
    print(json.dumps(stats,sort_keys=True))
    if not stats['pixel'] or stats['unreadable'] or stats['malformed_pixel']:
        raise SystemExit(2)


if __name__ == '__main__':
    main()
