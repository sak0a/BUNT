"""Join a replay-owned prefix to the real #67 adapter and private scene builder."""
import argparse
import hashlib
from pathlib import Path
import re
import runpy
import shutil
import subprocess as sp
import tempfile

HERE = Path(__file__).resolve().parent


def checked(code, name):
    hits = re.findall(code, name, re.M)
    if len(hits)!=1:
        raise ValueError(f'not a unique match for {code!r}')
    return hits[0]


def verify_binding(path):
    # prepare() pins the whole reviewed shader + ABI. Independently trace
    # the only dynamic descriptor and typed load to the same frozen b0 word.
    dump = sp.check_output(['dxc','-dumpbin',path],text=True)
    body = dump.split('define void @main() {')[1].split('\n}')[0]
    row = checked(r'^  (%\d+) = call %dx.types.CBufRet.i32 @dx.op.cbufferLoadLegacy.i32\(i32 59, %dx.types.Handle %\d+, i32 0\)',body)
    word = checked(r'^  (%\d+) = extractvalue %dx.types.CBufRet.i32 '+row+r', 1$',body)
    slot = checked(r'^  (%\d+) = and i32 '+word+', 1023$',body)
    # Neither legacy root buffer has a handle in this exact shader.
    static = re.findall(r'@dx.op.createHandleFromBinding\(i32 217, %dx.types.ResBind \{ (.*?)\)',body)
    if static != ['i32 0, i32 0, i32 0, i8 2 }, i32 0, i1 false',
                  'i32 1, i32 1, i32 8, i8 0 }, i32 1, i1 false']:
        raise ValueError('legacy access or unknown static binding')
    if (len(re.findall(r'^define ',dump,re.M))!=1
            or body.count('@dx.op.createHandle')!=3
            or body.count('@dx.op.annotateHandle(')!=3
            or body.count('@dx.op.createHandleFromHeap(')!=1 or body.count('@dx.op.bufferLoad.i32(')!=1
            or body.count('@dx.op.rawBufferLoad.')!=1
            or checked(r'createHandleFromHeap\(i32 218, i32 (%\d+), i1 false, i1 false\)',body)!=slot
            or checked(r'@dx.op.bufferLoad.i32\(i32 68, %dx.types.Handle %\d+, i32 (%\d+), i32 undef\)',body)!=slot):
        raise ValueError('projected shader slot not proved')


def run(repo, attempted, out, compact=False):
    lease = HERE.parent/'lease'
    runpy.run_path(str(lease/'check.py'))['prepare'](repo,attempted,out)
    verify_binding(out/'admitted.dxil')
    sp.run(['git','apply','--whitespace=error',HERE/'memo.patch'],cwd=out,check=True)
    shutil.copyfile(HERE/'memo.rs',out/'memo.rs')
    with (out/'owner.rs').open('a') as f:
        f.write('\ninclude!("memo.rs");\n')
    host = (repo/'crates/jaxe-gpu/src/descriptor/host.rs').read_text()
    if hashlib.sha256(host.encode()).hexdigest() != '7e41724ce4206ca506fee7ce614f55c5f661701e7808e8e8e2484ed370999b4a':
        raise ValueError('recheck raw window on this baseline')
    start = host.index('fn raw_window(')
    with (out/'adapter.rs').open('a') as f:
        f.write('\n'+host[start:host.index('\n}',start)+2]+'\nmod capture;\nmod source;\n')
    shutil.copyfile(HERE.parent/'writers/capture.rs',out/'capture.rs')
    shutil.copyfile(HERE/'source.rs',out/'source.rs')
    shutil.copyfile(HERE/'tests.rs',out/'tests.rs')
    shutil.copyfile(HERE/'audit.rs',out/'audit.rs')
    with (out/'tests.rs').open('a') as f:
        f.write('\ninclude!("audit.rs");\n')
    with (out/'source.rs').open('a') as f:
        f.write('\n#[cfg(test)]\n#[path = "tests.rs"]\nmod tests;\n')
    if compact:
        sp.run(['git','apply','--whitespace=error',HERE/'compact.patch'],cwd=out,check=True)
    cfg = ['--cfg', 'compact_arena'] if compact else []
    sp.run(['rustc','--edition=2024','--test','-O',*cfg,'adapter.rs','-o','tests'],cwd=out,check=True)
    sp.run(['./tests','--show-output'],cwd=out,check=True,timeout=90)
    audit = (out/'audit.out').read_bytes()
    if (len(audit.splitlines()) != 2048 or hashlib.sha256(audit).hexdigest() !=
            '6dd351e7dc475c2a4f03c36c636b6a4ac58f31efaa0dd013f557b43e0dcda8d6'):
        raise ValueError('word, view bounds or metadata differs from the reference')
    print('PASS 2048 full/projected fetches and 4096 invalid indices')
    sp.run(['cargo','check','--offline','--target','x86_64-pc-windows-msvc'],cwd=out,check=True)
    print('Bridge and private owner type-checked. No native submission.')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('checkout', type=Path)
    parser.add_argument('prefix', type=Path)
    parser.add_argument('--compact', action='store_true')
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix='prefix-bridge-') as work:
        run(args.checkout.resolve(), args.prefix.resolve(), Path(work), args.compact)
