# Use a small child process in place of the compiler, with no game or network access.
$ErrorActionPreference = 'Stop'
$errors = $null
$ast = [Management.Automation.Language.Parser]::ParseFile(
    (Resolve-Path "$PSScriptRoot\..\release\jaxe.ps1").Path, [ref]$null, [ref]$errors)
if ($errors) { throw $errors[0] }
foreach ($node in $ast.FindAll({param($n)
    $n -is [Management.Automation.Language.FunctionDefinitionAst] -and
    $n.Name -in 'Start-Compile','Test-OwnCompilers','Get-DriverStore','Test-DriverStoreGone','Get-ShaderOffer','Wait-GpuCheck','Wait-CompileInline','Test-RadvFiles','Get-LaunchDiagnosis','Read-CrashRunTail','New-LogBundle','Protect-ReportSecrets','Protect-ReportText',
        'Read-ReportTail','Copy-LocalReportLog','Add-ReportEvents','Optimize-ReportZip','Write-LauncherSettings'
}, $true)) { . ([scriptblock]::Create($node.Extent.Text)) }

Add-Type -AssemblyName System.Windows.Forms
function Use-Engine {}
function TL($key,$fallback) { $fallback }
function Get-Process { $script:processes }
function Initialize-Cache {}
function Get-Launch { @{ Env=$script:launchEnv } }
function Save-Settings { $script:saves++ }
function Show-Msg($text) { $script:message = $text }
function Set-UiBusy($on) { $script:busy = $on }
function Start-Process($FilePath,$WorkingDirectory,$ArgumentList,$WindowStyle,
                       $RedirectStandardOutput,$RedirectStandardError,[switch]$PassThru) {
    if ($script:startError) {
        $script:attempts++
        throw [ComponentModel.Win32Exception]::new($script:startError)
    }
    if ($ArgumentList -ne 'precompile' -or !$PassThru) { throw 'Unexpected command' }
    $script:besideCheck = $check -and !$check.HasExited
    $script:everyShader = $env:JAXE_PRECOMPILE_ALL
    $script:held = $env:JAXE_PRELOAD_THREADS_HELD
    $redirect = @{}
    if ($RedirectStandardOutput) { $redirect.RedirectStandardOutput = $RedirectStandardOutput }
    if ($RedirectStandardError) { $redirect.RedirectStandardError = $RedirectStandardError }
    Microsoft.PowerShell.Management\Start-Process -FilePath $FilePath -WorkingDirectory $WorkingDirectory -WindowStyle Hidden -PassThru @redirect -ArgumentList "-NoProfile -File child.ps1 $exitCode"
}

$Root = Join-Path $env:TEMP ('jaxe-precompile-test-' + [guid]::NewGuid().ToString('N'))
$Exe = [Diagnostics.Process]::GetCurrentProcess().MainModule.FileName
$old = @(Get-ChildItem Env:JAXE_*)
$s = @{}
$script:uiBusy = $true
$script:uiBusySub = @{Text=''}
$TitleId = $null
$script:launchEnv = @{}
$oldTemp = $env:TEMP
[void][IO.Directory]::CreateDirectory($Root)
try {
    $env:TEMP = $Root
    [IO.File]::WriteAllLines("$Root\child.ps1", [string[]]@(
        '[Console]::WriteLine("precompile: job 2/4")',
        '[Console]::Error.WriteLine("diagnostic for attempt $($args[0])")',
        '[Console]::Error.WriteLine("JAXE_TEST_TOKEN=synthetic-secret")',
        'if ($args[0] -eq 1) { [Console]::Error.WriteLine("Error: no replacement shaders: none of these folders exists: missing") }',
        'if ($args[0] -eq 2) { [Console]::Error.WriteLine("Error: precompile stalled during Compiling pipelines (60620 / 60621  99%) after 60s without progress") }',
        'if ($args[0] -eq 4) { [Console]::Error.WriteLine("Error: precompile incomplete after 7 driver or memory failures") }',
        'exit ([int]$args[0])'
    ))
    $engine = $Exe
    $Exe = Join-Path $Root 'missing.exe'
    Start-Compile
    if ($message -notmatch 'missing') { throw 'No message for missing executable' }
    # A RADV pack beside the engine would take the place of DX12.
    $Bin = Join-Path $Root 'bin'
    [void][IO.Directory]::CreateDirectory($Bin)
    foreach ($name in 'vulkan_radeon.dll','d3d12.dll') { [IO.File]::WriteAllText("$Bin\$name", 'x') }
    Start-Compile
    if ($message -notmatch 'RADV') { throw 'RADV files beside the engine must stop the compiler' }
    [IO.File]::Delete("$Bin\vulkan_radeon.dll")
    Start-Compile
    if ($message -notmatch 'missing') { throw 'Another d3d12.dll alone must not stop the compiler' }
    $script:barPid = 21
    $script:processes = @([pscustomobject]@{Id=21},[pscustomobject]@{Id=22})
    Start-Compile
    if ($message -notmatch 'Close the game') { throw 'Real game should still block the compiler' }
    $script:processes = $script:processes[0]
    $ExeMain = $Exe
    [IO.File]::WriteAllText($Exe, 'current')
    [IO.File]::WriteAllText("$Exe.new", 'pending')
    Start-Compile
    if ($message -notmatch 'GPU check' -or [IO.File]::ReadAllText($Exe) -ne 'current' -or
        ![IO.File]::Exists("$Exe.new")) { throw 'Tried to replace the running probe executable' }
    # Simulate cancelling Windows' prompt on a downloaded engine. Do not execute the fixture.
    $Exe = "$Root\marked.exe"
    [IO.File]::WriteAllText($Exe, 'fixture')
    Set-Content -LiteralPath $Exe -Stream Zone.Identifier -Value 'ZoneId=3' -Encoding ascii -NoNewline
    $script:attempts = 0
    $script:startError = 1223
    Start-Compile
    if ($script:attempts -ne 1 -or $message -notmatch 'Shader compilation was canceled' -or
        $script:busy -or $script:bgBusy -or $script:compilePid -or
        (Get-Content -LiteralPath $Exe -Stream Zone.Identifier -Raw) -ne 'ZoneId=3') {
        throw "Windows cancellation was not handled safely - $message"
    }
    $script:startError = 5
    Start-Compile
    if ($script:attempts -ne 2 -or $message -notmatch 'Could not start the shader compiler') {
        throw 'An access error was mistaken for a canceled prompt'
    }
    $script:startError = 0
    'PASS cancellation preserves the marker and access errors stay distinct'
    $Exe = $engine
    $exitCode = 0
    Start-Compile
    if ($message -notmatch 'Shaders compiled|Shader cache prepared') { throw "Probe blocked compilation - $message" }
    # The few threads for play are no limit here, how many the player chose is.
    foreach ($own in @{}, @{CompileThreads='Auto'; Extra='JAXE_LOG=info'}, @{CompileThreads='Few'}, @{CompileThreads='Max'},
                     @{Extra='jaxe_preload_threads=4'}, @{Extra='JAXE_LOG=info; JAXE_PRELOAD_CPU=6'}) {
        $s = $own
        $script:held = 'not started'
        Start-Compile
        $expect = if ($own.CompileThreads -in 'Few','Max' -or $own.Extra -match 'preload') { '' } else { 'auto' }
        if ("$held" -ne $expect) { throw "Compile Shaders with '$($own.CompileThreads)' and '$($own.Extra)' asked for '$held' more threads" }
    }
    $s = @{}
    $script:barPid = $null
    $script:processes = $null
    $exitCode = 2
    Start-Compile
    if ($message -notmatch '60 seconds' -or $message -notmatch 'Compile Shaders' -or
        $message -notmatch 'Save Logs' -or $script:busy -or $script:bgBusy) { throw "No stall recovery prompt - $message" }
    if (Get-LaunchDiagnosis 'unrelated precompile stalled during a previous run') { throw 'Unrelated stall text matched' }
    $exitCode = 4
    Start-Compile
    if ($message -notmatch 'failed: 7\.' -or $message -notmatch 'Compile Shaders' -or $message -notmatch 'Save Logs' -or
        $script:busy -or $script:bgBusy) { throw "The number of failed shader builds is missing - $message" }
    foreach ($other in 'Error: precompile incomplete after 0 driver or memory failures','warning: precompile incomplete after 7 driver or memory failures') {
        if (Get-LaunchDiagnosis $other) { throw "Matched: $other" }
    }
    $Version = '2026.12.18.17'
    $expectedHash = (Get-FileHash -LiteralPath $Exe -Algorithm SHA256).Hash
    foreach ($exitCode in 3, 0, 1) {
        Start-Compile
        if ($script:busy -or $script:bgBusy) { throw 'Busy state stuck' }
        $expected = @{3='Nothing to (compile|prepare)';0='Shaders compiled|Shader cache prepared';1='error \(code 1\)'}
        if ($script:message -notmatch $expected[$exitCode]) { throw "Wrong outcome for $exitCode - $message" }
    }
    if ($message -notmatch 'shader-replace') { throw 'Missing setup diagnosis for compiler' }
    # The launcher's own GPU check is a jaxe.exe with the driver's files open. The compiler begins behind it.
    $check = Microsoft.PowerShell.Management\Start-Process -FilePath $engine -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile -Command Start-Sleep 3'
    [void]$check.Handle
    $script:barPid = $check.Id
    $exitCode = 0
    Start-Compile
    if ($script:besideCheck -ne $false -or $message -notmatch 'Shaders compiled|Shader cache prepared') { throw 'The compiler began beside the GPU check' }
    # The number of one that is gone is nothing to wait for.
    $clock = [Diagnostics.Stopwatch]::StartNew()
    Start-Compile
    if ($clock.Elapsed.TotalSeconds -gt 20) { throw 'Waited for a check that had ended' }
    # A game that was started while it waited is found.
    function Get-Process { if ($check.HasExited) { [pscustomobject]@{Id=999999} } else { $script:processes } }
    $check = Microsoft.PowerShell.Management\Start-Process -FilePath $engine -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile -Command Start-Sleep 3'
    [void]$check.Handle
    $script:barPid = $check.Id
    $script:processes = [pscustomobject]@{Id=$check.Id}
    $script:besideCheck = $null
    $exitCode = 0
    Start-Compile
    if ($null -ne $script:besideCheck -or $message -notmatch 'Close the game') { throw 'The compiler began beside a game started meanwhile' }
    # The check itself is no game, also if it is still there when the launcher has given it up.
    $kept = Microsoft.PowerShell.Management\Start-Process -FilePath $engine -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile -Command Start-Sleep 2'
    [void]$kept.Handle
    $script:barPid = $kept.Id
    function Get-Process { if ($kept.HasExited) { $script:barPid = $null }; [pscustomobject]@{Id=$kept.Id} }
    Start-Compile
    if ($null -eq $script:besideCheck -or $message -notmatch 'Shaders compiled|Shader cache prepared') { throw "The check was taken for a game - $message" }
    function Get-Process { $script:processes }
    $script:processes = $null
    # In the window it has an end too, and the bar says what for: a hanging driver can keep a check that was ended.
    Add-Type -AssemblyName WindowsBase
    function Set-CompileBar($on) { if ($on) { $uiCompileSub.Text = '...' } }
    $uiCompileSub = @{ Text = '' }
    $stuck = Microsoft.PowerShell.Management\Start-Process -FilePath $engine -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile -Command Start-Sleep 40'
    [void]$stuck.Handle
    $script:barPid = $stuck.Id
    $script:uiCompileBar = $true
    $clock.Restart()
    Wait-GpuCheck 2
    $script:uiCompileBar = $null
    if ($clock.Elapsed.TotalSeconds -gt 20) { throw 'The wait in the window has no end of its own' }
    if ($stuck.HasExited) { throw 'The check of this test ended too early' }
    $stuck.Kill()
    if ($uiCompileSub.Text -notmatch 'GPU check') { throw "The bar does not say what it waits for - $($uiCompileSub.Text)" }
    $script:barPid = $null
    # A new driver refuses what is on disk, which the engine finds out only by using it. The player's own word wins.
    $exitCode = 0
    foreach ($case in @(@{}, $false, $null), @(@{}, $true, '1'), @(@{JAXE_PRECOMPILE_ALL='0'}, $true, '0')) {
        $script:launchEnv = $case[0]
        Start-Compile -All:$case[1]
        if ($script:everyShader -ne $case[2]) { throw "JAXE_PRECOMPILE_ALL was '$($script:everyShader)', not '$($case[2])'" }
    }
    $script:launchEnv = @{}
    # The same pairs as in start/driver.rs of the other launcher.
    foreach ($pair in @('1.0|2026-01-01T00:00:00Z','1.1|2026-01-01T00:00:00Z'), @('1.0|2026-01-01T00:00:00Z','1.0|2026-02-01T00:00:00Z'),
        @('1.0|2026-01-01T00:00:00Z','1.0|'), @('1.0|','1.1|')) {
        if (!(Test-DriverStoreGone $pair[0] $pair[1])) { throw "No loss seen - $pair" }
    }
    foreach ($pair in @('','1.0|2026-01-01T00:00:00Z'), @('1.0|2026-01-01T00:00:00Z',''), @('1.0|','1.0|2026-01-01T00:00:00Z'),
        @('1.0|2026-01-01T00:00:00Z','1.0|2026-01-01T00:00:00Z'), @('1','2')) {
        if (Test-DriverStoreGone $pair[0] $pair[1]) { throw "A loss where there is none - $pair" }
    }
    $oldLocal = $env:LOCALAPPDATA
    try {
        $env:LOCALAPPDATA = $Root
        $store = [IO.Directory]::CreateDirectory((Join-Path (Join-Path $Root 'AMD') 'DxcCache')).FullName
        [IO.File]::WriteAllText((Join-Path $store '1234abcd.0.parc'), 'another program')
        $card = @{ DriverVersion='32.0.1'; IsAMD=$true }
        if ((Get-DriverStore $card 'C:/x/jaxe.exe') -cne '32.0.1||') { throw 'Another program counts' }
        $first = Join-Path $store '76b30d65.1.0.parc'
        [IO.File]::WriteAllText($first, 'x')
        $made = (Get-Item -LiteralPath $first).CreationTimeUtc.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'")
        if ((Get-DriverStore $card 'C:/x/jaxe.exe') -cne "32.0.1|$made|") { throw 'The files of the engine are not found' }
        $card.IsAMD = $false
        if ((Get-DriverStore $card 'C:/x/jaxe.exe') -cne '32.0.1||' -or (Get-DriverStore @{} 'jaxe.exe') -ne '') { throw 'Wrong store without a Radeon' }
    } finally { $env:LOCALAPPDATA = $oldLocal }
    # Asked once for each driver. The first one seen is no change.
    $s = @{ ShaderOptSeen='5'; ShaderDriverSeen='' }
    $script:saves = 0
    $asked = foreach ($driver in '1.0||', '1.0||', '1.1||', '1.1||', '') { if ($offer = Get-ShaderOffer '5' $driver) { "$driver $($offer.All) $($offer.Text)" } }
    if (@($asked).Count -ne 1 -or $asked -notmatch '^1\.1\|\| True .*driver' -or $saves -ne 2 -or $s.ShaderDriverSeen -ne '1.1||') { throw "Wrong questions - $asked, $saves saves" }
    # Two cards: the launcher's GPU check can name another one than Windows does first. And files that are there at the
    # first Play behind an update can be the old driver's still.
    foreach ($case in @(
        @(('15.1||GeForce', '21.1||Radeon', '15.1||GeForce', '21.1||Radeon', '21.2||Radeon'), '21.2||Radeon'),
        @(('1|2026-01-01T00:00:00Z|card', '2|2026-01-01T00:00:00Z|card', '2|2026-02-01T00:00:00Z|card', '2|2026-02-01T00:00:00Z|card', '2|2026-03-01T00:00:00Z|card'),
            '2|2026-01-01T00:00:00Z|card 2|2026-03-01T00:00:00Z|card'))) {
        $s = @{ ShaderOptSeen='5'; ShaderDriverSeen='' }
        $asked = @($case[0] | Where-Object { Get-ShaderOffer '5' $_ }) -join ' '
        if ($asked -cne $case[1]) { throw "Asked at '$asked', not at '$($case[1])'" }
    }
    $s = @{ ShaderOptSeen='5'; ShaderDriverSeen='1.1||' }
    $offer = Get-ShaderOffer '6' '1.1||'
    if (!$offer -or $offer.All -or $offer.Text -notmatch 'settings' -or $s.ShaderOptSeen -ne '6') { throw 'Other settings are not asked about as before' }
    # No note of an earlier Play, and a cache that came from elsewhere: nothing changed there.
    $s = @{ ShaderOptSeen=''; ShaderDriverSeen='' }
    $offer = Get-ShaderOffer '6' '1.1||'
    if (!$offer -or $offer.All -or $offer.Text -match 'changed' -or $offer.Text -notmatch 'cannot tell' -or $s.ShaderOptSeen -ne '6') { throw "A first Play is told that something changed - $($offer.Text)" }
    if (Get-ShaderOffer '6' '1.1||') { throw 'The second Play asks again' }
    $s = @{}
    $exitCode = 1
    Start-Compile
    if ($message -notmatch $expected[1]) { throw "The failing compile for the report did not run - $message" }
    # A launcher update between Compile and Save Logs must not relabel an old failure.
    $Version = '2026.12.18.18'
    # Ordinary gameplay logs cannot push the failed compile out of the manual export.
    [void][IO.Directory]::CreateDirectory("$Root\logs")
    foreach ($i in 1..8) { [IO.File]::WriteAllText("$Root\logs\other-$i.log", "ordinary") }
    foreach ($compact in $false,$true) {
        $path = New-LogBundle -Compact:$compact
        if (!$path) { throw 'Missing ZIP' }
        $zip = [IO.Compression.ZipFile]::OpenRead($path)
        try {
            $entries = @($zip.Entries | Where-Object Name -like 'precompile-*')
            if ($entries.Count -ne 3) { throw "Expected stdout, stderr and exit code, got $($entries.Count)" }
            $lines = foreach ($entry in $entries) {
                $reader = [IO.StreamReader]::new($entry.Open())
                try { $reader.ReadToEnd() } finally { $reader.Dispose() }
            }
            $text = $lines -join ' '
            if ($text -notmatch 'job 2/4' -or $text -notmatch 'diagnostic for attempt 1' -or
                $text -notmatch 'exit_code=1' -or $text -match 'attempt [03]|synthetic-secret') { throw 'Mismatched or unredacted compile output' }
            if (!$text.Contains('launcher_version=2026.12.18.17') -or !$text.Contains("engine_sha256=$expectedHash") -or
                $text -notmatch 'started_utc=\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d+Z' -or $text.Contains($Exe)) {
                throw 'Missing or incorrect build identity or timestamp in the compile record'
            }
        } finally { $zip.Dispose() }
    }
    $game = Join-Path $Root 'logs\run-20261217-123456.log.err'
    [IO.File]::WriteAllText($game, 'game')
    foreach ($path in (New-LogBundle -TailChars 4096),(New-LogBundle -Session @{Path=$game})) {
        $zip = [IO.Compression.ZipFile]::OpenRead($path)
        try {
            if ($zip.Entries.Name -match '^precompile-') { throw 'Unrelated compiler logs in game report' }
        } finally { $zip.Dispose() }
    }
    # Metadata failures must never block the compile or copy arbitrary text from version.txt.
    function Get-FileHash { throw 'Read denied' }
    $Version = 'untrusted-version-text'
    $exitCode = 0
    Start-Compile
    $result = Get-ChildItem -LiteralPath "$Root\logs\compile" -Filter '*.txt' | Sort-Object Name -Descending | Select-Object -First 1
    $status = [IO.File]::ReadAllText($result.FullName)
    if (!$status.Contains('exit_code=0') -or !$status.Contains('engine_sha256=unknown') -or
        !$status.Contains('launcher_version=unknown') -or $status.Contains($Version)) { throw 'Invalid metadata fallback' }
    'PASS missing engine, compiler behind the GPU check, precompile success, empty list, failure, local exports, build identity and game report isolation'
} finally {
    $env:TEMP = $oldTemp
    Remove-Item Env:JAXE_* -ErrorAction SilentlyContinue
    foreach ($e in $old) { Set-Item "Env:$($e.Name)" $e.Value }
    if ((Split-Path $Root -Parent) -eq $oldTemp -and (Split-Path $Root -Leaf) -like 'jaxe-precompile-test-*') {
        Remove-Item -LiteralPath $Root -Recurse -Force
    }
}
