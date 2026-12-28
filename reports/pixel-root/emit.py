"""Build the narrow offline experiment from the BUNT 68 tree."""
from pathlib import Path
import runpy
import hashlib
import shutil
import sys
import subprocess as sp
import csv

HERE=Path(__file__).resolve().parent
ABI=b"BUNT_PRIVATE_DRAW_PIXEL_OFFSET_V1 b0[0] byte_offset_or_skip\n"
PINS={
    'w64-masked-0.dxil':'469434dc73e3354afe747b52b1c19a5b866a49f70b539cdcc5311aaed4c46de6',
    'w64-plain-0.dxil':'d67d48e5f4749b3233af9b92828ce321be7860b44a2059525ca1e4d954ee90b0',
}

def digest(file):
    return hashlib.sha256(file.read_bytes()).hexdigest()

def replace(path,old,new):
    s=path.read_text()
    if s.count(old)!=1:
        raise ValueError(f'Unexpected baseline at {path}')
    path.write_text(s.replace(old,new))

def run(root,out):
    base=root/'reports/city-bindings/pixel_emit'
    lib=runpy.run_path(str(base/'run.py'))
    build=out/'build'
    lib['prepare'](root,build)
    for profile in ('amd','generic','rdna2'):
        lib['emit'](build,out/profile/'control',profile)
    emit=build/'crates/jaxe-shader/src/emit'
    with (HERE/'pins.csv').open() as f:
        expected=dict(csv.reader(f))
    if set(expected)!=set(PINS):
        raise ValueError('incomplete direct pins')
    for name,pin in PINS.items():
        f=out/'amd/control'/name
        if digest(f)!=pin:
            raise ValueError(f'unreviewed baseline {name}')
        shutil.copyfile(f,emit/name)
    shutil.copyfile(HERE/'fold.rs',emit/'direct.rs')
    with (emit/'bitcode.rs').open('a') as f:
        f.write('\n#[cfg(test)]\ninclude!("direct.rs");\n')
    marker='        let mut resources = None;'
    replace(emit/'shader.rs',marker,'        #[cfg(test)]\n        self.m.direct_fixture();\n'+marker)
    replace(emit/'wave_guest.rs','// REQUEST\n        (control, None)',r'''
        use super::bitcode::DIRECT_FIXTURE;
        let profile=std::env::var("JAXE_TEST_PROFILE").unwrap();
        if !wave64 || count!=0 || profile!="amd" {return (control,None);}
        let pin=if masked {include_bytes!("w64-masked-0.dxil").as_slice()}
                    else {include_bytes!("w64-plain-0.dxil").as_slice()};
        assert_eq!(control,pin);
        assert!(!DIRECT_FIXTURE.replace(true));
        let next=lower::lower(&parts).expect("guarded test only").dxil;
        assert!(DIRECT_FIXTURE.replace(false));
        assert_ne!(control,next);
        assert_eq!(lower::lower(&parts).unwrap().dxil,control);
        (next,Some(b"BUNT_PRIVATE_DRAW_PIXEL_OFFSET_V1 b0[0] byte_offset_or_skip\n" as &[u8]))''')
    for profile in ('amd','generic','rdna2'):
        dest=out/profile
        lib['emit'](build,dest/'direct',profile)
        with (dest/'counts.csv').open('w') as stream:
            writer=csv.writer(stream,lineterminator='\n')
            writer.writerow(['file','active','original_ops','direct_ops','sha256'])
            for name in sorted(lib['EXPECTED']):
                a=dest/'control'/name
                b=dest/'direct'/name
                active=profile=='amd' and name in PINS
                abi=b.with_suffix('.abi')
                if active != abi.exists() or active != (a.read_bytes()!=b.read_bytes()):
                    raise ValueError(name)
                raw,lhs=lib['dump'](a)
                direct,rhs=lib['dump'](b)
                if active:
                    if (digest(b)!=expected[name] or abi.read_bytes()!=ABI or raw.count(' ; RawBufferLoad(')!=3
                            or direct.count(' ; RawBufferLoad(')!=1
                            or direct.count(' ; CreateHandleFromHeap(')!=1
                            or 't1,space8' in direct or '1023' not in direct or ' -1' not in direct):
                        raise ValueError(('address contract',name))
                    sp.run(['dxc','-dumpbin','-verifyrootsignature',out/'owner.root',b],check=True)
                def count(lines): return sum(not x.startswith(';') for x in lines)
                writer.writerow([name,int(active),count(lhs),count(rhs),digest(b)])

if __name__=='__main__':
    root,out=(Path(p).resolve() for p in sys.argv[1:3])
    if out.is_relative_to(root): raise ValueError('use separate scratch')
    out.mkdir(parents=True)
    sp.run(['dxc','-T','rootsig_1_1','-E','ROOT',root/'reports/heap-ownership/lease/draw.hlsl','-Fo',out/'owner.root'],check=True)
    if digest(out/'owner.root')!='c3981589c1845497364ba547587ad3c61b8bb33da003128b85ce9da254bfaa1b':
        raise ValueError('signature mismatch')
    run(root,out)
