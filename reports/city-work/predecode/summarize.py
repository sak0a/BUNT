"""Compare each shape with the matching declared b0 layout and ordinary control."""
import csv
from collections import defaultdict, Counter
from pathlib import Path
import sys

def summary(p):
    groups=defaultdict(dict)
    out=csv.writer(sys.stdout,lineterminator='\n')
    fields=['Instructions','Code size','scalar_buf','first','VGPRs','SGPRs','LDS size','Scratch size']
    out.writerow(['shape','first_extra','arm','fewer','same','more',*fields])
    with p.open() as f:
        for r in csv.DictReader(f):
            k=(r['shape'],r['driver'],r['family'],r['wave'])
            a=(r['first_extra'],r['arm'])
            assert a not in groups[k]
            groups[k][a]=r
    assert len(groups)==24
    stats=defaultdict(list)
    for k,g in groups.items():
        assert len(g)==15
        plain=g['0','control']
        for (first,mode),r in g.items():
            ref=g[first,'control']
            assert ref['sha256']==plain['sha256']
            assert r['pixel']==plain['pixel'] and r['format_x']==plain['format_x']
            if mode=='control': continue
            stats[k[0],first,mode].append([int(r[f])-int(ref[f]) for f in fields])
    for key, comparisons in sorted(stats.items()):
        assert len(comparisons)==12
        diff=Counter((d[0]>0)-(d[0]<0) for d in comparisons)
        ranges=[f'{min(v)}..{max(v)}' for v in zip(*comparisons)]
        out.writerow([*key, diff[-1],diff[0],diff[1],*ranges])

if __name__=='__main__':
    if not __debug__: raise ValueError('enable assertions')
    summary(Path(sys.argv[1]))
