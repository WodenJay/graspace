Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;
public sealed class SmokeJob : IDisposable {
    [DllImport("kernel32", SetLastError=true)] static extern SafeFileHandle CreateJobObjectW(IntPtr attributes, IntPtr name);
    [DllImport("kernel32", SetLastError=true)] static extern bool AssignProcessToJobObject(SafeFileHandle job, IntPtr process);
    [DllImport("kernel32", SetLastError=true)] static extern bool SetInformationJobObject(SafeFileHandle job, int type, ref Limits limits, int size);
    // JOBOBJECT_EXTENDED_LIMIT_INFORMATION on Windows x64.
    [StructLayout(LayoutKind.Explicit, Size=144)] struct Limits { [FieldOffset(16)] public uint flags; }
    readonly SafeFileHandle job = CreateJobObjectW(IntPtr.Zero, IntPtr.Zero);
    public SmokeJob() {
        var limits = new Limits { flags = 0x2000 }; // JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        if (job.IsInvalid || !SetInformationJobObject(job, 9, ref limits, Marshal.SizeOf<Limits>())) throw new Win32Exception();
    }
    public void Add(IntPtr process) { if (!AssignProcessToJobObject(job, process)) throw new Win32Exception(); }
    public void Dispose() { job.Dispose(); }
}
'@

function Build-Fixture($snapshot) {
    $options = @()
    if ($env:CARGO_TARGET_DIR -eq "$env:GRASPACE_WORKTREE\target") { $options += '-Isolated' }
    & "$PSScriptRoot/../cargo-worktree.ps1" @options build-smoke $snapshot
    if ($LASTEXITCODE) { throw 'Build failed' }
    $bundle = "$env:GRASPACE_WORKTREE/target/debug/herdr"
    if (!(Test-Path "$bundle/herdr-core.exe")) { & "$PSScriptRoot/../bundle-herdr.ps1" }
    Copy-Item $bundle "$snapshot/herdr" -Recurse
}

function Invoke-Scenario($Scenario, $snapshot, $fixture) {
    $screenshots = "$env:GRASPACE_WORKTREE/target/ui-smoke/$($Scenario.BaseName)"
    $null = New-Item -ItemType Directory -Force $screenshots
    Get-ChildItem $screenshots -Filter '*.png' | Remove-Item
    Copy-Item $snapshot $fixture -Recurse
    $null = New-Item -ItemType Directory "$fixture/Graspace"
    # Discovery sees only these fixtures. The smoke backend substitutes a hidden shell.
    $null = New-Item -ItemType File "$fixture/pi.exe"
    $job = [SmokeJob]::new()
    try {
        & $Scenario.FullName
    } finally {
        $job.Dispose()
    }
}

function Invoke-SmokeTests($Scenarios) {
    $suite = Join-Path ([IO.Path]::GetTempPath()) "graspace-$([guid]::NewGuid())"
    $start = [Diagnostics.ProcessStartInfo]::new("$PSHOME/pwsh.exe")
    $start.CreateNoWindow = $true
    $start.UseShellExecute = $false
    $start.RedirectStandardInput = $true
    foreach ($arg in '-NoProfile','-File',"$PSScriptRoot/cleanup.ps1",$suite) { $start.ArgumentList.Add($arg) }
    $cleaner = [Diagnostics.Process]::Start($start)
    try {
        $snapshot = "$suite/bin"
        $null = New-Item -ItemType Directory $snapshot -Force
        Build-Fixture $snapshot
        foreach ($scenario in $Scenarios) {
            Write-Host "Running $($scenario.BaseName)"
            $fixture = "$suite/$($scenario.BaseName)"
            Invoke-Scenario $scenario $snapshot $fixture
            # The suite cleaner retries files still held by exiting child processes.
            Remove-Item -Recurse -Force -LiteralPath $fixture -ErrorAction SilentlyContinue
            Write-Host "Passed $($scenario.BaseName)"
        }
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
