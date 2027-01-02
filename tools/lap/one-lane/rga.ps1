# One small program of our own in three forms, through AMD's own compiler for the RX 9070 XT (gfx1201). Nothing runs on the
# card. In this folder, some seconds:
#   .\rga.ps1 -Rga <rga.exe of AMD's Radeon GPU Analyzer>
# What the forms are: in the head of one-lane.hlsl. If form 0 has no more instructions than form 1, AMD's compiler does not
# gather such an atomic twice, and there is nothing to save.
param([Parameter(Mandatory)][string]$Rga)
$out = New-Item -ItemType Directory -Force (Join-Path $PSScriptRoot 'out')
foreach ($q in 0, 1, 2) {
    $name = "one-lane-$q"
    & $Rga -s dx12 -c gfx1201 --cs-blob "$PSScriptRoot\$name.dxil" --rs-bin "$PSScriptRoot\one-lane.rs.bin" --isa "$out\$name.isa.txt" -a "$out\$name.stats.txt" *> "$out\$name.log"
    "== $name"
    Get-ChildItem $out -Filter "*$name.stats*" | Get-Content
    $lines = Get-ChildItem $out -Filter "*$name.isa*" | Get-Content | Where-Object { $_ -match '^\s+[sv]_|^\s+(buffer|image|ds)_' }
    "instructions: $(@($lines).Count)"
}
