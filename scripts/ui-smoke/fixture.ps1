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

function Copy-Fixture {
    $target = $env:CARGO_TARGET_DIR
    $mutex = & "$PSScriptRoot/../enter-worktree-lock.ps1" -Target $target
    try {
        # Re-enter the wrapper's mutex on this same thread through the fixture copy.
        $options = @()
        if ($target -eq "$env:GRASPACE_WORKTREE\target") { $options += '-Isolated' }
        & "$PSScriptRoot/../cargo-worktree.ps1" @options build -p gsp-gui -p gsp-daemon --features ui-smoke
        if ($LASTEXITCODE) { throw 'Build failed' }
        Copy-Item "$target/debug/gsp-gui.exe","$target/debug/gsp-daemon.exe" $fixture
        $bundle = "$env:GRASPACE_WORKTREE/target/debug/herdr"
        if (!(Test-Path "$bundle/herdr-core.exe")) { & "$PSScriptRoot/../bundle-herdr.ps1" }
        Copy-Item $bundle "$fixture/herdr" -Recurse
    } finally { $mutex.ReleaseMutex(); $mutex.Dispose() }
}

function Invoke-Scenario($Scenario) {
    $screenshots = "$env:GRASPACE_WORKTREE/target/ui-smoke/$($Scenario.BaseName)"
    $null = New-Item -ItemType Directory -Force $screenshots
    Get-ChildItem $screenshots -Filter '*.png' | Remove-Item
    $fixture = Join-Path ([IO.Path]::GetTempPath()) "graspace-$([guid]::NewGuid())"
    $start = [Diagnostics.ProcessStartInfo]::new("$PSHOME/pwsh.exe")
    $start.CreateNoWindow = $true
    $start.UseShellExecute = $false
    $start.RedirectStandardInput = $true
    foreach ($arg in '-NoProfile','-File',"$PSScriptRoot/cleanup.ps1",$fixture) { $start.ArgumentList.Add($arg) }
    $cleaner = [Diagnostics.Process]::Start($start)
    $job = $null
    try {
        $job = [SmokeJob]::new()
        $null = New-Item -ItemType Directory "$fixture/Graspace" -Force
        Copy-Fixture
        & $Scenario.FullName
    } finally {
        if ($job) { $job.Dispose() }
        $cleaner.StandardInput.Close()
        if (!$cleaner.WaitForExit(15000)) {
            $cleaner.Kill()
            Remove-Item -Recurse -Force -LiteralPath $fixture
            throw 'Fixture cleanup timed out'
        }
        $code = $cleaner.ExitCode
        $cleaner.Dispose()
        if ($code -or (Test-Path $fixture)) { throw "Could not clean $fixture" }
    }
}
