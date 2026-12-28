"""Seeded command-and-duration oracle for the city reader. No live data or renderer."""
from fractions import Fraction
from hashlib import sha256
from pathlib import Path
from random import Random
import sys
import tempfile

if not __debug__:
    sys.exit('Enable assertions')
kit = Path(sys.argv[1]).resolve()
source = Path(sys.argv[2]).resolve() / 'amd/control'
sys.path.insert(0,str(kit))
import city

# Cache only the three known, frozen synthetic shaders. Other file consistency
# checks belong to the separate end-to-end wire test.
real = city.screen.scan
cached = {}
def replay(path, dxc):
    if path not in cached:
        cached[path] = real(path, dxc)
    return cached[path]

def ratio(x, y):
    return round(float(100*x/y), 4) if y else None

def test(where):
    r = Random(690071)
    keys = []
    for case in ('plain-0','masked-0','plain-1'):
        data = (source / f'w64-{case}.dxil').read_bytes()
        k = sha256(data).hexdigest()
        (where / (k+'.dxil')).write_bytes(data)
        keys.append(k)
    keys.append('-')
    nrows = checks = rejected = 0
    for case in range(512):
        hz = r.choice((3579545,10**6,12*10**6,19_200_000,25_000_001,10**9))
        # Durations at and within one GPU tick of all three cutoffs.
        boundaries = [max(0,t*hz//10**6+delta) for t in (10,25,100) for delta in (-1,0,1)]
        token = r.randrange(100, 1<<42)
        count = r.randint(3,14)
        # One origin at each guard is deliberately populated with draws.
        positions = [0,599999,600000] + sorted(r.sample(range(600001,1199999),count)) + [1199999,1200000,1200001,1300000]
        rows = []
        lines = []
        batch = 0
        for i,mm in enumerate(positions):
            origin = token + i
            end = i+1 == len(positions)
            lines.append(f'BUNT69FLY,{i+1},{origin},1,{mm},{int(end)}')
            if end:
                break
            for b in range(1+r.randrange(3)):
                batch += 1
                length = 1+r.randrange(6) if b == 0 else r.randrange(4)
                for j in range(1,length+1):
                    kind = r.choice(('draw','indexed','mesh') if j==1 else ('draw','indexed','mesh','indirect'))
                    key_n = r.randrange(4)
                    host = ('indirect' if kind == 'indirect' else ('no_ps' if key_n == 3 else
                            r.choice(('bounded','bounded','roots','guest','view','profile'))))
                    quad = r.randrange(2)
                    dt = r.choice(boundaries + [r.randrange(hz//1000)]) if j==1 else r.choice(boundaries+[0]*3)
                    lines.append(f'BUNT69,{batch},{j},{origin},{kind},{keys[key_n]},{quad},{host},{dt},{hz}')
                    nrows += 1
                    if 600000 < mm < 1199999:
                        hit = host == 'bounded' and key_n == quad
                        rows.append((Fraction(dt*10**6,hz),kind,key_n,hit))
                lines.append(f'BUNT69END,{batch},{length},1')
        lines.append(f'BUNT69FIN,{batch}')
        file = where/'draws.csv'
        file.write_text('\n'.join(lines)+'\n')
        report = city.summarize(where)
        assert report['origin_tokens'] == count
        for lim in (0,10,25,100):
            cohort = report['minimum_interval_us'][str(lim)]
            direct = [row for row in rows if row[0] >= lim and row[1] != 'indirect']
            indirec = [row for row in rows if row[0] >= lim and row[1] == 'indirect']
            hit = [row for row in direct if row[3]]
            def us(items):
                return sum(row[0] for row in items)
            assert cohort['direct_candidate_count_pct'] == ratio(len(hit),len(direct))
            assert cohort['direct_candidate_time_pct'] == ratio(us(hit),us(direct))
            for name,subset in [('direct',direct),('indirect',indirec),('candidate',hit)]:
                group = cohort['groups'][name]
                assert group['commands'] == len(subset)
                assert group['distinct_ps'] == len({row[2] for row in subset}-{3})
                assert abs(group['total_ms']-float(us(subset)/1000)) <= 5.0001e-7
                assert abs(group['ms_per_origin']-float(us(subset)/(1000*count))) <= 5.0001e-7
            checks += 1
        # Simulate one dropped reporting interval, even if it is empty.
        idx = next(j for j,line in enumerate(lines) if line.startswith(f'BUNT69END,{batch//2},'))
        del lines[idx]
        file.write_text('\n'.join(lines)+'\n')
        try:
            city.summarize(where)
        except ValueError:
            rejected += 1
    assert rejected == 512
    print('PASS 512 windows,', nrows, 'commands,',checks,'threshold cohorts and',rejected,'missing batch footers')

city.screen.scan = replay
try:
    with tempfile.TemporaryDirectory() as td:
        test(Path(td))
finally:
    city.screen.scan = real
