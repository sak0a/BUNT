"""Reproduce the two offline visibility experiments with CPU Vulkan."""
import os
from pathlib import Path
import subprocess as sp
import sys

import compile_scene
import oracle
import test_oracle

HERE = Path(__file__).resolve().parent


def main():
    out = Path(sys.argv[1]).resolve()
    if out.is_relative_to(HERE.parents[2]):
        raise ValueError('choose a fresh external directory')
    out.mkdir()
    os.environ['TMPDIR'] = str(out)
    compile_scene.build(out)
    for name in ('test_order', 'replay'):
        libs = ['-l:libvulkan.so.1'] if name == 'replay' else []
        sp.run(['g++', '-std=c++17', '-Wall', '-Wextra', '-Werror', '-O2',
                HERE / (name + '.cpp'), *libs, '-o', out / name], check=True)
    sp.run(['./test_order'], cwd=out, check=True)
    with (out / 'run.log').open('w') as log, (out / 'validation.log').open('w') as err:
        sp.run(['./replay'], cwd=out, check=True, stdout=log, stderr=err, timeout=180)
    if (out / 'validation.log').stat().st_size:
        raise ValueError('check validation.log before interpreting output')
    oracle.check(out)
    test_oracle.check(out)


if __name__ == '__main__':
    main()
