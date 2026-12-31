# What tools/update_trial.ps1 goes by, with made-up processes, certificates and files, because the trial itself only runs
# on a runner. Runs on every system, and .github/workflows/update-trial.yml runs it first. Needs PowerShell 7 and Node.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 3
$script = "$PSScriptRoot/update_trial.ps1"
$errors = $null
$ast = [Management.Automation.Language.Parser]::ParseFile($script, [ref]$null, [ref]$errors)
if ($errors) { throw $errors[0] }
foreach ($function in $ast.FindAll({ param($n) $n -is [Management.Automation.Language.FunctionDefinitionAst] }, $false)) {
    if ($function.Name -in 'Wait-For', 'Get-Own', 'Stop-Own', 'Assert-Same', 'Assert-True', 'Close-Launcher', 'Remove-Rest', 'Remove-Certificate', 'Get-Certificates', 'Invoke-Window') {
        . ([scriptblock]::Create($function.Extent.Text.Replace('Cert:\LocalMachine\Root, Cert:\CurrentUser\Root', '-Certificates')))
    }
}
function Assert-Text([string]$expected, [string]$real, [string]$case) { if ($expected -cne $real) { throw "${case}: expected [$expected], got [$real]" } }
# 'fine' or what it says.
function Get-End([scriptblock]$steps) { try { [void](& $steps); 'fine' } catch { $_.Exception.Message } }

# PowerShell does not tell $work from $Work, and a parameter keeps its type. So nothing may use the name of one again.
$names = @($ast.ParamBlock.Parameters | ForEach-Object { $_.Name.VariablePath.UserPath })
$again = $ast.FindAll({ param($n) $n -is [Management.Automation.Language.VariableExpressionAst] }, $true) | Where-Object {
    for ($up = $_.Parent; $up -and $up -isnot [Management.Automation.Language.AssignmentStatementAst]; $up = $up.Parent) { }
    $_.VariablePath.UserPath -in $names -and $up -and $_.Extent.EndOffset -le $up.Left.Extent.EndOffset
}
if ($again) { throw "update_trial.ps1 sets its own parameter again: $($again[0].Parent.Extent.Text)" }

# Elsewhere both scripts refuse, also on a runner of one's own.
$was = $env:GITHUB_ACTIONS, $env:RUNNER_ENVIRONMENT
try {
    foreach ($pair in @('', ''), @('true', ''), @('true', 'self-hosted'), @('', 'github-hosted')) {
        $env:GITHUB_ACTIONS, $env:RUNNER_ENVIRONMENT = $pair
        Assert-Text 'This is only for a runner of GitHub itself.' (Get-End { & $script -CleanUp }) "update_trial.ps1 with [$pair]"
        Assert-Text '-Machine is only for a runner of GitHub itself.' (Get-End { & "$PSScriptRoot/serve_update.ps1" -Machine -CleanUp }) "serve_update.ps1 with [$pair]"
    }
} finally { $env:GITHUB_ACTIONS, $env:RUNNER_ENVIRONMENT = $was }

# None, one and two of a kind: PowerShell gives back nothing, a single thing or a list.
$Work = 'C:\bt'; $port = 9222
$running = @(); $certificates = @(); $fails = @()
function Get-CimInstance { $script:running }
function Stop-Process { param($Id, [switch]$Force) $script:running = @($script:running | Where-Object ProcessId -NE $Id) }
function Get-NetTCPConnection { param($LocalPort, $State) }
function Get-Process { param($Id) }
function Get-ChildItem { param([switch]$Certificates) if ($Certificates) { $script:certificates } }
function New-Process([int]$id, [string]$name, [string]$path = "C:\bt\r1\install\$name", [string]$line = $path) { [pscustomobject]@{ ProcessId = $id; Name = $name; ExecutablePath = $path; CommandLine = $line } }
$others = @((New-Process 90 'BUNT.exe' 'D:\Games\BUNT\BUNT.exe'), (New-Process 91 'pwsh.exe' 'C:\pwsh.exe' 'pwsh serve_update.ps1 -StopFile D:\stop'), (New-Process 92 'x' $null $null))
$ours = @((New-Process 1 'BUNT.exe'), (New-Process 2 'BUNT.exe'), (New-Process 3 'pwsh.exe' 'C:\pwsh.exe' 'pwsh -File C:\a\tools\serve_update.ps1 -StopFile C:\bt\r1\stop'))
foreach ($count in 0..3) {
    $running = @($others) + @($ours | Select-Object -First $count)
    Assert-Text $count @(Get-Own).Count "$count of our programs"
    Assert-Text 'fine' (Get-End { Assert-Same ([Math]::Min($count, 2)) @(Get-Own 'BUNT.exe').Count 'launchers' }) "$count launchers"
    Assert-Text 'fine' (Get-End { Stop-Own }) "ending $count"
    Assert-Text '90 91 92' (@($running | ForEach-Object ProcessId) -join ' ') "what is not ours, after ending $count"
    Assert-Text 'fine' (Get-End { Close-Launcher }) 'a launcher that has closed'
}

# Each part of the clean-up is tried, and what is left is named.
$serve = { param([switch]$Machine, [switch]$CleanUp) $script:tried += 'serve'; if ('serve' -in $script:fails) { throw 'no key store' } }
function Dismount-Drive { $script:tried += 'drive'; if ('drive' -in $script:fails) { throw 'in use' } }
function Remove-Policies { $script:tried += 'policies'; if ('policies' -in $script:fails) { throw 'no key' } }
function Remove-Folders { $script:tried += 'folders'; if ('folders' -in $script:fails) { throw 'denied' } }
function Get-Rest { $script:tried = @(); @(Remove-Rest -Folders) -join '; ' }
Assert-Text '' (Get-Rest) 'nothing is left'
Assert-Text 'serve serve drive policies folders' ($tried -join ' ') 'all parts'
$certificates = @([pscustomobject]@{ Subject = 'CN=BUNT update test' }, [pscustomobject]@{ Subject = 'CN=Somebody' })
Assert-Text "the certificate: Windows still trusts it.; the certificate's key: Windows still trusts it." (Get-Rest) 'a certificate is left'
$certificates = @([pscustomobject]@{ Subject = 'CN=Somebody' })
$fails = 'serve', 'drive', 'policies', 'folders'
Assert-Text "the certificate: no key store; the certificate's key: no key store; the made-up drive: in use; the policies of the web view: no key; the made-up folders: denied" (Get-Rest) 'nothing works'
Assert-Text 'serve serve drive policies folders' ($tried -join ' ') 'all parts, whatever fails'

# The port for the web view: a runner has the rights of an administrator, and there only policies of the machine count.
if ($IsWindows -and $env:GITHUB_ACTIONS -eq 'true' -and $env:RUNNER_ENVIRONMENT -eq 'github-hosted') {
    foreach ($node in $ast.FindAll({ param($n)
        ($n -is [Management.Automation.Language.AssignmentStatementAst] -and $n.Left.Extent.Text -in '$policies', '$policyNames') -or
        ($n -is [Management.Automation.Language.FunctionDefinitionAst] -and $n.Name -in 'Set-Policies', 'Remove-Policies')
    }, $false)) { . ([scriptblock]::Create($node.Extent.Text)) }
    function Get-Policies { foreach ($key in $policyNames.Keys) { foreach ($name in $policyNames[$key]) { "$([Microsoft.Win32.Registry]::GetValue("HKEY_LOCAL_MACHINE\$policies\$key", $name, ''))" } } }
    Set-Policies 'C:\bt\webview'
    Assert-Text "--remote-debugging-port=$port --remote-debugging-port=$port C:\bt\webview" ((Get-Policies) -join ' ') 'the policies'
    Remove-Policies
    Assert-Text '' ((Get-Policies) -join '') 'no policy is left'
    Remove-Policies
}

# The comparison of two lists.
foreach ($case in @(@('a', 'b'), @('a', 'b'), $true), @(@('a', 'b'), @('a', 'b', 'c'), $false), @(@('a', 'b'), @('a'), $false), @(@('a', 'b'), @(), $false), @(@(), @(), $true), @(@(), @('a'), $false)) {
    $end = Get-End { Assert-Same $case[0] $case[1] 'the list' }
    if (($end -eq 'fine') -ne $case[2]) { throw "[$($case[0])] and [$($case[1])]: $end" }
}
function Get-Nothing { @() }
Assert-Text 'fine' (Get-End { Assert-Same @() (Get-Nothing) 'nothing' }) 'a function that gives back an empty list'
Assert-Text 'fine' (Get-End { Assert-Same (Get-Nothing) (Get-Nothing) 'nothing' }) 'two of them'
if ((Get-End { Assert-Same @('a') (Get-Nothing) 'one' }) -eq 'fine') { throw 'one line and nothing count as the same' }

# A window that never answers is not a quiet one.
$node = "$PSScriptRoot/update_trial_window.mjs"
$listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0); $listener.Start(); $port = $listener.LocalEndpoint.Port; $listener.Stop()
$answers = 'require("http").createServer((q, r) => r.end(JSON.stringify([{ type: "page", webSocketDebuggerUrl: "ws://127.0.0.1:1/x" }]))).listen(' + $port + ', "127.0.0.1")'
$deaf = Start-Process node -ArgumentList '-e', ('"' + $answers.Replace('"', '\"') + '"') -PassThru
try {
    Start-Sleep -Seconds 1
    foreach ($words in @('quiet', '1', '2'), @('sees', 'text', '2'), @('answer', 'text', 'OK', '2')) {
        $end = Get-End { Invoke-Window @words }
        if ($end -eq 'fine') { throw "$words passes with a window that does not answer" }
    }
} finally { if (!$deaf.HasExited) { $deaf.Kill() } }
'PASS the update trial counts, cleans up and compares, and refuses to run elsewhere'
# The last program was one that has to fail, and a runner goes by its number.
exit 0
