# Every switch JAXE_X can also be given as BUNT_X. Runs on every system.
param([string]$Launcher = "$PSScriptRoot\..\release\jaxe.ps1")
$ErrorActionPreference = 'Stop'
$errors = $null
$ast = [Management.Automation.Language.Parser]::ParseFile((Resolve-Path $Launcher), [ref]$null, [ref]$errors)
if ($errors) { throw $errors[0] }
$found = $ast.FindAll({ param($n) $n -is [Management.Automation.Language.FunctionDefinitionAst] -and $n.Name -in 'Use-OwnNames', 'Get-UserSwitches' }, $true)
if (@($found).Count -ne 2) { throw 'Use-OwnNames and Get-UserSwitches are not both there' }
foreach ($node in $found) { . ([scriptblock]::Create($node.Extent.Text)) }
function Assert-Same($expected, $real, $case) { if ("$expected" -cne "$real") { throw "${case}: expected [$expected], got [$real]" } }

# Advanced switches. crates/jaxe-core/src/own_names.rs and launcher/tests/switches.test.mjs have the same cases.
foreach ($case in @(
    @('BUNT_A=1; bunt_b= x y ;JAXE_C=3', 'JAXE_A=1; JAXE_B= x y ;JAXE_C=3'),
    @('JAXE_A=0;BUNT_A=1', 'JAXE_A=0;JAXE_A=1'),
    @('BUNT_INPUT_SCRIPT=a;BUNT_A=1', 'JAXE_A=1'),
    @('BUNT_A', 'BUNT_A'), @('BUNT_=1', 'BUNT_=1'), @('BUNT_A =1', 'BUNT_A =1'), @("BUNT_$([char]0xe9)=1", "BUNT_$([char]0xe9)=1"),
    @('X=BUNT_A=1', 'X=BUNT_A=1'), @('JAXE_A=BUNT_B', 'JAXE_A=BUNT_B'), @('', ''))) {
    Assert-Same $case[1] (Get-UserSwitches $case[0]) $case[0]
}
Assert-Same 'JAXE_A=1;;JAXE_INPUT_SCRIPT=a;' (Get-UserSwitches 'BUNT_A=1;;BUNT_INPUT_SCRIPT=a;' -Typing) 'typing'
Assert-Same 'JAXE_A=1' (Get-UserSwitches 'BUNT_A=1;' -Typing:$null) 'without -NoGui'

# The environment of the launcher.
$names = 'BUNT_TEST_ONE', 'JAXE_TEST_ONE', 'BUNT_TEST_TWO', 'JAXE_TEST_TWO', 'BUNT_TEST_SAME', 'JAXE_TEST_SAME', 'BUNT_TEST-X', 'JAXE_TEST-X'
try {
    $env:BUNT_TEST_ONE = '1'; $env:BUNT_TEST_TWO = 'ours'; $env:JAXE_TEST_TWO = 'theirs'; $env:JAXE_TEST_SAME = $env:BUNT_TEST_SAME = '3'
    [Environment]::SetEnvironmentVariable('BUNT_TEST-X', '4')
    Assert-Same 'BUNT_TEST_TWO' (@(Use-OwnNames) -join ' ') 'the one whose value does not count'
    Assert-Same '1' $env:JAXE_TEST_ONE 'our name alone'
    Assert-Same 'theirs' $env:JAXE_TEST_TWO 'both names'
    Assert-Same '3' $env:JAXE_TEST_SAME 'both names with one value'
    Assert-Same '' "$env:BUNT_TEST_ONE$env:BUNT_TEST_TWO$env:BUNT_TEST_SAME" 'what the game would get beside it'
    Assert-Same '4' ([Environment]::GetEnvironmentVariable('BUNT_TEST-X')) 'no switch'
    # A second start in the same console, and one without any.
    Assert-Same 0 @(Use-OwnNames).Count 'nobody is told twice'
    Assert-Same '1' $env:JAXE_TEST_ONE 'again'
} finally { foreach ($name in $names) { [Environment]::SetEnvironmentVariable($name, $null) } }

# It has to come before the first switch is read, and after BUNT.exe had its turn: that one has to see both names, or
# nobody would say which of them counts.
$text = $ast.Extent.Text
$at = $text.IndexOf("`n`$UnheardSwitches = @(Use-OwnNames)")
if ($at -lt 0 -or $at -gt $text.IndexOf('$OwnSwitches = @{}')) { throw 'Use-OwnNames comes too late' }
if ($at -lt $text.IndexOf('(Open-NextLauncher "$PSScriptRoot')) { throw 'Use-OwnNames hides a name from BUNT.exe' }
if (@([regex]::Matches($text, 'UnheardSwitches -join')).Count -ne 2) { throw 'the names are not said with and without a window' }
if ($at -lt $text.IndexOf('$env:JAXE_LAUNCHER_READY) { Remove-Item')) { throw 'Use-OwnNames comes before the switches of the last game are gone' }
'PASS switches under both names'
