# BUNT Classic asks once whether the cache moves from Jaxe's folder to BUNT's, and leaves the move to BUNT.exe. From then
# on nothing it does writes into Jaxe's folder. A stand-in for BUNT.exe is started here, and all folders are made up. The
# move itself is tested in launcher/src-tauri/src/shaders/own/tests.rs. Runs on every system.
param([string]$Launcher = "$PSScriptRoot\..\release\jaxe.ps1")
$ErrorActionPreference = 'Stop'
$errors = $null
$ast = [Management.Automation.Language.Parser]::ParseFile((Resolve-Path $Launcher), [ref]$null, [ref]$errors)
if ($errors) { throw $errors[0] }
$slash = [IO.Path]::DirectorySeparatorChar
$windowsPc = $slash -eq '\'
# .NET takes a backslash for a part of a name where the separator is another one. Patterns keep theirs.
function Get-Portable($node) {
    $text = $node.Extent.Text.Replace('[Windows.Forms.MessageBox]::Show(', '(Show-Box ').Replace("'SendToRecycleBin'", "'DeletePermanently'")
    if ($windowsPc) { return $text }
    [regex]::Replace($text, '(?<=jaxe|BUNT|cache|pipelines|TrimEnd\(''|\$dir|\$TitleId|\$_|\) \+ ''|TrimEnd\(''\\''\) \+ '')\\(?=[a-z$'']|\s*'')', '/')
}
$names = 'Get-DataHome', 'Test-DeadLink', 'Get-DataHomeProblem', 'Get-DefaultCache', 'Set-OwnCache', 'Restore-OwnCache', 'Invoke-OwnFolder', 'Initialize-OwnCache', 'Update-DataHome',
    'Test-CacheThere', 'Initialize-Cache', 'Merge-Tree', 'Test-CacheOverlap', 'Test-ShaderCache', 'Test-OwnCachePlace', 'Test-CacheMovable', 'Import-PipelineHistory', 'Reset-Shaders'
foreach ($name in $names) {
    $node = $ast.Find({ param($n) $n -is [Management.Automation.Language.FunctionDefinitionAst] -and $n.Name -eq $name }, $true)
    if (!$node) { throw "$name is not there" }
    . ([scriptblock]::Create((Get-Portable $node)))
}
$picker = $ast.Find({ param($n)
    $n -is [Management.Automation.Language.CommandAst] -and $n.GetCommandName() -eq 'Add-Tool' -and $n.CommandElements[3].Value -eq 'Shader Cache Folder'
}, $true).CommandElements[-1].ScriptBlock
$picker = [scriptblock]::Create((Get-Portable $picker).Trim().TrimStart('{').TrimEnd('}').Replace('$script:Cache', '$global:Cache'))
function Show-Box($what) { $script:shown += , @($what); $script:answers[$script:shown.Count - 1] }
$script:reply = 'Yes'
function Show-Msg($text) { $script:said = "$text"; $script:reply }
function TL($key, $english) { $english }
function Assert-Same($expected, $real, $case) { if ("$expected" -cne "$real") { throw "${case}: expected [$expected], got [$real]" } }
function Get-ActiveIdentity { 'default' }
function Set-SaveIdentity { }
function Get-Process { }
function Read-Form { }
function Save-Settings { }
function Update-Status { }
function Select-Folder { $script:pick }

$local = $env:LOCALAPPDATA
$Root = Join-Path ([IO.Path]::GetTempPath()) ('bunt-cache-' + [guid]::NewGuid().ToString('N'))
$program = Join-Path $Root 'BUNT.exe'
# It writes down what it is asked. code-<answer> has the number it ends with, or for Move and Leave whether it does it.
# A virus scanner can hold a program for a moment after it was written or has run.
function Write-Program([byte[]]$bytes) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ($true) {
        try { [IO.File]::WriteAllBytes($program, $bytes); return }
        catch [IO.IOException] { if ($clock.Elapsed.TotalSeconds -gt 15) { throw } }
        Start-Sleep -Milliseconds 100
    }
}
function New-StandIn {
    if ($windowsPc) {
        Add-Type -OutputAssembly $program -OutputType WindowsApplication -TypeDefinition @'
using System; using System.IO;
static class StandIn {
    static int Main(string[] words) {
        string dir = AppDomain.CurrentDomain.BaseDirectory, local = Environment.GetEnvironmentVariable("LOCALAPPDATA");
        string answer = words.Length > 1 ? words[1] : "";
        File.AppendAllText(dir + "starts", string.Join(" ", words) + "\n");
        int code = int.Parse(File.ReadAllText(dir + "code-" + answer));
        if (code != 0) { Console.WriteLine("said " + answer); return code; }
        if (answer == "Move") Directory.Move(local + "\\jaxe\\cache", local + "\\BUNT\\cache");
        if (answer != "") File.WriteAllText(local + "\\BUNT\\own-cache.txt", "");
        return 0;
    }
}
'@
    } else {
        [IO.File]::WriteAllText($program, @'
#!/bin/sh
here="$(dirname "$0")"
echo "$*" >> "$here/starts"
code=$(cat "$here/code-$2")
[ "$code" = 0 ] || { echo "said $2"; exit "$code"; }
[ "$2" = Move ] && mv "$LOCALAPPDATA/jaxe/cache" "$LOCALAPPDATA/BUNT/cache"
[ -n "$2" ] && : > "$LOCALAPPDATA/BUNT/own-cache.txt"
exit 0
'@.Replace("`r", ''))
        & chmod +x $program
    }
}
function Reset-Case($ask, $move, $leave, $answers) {
    if ([IO.Directory]::Exists($env:LOCALAPPDATA)) { [IO.Directory]::Delete($env:LOCALAPPDATA, $true) }
    foreach ($folder in "BUNT${slash}data", "jaxe${slash}data", "jaxe${slash}cache${slash}pipelines") { [void][IO.Directory]::CreateDirectory((Join-Path $env:LOCALAPPDATA $folder)) }
    foreach ($file in "jaxe${slash}cache${slash}pipelines${slash}drawn-pipelines.txt", "jaxe${slash}cache${slash}pipelines${slash}created-pipelines.bin", "jaxe${slash}data${slash}save") {
        [IO.File]::WriteAllText((Join-Path $env:LOCALAPPDATA $file), 'theirs')
    }
    [IO.File]::WriteAllText((Join-Path $Root 'code-'), "$ask"); [IO.File]::WriteAllText((Join-Path $Root 'code-Move'), "$move"); [IO.File]::WriteAllText((Join-Path $Root 'code-Leave'), "$leave")
    [IO.File]::Delete((Join-Path $Root 'starts'))
    $script:shown = @(); $script:answers = @($answers)
}
function Get-Starts { $file = Join-Path $Root 'starts'; if ([IO.File]::Exists($file)) { @([IO.File]::ReadAllLines($file) | ForEach-Object { $_.Trim() }) -join '; ' } }
# Every file of Jaxe's folder with its content and time.
function Get-Theirs { @(Get-ChildItem -LiteralPath $jaxe -Recurse -Force | Sort-Object FullName | ForEach-Object { "$($_.FullName) $(if (!$_.PSIsContainer) { "$($_.LastWriteTimeUtc.Ticks) $([IO.File]::ReadAllText($_.FullName))" })" }) -join "`n" }
try {
    [void][IO.Directory]::CreateDirectory($Root)
    $env:LOCALAPPDATA = Join-Path $Root 'local'
    $jaxe = $JaxeHome = Join-Path $env:LOCALAPPDATA 'jaxe'; $own = Join-Path $env:LOCALAPPDATA 'BUNT'
    $theirs = Join-Path $jaxe 'cache'; $ours = Join-Path $own 'cache'
    $NoGui = $false; $Tune = 0; $PreviewLaunch = $false; $script:startupEvent = $null; $script:dataHomeTrouble = $null

    # Without BUNT.exe, without a window, or before the saves have their folder nobody is asked, and nothing changes.
    Reset-Case 2 0 0 @()
    Initialize-OwnCache
    New-StandIn
    foreach ($name in 'NoGui', 'Tune', 'PreviewLaunch', 'startupEvent', 'dataHomeTrouble') {
        $was = Get-Variable $name -ValueOnly
        Set-Variable $name $true; Initialize-OwnCache; Set-Variable $name $was
    }
    [IO.Directory]::Delete((Join-Path $own 'data'))
    Initialize-OwnCache
    Assert-Same '' (Get-Starts) 'nobody is asked'
    Assert-Same $theirs (Get-DefaultCache) 'used where it is'

    # Closed: the next start asks again. Yes moves it, and that is it.
    Reset-Case 2 0 0 @('Cancel', 'Yes')
    $before = Get-Theirs
    Initialize-OwnCache
    Assert-Same '-OwnCache' (Get-Starts) 'closed'
    Assert-Same "$before|$theirs" "$(Get-Theirs)|$(Get-DefaultCache)" 'closed'
    if ($script:shown[0][0] -notlike "said *Yes: move*No: leave*Cancel: ask again*") { throw "the question: $($script:shown[0][0])" }
    Initialize-OwnCache
    Assert-Same '-OwnCache; -OwnCache; -OwnCache Move' (Get-Starts) 'Yes'
    Assert-Same $ours (Get-DefaultCache) 'Yes'
    Initialize-OwnCache
    Assert-Same 2 $script:shown.Count 'asked once'
    # No leaves it with Jaxe.
    Reset-Case 2 0 0 @('No')
    $before = Get-Theirs
    Initialize-OwnCache
    Assert-Same '-OwnCache; -OwnCache Leave' (Get-Starts) 'No'
    Assert-Same "$before|$ours" "$(Get-Theirs)|$(Get-DefaultCache)" 'No'
    # It does not work: why, again, and then as it was.
    Reset-Case 2 1 0 @('Yes', 'Retry', 'Cancel')
    $before = Get-Theirs
    Initialize-OwnCache
    Assert-Same '-OwnCache; -OwnCache Move; -OwnCache Move' (Get-Starts) 'a move that is refused'
    Assert-Same 'said Move' $script:shown[2][0] 'why it is refused'
    Assert-Same "$before|$theirs" "$(Get-Theirs)|$(Get-DefaultCache)" 'a move that is refused'
    # A damaged BUNT.exe is no reason not to open.
    $good = [IO.File]::ReadAllBytes($program)
    Write-Program (77, 90, 0, 0, 1, 2, 3)
    Initialize-OwnCache
    Assert-Same $theirs (Get-DefaultCache) 'a damaged BUNT.exe'
    Write-Program $good

    # An open window hears about the move with the next look, also when only the cache moved.
    Reset-Case 2 0 0 @()
    $s = @{ CacheDir = ''; Extra = 'JAXE_TAKE_LISTS=0' }
    $script:DataHome = Get-DataHome; $global:Cache = $Cache = Get-DefaultCache
    Assert-Same $theirs $Cache 'before the move'
    [IO.Directory]::Move($theirs, $ours); [IO.File]::WriteAllText((Join-Path $own 'own-cache.txt'), '')
    Update-DataHome
    Assert-Same $ours $script:Cache 'after the move'

    # On another drive the cache moves beside Jaxe's folder, and a file in BUNT's names the place, also while it moves.
    Reset-Case 2 0 0 @()
    $there = Join-Path $Root 'BUNT-cache'
    [IO.File]::WriteAllText((Join-Path $own 'cache-move.txt'), "$there`r`n")
    Assert-Same $theirs (Get-DefaultCache) 'not moved yet'
    [IO.Directory]::Move($theirs, $there)
    Assert-Same $there (Get-DefaultCache) 'ended right after the move'
    [IO.File]::WriteAllText((Join-Path $own 'own-cache.txt'), "BUNT keeps its cache.`r`n$there`r`n")
    [IO.File]::Delete((Join-Path $own 'cache-move.txt'))
    [void][IO.Directory]::CreateDirectory($theirs)
    $before = Get-Theirs; $note = [IO.File]::ReadAllText((Join-Path $own 'own-cache.txt'))
    $global:Cache = $Cache = Get-DefaultCache
    Initialize-Cache
    Reset-Shaders
    Assert-Same "$before|$there|False" "$(Get-Theirs)|$(Get-DefaultCache)|$([IO.Directory]::Exists($there))" 'Fix Shaders on the other drive'
    Assert-Same $note ([IO.File]::ReadAllText((Join-Path $own 'own-cache.txt'))) 'the note stays'
    Initialize-Cache
    Assert-Same $true ([IO.Directory]::Exists($there)) 'the next start of the game'
    [IO.Directory]::Delete($there)

    # Its drive is away, or another one has its letter. What Show-Msg answers is in $script:reply.
    Reset-Case 2 0 0 @()
    $drive = Join-Path $Root 'drive'; $there = Join-Path $drive 'BUNT-cache'; $away = Join-Path $Root 'away'
    $drawn = Join-Path $there "pipelines${slash}drawn-pipelines.txt"
    $file = Join-Path $own 'own-cache.txt'
    function New-Moved {
        [void][IO.Directory]::CreateDirectory((Split-Path $drawn)); [IO.File]::WriteAllText($drawn, 'x')
        Set-OwnCache $there
        $global:Cache = $Cache = Get-DefaultCache
        $script:said = ''
        Assert-Same "$there||" "$Cache|$(Initialize-Cache)|$($script:said)" 'played with it'
    }
    New-Moved
    [IO.Directory]::Move($drive, $away)
    [IO.File]::WriteAllText($drive, 'not a drive')
    Assert-Same $false (Initialize-Cache) 'the drive is away'
    if ($script:said -notlike "The shader cache is in $there, which cannot be used now. Connect its drive*?") { throw "the drive is away: $($script:said)" }
    [IO.File]::Delete($drive); [void][IO.Directory]::CreateDirectory($drive)
    $script:reply = 'Cancel'
    Assert-Same "False|False" "$(Initialize-Cache)|$([IO.Directory]::Exists($there))" 'another drive'
    if ($script:said -notlike "The shader cache in $there is gone.*") { throw "another drive: $($script:said)" }
    $NoGui = $true; $script:said = ''
    Assert-Same '||True' "$(Initialize-Cache 3>$null)|$($script:said)|$([IO.Directory]::Exists($there))" 'nobody to answer'
    $NoGui = $false; [IO.Directory]::Delete($there)
    $script:reply = 'OK'
    Assert-Same '|True' "$(Initialize-Cache)|$([IO.Directory]::Exists($there))" 'the player goes on'
    # With this switch the game never fills it. So it stays empty once the player has deleted it, and is not missed.
    New-Moved
    [IO.Directory]::Delete($there, $true)
    $extra = $s.Extra
    foreach ($switch in 'JAXE_CACHE_DIR=E:\x', 'JAXE_VSYNC=0; bunt_cache_dir=E:\x') {
        $s.Extra = "$extra; $switch"
        foreach ($time in 1..3) { $script:said = ''; Assert-Same '|' "$(Initialize-Cache)|$($script:said)" "Play $time with $switch" }
    }
    $script:reply = 'OK'
    foreach ($switch in 'JAXE_CACHE_DIR= ; JAXE_VSYNC=0', 'MY_JAXE_CACHE_DIR=x') {
        $s.Extra = "$extra; $switch"; $script:said = ''
        [void](Initialize-Cache)
        if ($script:said -notlike "The shader cache in $there is gone.*") { throw "with ${switch}: $($script:said)" }
    }
    $s.Extra = $extra
    # After Fix Shaders it is meant to be new.
    New-Moved
    Reset-Shaders; $script:said = ''
    Assert-Same '|' "$(Initialize-Cache)|$($script:said)" 'after Fix Shaders'

    # The file is gone, in another encoding, or names something else. The cache is found again by the last one played with.
    $right = "BUNT keeps its prepared shaders and unpacked game data in its own folder, not in Jaxe's.`r`n$there`r`n"
    foreach ($harm in { [IO.File]::Delete($file) }, { [IO.File]::WriteAllText($file, $right, [Text.Encoding]::Unicode) }, { [IO.File]::WriteAllText($file, $right.Replace('BUNT-cache', 'Games')) }) {
        New-Moved
        & $harm
        Assert-Same '|' "$(Initialize-Cache)|$($script:said)" "found again after $harm"
        Assert-Same "$there|$right" "$(Get-DefaultCache)|$([IO.File]::ReadAllText($file))" "found again after $harm"
    }
    foreach ($name in 'Games', 'BUNT-cache-', 'BUNT-cache-x', 'BUNT-cached', "BUNT-cache${slash}x") {
        [IO.File]::WriteAllText($file, (Join-Path $drive $name))
        Assert-Same $ours (Get-DefaultCache) "named $name"
    }
    # Both are gone.
    New-Moved
    [IO.File]::Delete($file); [IO.Directory]::Delete($there, $true)
    [IO.Directory]::Delete($theirs, $true)
    $script:reply = 'Cancel'
    Assert-Same 'False|False' "$(Initialize-Cache)|$([IO.Directory]::Exists($ours))" 'file and folder are gone'
    if ($script:said -notlike "The shader cache in $there is gone.*") { throw "file and folder are gone: $($script:said)" }
    # One of the player's choice is no different. In BUNT's folder somebody deleted it.
    $chosen = Join-Path $drive 'jaxe-cache'
    foreach ($folder in $chosen, '') {
        $s.CacheDir = $folder; $global:Cache = $Cache = if ($folder) { $folder } else { $ours }
        [void][IO.Directory]::CreateDirectory((Join-Path $Cache 'pipelines')); [IO.File]::WriteAllText((Join-Path $Cache "pipelines${slash}drawn-pipelines.txt"), 'x')
        [void](Initialize-Cache); [IO.Directory]::Delete($Cache, $true); $script:said = ''
        Assert-Same $(if ($folder) { 'False' }) "$(Initialize-Cache)" "deleted: $Cache"
        if (($script:said -like "The shader cache in $Cache is gone.*") -ne [bool]$folder) { throw "deleted: $($script:said)" }
    }
    $script:reply = 'Yes'; [IO.Directory]::Delete($drive, $true); [IO.Directory]::Delete($away, $true)

    # From here on nothing writes into Jaxe's folder. Jaxe has a cache again, and this install is in its folder, where
    # the old cache of an install was once.
    Reset-Case 2 0 0 @()
    [IO.File]::WriteAllText((Join-Path $own 'own-cache.txt'), '')
    $before = Get-Theirs
    $keep = $Root; $Version = '1.2.3'; $f = $null; $ExeMain = Join-Path $keep 'no-engine'
    foreach ($place in $keep, $jaxe) {
        $Root = $place
        $global:Cache = $Cache = Get-DefaultCache
        Initialize-Cache
        [IO.File]::WriteAllText((Join-Path $Cache 'mine'), 'ours')
        Assert-Same $before (Get-Theirs) "the start of a game in $place"
        Reset-Shaders
        Assert-Same "$before|$ours|False" "$(Get-Theirs)|$(Get-DefaultCache)|$([IO.Directory]::Exists($ours))" 'Fix Shaders'
        Initialize-Cache
        [IO.File]::WriteAllText((Join-Path $Cache 'mine'), 'ours')
        $script:pick = Join-Path $keep 'drive'
        & $picker
        $moved = Join-Path (Join-Path $keep 'drive') 'jaxe-cache'
        Assert-Same "$before|$moved|ours" "$(Get-Theirs)|$($s.CacheDir)|$([IO.File]::ReadAllText((Join-Path $moved 'mine')))" 'Shader Cache Folder'
        $s.CacheDir = ''; [IO.Directory]::Delete((Join-Path $keep 'drive'), $true)
        Assert-Same $ours (Get-DefaultCache) 'without a chosen folder again'
    }
    $Root = $keep
    if (!@(Get-ChildItem -LiteralPath $own -Directory -Filter 'cache-old-*').Count) { throw 'Fix Shaders made no backup' }
    # Fix Shaders remembers the choice even if nothing did before.
    Reset-Case 2 0 0 @()
    [void][IO.Directory]::CreateDirectory($ours)
    $global:Cache = $Cache = Get-DefaultCache
    Reset-Shaders
    Assert-Same $ours (Get-DefaultCache) 'the choice after Fix Shaders'

    # Whoever else knows Jaxe's folder only reads there: the saves, and the lists of pipelines for a new cache. The rest
    # goes by $Cache and $DataHome. launcher/src-tauri/src/saves/parity.rs watches the functions for saves.
    $knows = $ast.FindAll({ param($n)
        ($n -is [Management.Automation.Language.VariableExpressionAst] -and $n.VariablePath.UserPath -eq 'JaxeHome') -or
        ($n -is [Management.Automation.Language.StringConstantExpressionAst] -and $n.Value -in 'jaxe', 'jaxe\cache' -and "$($n.Parent)" -match 'LOCALAPPDATA') -or
        ($n -is [Management.Automation.Language.StringConstantExpressionAst] -and $n.Value -like 'jaxe\cache\*')
    }, $true) | ForEach-Object {
        for ($p = $_; $p -and $p -isnot [Management.Automation.Language.FunctionDefinitionAst]; $p = $p.Parent) { }
        if ($p) { $p.Name } else { 'the script' }
    } | Sort-Object -Unique
    $known = 'Get-DataHome', 'Get-DefaultCache', 'Get-JaxeSaves', 'Get-SaveSources', 'Import-PipelineHistory', 'Initialize-Cache', 'Initialize-OwnCache', 'Reset-Shaders', 'Test-CacheMovable', 'Test-OwnCachePlace', 'the script'
    Assert-Same ($known -join ' ') ($knows -join ' ') "who knows Jaxe's folder"
} finally {
    $env:LOCALAPPDATA = $local
    Remove-Variable Cache -Scope Global -ErrorAction SilentlyContinue
    if ([IO.Directory]::Exists($Root)) { [IO.Directory]::Delete($Root, $true) }
}
'PASS the cache moves once, and Jaxe''s folder stays as it is'
