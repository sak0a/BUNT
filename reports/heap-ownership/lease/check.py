"""Build a sealed direct draw in a fresh copy of the #67 prefix adapter."""
import argparse
import hashlib
from pathlib import Path
import shutil
import subprocess as sp
import tempfile

HERE = Path(__file__).resolve().parent
ABI = b"BUNT_PIXEL_METADATA_V2 t1 space8 R32G32_UINT 1024 stride shift\n"
PS = "311c9250b29a44d994f86f1348cce0a120f3f8f376fb359463efb4a042bace53"


def prepare(tree: Path, prefix_output: Path, work: Path) -> None:
    kit = tree.resolve()/'reports/city-bindings'
    path = prefix_output.resolve()/'amd/paired/w64-masked-0.dxil'
    # Do not accept a replacement by name, reflection or matching sidecar.
    data = path.read_bytes()
    if hashlib.sha256(data).hexdigest() != PS or path.with_suffix('.abi').read_bytes() != ABI:
        raise ValueError('only the exact reviewed AMD 10-bit masked fixture is supported')
    work.mkdir(parents=True, exist_ok=True)
    if any(work.iterdir()):
        raise ValueError('use empty scratch outside the checkout')
    for name in ('adapter.rs','d3d12.rs','Cargo.toml','exercise.rs','producer.rs'):
        shutil.copyfile(kit/'pixel_host'/name, work/name)
    sp.run(['git','apply','--whitespace=error',kit/'prefix_host/prefix.patch'],cwd=work,check=True)
    (work/'admitted.dxil').write_bytes(data)
    for name in ('owner.rs','owned.rs','lifetime.rs','draw.hlsl'):
        shutil.copyfile(HERE/name,work/name)
    with (work/'adapter.rs').open('a') as f:
        f.write('\nmod owner;\n#[cfg(test)]\nmod lifetime;\n')
    with (work/'d3d12.rs').open('a') as f:
        f.write('\n#[path = "owned.rs"]\npub mod owned;\n')
    toml = work/'Cargo.toml'
    toml.write_text(toml.read_text().replace('"Win32_Graphics_Direct3D12"',
        '"Win32_Graphics_Direct3D12", "Win32_Graphics_Direct3D"'))
    for profile,entry,out in [('rootsig_1_1','ROOT','owned.root'),('vs_6_6','main','owned.vs')]:
        sp.run(['dxc','-T',profile,'-E',entry,'draw.hlsl','-Fo',out],cwd=work,check=True)
    # Compatibility checks alone allow offsets outside the 1025-slot heap.
    # Fail closed on changes to the complete serialized layout or companion VS.
    for binary, expected in (
        ("owned.root","c3981589c1845497364ba547587ad3c61b8bb33da003128b85ce9da254bfaa1b"),
        ("owned.vs","af7fb5e099d390d6c8eb12bc321a8ed5be5c890b6f4137e0395f274b92e90d8e"),
    ):
        if hashlib.sha256((work/binary).read_bytes()).hexdigest() != expected:
            raise ValueError(f"unreviewed companion {binary}")
    for name in ('admitted.dxil','owned.vs'):
        sp.run(['dxv',name],cwd=work,check=True,stdout=sp.PIPE)
    # This gates the root constants and table registers against the actual PS.
    # No D3D12 runtime is involved.
    for name in ('admitted.dxil','owned.vs'):
        sp.run(['dxc','-dumpbin','-verifyrootsignature','owned.root',name],cwd=work,check=True)
    mutant = (work/'draw.hlsl').read_text().replace('SRV(t1,space=8','SRV(t0,space=8')
    (work/'wrong.hlsl').write_text(mutant)
    sp.run(['dxc','-T','rootsig_1_1','-E','ROOT','wrong.hlsl','-Fo','wrong.root'],cwd=work,check=True)
    result = sp.run(['dxc','-dumpbin','-verifyrootsignature','wrong.root','admitted.dxil'],cwd=work,capture_output=True)
    if not result.returncode:
        raise ValueError('incorrect t0 table unexpectedly accepted')


def run(tree, prefix_output, work):
    prepare(tree, prefix_output, work)
    sp.run(['rustc','--edition=2024','--test','adapter.rs','-O','-Dwarnings','-o','tests'],cwd=work,check=True)
    sp.run(['./tests'], cwd=work,check=True)
    sp.run(['cargo','check','--offline','--target','x86_64-pc-windows-msvc'],cwd=work,check=True)
    # The public draw boundary accepts owned CPU words only. A descriptor
    # heap, borrowed resource or allocator cannot be injected into it.
    examples = work/'examples'
    examples.mkdir()
    example = examples/'foreign.rs'
    example.write_text("""use bunt_pixel_host::d3d12::owned::Trial;
use windows::Win32::Graphics::Direct3D12::ID3D12Resource;
fn invalid(probe: &mut Trial, foreign: ID3D12Resource) {
    let _ = probe.submit_raw(vec![Some((4,0,foreign))], [0;4], 0);
    let _ = &probe.adapter;
}
fn main() {}
""")
    rejected = sp.run(['cargo','check','--offline','--target','x86_64-pc-windows-msvc',
                       '--example','foreign'],cwd=work,capture_output=True,text=True)
    if not rejected.returncode or not all(msg in rejected.stderr for msg in (
            'E0308','ID3D12Resource','Box<[u32]>','E0616','adapter')):
        raise RuntimeError(rejected.stderr)
    print('PASS foreign COM resource and direct adapter access rejected by Rust')
    print('Private owner MSVC Rust typecheck passed. Hardware execution untested.')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('checkout',type=Path)
    parser.add_argument('prefix_output',type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix='bunt-private-') as tmp:
        run(args.checkout,args.prefix_output,Path(tmp))
