function Invoke-Window([string[]]$Steps, [string]$Size, [switch]$UpgradeReopen, [string]$OverviewTheme) {
    $start = [Diagnostics.ProcessStartInfo]::new("$fixture/gsp-gui.exe")
    $start.WorkingDirectory = "$fixture/Graspace"
    $start.CreateNoWindow = $true
    $start.UseShellExecute = $false
    $start.RedirectStandardInput = $true
    $start.RedirectStandardError = $true
    $start.StandardInputEncoding = [Text.UTF8Encoding]::new($false)
    foreach ($key in 'HOME','USERPROFILE','APPDATA','LOCALAPPDATA','TEMP','TMP','XDG_DATA_HOME','XDG_CACHE_HOME','XDG_STATE_HOME','XDG_CONFIG_HOME','GSP_DATA_DIR') {
        $start.Environment[$key] = $fixture
    }
    foreach ($key in @($start.Environment.Keys)) {
        if ($key -like 'HC_*' -or $key -like 'OPENCODE_*') { $start.Environment.Remove($key) | Out-Null }
    }
    $start.Environment['PI_CODING_AGENT_DIR'] = "$fixture/pi"
    $start.Environment['PI_CODING_AGENT_SESSION_DIR'] = "$fixture/pi/sessions"
    $start.Environment['GSP_HERDR'] = "$fixture/herdr/herdr-core.exe"
    $start.Environment['GSP_SMOKE'] = $screenshots
    $start.Environment['GSP_SMOKE_SIZE'] = $Size
    if ($OverviewTheme) {
        # Multiple windows share one daemon in this fixture.
        Set-Content "$fixture/overview-theme" $OverviewTheme -NoNewline
        $start.Environment['GSP_SMOKE_OVERVIEW'] = '1'
    }
    if ($UpgradeReopen) { $start.Environment['GSP_UPGRADE_REOPEN'] = '1' }
    $start.Environment['CLAUDE_CONFIG_DIR'] = "$fixture/claude"
    $start.Environment['CODEX_HOME'] = "$fixture/codex"
    $start.Environment['OPENCODE_DB'] = "$fixture/opencode.db"
    $start.Environment['PATH'] = "$fixture;$PSHOME;$env:SystemRoot/System32;$env:SystemRoot"
    if ($Scenario.BaseName -in 'graph','session-content','editor-trees','editor-subfolder','editor-search','editor-reference','editor-palettes','editor-narrow') {
        $start.Environment['PATH'] += ';' + (Split-Path (Get-Command git.exe).Source)
    }
    $start.Environment['POWERSHELL_TELEMETRY_OPTOUT'] = '1'
    $start.Environment['POWERSHELL_UPDATECHECK'] = 'Off'
    $start.Environment['PSModuleAnalysisCachePath'] = "$fixture/modules"
    Write-Host 'Starting hidden GUI'
    $process = [Diagnostics.Process]::Start($start)
    try {
        $job.Add($process.Handle)
        $stderr = $process.StandardError.ReadToEndAsync()
        foreach ($step in $Steps) { $process.StandardInput.WriteLine($step) }
        $process.StandardInput.Close()
        # Long scenarios such as graph pass 60s while other worktrees build.
        if (!$process.WaitForExit(180000)) { throw 'GUI timed out' }
        if ($UpgradeReopen) {
            if (!$process.ExitCode -or (Test-Path "$screenshots/rollback.png")) {
                throw 'The installer must handle a failed reopen without an error window'
            }
            return
        }
        if ($process.ExitCode) {
            $message = if (Test-Path "$fixture/Graspace/smoke-error") { [IO.File]::ReadAllText("$fixture/Graspace/smoke-error") } elseif ($stderr.Wait(1000)) { $stderr.Result } else { 'stderr unavailable' }
            [Console]::Error.WriteLine($message)
            throw "GUI failed ($($process.ExitCode))"
        }
        foreach ($step in $Steps) {
            if ($step -match '^capture (.+)$' -and !(Test-Path "$screenshots/$($Matches[1]).png")) { throw "Missing $step" }
        }
    } finally {
        if (!$process.HasExited) { $process.Kill(); $process.WaitForExit() }
        $process.Dispose()
        Write-Host 'Closed GUI'
    }
}
