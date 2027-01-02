# What the translator's next rules would find in the title's own programs (crates/jaxe-shader/src/emit/bitcode/opt/arms_census.rs).
# Nothing runs on the card, the game stays closed, and only counts by program hash are printed. In the repository:
#   .\tools\lap\shader-rules\run.ps1
# It takes the programs the game made on this PC, created-shaders.bin in the cache. -Shaders names other files of that kind.
# The build takes some minutes once, the count under two. All of it also goes to target\shader-rules.txt.
# -Views counts what is gone where a program is handed its views (JAXE_DIRECT_VIEWS, docs/rdna4-rendering.md) instead, to
# target\direct-views.txt, and writes the dearest programs in both forms into target\direct-views for AMD's compiler.
param([string[]]$Shaders, [switch]$Views)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot\..\..\..").Path
if (-not $Shaders) {
    # Where the engine keeps it (JAXE_CACHE_DIR), where the launcher does, and where it is by default.
    $at = @($env:JAXE_CACHE_DIR, "$env:LOCALAPPDATA\jaxe", "$env:LOCALAPPDATA\BUNT", "$root\release", "$root\cache") | Where-Object { $_ -and (Test-Path $_) }
    $Shaders = $at | ForEach-Object { Get-ChildItem $_ -Recurse -Depth 6 -Filter created-shaders.bin -ErrorAction SilentlyContinue } |
        Sort-Object Length -Descending | Select-Object -First 1 -ExpandProperty FullName
}
if (-not $Shaders) { throw 'No created-shaders.bin found. Name it: .\run.ps1 -Shaders <cache>\pipelines\created-shaders.bin' }
# As the launcher sets them for an RX 9000 (release\jaxe.ps1), and no other switch of the translator.
$switches = @{ JAXE_SHADER_OPT = '16716287'; JAXE_UNIFORM_LOADS = '1'; JAXE_JOIN_EDGES = '1'; JAXE_TEST_SHADER_CACHE = $Shaders -join [IO.Path]::PathSeparator }
$was = @{}
Get-ChildItem Env: | Where-Object Name -like 'JAXE_*' | ForEach-Object { $was[$_.Name] = $_.Value; Remove-Item "Env:$($_.Name)" }
$test, $name = if ($Views) { 'what_handing_views_over_removes', 'direct-views' } else { 'what_the_next_rules_would_find', 'shader-rules' }
if ($Views) {
    New-Item -ItemType Directory -Force "$root\target\direct-views" | Out-Null
    $switches.JAXE_TEST_ARMS_ONCE_OUT = "$root\target\direct-views"
}
$said = "$root\target\$name.txt"
try {
    foreach ($name in $switches.Keys) { Set-Item "Env:$name" $switches[$name] }
    Push-Location $root
    New-Item -ItemType Directory -Force target | Out-Null
    $ErrorActionPreference = 'Continue' # (cargo writes what it does to the other stream)
    cargo test --locked --release -p jaxe-shader --lib --config 'profile.release.lto=false' --config 'profile.release.codegen-units=16' $test -- --ignored --nocapture 2>$null |
        Where-Object { $_ -notmatch '^shader: ' } | Tee-Object $said
    if ($LASTEXITCODE) { throw 'The count did not end well. Without 2>$null in this script cargo says why.' }
} finally {
    Pop-Location
    Get-ChildItem Env: | Where-Object Name -like 'JAXE_*' | ForEach-Object { Remove-Item "Env:$($_.Name)" }
    foreach ($name in $was.Keys) { Set-Item "Env:$name" $was[$name] }
}
