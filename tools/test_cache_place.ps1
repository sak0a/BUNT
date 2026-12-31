# BUNT Classic: Fix Shaders and Shader Cache Folder only touch a shader cache, whatever CacheDir in jaxe.ini names, and
# only a backup with the launcher's mark is ever deleted. All folders are made up. launcher/src-tauri/src/shaders/cache.rs
# has the same tests for BUNT.exe. Runs on every system.
param([string]$Launcher = "$PSScriptRoot\..\release\jaxe.ps1")
$ErrorActionPreference = 'Stop'
$errors = $null
$ast = [Management.Automation.Language.Parser]::ParseFile((Resolve-Path $Launcher), [ref]$null, [ref]$errors)
if ($errors) { throw $errors[0] }
$windowsPc = [IO.Path]::DirectorySeparatorChar -eq '\'
# .NET takes a backslash for a part of a name where the separator is another one. Patterns keep theirs.
function Get-Portable([string]$text) {
    if ($windowsPc) { return $text }
    $text.Replace("'\'", "'/'").Replace('jaxe\', 'jaxe/').Replace('BUNT\', 'BUNT/').Replace('cache\', 'cache/').Replace('pipelines\', 'pipelines/')
}
foreach ($name in 'Get-DataHome', 'Test-DeadLink', 'Set-OwnCache', 'Test-ShaderCache', 'Test-OwnCachePlace', 'Test-CacheMovable', 'Reset-Shaders', 'Merge-Tree', 'Test-CacheOverlap') {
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
# A second passes with each look at the clock.
$script:clock = [DateTime]'2026-01-01'
function Get-Date($Format) { $script:clock = $script:clock.AddSeconds(1); $script:clock.ToString($Format) }
function Assert-Same($expected, $real, $case) { if ("$expected" -cne "$real") { throw "${case}: expected [$expected], got [$real]" } }
function New-Files($files) {
    foreach ($file in $files) { $path = "$top/$file"; [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($path)); [IO.File]::WriteAllText($path, 'x') }
}
function New-Link($at, $to) {
    [void][IO.Directory]::CreateDirectory("$top/$to"); [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName("$top/$at"))
    [void](New-Item -ItemType $(if ($windowsPc) { 'Junction' } else { 'SymbolicLink' }) "$top/$at" -Target "$top/$to")
}
# By the text, so that every system sorts alike.
function Get-Left($folder = $top) {
    $files = @(Get-ChildItem -LiteralPath $folder -Recurse -File -Force | ForEach-Object { $_.FullName.Substring($top.Length + 1).Replace('\', '/') } | Select-Object -Unique)
    [Array]::Sort($files, [StringComparer]::Ordinal)
    $files -join '; '
}
# Windows PowerShell cannot delete a tree with a junction in it: the links go first.
function Remove-Tree([string]$folder) {
    if (![IO.Directory]::Exists($folder)) { return }
    foreach ($dir in [IO.Directory]::GetDirectories($folder)) {
        if ([IO.File]::GetAttributes($dir) -band [IO.FileAttributes]::ReparsePoint) { [IO.Directory]::Delete($dir) } else { Remove-Tree $dir }
    }
    [IO.Directory]::Delete($folder, $true)
}
function Get-Backups([string]$folder) { @(Get-ChildItem -LiteralPath $folder -Directory -Force | Where-Object Name -match '^cache-old-[0-9]') }
$local = $env:LOCALAPPDATA
$top = [IO.Path]::GetFullPath((Join-Path ([IO.Path]::GetTempPath()) ('bunt-place-' + [guid]::NewGuid().ToString('N'))))
$f = $null
try {
    $env:LOCALAPPDATA = "$top/local"; $JaxeHome = "$top/local/jaxe"; $Root = "$top/install"
    $made = 'pipelines/created-pipelines.bin', 'shaders/0a/one', 'dstorage/data.bin'
    New-Files 'drive/Games/a/game.exe', 'drive/GTA/GTA.exe', 'drive/Project/shaders/water.hlsl', 'drive/Photos/images/beach.jpg', 'drive/thesis.doc',
        'drive/Work/pipelines/deploy.yml', 'drive/Backup/dstorage/photos.zip', 'drive/Rows/bc7-rows-v1/table.csv',
        'local/jaxe/data/7952987A/saves/x', 'install/jaxe.ps1', 'install/cache-pack/shaders/0a/one'
    # The game has been played with each of them as its cache.
    $odd = 'drive/Games', 'drive/GTA', 'drive/Project', 'drive/Photos', 'drive/Work', 'drive/Backup', 'drive/Rows', 'local/jaxe/data'
    foreach ($folder in $odd) { New-Files ($made | ForEach-Object { "$folder/$_" }) }
    [void][IO.Directory]::CreateDirectory("$top/local/jaxe/mods")
    New-Link 'local/jaxe/cache' 'drive/Games'
    New-Link 'drive/jaxe-cache' 'drive/GTA'
    $before = Get-Left
    $odd = @($odd) + 'drive', 'local', 'local/jaxe', 'local/jaxe/mods', 'local/jaxe/cache', 'drive/jaxe-cache', 'install', 'install/cache-pack', 'drive/x/../Games/.', 'drive/Games/'
    foreach ($folder in @($odd | ForEach-Object { "$top/$_" }) + $top, 'cache', 'D:cache', [IO.Path]::GetPathRoot($top)) {
        $Cache = $folder; $s = @{ CacheDir = $folder }
        # As if it were there: Reset-Shaders looks for the folder first.
        if (![IO.Directory]::Exists($Cache)) { Assert-Same $false (Test-CacheMovable) $folder; continue }
        foreach ($tool in 'Fix Shaders', 'Shader Cache Folder', 'Fix Shaders') {
            $script:said = ''; $script:saved = 0
            if ($tool -eq 'Fix Shaders') { Reset-Shaders } else { & $picker }
            if ($script:said -notlike "$folder is not a folder for the shader cache alone*") {
                # The new place is in the old one: that is refused before.
                if ($tool -eq 'Fix Shaders' -or $script:said -notlike 'Choose a separate folder*') { throw "$tool with ${folder}: $($script:said)" }
            }
            Assert-Same "$before 0" "$(Get-Left) $($script:saved)" "$tool with $folder"
        }
    }

    # A folder with that name that has the install in it.
    New-Files 'drive/jaxe-cache/BUNT/jaxe.ps1'
    $keep = $Root; $Root = "$top/drive/jaxe-cache/BUNT"; $Cache = "$top/drive/jaxe-cache"
    Assert-Same $false (Test-CacheMovable) 'the install is in it'
    $Root = $keep

    # Backups: only one with the mark, which has the folder's name. One that somebody renamed or that an earlier version
    # made stays.
    foreach ($folder in 'drive', 'local') { Remove-Tree "$top/$folder" }
    New-Files 'drive/jaxe-cache/shaders/0a/one', 'elsewhere/shaders/0b/two'
    $s = @{ CacheDir = '' }; $Cache = "$top/drive/jaxe-cache"
    foreach ($name in 'cache-old-20250101-120000', 'cache-old-20250102-120000', 'cache-old-20250103-120000', 'cache-old-mine') { New-Files "drive/$name/shaders/0a/one" }
    foreach ($name in 'cache-old-20250101-120000', 'cache-old-20250103-120000', 'cache-old-mine') {
        [IO.File]::WriteAllText("$top/drive/$name/fix-shaders.txt", "Fix Shaders set this shader cache aside as cache-old-20250101-120000. The next one deletes this folder.`r`n")
    }
    New-Link 'drive/cache-old-20250101-120000/images' 'elsewhere'
    New-Link 'drive/cache-old-20250104-120000' 'elsewhere'
    Reset-Shaders
    $links = 'drive/cache-old-20250104-120000/shaders/0b/two; '
    $left = (Get-Left) -replace 'cache-old-2026[0-9]{4}-[0-9]{6}', 'cache-old-now' -replace $links
    Assert-Same ('drive/cache-old-20250102-120000/shaders/0a/one; drive/cache-old-20250103-120000/fix-shaders.txt; drive/cache-old-20250103-120000/shaders/0a/one; ' +
        'drive/cache-old-now/fix-shaders.txt; drive/cache-old-now/shaders/0a/one; drive/cache-old-mine/fix-shaders.txt; drive/cache-old-mine/shaders/0a/one; ' +
        'elsewhere/shaders/0b/two; install/cache-pack/shaders/0a/one; install/jaxe.ps1') $left 'backups'

    # Fix Shaders three times, with a game played in between: the place, what else is in it, whether it can be set aside,
    # and how many whole backups there are then. The engine writes minmax-equal-programs.txt for every card but a Radeon.
    $real = $made + 'images/jaxe-image-0123456789abcdef.dll', 'minmax-equal-programs.txt'
    foreach ($case in @(
        @('local/jaxe/cache', '', $true, 1), @('install/cache', 'desktop.ini', $true, 1), @('drive/jaxe-cache', 'pack-merged-1.txt.jaxe-part', $true, 1), @('install/picked/jaxe-cache', '', $true, 1),
        @('local/BUNT/cache', '', $true, 1), @('local/BUNT/mods', '', $false, 0),
        # Nothing is refused there. But what is not ours is not deleted.
        @('local/jaxe/cache', 'run.log', $true, 3), @('drive/jaxe-cache', 'thesis.doc', $true, 3), @('drive/jaxe-cache', 'pipelines/save.zip', $true, 3),
        # A folder by hand.
        @('drive/My Shaders', 'Thumbs.db', $true, 3), @('drive/Art', 'shaders/fa/mine.hlsl', $true, 3),
        @('drive/Work', 'pipelines/deploy.yml', $false, 0), @('drive/Backup', 'dstorage/photos.zip', $false, 0)
    )) {
        $place, $more, $works, $kept = $case
        foreach ($folder in 'drive', 'local') { Remove-Tree "$top/$folder" }
        $Cache = "$top/$place"
        if ($place -like 'local/BUNT*') { New-Files 'local/BUNT/data/x' }
        $files = @($real + $more | Where-Object { $_ } | ForEach-Object { "$place/$_" })
        foreach ($time in 1..3) {
            New-Files $files
            Reset-Shaders
            Assert-Same $works ($script:said -like 'Backed up the entire cache to *') "$place with [$more]: $($script:said)"
        }
        $backups = Get-Backups ([IO.Path]::GetDirectoryName($Cache))
        Assert-Same $kept $backups.Count "backups of $place with [$more]"
        foreach ($backup in $backups) {
            $marks = @(Get-ChildItem -LiteralPath $backup.FullName -Filter 'fix-shaders.txt').Count
            Assert-Same "$($files.Count) $([int]($kept -eq 1))" "$(@(Get-ChildItem -LiteralPath $backup.FullName -Recurse -File -Force).Count - $marks) $marks" "a backup of $place with [$more]"
            [IO.Directory]::Delete($backup.FullName, $true)
        }
        # The other tool agrees.
        New-Files $files
        $script:saved = 0
        & $picker
        Assert-Same "$([int]$works) $(!$works)" "$($script:saved) $([IO.Directory]::Exists("$top/$place"))" "$place with [$more] is moved"
        foreach ($folder in 'new', 'install/cache', 'install/picked') { Remove-Tree "$top/$folder" }
    }
} finally {
    $env:LOCALAPPDATA = $local
    Remove-Tree $top
}
'PASS Fix Shaders and Shader Cache Folder only touch a shader cache, and only a marked backup is deleted'
