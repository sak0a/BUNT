# Mesh programs with their outputs written twice, as now, and once (JAXE_MESH_ONCE), through AMD's own compiler for an
# RX 9070 XT (gfx1201). Nothing runs on the card. What counts is the group memory (LDS) each asks for.
# Three made-up programs lie here. Four of the title's come beside them by this, in the repository (they stay on this PC):
#   $env:JAXE_TEST_SHADER_CACHE='<cache>\created-shaders.bin'; $env:JAXE_TEST_MESH_ONCE_OUT='<this folder>'; $env:JAXE_MESH_WAVE32='1'
#   cargo test -p jaxe-shader --lib the_titles_mesh_programs -- --ignored --nocapture --test-threads=1
# Run in this folder:  .\rga.ps1
$tools = $env:AMD_TOOLS  # the folder with AMD's Radeon GPU Analyzer
$rga = (Get-ChildItem $tools -Recurse -Filter rga.exe | Select-Object -First 1).FullName
$dxc = (Get-ChildItem $tools -Recurse -Filter dxc.exe | Select-Object -First 1).FullName
$out = (New-Item -ItemType Directory -Force out).FullName
foreach ($once in Get-ChildItem *-once.dxil) {
    $p = $once.Name -replace '-once\.dxil$', ''
    if (-not (Test-Path "$p.rs.bin")) { & $dxc -nologo -T rootsig_1_1 -E RS "$PWD\$p.rs.hlsl" -Fo "$PWD\$p.rs.bin" }
    foreach ($q in 'twice', 'once') {
        & $rga -s dx12 -c gfx1201 --ms-blob "$PWD\$p-$q.dxil" --ps-blob "$PWD\$p.ps.dxil" --rs-bin "$PWD\$p.rs.bin" --isa "$out\$p-$q.isa.txt" -a "$out\$p-$q.stats.txt" *> "$out\$p-$q.log"
        "== $p $q"; Get-ChildItem $out -Filter "*$p-$q.stats*" | Where-Object Name -match 'mesh|_ms' | Get-Content
    }
}
"(No figures: see out\*.log. The stage may have another name there: Get-ChildItem out)"
