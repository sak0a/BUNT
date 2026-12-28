"""Real Rust writer to actual DXC classification, using synthetic command lists."""
from hashlib import sha256
import json
from pathlib import Path
import subprocess as sp
import sys
import tempfile

import city

if not __debug__:
    sys.exit('Run without -O')
here = Path(__file__).resolve().parent
amd = Path(sys.argv[1]).resolve() / 'amd/control'


def exercise(base):
    src = (here / 'native/city69.rs').read_text()
    assert src.count('\nfn session()') == 1
    driver = base / 'wire.rs'
    driver.write_text(src[:src.index('\nfn session()')] + (here / 'fixture.rs').read_text())
    exe = base / 'fixture'
    sp.run(['rustc','--edition=2024','-Aunused',driver,'-o',exe],check=True)
    folder = base / 'private'
    args, keys = [], []
    for case in ('masked-0','plain-0','masked-1'):
        path = amd / f'w64-{case}.dxil'
        keys.append(sha256(path.read_bytes()).hexdigest())
        args.extend([keys[-1], path])
    sp.run([exe, folder, *args],check=True)
    command = [sys.executable,'-B',here / 'city.py',folder]
    result = sp.check_output(command,text=True)
    assert all(s not in result for s in keys + [str(base),'.dxil'])
    data = json.loads(result)
    assert data['origin_tokens'] == 4 and data['deployable_draws'] is None
    rates = data['minimum_interval_us']
    all_rows = rates['0']['groups']
    assert all_rows['direct'] == dict(commands=24,distinct_ps=3,total_ms=.828,ms_per_origin=.207)
    assert all_rows['indirect']['commands'] == 4 and all_rows['indirect']['total_ms'] == .8
    assert all_rows['candidate'] == dict(commands=8,distinct_ps=2,total_ms=.136,ms_per_origin=.034)
    assert all_rows['shape']['commands'] == 16 and all_rows['shape_host_guest']['commands'] == 4
    assert all_rows['shape_host_range']['commands'] == 4
    hot = rates['25']['groups']
    assert hot['direct']['commands'] == 12 and hot['direct']['total_ms'] == .744
    assert hot['candidate']['commands'] == 4 and hot['candidate']['total_ms'] == .1
    assert rates['25']['direct_candidate_count_pct'] == 33.3333
    assert rates['25']['direct_candidate_time_pct'] == 13.4409
    assert rates['100']['groups']['candidate']['commands'] == 0
    assert rates['10']['groups']['direct']['commands'] == 16
    top = data['top_ten_ps_by_direct_time_with_ties']['groups']
    assert top['direct']['commands'] == 20 and top['candidate']['commands'] == 8
    groups = []
    for i, dt in enumerate(range(1,13)):
        sample = city.Bin()
        sample.add("mesh", str(i), False, "bounded", min(dt, 3),
                   dict(reason="shape", masked=False, pairs=1, root_pairs=1))
        groups.append(sample)
    assert city.top_programs(groups).work["direct"].commands == 10
    assert city.top_programs(groups[1:]+[groups[2]]).work["direct"].commands == 11
    log = folder / 'draws.csv'
    text = log.read_text()
    indirect = data['indirect_minimum_interval_us']['25']
    assert indirect['executed_draws'] is None and indirect['nonempty_dispatches'] is None
    assert indirect['binding_match_time_pct'] == indirect['binding_match_count_pct'] == 100
    assert indirect['groups']['mesh_binding_match']['commands'] == 4
    assert indirect['groups']['count_buffer_match']['total_ms'] == .8
    assert data['top_ten_ps_by_indirect_time_with_ties']['groups']['submissions']['commands'] == 4
    line = ',indirect,'+keys[0]+',1,bounded,2400,12000000,mesh,91,1'
    assert text.count(line) == 14
    def changed_indirect(row):
        log.write_text(text.replace(line, row))
        return city.summarize(folder)['indirect_minimum_interval_us']['25']
    old = ',indirect,-,0,indirect,2400,12000000'
    legacy = changed_indirect(old)
    assert legacy['groups']['legacy_unresolved']['commands'] == 4
    assert legacy['unresolved_time_pct'] == 100 and legacy['binding_match_count_pct'] is None
    zero = changed_indirect(line.replace('bounded','empty').replace(',91,',',0,'))
    assert zero['groups']['zero_max']['commands'] == 4 and zero['binding_match_count_pct'] == 0
    for op in ('draw', 'indexed', 'mesh'):
        group = changed_indirect(line.replace('mesh,91,1', op+',4294967295,0'))['groups']
        assert group[op+'_binding_match']['commands'] == group['fixed_count_match']['commands'] == 4
    for reason in ('guest', 'snapshot', 'sweep', 'range', 'roots'):
        r = changed_indirect(line.replace('bounded',reason))
        assert r['binding_match_count_pct'] == 0
        assert r['unresolved_time_pct'] == (100 if reason in ('sweep','snapshot') else 0)
    assert changed_indirect(line.replace(',1,bounded',',0,bounded'))['groups']['mask_conflict']['commands'] == 4
    # Leave only indirect submissions through the two guards and the entire interior.
    lines = []
    for row in text.splitlines():
        if row.startswith('BUNT69,'):
            if ',indirect,' not in row:
                continue
            row = ','.join(row.split(',')[:2]+['1']+row.split(',')[3:])
        lines.append(row.removesuffix(',7,1')+',1,1' if row.startswith('BUNT69END,') else row)
    log.write_text('\n'.join(lines)+'\n')
    only = city.summarize(folder)
    assert only['minimum_interval_us']['0']['direct_candidate_count_pct'] is None
    assert only['indirect_minimum_interval_us']['0']['groups']['binding_match']['commands'] == 4
    for tag in ('snapshot', 'sweep'):
        log.write_text(text.replace(',bounded,',','+tag+','))
        rates = city.summarize(folder)['minimum_interval_us']['25']
        assert rates['direct_candidate_count_pct'] == 0 and rates['unresolved_time_pct'] == 13.4409
    log.write_text(text.replace(',bounded,',',empty,'))
    assert city.summarize(folder)['minimum_interval_us']['0']['groups']['candidate']['commands'] == 0
    log.write_text(text.replace(',bounded,',',metadata,'))
    assert city.summarize(folder)['minimum_interval_us']['0']['groups']['candidate']['commands'] == 0
    log.write_text(text.replace(keys[0]+',1,bounded', keys[0]+',0,bounded'))
    changed = city.summarize(folder)['minimum_interval_us']['0']['groups']
    assert changed['mask_conflict']['commands'] == 4 and changed['candidate']['commands'] == 4

    def reject(s):
        log.write_text(s)
        p = sp.run(command, capture_output=True, text=True)
        assert p.returncode and not p.stdout and p.stderr.strip().startswith('Incomplete'),count

    bad = [
        (line, old), (line, line.replace('mesh,91,1','mesh,0,1')),
        (line, line.replace('mesh,91,1','mesh,4294967296,1')),
        (line, line.replace('mesh,91,1','dispatch,1,1')),
        (line, line.replace('mesh,91,1','draw,1,2')),
        (line, line.replace('indirect', 'draw')),
        (line, line.replace('bounded','indirect')),
        (line, line.removesuffix(',mesh,91,1')),
        (',109'+line, ',109'+line.replace(keys[0], 'b'*64)),
        ('BUNT69,9,2,', 'BUNT69,9,1,'),
        ('BUNT69END,9,7,1','BUNT69END,9,7,0'),
        ('BUNT69END,10,7,1','BUNT69END,10,6,1'),
        ('BUNT69FIN,14','BUNT69FIN,15'),
        ('BUNT69FLY,9,109','BUNT69FLY,9,108'),
        ('BUNT69FLY,9,109','BUNT69FLY,10,109'),
        ('BUNT69FLY,9,109,1','BUNT69FLY,9,109,2'),
        (',12000000\n',',1\n'), (',12000000\n',',6000000\n'),
        (',1,bounded,',',1,anything,'), (',mesh,',',indirect,'),
        (keys[0],'-'), (',109,mesh,'+keys[0],',109,mesh,'+'a'*64), (',109,mesh,',',109,shadow,'),
    ]
    for count, (before, after) in enumerate(bad):
        assert before in text
        reject(text.replace(before,after,1))
    reject(text.rstrip())
    reject(text + text)
    reject(''.join(line for line in text.splitlines(True) if not line.startswith('BUNT69FIN')))
    reject(text.replace(',109,mesh,',',101,mesh,').replace(',109,draw,',',101,draw,')
           .replace(',109,indexed,',',101,indexed,').replace(',109,indirect,',',101,indirect,'))
    (folder / (keys[0]+'.dxil')).write_bytes((folder / (keys[1]+'.dxil')).read_bytes())
    reject(text)
    print('PASS writer -> DXC -> aggregate. Count 4/12, interval 100/744 us at 25 us (synthetic).')
    print('PASS repeated PS, guest width, wrong mask, no positives, guard frames, no IDs and',
          len(bad)+5,'rejected captures')


with tempfile.TemporaryDirectory() as scratch:
    exercise(Path(scratch))
