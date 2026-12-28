"""Check the read-only estimator against the separately applied compacting schedule."""
import hashlib
from pathlib import Path
import subprocess as sp
import sys
import tempfile

HERE = Path(__file__).resolve().parent
SRC = Path('crates/jaxe-gpu/src')
PIN = {
    'host.rs': '766b0e63099b7ff73c54b06a86751f142dea6b3ac02cab85c4b450d80c696fff',
    'shadow.rs': '5c0d12478931a0c6830ac5ea88a267c7c93b9d1f20d870f8821326dfa8942f3b',
}


def extract(source, token):
    i = source.index(token)
    return source[i:source.index('\n}', i) + 2] + '\n'


def run(repo, proposal, root):
    def apply(arm, patch):
        work = root / arm
        (work / SRC).mkdir(parents=True)
        for name, digest in PIN.items():
            data = (repo / SRC / name).read_bytes().replace(b'\r\n', b'\n')
            if hashlib.sha256(data).hexdigest() != digest:
                raise ValueError(f'Unreviewed source {name}')
            (work / SRC / name).write_bytes(data)
        sp.run(['git', 'apply', '--whitespace=error', patch], cwd=work, check=True)
        return (work / SRC / 'host.rs').read_text()

    observed = apply('screen', HERE / 'screen.patch')
    other = apply('candidate', proposal / 'one-piece.patch')
    for line, indent in [('mod card_screen;\n', 0), ('card_screen::missing();', 12),
                         ('card_screen::observe(&plan.ranges, plan.inflight);', 8),
                         ('card_screen::line(frames);', 8)]:
        pad = ' ' * indent
        block = pad + '#[cfg(feature = "bench")]\n' + pad + line + '\n'
        if observed.count(block) != 1:
            raise ValueError(line)
        observed = observed.replace(block, '')
    if observed != (repo / SRC / 'host.rs').read_text():
        raise ValueError('Unexpected host change')
    screen = (root / 'screen' / SRC / 'host/card_screen.rs').read_text()
    shadow = (root / 'screen' / SRC / 'shadow.rs').read_text()
    code = extract(shadow, 'pub(crate) struct CardSpan')
    code += extract(other, 'struct CardRange {') + extract(other, 'fn share_card_pieces(')
    code = code.replace('crate::shadow::CardSpan', 'CardSpan').replace('crate::shadow::Shadow', 'usize')
    # Only the tracing sink is replaced. Both modules read the same initial input.
    sink = 'tracing::info!(frames, skipped, dropped, no_work, ?sample, "card piece screen");'
    if screen.count(sink) != 1 or '.groups' in screen:
        raise ValueError('Observer changed')
    screen = screen.replace(sink, 'let _ = (frames, skipped, dropped, no_work, sample);')
    code += 'mod card_screen {\n' + screen + (HERE / 'test.rs').read_text()
    code += '\n}\nfn main(){card_screen::run_tests()}\n'
    (root / 'test.rs').write_text('#![allow(dead_code)]\n' + code)
    sp.run(['rustc', '--edition=2024', '-O', '-C', 'overflow-checks=yes',
            'test.rs', '-o', 'proof'], cwd=root, check=True, timeout=60)
    sp.run([root / 'proof'], cwd=root, check=True, timeout=60)


if __name__ == '__main__':
    with tempfile.TemporaryDirectory(prefix='card-screen-') as tmp:
        run(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), Path(tmp))
