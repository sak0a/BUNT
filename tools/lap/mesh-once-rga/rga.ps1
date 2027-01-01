# Mesh programs with their outputs written twice, as now, and once (JAXE_MESH_ONCE), through AMD's own compiler for an
# RX 9070 XT (gfx1201). Nothing runs on the card. What counts is the group memory (LDS) each asks for.
# Four made-up programs lie here, made64-64w32 as made64-64 but with WaveSize(32), as JAXE_MESH_WAVE32=1 makes them.
# Four of the title's come beside them by this, in the repository (they stay on this PC):
#   $env:JAXE_TEST_SHADER_CACHE='<cache>\created-shaders.bin'; $env:JAXE_TEST_MESH_ONCE_OUT='<this folder>'; $env:JAXE_MESH_WAVE32='1'
#   cargo test -p jaxe-shader --lib the_titles_mesh_programs -- --ignored --nocapture --test-threads=1
# Run in this folder:  .\rga.ps1
$tools = $env:AMD_TOOLS  # the folder with AMD's Radeon GPU Analyzer
$rga = (Get-ChildItem $tools -Recurse -Filter rga.exe | Select-Object -First 1).FullName
$dxc = (Get-ChildItem $tools -Recurse -Filter dxc.exe | Select-Object -First 1).FullName
$out = (New-Item -ItemType Directory -Force out).FullName
# The state of the pipeline beside its programs: what the analyzer itself writes as a pattern (one target, triangles).
$state = "$out\state.gpso"
if (-not (Test-Path $state)) { & $rga -s dx12 --gpso-template $state | Out-Null }
foreach ($once in Get-ChildItem *-once.dxil) {
    $p = $once.Name -replace '-once\.dxil$', ''
    if (-not (Test-Path "$p.rs.bin")) { & $dxc -nologo -T rootsig_1_1 -E RS "$PWD\$p.rs.hlsl" -Fo "$PWD\$p.rs.bin" }
    foreach ($q in 'twice', 'once') {
        & $rga -s dx12 -c gfx1201 --ms-blob "$PWD\$p-$q.dxil" --ps-blob "$PWD\$p.ps.dxil" --rs-bin "$PWD\$p.rs.bin" --gpso $state --isa "$out\$p-$q.isa.txt" -a "$out\$p-$q.stats.txt" *> "$out\$p-$q.log"
        "== $p $q"; Get-ChildItem $out -Filter "*$p-$q.stats*" | Where-Object Name -match 'mesh|_ms' | Get-Content
    }
}
# Whether the asked width changes anything: the code of the one program with it and without.
foreach ($q in 'twice', 'once') {
    $code = foreach ($p in 'made64-64', 'made64-64w32') {
        (Get-ChildItem $out -Filter "*$p-$q.isa*" | Where-Object Name -match 'mesh|_ms' | Get-Content) -notmatch '^\s*(;|//|$)' -join "`n"
    }
    "WaveSize(32), ${q}: " + $(if (-not $code[0]) { 'no code found' } elseif ($code[0] -ceq $code[1]) { 'the same code without it' } else { 'other code' })
}
"(No figures: see out\*.log. The stage may have another name there: Get-ChildItem out)"
