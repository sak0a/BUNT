"""Build stock and grouped vertex export experiments outside a #64 checkout."""
from pathlib import Path
import importlib.util
import shutil
import subprocess as sp
import sys

HERE = Path(__file__).resolve().parent
CASES = ('full', 'depth', 'position', 'prefix', 'both', 'declared', 'bad', 'reused',
         'rows4', 'rows6', 'rows8', 'split')
PROFILES = (16712191, 16716287, 0, None)


def generate(root, out):
    src = root / 'reports/wave64/run.py'
    module = importlib.util.spec_from_file_location('guest', src)
    run = importlib.util.module_from_spec(module)
    module.loader.exec_module(run)
    run.EXPECTED = {f'w{w}-{kind}-{n}.dxil' for w in [64, 32] for n in [32, 64, 128] for kind in CASES}
    out.mkdir(mode=0o700, parents=True)
    for k in range(4):
        blob = out / f'ps{k}.dxil'
        sp.run(['dxc','-T','ps_6_6','-E','main',f'-DK={k}',HERE/'consumer.hlsl','-Fo',blob],check=True)
        sp.run(['dxv',blob],check=True)
    for arm in ('control','group'):
        build = out / (arm + '-build')
        run.prepare(root, build)
        if arm == 'group':
            sp.run(['git', 'apply', HERE/'group.patch'],check=True,cwd=build)
        d = build/'crates/jaxe-shader/src/emit'
        shutil.copyfile(HERE/'fixture.rs', d/'wave_guest.rs')
        shutil.copyfile(HERE/'pair.rs', d/'pair.rs')
        with (d/'mod.rs').open('a') as f:
            f.write('\n#[cfg(test)]\nmod pair;\n')
        for mode in ('fixed','exact'):
            for mask in PROFILES:
                run.emit(build,out/f'{arm}-{mode}-{mask}',mode,mask,overrides={'JAXE_TEST_WAVE_BFE':'4'})


if __name__ == '__main__':
    generate(*(Path(x).resolve() for x in sys.argv[1:]))
