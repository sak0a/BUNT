# Updates a released BUNT to the launcher of another checkout on a throwaway Windows machine, the way every player gets
# an update, and looks at the saves afterwards. Everything is made up: the PC's folders, the saves and the cache. It needs
# PowerShell 7, Node and an administrator, and only runs in .github/workflows/update-trial.yml, because it makes Windows
# trust a certificate, attaches a drive and ends programs.
#
# It is for a version that gives BUNT a folder of its own for the saves and the cache, and it takes the texts of the
# questions from that checkout.
param(
    # The two folders with the packages of tools/update_trial_package.py, unpacked and as ZIPs.
    [string]$Packages,
    [string]$Checkout,
    # Short: some paths of the saves are long.
    [string]$Work = "$env:SystemDrive\bt",
    # Round 0 only looks whether the window can be reached. It needs no package but the released one.
    [ValidateRange(0, 7)][int[]]$Rounds = 1..7,
    # Pictures of the screen after a round that failed.
    [string]$Pictures = "$env:RUNNER_TEMP\pictures",
    # Only takes away what a run left, also one that was killed.
    [switch]$CleanUp)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 3
# A runner of one's own has the first variable too, and is no throwaway machine.
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') { throw 'This is only for a runner of GitHub itself.' }
$node = "$PSScriptRoot\update_trial_window.mjs"
$serve = "$PSScriptRoot\serve_update.ps1"
$port = 9222
$vhd = "$Work\drive.vhd"
$letter = 'V'

# ---- the machine ----
function Invoke-Diskpart([string[]]$lines) {
    $file = New-TemporaryFile
    try {
        [IO.File]::WriteAllLines($file, $lines)
        $said = & diskpart.exe /s $file 2>&1
        if ($LASTEXITCODE) { throw "diskpart: $($said -join ' ')" }
    } finally { Remove-Item -LiteralPath $file }
}
function Wait-For([scriptblock]$what, [int]$seconds, [string]$failure) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while (!(& $what)) {
        if ($clock.Elapsed.TotalSeconds -gt $seconds) { throw $failure }
        Start-Sleep -Milliseconds 100
    }
}
function New-Drive {
    if (Test-Path -LiteralPath $vhd) { Dismount-Drive; Remove-Item -LiteralPath $vhd }
    Invoke-Diskpart "create vdisk file=""$vhd"" maximum=512 type=expandable", "select vdisk file=""$vhd""", 'attach vdisk',
        'create partition primary', 'format fs=ntfs label=trial quick', "assign letter=$letter"
    Wait-For { Test-Path -LiteralPath "${letter}:\" } 30 'The made-up drive did not come.'
}
function Mount-Drive {
    Invoke-Diskpart "select vdisk file=""$vhd""", 'attach vdisk'
    # Windows remembers the letter most of the time.
    Start-Sleep -Seconds 3
    if (!(Test-Path -LiteralPath "${letter}:\")) { Invoke-Diskpart "select vdisk file=""$vhd""", 'select partition 1', "assign letter=$letter" }
    Wait-For { Test-Path -LiteralPath "${letter}:\" } 30 'The made-up drive did not come back.'
}
# Also without a letter it can still be attached.
function Test-Drive { (Test-Path -LiteralPath $vhd) -and (Get-DiskImage -ImagePath $vhd).Attached }
function Dismount-Drive {
    if (!(Test-Drive)) { return }
    Invoke-Diskpart "select vdisk file=""$vhd""", 'detach vdisk'
    Wait-For { !(Test-Drive) } 30 'The made-up drive did not go.'
}
# Only what was started from the folder of this trial, and what answers there in place of github.com. PowerShell gives
# back nothing or a single thing instead of a list, so whoever counts these puts them into @( ).
function Get-Own([string]$name = '*') {
    Get-CimInstance Win32_Process | Where-Object { ($_.ExecutablePath -like "$Work\*" -or $_.CommandLine -like "*serve_update.ps1*$Work\*") -and $_.Name -like $name }
}
function Stop-Own {
    foreach ($process in @(Get-Own)) { Stop-Process -Id $process.ProcessId -Force -ErrorAction SilentlyContinue }
    Wait-For { !@(Get-Own).Count } 30 'A program of the trial does not end.'
    # The web view's own programs end after the launcher.
    Wait-For { !(Get-NetTCPConnection -LocalPort $port -State Listen -ErrorAction Ignore) } 60 'The web view does not end.'
}
# WebView2 takes its port and its folder from the environment only in a program without the rights of an administrator,
# since version 150, and a runner has those. There it goes by policies for the whole machine:
# https://learn.microsoft.com/microsoft-edge/webview2/concepts/security
$policies = 'SOFTWARE\Policies\Microsoft\Edge\WebView2'
$policyNames = [ordered]@{ AdditionalBrowserArguments = 'BUNT.exe', '*'; UserDataFolder = , 'BUNT.exe' }
function Set-Policies([string]$folder) {
    foreach ($name in $policyNames.AdditionalBrowserArguments) { [Microsoft.Win32.Registry]::SetValue("HKEY_LOCAL_MACHINE\$policies\AdditionalBrowserArguments", $name, "--remote-debugging-port=$port") }
    foreach ($name in $policyNames.UserDataFolder) { [Microsoft.Win32.Registry]::SetValue("HKEY_LOCAL_MACHINE\$policies\UserDataFolder", $name, $folder) }
}
function Remove-Policies {
    foreach ($key in $policyNames.Keys) {
        $place = [Microsoft.Win32.Registry]::LocalMachine.OpenSubKey("$policies\$key", $true)
        if (!$place) { continue }
        try { foreach ($name in $policyNames[$key]) { $place.DeleteValue($name, $false) } } finally { $place.Dispose() }
    }
}
function Get-Certificates { Get-ChildItem Cert:\LocalMachine\Root, Cert:\CurrentUser\Root | Where-Object Subject -EQ 'CN=BUNT update test' }
function Remove-Certificate {
    & $serve -Machine -CleanUp
    if (@(Get-Certificates).Count) { throw 'Windows still trusts it.' }
}
function Remove-Folders {
    if (!(Test-Path -LiteralPath $Work)) { return }
    # Only the link, and not what it leads to.
    Get-Item -Path "$Work\*\local\jaxe" -Force -ErrorAction Ignore | Where-Object LinkType | ForEach-Object { [IO.Directory]::Delete($_.FullName) }
    Remove-Item -LiteralPath $Work -Recurse -Force
}
# Each part is tried, whatever became of the one before. Gives back what is still there.
function Remove-Rest([switch]$Folders) {
    $parts = @('the certificate', { Remove-Certificate }), @('programs of the trial', { Stop-Own }),
        # Its key can be in use until the program that answers has ended.
        @("the certificate's key", { Remove-Certificate }), @('the made-up drive', { Dismount-Drive }),
        @('the policies of the web view', { Remove-Policies })
    if ($Folders) { $parts += , @('the made-up folders', { Remove-Folders }) }
    foreach ($part in $parts) {
        try { & $part[1] | Out-Host } catch { "$($part[0]): $($_.Exception.Message)" }
    }
}
if ($CleanUp) {
    $left = @(Remove-Rest -Folders)
    if ($left.Count) { throw "Not everything could be taken away.`n  $($left -join "`n  ")" }
    'The certificate and its key, the programs, the drive, the policies and the folders of the trial are gone.'
    return
}

# ---- the texts ----
$texts = @{}
foreach ($file in Get-Item "$Checkout\launcher\src\locales\en.json", "$Checkout\launcher\src\strings\*.json") {
    $found = Get-Content -LiteralPath $file -Raw | ConvertFrom-Json -AsHashtable
    foreach ($key in $found.Keys) { $texts[$key] = $found[$key] }
}
# The longest part of a text that has nothing filled in.
function Get-Text([string]$key) {
    if (!$texts.Contains($key)) { throw "The checkout has no text $key. This trial is for launchers that give BUNT a folder of its own." }
    ($texts[$key] -split '\{\d\}' | Sort-Object Length -Descending | Select-Object -First 1).Trim()
}

# ---- a made-up PC ----
$title = '7952987A'
$account = '0009000000000001\00000000-0000-0000-0000-00007952987a'
$second = '0123456789abcdef0123456789abcdef'
function New-File([string]$path, [string]$text) {
    [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($path))
    [IO.File]::WriteAllText($path, $text)
}
# A save as the game makes it.
function New-Slot([string]$saves, [string]$name, [string]$story, [DateTime]$time) {
    $folder = "$saves\$account\$name~f3a9b5e1a0576e49\v6"
    New-File "$folder\0" $story
    $writer = [IO.BinaryWriter]::new([IO.File]::Create("$folder\manifest"))
    try {
        foreach ($text in $name, $name, 'Save Game Data') {
            $bytes = [Text.Encoding]::UTF8.GetBytes($text)
            $writer.Write([int]$bytes.Length); $writer.Write($bytes)
        }
    } finally { $writer.Dispose() }
    foreach ($file in '0', 'manifest') { [IO.File]::SetLastWriteTimeUtc("$folder\$file", $time) }
}
# With -Shared the player has Jaxe as well, so that BUNT asks before it takes the cache along.
function New-Pc([string]$name, [string]$from, [switch]$OnDrive, [switch]$Shared) {
    $root = "$Work\$name"
    $pc = [pscustomobject]@{ Root = $root; Install = "$root\install"; Local = "$root\local"; Jaxe = "$root\local\jaxe"; Bunt = "$root\local\BUNT" }
    & robocopy.exe $from $pc.Install /E /NFL /NDL /NJH /NJS | Out-Null
    if ($LASTEXITCODE -ge 8) { throw "robocopy $LASTEXITCODE" }
    New-File "$root\game\MicrosoftGame.Config" "<Game><TitleId>$title</TitleId><ExecutableList><Executable Name=""GTA6.exe"" Id=""Game""/></ExecutableList></Game>"
    New-File "$root\game\GTA6.exe" ''
    New-File "$($pc.Install)\jaxe.ini" "GameDir=$root\game`r`nLanguage=English`r`nFrameRate=60`r`n"
    New-File "$($pc.Install)\profiles.json" '{}'
    New-File "$($pc.Install)\mods\own.txt" 'mine'
    New-File "$($pc.Install)\logs\run.log" 'mine'
    if ($Shared) { New-File "$root\jaxe\bin\jaxe.exe" '' }
    if ($OnDrive) {
        [void][IO.Directory]::CreateDirectory("${letter}:\jaxe"); [void][IO.Directory]::CreateDirectory($pc.Local)
        [void](New-Item -ItemType Junction -Path $pc.Jaxe -Target "${letter}:\jaxe")
    }
    $day = [DateTime]::UtcNow.Date.AddDays(-3)
    New-Slot "$($pc.Jaxe)\data\$title\saves" 'SARC0001' 'ten hours' $day
    New-Slot "$($pc.Jaxe)\data\$title\saves" 'Player' 'settings' $day
    New-Slot "$($pc.Jaxe)\save-identities\$second\data\$title\saves" 'SARC0002' 'the other story' $day
    New-File "$($pc.Jaxe)\save-identities\$second\name.txt" 'Second'
    New-File "$($pc.Jaxe)\save-identities\active.txt" 'default'
    foreach ($file in 'storage\state', 'settings.ini', 'hud.ini', 'pad.ini') { New-File "$($pc.Jaxe)\data\$title\$file" $file }
    # Enough that a copy takes a few seconds.
    foreach ($n in 1..3) {
        $backup = "$($pc.Jaxe)\backups\$title\auto\save-2026120$n-120000-000"
        New-Slot "$backup\saves" 'SARC0001' "earlier $n" $day.AddDays(-$n)
        foreach ($i in 1..1000) { New-File "$backup\storage\$i" ('x' * 4000 + $i) }
    }
    New-File "$($pc.Jaxe)\mods\night.asi" 'a mod'
    New-File "$($pc.Jaxe)\cache\pipelines\created-pipelines.bin" 'list'
    New-File "$($pc.Jaxe)\cache\pipelines\drawn-pipelines.txt" ('0' * 32)
    New-File "$($pc.Jaxe)\cache\dstorage\data.bin" ('d' * 1000000)
    foreach ($i in 1..3000) { New-File "$($pc.Jaxe)\cache\shaders\$('{0:x2}' -f ($i % 256))\$('{0:x62}' -f $i)" "shader $i" }
    $pc
}
# Every file by its name, size, time and SHA-256.
function Get-List([string]$folder, [string[]]$parts = @('data', 'save-identities', 'backups', 'mods')) {
    $lines = foreach ($part in $parts) {
        if (![IO.Directory]::Exists("$folder\$part")) { continue }
        foreach ($file in Get-ChildItem -LiteralPath "$folder\$part" -Recurse -File -Force) {
            "$($file.FullName.Substring($folder.Length))|$($file.Length)|$($file.LastWriteTimeUtc.Ticks)|$((Get-FileHash -LiteralPath $file.FullName).Hash)"
        }
    }
    @($lines | Sort-Object)
}
function Assert-Same($expected, $real, [string]$what) {
    # An empty list from a function is nothing at all, and that is no line either.
    $expected, $real = $expected, $real | ForEach-Object { , @($_ | Where-Object { $null -ne $_ }) }
    $different = @(Compare-Object @($expected) @($real) | Select-Object -First 6 | ForEach-Object { "$($_.SideIndicator) $($_.InputObject)" })
    if ($different.Count) { throw "$what is not the same:`n  $($different -join "`n  ")" }
}
function Assert-True([bool]$is, [string]$what) { if (!$is) { throw "Not so: $what" } }

# ---- the launcher ----
function Invoke-Window([string]$command) {
    $said = & node $node $port $command @args 2>&1
    if ($LASTEXITCODE) { throw "$command $($args -join ', '): $($said -join "`n")" }
}
function Start-Program($pc, [string]$file, [string[]]$words) {
    $info = [Diagnostics.ProcessStartInfo]::new($file)
    foreach ($word in $words) { $info.ArgumentList.Add($word) }
    $info.WorkingDirectory = $pc.Install
    $info.Environment['LOCALAPPDATA'] = $pc.Local
    Set-Policies "$($pc.Root)\webview"
    # Nothing but this PC, which counts as offline.
    $info.Environment['HTTPS_PROXY'] = 'http://127.0.0.1:9'
    [Diagnostics.Process]::Start($info)
}
function Start-Launcher($pc) {
    $process = Start-Program $pc "$($pc.Install)\BUNT.exe" @()
    Wait-For { $process.Refresh(); $process.HasExited -or $process.MainWindowHandle -ne 0 } 90 'BUNT.exe shows no window.'
    Assert-True (!$process.HasExited) 'BUNT.exe stays open'
}
# What can be said of a round that failed: the programs, the port and what the window shows.
function Show-State([string]$name) {
    $programs = Get-CimInstance Win32_Process | Where-Object { $_.Name -eq 'BUNT.exe' -or ($_.Name -eq 'msedgewebview2.exe' -and $_.CommandLine -notlike '*--type=*') }
    foreach ($program in @($programs)) {
        $title = (Get-Process -Id $program.ProcessId -ErrorAction Ignore | Select-Object -ExpandProperty MainWindowTitle -ErrorAction Ignore)
        Write-Host "  $($program.Name) $($program.ProcessId) [$title]: $($program.CommandLine)"
    }
    $listeners = Get-NetTCPConnection -LocalPort $port -State Listen -ErrorAction Ignore | ForEach-Object { "$($_.LocalAddress) $($_.State) by $($_.OwningProcess)" }
    Write-Host "  port ${port}: $(if ($listeners) { $listeners -join ', ' } else { 'closed' })"
    & node $node $port state 2>&1 | ForEach-Object { Write-Host "  $_" }
    try {
        Add-Type -AssemblyName System.Windows.Forms, System.Drawing
        $screen = [Windows.Forms.SystemInformation]::VirtualScreen
        $picture = [Drawing.Bitmap]::new($screen.Width, $screen.Height)
        $drawing = [Drawing.Graphics]::FromImage($picture)
        try {
            $drawing.CopyFromScreen($screen.Location, [Drawing.Point]::Empty, $screen.Size)
            [void][IO.Directory]::CreateDirectory($Pictures)
            $picture.Save("$Pictures\$name.png")
        } finally { $drawing.Dispose(); $picture.Dispose() }
    } catch { Write-Host "  no picture: $_" }
}
# With -Working while a question is open: then the launcher asks whether to stop, and a player says yes.
function Close-Launcher([switch]$Working) {
    foreach ($own in @(Get-Own 'BUNT.exe')) {
        $process = Get-Process -Id $own.ProcessId -ErrorAction Ignore
        if (!$process -or !$process.CloseMainWindow()) { continue }
        if ($Working) { Invoke-Window answer (Get-Text 'app.closeWorking') (Get-Text 'ui.btn.Yes') 20 }
        [void]$process.WaitForExit(20000)
    }
    if (@(Get-Own 'BUNT.exe').Count) { throw 'BUNT.exe does not close.' }
    # What the web view and the launcher's checks still have open.
    Stop-Own
}
# Check Updates in the old launcher, with this PC in place of github.com. Gives back the program that answers there.
function Start-Update($pc, [string]$package) {
    $server = Start-Program $pc (Get-Process -Id $PID).Path @('-NoProfile', '-File', $serve, '-Package', $package, '-Launcher', "$($pc.Install)\BUNT.exe",
        '-Machine', '-Minutes', '20', '-StopFile', "$($pc.Root)\stop")
    try {
        Invoke-Window tool 'Check Updates' 180
        Invoke-Window answer (Get-Text 'updates.stays') (Get-Text 'ui.btn.Yes') 120
    } catch { [IO.File]::WriteAllText("$($pc.Root)\stop", ''); throw }
    $server
}
function Stop-Update($pc, $server) {
    [IO.File]::WriteAllText("$($pc.Root)\stop", '')
    Assert-True $server.WaitForExit(30000) 'the made-up release ends'
    Assert-Same 0 $server.ExitCode 'how the made-up release ended'
    Assert-Same @() @(Get-Certificates | ForEach-Object Thumbprint) 'the certificate store'
}
function Copy-Version([string]$from, $pc) {
    & robocopy.exe $from $pc.Install /E /NFL /NDL /NJH /NJS | Out-Null
    if ($LASTEXITCODE -ge 8) { throw "robocopy $LASTEXITCODE" }
}
# What an earlier version has beside BUNT.exe. The first start of a newer one takes these away.
$former = 'jaxe.ps1', 'jaxe Launcher.cmd', 'BUNT Classic.cmd', 'Jaxe-Irradiance-Limit.cmd', 'bin\jaxe.exe', 'jaxe.ico', 'bin\jaxe-rx6000.exe', 'bin\BUNT-RX6000.zip'
function Get-Former($pc) { @($former | Where-Object { [IO.File]::Exists("$($pc.Install)\$_") }) }
function Get-Install($pc) {
    foreach ($file in @('version.txt', 'BUNT.exe') + @(Get-Former $pc)) { "$file $((Get-FileHash -LiteralPath "$($pc.Install)\$file").Hash)" }
}
# The settings have another name in this version. The file from before is kept with the backups.
function Get-Settings($pc) { @("$($pc.Install)\jaxe.ini", "$($pc.Install)\backups\settings-before-bunt.ini") | Where-Object { [IO.File]::Exists($_) } | Select-Object -First 1 }
function Get-Mine($pc) {
    "settings $((Get-FileHash -LiteralPath (Get-Settings $pc)).Hash)"
    foreach ($file in 'profiles.json', 'mods\own.txt', 'logs\run.log') { "$file $((Get-FileHash -LiteralPath "$($pc.Install)\$file").Hash)" }
}
# After the copy: the same saves at both places, and nothing half done.
function Assert-Copied($pc, $before) {
    Assert-Same $before (Get-List $pc.Jaxe) "Jaxe's folder"
    Assert-Same $before @(Get-List $pc.Bunt | Where-Object { $_ -notlike '\data\former-saves.txt|*' }) "BUNT's folder"
    Assert-Same @() @(Get-ChildItem -LiteralPath $pc.Bunt -Force -Filter '.from-before-*' | ForEach-Object Name) 'what a copy leaves'
}
function Assert-NotCopied($pc, $before) {
    Assert-True (![IO.Directory]::Exists("$($pc.Bunt)\data")) "BUNT has no saves yet"
    if ($null -ne $before) { Assert-Same $before (Get-List $pc.Jaxe) "Jaxe's folder" }
}
$copied = 'saves.homeCopied'
$ok = Get-Text 'app.ok'
# The question about the cache, which comes right after the message about the saves. Either answer is written down.
function Answer-Cache($pc, [string]$button) {
    Invoke-Window answer (Get-Text 'shaders.ownAskMore') (Get-Text $button) 60
    Wait-For { [IO.File]::Exists("$($pc.Bunt)\own-cache.txt") } 60 'The answer about the cache was not taken.'
}
function Assert-Moved($pc, $cache) {
    Assert-True (![IO.Directory]::Exists("$($pc.Jaxe)\cache")) "Jaxe's cache has moved"
    Assert-Same $cache (Get-List $pc.Bunt 'cache') 'the cache'
}
function Assert-Stayed($pc, $cache) {
    Assert-Same $cache (Get-List $pc.Jaxe 'cache') "Jaxe's cache"
    Assert-Same @() (Get-List $pc.Bunt 'cache') "BUNT's cache"
}

$old = "$Packages\old"
$new = Get-Item "$Packages\new" -ErrorAction Ignore
if ("$Rounds" -ne '0') {
    $newZip = (Get-Item "$Packages\BUNT-v*.999.zip").FullName
    $brokenZip = (Get-Item "$Packages\BUNT-v*.998.zip").FullName
}
$all = [ordered]@{
    '0' = @('the window of the released launcher answers', {
        $pc = New-Pc 'r0' $old
        Start-Launcher $pc
        Invoke-Window quiet 5
        Invoke-Window find 'Check Updates' 60
        & node $node $port state | ForEach-Object { Write-Host "  $_" }
        Close-Launcher
    })
    '1' = @('the update by the launcher itself', {
        $pc = New-Pc 'r1' $old
        $before = Get-List $pc.Jaxe; $cache = Get-List $pc.Jaxe 'cache'; $mine = Get-Mine $pc
        $server = Start-Update $pc $newZip
        try {
            Invoke-Window answer (Get-Text $copied) $ok 300
            # Nothing here is Jaxe's, so the cache comes along without a question.
            Invoke-Window quiet 10
        } finally { Stop-Update $pc $server }
        Wait-For { !(Get-Former $pc).Count -and ![IO.File]::Exists("$($pc.Install)\jaxe.ini") } 40 "Still there after the update: $((Get-Former $pc) -join ', ')"
        $package = Get-Install ([pscustomobject]@{ Install = $new.FullName }) | Where-Object { $_ -match '^(version\.txt|BUNT\.exe) ' }
        Assert-Same $package (Get-Install $pc) 'the installed version'
        Assert-Same 1 @(Get-Own 'BUNT.exe').Count 'the number of launchers'
        Assert-True (![IO.Directory]::Exists("$($pc.Install)\.jaxe-update")) 'nothing of the update is left'
        Assert-Same $mine (Get-Mine $pc) "what is the player's in the install"
        Assert-True (![IO.File]::Exists("$($pc.Install)\jaxe.ini")) 'the settings have their name of today'
        Assert-Same @(Get-Content -LiteralPath (Get-Settings $pc)) @(Get-Content -LiteralPath "$($pc.Install)\bunt.ini" | Select-Object -First 3) 'the settings'
        Assert-True ([IO.File]::Exists("$($pc.Install)\bin\bunt-engine.exe")) 'the engine is there'
        Assert-Copied $pc $before
        Assert-Moved $pc $cache
        Close-Launcher
        # The next start says nothing and changes nothing.
        $after = Get-List $pc.Bunt
        Start-Launcher $pc
        Invoke-Window quiet 20
        Close-Launcher
        Assert-Same $before (Get-List $pc.Jaxe) "Jaxe's folder after the second start"
        Assert-Same $after (Get-List $pc.Bunt) "BUNT's folder after the second start"
    })
    '2' = @('a game that runs, one that ended two seconds before, and a cache that stays with Jaxe', {
        $pc = New-Pc 'r2' $new -Shared
        $before = Get-List $pc.Jaxe; $cache = Get-List $pc.Jaxe 'cache'
        $game = "$($pc.Root)\game\jaxe.exe"
        Copy-Item "$env:SystemRoot\System32\PING.EXE" $game
        [void](Start-Program $pc $game @('-n', '600', '127.0.0.1'))
        Start-Launcher $pc
        Invoke-Window quiet 20
        Assert-NotCopied $pc $before
        Close-Launcher
        $process = Start-Program $pc $game @('-n', '3', '127.0.0.1')
        $process.WaitForExit()
        Start-Sleep -Seconds 2
        Start-Launcher $pc
        Invoke-Window answer (Get-Text $copied) $ok 180
        Answer-Cache $pc 'shaders.ownLeave'
        Invoke-Window quiet 5
        Close-Launcher
        Start-Launcher $pc
        Invoke-Window quiet 10
        Close-Launcher
        Assert-Copied $pc $before
        Assert-Stayed $pc $cache
    })
    '3' = @('BUNT.exe is killed during the copy, and closed with the question about the cache open', {
        $pc = New-Pc 'r3' $new -Shared
        $before = Get-List $pc.Jaxe; $cache = Get-List $pc.Jaxe 'cache'
        [void](Start-Program $pc "$($pc.Install)\BUNT.exe" @())
        Wait-For {
            $begun = Get-ChildItem -LiteralPath $pc.Bunt -Force -Filter '.from-before-*' -ErrorAction Ignore | Get-ChildItem -Recurse -File -Force -ErrorAction Ignore
            @($begun | Select-Object -First 100).Count -ge 100
        } 120 'No copy began.'
        Stop-Own
        Assert-NotCopied $pc $before
        Start-Launcher $pc
        Invoke-Window answer (Get-Text $copied) $ok 180
        Invoke-Window sees (Get-Text 'shaders.ownAskMore') 60
        Close-Launcher -Working
        # Nothing is decided and nothing half done.
        Assert-Copied $pc $before
        Assert-Stayed $pc $cache
        Assert-Same @() @(Get-ChildItem -LiteralPath $pc.Bunt -Force -Filter '*cache*' | ForEach-Object Name) 'what is written down about the cache'
        # The next start asks that again, and nothing else.
        Start-Launcher $pc
        Answer-Cache $pc 'shaders.ownMove'
        Invoke-Window quiet 5
        Close-Launcher
        Assert-Copied $pc $before
        Assert-Moved $pc $cache
    })
    '4' = @('another program has a save open', {
        $pc = New-Pc 'r4' $new -Shared
        $before = Get-List $pc.Jaxe; $cache = Get-List $pc.Jaxe 'cache'
        $held = [IO.File]::Open("$($pc.Jaxe)\data\$title\saves\$account\SARC0001~f3a9b5e1a0576e49\v6\0", 'Open', 'Read', 'None')
        try {
            Start-Launcher $pc
            Invoke-Window sees (Get-Text 'saves.homeFailed') 180
            Assert-NotCopied $pc
        } finally { $held.Dispose() }
        Invoke-Window answer (Get-Text 'saves.homeFailed') (Get-Text 'app.retry') 10
        Invoke-Window answer (Get-Text $copied) $ok 180
        Answer-Cache $pc 'shaders.ownMove'
        Close-Launcher
        Assert-Copied $pc $before
        Assert-Moved $pc $cache
    })
    '5' = @("Jaxe's folder on another drive, there and away", {
        New-Drive
        $pc = New-Pc 'r5' $new -OnDrive -Shared
        $before = Get-List $pc.Jaxe; $cache = Get-List $pc.Jaxe 'cache'
        Dismount-Drive
        Start-Launcher $pc
        Invoke-Window sees (Get-Text 'saves.homeAway') 60
        Assert-NotCopied $pc
        Mount-Drive
        Invoke-Window answer (Get-Text 'saves.homeAway') (Get-Text 'app.retry') 10
        Invoke-Window answer (Get-Text $copied) $ok 180
        Invoke-Window sees "${letter}:\BUNT-cache" 60
        Answer-Cache $pc 'shaders.ownMove'
        Assert-Copied $pc $before
        Assert-True ([IO.File]::ReadAllText("$($pc.Bunt)\own-cache.txt").Contains("${letter}:\BUNT-cache")) 'own-cache.txt names the folder'
        Assert-True (![IO.Directory]::Exists("${letter}:\jaxe\cache")) "Jaxe's cache has moved"
        Assert-Same $cache.Count @(Get-ChildItem -LiteralPath "${letter}:\BUNT-cache" -Recurse -File).Count 'the number of files in the cache'
        Close-Launcher
        [IO.Directory]::Delete($pc.Jaxe)
        Dismount-Drive
    })
    '6' = @('a new version that does not start', {
        $pc = New-Pc 'r6' $old
        $before = Get-List $pc.Jaxe; $install = Get-Install $pc
        $server = Start-Update $pc $brokenZip
        try { Invoke-Window answer (Get-Text 'updates.exited') $ok 300 } finally { Stop-Update $pc $server }
        Assert-Same $install (Get-Install $pc) 'the version that was put back'
        Assert-NotCopied $pc $before
        # Windows lets nobody delete a program that runs. The old launcher was moved into this folder when the new one took
        # its place, and still runs from there. So the rest of the update goes with its next start.
        $rest = "$($pc.Install)\.jaxe-update"
        Assert-True (![IO.File]::Exists("$rest\journal.json")) 'the update is taken back to the end'
        $files = @(Get-ChildItem -LiteralPath $rest -Recurse -File -Force -ErrorAction Ignore)
        Write-Host "  left until the next start: $($files.Count) files, $([int](($files | Measure-Object Length -Sum).Sum / 1MB)) MB"
        Close-Launcher
        Start-Launcher $pc
        Wait-For { ![IO.Directory]::Exists($rest) } 30 'The next start does not take away the rest of the update.'
        Invoke-Window quiet 10
        Close-Launcher
        Assert-Same $install (Get-Install $pc) 'the version after the next start'
    })
    '7' = @('the old version once more in between', {
        $pc = New-Pc 'r7' $new -Shared
        Start-Launcher $pc
        Invoke-Window answer (Get-Text $copied) $ok 180
        Answer-Cache $pc 'shaders.ownMove'
        Invoke-Window quiet 5
        Close-Launcher
        # As Switch Version does for a version from before.
        Copy-Item -LiteralPath "$($pc.Install)\bunt.ini" -Destination "$($pc.Install)\jaxe.ini"
        Copy-Version $old $pc
        Start-Launcher $pc
        Invoke-Window quiet 10
        New-Slot "$($pc.Jaxe)\data\$title\saves" 'SARC0003' 'played on in the old version' ([DateTime]::UtcNow)
        Close-Launcher
        $theirs = Get-List $pc.Jaxe; $ours = Get-List $pc.Bunt
        Copy-Version $new $pc
        Start-Launcher $pc
        Invoke-Window sees (Get-Text 'saves.newer') 60
        Invoke-Window quiet 5
        Close-Launcher
        Assert-Same $theirs (Get-List $pc.Jaxe) "Jaxe's folder"
        Assert-Same $ours (Get-List $pc.Bunt) "BUNT's folder"
    })
}
foreach ($key in $copied, 'saves.homeFailed', 'saves.homeAway', 'saves.newer', 'shaders.ownAskMore', 'shaders.ownMove', 'shaders.ownLeave', 'app.closeWorking', 'updates.exited', 'updates.stays') { [void](Get-Text $key) }
if ((Get-Process bunt-engine, jaxe, jaxe-rx6000, BUNT -ErrorAction Ignore)) { throw 'A launcher or a game runs already.' }
[void][IO.Directory]::CreateDirectory($Work)
$failed = @()
foreach ($number in $Rounds) {
    $what, $steps = $all["$number"]
    Write-Host "::group::Round ${number}: $what"
    try {
        $clock = [Diagnostics.Stopwatch]::StartNew()
        & $steps
        Write-Host "PASS round $number in $([int]$clock.Elapsed.TotalSeconds) s: $what"
    } catch {
        $failed += $number
        Write-Host "::error::Round ${number}, ${what}: $($_.Exception.Message)"
        Write-Host $_.ScriptStackTrace
        Show-State "round-$number"
        foreach ($left in @(Remove-Rest)) { Write-Host "::warning::Still there, $left" }
    }
    Write-Host '::endgroup::'
    # The others would wait for minutes each and say the same.
    if ($failed -contains 0) { throw 'The window cannot be reached, so no other round was tried.' }
}
if ($failed.Count) { throw "Rounds that failed: $($failed -join ', ')" }
"PASS round $($Rounds -join ', ') of 0 to 7"
# A runner goes by the number of the last program, which may have been one that has to fail.
exit 0
