# Return an owned mutex. Callers release it in finally on the acquiring thread.
param([string]$Target, [switch]$Desktop, [string]$Worktree, [string]$Command)

$ErrorActionPreference = 'Stop'
if ($Desktop) {
    $resource = 'UI smoke desktop'
    $key = 'desktop'
} else {
    $resource = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Target).TrimEnd('\')
    $key = $resource.ToUpperInvariant().Replace('\', '/')
}

# Lets a waiter see who holds the lock. Advisory only: the mutex decides ownership.
$holderFile = Join-Path ([IO.Path]::GetTempPath()) "graspace-lock-$([Convert]::ToHexString([Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes($key))).Substring(0, 16)).json"
function Write-Holder {
    $holder = try { Get-Content -LiteralPath $holderFile -Raw -ErrorAction Stop | ConvertFrom-Json } catch { }
    if (!$holder -or !(Get-Process -Id $holder.pid -ErrorAction Ignore)) { return }
    $held = ((Get-Date) - $holder.since).TotalMinutes.ToString('F1')
    [Console]::Error.WriteLine("[worktree] Held for ${held}min by PID $($holder.pid) in $($holder.worktree): $($holder.command)")
}

$mutex = [Threading.Mutex]::new($false, "Local\Graspace-$key")
$timer = [Diagnostics.Stopwatch]::StartNew()
$waiting = $false
try {
    if (!$mutex.WaitOne(5000)) {
        $waiting = $true
        [Console]::Error.WriteLine("[worktree] Waiting for $resource (5s)")
        do { Write-Holder } until ($mutex.WaitOne(60000))
    }
} catch [Threading.AbandonedMutexException] {
    # Windows transferred ownership when the previous process exited.
}
if ($waiting) {
    $seconds = [math]::Round($timer.Elapsed.TotalSeconds, 1)
    [Console]::Error.WriteLine("[worktree] Acquired $resource after ${seconds}s")
}
try {
    @{ pid = $PID; since = Get-Date; worktree = $Worktree; command = $Command } | ConvertTo-Json -Compress |
        Set-Content -LiteralPath $holderFile -ErrorAction Stop
} catch { } # A waiter may be reading it.
$mutex
