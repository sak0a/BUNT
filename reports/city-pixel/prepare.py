"""Materialize just the diagnostic in a fresh external tree. Never edit the checkout."""
from hashlib import sha256
from pathlib import Path
import subprocess as sp
import sys
import tempfile
import zipfile

HERE = Path(__file__).resolve().parent
BASE = 'baacf406cd04531b47001e67d7bddc84e809f4d5'
FILES = {
    'crates/jaxe-hle/Cargo.toml': 'a75168c454c5246729587fa55fb9221ee75490b0a604587f3c4562230cf30485',
    'crates/jaxe-hle/src/benchfly.rs': '26172b8942a58bba0b6e04ab51c637c7ad774f2ec783402c25aa712730334b8f',
}


def prepare(repo, out):
    if out.is_relative_to(repo) or out.is_relative_to(HERE):
        raise ValueError('use a fresh directory outside the checkout')
    out.mkdir(parents=True)
    with tempfile.TemporaryFile() as temp:
        sp.run(['git', 'archive', '--format=zip', BASE, 'Cargo.toml', 'Cargo.lock', 'crates',
                'apps', 'shaders', '.cargo', 'locales', 'bindings.ini', '.jaxe-root',
                'release/steam-controller-support', 'reports/heap-ownership/writers'], stdout=temp, check=True, cwd=repo)
        with zipfile.ZipFile(temp) as z:
            z.extractall(out)
    for name, pin in FILES.items():
        data = (out / name).read_bytes().replace(b'\r\n', b'\n')
        if sha256(data).hexdigest() != pin:
            raise ValueError('unexpected route source')
        (out / name).write_bytes(data)
    sp.run([sys.executable, '-B', HERE / 'native/setup.py', out], check=True)
    data = (HERE / 'route.patch').read_bytes().replace(b'\r\n', b'\n')
    sp.run(['git', 'apply', '--whitespace=error', '-'], input=data, check=True, cwd=out)
    if (out / 'crates/jaxe-hle/src/benchfly.rs').read_text().count('jaxe_gpu::city69::route(') != 1:
        raise ValueError('missing route')
    print('Applied route hook. This build is for private diagnostics only.')


if __name__ == '__main__':
    prepare(*(Path(s).resolve() for s in sys.argv[1:]))
