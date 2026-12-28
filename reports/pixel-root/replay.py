"""Replay the private pixel experiment on llvmpipe and Mesa null hardware."""
import csv
import os
from pathlib import Path
import re
import runpy
import shutil
import subprocess as sp
import sys
from emit import PINS, ABI, digest, HERE

def require(test, reason):
    if not test:
        raise ValueError(reason)

def run(tree,pixel,tools,lvp,radv,out):
    require(not out.is_relative_to(tree),'fresh scratch outside repo required')
    out.mkdir(parents=True)
    os.chdir(out)
    quad=tree/'reports/city-work/pixel'
    raster=Path('raster.cpp')
    shutil.copyfile(quad/raster.name, raster)
    sp.run(['git','apply',tree/'reports/city-bindings/drivers/raster.patch'],check=True)
    code=raster.read_text()
    i=code.index('    static Result a,b,bad;')
    j=code.index('    vkDestroyDescriptorPool',i)
    raster.write_text(code[:i]+'\n'+(HERE/'draw.inc').read_text()+code[j:])
    sp.run(['g++','-std=c++17','-O2',raster,'-l:libvulkan.so.1','-o','draw'],check=True)
    sp.run(['dxc','-spirv','-T','vs_6_6','-E','vert','-fspv-target-env=vulkan1.3',
            quad/'quad.hlsl','-Fo','vert.spv'],check=True)
    sp.run(['spirv-val','--target-env','vulkan1.3','vert.spv'],check=True)
    shutil.copyfile(tools/'mesh.spv','mesh.spv')
    machine=runpy.run_path(str(tools/'screen.py'))['machine']
    checks={}
    with (HERE/'pins.csv').open() as f:
        for name,value in csv.reader(f): checks[name]=value
    require(set(checks)==set(PINS),'reviewed outputs')
    with open('results.csv','w') as f:
        w=csv.writer(f,lineterminator='\n')
        fields=['Instructions','Code size','VGPRs','SGPRs','Scratch size','LDS size']
        w.writerow(['case','storage','chip','arm',*fields,'isa_sha256'])
        for name,pin in PINS.items():
            peers={}
            require(digest(pixel/'control'/name)==pin and digest(pixel/'direct'/name)==checks[name],name)
            require((pixel/'direct'/name).with_suffix('.abi').read_bytes()==ABI,name)
            for storage in ('texel','ssbo'):
                for idx,arm in enumerate(('control','direct')):
                    path=pixel/arm/name
                    sp.run(['dxv',path],stdout=sp.DEVNULL,check=True)
                    sp.run([tools/'convert',path,'control.spv',storage],check=True)
                    sp.run(['spirv-val','--target-env','vulkan1.3','control.spv'],check=True)
                    asm=sp.check_output(['spirv-dis','control.spv'],text=True)
                    bindings=set(re.findall(r'\bBinding (\d+)',asm))
                    # The two legacy declarations deliberately survive. Only
                    # the original may actually index those descriptors.
                    needed={'0','2','4','6'}
                    if storage=='ssbo':
                        require(bindings==needed,bindings)
                        body=asm.split(" = OpFunction ",1)[1]
                        for number in sorted(needed):
                            var,=re.findall(r'OpDecorate (%\w+) Binding '+number+r'$',asm,re.M)
                            used=bool(re.search(r'(?<!\S)'+re.escape(var)+r'(?!\w)',body))
                            require(used==(idx==0 or number in ('0','2')), (number,used))
                        shutil.copyfile('control.spv',f'ps{idx}.spv')
                    for chip in ('navi21','navi31','gfx1201'):
                        env=dict(os.environ,VK_DRIVER_FILES=str(radv),VK_ICD_FILENAMES=str(radv),
                                 RADV_FORCE_FAMILY=chip,RADV_DEBUG='shaders,shaderstats',RADV_PERFTEST='',
                                 MESA_SHADER_CACHE_DISABLE='true')
                        p=sp.run([tools/'probe','mesh',storage],capture_output=True,text=True,env=env,timeout=60)
                        require(p.returncode==0 and 'Null hardware (RADV '+chip.upper()+')' in p.stdout
                                and 'Validation Error' not in p.stderr,p.stderr[:700])
                        h,stats,_=machine(p.stderr,'Pixel Shader')
                        partner,_,_=machine(p.stderr,'Mesh Shader as NGG')
                        require(peers.setdefault((storage,chip),partner)==partner,'mesh changed')
                        w.writerow([name,storage,chip,arm,*[stats[k] for k in fields],h])
            env=dict(os.environ,VK_DRIVER_FILES=str(lvp),VK_ICD_FILENAMES=str(lvp))
            draw=sp.run(['./draw',str(int('masked' in name)),'1','1'],text=True,capture_output=True,env=env,timeout=90)
            print(name,draw.stdout.strip())
            require(draw.returncode==0 and not draw.stderr and 'llvmpipe' in draw.stdout
                    and len(draw.stdout.splitlines())==2 and
                    '288 pairs (4718592 pixels), 0 errors, 18 changed roots, 12 refused indices' in draw.stdout,
                    (name,draw.stderr[:640],draw.stdout[:640]))

if __name__=='__main__':
    run(*(Path(v).resolve() for v in sys.argv[1:]))
