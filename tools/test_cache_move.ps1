# BUNT Classic: a cache that moves with a file in use. Nothing is lost, Play goes on, the window comes back and the cache
# is whole in one folder. All folders are made up. launcher/src-tauri/src/shaders has the same tests for BUNT.exe. Runs
# on every system: Windows holds the file open, the others have a Move-Item that refuses it.
param([string]$Launcher = "$PSScriptRoot\..\release\jaxe.ps1")
$ErrorActionPreference = 'Stop'
$errors = $null
$ast = [Management.Automation.Language.Parser]::ParseFile((Resolve-Path $Launcher), [ref]$null, [ref]$errors)
if ($errors) { throw $errors[0] }
$windowsPc = [IO.Path]::DirectorySeparatorChar -eq '\'
function Get-Portable([string]$text) {
    if ($windowsPc) { return $text }
    $text.Replace("'\'", "'/'").Replace('jaxe\', 'jaxe/').Replace('cache\', 'cache/').Replace('pipelines\', 'pipelines/')
}
foreach ($name in 'Test-ShaderCache', 'Test-OwnCachePlace', 'Test-CacheMovable', 'Merge-Tree', 'Test-CacheOverlap', 'Initialize-Cache') {
    $node = $ast.Find({ param($n) $n -is [Management.Automation.Language.FunctionDefinitionAst] -and $n.Name -eq $name }, $true)
    if (!$node) { throw "$name is not there" }
    . ([scriptblock]::Create((Get-Portable $node.Extent.Text)))
}
$picker = $ast.Find({ param($n)
    $n -is [Management.Automation.Language.CommandAst] -and $n.GetCommandName() -eq 'Add-Tool' -and $n.CommandElements[3].Value -eq 'Shader Cache Folder'
}, $true).CommandElements[-1].ScriptBlock.GetScriptBlock()
function Get-Process { }
function Read-Form { }
function Import-PipelineHistory { }
function Save-Settings { $script:saved++ }
function Update-Status { }
function Select-Folder { "$top/picked" }
function TL($key, $english) { $english }
function Show-Msg($text) { $script:said = "$text" }
if (!$windowsPc) {
    # As Windows: neither the file nor a folder above it moves.
    function Move-Item {
        param([string]$LiteralPath, [string]$Destination, $ErrorAction)
        if ($script:stuck -and ($script:stuck + '/').StartsWith($LiteralPath.TrimEnd('/') + '/')) { throw [IO.IOException]::new("$LiteralPath is in use") }
        Microsoft.PowerShell.Management\Move-Item -LiteralPath $LiteralPath $Destination
    }
}
function Assert-Same($expected, $real, $case) { if ("$expected" -cne "$real") { throw "${case}: expected [$expected], got [$real]" } }
function New-Files($files) {
    foreach ($file in $files) { $path = "$top/$file"; [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($path)); [IO.File]::WriteAllText($path, $file) }
}
function Get-Left {
    $files = @(Get-ChildItem -LiteralPath $top -Recurse -File -Force | ForEach-Object { $_.FullName.Substring($top.Length + 1).Replace('\', '/') })
    [Array]::Sort($files, [StringComparer]::Ordinal)
    $files -join '; '
}
function Lock-File([string]$file) {
    $script:stuck = [IO.Path]::GetFullPath("$top/$file")
    if ($windowsPc) { $script:handle = [IO.File]::Open($script:stuck, 'Open', 'Read', 'None') }
}
function Unlock-File { $script:stuck = $null; if ($script:handle) { $script:handle.Dispose(); $script:handle = $null } }
# A window that counts how often it went and came back.
$f = [pscustomobject]@{ Hidden = 0 }
$f | Add-Member ScriptMethod Hide { $this.Hidden++ }
$f | Add-Member ScriptMethod Show { $this.Hidden-- }
$local = $env:LOCALAPPDATA
$top = [IO.Path]::GetFullPath((Join-Path ([IO.Path]::GetTempPath()) ('bunt-move-' + [guid]::NewGuid().ToString('N'))))
$Version = '1.2.3'
$saved = 0
try {
    $env:LOCALAPPDATA = "$top/local"; $Root = "$top/install"
    $parts = 'images/jaxe-image-0123456789abcdef.dll', 'pipelines/created-pipelines.bin', 'shaders/0a/one', 'shaders/0b/two', 'shaders/0c/three'

    # Play, with the cache of an older install.
    New-Files (@($parts | ForEach-Object { "install/cache/$_" }) + 'local/jaxe/cache/shaders/0a/other')
    $Cache = "$top/local/jaxe/cache"; $s = @{ CacheDir = '' }
    Lock-File 'install/cache/shaders/0b/two'
    try { Initialize-Cache } catch { throw "Play ends over a file in use: $_" }
    Assert-Same 0 $f.Hidden 'the window after Play'
    Assert-Same ('install/cache/shaders/0b/two; local/jaxe/cache/images/jaxe-image-0123456789abcdef.dll; local/jaxe/cache/pipelines/created-pipelines.bin; ' +
        'local/jaxe/cache/shaders/0a/one; local/jaxe/cache/shaders/0a/other; local/jaxe/cache/shaders/0c/three') (Get-Left) 'with a file in use'
    Unlock-File
    Initialize-Cache
    Assert-Same $false ([IO.Directory]::Exists("$top/install/cache")) 'the old folder at the next start'
    Assert-Same 'install/cache/shaders/0b/two' ([IO.File]::ReadAllText("$Cache/shaders/0b/two")) 'the file at the next start'
    'PASS Play goes on without a file in use, and brings it at the next start'

    # What is there twice stays as it is in the folder that is used. A folder never goes for a file with its name.
    New-Files 'install/cache/shaders/0a/one', 'install/cache/shaders/0d', 'local/jaxe/cache/shaders/0d/four', 'install/cache/shaders/0e/five', 'local/jaxe/cache/shaders/0e'
    Initialize-Cache
    Assert-Same 'install/cache/shaders/0d; install/cache/shaders/0e/five' ((Get-Left) -split '; ' -like 'install/*' -join '; ') 'a file and a folder of one name'
    Assert-Same 'install/cache/shaders/0a/one' ([IO.File]::ReadAllText("$Cache/shaders/0a/one")) 'the file that is used'
    'PASS nothing goes that the other folder does not have'

    # The tool Shader Cache Folder.
    [IO.Directory]::Delete($top, $true)
    New-Files ($parts | ForEach-Object { "local/jaxe/cache/$_" })
    $before = Get-Left
    $Cache = "$top/local/jaxe/cache"
    Lock-File 'local/jaxe/cache/shaders/0b/two'
    try { & $picker } catch { throw "The tool ends with an error: $_" }
    Assert-Same "$before 0 0 $top/local/jaxe/cache" "$(Get-Left) $saved $($f.Hidden) $Cache" 'the tool with a file in use'
    Assert-Same $true ($said -like '*It stays where it was.') "the answer: $said"
    # A folder that had something before does not come back with it. But the player is told where the rest is.
    New-Files 'picked/jaxe-cache/shaders/0f/six'
    & $picker
    Assert-Same "0 0 $top/local/jaxe/cache" "$saved $($f.Hidden) $Cache" 'the tool with a folder that was there'
    Assert-Same $true ($said -like "*$top*jaxe-cache*") "the answer: $said"
    Assert-Same ($parts.Count + 1) @((Get-Left) -split '; ').Count 'files after that'
    Unlock-File
    & $picker
    Assert-Same "$(@($parts) + 'shaders/0f/six' | ForEach-Object { "picked/jaxe-cache/$_" }) 1" "$((Get-Left) -split '; ') $saved" 'the tool once the file is free'
    Assert-Same $s.CacheDir $Cache 'the setting'
    'PASS the tool leaves one whole cache, or says where the rest is'
} finally {
    Unlock-File
    $env:LOCALAPPDATA = $local
    if ([IO.Directory]::Exists($top)) { [IO.Directory]::Delete($top, $true) }
}
