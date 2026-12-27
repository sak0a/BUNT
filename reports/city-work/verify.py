"""Quick evidence audit. This does not recompile shaders or require game files."""
import csv
from collections import Counter, defaultdict
from pathlib import Path
import re
import subprocess as sp
import sys

HERE = Path(__file__).resolve().parent


def require(test, label):
    if not test:
        raise ValueError(label)


def rows(name, count):
    with (HERE/name).open(encoding='utf8',newline='') as f:
        data = list(csv.DictReader(f))
    require(len(data)==count, name)
    return data


def compiler(stem, count):
    groups = defaultdict(dict)
    for mode in ('auto', 'gewave32'):
        for r in rows(f'codegen/{stem}-{mode}.csv', count):
            key = mode,r['fixture'],r['target']
            require(r['arm'] not in groups[key] and r['prim_exports']=='1', key)
            require(all(re.fullmatch('[a-f0-9]{64}',r[f]) for f in ('sha256','pixel')), key)
            groups[key][r['arm']] = r
    for key, group in groups.items():
        ref = next(iter(group.values()))
        for r in group.values():
            require(str(r['sha256']==ref['sha256'])==r['same_machine_code'],key)
            for attr in ('pixel','VGPRs','SGPRs','Scratch size','LDS size'):
                require(ref[attr]==r[attr], (key,attr))
    return groups


def audit():
    for path in sorted(HERE.glob('*/*.patch')):
        sp.run(['git','apply','--check',path],cwd=HERE.parents[1],check=True)
    for path,n,changed in [('uniform/city',192,6), ('uniform/broad',192,12),
                           ('typed_review/matrix',144,18), ('pixel/dxil',48,16),
                           ('pixel_next/dxil',40,6)]:
        data = rows(path+'.csv',n)
        require(Counter(int(d['changed']) for d in data)=={1:changed,0:n-changed}, path)
        if 'waves_before' in data[0]:
            for d in data:
                for stem in ('','waves_'):
                    require(int(d[stem+'before'])-int(d[stem+'after'])==int(d['changed']),d['name'])
    cull = rows('geometry/comparison.csv',372)
    require(sum(d['base_hash']!=d['trial_hash'] for d in cull)==34, 'cull cases')
    link = rows('link/results.csv',576)
    require(sum(int(d['group_paths'])>0 for d in link)==44,'group cases')
    require(sum(int(d['trim_paths'])>0 for d in link)==24,'trim cases')
    screen = [r.split() for r in (HERE/'radv_probe/summary.txt').read_text().splitlines()[1:]]
    require(len(screen)==72 and all(r[6]=='1' for r in screen),'typed compiler pairs')
    positive = [r for r in screen if r[3]!='thread' and r[4]=='b']
    wrong = [r for r in screen if r[4]=='wrong']
    require(len(positive)==36 and all(r[5]=='1' for r in positive),'same typed code')
    require(len(wrong)==12 and all(r[5]=='0' for r in wrong),'mutant sensitivity')
    stack = compiler('stack',162)
    require(len(stack)==108, 'stack groups')
    diff = defaultdict(list)
    unique = set()
    for key,g in stack.items():
        require(set(g)=={'main','packed','ordinal'},key)
        unique.add((g['main']['sha256'],g['ordinal']['sha256']))
        for control in ('main','packed'):
            diff[control].append(int(g[control]['Instructions'])-int(g['ordinal']['Instructions']))
    require(len(unique)==60, 'unique pairs')
    for control,limits in [('main',(2,18)),('packed',(2,7))]:
        require((min(diff[control]),max(diff[control]))==limits,control)
    geo = compiler('geometry',108)
    tallies = defaultdict(Counter)
    for key,group in geo.items():
        base = next(iter(group.values()))
        for r in list(group.values())[1:]:
            delta = int(r['Instructions'])-int(base['Instructions'])
            if r['arm'] in ('group','depth','edge'):
                require(r['sha256']==base['sha256'],key)
            tallies[r['arm']][(delta>0)-(delta<0)] += 1
    expect = dict(group=(0,30,0),depth=(0,6,0),edge=(0,18,0),changed=(5,9,4),
                  diamond=(8,2,8),B=(0,0,36))
    require({k:tuple(c[i] for i in (-1,0,1)) for k,c in tallies.items()}==expect, tallies)
    split = rows('predecode/compilers.csv',360)
    require(len({tuple(d[k] for k in ('driver','wave','family','shape','first_extra','arm'))
                 for d in split})==360,'duplicate binding results')
    report = sp.check_output([sys.executable,'-B',HERE/'predecode/summarize.py',
                             HERE/'predecode/compilers.csv'],text=True)
    require(report==(HERE/'predecode/summary.csv').read_text(),'binding totals')
    selected = [d for d in rows('predecode/summary.csv',24)
                if d['arm']=='late-both' and d['first_extra']=='6']
    require(len(selected)==2 and all(d['fewer']=='12' and d['Instructions']=='-4..-1'
            and d['scalar_buf']=='0..0' for d in selected),'predecode')
    print('Recorded fixtures, 540 pipeline builds and 360 root-layout results agree. No Windows timing tested.')


if __name__ == '__main__':
    audit()
