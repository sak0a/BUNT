"""Apply the isolated planner to a scratch copy and compare with byte-accurate landing."""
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


def run(repo, work):
    (work / SRC).mkdir(parents=True)
    for name, digest in PIN.items():
        data = (repo / SRC / name).read_bytes().replace(b'\r\n', b'\n')
        if hashlib.sha256(data).hexdigest() != digest:
            raise ValueError(f'Unreviewed source {name}')
        (work / SRC / name).write_bytes(data)
    sp.run(['git', 'apply', '--whitespace=error', HERE / 'one-piece.patch'], cwd=work, check=True)
    host = (work / SRC / 'host.rs').read_text()
    shadow = (work / SRC / 'shadow.rs').read_text()
    if host.count('filter(|r| r.compared && r.groups != 0)') != 2:
        raise ValueError('Compare and fetch must both use the compacted schedule')
    parts = ['const PIECE:usize=65536;\n', extract(shadow,
             '#[derive(Clone, Copy, Debug, PartialEq, Eq)]\npub(crate) struct CardSpan')]
    parts.extend(extract(shadow, 'fn ' + t + '(')
                 for t in ['pieces_of', 'piece_at', 'card_span_of', 'card_piece_of'])
    parts.extend(extract(host, 'pub(crate) fn ' + t + '(')
                 for t in ['inflight_piece_from', 'inflight_raise'])
    parts.extend([extract(host, 'struct CardRange {'), extract(host, 'fn share_card_pieces(')])
    code = ''.join(parts).replace('crate::shadow::CardSpan', 'CardSpan').replace('crate::shadow::Shadow', 'usize')
    code += (HERE / 'test.rs').read_text()

    def compile_case(src):
        (work / 'proof.rs').write_text(src)
        sp.run(['rustc', '--edition=2024', '-O', '-C', 'overflow-checks=yes',
                'proof.rs', '-o', 'proof'], cwd=work, check=True, timeout=60)

    compile_case(code)
    sp.run([work / 'proof'], cwd=work, check=True, timeout=60)
    for name, old, new in [
        ('mixed owners', '!std::sync::Arc::ptr_eq(&run.shadow, &r.shadow)', 'false'),
        ('overwide gap', 'delta > run.groups', 'delta > run.groups + 1'),
        ('bad offset', 'r.at = at;', 'r.at = at + 1;'),
        ('dispatch alias twice', 'r.groups = 0;', 'r.groups = r.span.pieces;'),
    ]:
        if code.count(old) != 1:
            raise ValueError(f'unexpected input for {name}')
        compile_case(code.replace(old, new))
        result = sp.run([work / 'proof'], cwd=work, capture_output=True, timeout=60)
        if result.returncode == 0 or b'panicked' not in result.stderr:
            raise RuntimeError(f'mutant did not trip an assertion: {name}')
        print(f'PASS rejected {name}')


if __name__ == '__main__':
    with tempfile.TemporaryDirectory(prefix='card-piece-') as tmp:
        run(Path(sys.argv[1]).resolve(), Path(tmp))
