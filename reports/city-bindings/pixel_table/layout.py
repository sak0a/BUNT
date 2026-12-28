"""Private, aggregate-only screen of a directory of final pixel programs."""
from collections import Counter
import json
from pathlib import Path
import re
import subprocess as sp
import sys


def classify(text):
    if not re.search(r'^;\s*Pixel Shader\s*$', text, re.M):
        raise ValueError('non-pixel program')
    if text.count('; Resource Bindings:') != 1:
        raise ValueError('missing or ambiguous bindings')
    # Unused declarations can survive optimization.
    section = text.split('; Resource Bindings:')[1].split('target datalayout')[0]
    slots = set(map(int, re.findall(r'\bt(\d+),space1\s+1\s*$', section, re.M)))
    raw = set(map(int, re.findall(
        r'\btexture\s+byte\s+r/o\s+T\d+\s+t(\d+),space1\s+1\s*$', section, re.M)))
    if not (slots & {252, 253, 255}) <= raw:
        return 'unexpected_type'
    seen = raw & {252, 253, 255}
    if not seen:
        return 'other'
    name = '+'.join(str(n) for n in sorted(seen))
    return name + ('+other' if slots - seen else '')


def inventory(folder):
    counts = Counter()
    for path in folder.glob('*.dxil'):
        if not path.is_file() or path.is_symlink():
            raise ValueError('bad input')
        p = sp.run(['dxc', '-dumpbin', path.resolve()], capture_output=True, check=True)
        counts[classify(p.stdout.decode('utf-8').replace('\r', ''))] += 1
    if not counts:
        raise ValueError('empty inventory')
    return dict(pixel_files=sum(counts.values()), declared_raw_space1=counts,
                admitted_shaders=None, eligible_draws=None, saved_ms=None)


if __name__ == '__main__':
    try:
        if len(sys.argv) != 2:
            raise ValueError()
        result = inventory(Path(sys.argv[1]))
    except (OSError, ValueError, sp.SubprocessError):
        sys.exit('Supply one readable folder of final pixel DXIL files. No census produced.')
    print(json.dumps(result, sort_keys=True))
