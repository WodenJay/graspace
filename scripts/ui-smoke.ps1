#Requires -Version 7.5
param([string]$Name)
$ErrorActionPreference = 'Stop'
$root = Join-Path $PSScriptRoot 'ui-smoke'
$all = @(Get-ChildItem "$root/scenarios" -Filter '*.ps1' -File | Sort-Object Name)
$names = $PSBoundParameters.ContainsKey('Name') ? ($Name -split ',').Trim() : $all.BaseName
foreach ($scenario in $names) {
    if ($args -or $scenario -notin $all.BaseName) { throw "Choose scenarios: $($all.BaseName -join ', ')" }
}
$selected = @($all | Where-Object { $_.BaseName -in $names })
. "$root/fixture.ps1"
. "$root/window.ps1"
Invoke-SmokeTests $selected
