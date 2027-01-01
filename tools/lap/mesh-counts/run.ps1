# What a mesh program wins by naming its own counts, on this card and without the game (bench.cpp says more). Two minutes.
# In an x64 Visual Studio developer shell, in this folder, with no game running:  .\run.ps1
# $env:DXC names the compiler, else the one on the path.
$ErrorActionPreference = 'Stop'
$dxc = if ($env:DXC) { $env:DXC } else { 'dxc' }
$out = (New-Item -ItemType Directory -Force "$PSScriptRoot\..\..\..\target\mesh-counts").FullName
foreach ($rows in 6, 14) {
    foreach ($reads in 2, 4) {
        foreach ($form in 0..3) {
            & $dxc -nologo -T ms_6_6 -E mesh -HV 2021 -O3 -Qstrip_reflect -D FORM=$form -D ROWS=$rows -D READS=$reads "$PSScriptRoot\mesh.hlsl" -Fo "$out\mesh$form-$rows-$reads.dxil"
            if ($LASTEXITCODE) { throw "dxc: mesh $form $rows $reads" }
        }
    }
    & $dxc -nologo -T ps_6_6 -E pixel -HV 2021 -O3 -Qstrip_reflect -D FORM=0 -D ROWS=$rows -D READS=2 "$PSScriptRoot\mesh.hlsl" -Fo "$out\pixel-$rows.dxil"
    if ($LASTEXITCODE) { throw "dxc: pixel $rows" }
}
cl /nologo /std:c++17 /EHsc /O2 "/Fo$out\bench.obj" "/Fe$out\bench.exe" "$PSScriptRoot\bench.cpp" d3d12.lib dxgi.lib
if ($LASTEXITCODE) { throw 'cl' }
& "$out\bench.exe" $out @args
