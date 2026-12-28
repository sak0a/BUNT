"""Extract and run the actual GPU binder, Sent cache and shader codecs on Linux."""
from pathlib import Path
import subprocess as sp
import sys
kit = Path(__file__).resolve().parent
row = sys.argv[1:2] == ["--row"]
if row:
    sys.argv.pop(1)
src, out = [Path(p).resolve() for p in sys.argv[1:3]]
out.mkdir(exist_ok=False, parents=True)
def section(s, low, high):
    i = s.index(low)
    return s[i:s.index(high, i)]
def item(s, key):
    return section(s, key, '\n}')+'\n}\n'
def method(s, key):
    return section(s, key, '\n    }')+'\n    }\n'
def run(*a, **kwargs):
    return sp.run(a, cwd=out, check=True, **kwargs)
gpu = Path('crates/jaxe-gpu')
for name in ['Cargo.toml', 'src/shader_cache.rs', 'src/draw.rs', 'src/shader_replace.rs', 'src/pipeline/host.rs']:
    p = gpu / name
    (out/p).parent.mkdir(exist_ok=True, parents=True)
    (out/p).write_bytes((src/p).read_bytes())
run('git','apply',kit/'host.patch')
if row:
    run('git','apply','--include=crates/jaxe-gpu/*',kit.parent/'mesh_row/row.patch')
shader = src/'crates/jaxe-shader/src'
emit = shader/'emit'
d = (out/gpu/'src/draw.rs').read_text()
base = (src/gpu/'src/draw.rs').read_text()
c = (out/gpu/'src/shader_cache.rs').read_text()
m = (emit/'mod.rs').read_text()
n = (shader/'native.rs').read_text()
stub = (kit/'fixture.rs').read_text()
if row:
    stub = stub[:stub.index('#[cfg(feature = "city-root-predecode")]\nfn main()')]
    stub = stub.replace('n == 8 || n == 4','n == 16 || n == 8 || n == 4')
    stub = stub.replace('mesh_fields: bool', 'mesh_source: Option<usize>')
    stub = stub.replace('mesh_fields: mesh_fields(host)', 'mesh_source: mesh_source(host)')
    stub += (kit.parent/'mesh_row/bind.rs').read_text()
def rust_struct(s, name):
    return '#[derive(Debug,Clone,PartialEq)]\n'+item(s,'pub struct '+name+' {')
types = ''
for name in ['RootType', 'HwStage']:
    types += '#[derive(Debug,Clone,Copy,PartialEq,Eq)]\n'+item(n, 'pub enum '+name+' {')
types += 'pub mod resource {'+rust_struct((shader/'resource.rs').read_text(),'RootIndexedView')+'}\nuse resource::RootIndexedView;\n'
types += 'pub mod emit {use super::*;\n'
types += section((emit/'shader.rs').read_text(),'pub const USER_VIEW_BIAS:', ';')+';\n'
types += '''pub const USER_MESH_SLOT:u32=0x10a;
pub const USER_MESH_ORIGIN:u32=0x10b;
pub const MESH_PREDECODE:bool=cfg!(any(feature="city-root-predecode",shader_only));
'''
for t in ['MeshEmu','MeshOutput']:
    types += rust_struct((emit/'mesh_emu.rs').read_text(), t)
types += rust_struct((emit/'sampler.rs').read_text(),'StaticSampler')
types += rust_struct(m,'HostShader')+'#[derive(Copy)]\n'+rust_struct(m,'UserData')
types += 'impl HostShader {'+method(m,'    pub fn user_data_dwords(')+'}\n}\nuse emit::*;\n'
codec = c[c.index('// Reject enabling just the producer'):]
roots = section(d,'#[cfg(feature = "city-root-predecode")]\n#[inline]\nfn mesh_address','static REC_PARTS')
sent = section(d,'/// A kind of root argument a bind sends','    /// Sets the view at address')+method(d,'    unsafe fn constants(')+'}\n'
roots += item(d,'fn set(roots:')+sent
for marker, content in [('TYPES',types),('CODEC',codec),('ROOTS',roots),
    ('METHODS',''.join(method(d,k) for k in ['    fn roots(', '    fn roots_ref(', '    pub(crate) fn set_constants(', '    fn user_value('])),
    ('OLDHOST',section(base,'        if kind != USER_VIEW_ADDRESS && kind != USER_VIEW_ADDRESS + 1 {','        // The title address of the buffer view')),
    ('LEGACY',section(base,'            if let Some((param, dwords)) = stage.user_data {','            self.scratch.made = made;')),
    ('BIND',section(d,'            if let Some((param, dwords)) = stage.user_data {','            self.scratch.made = made;')),
    ('REPLACEMENT',section((out/gpu/'src/shader_replace.rs').read_text(),'    let mut with = host.clone();\n    // Only the translated DXIL','    for v in views {'))]:
    assert stub.count('// +'+marker)==1
    stub=stub.replace('// +'+marker, content)
(out/'main.rs').write_text(stub)
flags=['rustc','--edition=2024','-O','main.rs']
run(*flags,'--cfg','feature="city-root-predecode"','-o','enabled')
emitted = []
for arg in sys.argv[3:]:
    packets = sorted(Path(arg).resolve().glob('*.words'))
    if not packets:
        raise ValueError(f'no emitted words in {arg}')
    emitted.extend(packets)
run(out/'enabled', *emitted)
if emitted:
    marker = 'Other(267)' if row else 'Other(266)'
    marked = sum(marker in p.read_text() for p in emitted)
    print(f'emitted DXIL + user data through codec and packet capture: {marked} candidates and {len(emitted)-marked} controls')
run(*flags,'-o','disabled')
run(out/'disabled')
bad=sp.run([*flags,'--cfg','shader_only','-o','bad'],cwd=out,capture_output=True,text=True)
if not (bad.returncode and 'E0080' in bad.stderr and 'MESH_PREDECODE' in bad.stderr):
    raise RuntimeError('shader-only build was not rejected by the host assertion')
print('shader-only compile rejected')
