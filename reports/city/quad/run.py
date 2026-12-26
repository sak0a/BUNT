"""Validate a quad-wide vote before pure shading and optionally inspect RADV null ISA."""
import argparse
from itertools import product
import json
import os
from pathlib import Path
import re
import subprocess as sp

HERE = Path(__file__).resolve().parent
CASES = ('nofade', 'low', 'high', 'edge')


def check(ok, reason):
    if not ok:
        raise ValueError(reason)


def scalar():
    # Lane index bits are (y,x). Incomplete coverage and a previous mask
    # discard both create helpers. Helpers provide derivatives but never vote.
    cases = wrong = 0
    for coverage, mask, keep in product(range(16), repeat=3):
        live = [bool((coverage & mask & keep) >> i & 1) for i in range(4)]
        row = [live[i] or live[i ^ 1] for i in range(4)]
        vote = [row[i] or row[i ^ 2] for i in range(4)]
        expected = [bool(coverage & mask & keep)] * 4
        check(vote == expected, (coverage, mask, keep))
        # Negative control: a horizontal exchange alone loses vertical helpers.
        wrong += row != expected
        cases += 1
    check(wrong > 0, 'insensitive truth table')
    print(f'{cases} masks matched, horizontal-only vote failed {wrong}')
    result = {}
    for case in CASES:
        covered_quads = selected_quads = surviving = writes = partial = 0
        for x, y in product(range(0, 64, 2), repeat=2):
            covered = selected = live = 0
            for i in range(4):
                u, v = x + i % 2, y + i // 2
                if u < 1 or v < 1 or u + v > 63:
                    continue
                covered += 1
                mask = {'high': 5, 'edge': 9}.get(case, 15)
                if not (mask >> i & 1):
                    continue
                selected += 1
                k = u + 3 * v
                if case == 'low' and k % 11 == 0:
                    continue
                if case == 'high' and (u // 8 + v // 8) % 4:
                    continue
                if case in ('high', 'edge') and k % 5 == 0:
                    continue
                live += 1
            covered_quads += covered > 0
            selected_quads += selected > 0
            surviving += live > 0
            partial += 0 < live < 4
            writes += live
        result[case] = dict(covered=covered_quads, after_mask=selected_quads,
                            surviving=surviving, partial=partial, pixels=writes)
        print(case, result[case])
    return dict(truth_cases=cases, incorrect_horizontal_only=wrong, open_quad_counts=result)


def compile_shader(out, name, stage, *defines):
    src = HERE / ('mesh.hlsl' if stage == 'ms' else 'pixel.hlsl')
    args = ['dxc', '-O3', '-T', stage + '_6_6', '-E', 'main', '-HV', '2021', *defines, src]
    sp.run([*args, '-Fo', name + '.dxil', '-Fc', name + '.asm'], cwd=out, check=True)
    sp.run(['dxv', name + '.dxil'], cwd=out, check=True, stdout=sp.DEVNULL)
    sp.run([*args, '-spirv', '-fspv-target-env=vulkan1.3', '-Fo', name + '.spv'],
           cwd=out, check=True)
    sp.run(['spirv-val', '--target-env', 'vulkan1.3', name + '.spv'], cwd=out, check=True)
    sp.run(['spirv-dis', name + '.spv', '-o', name + '.spvasm'], cwd=out, check=True)


def inspect(out, name, cuts, vote):
    dx = (out / (name + '.asm')).read_text()
    vk = (out / (name + '.spvasm')).read_text()
    check(dx.count('call void @dx.op.discard') == cuts == vk.count('OpDemoteToHelperInvocation'),
          name + ' unexpected discard count')
    check(dx.count('call void @dx.op.storeOutput') == 4 and dx.count('ret void') == 1 and
          vk.count('OpReturn') == 1 and 'OpKill' not in vk and 'OpTerminateInvocation' not in vk,
          name + ' unexpected exit or target')
    flags = re.findall(r'!\{i32 0, i64 (\d+)\}', dx)
    check(not any(int(f) & 8 for f in flags) and 'EarlyFragmentTests' not in vk,
          name + ' forced early testing')
    for axis in 'XY':
        check(dx.count('DerivFine' + axis + '(') == 1 and
              vk.count('OpDPd' + axis.lower() + 'Fine') == 1, name + ' missing derivative')
    swaps = re.findall(r'call i32 @dx.op.quadOp.i32\(i32 123, i32 %\d+, i8 (\d)\)', dx)
    check(swaps == (['0', '1'] if vote else []) and
          vk.count('OpGroupNonUniformQuadSwap') == len(swaps), name + ' wrong exchanges')
    if vote:
        check(max(dx.index('DerivFineX('), dx.index('DerivFineY(')) <
              dx.index('call i1 @dx.op.isHelperLane') < dx.index('call i32 @dx.op.quadOp') <
              dx.rindex('call i32 @dx.op.quadOp') < dx.index('!dx.controlflow.hints') <
              dx.rindex('call void @dx.op.discard'), name + ' DXIL vote placement')
        check(max(vk.index('OpDPdxFine'), vk.index('OpDPdyFine')) <
              vk.index('OpGroupNonUniformQuadSwap') < vk.rindex('OpGroupNonUniformQuadSwap') <
              vk.index('DontFlatten') < vk.rindex('OpDemoteToHelperInvocation'),
              name + ' SPIR-V vote placement')


def build(out):
    compile_shader(out, 'mesh', 'ms')
    for i, case in enumerate(CASES):
        for mode in ('base', 'vote', 'bad'):
            name = case + '_' + mode
            compile_shader(out, name, 'ps', f'-DCASE={i}', f'-D{mode.upper()}=1')
            inspect(out, name, min(i, 2), mode == 'vote' and i != 0)
    for ext in ('.dxil', '.spv'):
        check((out / ('nofade_base' + ext)).read_bytes() ==
              (out / ('nofade_vote' + ext)).read_bytes(), 'no-fade changed')
    print('13 DXIL and 13 SPIR-V binaries validated, no-fade control identical')


def parse(log, case, mode):
    # Limit matching to final disassembly. Earlier ACO dumps contain pseudo-ops.
    dis = 'Pixel Shader\ndisasm:\n'
    header = '\nPixel Shader:\n*** SHADER STATS ***\n'
    check(log.count(dis) == log.count(header) == 1, 'missing or ambiguous pixel shader')
    body = log.split(dis)[1].split('\n\n')[0]
    stats = log.split(header)[1].split('***')[0]
    fields = ('Instructions', 'Code size', 'VGPRs', 'Spilled VGPRs', 'Spilled SGPRs',
              'Subgroups per SIMD', 'Branches')
    result = {f: int(re.search('^' + f + r': (\d+)$', stats, re.M)[1]) for f in fields}
    words = re.findall(r'; ([0-9a-f]{8}(?: [0-9a-f]{8})*)\s*$', body, re.M)
    code = ' '.join(words).split()
    check(len(code) * 4 == result['Code size'] > 0, 'partial ISA')
    check(body.count('v_fract_f32') == 14, 'expected seven two-channel iterations')
    derivatives = list(re.finditer(
        r'v_subrev_f32_dpp v\d+, (v\d+), \1 quad_perm:\[([0-3,]+)\]', body))
    check(body.count('v_subrev_f32_dpp') == 2 and
          sorted(d[2] for d in derivatives) == ['0,0,2,2', '0,1,0,1'],
          'expected one X and one Y derivative subtraction')
    if case == 'nofade':
        return result, code

    # The mask discard may have a separate execz. Only consider the last
    # test before the ALU and require its destination to clear the whole loop.
    first, last = body.index('v_fract_f32'), body.rindex('v_fract_f32')
    jumps = list(re.finditer(r's_cbranch_execz (BB\d+)\s*;', body[:first]))
    check(len(jumps) == (1 if case == 'low' else 2), 'unexpected branches before shading')
    jump = jumps[-1]
    target = body.index('\n' + jump[1] + ':')
    check(target > last, 'branch fails to skip the full shading loop')
    before = body[:jump.start()]
    if mode == 'vote':
        check(all(d.end() < jump.start() for d in derivatives), 'vote gradients after jump')
        # The output register of both exchanges feeds the compare, which
        # intersects the execution mask before the forward branch.
        swaps = re.findall(r'v_or_b32_dpp (v\d+), \1, \1 quad_perm:\[([0-3,]+)\]', before)
        check([p for _, p in swaps] == ['1,0,3,2', '2,3,0,1'] and swaps[0][0] == swaps[1][0],
              'X and Y exchanges not found')
        after = before[before.rindex('v_or_b32_dpp'):]
        cmp = re.search(r'v_cmp_ne_i32_e(?:32|64) (\S+), 0, ' + swaps[1][0] + r'\s', after)
        check(cmp, 'missing vote compare')
        # Accept scheduling delays but refuse an intervening EXEC write.
        tail = [s.split(';')[0].strip() for s in after[cmp.end():].splitlines()[1:]
                if s.strip() and not s.strip().startswith('s_delay_alu ')]
        check(tail == ['s_mov_b64 exec, s[0:1]', 's_and_b64 exec, ' + cmp[1] + ', exec'],
              'expected restored exec and final vote AND immediately before jump')
    else:
        check(all(jump.end() < d.start() < target for d in derivatives),
              'base jump fails to skip both gradients')
        check('s_wqm_b64 exec,' in before.splitlines()[-2], 'unexpected base mask')
    result['jump_target'] = jump[1]
    result['derivative_subtractions_before_jump'] = before.count('v_subrev_f32_dpp')
    return result, code


def compare(out, icd):
    sp.run(['g++', '-std=c++17', '-O2', '-Wall', '-Wextra', '-Werror',
            HERE.parent / 'raster/raster.cpp', '-l:libvulkan.so.1', '-o', 'raster'],
           cwd=out, check=True)
    result = {}
    for family in ('navi21', 'navi31', 'gfx1201'):
        env = dict(os.environ, VK_DRIVER_FILES=str(icd), VK_ICD_FILENAMES=str(icd),
                   RADV_FORCE_FAMILY=family, RADV_DEBUG='shaders,shaderstats',
                   MESA_SHADER_CACHE_DISABLE='true')
        for var in ('VK_ADD_DRIVER_FILES', 'VK_INSTANCE_LAYERS'):
            env.pop(var, None)
        result[family] = {}
        for case in CASES:
            for mode in ('base', 'vote'):
                name = case + '_' + mode
                p = sp.run(['./raster', '--compile-only', 'mesh', name], cwd=out,
                           env=env, capture_output=True, text=True, check=True)
                (out / f'{family}-{name}.log').write_text(p.stderr)
                check(f'Null hardware (RADV {family.upper()})' in p.stdout, p.stdout)
                stats, code = parse(p.stderr, case, mode)
                result[family][name] = stats
                print(family, name, stats)
                if case == 'nofade':
                    if mode == 'base':
                        reference = code
                    else:
                        check(code == reference, 'no-fade ISA changed')
    return result


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument('out', type=Path, help='new external scratch directory')
    parser = cli.add_mutually_exclusive_group()
    parser.add_argument('--build-only', action='store_true', help='prepare CPU raster inputs')
    parser.add_argument('--radv', type=Path, help='RADV ICD manifest for offline null compilation')
    args = cli.parse_args()
    out = args.out.resolve()
    check(not out.is_relative_to(HERE.parents[2]), 'select scratch outside the checkout')
    out.mkdir()
    os.environ['TMPDIR'] = str(out)
    report = scalar()
    build(out)
    if args.radv:
        report['radv'] = compare(out, args.radv.resolve(strict=True))
    (out / 'quad.json').write_text(json.dumps(report, indent=2) + '\n')


if __name__ == '__main__':
    main()
