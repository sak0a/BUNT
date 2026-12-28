"""Linux only. Run from a disposable, patched working tree containing the census example."""
from pathlib import Path
import zlib, struct, os, subprocess as sp, sys, tempfile

here = Path(__file__).parent.resolve()
original = Path(sys.argv[1]).resolve() / 'reports/city-work/predecode/guest.rs'
control = Path(sys.argv[2]).resolve()
if sys.argv[3:] not in ([], ['--row']):
    sys.exit('Usage: smoke.py SOURCE CONTROL [--row]')
row = bool(sys.argv[3:])
build = Path.cwd()
examples = build / 'crates/jaxe-shader/examples'
if not (examples/'census.rs').exists() or (examples/'synthetic_pairs.rs').exists():
    sys.exit('Use a disposable patched tree with census.rs only')
with tempfile.TemporaryDirectory() as work:
    os.chdir(work)
    # Reuse the assembled GFX10 instruction words, then build exactly
    # the three-parameter layout or its row-3 extension in the guest container.
    body=original.read_text().split('fn v2(',1)[1].split('    NativeProgram {',1)[0].replace('-> NativeProgram','-> Vec<u32>')
    Path('part.rs').write_text('fn v2('+body+'code}\nfn main(){ for s in ["branch","chain","badbase","badshift"] { std::fs::write(s,guest(s,true,128).iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>()).unwrap(); }}')
    sp.run(['rustc','--edition=2024','part.rs'],check=True)
    sp.run(['./part'],check=True,env={**os.environ,'JAXE_TEST_WAVE_BFE':'4'})
    def u32(*v):return struct.pack('<'+'I'*len(v),*v)
    def u64(*v):return struct.pack('<'+'Q'*len(v),*v)
    for name in ['branch','chain','badbase','badshift']:
        code=Path(name).read_bytes()
        if row:
            code = u32(0xbe890314 + int(name in ('chain','badshift'))) + code
        p=bytearray(u64(6)+u64(0xdeadbeefdeadbeef)*15+bytes(0x580))
        p[0x48:0x50]=u64(0x80)
        p[0x80:0x90]=u64(0x600,len(code))
        p[0xa8:0xc0]=u64(0x580,0x5bc)+u32(3,1)
        p[0xd0:0xd4]=u32(8)
        info=0xd4+0x448
        p[info:info+8]=struct.pack('<HHHBB',128,128,128,0,2)
        p[0x580:0x5bc]=u32(0,0,2,0,0,5,0,1,0,258,3,0,1,0,516)
        p[0x5bc:0x5d0]=u32(768,0,0,4,0x20404)
        if row:
            p[0xa8:0xc0]=u64(0x580,0x5d0)+u32(4,1)
            p[0x5d0:0x5e4]=p[0x5bc:0x5d0]
            p[0x5bc:0x5d0]=u32(0,0,3,0,0x30c)
        p+=code
        f=b'FSSM'+u32(0x101)+u64(len(p))+p
        c=zlib.compress(f)
        xb=b'XBCH'+u32(3)+u64(len(c),len(f))+c
        d=bytes(24)+b'XDAT'+u32(1,0,13,48,len(xb))+xb
        out=(control/f'w64-{name}-128.dxil').read_bytes()
        o=out.index(b'OSG1')
        sig=out[o:o+8+struct.unpack_from('<I',out,o+4)[0]]
        blob=sig+b'DXIL'+u32(len(d))+d
        Path(name+'.cdxil').write_bytes(b'DXBC'+bytes(16)+u32(1,len(blob)+40,2,40,40+len(sig))+blob)
    Path('captures').mkdir()
    with (examples/'synthetic_pairs.rs').open('x') as out:
        out.write(r"""use jaxe_shader::emit;
fn main(){
    std::env::set_current_dir(std::env::args_os().nth(1).unwrap()).unwrap();
    emit::set_host_amd(true);
    emit::set_host_rdna(true);
    emit::set_host_rdna2(false);
    emit::set_host_rx6000(false);
    emit::set_host_max_wave(64);
    emit::set_host_native_16bit(true);
    emit::set_view_heap_limit(999_999);
    emit::set_view_title_limit(606_782);
    for name in ["branch","chain","badbase","badshift"]{
        let bytes=std::fs::read(format!("{name}.cdxil")).unwrap();
        let host=emit::translate(&bytes).unwrap();
        let digest=blake3::hash(&bytes).to_hex();
        let prefix=&digest[..16];
        std::fs::write(format!("captures/{prefix}.mesh.cdxil"),&bytes).unwrap();
        std::fs::write(format!("captures/{prefix}.mesh.dxil"),&host.dxil).unwrap();
    }
}
""")
    os.chdir(build)
    env = {k:v for k,v in os.environ.items() if not k.startswith('JAXE_')}
    env['JAXE_SHADER_OPT'] = '16712191'
    sp.run(['cargo', 'run', '--offline', '--locked', '--quiet', '-p', 'jaxe-shader',
            '--example', 'synthetic_pairs', '--', work], check=True, env=env)
    captures = Path(work)/'captures'
    cmd = [sys.executable, '-B', here/'census.py', captures]
    expected = 'Mesh programs 4, admitted 2, unchanged 2'
    if row:
        cmd.append('--row')
        expected = ('No x/y constant 0, packet reaches w or later 0, declaration reaches w or later 0, '
                    'other host field 0, further checks failed 2\n' + expected)
    result = sp.check_output(cmd, text=True)
    if result.strip() != expected:
        raise ValueError('wrong census')
    print(result.strip())
    next(captures.glob('*.dxil')).write_bytes(b'invalid')
    rejected = sp.run(cmd, capture_output=True)
    if not rejected.returncode or rejected.stdout:
        raise ValueError('corrupt control accepted')
    print('Corrupt control rejected')
