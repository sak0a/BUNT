"""Recompile the checked-in pixel replacements. No DXIL or SPIR-V is uploaded."""
import collections
import csv
import hashlib
import itertools
import os
from pathlib import Path
import re
import struct
import subprocess as sp
import sys


def check(ok, err):
    if not ok:
        raise ValueError(err)


def variant(source):
    # Independent reimplementation. Only these two full-screen sources.
    pattern = r'(#define CB4\(off\).*?Load4\(.*)'
    old, = re.findall(pattern, source)
    helpers = [old.replace('CB4', 'CB'+k).replace('Load4', 'Load'+k) for k in ('2','3')]
    s = source.replace(old, old+'\n'+'\n'.join(helpers))
    result, a = re.subn(r'CB4(\(\d+\))\.(xy|xyz)\b', lambda m: 'CB'+str(len(m[2]))+m[1],s)
    result, b = re.subn(r'\.Load4(\([^;\n]+?\))\.(xy|xyz)\b',
                        lambda m: '.Load'+str(len(m[2]))+m[1], result)
    check(a+b == 8, (a,b))
    return result


def dxil(source,name):
    src = Path('scratch.hlsl')
    src.write_text(source)
    blob = Path(name+'.dxil')
    sp.run(['dxc','-T','ps_6_6','-E','main',src,'-Fo',blob],check=True)
    sp.run(['dxv',blob],stdout=sp.PIPE,check=True)
    dump = sp.check_output(['dxc','-dumpbin',blob],text=True)
    return dump.split('define void @main() {')[1].split('\n}')[0]


def verify(a,b):
    # Check every raw-load change for exclusive subset use including status.
    count = 0
    saved = 0
    for before, after in zip(a.splitlines(),b.splitlines(),strict=True):
        if before == after:
            continue
        name = before.strip().split(' = ')[0]
        check('@dx.op.rawBufferLoad.i32' in before, before)
        width = int(re.search(r', i8 ([37]), i32 4\)', after)[1]).bit_count()
        check(after.replace(f'i8 {(1<<width)-1}, i32 4)', 'i8 15, i32 4)') == before, after)
        uses = [line.partition(';')[0].strip().rpartition(' = ')[-1] for line in a.splitlines() if
                re.search(r'(?<!\w)'+re.escape(name)+r'\b',line.partition(';')[0].strip().rpartition(' = ')[-1])]
        check(uses and all(re.fullmatch(r'extractvalue %dx.types.ResRet.i32 '+name+r', [0-'+str(width-1)+']',u)
                           for u in uses),uses)
        count += 1
        saved += 4-width
    check((count,saved)==(8,13), (count,saved))


def machine(log,stage):
    # Disassembly parsing derived from BUNT reports/city/mesh/compiler.
    block = log.split(stage+'\ndisasm:\n')[1].split('\n\n')[0]
    table = log.split(stage+':\n*** SHADER STATS ***\n')[1].split('***')[0]
    fields = {k:int(v) for k,v in re.findall(r'^(.+?): (\d+)$',table,re.M)}
    words = re.findall(r'; ([0-9a-f]{8}(?: [0-9a-f]{8})*)\s*$',block,re.M)
    code = b''.join(struct.pack('<I',int(w,16)) for row in words for w in row.split())
    check(code and len(code) == fields['Code size'], 'incomplete machine output')
    mem = collections.Counter(re.findall(r'^\s*((?:s_)?(?:t?buffer|global)_load\S*)\s',block,re.M))
    return hashlib.sha256(code).hexdigest(),fields,sorted(mem.items())


def study(root):
    output = csv.writer(sys.stdout,lineterminator='\n')
    output.writerow('replacement descriptor chip arm spv_loads same_isa same_loads inst bytes vgpr scratch isa_sha256'.split())
    for shader in ('normal','vignette'):
        source = (root/'shaders/replace'/('' if shader=='normal' else shader)/'7c649c422f6208e4.pixel.hlsl').read_text()
        mutant = source.replace('CB4(1072).xyz','CB4(1088).xyz')
        check(mutant != source, 'no negative control')
        a,b,_ = [dxil(s,shader+'-'+arm) for arm,s in
                 [('base',source),('masks',variant(source)),('mutant',mutant)]]
        verify(a,b)
        ref = {}
        for layout,arm in itertools.product(('ssbo','texel'),('base','masks','mutant')):
            sp.run(['./convert',shader+'-'+arm+'.dxil','control.spv',layout],check=True)
            sp.run(['spirv-val','--target-env','vulkan1.3','control.spv'],check=True)
            raw_spv = Path('control.spv').read_bytes()
            if arm == 'base':
                a_spv = raw_spv
            else:
                check((raw_spv==a_spv)==(arm=='masks'), (arm,layout,'SPIR-V changed'))
            asm=sp.check_output(['spirv-dis','control.spv'],text=True)
            loads=len(re.findall(r'\bOp(?:ImageFetch|Load) ',asm))
            for chip in ('navi21','navi31','gfx1201'):
                env = dict(os.environ,RADV_FORCE_FAMILY=chip,RADV_DEBUG='shaders,shaderstats',
                           RADV_PERFTEST='',MESA_SHADER_CACHE_DISABLE='true')
                result = sp.run(['./probe','mesh',layout],text=True,capture_output=True,env=env)
                Path('-'.join([shader,layout,chip,arm])+'.log').write_text(result.stderr)
                check(result.returncode == 0 and 'Null hardware (RADV '+chip.upper()+')' in result.stdout
                      and 'Validation Error' not in result.stderr,result.stderr[:1000])
                ps,stats,mem = machine(result.stderr,'Pixel Shader')
                ms,_,_ = machine(result.stderr,'Mesh Shader as NGG')
                old,partner,oldmem = ref.setdefault((layout,chip),(ps,ms,mem))
                check(ms == partner and mem, 'partner changed or absent load')
                check(arm != 'mutant' or old != ps,'ineffective negative control')
                output.writerow([shader,layout,chip,arm,loads,old==ps,oldmem==mem,stats['Instructions'],
                                 stats['Code size'],stats['VGPRs'],stats['Scratch size'],ps])


if __name__ == '__main__':
    study(Path(sys.argv[1]))
