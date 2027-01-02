# 34fb51b8a0312e82: which place of the tight text parts from today's on the card? Each trial is the tight text with one place
# put as today's text has it, `all` with the four. From the repository root, after `cargo build --locked --release -p bunt-engine`,
# with target\tight.exe and the saved scenes (see the head of tools\compare_tight_shaders.cpp):
#   .\trial.ps1 -Dxc <dxc.exe>
param([string]$Dxc = $env:DXC, [string]$Tool = 'target\tight.exe', [string]$Scenes = 'target\tight\scenes\34fb51b8a0312e82')
$hash = '34fb51b8a0312e82'
$out = (New-Item -ItemType Directory -Force target\tight\trial).FullName
$today = "target\shader-replace\fast-cs\$hash.compute.dxil"
$texts = [ordered]@{ now = "shaders\replace\tight\$hash.compute.hlsl" }
foreach ($name in 'fit', 'occlusion', 'roughness', 'weight', 'all') { $texts[$name] = "$PSScriptRoot\$name.hlsl" }
foreach ($name in $texts.Keys) {
    & $Dxc -nologo -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -I shaders\replace $texts[$name] -Fo "$out\$name.dxil"
    if ($LASTEXITCODE) { throw "$name does not compile" }
    $lines = & $Tool $Scenes $today "$out\$name.dxil" --no-time
    $lines | Set-Content "$out\$name.txt"
    # A line: ok|BAD output VkFormat n values n differ n most steps n. The scene's name stands above its lines.
    $differ = 0; $scene = ''; $found = [ordered]@{}; $outputs = [ordered]@{}
    foreach ($line in $lines) {
        if ($line -match '^\S+$') { $scene = $line }
        if ($line -match '^\s+(ok|BAD)\s+(\S+)\s+VkFormat.*differ\s+(\d+)' -and [int]$Matches[3]) {
            $differ += [int]$Matches[3]; $found[$scene] += [int]$Matches[3]; $outputs[$Matches[2]] += [int]$Matches[3]
        }
    }
    '{0,-10} {1,6} values differ in {2,2} scenes: {3}' -f $name, $differ, $found.Count, (($outputs.GetEnumerator() | ForEach-Object { "$($_.Key) $($_.Value)" }) -join ', ')
    '           ' + (($found.GetEnumerator() | ForEach-Object { "$($_.Key) $($_.Value)" }) -join ', ')
}
