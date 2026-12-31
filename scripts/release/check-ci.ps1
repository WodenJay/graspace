#Requires -Version 7
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$tag = $env:GITHUB_REF_NAME
if ($env:GITHUB_EVENT_NAME -eq 'workflow_dispatch') {
    # Retry a failed release without moving the tag or building main's sources.
    $tag = $env:RETRY_TAG
    if ($tag -cnotmatch '^v[0-9]+\.[0-9]+\.[0-9]+(-[a-zA-Z0-9.-]+)?$') { throw "Invalid release tag: $tag" }
    git fetch --no-tags --depth=1 origin "refs/tags/$tag"
    git checkout --detach FETCH_HEAD
}
$commit = git rev-parse HEAD
$metadata = cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
$version = ($metadata.packages | Where-Object name -eq 'gsp-core').version
if ($tag -cne "v$version") { throw "Tag $tag does not match app version $version" }
"tag=$tag" >> $env:GITHUB_OUTPUT
"commit=$commit" >> $env:GITHUB_OUTPUT

$found = $false
$notes = foreach ($line in Get-Content CHANGELOG.md) {
    if ($line.StartsWith('## ')) { $found = $line.TrimEnd() -ceq "## $tag" }
    elseif ($found) { $line }
}
$notes = ($notes -join "`n").Trim()
if (!$notes) { throw "CHANGELOG.md has no notes for $tag" }
$delimiter = New-Guid
"notes<<$delimiter`n$notes`n$delimiter" >> $env:GITHUB_OUTPUT

# A PR run tests a synthetic merge commit. Only reuse the branch push for this exact SHA.
$endpoint = "repos/$env:GITHUB_REPOSITORY/actions/workflows/ci.yml/runs?event=push&head_sha=$commit&per_page=1"
$run = (gh api $endpoint | ConvertFrom-Json).workflow_runs | Select-Object -First 1
if ($run) {
    Write-Host "Checking $($run.html_url)"
    while ($run.status -ne 'completed') {
        Start-Sleep -Seconds 20
        $run = gh api "repos/$env:GITHUB_REPOSITORY/actions/runs/$($run.id)" | ConvertFrom-Json
    }
    if ($run.conclusion -eq 'success') {
        Write-Host "Reusing successful checks for $commit"
        'check=false' >> $env:GITHUB_OUTPUT
        return
    }
    if ($run.conclusion -ne 'cancelled') { throw "CI ended with $($run.conclusion): $($run.html_url)" }
}
Write-Host 'No completed CI available; running checks before packaging.'
'check=true' >> $env:GITHUB_OUTPUT
