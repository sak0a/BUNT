# Windows PowerShell or pwsh. Use only disposable local folders.
param([string]$Launcher = "$PSScriptRoot\..\release\jaxe.ps1")
$ErrorActionPreference = 'Stop'
$errors = $null
$ast = [Management.Automation.Language.Parser]::ParseFile(
    (Resolve-Path -LiteralPath $Launcher).Path, [ref]$null, [ref]$errors)
if ($errors) { throw $errors[0] }
foreach ($node in $ast.FindAll({param($n)
    $n -is [Management.Automation.Language.FunctionDefinitionAst] -and
    $n.Name -in 'Initialize-Cache','Merge-Tree','Test-CacheOverlap','Import-PipelineHistory','Reset-Shaders','Get-DataHome','Test-DeadLink',
        'Get-DefaultCache','Set-OwnCache','Restore-OwnCache','Test-CacheThere','Get-CacheInventory','Clear-CacheGroup','Test-ShaderCache','Test-OwnCachePlace','Test-CacheMovable'
}, $true)) {
    # What a test deletes does not belong in anyone's Recycle Bin.
    . ([scriptblock]::Create($node.Extent.Text.Replace("'SendToRecycleBin'", "'DeletePermanently'")))
}

$picker = $ast.Find({param($n)
    $n -is [Management.Automation.Language.CommandAst] -and $n.GetCommandName() -eq 'Add-Tool' -and
    $n.CommandElements[3].Value -eq 'Shader Cache Folder'
}, $true).CommandElements[-1].ScriptBlock.GetScriptBlock()
function Read-Form {}
function Get-Process {}
function Select-Folder { $script:pick }
function TL($key,$fallback) { $fallback }
function Show-Msg($text) { $script:message = $text }
function Save-Settings { $script:saved++ }
function Update-Status {}

$Root = Join-Path $env:TEMP ('jaxe-migration-' + [guid]::NewGuid().ToString('N'))
$old = Join-Path $Root 'cache'
$Cache = Join-Path $old 'jaxe-cache'
$JaxeHome = Join-Path $Root 'jaxe'
$s = @{ CacheDir = $Cache }
$saved = 0
$localBefore = $env:LOCALAPPDATA
try {
    [void][IO.Directory]::CreateDirectory($Cache)
    [IO.File]::WriteAllText("$old\old.txt", 'old')
    [IO.File]::WriteAllText("$Cache\current.txt", 'current')
    Initialize-Cache
    Initialize-Cache
    if ([IO.File]::ReadAllText("$old\old.txt") -ne 'old' -or
        [IO.File]::ReadAllText("$Cache\current.txt") -ne 'current' -or
        $Cache -ne $s.CacheDir -or $saved) { throw 'Nested startup moved the old or selected cache' }
    'PASS repeated startup with a nested selection'

    $pick = $old
    & $picker
    if ($message -or $saved) { throw 'Choosing the current cache should do nothing' }
    $pick = $Cache
    & $picker
    if (!$message -or $saved -or (Test-Path -LiteralPath "$Cache\jaxe-cache")) {
        throw 'Picker accepted a destination inside the current cache'
    }
    $Cache = "$old\JAXE-CACHE\child"
    $s.CacheDir = $Cache
    [void][IO.Directory]::CreateDirectory($Cache)
    $pick = $old
    $message = ''
    & $picker
    if (!$message -or $saved -or !(Test-Path -LiteralPath $Cache)) { throw 'Picker moved into an ancestor' }
    'PASS both directions in the cache picker'

    $Cache = "$old\.\"
    Initialize-Cache
    $Cache = $Root
    Initialize-Cache
    if ([IO.File]::ReadAllText("$old\old.txt") -ne 'old' -or $saved) { throw 'Moved equal or nested source' }

    $Cache = "$Root\cache-other"
    [void][IO.Directory]::CreateDirectory($Cache)
    [IO.File]::WriteAllText("$Cache\old.txt", 'keep')
    Initialize-Cache
    if ((Test-Path -LiteralPath $old) -or [IO.File]::ReadAllText("$Cache\old.txt") -ne 'keep' -or
        [IO.File]::ReadAllText("$Cache\jaxe-cache\current.txt") -ne 'current') { throw 'Sibling merge failed' }
    # The picker only moves a shader cache, which these made-up files are not, or a place that a launcher gave.
    [IO.Directory]::Move($Cache, "$Root\jaxe-cache")
    $Cache = "$Root\jaxe-cache"
    $pick = "$Root\separate"
    & $picker
    if ($saved -ne 1 -or $Cache -ne "$pick\jaxe-cache" -or $Cache -ne $s.CacheDir -or
        [IO.File]::ReadAllText("$Cache\old.txt") -ne 'keep') { throw 'Separate cache move failed' }
    'PASS equal path, parent, similar sibling, destination wins and separate move'

    # The history of the folder last played with goes into a new one, once.
    $env:LOCALAPPDATA = "$Root\local"
    $ExeMain = 'engine'
    $asked = @()
    function Start-Process($FilePath,$WorkingDirectory,$WindowStyle,$ArgumentList,[switch]$PassThru) {
        $script:asked += "$ArgumentList"
        if ($ArgumentList -match '^take-pipeline-lists "(.+)" "(.+)"$') {
            [void][IO.Directory]::CreateDirectory("$($Matches[2])\pipelines")
            # With a time of its own, as the engine writes it: of two alike either can be the last one.
            [IO.File]::WriteAllText("$($Matches[2])\pipelines\drawn-pipelines.txt", [IO.File]::ReadAllText("$($Matches[1])\pipelines\drawn-pipelines.txt"))
        }
        $p = [pscustomobject]@{ Handle = 1; ExitCode = 0 }
        $p | Add-Member -MemberType ScriptMethod -Name WaitForExit -Value { $true } -PassThru
    }
    [void][IO.Directory]::CreateDirectory("$env:LOCALAPPDATA\jaxe\cache\pipelines")
    [IO.File]::WriteAllText("$env:LOCALAPPDATA\jaxe\cache\pipelines\drawn-pipelines.txt", 'key')
    $s = @{ Extra = 'JAXE_A=1; JAXE_TAKE_LISTS=0' }
    $Cache = "$Root\new"
    Initialize-Cache
    if ($asked.Count) { throw 'Took the lists against the switch' }
    $s.Extra = 'JAXE_A=1'
    Initialize-Cache
    Initialize-Cache
    if ($asked.Count -ne 1 -or [IO.File]::ReadAllText("$Cache\pipelines\drawn-pipelines.txt") -ne 'key') { throw "Lists were not taken once - $asked" }
    if ([IO.File]::ReadAllText("$env:LOCALAPPDATA\jaxe\last-cache.txt").Trim() -ne $Cache) { throw 'The folder played with is not noted' }
    $Cache = "$Root\jaxe-cache"
    Initialize-Cache
    if ($asked.Count -ne 2 -or $asked[1] -notmatch [regex]::Escape("$Root\new`"")) { throw "Took them from another folder - $asked" }
    Reset-Shaders
    Initialize-Cache
    if ($asked.Count -ne 2 -or @(Get-ChildItem -LiteralPath $Root -Directory -Filter 'cache-old-*').Count -ne 1) { throw 'Fix Shaders did not begin with nothing' }
    'PASS pipeline history taken once, from the last folder, and not after Fix Shaders'

    # All pipelines' blobs in one file beside their folder are copies of what is in it, and go with it.
    $Cache = "$Root\packed"
    $shard = "$Cache\pipelines\blobs\0a"
    [void][IO.Directory]::CreateDirectory($shard)
    [void][IO.Directory]::CreateDirectory("$Cache\shaders\00")
    [IO.File]::WriteAllText("$Cache\pipelines\created-pipelines.bin", 'list')
    [IO.File]::WriteAllText("$Cache\shaders\00\" + '1' * 62, 'shader')
    [IO.File]::WriteAllText("$shard\" + 'b' * 30, '12345')
    [IO.File]::WriteAllText("$Cache\pipelines\blobs.pack", '1234567890')
    [IO.File]::WriteAllText("$Cache\pipelines\blobs.pack.new", '123')
    $groups = Get-CacheInventory $Cache ''
    $record = $groups['pipelines\blobs']
    if (!$record.Safe -or $record.Bytes -ne 18 -or $record.Count -ne 3) { throw "The copies are not counted - $($record.Bytes)" }
    if ($groups['shaders'].Bytes -ne 6) { throw 'They are counted elsewhere' }
    Clear-CacheGroup $Cache 'shaders'
    if (![IO.File]::Exists("$Cache\pipelines\blobs.pack")) { throw 'They went with another group' }
    Clear-CacheGroup $Cache 'pipelines\blobs'
    if (@(Get-ChildItem -LiteralPath "$Cache\pipelines").Name -ne 'created-pipelines.bin') { throw 'The copies outlived their folder' }
    [void][IO.Directory]::CreateDirectory($shard)
    [IO.File]::WriteAllText("$shard\" + 'b' * 30, '12345')
    [void][IO.Directory]::CreateDirectory("$Cache\pipelines\blobs.pack")
    if ((Get-CacheInventory $Cache 'pipelines\blobs')['pipelines\blobs'].Safe) { throw 'A folder of that name was offered' }
    'PASS the copies in one file are counted and go with their folder'
} finally {
    $env:LOCALAPPDATA = $localBefore
    if ([IO.Path]::GetDirectoryName($Root) -eq $env:TEMP.TrimEnd('\') -and
        [IO.Path]::GetFileName($Root) -match '^jaxe-migration-[a-f0-9]{32}$' -and [IO.Directory]::Exists($Root)) {
        [IO.Directory]::Delete($Root,$true)
    }
}
