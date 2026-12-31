# BUNT Classic leaves it to BUNT.exe to make BUNT's own folder. A stand-in for it is started here, and all folders are
# made up. The copy itself is tested in launcher/src-tauri/src/saves/home/tests.rs. Runs on every system.
param([string]$Launcher = "$PSScriptRoot\..\release\jaxe.ps1")
$ErrorActionPreference = 'Stop'
$errors = $null
$ast = [Management.Automation.Language.Parser]::ParseFile((Resolve-Path $Launcher), [ref]$null, [ref]$errors)
if ($errors) { throw $errors[0] }
$slash = [IO.Path]::DirectorySeparatorChar
$windowsPc = $slash -eq '\'
foreach ($name in 'Get-DataHome', 'Test-DeadLink', 'Get-DataHomeProblem', 'Get-DefaultCache', 'Invoke-OwnFolder', 'Initialize-DataHome', 'Update-DataHome') {
    $node = $ast.Find({ param($n) $n -is [Management.Automation.Language.FunctionDefinitionAst] -and $n.Name -eq $name }, $true)
    if (!$node) { throw "$name is not there" }
    # The box is a function here.
    . ([scriptblock]::Create($node.Extent.Text.Replace('jaxe\cache', "jaxe${slash}cache").Replace('[Windows.Forms.MessageBox]::Show(', '(Show-Box ')))
}
function Show-Box($what) { $script:shown += ,@($what); $script:answers[$script:shown.Count - 1] }
function Assert-Same($expected, $real, $case) { if ("$expected" -cne "$real") { throw "${case}: expected [$expected], got [$real]" } }
function Get-ActiveIdentity { 'default' }
function Set-SaveIdentity($id) { $script:set += "$id;" }

$local = $env:LOCALAPPDATA
$Root = Join-Path ([IO.Path]::GetTempPath()) ('bunt-home-' + [guid]::NewGuid().ToString('N'))
$program = Join-Path $Root 'BUNT.exe'
# It counts its starts, says a line and ends with a number, both from files, and makes the folder when that is 0.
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
        string dir = AppDomain.CurrentDomain.BaseDirectory;
        File.AppendAllText(dir + "starts", string.Join(" ", words) + "\n");
        int code = int.Parse(File.ReadAllText(dir + "code"));
        if (code == 0) Directory.CreateDirectory(Environment.GetEnvironmentVariable("LOCALAPPDATA") + "\\BUNT\\data");
        Console.Write(File.ReadAllText(dir + "said"));
        if (File.Exists(dir + "slow")) { for (int n = 0; n < 2; n++) { System.Threading.Thread.Sleep(1000); Console.WriteLine(); } Console.WriteLine("Later."); }
        if (File.Exists(dir + "hangs")) System.Threading.Thread.Sleep(20000);
        return code;
    }
}
'@
    } else {
        [IO.File]::WriteAllText($program, "#!/bin/sh`ncd `"`$(dirname `"`$0`")`"`necho `"`$*`" >> starts`nc=`$(cat code)`n[ `$c = 0 ] && mkdir -p `"`$LOCALAPPDATA/BUNT/data`"`ncat said`n[ -f slow ] && sleep 1 && echo && sleep 1 && echo && echo Later.`n[ -f hangs ] && exec sleep 20.25`nexit `$c`n")
        & chmod +x $program
    }
}
function Reset-Case($code, $said, $answers) {
    if ([IO.Directory]::Exists($env:LOCALAPPDATA)) { [IO.Directory]::Delete($env:LOCALAPPDATA, $true) }
    [void][IO.Directory]::CreateDirectory((Join-Path $env:LOCALAPPDATA "jaxe${slash}cache"))
    [IO.File]::WriteAllText((Join-Path $Root 'code'), "$code"); [IO.File]::WriteAllText((Join-Path $Root 'said'), "$said")
    foreach ($file in 'starts', 'slow', 'hangs') { [IO.File]::Delete((Join-Path $Root $file)) }
    $script:dataHomeTrouble = $null
    $script:shown = @(); $script:answers = @($answers); $script:set = ''
}
function Get-Starts { $file = Join-Path $Root 'starts'; if ([IO.File]::Exists($file)) { @([IO.File]::ReadAllLines($file)).Count } else { 0 } }
try {
    [void][IO.Directory]::CreateDirectory($Root)
    $env:LOCALAPPDATA = Join-Path $Root 'local'
    $old = Join-Path $env:LOCALAPPDATA 'jaxe'; $own = Join-Path $env:LOCALAPPDATA 'BUNT'
    $NoGui = $false; $PreviewLaunch = $false; $script:startupEvent = $null

    Reset-Case 0 '' @()
    Initialize-DataHome
    Assert-Same 0 (Get-Starts) 'without BUNT.exe'
    Assert-Same $old (Get-DataHome) 'without BUNT.exe'
    New-StandIn

    Reset-Case 0 'It was copied.' @('OK')
    Initialize-DataHome
    Assert-Same '-OwnFolder' ([IO.File]::ReadAllText((Join-Path $Root 'starts')).Trim()) 'what BUNT.exe is asked'
    Assert-Same 'It was copied.' $script:shown[0][0] 'what the player reads'
    Assert-Same $own (Get-DataHome) 'after the copy'
    Assert-Same (Join-Path $old 'cache') (Get-DefaultCache) 'the cache stays'
    # Once it is there nobody asks again.
    Initialize-DataHome
    Assert-Same 1 (Get-Starts) 'the next start'

    # It does not work twice. Then the old folder goes on, and the next start tries again.
    Reset-Case 1 'The drive is full.' @('Retry', 'Cancel')
    Initialize-DataHome
    Assert-Same 2 (Get-Starts) 'tried again'
    Assert-Same 2 $script:shown.Count 'both are told'
    Assert-Same $old (Get-DataHome) 'after a copy that failed'

    # Nobody is asked without a window, and nothing is copied for a preview or while an updater waits.
    Reset-Case 1 'The drive is full.' @()
    $NoGui = $true
    Initialize-DataHome 3>$null
    Assert-Same '1 0' "$(Get-Starts) $($script:shown.Count)" '-NoGui'
    $PreviewLaunch = $true; Initialize-DataHome; $PreviewLaunch = $false
    $script:startupEvent = 'Local\x'; Initialize-DataHome; $script:startupEvent = $null
    Assert-Same 1 (Get-Starts) 'preview and updater'

    # Classic is there for PCs on which BUNT.exe does not work. Then it opens, says so on the Play page and in the
    # console, and goes on with the folder that has the saves.
    $good = [IO.File]::ReadAllBytes($program)
    $why = @{}
    foreach ($case in 'damaged', 'blocked', 'crash', 'hangs') {
        Reset-Case $(if ($case -eq 'crash') { 139 } else { 1 }) '' @()
        if ($case -in 'damaged', 'blocked') {
            Write-Program (77, 90, 0, 0, 1, 2, 3)
            if (!$windowsPc) { & chmod $(if ($case -eq 'damaged') { '+x' } else { '-x' }) $program }
        }
        if ($case -eq 'hangs') { [IO.File]::WriteAllText((Join-Path $Root 'hangs'), '') }
        foreach ($NoGui in $false, $true) {
            $script:dataHomeTrouble = $null
            if ($case -eq 'hangs') {
                $clock = [Diagnostics.Stopwatch]::StartNew()
                $failed = try { Invoke-OwnFolder $program 1500; $false } catch { "$_" }
                if (!$failed -or $clock.Elapsed.TotalSeconds -gt 15) { throw "a BUNT.exe that hangs: [$failed] after $($clock.Elapsed)" }
                # It is gone and not only told to go, or a retry or an update would find it in use.
                $left = @(Get-Process | Where-Object { try { $_.Path -eq $program -or $_.CommandLine -like '*sleep 20.25*' } catch { $false } })
                if ($left.Count) { throw "a BUNT.exe that hangs still runs: $($left.Id)" }
                continue
            }
            $said = Initialize-DataHome 3>&1
            if (!$script:dataHomeTrouble) { throw "${case}: nobody hears about it" }
            Assert-Same $NoGui ("$said" -like '*BUNT.exe could not give*') "$case in the console"
            Assert-Same 0 $script:shown.Count "$case needs no answer"
            Assert-Same $old (Get-DataHome) "after BUNT.exe was $case"
        }
        Write-Program $good
        if (!$windowsPc) { & chmod +x $program }
    }
    $NoGui = $false
    # One that takes long and gives signs of life is waited for, and what it says at the end counts.
    Reset-Case 0 "It was copied.`n" @('OK')
    [IO.File]::WriteAllText((Join-Path $Root 'slow'), '')
    $done = Invoke-OwnFolder $program 1800
    Assert-Same "It was copied.`nLater." $done.Text 'a long copy'
    Assert-Same $false $done.Failed 'a long copy'

    # A folder on a drive that is away. The other one is never taken in its place, and no game starts without the saves.
    foreach ($case in @(@('BUNT', 'jaxe'), @('BUNT', 'BUNT'), @('BUNT/data', 'BUNT'), @('jaxe', 'jaxe'))) {
        Reset-Case 1 'It cannot be reached.' @('Cancel')
        $away = Join-Path $env:LOCALAPPDATA $case[0]; $counts = Join-Path $env:LOCALAPPDATA $case[1]
        if ($case[0] -eq 'BUNT' -and $case[1] -eq 'jaxe') {
            # A link that leads somewhere is a folder like any other.
            $drive = Join-Path $Root 'drive'; [void][IO.Directory]::CreateDirectory($drive)
            [void](New-Item -ItemType $(if ($windowsPc) { 'Junction' } else { 'SymbolicLink' }) $away -Target $drive)
            Assert-Same $counts (Get-DataHome) 'a link to a folder without saves'
            Assert-Same '' (Get-DataHomeProblem) 'a link to a folder without saves'
            [IO.Directory]::Delete($away); [IO.Directory]::Delete($drive)
            continue
        }
        if ([IO.Directory]::Exists($away)) { [IO.Directory]::Delete($away, $true) }
        [void][IO.Directory]::CreateDirectory((Split-Path $away))
        $drive = Join-Path $Root 'drive'; [void][IO.Directory]::CreateDirectory($drive)
        [void](New-Item -ItemType $(if ($windowsPc) { 'Junction' } else { 'SymbolicLink' }) $away -Target $drive)
        [IO.Directory]::Delete($drive)
        Assert-Same $counts (Get-DataHome) "$($case[0]) is away"
        if ("$(Get-DataHomeProblem)" -notlike "*$away*") { throw "$($case[0]) is away: [$(Get-DataHomeProblem)]" }
        Initialize-DataHome
        Assert-Same '1 1' "$(Get-Starts) $($script:shown.Count)" "BUNT.exe says that $($case[0]) is away"
        if ([IO.File]::GetAttributes($away) -band [IO.FileAttributes]::Directory -and $windowsPc) { [IO.Directory]::Delete($away) } else { [IO.File]::Delete($away) }
    }
    # Play asks for the folder first of all and once more right before the game starts.
    $start = $ast.Find({ param($n) $n -is [Management.Automation.Language.FunctionDefinitionAst] -and $n.Name -eq 'Start-Game' }, $true).Extent.Text
    $places = @('Update-DataHome', '$away = Get-DataHomeProblem', 'Set-SaveIdentity', '(Get-DataHome) -cne $script:DataHome', 'Start-Process -FilePath $Exe') | ForEach-Object { $start.IndexOf($_) }
    Assert-Same (($places | Sort-Object) -join ' ') ($places -join ' ') 'the order in Start-Game'
    if ($places -contains -1) { throw 'Start-Game does not look at the folder' }
    # The same words as BUNT.exe, whose texts have the translations.
    $words = [IO.File]::ReadAllText("$PSScriptRoot/../launcher/src/strings/saves.json") | ConvertFrom-Json
    foreach ($key in 'saves.homeDrive', 'saves.homeMoved', 'saves.newer', 'saves.newerKept') {
        if (!$ast.Extent.Text.Contains("'$($words.$key.Replace("'", "''"))'") -or !$ast.Extent.Text.Contains("TL '$key'")) { throw "$key is another text here" }
    }

    # The folder is made by BUNT.exe while this window is open.
    Reset-Case 0 '' @()
    $s = @{ CacheDir = '' }
    $script:DataHome = Get-DataHome; $script:Cache = 'before'
    Update-DataHome
    Assert-Same '' $script:set 'nothing new'
    [void][IO.Directory]::CreateDirectory((Join-Path $own 'data'))
    Update-DataHome
    Assert-Same (Join-Path $own 'data') $script:DefaultData 'the saves of the default profile'
    Assert-Same (Join-Path $own 'save-identities') $script:IdentityHome 'the save profiles'
    Assert-Same 'default;' $script:set 'the active one is set again'
    Assert-Same (Join-Path $old 'cache') $script:Cache 'the cache'
} finally {
    $env:LOCALAPPDATA = $local
    if ([IO.Directory]::Exists($Root)) { [IO.Directory]::Delete($Root, $true) }
}
'PASS the folder of the saves in BUNT Classic'
