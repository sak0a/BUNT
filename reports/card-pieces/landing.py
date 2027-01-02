"""Inject emulated compare outputs at the production in-flight landing boundary."""
import hashlib
from pathlib import Path
import subprocess as sp
import tempfile
import sys

KIT = Path(__file__).resolve().parent
SRC = Path('crates/jaxe-gpu/src')


def item(text, token):
    i = text.index(token)
    return text[i:text.index('\n}', i) + 2] + '\n'


def check(repo, out):
    dst = out / SRC
    dst.mkdir(parents=True)
    for name,digest in [
        ('host.rs','766b0e63099b7ff73c54b06a86751f142dea6b3ac02cab85c4b450d80c696fff'),
        ('shadow.rs','5c0d12478931a0c6830ac5ea88a267c7c93b9d1f20d870f8821326dfa8942f3b'),
    ]:
        data = (repo/SRC/name).read_bytes().replace(b'\r\n',b'\n')
        if hashlib.sha256(data).hexdigest()!=digest:
            raise ValueError(f'wrong source {name}')
        (dst/name).write_bytes(data)
    sp.run(['git','apply','--whitespace=error',KIT/'one-piece.patch'],cwd=out,check=True,timeout=60)
    host = (dst/'host.rs').read_text()
    shadow = (dst/'shadow.rs').read_text()
    body = [item(shadow,'#[derive(Clone, Copy, Debug, PartialEq, Eq)]\npub(crate) struct CardSpan')]
    body.extend(item(shadow,'fn '+x+'(') for x in ('piece_at','pieces_of','card_span_of','card_piece_of'))
    body += [item(host,'struct CardRange {')]
    body.extend(item(host,'fn '+x+'(') for x in ('share_card_pieces','flagged_pieces','inflight_gets_slot','inflight_raise','inflight_tickets_landed','inflight_piece_from'))
    text = ''.join(body).replace('crate::shadow::CardSpan','CardSpan')
    i = host.index('    fn relay_card_inflight(')
    relay = host[i:host.index('\n    }',i)+6].replace('let _zone = jaxe_tracy::zone!("relay: card copies fetched in flight");','')
    code = (KIT/'landing.rs').read_text().replace('// REPLACE_RELAY',relay).replace('// REPLACE_OUTSIDE',item(shadow,'pub(crate) fn outside('))
    (out/'land.rs').write_text(text+code)
    sp.run(['rustc','--edition=2024','-O','-Dwarnings','-C','overflow-checks=yes','land.rs','-o','land'],cwd=out,check=True,timeout=60)
    sp.run([out/'land'],cwd=out,check=True,timeout=60)


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as work:
        check(Path(sys.argv[1]).resolve(), Path(work))
