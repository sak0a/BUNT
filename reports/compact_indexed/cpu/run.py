"""Build the portable #741 packet experiment from pinned stock and port sources."""
import argparse
import hashlib
import os
from pathlib import Path
import platform
import subprocess as sp
import sys
import time

HERE = Path(__file__).resolve().parent
BASE = '703aff4925589195a9a1145e29b9709be2002028'
NOTED = 'crates/jaxe-gpu/src/list/noted.rs'
PINS = {
    'stock': 'bd2fc5d4a9a029d987c7281f522cff41c58d24ec562348efbf5edf61c6d6ce48',
    'port': '55f9ff0bd5ac3f74a4c406bbe9c8581583ae9176d348ac4f48c48872a9d1f03a',
}


def require(ok, msg):
    if not ok:
        raise ValueError(msg)


def extract(raw, name, template):
    text = raw.decode().replace('\r\n', '\n')
    require(hashlib.sha256(text.encode()).hexdigest() == PINS[name], 'review source changes in ' + name)

    def cut(start, stop):
        i = text.index(start)
        return text[i:text.index(stop, i)]

    source = [cut('const CHUNK:', '/// Whether list calls'),
              cut("/// A list's calls", '/// The title submits'),
              cut('trait Word:', '/// Copies ')]
    if name == 'port':
        source.append(cut('fn pack_indexed(', '/// A call with plain arguments'))
    source.append(cut('macro_rules! plain', 'plain! {'))
    hooks = cut('plain! {', '\n}').splitlines()[1:]
    calls = [line for line in hooks if line.strip().split()[0] in
             ('draw_indexed', 'dispatch_mesh', 'dispatch', 'graphics_constant')]
    require(len(calls) == 4, 'wrong recorder hooks')
    source.append('plain! {\n' + '\n'.join(calls) + '\n}')
    source.append('')
    packed = 'packed_draw' if name == 'port' else 'unreachable!()'
    saved = 'assert_eq!(list.noted.saved_words.get(), 0);' if name == 'port' else ''
    body = template.replace('// EXTRACTED ITEMS', '\n'.join(source)).replace(
        '/* PACKED */', packed).replace('// SAVED CHECK', saved)
    return 'mod ' + name + ' {\n' + body + '\n}\n'


def build(repo, out):
    stock = sp.check_output(['git', 'show', BASE + ':' + NOTED], cwd=repo)
    port = (repo / NOTED).read_bytes()
    top, rest = (HERE / 'packet.rs').read_text().split('// MODULE START')
    template, bottom = rest.split('// MODULE END')
    code = top + extract(stock, 'stock', template) + extract(port, 'port', template) + bottom
    path = out / 'experiment.rs'
    path.write_text(code)
    cmd = ['rustc', '--edition=2024', '-O', '-C', 'codegen-units=1', '-C', 'lto=fat',
           'experiment.rs', '-o', 'experiment']
    sp.run(cmd, check=True, cwd=out)
    sp.run(['./experiment', '0', '1', '123'], check=True, cwd=out)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('out', type=Path)
    parser.add_argument('--repo', type=Path, default=Path.cwd())
    parser.add_argument('--cpu', type=int)
    parser.add_argument('--blocks', type=int, default=32)
    parser.add_argument('--repeat', type=int, default=64)
    parser.add_argument('--seed', type=int, default=741703)
    parser.add_argument('--build-only', action='store_true')
    args = parser.parse_args()
    require(sys.platform == 'linux' and platform.machine() == 'x86_64', 'requires Linux x86_64')
    require(args.blocks >= 2 and args.repeat > 0 and args.seed > 0, 'invalid run size or seed')
    if args.repeat == 1 and not args.build_only:
        require(args.blocks >= 34 and args.blocks % 17 == 0,
                'single repeats need at least two complete groups of 17 blocks')
    out = args.out.resolve()
    out.mkdir(mode=0o700)
    build(args.repo, out)
    if args.build_only:
        return
    cpu = args.cpu if args.cpu is not None else max(os.sched_getaffinity(0))
    measure(out, cpu, args.blocks, args.repeat, args.seed)


def measure(out, cpu, blocks, repeat, seed):
    os.sched_setaffinity(0, {cpu})
    require(os.sched_getaffinity(0) == {cpu}, 'could not pin')
    info = Path('/proc/cpuinfo').read_text()
    model = next(s.split(':', 1)[1].strip() for s in info.splitlines() if s.startswith('model name'))
    compiler = sp.check_output(['rustc', '-V'], text=True).strip()
    print(model, compiler, cpu, blocks, repeat, seed, flush=True)
    t = time.monotonic()
    with (out / 'samples.csv').open('x') as raw:
        sp.run(['./experiment', str(blocks), str(repeat), str(seed)], cwd=out, check=True, stdout=raw)
    print(f'{time.monotonic()-t:.2f} seconds', flush=True)
    sp.run([sys.executable, '-B', HERE / 'summarize.py', out / 'samples.csv'], check=True)


if __name__ == '__main__':
    main()
