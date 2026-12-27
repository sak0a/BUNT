"""Run in Linux scratch with Python 3.10+ and rustc. No device or title files."""
from pathlib import Path
import argparse
import os
import re
import subprocess as sp
import tempfile

HERE = Path(__file__).resolve().parent


def between(text, a, b):
    start = text.index(a)
    return text[start:text.index(b, start)]


def generate(src):
    n = (src / 'list/noted.rs').read_text()
    m = (src / 'list/noted/mesh_pair.rs').read_text()
    l = (src / 'list.rs').read_text()
    o = (src / 'object.rs').read_text()
    flags = (src / 'perf_flags.rs').read_text()
    pairs = m[m.index('use super::*;'):m.index('#[cfg(test)]')]
    methods = between(n, 'const NOTED:', '#[cfg(test)]')
    selected = {'draw_indexed', 'dispatch_mesh', 'topology', 'indirect', 'scissors'}
    placeholders = sorted(set(re.findall(r'\(\d+, (\w+) as \*const \(\)\)', methods)) - selected)
    args = between(n, 'plain! {', '\n}')
    plain = [s for s in args.splitlines() if s.strip().split(' ')[0] in selected]
    if len(plain) != 4:
        raise ValueError('review changed methods')
    chunks = {
        'OBJECT': between(o, '#[repr(C)]\npub struct Object', 'pub(crate) extern "system" fn add_ref'),
        'TRIAL': between(flags, 'pub(crate) fn trial(', '#[inline]'),
        'SLOT': between(l, 'const fn newer_slot(', '\n}').rstrip()+'\n}',
        'HOOK': between(l, 'pub(crate) fn with_recording', '/// The host side of a submitted'),
        'CHUNK': between(n, 'const CHUNK:', '\n'),
        'STREAM': between(n, '#[derive(Default)]\npub(super) struct Stream', '/// The report line'),
        'RECORDER': between(n, 'trait Word:', 'plain! {'),
        'PLAIN': 'plain! {\n'+'\n'.join(plain)+'\n}',
        'ARRAY': between(n, 'unsafe fn items_at', 'array! {')+'array! {\n'
                 +next(s for s in n.splitlines() if 'scissors = state::scissors' in s)+'\n}',
        'PAIR': pairs,
        'UNUSED': '\n'.join(f'fn {name}() {{ unreachable!() }}' for name in placeholders),
        'TABLE': methods,
    }
    text = (HERE / 'check.rs.in').read_text()
    for key, fragment in chunks.items():
        marker = '// '+key+' HERE'
        if text.count(marker) != 1:
            raise ValueError(key)
        text = text.replace(marker, fragment)
    return text


def run(rust, base, negative=False):
    source, exe = base / 'check.rs', base / 'check'
    source.write_text(rust)
    sp.run(['rustc', '--edition=2024', '-O', str(source), '-o', str(exe)], check=True)
    env = {k:v for k,v in os.environ.items() if not k.startswith('JAXE_')}
    total = 0
    for setting in (['1'] if negative else [None, '0', 'true', '1', ' 1 ']):
        if setting is not None:
            env['JAXE_COMPACT_INDEXED'] = setting
        for mode in ('off', 'observe', 'execute'):
            expected = 'compact' if setting in ('1', ' 1 ') else 'plain'
            p = sp.run([str(exe), expected, mode], env=env, text=True, capture_output=True)
            if p.returncode:
                if negative and 'panicked at' in p.stderr:
                    return
                raise RuntimeError(f'{setting!r} {mode} failed {p.stderr[:1000]}')
            total += 1
            print(f'flag={setting!r}', mode, p.stdout.strip())
    if negative:
        raise ValueError('missed mutation')
    print(f'{total} fresh processes passed')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('checkout', type=Path)
    parser.add_argument('--mutations', action='store_true')
    args = parser.parse_args()
    rust = generate(args.checkout / 'crates/jaxe-gpu/src')
    with tempfile.TemporaryDirectory() as dest:
        base = Path(dest)
        run(rust, base)
        if args.mutations:
            for a,b in [
                ('s.saved_words.get() + 2', 's.saved_words.get() + 1'),
                ('s.saved_words.set(0);', ''),
                ('if full(s, unsafe { (*s.open.get()).len() })', 'if unsafe { (*s.open.get()).len() } >= CHUNK'),
                ('.chain(noted::COMPACT.iter().flatten())', ''),
                ('(offsets >> 32) as i32', '((offsets >> 32) as i32).max(0)'),
            ]:
                if rust.count(a) != 1:
                    raise ValueError(f'stale mutation {a}')
                run(rust.replace(a, b), base, negative=True)
                print(f'rejected mutation of {a}')


if __name__ == '__main__':
    main()
