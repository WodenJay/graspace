#Requires -Version 7.5
param([string]$Name)
$ErrorActionPreference = 'Stop'
$root = Join-Path $PSScriptRoot 'ui-smoke'
$all = @(Get-ChildItem "$root/scenarios" -Filter '*.ps1' -File | Sort-Object Name)
$selected = @($all | Where-Object { !$Name -or $_.BaseName -eq $Name })
if (!$selected -or $args) { throw "Choose a scenario: $($all.BaseName -join ', ')" }
. "$root/fixture.ps1"
. "$root/window.ps1"
foreach ($scenario in $selected) {
    Write-Host "Running $($scenario.BaseName)"
    Invoke-Scenario $scenario
    Write-Host "Passed $($scenario.BaseName)"
}
