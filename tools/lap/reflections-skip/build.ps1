# 34fb51b8a0312e82, the reflections over time: does a pixel without a reflection give its neighbour in the next frame what
# lies in memory there? Four forms of the text an RX 9000 runs: as it was (old) and as it is now (new), and each once more
# with loud green in every place the program leaves unwritten. From the repository root:
#   .\tools\lap\reflections-skip\build.ps1 -Dxc <dxc.exe>
# Then put one form in the place of the game folder's own, and the own one back afterwards:
#   copy target\reflections-skip\<form>.dxil <bin>\shader-replace\fast-cs\34fb51b8a0312e82.compute.dxil
# green-old should show green edges where reflections end (wet asphalt at a puddle, trim beside chrome) while the camera
# moves slowly sideways. green-new should show none. plain-old and plain-new are for the card's time of this program.
param([string]$Dxc = $env:DXC)
$ErrorActionPreference = 'Stop'
$out = (New-Item -ItemType Directory -Force target\reflections-skip).FullName
$texts = [ordered]@{ 'plain-new' = 'shaders\replace\fast-cs\34fb51b8a0312e82.compute.hlsl' }
foreach ($name in 'plain-old', 'green-old', 'green-new') { $texts[$name] = "$PSScriptRoot\$name.hlsl" }
foreach ($name in $texts.Keys) {
    & $Dxc -nologo -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -I shaders\replace\fast-cs $texts[$name] -Fo "$out\$name.dxil"
    if ($LASTEXITCODE) { throw "$name does not compile" }
    "$name $((Get-Item "$out\$name.dxil").Length) bytes"
}
