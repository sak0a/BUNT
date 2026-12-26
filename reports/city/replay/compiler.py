"""Optional compilation only. Run after run.py. No driver execution timings."""
import json
import os
from pathlib import Path
import re
import subprocess as sp
import sys


def parse(log, stage):
    a = '\n' + stage + '\ndisasm:\n'
    b = '\n' + stage + ':\n*** SHADER STATS ***\n'
    if log.count(a) != 1 or log.count(b) != 1:
        raise ValueError('missing or ambiguous stage')
    code = log.split(a)[1].split('\n\n')[0]
    table = log.split(b)[1].split('***')[0]
    stats = {k:int(v) for k,v in re.findall(r'^(.+?): (\d+)$', table, re.M)}
    words = re.findall(r'; ([0-9a-f]{8}(?: [0-9a-f]{8})*)\s*$', code, re.M)
    if len(' '.join(words).split()) * 4 != stats['Code size'] or not words:
        raise ValueError('incomplete assembly')
    return {k:stats[k] for k in ('Instructions','Code size','VGPRs','Spilled VGPRs',
                                 'Spilled SGPRs','Scratch size','Branches','VMEM')}


def main(out, manifest):
    result = {}
    for family in ('navi21', 'navi31', 'gfx1201'):
        env = dict(os.environ, VK_DRIVER_FILES=str(manifest), VK_ICD_FILENAMES=str(manifest),
                   RADV_FORCE_FAMILY=family, RADV_DEBUG='shaders,shaderstats',
                   MESA_SHADER_CACHE_DISABLE='true')
        for key in ('VK_ADD_DRIVER_FILES', 'VK_INSTANCE_LAYERS'):
            env.pop(key, None)
        result[family] = {}
        for shader in ('reference', 'visibility', 'resolve'):
            proc = sp.run(['./replay', '--compile-only', shader], cwd=out, env=env,
                          capture_output=True, text=True, check=True)
            if f'Null hardware (RADV {family.upper()})' not in proc.stdout:
                raise ValueError('wrong device')
            (out / f'{family}-{shader}.log').write_text(proc.stderr)
            mesh = parse(proc.stderr, 'Mesh Shader as NGG')
            ps = parse(proc.stderr, 'Pixel Shader')
            result[family][shader] = {'mesh':mesh, 'pixel':ps}
            print(family, shader, 'mesh', mesh['Instructions'], 'pixel', ps)
    (out / 'compiler.json').write_text(json.dumps(result, indent=2) + '\n')


if __name__ == '__main__':
    main(Path(sys.argv[1]).resolve(strict=True), Path(sys.argv[2]).resolve(strict=True))
