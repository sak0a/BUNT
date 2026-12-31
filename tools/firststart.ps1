# How much faster is Compile Shaders with more workers? Windows PowerShell or pwsh, on the PC with the card.
#   firststart.ps1 -Cache <a cache folder that was played with>                       only reads, seconds: what is there
#   firststart.ps1 -Cache <...> -Bin <folder of jaxe.exe> -Work <empty folder on D:>  the test: four passes, A B B A
# Close the game and the launchers for the test. The installation and the cache are only read. Everything of the test is
# below -Work: about the size of the bin folder and four times created-shaders.bin. AMD's driver keeps its files by the
# program's FILE NAME, so each pass is a copy of jaxe.exe with a name of its own and begins with an empty store. Those of
# jaxe.exe are not touched. -Count pipelines are taken from the whole list at even distances (0: all of them, long).
# What it prints has no user name and no path. The logs below -Work do.
param([Parameter(Mandatory)][string]$Cache, [string]$Bin, [string]$Work, [int]$Count = 12000, [string]$Play = '5', [string]$Held = 'auto', [string]$Known, [string]$Tag = 'w')
$ErrorActionPreference = 'Stop'
function Say([string]$text) {
    foreach ($place in $Work, $Cache, $Bin, $env:LOCALAPPDATA, $env:USERPROFILE) { if ("$place".Trim('\/').Length -gt 1) { $text = $text -replace [regex]::Escape($place.TrimEnd('\', '/')), '<path>' } }
    [Console]::Out.WriteLine(($text -replace '[A-Za-z]:\\[^\r\n"'']*', '<path>').TrimEnd())
}
trap { Say "STOPPED: $($_.Exception.Message)"; exit 1 }
$lists = Join-Path $Cache 'pipelines'
function Get-Lines([string]$name) { $path = Join-Path $lists $name; if ([IO.File]::Exists($path)) { @([IO.File]::ReadAllLines($path) | Where-Object { $_ }) } else { @() } }

# ---- What is there ----
foreach ($name in 'used-pipelines.txt', 'drawn-pipelines.txt', 'hot-pipelines.txt', 'quad-pipelines.txt') { Say ('{0,-22} {1,7} keys' -f $name, @(Get-Lines $name).Count) }
if ($Known) {
    $list = [Collections.Generic.HashSet[string]]::new([string[]][IO.File]::ReadAllLines((Resolve-Path -LiteralPath $Known).Path))
    $drawn = @(Get-Lines 'drawn-pipelines.txt')
    Say "Of $($drawn.Count) pipelines drawn on this PC, $(@($drawn | Where-Object { $list.Contains($_) }).Count) are among the $($list.Count) known ones"
}
if (!$Bin) { return }
if (!$Work) { throw '-Work is missing' }
$open = @(Get-Process | Where-Object { $_.Name -match '^(jaxe|BUNT)' } | ForEach-Object Name)
if ($open) { throw "Close the game and the launchers first. Still open: $(@($open | Sort-Object -Unique) -join ', ')" }
[void][IO.Directory]::CreateDirectory($Work)
if (@(Get-ChildItem -LiteralPath $Work -Force).Count) { throw '-Work must be empty' }
$Work = (Resolve-Path -LiteralPath $Work).Path; $Bin = (Resolve-Path -LiteralPath $Bin).Path; $lists = (Resolve-Path -LiteralPath $lists).Path
if ([IO.File]::Exists((Join-Path $Bin 'vulkan_radeon.dll'))) { throw 'The RADV pack lies beside the engine. This is a test of the DX12 driver.' }

# ---- The list, thinned out, and all its shaders ----
$bytes = [IO.File]::ReadAllBytes((Join-Path $lists 'created-pipelines.bin'))
$at = [Collections.Generic.List[int]]::new(); $i = 8
while ($i + 4 -le $bytes.Length) { $n = [BitConverter]::ToInt32($bytes, $i); if ($n -lt 0 -or $i + 4 + $n -gt $bytes.Length) { break }; $at.Add($i); $i += 4 + $n }
$all = $at.Count
$take = if ($Count -le 0 -or $Count -ge $all) { 0..($all - 1) } else { 0..($Count - 1) | ForEach-Object { [int][Math]::Floor([double]$_ * $all / $Count) } }
Say "$all pipelines in the list, $(@($take).Count) in each pass"
$thin = Join-Path $Work 'created-pipelines.bin'
$out = [IO.File]::Create($thin)
try { $out.Write($bytes, 0, 8); foreach ($k in $take) { $out.Write($bytes, $at[$k], 4 + [BitConverter]::ToInt32($bytes, $at[$k])) } } finally { $out.Dispose() }

function Read-Pass([string]$log) {
    $text = (Get-Content -LiteralPath "$log.log", "$log.err" -Raw) -join "`n" -replace "\x1b\[[0-9;]*m", ''
    $one = { param($pattern) $m = [regex]::Matches($text, $pattern) | Select-Object -Last 1; if ($m) { $m.Groups[1].Value } }
    $each = & $one 'create_without=([^\r\n]*?)(?= blob_mb=|\r|\n|$)'
    $n = 0; $ms = 0.0
    foreach ($m in [regex]::Matches("$each", '(\d+) in ([\d.]+) ms')) { $n += [int]$m.Groups[1].Value; $ms += [double]::Parse($m.Groups[2].Value, [Globalization.CultureInfo]::InvariantCulture) }
    [pscustomobject]@{
        Seconds = & $one 'done: \d+ pipeline jobs processed in ([\d.]+)s'
        Workers = & $one 'host pipeline workers: started.*?workers=(\d+)'
        InPlay = & $one 'host pipeline workers: started.*?in_play=(\d+)'
        Compiled = $n
        EachMs = if ($n) { [Math]::Round($ms / $n, 1) }
        AtOnce = $null
        DriverS = [Math]::Round($ms / 1000)
        Faults = [regex]::Matches($text, "driver's shader compiler faulted").Count
    }
}
$saved = @{}; Get-ChildItem env: | Where-Object Name -like 'JAXE_*' | ForEach-Object { $saved[$_.Name] = $_.Value; Remove-Item "env:$($_.Name)" }
try {
    $engine = Join-Path $Work 'bin'
    [void][IO.Directory]::CreateDirectory($engine)
    Get-ChildItem -LiteralPath $Bin -File | Where-Object Extension -eq '.dll' | Copy-Item -Destination $engine
    $agility = Join-Path $Bin 'D3D12'
    if ([IO.Directory]::Exists($agility)) { Copy-Item -LiteralPath $agility $engine -Recurse }
    $own = @((Join-Path $Bin 'shader-replace'), (Join-Path (Split-Path $Bin) 'shader-replace')) | Where-Object { [IO.Directory]::Exists($_) } | Select-Object -First 1
    $rows = foreach ($pass in 1..4) {
        $more = $pass -in 2, 3
        $name = "jaxe-$Tag$pass.exe"
        Copy-Item -LiteralPath (Join-Path $Bin 'jaxe.exe') (Join-Path $engine $name)
        $cacheDir = Join-Path $Work "cache$pass"; $dir = Join-Path $cacheDir 'pipelines'
        [void][IO.Directory]::CreateDirectory($dir)
        Copy-Item -LiteralPath $thin, (Join-Path $lists 'created-shaders.bin') $dir
        $env:JAXE_CACHE_DIR = $cacheDir; $env:JAXE_DATA_DIR = Join-Path $Work 'data'; $env:JAXE_KNOWN_VARIANTS = '0'
        if ($own) { $env:JAXE_SHADER_REPLACE = $own }
        $env:JAXE_PRELOAD_THREADS = $Play
        if ($more) { $env:JAXE_PRELOAD_THREADS_HELD = $Held } else { Remove-Item env:JAXE_PRELOAD_THREADS_HELD -ErrorAction SilentlyContinue }
        $log = Join-Path $Work "$pass"
        $p = Start-Process -FilePath (Join-Path $engine $name) -ArgumentList 'precompile' -WorkingDirectory $Work -PassThru -RedirectStandardOutput "$log.log" -RedirectStandardError "$log.err"
        [void]$p.Handle; $p.WaitForExit()
        $row = Read-Pass $log
        if ($p.ExitCode -ne 0 -or !$row.Seconds) { throw "NO RESULT: pass $pass ended with code $($p.ExitCode). See $pass.err and $pass.log below -Work" }
        if (!$row.Compiled) { throw "NO RESULT: the driver compiled nothing in pass $pass" }
        $row.AtOnce = [Math]::Round($row.DriverS / [double]::Parse($row.Seconds, [Globalization.CultureInfo]::InvariantCulture), 1)
        $row | Add-Member Pass $(if ($more) { "B$pass" } else { "A$pass" }) -PassThru
        Say "pass $pass of 4 done, $($row.Seconds) s"
        Start-Sleep -Seconds 20
    }
    Say ($rows | Select-Object Pass, Seconds, Workers, InPlay, Compiled, EachMs, DriverS, AtOnce, Faults | Format-Table -AutoSize | Out-String -Width 200)
    $s = $rows | ForEach-Object { [double]::Parse($_.Seconds, [Globalization.CultureInfo]::InvariantCulture) }
    $first = 100 * (1 - $s[1] / $s[0]); $second = 100 * (1 - $s[2] / $s[3])
    Say ('Shorter with more workers: {0:0.0} % in the first pair, {1:0.0} % in the second. Repeats: A {2:0.0} %, B {3:0.0} % apart' -f $first, $second, (100 * [Math]::Abs($s[3] / $s[0] - 1)), (100 * [Math]::Abs($s[2] / $s[1] - 1)))
    if (@($rows.Compiled | Sort-Object -Unique).Count -gt 1) { Say 'The passes compiled a different number of pipelines, so compare EachMs and AtOnce, not only the seconds.' }
    if (($rows | Measure-Object Faults -Sum).Sum) { Say "FAULTS of the driver's compiler: this decides against it." }
    elseif ([int]$rows[1].Workers -le [int]$rows[0].Workers) { Say 'NO RESULT: B had no more workers. The engine does not know the switch.' }
    elseif ($first -ge 15 -and $second -ge 15) { Say 'CONFIRMED: at least 15 % shorter in both pairs' } else { Say 'NOT CONFIRMED: less than 15 % in one pair' }
} finally {
    Get-ChildItem env: | Where-Object Name -like 'JAXE_*' | ForEach-Object { Remove-Item "env:$($_.Name)" }
    foreach ($k in $saved.Keys) { Set-Item "env:$k" $saved[$k] }
}
