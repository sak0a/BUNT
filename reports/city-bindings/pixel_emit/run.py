"""Adapted from BUNT’s isolated Linux translation fixture (#64)."""
import csv
import hashlib
import os
import re
from pathlib import Path
import shutil
import subprocess as sp
import sys

HERE = Path(__file__).resolve().parent


def require(ok, message):
    if not ok:
        raise ValueError(message)


def prepare(source, build):
    source, build = Path(source).resolve(), Path(build).resolve()
    require(sys.platform == 'linux' and not build.is_relative_to(source)
            and not any(c.isspace() for c in str(build)), "Use fresh Linux scratch outside the tree without spaces")
    build.mkdir(parents=True, mode=0o700)
    toml = (source/'Cargo.toml').read_text()
    old = 'members = ["crates/*", "apps/*"]'
    require(toml.count(old) == 1, 'workspace changed')
    (build/'Cargo.toml').write_text(toml.replace(old, 'members = ["crates/*"]'))
    shutil.copyfile(source/'Cargo.lock', build/'Cargo.lock')
    for crate in ('jaxe-shader', 'jaxe-tracy'):
        shutil.copytree(source/'crates'/crate, build/'crates'/crate)
    d = build/'crates/jaxe-shader/src/emit'
    shutil.copyfile(HERE/'fixture.rs', d/'wave_guest.rs')
    with (d/'mod.rs').open('a') as f:
        f.write('\n#[cfg(test)]\nmod wave_guest;\n')
    sp.run(['cc', '-c', HERE/'linux.c', '-o', build/'linux.o'], check=True)


def emit(build, dest, profile):
    """Emit one arm in a fresh process."""
    build, dest = Path(build).resolve(), Path(dest).resolve()
    dest.mkdir(parents=True)
    env = {k: v for k, v in os.environ.items() if not k.startswith('JAXE_')}
    env.pop('CARGO_ENCODED_RUSTFLAGS', None)
    env.update(WAVE_GUEST_OUT=str(dest), RUSTFLAGS=f'-Clink-arg={build}/linux.o', CARGO_BUILD_JOBS='2',
               CARGO_TARGET_DIR=str(build/'target'), CARGO_PROFILE_TEST_DEBUG='0', CARGO_INCREMENTAL='0')
    env['JAXE_SHADER_OPT'] = '16712191'
    env['JAXE_TEST_PROFILE'] = profile
    cmd = ['cargo', 'test', '--config', 'profile.dev.package."*".opt-level=0', '--offline']
    cmd.extend(['-p', 'jaxe-shader', '--lib', '--', TEST, '--exact'])
    r = sp.run(cmd, cwd=build, env=env, text=True, stdout=sp.PIPE)
    print(r.stdout, flush=True)
    r.check_returncode()
    require(f'test {TEST} ... ok' in r.stdout and 'test result: ok. 1 passed;' in r.stdout, dest)
    got = {p.name for p in dest.glob('*.dxil')}
    require(got == EXPECTED, ('wrong files', EXPECTED ^ got))

TEST = "emit::wave_guest::pixel_sweep"
EXPECTED = {f'w{w}-{k}-{n}.dxil' for w in [32,64] for k in ['plain','masked'] for n in range(4)}

def patch(build):
    sp.run(['git', 'apply', HERE/'native.patch'], cwd=build, check=True)
    root = build/'crates/jaxe-shader/src/emit'
    target = root/'wave_guest.rs'
    old = '// REQUEST\n        (control, None)'
    new = """let dir = std::path::PathBuf::from(std::env::var_os("WAVE_GUEST_OUT").unwrap());
        let w = if wave64 {64} else {32};
        let k = if masked {"masked"} else {"plain"};
        let base=dir.parent().unwrap().join("control").join(format!("w{w}-{k}-{count}.dxil"));
        assert_eq!(std::fs::read(base).unwrap(), control);
        let rejected = lower::lower_request(&parts, false, Some(b"wrong host ABI")).unwrap();
        assert_eq!(rejected.0.dxil, control);
        assert!(rejected.1.is_none());
        let (output, abi) = lower::lower_request(&parts, false, Some(lower::PAIR_ABI)).unwrap();
        let expected = match std::env::var("JAXE_TEST_PROFILE").unwrap().as_str() {
            "generic" => count != 1,
            "amd" => true,
            "rdna2" => false,
            _ => panic!(),
        };
        assert_eq!(abi.is_some(), expected);
        assert_eq!(output.dxil == control, abi.is_none());
        (output.dxil,abi)"""
    text = target.read_text()
    require(text.count(old) == 1, 'fixture changed')
    target.write_text(text.replace(old, new))
    code = root/'bitcode.rs'
    text = code.read_text()
    old = 'let begin = self.m.blocks[0].body.len();'
    require(text.count(old) == 1, 'proof location changed')
    code.write_text(text.replace(old, 'self.m.check_rejections(self.t.i32);\n        '+old)
                    + '\n' + (HERE/'negative.rs').read_text())

ABI = b'BUNT_PIXEL_METADATA_V1 t1 space8 R32G32_UINT 2097152 stride shift\n'


def dump(path):
    v = sp.run(['dxv', path], capture_output=True, check=True)
    require(b'Validation succeeded' in v.stdout + v.stderr, path)
    dx = sp.check_output(['dxc', '-dumpbin', path], text=True)
    body = dx.split('define void @main() {\n', 1)[1].split('\n}', 1)[0].splitlines()
    return dx, [x.strip() if x.startswith('; <label>:') else x.split(';')[0].strip()
                for x in body if x.strip()]


def canonical(lines, paired):
    """Expand SSA into expressions at each output. Abstract only the two metadata reads."""
    values, effects, fields = {'%0': 'entry'}, [], []
    labels = [re.match(r'; <label>:(\d+)', x)[1] for x in lines if x.startswith('; <label>:')]
    values.update({f'%{n}': f'block{i}' for i, n in enumerate(labels)})
    for line in lines:
        if line.startswith('; <label>:'):
            effects.append(values['%' + re.match(r'; <label>:(\d+)', line)[1]])
            continue
        if ' = ' not in line:
            effects.append(re.sub(r'%\d+', lambda m: values[m[0]], line))
            continue
        name, expr = line.split(' = ', 1)
        expanded = re.sub(r'%\d+', lambda m: '('+values[m[0]]+')', expr)
        if paired and expr.startswith('extractvalue %dx.types.ResRet.i32 '):
            component = int(expr[-1])
            require('i32 10, i32 517' in expanded, expr)
            require('i32 1, i32 1, i32 8, i8 0' in expanded, expr)
            slot = re.search(r'dx.op.bufferLoad.i32\(i32 68, %dx.types.Handle %\d+, i32 (%\d+), i32 undef\)', values['load'])[1]
            fields.append(component)
            expanded = f'META{component}({values[slot]})'
        elif not paired and expr.startswith('bitcast float ') and 'dx.op.rawBufferLoad.f32' in expanded:
            component = next(i for i, t in enumerate([255, 253]) if f'i32 {t}, i32 {t}, i32 1, i8 0' in expanded)
            require('i32 undef, i8 1, i32 4' in expanded, expr)
            slot = re.search(r'shl i32 \((.*)\), 2\), i32 undef, i8 1, i32 4', expanded)[1]
            fields.append(component)
            expanded = f'META{component}({slot})'
        if '@dx.op.bufferLoad.i32(' in expr:
            values['load'] = expr
        values[name] = expanded
    require(sorted(fields) == [0, 1], fields)
    return effects


def check(out, profile):
    rows = []
    for file in sorted(EXPECTED):
        src, dst = out/'control'/file, out/'paired'/file
        a, lhs = dump(src)
        b, rhs = dump(dst)
        accepted = profile == 'amd' or (profile == 'generic' and not file.endswith('-1.dxil'))
        abi = dst.with_suffix('.abi')
        require(abi.exists() == accepted, file)
        require((src.read_bytes() != dst.read_bytes()) == accepted, file)
        require('t1,space8' not in a, file)
        if accepted:
            require(abi.read_bytes() == ABI, file)
            require(re.search(r'texture\s+u32\s+buf\s+T\d+\s+t1,space8\s+1', b), file)
            require(a.count(' ; RawBufferLoad(') == 3 and b.count(' ; RawBufferLoad(') == 1, file)
            require(b.count(' ; BufferLoad(') == 1 and 'TypedBuffer<2xU32>' in b, file)
            require(canonical(lhs, False) == canonical(rhs, True), file)
        if profile != 'generic':
            for body in (lhs, rhs):
                require(sum(x.startswith('br i1 ') for x in body) == 1, file)
                require(sum(' = phi float ' in x for x in body) == 1, file)
                require(sum(' = icmp ne i32 ' in x for x in body) == 2, file)
                require(any(' = icmp ne i32 ' in x and x.endswith(', 1073741823') for x in body), file)
                require(any('@dx.op.waveReadLaneFirst.i32(' in x for x in body) == (profile == 'rdna2'), file)
        def ops(lines):
            return sum(not x.startswith(';') for x in lines)
        rows.append((file, int(accepted), ops(lhs), ops(rhs), hashlib.sha256(dst.read_bytes()).hexdigest()))
    with (out/'results.csv').open('w') as f:
        writer = csv.writer(f, lineterminator='\n')
        writer.writerow(['file', 'admitted', 'control_ops', 'request_ops', 'request_sha256'])
        writer.writerows(rows)
    (out/'paired'/'SHA256SUMS').write_text(''.join(f'{r[-1]}  {r[0]}\n' for r in rows))
    print(profile, 'validated 16 pairs, admitted', sum(row[1] for row in rows))


if __name__ == '__main__':
    source = Path(sys.argv[1]).resolve()
    out = Path(sys.argv[2]).resolve()
    require(not out.exists(), 'need a fresh scratch directory')
    prepare(source, out/'build')
    profiles = {'generic': out, 'amd': out/'amd', 'rdna2': out/'rdna2'}
    for profile, destination in profiles.items():
        emit(out/'build', destination/'control', profile)
    patch(out/'build')
    for profile, destination in profiles.items():
        emit(out/'build', destination/'paired', profile)
        check(destination, profile)
    if '--suite' in sys.argv[3:]:
        # Remove scratch-only fixture and mutation hooks before checking keyed translator sources.
        build = out/'build'
        src = build/'crates/jaxe-shader/src/emit'
        (src/'wave_guest.rs').rename(out/'wave_guest.rs')
        shutil.copyfile(source/'crates/jaxe-shader/src/emit/mod.rs', src/'mod.rs')
        shutil.copyfile(source/'crates/jaxe-shader/src/emit/bitcode.rs', src/'bitcode.rs')
        sp.run(['git', 'apply', '--include=crates/jaxe-shader/src/emit/bitcode.rs', HERE/'native.patch'],
               cwd=build, check=True)
        shutil.copytree(source/'shaders/replace', build/'shaders/replace')
        env = {k: v for k, v in os.environ.items() if not k.startswith('JAXE_')}
        env.pop('CARGO_ENCODED_RUSTFLAGS', None)
        env.update(RUSTFLAGS=f'-Clink-arg={build}/linux.o', CARGO_BUILD_JOBS='2',
                   CARGO_TARGET_DIR=str(build/'target'), CARGO_PROFILE_TEST_DEBUG='0', CARGO_INCREMENTAL='0')
        sp.run(['cargo', 'test', '--config', 'profile.dev.package."*".opt-level=0', '--offline',
                '-p', 'jaxe-shader', '--lib'], env=env, cwd=build, check=True)
