"""Translate all profiles, compare DXIL and metadata, then bind and replay."""
import csv
import hashlib
import importlib.util
from pathlib import Path
import subprocess as sp
import sys

HERE = Path(__file__).resolve().parent


def module(name, file):
    spec = importlib.util.spec_from_file_location(name, file)
    obj = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(obj)
    return obj


def check(tree, out, resume=False):
    if not __debug__:
        raise ValueError('enable Python assertions')
    kit = module('mesh', HERE/'emit.py')
    old = tree/'reports/city-work/predecode'
    sys.path.insert(0,str(old))
    inspect = module('predecode',old/'verify.py').inspect
    arms = ('base','off','on')
    if not resume:
        out.mkdir(parents=True)
        for arm in arms:
            kit.run(tree,out,arm)
    checked = 0
    results = []
    directories = []
    for profile in kit.PROFILES:
        for arm in arms:
            folder = out/f'{profile}-{arm}'
            directories.append(folder)
            assert (folder/'feature').read_text() == ('on' if arm == 'on' else 'off')
            for wave in (64,32):
                for shape in kit.SHAPES:
                    name = f'w{wave}-{shape}-128.dxil'
                    a,b = out/f'{profile}-base'/name, folder/name
                    sp.run(['dxv',b],check=True,stdout=sp.PIPE)
                    changed = profile in ('fixed','amd') and arm=='on' and wave==64 and shape in ('branch','chain')
                    words = a.with_suffix('.words').read_text()
                    want = words + ('6 0 Other(266) 1\n7 0 Other(267) 1\n' if changed else '')
                    assert 'Other(26' not in words
                    assert b.with_suffix('.words').read_text() == want, b
                    assert (a.read_bytes() != b.read_bytes()) == changed, b
                    if changed:
                        before,edges = inspect(a,0,'control')
                        after,same = inspect(b,6,'late-both')
                        assert edges == same and after == before-(1 if shape=='branch' else 2), b
                        results.append([profile,name,before,after,hashlib.sha256(b.read_bytes()).hexdigest()])
                    checked += 1
    assert len(results) == 4 and checked == 384
    with (out/'results.csv').open('w') as stream:
        writer = csv.writer(stream,lineterminator='\n')
        writer.writerow(['profile','name','before','after','sha256'])
        writer.writerows(results)
    print(f'DXV {checked}, admitted {len(results)}, all other DXIL and metadata identical',flush=True)
    sp.run([sys.executable,'-B',HERE.parent/'mesh_host/replay.py',tree,out/'host',*directories],check=True)


if __name__ == '__main__':
    if len(sys.argv) != 3:
        raise SystemExit('check.py CHECKOUT FRESH_OUTPUT')
    check(*(Path(p).resolve() for p in sys.argv[1:]))
