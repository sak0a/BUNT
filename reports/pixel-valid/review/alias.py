"""Private 2048-entry SSBO bank. Deliberately omit the host mask in a legal second bank."""
import csv
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess as sp
import sys

repo, kit, result, tools, lvp, radv, out = (Path(s).resolve() for s in sys.argv[1:])
if not __debug__ or out.is_relative_to(repo):
    raise ValueError("use new external scratch, assertions enabled")
out.mkdir(parents=True)
os.chdir(out)
quad = repo / 'reports/city-work/pixel'
target = Path('raster.cpp')
shutil.copyfile(quad / target, target)
for patch in ('city-bindings/drivers/raster.patch', 'pixel-root/review/direct.patch'):
    sp.run(['git', 'apply', '--whitespace=error', repo / 'reports' / patch], check=True)
src = target.read_text()
a, b = src.index('#include "pack.inc"'), src.index('    vkDestroyDescriptorPool')
src = src[:a] + r'''
    static Result retained, masked_host, wrong;
    unsigned cases = 0, changed = 0;
    for(unsigned s: {0u,1u,17u,511u,512u,1023u}) {
        for(unsigned word: {0u, 39u, 63u}) {
            for(unsigned m=0;m<16;m++) {
                root[0]=4*word; root[1]=s+1024; root[2]=0; root[3]=m;
                render(0,m,0,retained);
                render(1,m,0,wrong);
                root[1]=s;
                render(1,m,0,masked_host);
                assert(!memcmp(&retained,&masked_host,sizeof retained));
                for(unsigned i=0;i<A;i++){
                    bool active=!masked || (m & (1u<<(((i/N)&1)*2+(i&1))));
                    uint32_t expected=0x3f800000u+s*64+word;
                    assert(retained.pixel[i].b==(active?expected:0xdeadbeefu));
                    assert(wrong.pixel[i].b==(active?expected+65536:0xdeadbeefu));
                    assert(wrong.stencil[i]==(active?7u:0u));
                    assert(wrong.depth[i]==(active?0.25f:1.0f));
                }
                ++cases;
                changed+=memcmp(&retained,&wrong,sizeof retained)!=0;
            }
        }
    }
    assert(cases==288 && changed==(masked?270:288));
    printf("private banks: %u exact pairs, %u changed without host mask\n",cases,changed);
''' + src[b:]
for old, new in [('return errors||!neg;', 'return changed==0;'), ('slots=1024, rangeBytes=256','slots=2048, rangeBytes=256'),
                 ('pipelines[1];','pipelines[2];'), ('arm<1;','arm<2;')]:
    assert src.count(old)==1, old
    src = src.replace(old,new)
target.write_text(src)
sp.run(['g++','-std=c++17','-O2',target,'-l:libvulkan.so.1','-o','alias'],check=True)
sp.run(['dxc','-spirv','-T','vs_6_6','-E','vert','-fspv-target-env=vulkan1.3',
        quad/'quad.hlsl','-Fo','vert.spv'],check=True)
sp.run(['spirv-val','--target-env','vulkan1.3','vert.spv'],check=True)
shutil.copyfile(tools / 'mesh.spv','mesh.spv')
for shape in ('masked','plain'):
    name = f'w64-{shape}-0.dxil'
    for arm in ('baseline', 'retained', 'host'):
        original = arm == 'baseline'
        dxil = result / ('baseline' if original else 'fixture-'+arm) / 'amd/direct' / name
        catalog = repo / 'reports/pixel-root' if original else kit / arm
        pins = dict(csv.reader((catalog / 'pins.csv').read_text().splitlines()))
        assert hashlib.sha256(dxil.read_bytes()).hexdigest() == pins[name]
        if not original:
            assert dxil.with_suffix('.abi').read_bytes() == f'BUNT_VALID_OFFSET_V2 {arm}_slot\n'.encode()
        sp.run(['dxv',dxil],check=True,stdout=sp.DEVNULL)
        sp.run([tools/'convert',dxil,'control.spv','ssbo'],check=True)
        sp.run(['spirv-val','--target-env','vulkan1.3','control.spv'],check=True)
        if not original:
            shutil.copyfile('control.spv', 'ps1.spv' if arm == 'host' else 'ps0.spv')
        env = dict(os.environ,VK_DRIVER_FILES=str(radv),VK_ICD_FILENAMES=str(radv),
                   RADV_FORCE_FAMILY='gfx1201',RADV_DEBUG='shaders,shaderstats',RADV_PERFTEST='',
                   MESA_SHADER_CACHE_DISABLE='true')
        p = sp.run([tools/'probe','mesh','ssbo'],env=env,text=True,capture_output=True,check=True)
        assert 'Null hardware (RADV GFX1201)' in p.stdout and 'Validation Error' not in p.stderr
        isa, stats = p.stderr.split('\nPixel Shader\ndisasm:\n')[1].split('\nPixel Shader:\n')
        rows = [l.strip().split(';')[0].strip() for l in isa.splitlines() if ';' in l]
        expected = {'baseline': (38,23), 'retained': (32,18), 'host': (31,16)}
        n = expected[arm][int(shape=='plain')]
        assert len(rows) == n == int(re.search(r'Instructions: (\d+)',stats)[1])
        if shape == 'masked':
            branch = rows.index('s_cbranch_execz BB4' if original else 's_cbranch_execz BB1')
            stop = rows.index('s_endpgm')
            live = stop + 1
            if original:
                # The valid path jumps over the zero produced for the sentinel.
                skip = rows.index('s_branch BB3')
                assert rows[skip+1:skip+2] == ['s_mov_b32 s4, 0']
                assert 'BB2:' in isa and 'BB3:' in isa
                live -= 1
            empty = branch + 1 + len(rows) - stop - 1
            assert live == {'baseline': 33, 'retained': 28, 'host': 27}[arm] and empty == 20
            print(arm, shape, 'static', len(rows), 'live path', live, 'empty path', empty)
        else:
            print(arm, shape, 'static', len(rows))
    run = sp.run(['./alias',str(int(shape=='masked')),'1','1'],check=True,capture_output=True,text=True,
                 env=dict(os.environ,VK_DRIVER_FILES=str(lvp),VK_ICD_FILENAMES=str(lvp)),timeout=60)
    assert 'llvmpipe' in run.stdout and len(run.stdout.splitlines())==2 and not run.stderr, run
    print(shape,*run.stdout.splitlines(),flush=True)
