"""Only RADV null. Give PIX, TOOL and GEO external kits as in README.md."""
from pathlib import Path
import csv,os,re,sys,subprocess as sp
tool=Path(os.environ['TOOL']).resolve()
sys.path.insert(0,str(tool))
from probe import parse,MESH,PIXEL
def require(cond):
    if not cond: raise ValueError('check failed')
def convert(f,out):
    sp.run([tool/'convert',f,out,'ssbo'],check=True)
    sp.run(['spirv-val','--target-env','vulkan1.3',out],check=True)
src=(tool/'compile.cpp').read_text()
orig='{0, VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER, 1, ms, nullptr}'
require(src.count(orig)==1)
Path('ps-compile.cpp').write_text(src.replace(orig,orig.replace('ms,','ms | VK_SHADER_STAGE_FRAGMENT_BIT,')))
sp.run(['g++','-std=c++17','-O1','ps-compile.cpp','-l:libvulkan.so.1','-o','probe'],check=True)
convert(Path(os.environ['GEO'])/'A/0/fixed/w64-city-128.dxil','mesh.spv')
out=csv.writer(sys.stdout,lineterminator='\n')
out.writerow(('length','target','arm','instructions','branches','vgprs','scratch','conditional_execz','sha256','mesh_sha256'))
for n in (2,48,192):
    for target in ('navi21','navi31','gfx1201'):
        mesh_hash=None
        for arm in ('A','B'):
            convert(Path(os.environ['PIX'])/arm/'16712191'/f'w64-masked-{n}.dxil','control.spv')
            env=dict(os.environ,RADV_FORCE_FAMILY=target,RADV_DEBUG='shaders,shaderstats',MESA_SHADER_CACHE_DISABLE='true')
            run=sp.run(['./probe','mesh','ssbo'],env=env,text=True,capture_output=True)
            Path(f'{arm}-{n}-{target}.log').write_text(run.stderr)
            require(run.returncode==0 and 'Null hardware (RADV '+target.upper()+')' in run.stdout)
            p,asm=parse(run.stderr,PIXEL)
            m,_=parse(run.stderr,MESH)
            if mesh_hash is None:
                mesh_hash=m['sha256']
                pix_hash=p['sha256']
            require(mesh_hash==m['sha256'])
            if arm=='B':require((pix_hash==p['sha256'])==(n==2))
            ops=[line.strip() for line in asm]
            arithmetic=[i for i,line in enumerate(ops) if line.startswith(('v_mul_f32','v_add_f32'))]
            require(len(arithmetic)==2*n)
            skips=[(i,ops.index(line.split()[1]+':')) for i,line in enumerate(ops)
                   if line.startswith('s_cbranch_execz ')]
            require(len(skips)==(2 if arm=='B' and n>2 else 1))
            require(all(i<min(arithmetic)<=max(arithmetic)<j for i,j in skips))
            out.writerow([n,target,arm,p['Instructions'],p['Branches'],p['VGPRs'],p['Scratch size'],sum('s_cbranch_execz' in l for l in asm),p['sha256'],m['sha256']])
