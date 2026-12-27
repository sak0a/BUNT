"""Compile only. Adapted from BUNT reports/city/mesh/compiler/compare.py at 861ba6e85dd75d79d2e2e3db7187e033428ad8f9."""
import difflib
import hashlib
import json
import os
from pathlib import Path
import re
import struct
import subprocess as sp
import sys

MESH = 'Mesh Shader as NGG'
PIXEL = 'Pixel Shader'


def parse(log, stage):
    marker = stage + '\ndisasm:\n'
    stats = '\n' + stage + ':\n*** SHADER STATS ***\n'
    if log.count(marker) != 1 or log.count(stats) != 1:
        raise ValueError('missing or ambiguous ' + stage)
    block = log.split(marker)[1].split('\n\n')[0]
    table = log.split(stats)[1].split('***')[0]
    fields = {k: int(v) for k, v in re.findall(r'^(.+?): (\d+)$', table, re.M)}
    words = re.findall(r'; ([0-9a-f]{8}(?: [0-9a-f]{8})*)\s*$', block, re.M)
    code = b''.join(struct.pack('<I', int(w, 16)) for row in words for w in row.split())
    if not code or len(code) != fields['Code size']:
        raise ValueError('incomplete disassembly')
    fields['sha256'] = hashlib.sha256(code).hexdigest()
    asm = [line.partition(';')[0].rstrip() + '\n' for line in block.splitlines()]
    return fields, asm


def check(test, why):
    if not test:
        raise ValueError(why)


def strip_bc(s):
    # The converter also emits two BroadcastFirst on constant mesh counts.
    pattern = r'^\s*(%\d+) = OpGroupNonUniformBroadcastFirst %uint %uint_3 (%\d+)$'
    (out, arg), = re.findall(pattern, s, re.M)
    return re.sub(out + r'\b', arg, re.sub(pattern, '', s, flags=re.M))


def canonical(s):
    # Compare SPIR-V, ignoring local ID allocation and whitespace.
    ids = {}
    text = ' '.join(l for l in s.splitlines() if not l.startswith(';'))
    return re.sub(r'%\d+\b', lambda m: ids.setdefault(m[0], '%' + str(len(ids))),
                  ' '.join(text.split()))


def spv(name):
    sp.run(['spirv-val', '--target-env', 'vulkan1.3', name+'.spv'], check=True)
    s = sp.check_output(['spirv-dis', name+'.spv'], text=True)
    Path(name+'.spvasm').write_text(s)
    return s


def assemble(name, s):
    sp.run(['spirv-as', '--target-env', 'vulkan1.3', '-o', name + '.spv', '-'],
           text=True, input=s, check=True)
    return spv(name)


def storage(s):
    # Hypothetical alias for in-bounds unconverted 16-byte RGBA words.
    # No reinterpretation of the raw lookup tables or dependent address.
    check(s.count('OpImageFetch ') == 1, 'unexpected additional image fetch')
    old = re.search(
        r'(%\d+) = OpAccessChain %_ptr_UniformConstant_\d+ %\d+ (%\d+)\s+'
        r'(%\d+) = OpLoad %\d+ \1\s+(%\d+) = OpImageFetch %v4float \3 (%\d+)\s+'
        r'(%\d+) = OpCompositeExtract %float \4 0\s+(%\d+) = OpBitcast %uint \6', s)
    check(old is not None, 'expected typed descriptor path')
    slot, coord, result = old[2], old[5], old[7]
    s = s[:old.start()] + f'''%buf = OpAccessChain %_ptr_StorageBuffer_SSBO %alias {slot}
    %idx = OpShiftLeftLogical %uint {coord} %uint_2
    %ptr = OpAccessChain %_ptr_StorageBuffer_uint %buf %uint_0 %idx
    {result} = OpLoad %uint %ptr''' + s[old.end():]
    s = s.replace('OpEntryPoint MeshEXT %main "main"', 'OpEntryPoint MeshEXT %main "main" %alias')
    s = s.replace('OpDecorate ', '''OpDecorate %alias DescriptorSet 0
    OpDecorate %alias Binding 7
    OpDecorate %alias NonWritable
    OpDecorate ''', 1)
    return s.replace('%main = OpFunction', '''%alias = OpVariable %_ptr_StorageBuffer__runtimearr_SSBO StorageBuffer
    %main = OpFunction''')


def convert(root, mode, case):
    names, codes, irs = [], [], []
    for arm in 'ab':
        name = f'{mode}-{case}-{arm}'
        path = root / arm / 'fixed/16712191' / f'w64-{case}-128.dxil'
        sp.run(['dxv', path], stdout=sp.DEVNULL, check=True)
        blob = path.read_bytes()
        sp.run(['./convert', path, name+'.spv', mode], check=True)
        ir = spv(name)
        check(ir.count('OpImageFetch %v4float ') == 1, name)
        check('OpBitcast %uint' in ir and 'LocalSize 128 1 1' in ir, name)
        if case in ('chain','branch'):
            check('%uint_65535' in ir and '%uint_12' in ir and
                  ('OpImageFetch %v4uint' if mode=='texel' else 'OpAccessChain %_ptr_StorageBuffer_uint') in ir, name)
        if case == 'branch':
            check(ir.count('OpBranchConditional ') == 4 and ir.count('OpPhi %uint ') == 1, name)
            check(ir.find('OpBranchConditional ', ir.find('OpBranchConditional ')+1)
                  < ir.index('OpImageFetch %v4float') < ir.index('OpPhi %uint'), name)
        names.append(name)
        codes.append(blob)
        irs.append(ir)
    if case == 'thread':
        check(codes[0] == codes[1] and irs[0] == irs[1], case)
        # Intentional negative control. Never run this shader.
        names.append(f'{mode}-{case}-wrong')
        assemble(names[-1], strip_bc(irs[0]))
    else:
        check(codes[0] != codes[1], case)
        check(canonical(strip_bc(irs[0])) == canonical(irs[1]), case+' SPIR-V delta')
        if case == 'branch' and mode == 'ssbo':
            names.append(f'{mode}-{case}-retain')
            retained = assemble(names[-1], storage(irs[0]))
            names.append(f'{mode}-{case}-storage')
            ir = assemble(names[-1], storage(irs[1]))
            check(canonical(strip_bc(retained)) == canonical(ir), 'alias delta')
            check('OpImageFetch ' not in ir and ir.count('OpBranchConditional ') == 4, 'storage')
    return names


def driver(icd, name, family, wave, mode):
    stem = f'{family}-{wave}-{name}'
    env = dict(os.environ, VK_DRIVER_FILES=str(icd), VK_ICD_FILENAMES=str(icd),
               RADV_FORCE_FAMILY=family, RADV_DEBUG='shaders,shaderstats', MESA_SHADER_CACHE_DISABLE='true',
               RADV_PERFTEST='gewave32' if wave == 32 else '')
    cmd = sp.run(['./probe', name, mode], env=env, text=True, capture_output=True)
    Path(stem + '.log').write_text(cmd.stderr)
    check(cmd.returncode == 0 and 'VUID-' not in cmd.stderr, stem+' validation')
    check('Null hardware (RADV ' + family.upper() + ')' in cmd.stdout, stem)
    mesh, asm = parse(cmd.stderr, MESH)
    pixel, _ = parse(cmd.stderr, PIXEL)
    text = ''.join(asm)
    check(('s_mov_b32 exec_lo' if wave == 32 else 's_mov_b64 exec,') in text, stem)
    mesh['first'] = text.count('v_readfirstlane_b32')
    mesh['scalar_buf'] = text.count('s_buffer_load')
    mesh['format_x'] = text.count('buffer_load_format_x')
    mesh['vector_buf'] = len(re.findall(r'^\s*buffer_load', text, re.M))
    mesh['pixel'] = pixel['sha256']
    mesh['spv'] = hashlib.sha256(Path(name+'.spv').read_bytes()).hexdigest()
    Path(stem+'.isa').write_text(text)
    return mesh, asm


def main(root, icd):
    spv('control')
    stats = {}
    print('family wave mode case arm bytes_equal pixel_equal inst bytes readfirstlane formatted scalar_buf vector_buf VGPR SGPR scratch LDS subgroups')
    for mode in ('ssbo','texel'):
        for case in ('branch','chain','packed','thread'):
            names = convert(root, mode, case)
            for family in ('navi21', 'navi31', 'gfx1201'):
                for wave in (64, 32):
                    for i, name in enumerate(names):
                        m, a = driver(icd, name, family, wave, mode)
                        stem = f'{family}-{wave}-{name}'
                        stats[stem] = m
                        if i == 0:
                            ref, before = m, a
                            continue
                        eq = ref['sha256'] == m['sha256']
                        check(ref['pixel']==m['pixel'], stem+' pixel')
                        if name.endswith('-storage'):
                            check(m['sha256'] == alias, 'alias broadcast effect')
                        if name.endswith('-retain'):
                            alias = m['sha256']
                        if case == 'thread':
                            check(eq == (i == 1), stem+' control')
                        Path(stem+'.diff').write_text(''.join(difflib.unified_diff(before,a,names[0],name)))
                        print(family, wave, mode, case, name.split('-')[-1], int(eq), int(ref['pixel']==m['pixel']),
                              *(f'{ref[k]}/{m[k]}' for k in ('Instructions','Code size','first','format_x','scalar_buf',
                                                            'vector_buf','VGPRs','SGPRs','Scratch size','LDS size','Subgroups per SIMD')))
    Path('stats.json').write_text(json.dumps(stats, indent=2)+'\n')


if __name__ == '__main__':
    main(Path(sys.argv[1]).resolve(strict=True), Path(sys.argv[2]).resolve(strict=True))
