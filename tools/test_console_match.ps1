# Console match in BUNT Classic: the button, the way back, what Play says meanwhile, and what happens when the player's
# own settings cannot be saved. The launcher's own code runs over stand-ins for its window. Nothing is started.
param([string]$Launcher = "$PSScriptRoot\..\release\jaxe.ps1")
$ErrorActionPreference = 'Stop'
$source = [IO.File]::ReadAllText((Resolve-Path -LiteralPath $Launcher))
$errors = $null
$ast = [Management.Automation.Language.Parser]::ParseInput($source, [ref]$null, [ref]$errors)
if ($errors) { throw $errors[0].Message }
foreach ($name in 'Get-ConsoleMatch', 'Get-MatchGaps', 'Test-MatchOn', 'Get-MatchText', 'Get-LevelPick', 'Remove-Star', 'Get-UserSwitches', 'Get-ProfileSlots', 'Write-ProfileSlots',
    'Get-SetupNow', 'Set-Setup', 'Get-SetupBefore', 'Start-ConsoleMatch', 'Stop-ConsoleMatch', 'Get-ExposureChoice', 'Get-ExactChoice') {
    $node = $ast.Find({ param($n) $n -is [Management.Automation.Language.FunctionDefinitionAst] -and $n.Name -eq $name }, $true)
    if (!$node) { throw "The launcher has no $name" }
    . ([scriptblock]::Create($node.Extent.Text))
}
foreach ($name in 'QualityLevels', 'QualityRows', 'QualityHeld', 'UnreadRows', 'Star', 'Defaults', 'LinkedUw', 'SeriesProfiles') {
    $node = $ast.Find({ param($n) $n -is [Management.Automation.Language.AssignmentStatementAst] -and $n.Left.Extent.Text -eq "`$$name" }, $true)
    . ([scriptblock]::Create($node.Extent.Text))
}

foreach ($row in $UnreadRows) { $QualityRows.Remove($row) }

# The window.
Add-Type -TypeDefinition @'
using System.Collections.Generic;
namespace Windows.Controls {
    public class WrapPanel { public List<object> Children = new List<object>(); public object Margin; }
    public class Border { public object CornerRadius, Padding, Margin, Visibility, Child; }
}
'@
function New-Fake {
    $fake = [pscustomobject]@{ Text = ''; Margin = ''; LineHeight = 0; Visibility = ''; IsEnabled = $true; Label = $null
        Children = (New-Object Collections.ArrayList); VerticalAlignment = ''; Click = $null }
    $fake | Add-Member ScriptMethod Add_Click { param($block) $this.Click = $block }
    $fake
}
function New-Btn($text) { $button = New-Fake; $button.Label = New-Fake; $button.Label.Text = $text; $button }
foreach ($name in 'New-Tb', 'New-Grid', 'New-Stack', 'New-Glyph') { Set-Item "function:$name" { New-Fake } }
foreach ($name in 'Res', 'Set-Val', 'Update-SlotButtons') { Set-Item "function:$name" { } }
function Set-Cell($element) { $element }
function Add-Kids($parent, $children) { foreach ($child in $children) { [void]$parent.Children.Add($child) }; $parent }
function TL($key, $english) { $english }
function T($key) { @{ 'lbl.Mods' = 'Mods (mods folder)'; 'lbl.D_reflection_quality' = 'Reflections' }[$key] }
function Reg-T($control, $key, $english) { if ($english) { $control.Text = $english } }
function New-UiSection { [pscustomobject]@{ Rows = (New-Fake) } }
function Show-Toast($text) { $script:toast = $text }
function Show-Msg($text) { $script:message = $text }
function Show-Tier { Update-MatchCard }
function Read-Form { $s.Extra = $xt.Text }
function Save-Settings { $script:saves++ }
$pGr = $null; $pPlBody = New-Fake; $boxes = @{}; $choices = @{}; $script:saves = 0
function Get-Part([string]$from, [string]$to) {
    $start = $source.IndexOf($from); $end = $source.IndexOf($to)
    if ($start -lt 0 -or $end -lt $start) { throw "The launcher no longer has: $from" }
    [scriptblock]::Create($source.Substring($start, $end - $start))
}
. (Get-Part '# Console match is on: said on Play too' '# Profiles: the cards of a series show only')
. (Get-Part '# Console match, and what goes with a result.' "`$sec = New-UiSection `$pGr 'Upscaling'")

$s = [ordered]@{}; foreach ($key in $Defaults.Keys) { $s[$key] = $Defaults[$key] }
foreach ($pair in (Get-ConsoleMatch).GetEnumerator()) { $choices[$pair.Key] = @($s[$pair.Key], $pair.Value) }
$s.Mods = 'On'; $choices.Mods = 'On', 'Off'
$s.Resolution = '1440p'; $choices.Resolution = '1440p', '4K'; $s.Ultrawide = 'Off'
$xt = [pscustomobject]@{ Text = 'JAXE_A=1' }; $s.Extra = 'JAXE_A=1'; $script:ready = $true
$own = ($s.GetEnumerator() | ForEach-Object { "$($_.Key)=$($_.Value)" }) -join "`n"
function Get-Shown { @(foreach ($pair in @('set', $uiMatchOn), @('back', $uiMatchBack), @('keep', $uiMatchKeep), @('note', $uiMatchNote)) { if ($pair[1].Visibility -eq 'Visible') { $pair[0] } }) -join ' ' }
function Assert($ok, [string]$case) { if (!$ok) { throw "FAIL $case (shown: $(Get-Shown); $($uiMatchState.Text))" }; "PASS $case" }

$dir = Join-Path ([IO.Path]::GetTempPath()) ('jaxe-match-' + [guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($dir)
$ProfFile = Join-Path $dir 'profiles.json'
try {
    Update-MatchCard
    Assert ((Get-Shown) -eq 'set' -and $matchAbout.Visibility -eq 'Visible' -and $null -eq $script:matchGaps) 'before, only Console match is offered, and it says what it does'
    . $uiMatchOn.Click
    Assert ((Get-Shown) -eq 'back keep note' -and !@(Get-MatchGaps $s).Count -and $s.Mods -eq 'Off' -and !$s.Extra) 'one press sets all of it'
    Assert ($uiMatchNoteText.Text -like 'Console match is on: *without your mods*') 'Play says that it is on'
    Assert ($matchAbout.Visibility -eq 'Collapsed' -and $matchWays.Visibility -eq 'Collapsed' -and $uiMatchState.Text -like 'Console match is on: *' -and
        $null -ne $script:matchGaps -and !$script:matchGaps.Count -and (Get-MatchHead 'x') -eq 'x') 'then one sentence, and nothing counts as changed'
    $kept = [IO.File]::ReadAllText($ProfFile)
    $s.Mods = 'On'; $s.D_reflection_quality = 'medium'
    Update-MatchCard
    Assert ((Get-Shown) -eq 'set back keep note' -and $uiMatchNoteText.Text -eq 'Console match, 2 settings changed: Reflections, Mods.' -and
        $uiMatchState.Text -like '*does not compare*' -and (Get-MatchHead "High $([char]0xB7) 1440p") -eq "Console match, 2 settings changed $([char]0xB7) 1440p") 'Play and the bar at the bottom say what was changed in it'
    Assert ((Test-MatchOn $s) -and (Get-MatchText $s) -eq 'Console match (2 settings changed)') 'it is on all the same, for the start and for the log'
    . $uiMatchOn.Click
    Assert (!@(Get-MatchGaps $s).Count -and [IO.File]::ReadAllText($ProfFile) -ceq $kept) 'pressed again, the saved settings stay the first ones'
    . $uiMatchNoteBack.Click
    Assert ((Get-Shown) -eq 'set' -and (($s.GetEnumerator() | ForEach-Object { "$($_.Key)=$($_.Value)" }) -join "`n") -ceq $own -and $xt.Text -eq 'JAXE_A=1') 'the way back brings back everything'
    Assert (!(Test-MatchOn $s)) 'and then it is off'
    . $uiMatchOn.Click
    . $uiMatchKeep.Click
    Assert ((Get-Shown) -eq '' -and $s.Mods -eq 'Off' -and $uiMatchState.Text) 'what is set can be kept'
    $s.Mods = 'On'
    foreach ($broken in '{', '{ "SlotBefore": { "Extra": "" } }') {
        [IO.File]::WriteAllText($ProfFile, $broken); $script:saves = 0; $script:message = ''
        Update-MatchCard
        Assert (!$uiMatchOn.IsEnabled -and $uiMatchState.Text -like '*cannot be read*') "offered only when it can be read: $broken"
        . $uiMatchOn.Click
        Assert ($script:message -like 'Console match is not on, and nothing was changed.*' -and !$script:saves -and $s.Mods -eq 'On' -and
            [IO.File]::ReadAllText($ProfFile) -ceq $broken) 'refused, and nothing changed'
    }
} finally { [IO.Directory]::Delete($dir, $true) }
