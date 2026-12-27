import csv
import sys

with open(sys.argv[1]) as f:
    rows=list(csv.DictReader(f))
if len(rows)!=264:
    raise ValueError('incomplete grid')
keys=['Instructions','Code size','first','VGPRs','SGPRs','LDS size','Scratch size']
lookup={}
for r in rows:
    k=(r['driver'],r['target'],r['wave'],r['route'],r['stride'])
    if k in lookup:
        raise ValueError(k)
    lookup[k]=r
print("route driver pairs inst_min_max bytes_min_max lane_min_max vgpr_min_max sgpr_min_max lds_min_max scratch_min_max")
for name in ['exact','biased','fed','fed_fold','typed_fold','exact_fold']:
    for driver in ['ssbo','texel']:
        deltas=[]
        for target in ['navi21','navi31','gfx1201']:
            for wave in ['64','32']:
                ref=lookup[driver,target,wave,'typed','0']
                for stride in (['0'] if name=='typed_fold' else ['4','8','12','16']):
                    r=lookup[driver,target,wave,name,stride]
                    deltas.append([int(r[k])-int(ref[k]) for k in keys])
        print(name,driver,len(deltas),*['%d/%d'%(min(c),max(c)) for c in zip(*deltas)])
