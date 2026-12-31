#Requires -Version 7
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$metadata = cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
$version = ($metadata.packages | Where-Object name -eq 'gsp-core').version
if ($env:GITHUB_REF_NAME -cne "v$version") { throw "Tag $env:GITHUB_REF_NAME does not match app version $version" }

# A PR run tests a synthetic merge commit. Only reuse the branch push for this exact SHA.
$endpoint = "repos/$env:GITHUB_REPOSITORY/actions/workflows/ci.yml/runs?event=push&head_sha=$env:GITHUB_SHA&per_page=1"
$run = (gh api $endpoint | ConvertFrom-Json).workflow_runs | Select-Object -First 1
if ($run) {
    Write-Host "Checking $($run.html_url)"
    while ($run.status -ne 'completed') {
        Start-Sleep -Seconds 20
        $run = gh api "repos/$env:GITHUB_REPOSITORY/actions/runs/$($run.id)" | ConvertFrom-Json
    }
    if ($run.conclusion -eq 'success') {
        Write-Host "Reusing successful checks for $env:GITHUB_SHA"
        'check=false' >> $env:GITHUB_OUTPUT
        return
    }
    if ($run.conclusion -ne 'cancelled') { throw "CI ended with $($run.conclusion): $($run.html_url)" }
}
Write-Host 'No completed CI available; running checks before packaging.'
'check=true' >> $env:GITHUB_OUTPUT
