#Requires -Version 7
param([string]$Commit = 'HEAD', [switch]$WaitAll, [switch]$Dispatch)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$sha = git rev-parse --verify "$Commit^{commit}"
$branch = git branch --show-current
if (!$branch) { throw 'Run from the task branch' }

# A run can take a few seconds to appear. Never fall back to another commit's run.
$event = $Dispatch ? 'workflow_dispatch' : 'push'
$deadline = [DateTime]::UtcNow.AddMinutes(2)
while ($true) {
    $id = gh run list --workflow ci.yml --event $event --branch $branch --commit $sha --limit 1 --json databaseId --jq '.[0].databaseId // empty'
    if ($id) { break }
    if ([DateTime]::UtcNow -ge $deadline) { throw "No $event CI for $branch at $sha" }
    Start-Sleep -Seconds 5
}

$last = ''
while ($true) {
    $run = gh run view $id --json headSha,status,conclusion,url,jobs | ConvertFrom-Json
    if ($run.headSha -ne $sha) { throw "Unexpected SHA for $($run.url)" }
    $failed = @($run.jobs | Where-Object conclusion -In failure,timed_out,action_required,startup_failure)
    $summary = ($run.jobs | ForEach-Object { "$($_.name): $($_.conclusion ? $_.conclusion : $_.status)" }) -join '; '
    if ($summary -ne $last) {
        Write-Host "$($run.url) $summary"
        $last = $summary
    }
    $done = $run.status -eq 'completed'
    if (($failed.Count -and !$WaitAll) -or ($done -and $run.conclusion -ne 'success')) {
        foreach ($job in $failed) {
            $steps = $job.steps | Where-Object conclusion -eq failure
            Write-Host "$($job.name): $($steps.name -join ', ') $($job.url)"
        }
        throw "CI not green for $sha ($($run.status) $($run.conclusion)): $($run.url)"
    }
    if ($done) { break }
    Start-Sleep -Seconds 10
}
Write-Host "CI passed for $sha"
