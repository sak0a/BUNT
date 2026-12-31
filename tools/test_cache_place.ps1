# BUNT Classic: Fix Shaders and Shader Cache Folder only touch a shader cache, whatever CacheDir in jaxe.ini names. All
# folders are made up. launcher/src-tauri/src/shaders/cache.rs has the same tests for BUNT.exe. Runs on every system.
param([string]$Launcher = "$PSScriptRoot\..\release\jaxe.ps1")
$ErrorActionPreference = 'Stop'
$errors = $null
$ast = [Management.Automation.Language.Parser]::ParseFile((Resolve-Path $Launcher), [ref]$null, [ref]$errors)
if ($errors) { throw $errors[0] }
$windowsPc = [IO.Path]::DirectorySeparatorChar -eq '\'
# .NET takes a backslash for a part of a name where the separator is another one. Patterns keep theirs.
function Get-Portable([string]$text) {
    if ($windowsPc) { return $text }
    $text.Replace("'\'", "'/'").Replace('jaxe\', 'jaxe/').Replace('cache\', 'cache/').Replace('pipelines\', 'pipelines/')
}
foreach ($name in 'Test-ShaderCache', 'Test-CacheMovable', 'Reset-Shaders', 'Merge-Tree', 'Test-CacheOverlap') {
    $node = $ast.Find({ param($n) $n -is [Management.Automation.Language.FunctionDefinitionAst] -and $n.Name -eq $name }, $true)
    if (!$node) { throw "$name is not there" }
    . ([scriptblock]::Create((Get-Portable $node.Extent.Text)))
}
$picker = $ast.Find({ param($n)
    $n -is [Management.Automation.Language.CommandAst] -and $n.GetCommandName() -eq 'Add-Tool' -and $n.CommandElements[3].Value -eq 'Shader Cache Folder'
}, $true).CommandElements[-1].ScriptBlock.GetScriptBlock()
function Get-Process { }
function Read-Form { }
function Save-Settings { $script:saved++ }
function Update-Status { }
function Select-Folder { "$top/new" }
function TL($key, $english) { $english }
function Show-Msg($text) { $script:said = "$text" }
function Assert-Same($expected, $real, $case) { if ("$expected" -cne "$real") { throw "${case}: expected [$expected], got [$real]" } }
function New-Files($files) {
    foreach ($file in $files) { $path = "$top/$file"; [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($path)); [IO.File]::WriteAllText($path, 'x') }
}
function New-Link($at, $to) { [void](New-Item -ItemType $(if ($windowsPc) { 'Junction' } else { 'SymbolicLink' }) "$top/$at" -Target "$top/$to") }
function Get-Left { @(Get-ChildItem -LiteralPath $top -Recurse -File -Force | ForEach-Object { $_.FullName.Substring($top.Length + 1).Replace('\', '/') } | Sort-Object) -join '; ' }
$local = $env:LOCALAPPDATA
$top = [IO.Path]::GetFullPath((Join-Path ([IO.Path]::GetTempPath()) ('bunt-place-' + [guid]::NewGuid().ToString('N'))))
$f = $null
try {
    $env:LOCALAPPDATA = "$top/local"; $Root = "$top/install"
    $made = 'pipelines/created-pipelines.bin', 'shaders/0a/one', 'dstorage/data.bin'
    New-Files 'drive/Games/a/game.exe', 'drive/GTA/GTA.exe', 'drive/Project/shaders/water.hlsl', 'drive/Photos/images/beach.jpg', 'drive/thesis.doc',
        'local/jaxe/data/7952987A/saves/x', 'install/jaxe.ps1'
    # The game has been played with each of them as its cache.
    $odd = 'drive/Games', 'drive/GTA', 'drive/Project', 'drive/Photos', 'local/jaxe/data'
    foreach ($folder in $odd) { New-Files ($made | ForEach-Object { "$folder/$_" }) }
    New-Link 'local/jaxe/cache' 'drive/Games'
    New-Link 'drive/jaxe-cache' 'drive/GTA'
    $before = Get-Left
    foreach ($folder in @($odd | ForEach-Object { "$top/$_" }) + "$top/drive", "$top/local/jaxe", "$top/local/jaxe/cache", "$top/drive/jaxe-cache", $top, 'cache', [IO.Path]::GetPathRoot($top)) {
        $Cache = $folder; $s = @{ CacheDir = $folder }
        foreach ($time in 1, 2) {
            foreach ($tool in 'Fix Shaders', 'Shader Cache Folder') {
                if ($folder -eq 'cache' -and $tool -eq 'Fix Shaders') { continue }
                $script:said = ''; $script:saved = 0
                if ($tool -eq 'Fix Shaders') { Reset-Shaders } else { & $picker }
                if ($script:said -notlike "$folder is not a folder for the shader cache alone*") {
                    # The new place is in the old one: that is refused before.
                    if ($tool -eq 'Fix Shaders' -or $script:said -notlike 'Choose a separate folder*') { throw "$tool with ${folder}: $($script:said)" }
                }
                Assert-Same "$before 0" "$(Get-Left) $($script:saved)" "$tool with $folder"
            }
        }
    }

    # Backups: only of a shader cache, only with a name of ours, and never the one just made.
    foreach ($folder in 'drive', 'local') { [IO.Directory]::Delete("$top/$folder", $true) }
    New-Files 'drive/jaxe-cache/shaders/0a/one', 'drive/cache-old-20250101-120000/shaders/0a/one', 'drive/cache-old-20250101-120000/pack-merged-1.txt',
        'drive/cache-old-20250102-120000/7952987A/saves/x', 'drive/cache-old-20250103-120000/shaders/0a/one', 'drive/cache-old-20250103-120000/game.exe',
        'drive/cache-old-mine/shaders/0a/one', 'elsewhere/shaders/0b/two'
    New-Link 'drive/cache-old-20250104-120000' 'elsewhere'
    $Cache = "$top/drive/jaxe-cache"
    Reset-Shaders
    # By the text, so that every system sorts alike.
    $left = @((Get-Left) -replace 'cache-old-20(?!25)[0-9]{6}-[0-9]{6}', 'cache-old-now' -split '; ')
    [Array]::Sort($left, [StringComparer]::Ordinal)
    Assert-Same ('drive/cache-old-20250102-120000/7952987A/saves/x; drive/cache-old-20250103-120000/game.exe; drive/cache-old-20250103-120000/shaders/0a/one; ' +
        'drive/cache-old-mine/shaders/0a/one; drive/cache-old-now/shaders/0a/one; elsewhere/shaders/0b/two; install/jaxe.ps1') ($left -join '; ') 'backups'

    # The places that the launchers give, whatever a newer engine keeps there.
    foreach ($folder in 'local/jaxe/cache', 'install/cache', 'drive/jaxe-cache') {
        New-Files "$folder/shaders/0a/one", "$folder/a-newer-part/x"
        $Cache = "$top/$folder"
        Reset-Shaders
        Assert-Same $false ([IO.Directory]::Exists($Cache)) "$folder is set aside"
        New-Files "$folder/shaders/0a/one", "$folder/a-newer-part/x"
        $script:saved = 0
        & $picker
        if ($folder -ne 'drive/jaxe-cache') { Assert-Same "1 False" "$($script:saved) $([IO.Directory]::Exists("$top/$folder"))" "$folder is moved" }
        [IO.Directory]::Delete("$top/new", $true)
    }
    # A cache with any name still works.
    $whole = $made + 'images/jaxe-image-0123456789abcdef.dll', 'pack-merged-1.txt', 'lists-taken.txt', 'bc7-rows-v1/1.bc7'
    foreach ($count in $whole.Count, $made.Count, 0) {
        [IO.Directory]::Delete("$top/drive", $true)
        [void][IO.Directory]::CreateDirectory("$top/drive/my own folder")
        if ($count) { New-Files ($whole[0..($count - 1)] | ForEach-Object { "drive/my own folder/$_" }) }
        $Cache = "$top/drive/my own folder"
        Reset-Shaders
        Assert-Same $false ([IO.Directory]::Exists($Cache)) 'set aside'
        Assert-Same $count @(Get-ChildItem -LiteralPath "$top/drive" -Recurse -File).Count 'files in the backup'
    }
} finally {
    $env:LOCALAPPDATA = $local
    if ([IO.Directory]::Exists($top)) { [IO.Directory]::Delete($top, $true) }
}
'PASS Fix Shaders and Shader Cache Folder only touch a shader cache'
