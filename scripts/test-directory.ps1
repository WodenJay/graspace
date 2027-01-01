function Invoke-WithTestDirectory([scriptblock]$Run) {
    $suite = Join-Path ([IO.Path]::GetTempPath()) "graspace-$([guid]::NewGuid())"
    $start = [Diagnostics.ProcessStartInfo]::new("$PSHOME/pwsh.exe")
    $start.CreateNoWindow = $true
    $start.UseShellExecute = $false
    $start.RedirectStandardInput = $true
    foreach ($arg in '-NoProfile','-File',"$PSScriptRoot/ui-smoke/cleanup.ps1",$suite) { $start.ArgumentList.Add($arg) }
    $cleaner = [Diagnostics.Process]::Start($start)
    try {
        $null = New-Item -ItemType Directory $suite
        & $Run $suite
    } finally {
        $cleaner.StandardInput.Close()
        if (!$cleaner.WaitForExit(15000)) {
            $cleaner.Kill()
            Remove-Item -Recurse -Force -LiteralPath $suite
            throw 'Fixture cleanup timed out'
        }
        $code = $cleaner.ExitCode
        $cleaner.Dispose()
        if ($code -or (Test-Path $suite)) { throw "Could not clean $suite" }
    }
}
