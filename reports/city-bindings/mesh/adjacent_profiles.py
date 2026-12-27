"""Independent AMD profile, layout, wave, diagnostic and pass controls."""
import importlib.util
import subprocess as sp
import sys
from pathlib import Path


def load(name, file):
    spec = importlib.util.spec_from_file_location(name, file)
    obj = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(obj)
    return obj


def replace(text, old, new):
    if text.count(old) != 1:
        raise RuntimeError(f"fixture changed at {old}")
    return text.replace(old, new)


def exercise(root, kit, out):
    if not __debug__:
        raise ValueError("assertions required")
    m = load('mesh_kit', kit/'emit.py')
    old = root/'reports/city-work/predecode'
    sys.path.insert(0, str(old))
    audit = load('audit', old/'verify.py')
    build = out/'build'
    run = m.prepare(root, build)
    sp.run(['git', 'apply', str(kit/'shader.patch')], cwd=build, check=True)
    crate = build/'crates/jaxe-shader'
    guest = crate/'src/emit/wave_guest.rs'
    code = replace(guest.read_text(), 'fn synthetic_meshes() {', '''fn synthetic_meshes() {
    super::set_host_amd(true);
    super::set_host_rdna(true);
    super::set_host_rdna2(std::env::var_os("JAXE_TEST_RDNA2").is_some());
    super::set_host_native_16bit(true);
    super::set_view_heap_limit(999_999);
    super::set_view_title_limit(std::env::var("JAXE_TEST_LIMIT").unwrap().parse().unwrap());''')
    code = replace(code, 'for threads in [128]', 'for threads in [64, 128]')
    more = ('raw', 'thread', 'mixed', 'lane', 'badregister', 'badoffset', 'badtable', 'probe')
    code = replace(code, 'let shapes = [', 'let shapes = [' + ''.join(f'"{s}", ' for s in more))
    code = replace(code, 'let p = crate::spill::build', '''match shape {
                    "badregister" => native.layout[0].base_register = 1,
                    "badoffset" => native.layout[0].table_offset_dwords = 1,
                    "badtable" => native.layout[2].base_register = 1,
                    _ => (),
                }
                let p = crate::spill::build''')
    code = replace(code, 'let shader = super::translate_built(&c, &native, &p).unwrap();', '''
                let go = || super::translate_built(&c, &native, &p);
                let shader = if shape == "probe" {
                    super::lower::with_mesh_probe(12, go)
                } else { go() }.unwrap();''')
    guest.write_text(code)
    run.EXPECTED = {f'w{w}-{s}-{t}.dxil'
                    for s in (*m.SHAPES, *more) for w in (32, 64) for t in (64, 128)}
    profiles = ['amd', 'rdna2', 'low', 'nodead']
    for arm in ('off', 'on'):
        if arm == 'on':
            toml = crate/'Cargo.toml'
            toml.write_text(replace(toml.read_text(), '[features]',
                                    '[features]\ndefault = ["city-root-predecode"]'))
        for mode in profiles:
            opts = {'JAXE_TEST_WAVE_BFE': '4', 'JAXE_TEST_LIMIT': '511' if mode == 'low' else '606782'}
            if mode == 'rdna2':
                opts['JAXE_TEST_RDNA2'] = '1'
            dest = out/f'{mode}-{arm}'
            run.emit(build, dest, 'fixed', 16712190 if mode == 'nodead' else 16712191, overrides=opts)
            assert (dest/'feature').read_text() == arm
    for mode in profiles:
        changes, refused = [], []
        for name in sorted(run.EXPECTED):
            old, new = (out/f'{mode}-{a}'/name for a in ('off', 'on'))
            diff = old.read_bytes() != new.read_bytes()
            assert diff == (old.with_suffix('.words').read_bytes() != new.with_suffix('.words').read_bytes())
            if diff:
                changes.append(name)
                a, events = audit.inspect(old, 0, 'control')
                b, other = audit.inspect(new, 6, 'late-both')
                assert events == other and b < a
                print(mode, name, a, b)
            for path in (old, new):
                v = sp.run(['dxv', path], stdout=sp.PIPE, stderr=sp.STDOUT)
                if v.returncode:
                    # Disabling DEAD on the unchanged diagnostic variant
                    # can leave an unused atomic intrinsic on both sides.
                    assert mode == 'nodead' and not diff and '-probe-' in name, path
                    assert b"External function 'dx.op.atomicBinOp.i32' is unused" in v.stdout, v.stdout
                    refused.append(path.name)
        assert changes == (['w64-branch-128.dxil', 'w64-chain-128.dxil'] if mode in ('amd', 'rdna2') else [])
        print(mode, len(run.EXPECTED), 'pairs', len(changes), 'changed, DXV refusals', refused)


if __name__ == '__main__':
    exercise(*(Path(p).resolve() for p in sys.argv[1:]))
