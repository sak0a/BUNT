# What the PowerShell launcher takes for the folder of the player's things and for the cache, in each of these stand-ins
# for %LOCALAPPDATA%. src-tauri/src/saves/home/tests.rs compares it with the rule of this launcher and of the engine.
param([Parameter(Mandatory)][string]$Release, [Parameter(Mandatory)][string]$Cases)
. (Join-Path $PSScriptRoot 'source.ps1')
$slash = [IO.Path]::DirectorySeparatorChar
foreach ($name in 'Get-DataHome', 'Test-DeadLink', 'Get-DefaultCache') { . (New-Piece (Find-Function $name).Extent.Text.Replace('\', "$slash")) }
foreach ($case in Get-ChildItem -LiteralPath $Cases -Directory | Sort-Object { [int]$_.Name }) {
    $env:LOCALAPPDATA = $case.FullName
    "$(Get-DataHome)|$(Get-DefaultCache)"
}
