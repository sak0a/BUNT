"""Audit compiler pairs, draw controls and input splits. No GPU execution."""
from collections import Counter, defaultdict
from pathlib import Path
import csv
import re
import sys

def need(ok, what):
    if not ok:
        raise ValueError(what)


def check(folder, profile):
    groups = defaultdict(dict)
    guarded = profile=='amd'
    with (folder/f'{profile}.csv').open(newline='') as stream:
        for row in csv.DictReader(stream):
            key = tuple(row[k] for k in ('stage','case','storage','chip','wave'))
            arm = int(row['arm'])
            need(arm not in groups[key] and re.fullmatch('[a-f0-9]{64}',row['isa_sha256']), key)
            groups[key][arm] = row
    deltas = defaultdict(list)
    pixel_ids = (0,1,2,3) if guarded else (0,2,3)
    for stage in ('ms','ps'):
        cases = ['branch','chain'] if stage=='ms' else [f'{m}-{i}' for m in ['plain','masked'] for i in pixel_ids]
        for storage in ('ssbo','texel'):
            for chip in ('navi21','navi31','gfx1201'):
                for wave in (('32','64') if stage=='ms' else ('auto',)):
                    for case in cases:
                        key = (stage,case,storage,chip,wave)
                        pair = groups.pop(key)
                        need(set(pair)=={0,1},key)
                        a,b = pair[0],pair[1]
                        for item in ('SGPRs','VGPRs','Scratch size','LDS size'):
                            need(a[item]==b[item],(key,item))
                        deltas[stage,storage,chip].append(int(b['Instructions'])-int(a['Instructions']))
    need(not groups, groups)
    for (stage,storage,chip), values in sorted(deltas.items()):
        print(profile,stage,storage,chip,len(values), min(values),max(values),
              sum(i<0 for i in values),values.count(0),sum(i>0 for i in values))
    lines = (folder/('amd.log' if guarded else 'results.log')).read_text().splitlines()
    need(len(lines)==len(pixel_ids)*4, 'incomplete raster')
    need(Counter(line.split()[0] for line in lines[::2])==Counter('w64-'+case for case in cases), 'raster cases')
    for line in lines[1::2]:
        need(line=='96 pairs (1572864 pixels), 0 errors, 1 changed channel-swap controls',line)


if __name__ == '__main__':
    print('profile stage storage chip pairs min_delta max_delta smaller equal larger')
    for profile in ('generic','amd'):
        check(Path(sys.argv[1]) if len(sys.argv)>1 else Path(__file__).parent,profile)
