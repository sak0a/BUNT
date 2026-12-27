"""Standalone null-device rerun of already translated synthetic mesh modules."""
import csv, subprocess, re, hashlib, os, sys
from pathlib import Path
from collections import Counter, defaultdict
def parse(log, stage):
    lines=log.splitlines()
    start=lines.index(stage)
    end=lines.index('',start)
    asm=lines[start+2:end]
    binary=b''
    for line in asm:
        if ';' in line:
            binary+=b''.join(bytes.fromhex(word)[::-1] for word in line.rsplit(';',1)[1].split())
    start=lines.index(stage+':')
    stats=dict(line.split(': ',1) for line in lines[start+2:lines.index('********************',start)])
    assert int(stats['Code size'])==len(binary)>0
    return hashlib.sha256(binary).hexdigest(),stats,asm
def consumer(rows):
    if rows:
        names=','.join(f'[[vk::location({n+1})]]float4 a{n}:TEXCOORD{n}' for n in range(rows))
        value='+'.join(f'a{n}*{n+1}.125' for n in range(rows))
    else:
        names='float4 pos:SV_Position'
        value='float4(pos.z,0,0,1)'
    Path('partner.hlsl').write_text('float4 main('+names+'):SV_Target{return '+value+';}')
    subprocess.run(['dxc','-T','ps_6_6','-E','main','-spirv','-fspv-target-env=vulkan1.3','partner.hlsl','-Fo','control.spv'],check=True)
    subprocess.run(['spirv-val','--target-env','vulkan1.3','control.spv'],check=True)
    txt=subprocess.check_output(['spirv-dis','control.spv'],text=True)
    assert sorted(map(int,re.findall(r'OpDecorate %(?:in_var|a)\S* Location (\d+)',txt)))==list(range(1,rows+1)),txt[:1080]
    return txt
def audit(root,table,mode,csv_dir):
    result=Counter(); last=-1
    groups=defaultdict(list)
    for r in csv.DictReader(open(csv_dir/(table+'-'+mode+'.csv'))):
        n={'full':2,'rows4':4,'rows6':6,'rows8':8,'split':6}.get(r['fixture'],0)
        if n!=last:
            consumer(n)
            last=n
        stem=r['fixture']+'-'+r['arm']
        target=r['target']
        file=stem+'-'+target+'.log'
        env=dict(os.environ,RADV_FORCE_FAMILY=target,RADV_DEBUG='shaders,shaderstats',MESA_SHADER_CACHE_DISABLE='true',RADV_PERFTEST='' if mode=='auto' else mode)
        trial=subprocess.run([sys.argv[1],str(root/stem),'ssbo'],env=env,text=True,capture_output=True,check=True)
        assert f'Null hardware (RADV {target.upper()})' in trial.stdout
        ms,stat,asm=parse(trial.stderr,'Mesh Shader as NGG')
        ps,_,_=parse(trial.stderr,'Pixel Shader')
        assert ms==r['sha256'] and ps==r['pixel'],(stem,target,mode)
        assert all(stat[key]==r[key] for key in ('Instructions','Code size','VGPRs','SGPRs','LDS size','Scratch size','Branches'))
        assert sum(bool(re.search(r'expo?\w* prim ',line)) for line in asm)==int(r['prim_exports'])==1
        check='exec_lo' if mode=='gewave32' else 'exec'
        assert any(re.search(r'\b'+check+r'\b',x) for x in asm),file
        log_path=root/(mode+'-'+file)
        if table!='live' and log_path.exists():
            x=log_path.read_text()
            assert parse(x,'Mesh Shader as NGG')[0]==ms and parse(x,'Pixel Shader')[0]==ps
        if mode=='gewave32' and stem in ('leader-0-main','leader-0-ordinal') and target=='navi31':
            print(stem, 'instructions, compiler latency, inverse throughput',stat['Instructions'],stat['Latency'],stat['Inverse Throughput'])
        result['links']+=1
        groups[r['fixture'],target].append(r)
    assert result['links']=={'stack':162,'geometry':108,'live':30}[table]
    for (case,target),records in groups.items():
        first=records[0]
        for r in records[1:]:
            assert (r['same_machine_code']=='True')==(r['sha256']==first['sha256'])
            assert r['pixel']==first['pixel']
            k=r['arm']
            result[k,'i',int(r['Instructions'])-int(first['Instructions'])]+=1
            if r['same_machine_code']=='True':result[k,'same']+=1
    print(table,mode,result['links'], 'validated links, matching machine words and statistics',flush=True)

if __name__=='__main__':
    if not __debug__:
        raise SystemExit('Run with assertions enabled')
    for mode in ('auto','gewave32'):
        for table in ('stack','geometry'):
            audit(Path(sys.argv[2]),table,mode,Path(sys.argv[3]))
        if len(sys.argv)>4:
            audit(Path(sys.argv[4]),'live',mode,Path(__file__).resolve().parent)
