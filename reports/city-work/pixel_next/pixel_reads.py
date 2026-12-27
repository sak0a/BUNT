"""Static survey of DXC -dumpbin listings for emitted pixel shaders. Reads only, prints aggregate JSON."""
import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path
import re
import subprocess

ID = r'%[-.\w$]+'
RAW = re.compile(r'call %dx\.types\.ResRet\.(i32|f32) @dx\.op\.rawBufferLoad\.\1\(i32 139, %dx\.types\.Handle ('+ID+r'), i32 ('+ID+r'|\d+), i32 undef, i8 (1|3|7|15), i32 (4|8|16)\)')
USE = re.compile(r'extractvalue %dx\.types\.ResRet\.(?:i32|f32) ('+ID+r'), (\d+)')
ANN = re.compile(r'call %dx\.types\.Handle @dx\.op\.annotateHandle\(i32 216, %dx\.types\.Handle ('+ID+r'), %dx\.types\.ResourceProperties \{ i32 (\d+), i32 (-?\d+) \}\)')
BIND = re.compile(r'call %dx\.types\.Handle @dx\.op\.createHandleFromBinding\(i32 217, %dx\.types\.ResBind (?:\{ i32 (\d+), i32 (\d+), i32 (\d+), i8 0 \}|zeroinitializer), i32 (\d+), i1 false\)')
HEAP = re.compile(r'call %dx\.types\.Handle @dx\.op\.createHandleFromHeap\(i32 218, i32 (?:'+ID+r'|\d+), i1 false, i1 (true|false)\)')
PURE = re.compile(r'(?:add|sub|mul|[fsu]div|[fsu]rem|fadd|fsub|fmul|shl|lshr|ashr|and|or|xor|bitcast|trunc|zext|sext|[us]itofp|fpto[us]i|fpext|fptrunc|select|icmp|fcmp|extractvalue|phi) |call [^ ]+ @dx\.op\.(?:unary|unaryBits|binary|tertiary|loadInput|cbufferLoadLegacy|annotateHandle|createHandleFromBinding|createHandleFromHeap)[.(]')
HOST = {252:'host_tables',253:'host_shifts',254:'host_memory',255:'host_strides'}


def survey(text):
    if not re.search(r'^;\s*Pixel Shader\s*$',text,re.M):
        raise ValueError('Expected DXC pixel shader runtime info')
    bodies=re.findall(r'^define void @[^\s(]+\(\) \{\r?\n(.*?)^\}',text,re.S|re.M)
    if len(bodies)!=1:
        raise ValueError('Expected one DXIL entry body')
    instructions=[]
    uses=defaultdict(list)
    creators,handles={},{}
    for line in bodies[0].splitlines():
        if re.match(r'^\s*;\s*<label>:',line):
            instructions.append(('', 'block:'))
        line=line.partition(';')[0].strip()
        if not line:
            continue
        dst,_,op=line.rpartition(' = ')
        instructions.append((dst,op))
        if m:=BIND.fullmatch(op):
            low,high,space,index=map(int,m.groups('0'))
            if low==high==index:
                creators[dst]=HOST.get(index,'binding') if space==1 else 'binding'
        if m:=HEAP.fullmatch(op):
            creators[dst]='nonuniform_heap' if m[1]=='true' else 'heap'
        if m:=ANN.fullmatch(op):
            handles[dst]=creators.get(m[1],'unresolved') if m.groups()[1:] == ('11','0') else 'other_properties'
        for ref in re.findall(ID,op):
            uses[ref].append(op)
    sites=0
    sources,widths,excluded,hits,hit_sources=Counter(),Counter(),Counter(),Counter(),Counter()
    prior=defaultdict(list)
    for dst,op in instructions:
        if '@dx.op.rawBufferLoad.' not in op:
            if not PURE.match(op):
                prior.clear()
            continue
        sites+=1
        m=RAW.fullmatch(op)
        if not m or not dst:
            excluded['unparsed_or_structured']+=1
            prior.clear()
            continue
        kind,h,at,mask,align=m.groups()
        width=int(mask).bit_count()
        source=handles.get(h,'unresolved')
        sources[source]+=1
        widths[width]+=1
        if source in ('unresolved','other_properties','nonuniform_heap'):
            excluded[source]+=1
            prior.clear()
            continue
        if not uses[dst] or any(not (u:=USE.fullmatch(expr)) or u[1]!=dst or int(u[2])>=width for expr in uses[dst]):
            excluded['status_or_opaque_or_unused']+=1
            continue
        dynamic=at.startswith('%')
        offset=0 if dynamic else int(at)
        if offset%int(align) or offset+4*width>1<<32:
            excluded['alignment_or_overflow']+=1
            continue
        key=(kind,h,align,at if dynamic else 'constant')
        for start,count in reversed(prior[key]):
            if start<=offset and offset+4*width<=start+4*count:
                if start!=offset:
                    hit='interior_static'
                elif width==count:
                    hit='duplicate'
                else:
                    hit='narrow_prefix'
                hits[hit]+=1
                hit_sources[source]+=1
                break
        else:
            prior[key].append((offset,width))
    return dict(raw_sites=sites,by_source=dict(sources),widths_dwords=dict(widths),
                excluded=dict(excluded),screened_sites=sites-sum(excluded.values()),
                contained_sites=sum(hits.values()),containment=dict(hits),contained_by_source=dict(hit_sources))


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('paths',nargs='+',type=Path)
    parser.add_argument('--dxc',help='Path to trusted DXC for binary inputs, otherwise read -dumpbin text')
    args=parser.parse_args()
    for i,path in enumerate(args.paths,1):
        text=(subprocess.check_output([args.dxc,'-dumpbin',str(path.resolve())],text=True)
              if args.dxc else path.read_text(encoding='utf-8-sig'))
        print(json.dumps(dict(input=i,**survey(text)),sort_keys=True))


if __name__=='__main__':
    main()
