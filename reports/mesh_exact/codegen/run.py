"""Inspect BUNT's native exact-count mesh lowering on synthetic GFX10 inputs."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess as sp
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
TEST = 'emit::exact_fixture::exact_cases'
PINS = {
    'lower.rs': 'ecf416c91c7874bac4020e0e5abde4d44060c4428fcc7792b407a054ec8e3729',
    'mod.rs': 'c54f6b4b2248abe5c94bbab71358b4300a7b8fdc40c74c55e2fee1e217f903e8',
}


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def prepare(out):
    require(sys.platform == 'linux' and not out.is_relative_to(ROOT)
            and not any(c.isspace() for c in str(out)), 'use a fresh Linux scratch directory without spaces')
    out.mkdir(mode=0o700)
    # Same two-crate isolation as BUNT #45. No changes inside translator functions.
    manifest = (ROOT / 'Cargo.toml').read_text()
    members = 'members = ["crates/*", "apps/*"]'
    require(manifest.count(members) == 1, 'workspace changed')
    (out / 'Cargo.toml').write_text(manifest.replace(members, 'members = ["crates/*"]'))
    shutil.copyfile(ROOT / 'Cargo.lock', out / 'Cargo.lock')
    for crate in ('jaxe-shader', 'jaxe-tracy'):
        shutil.copytree(ROOT / 'crates' / crate, out / 'crates' / crate)
    emit = out / 'crates/jaxe-shader/src/emit'
    for name, digest in PINS.items():
        require(hashlib.sha256((emit / name).read_bytes()).hexdigest() == digest, f'review changed {name}')
    shutil.copyfile(HERE / 'fixture.rs', emit / 'exact_fixture.rs')
    with (emit / 'mod.rs').open('a') as f:
        f.write('\n#[cfg(test)]\nmod exact_fixture;\n')
    sp.run(['cc', '-c', HERE / 'linux.c', '-o', out / 'linux.o'], check=True)


def emit(out, mode):
    env = {k: v for k, v in os.environ.items() if not k.startswith('JAXE_')}
    env.pop('CARGO_ENCODED_RUSTFLAGS', None)
    dest = out / mode
    dest.mkdir()
    env.update(EXACT_DIR=str(dest), RUSTFLAGS=f'-Clink-arg={out}/linux.o', CARGO_BUILD_JOBS='2',
               CARGO_TARGET_DIR=str(out / 'target'), CARGO_PROFILE_TEST_DEBUG='0', CARGO_INCREMENTAL='0')
    if mode != 'base':
        env['JAXE_MESH_COUNTS'] = 'exact'
    cmd = ['cargo', 'test', '--config', 'profile.dev.package."*".opt-level=0', '--offline',
           '-p', 'jaxe-shader', '--lib', '--', TEST, '--exact']
    log = sp.check_output(cmd, cwd=out, env=env, text=True)
    require(f'test {TEST} ... ok' in log and 'test result: ok. 1 passed;' in log, log)
    print(mode, log, flush=True)


def coalesce(out):
    """Reuse only the normal barrier emitted for this instruction in this invocation."""
    path = out / 'crates/jaxe-shader/src/emit/lower.rs'
    code = path.read_text()
    start = code.index('        let counts_here = name == "s_barrier"')
    end = code.index('            self.mesh_counts_now();', start)
    old = code[start:end]
    require(old.count('        let r = match') == 1 and old.count('self.meets.push(b);') == 1
            and old.count('"barrier", Attr::NoDuplicate') == 2, 'changed barrier dispatch')
    probe = old.replace('        let r = match', '        let mut synced = false;\n        let r = match')
    probe = probe.replace('self.meets.push(b);', 'self.meets.push(b);\n                synced = true;')
    cut = probe.index('            // a group barrier of its own')
    probe = probe[:cut] + '''            // A normal mode 9 or 11 barrier here already orders the request.
            if !synced {
                let (mode, void) = (self.s.m.i32(1 | 8), self.s.t.void);
                self.s
                    .op(self.cur, "barrier", Attr::NoDuplicate, void, 80, &[mode]);
            }
'''
    path.write_text(code[:start] + probe + code[end:])


def skip_flag(out):
    """Applied after coalesce, preserving the original +2 dword eligibility gate."""
    path = out / 'crates/jaxe-shader/src/emit/lower.rs'
    code = path.read_text()
    old = '                    mesh_counts = Some((c, s.lds_dwords));\n                    s.lds_dwords += 2;'
    require(code.count(old) == 1, 'changed allocation')
    code = code.replace(old, '''                    mesh_counts = Some((c, s.lds_dwords));
                    let exports = alloc_region.iter().any(|&b| {
                        p.blocks[b].insts.iter().any(|i| matches!(i.fields, Fields::Exp { .. }))
                    });
                    s.lds_dwords += if exports { 2 } else { 1 };''')
    for line, early in [('self.s.m.store(c, at, m0);', 'return Ok(());'),
                        ('"setMeshOutputCounts", Attr::NoUnwind, void, 168, &[v, p]);\n        let flag', 'return;')]:
        require(code.count(line) == 1, 'changed flag handling')
        at = code.index(line) + line.index(';') + 1
        code = code[:at] + '''
        if self.s.lds_dwords == base + 1 {
            ''' + early + '''
        }''' + code[at:]
    path.write_text(code)


def build(out):
    prepare(out)
    emit(out, 'base')
    emit(out, 'exact')
    coalesce(out)
    emit(out, 'sync')
    skip_flag(out)
    emit(out, 'lean')


def verify(out):
    from check import BARRIER, Program, exercise

    modes = ('base', 'exact', 'sync', 'lean')
    inputs = {'main': 0, 'masked': 0, 'duplicate': 0, 'missing': 0, 'uniform': 0,
              'existing': 256, 'full': 7168, 'two_barriers': 256, 'request_export': 0}
    rows, groups = [], 0
    for shape, dwords in inputs.items():
        for n in (32, 64, 128):
            name = f'{shape}-{n}'
            programs, files = {}, {}
            admitted = shape not in ('missing', 'uniform', 'full')
            for mode in modes:
                path = out / mode / (name+'.dxil')
                sp.run(['dxv', path], check=True, stdout=sp.DEVNULL)
                asm = sp.check_output(['dxc', '-dumpbin', path], text=True)
                require(f'NumThreads=({n},1,1)' in asm, name)
                path.with_suffix('.ll').write_text(asm)
                program = programs[mode] = Program(asm)
                binary = files[mode] = path.read_bytes()
                dynamic = admitted and mode != 'base'
                skip = dynamic and mode == 'lean' and shape != 'request_export'
                alloc = re.findall(r'@dx.op.setMeshOutputCounts\(i32 168, i32 (%?\d+), i32 (%?\d+)\)', program.body)
                require(len(alloc) == 1 and (all(v.startswith('%') for v in alloc[0])
                                           if dynamic else alloc[0] == (str(n), str(n))), name)
                original = int(bool(dwords)) + int(shape == 'two_barriers')
                barriers = (1 + int(mode == 'exact') + int(shape == 'two_barriers')) if dynamic else original
                require(program.barriers == barriers, (name, mode, 'barrier count'))
                require(program.dwords == dwords + (2 if dynamic else 0) - int(skip), (name, mode, 'LDS'))
                require(program.body.count('@dx.op.emitIndices') == 2 + int(
                    not dynamic and shape == 'request_export') - int(skip), (name, mode, 'writes'))
                groups += exercise(program, shape, n, dynamic)
                rows.append(dict(shape=shape, threads=n, mode=mode, dynamic=dynamic,
                                 instructions=len(program.ops), barriers=barriers, lds_bytes=program.dwords*4,
                                 size=len(binary), sha256=hashlib.sha256(binary).hexdigest()))
            if admitted:
                # The sync probe removes precisely one adjacent barrier, with
                # all other guest barriers and entry instructions unchanged.
                pair = BARRIER + '  ; Barrier(barrierMode)\n  ' + BARRIER
                exact = programs['exact'].body
                require(exact.count(pair) == 1 and exact.replace(pair, BARRIER) == programs['sync'].body,
                        (name, 'unexpected barrier edit'))
                require((files['sync'] == files['lean']) == (shape == 'request_export'), name)
            else:
                require(len(set(files.values())) == 1, (name, 'fallback changed'))
    damaged = (out / 'sync/main-128.ll').read_text()
    for mutation in (damaged.replace(BARRIER, ''), damaged.replace(', 4095', ', 4094', 1),
                     damaged.replace('lshr i32 %24, 12', 'lshr i32 %24, 11'),
                     damaged.replace(', 4095', ', 255', 1)):
        require(mutation != damaged, 'stale mutation')
        try:
            exercise(Program(mutation), 'main', 128, True)
        except ValueError:
            continue
        raise ValueError('missed malformed group')
    report = dict(kind='synthetic-dxil', modules=len(rows), groups=groups, negative_controls=4, rows=rows)
    (out / 'summary.json').write_text(json.dumps(report, indent=2)+'\n')
    print(f'{len(rows)} validated modules, {groups} modeled groups, 4 rejected mutations')
    for row in rows:
        if row['threads'] == 128:
            print(row['shape'], row['mode'], row['instructions'], row['barriers'], row['lds_bytes'])


if __name__ == '__main__':
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument('out', type=Path)
    cli.add_argument('--check-only', action='store_true', help='revalidate an existing scratch build')
    args = cli.parse_args()
    target = args.out.resolve()
    require(not target.is_relative_to(ROOT), 'use external scratch')
    if not args.check_only:
        build(target)
    verify(target)
