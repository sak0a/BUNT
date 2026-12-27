"""Check patch applicability and evidence, optionally against fresh emissions."""
import csv
import hashlib
from pathlib import Path
import shutil
import subprocess as sp
import sys
import tempfile

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent


def require(ok, message):
    if not ok:
        raise ValueError(message)


def validate(shader, host):
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        for folder in ('crates/jaxe-shader','crates/jaxe-gpu'):
            shutil.copytree(REPO/folder, tmp/folder)
        for patch in (shader,host):
            sp.run(['git','apply','--whitespace=error',HERE/patch], cwd=tmp, check=True)


def records(path):
    with path.open(newline='') as stream:
        return list(csv.DictReader(stream))


def verify(outputs):
    validate('mesh/shader.patch','mesh_host/host.patch')
    validate('pixel_emit/native.patch','prefix_emit/prefix.patch')
    with tempfile.TemporaryDirectory() as tmp:
        local = Path(tmp)/'host'
        shutil.copytree(HERE/'pixel_host',local)
        sp.run(['git','apply','--whitespace=error',HERE/'prefix_host/prefix.patch'],cwd=local,check=True)
        for file in ('adapter.rs','d3d12.rs','exercise.rs'):
            require('health(' in (local/file).read_text(), 'missing stop on device loss')
    stats = sp.check_output([sys.executable,'-B',HERE/'drivers/summary.py'],text=True)
    require(stats == (HERE/'drivers/stats.txt').read_text(), 'compiler summary')
    if outputs:
        mesh, pixel, prefix = outputs
        require((mesh/'results.csv').read_bytes()==(HERE/'mesh/results.csv').read_bytes(), 'mesh outputs')
        for row in records(mesh/'results.csv'):
            dxil = mesh/(row['profile']+'-on')/row['name']
            require(hashlib.sha256(dxil.read_bytes()).hexdigest()==row['sha256'],dxil)
    for profile, expected in [('',(12,4)), ('amd',(16,8)), ('rdna2',(0,0))]:
        tables = []
        for i, folder in enumerate(['pixel_emit','prefix_emit']):
            file = HERE/folder/((profile+'-' if profile else '')+'results.csv')
            rows = records(file)
            require(len(rows) == len({row['file'] for row in rows}) == 16,file)
            selected = {row['file']:row['request_sha256'] for row in rows if row['admitted']=='1'}
            require(len(selected)==expected[i],file)
            for row in rows:
                require(int(row['control_ops'])-int(row['request_ops'])==6*int(row['admitted']),row['file'])
                if outputs:
                    root = outputs[i+1]/profile
                    name = row['file']
                    dxil = root/'paired'/name
                    require(hashlib.sha256(dxil.read_bytes()).hexdigest()==row['request_sha256'],dxil)
                    require(dxil.with_suffix('.abi').exists() == (name in selected),name)
                    require((dxil.read_bytes() != (root/'control'/name).read_bytes()) == (name in selected),name)
                    require((root/'control'/name).read_bytes()==(outputs[1]/profile/'control'/name).read_bytes(),name)
            tables.append(selected)
        require(tables[1].items() <= tables[0].items(), 'prefix shader changed')
    print('Patch pairs, stop guards, compiler and raster summaries, admission counts and byte identity passed.')


if __name__ == '__main__':
    if len(sys.argv) not in [1,4]:
        raise SystemExit('verify.py [MESH_OUTPUT PIXEL_OUTPUT PREFIX_OUTPUT]')
    verify([Path(p).resolve() for p in sys.argv[1:]])
