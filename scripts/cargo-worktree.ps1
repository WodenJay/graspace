#Requires -Version 7.5
# pwsh -File scripts/cargo-worktree.ps1 [-Isolated] <cargo arguments | ui-smoke [options]>

$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot
$common = git -C $repo rev-parse --path-format=absolute --git-common-dir
if ($LASTEXITCODE) { throw 'Cannot locate the main checkout' }
$main = Split-Path $common

# PowerShell's parameter binder can consume Cargo's -- separator as a switch.
$isolated = $args[0] -eq '-Isolated'
$arguments = $args
if ($isolated) { $arguments = @($args | Select-Object -Skip 1) }
# Only intercept the standard invocation. Leave custom profiles, targets and Cargo flags to Cargo.
$backgroundTest = $arguments[0] -eq 'test' -and $arguments[1] -eq '--test' -and
    $arguments[2] -eq 'background' -and ($arguments.Count -eq 3 -or $arguments[3] -eq '--')
if ($backgroundTest -and $arguments.Count -gt 4 -and $arguments[4] -notlike '-*') {
    $arguments = $arguments[0..3] + '--scenario' + $arguments[4..($arguments.Count - 1)]
}
if ($arguments[0] -in 'test', 't' -and $arguments -notcontains '--lib' -and !$env:GSP_TEST_HERDR) {
    # Without the real core, the background suite leaves out its real and endings scenarios.
    $version = (Get-Content "$repo/crates/gsp-herdr-client/version.txt" -Raw).Trim()
    $cores = "$repo/target/debug/herdr/herdr-core.exe", "$main/target/debug/herdr/herdr-core.exe"
    $core = $cores | Where-Object { (Test-Path $_) -and (& $_ --version) -eq "hc $version" } | Select-Object -First 1
    if (!$core) {
        & "$PSScriptRoot/bundle-herdr.ps1"
        $core = $cores[0]
    }
    $env:GSP_TEST_HERDR = $core
}
if ($backgroundTest -and !$isolated -and $repo -ne $main) {
    . "$PSScriptRoot/test-directory.ps1"
    Invoke-WithTestDirectory {
        param($suite)
        & "$PSScriptRoot/cargo-worktree.ps1" build-background $suite
        if ($LASTEXITCODE) { throw 'Background build failed' }
        $filters = @($arguments | Select-Object -Skip 4)
        $oldDaemon = $env:GSP_TEST_DAEMON
        $timer = [Diagnostics.Stopwatch]::StartNew()
        Push-Location "$repo/crates/gsp-daemon"
        try {
            $env:GSP_TEST_DAEMON = "$suite/gsp-daemon.exe"
            # PowerShell otherwise returns immediately for this Windows GUI-subsystem binary.
            & "$suite/background.exe" @filters | Out-Host
        } finally {
            Pop-Location
            $env:GSP_TEST_DAEMON = $oldDaemon
            [Console]::Error.WriteLine("[worktree] Background tests outside lock: $($timer.Elapsed.TotalSeconds.ToString('F1'))s")
        }
    }
    exit $LASTEXITCODE
}
$snapshot = $null
$background = $arguments[0] -eq 'build-background'
if ($background) {
    $snapshot = $arguments[1]
    $arguments = @('test', '--test', 'background', '--no-run', '--message-format=json-render-diagnostics')
} elseif ($arguments[0] -eq 'build-smoke') {
    $snapshot = $arguments[1]
    $arguments = @('build', '--workspace')
}
$devCommand = $arguments[0] -in 'build', 'b', 'check', 'c', 'clippy', 'run', 'r', 'test', 't', 'ui-smoke'
$program = 'cargo.exe'
if ($arguments[0] -eq 'ui-smoke') {
    $program = 'pwsh.exe'
    $arguments = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "$PSScriptRoot\ui-smoke.ps1") + @($arguments | Select-Object -Skip 1)
}

function Test-SharedTargetLock($path) {
    $path = [IO.Path]::GetFullPath($path)
    if (!$path.StartsWith("$env:CARGO_TARGET_DIR\", [StringComparison]::OrdinalIgnoreCase)) { return $false }

    # Probe without creating or truncating the file. Only sharing/lock violations qualify.
    try {
        [IO.File]::Open($path, 'Open', 'Write', 'ReadWrite, Delete').Dispose()
        return $false
    } catch {
        return ($_.Exception.GetBaseException().HResult -band 0xffff) -in 32, 33
    }
}

function Get-LockedOutput($line) {
    # LINK's localized quotes can be garbled. Cargo quotes both rename paths with backticks.
    if ($line -match '\bLNK1104:.*?([a-z]:[\\/].+\.\w+)') {
        if (Test-SharedTargetLock $Matches[1]) { return $Matches[1] }
    } elseif ($line -match 'failed to (remove file|rename) ') {
        foreach ($path in [regex]::Matches($line, '`([a-zA-Z]:[\\/][^`]+)`')) {
            if (Test-SharedTargetLock $path.Groups[1].Value) { return $path.Groups[1].Value }
        }
    }
}

function Get-CrateInputs {
    # Compare the actual checkout, including uncommitted edits and untracked files.
    $inputs = @{}
    foreach ($dir in [IO.Directory]::GetDirectories("$repo\crates")) {
        $name = [IO.Path]::GetFileName($dir)
        $files = [IO.Directory]::GetFiles($dir, '*', 'AllDirectories')
        # Both packages build ../../icons/build.rs and embed assets outside their crate.
        if ($name -in 'gsp-gui', 'gsp-daemon') {
            $files += [IO.Directory]::GetFiles("$repo\icons", '*', 'AllDirectories')
        }
        $files += "$repo\Cargo.toml"
        [Array]::Sort($files, [StringComparer]::Ordinal)
        $entries = foreach ($file in $files) {
            $hash = [Security.Cryptography.SHA256]::HashData([IO.File]::ReadAllBytes($file))
            $file.Substring($repo.Length) + ':' + [Convert]::ToHexString($hash)
        }
        $bytes = [Text.Encoding]::UTF8.GetBytes($entries -join "`n")
        $inputs[$name] = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($bytes))
    }
    $inputs
}

function Invoke-SharedCargo {
    $target = $env:CARGO_TARGET_DIR
    # clean -p only touches the selected profile. test/dev and bench/release share outputs.
    $profile = switch ($buildProfile) {
        'test' { 'dev' }
        'bench' { 'release' }
        default { $buildProfile }
    }
    if ($profile -notmatch '^[\w-]+$') { throw "Invalid Cargo profile: $profile" }
    $marker = Join-Path $target ".graspace-worktree-$profile"
    # Different --target selections can still share host build scripts.
    $selection = $targetFlags -join "`n"
    $owner = "$repo|$((Get-Item -Force "$repo\.git").LastWriteTimeUtc.Ticks)"
    $previous = $null
    if ([IO.File]::Exists($marker)) {
        try { $previous = [IO.File]::ReadAllText($marker) | ConvertFrom-Json -AsHashtable }
        catch [ArgumentException] { } # Interrupted marker: start cold.
        if ($previous.selection -cne $selection) { $previous = $null }
    }

    $inputs = Get-CrateInputs
    $clean = @()
    foreach ($name in @($inputs.Keys)) {
        if ($previous.inputs -and $previous.inputs[$name] -ceq $inputs[$name]) { continue }
        if ($previous.owner -ceq $owner) {
            # Keep local incremental builds. A partial build can leave older variants
            # (tests, other features) behind, so don't share this crate next switch.
            $inputs[$name] = $null
        } else {
            $clean += '-p', $name
        }
    }
    if ($clean -and [IO.Directory]::Exists($target)) {
        # Cargo handles downstream rebuilds. Cleaning also resolves Cargo.lock.
        $cleanTimer = [Diagnostics.Stopwatch]::StartNew()
        & cargo.exe clean @clean --profile $profile @targetFlags @resolutionFlags
        [Console]::Error.WriteLine("[worktree] Clean: $($cleanTimer.Elapsed.TotalSeconds.ToString('F1'))s")
        if ($LASTEXITCODE) { return }
    }

    # An interrupted build or an edit during compilation must not certify stale outputs.
    if ([IO.File]::Exists($marker)) { [IO.File]::Delete($marker) }
    & cargo.exe @config @arguments
    if ([IO.Directory]::Exists($target)) {
        $after = Get-CrateInputs
        foreach ($name in $after.Keys) {
            if ($inputs[$name] -cne $after[$name]) { $inputs[$name] = $null }
        }
        $state = @{ owner = $owner; selection = $selection; inputs = $inputs } | ConvertTo-Json -Compress
        [IO.File]::WriteAllText($marker, $state)
    }
}

function Get-IsolatedBuildDir {
    # GPUI repeats this path hundreds of times in sccache's Windows command line.
    $bytes = [Text.Encoding]::UTF8.GetBytes($repo.ToUpperInvariant())
    $hash = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($bytes))
    $path = Join-Path $main "target\$($hash.Substring(0, 8))"

    # Never let a short ID collision redirect cargo clean into another build.
    $owner = Join-Path $path ".graspace-$hash"
    if (![IO.Directory]::Exists($path)) {
        $null = New-Item -ItemType Directory -Path $path
        [IO.File]::WriteAllText($owner, '')
    } elseif (![IO.File]::Exists($owner)) {
        throw "Isolated build directory already in use: $path"
    }
    $path
}

$oldTarget = $env:CARGO_TARGET_DIR
$oldBuild = $env:CARGO_BUILD_BUILD_DIR
$oldWrapper = $env:RUSTC_WRAPPER
$oldWorktree = $env:GRASPACE_WORKTREE
$oldIncremental = $env:CARGO_INCREMENTAL
$oldAllowIncremental = $env:SCCACHE_ALLOW_INCREMENTAL
Push-Location $repo
try {
    if ($arguments[0] -eq 'fmt') {
        & $program @arguments
        exit $LASTEXITCODE
    }
    $localTarget = Join-Path $repo 'target'
    # Keep unwrapped Cargo commands in the main checkout out of the shared cache.
    $env:CARGO_TARGET_DIR = ($isolated -or $repo -eq $main) ? $localTarget : (Join-Path $main 'target\wt')
    $env:GRASPACE_WORKTREE = $repo

    # An explicit Cargo target takes precedence over the environment, even on retry.
    $explicitTarget = $null
    $resolutionFlags = @()
    $targetFlags = @()
    $buildProfile = $env:CARGO_BUILD_PROFILE ?? ($arguments[0] -eq 'bench' ? 'release' : 'dev')
    for ($i = 0; $i -lt $arguments.Count -and $arguments[$i] -ne '--'; $i++) {
        if ($arguments[$i] -in '--locked', '--offline', '--frozen') { $resolutionFlags += $arguments[$i] }
        elseif ($arguments[$i] -eq '--target-dir') { $explicitTarget = $arguments[++$i] }
        elseif ($arguments[$i] -match '^--target-dir=(.+)$') { $explicitTarget = $Matches[1] }
        elseif ($arguments[$i] -eq '--target') { $targetFlags += '--target', $arguments[++$i] }
        elseif ($arguments[$i] -match '^--target=(.+)$') { $targetFlags += '--target', $Matches[1] }
        elseif ($arguments[$i] -cmatch '^(-[qv]*r|--release$)') { $buildProfile = 'release' }
        elseif ($arguments[$i] -eq '--profile') { $buildProfile = $arguments[++$i] }
        elseif ($arguments[$i] -match '^--profile=(.+)$') { $buildProfile = $Matches[1] }
    }
    if (!$targetFlags -and $env:CARGO_BUILD_TARGET) { $targetFlags = @('--target', $env:CARGO_BUILD_TARGET) }
    $devBuild = $devCommand -and $buildProfile -in 'dev', 'test'
    if ($devBuild -and $program -eq 'cargo.exe' -and $arguments[0] -notin 'run', 'r' -and
        !($arguments -cmatch '^(-p|--package|--exclude|--manifest-path|--(all-|no-default-)?features|-F)')) {
        # Match UI smoke and Clippy so switching commands doesn't rebuild GPUI. The code stays inert without GSP_SMOKE.
        $arguments = @($arguments[0], '--features', 'gsp-gui/ui-smoke,gsp-daemon/ui-smoke') + @($arguments | Select-Object -Skip 1)
    }
    $shared = !$explicitTarget -and $env:CARGO_TARGET_DIR -ne $localTarget
    if ($shared -and ($targetFlags | Where-Object { $_ -ne '--target' -and $_ -notlike '*-windows-*' })) {
        throw 'Cross-platform checks can stall every worktree. Leave them to CI, or pass -Isolated.'
    }
    $refresh = $shared -and $program -eq 'cargo.exe' -and $arguments[0] -cnotin 'clean', 'metadata', 'tree', '--version', '-V'
    $retry = $false
    $locked = $null
    for ($attempt = 0; $attempt -lt 2; $attempt++) {
        # Snapshot runs need the lock only through the fixture copy.
        $executables = @{}
        $mutex = $null
        if ($program -eq 'cargo.exe') {
            $mutex = & "$PSScriptRoot\enter-worktree-lock.ps1" -Target ($explicitTarget ?? $env:CARGO_TARGET_DIR) -Worktree $repo -Command "$arguments"
            $held = [Diagnostics.Stopwatch]::StartNew()
        }
        try {
            # Only repeated builds benefit from incremental state. sccache still caches dependencies.
            $config = @()
            if ($devBuild -and !$env:CI -and $program -eq 'cargo.exe') {
                # sccache hashes CARGO_INCREMENTAL, so setting it would split the dependency cache by mode.
                $env:CARGO_INCREMENTAL = $null
                $incremental = !$isolated -and !$locked -and $oldIncremental -ne '0'
                $config = @('--config', "build.incremental=$("$incremental".ToLower())")
                if ($incremental) { $env:SCCACHE_ALLOW_INCREMENTAL = $oldAllowIncremental ?? '1' }
            }
            if (!$explicitTarget -and $repo -ne $main -and $env:CARGO_TARGET_DIR -eq $localTarget) {
                $env:CARGO_BUILD_BUILD_DIR = Get-IsolatedBuildDir
            }
            & {
                if ($refresh -and !$locked) {
                    Invoke-SharedCargo
                } else {
                    & $program @config @arguments
                }
            } 2>&1 | ForEach-Object {
                if ($shared -and !$locked) { $locked = Get-LockedOutput "$_" }
                if ($_ -is [System.Management.Automation.ErrorRecord]) {
                    if ("$_" -match 'sccache:.*os error 206') { $retry = $true }
                    [Console]::Error.WriteLine("$_")
                } elseif ($background) {
                    $artifact = $_ | ConvertFrom-Json
                    if ($artifact.executable) { $executables[$artifact.target.name] = $artifact.executable }
                } else {
                    $_
                }
            }
            if (!$LASTEXITCODE -and $background) {
                Copy-Item -LiteralPath $executables['background'] "$snapshot/background.exe"
                Copy-Item -LiteralPath $executables['gsp-daemon'] "$snapshot/gsp-daemon.exe"
            } elseif (!$LASTEXITCODE -and $snapshot) {
                # Snapshot the successful target (including a retry) before releasing its lock.
                $debug = Join-Path $env:CARGO_TARGET_DIR 'debug'
                Copy-Item "$debug/gsp-gui.exe","$debug/gsp-daemon.exe" $snapshot
            }
        } finally {
            if ($mutex) {
                $mutex.ReleaseMutex()
                $mutex.Dispose()
                [Console]::Error.WriteLine("[worktree] Held build lock: $($held.Elapsed.TotalSeconds.ToString('F1'))s")
            }
        }
        if ($attempt -or !$LASTEXITCODE -or !($locked -or $retry)) { exit $LASTEXITCODE }
        if ($locked) {
            Write-Warning "Shared build output is locked: $locked. Retrying with -Isolated."
            $env:CARGO_TARGET_DIR = $localTarget
        }
        if ($retry) {
            Write-Warning 'sccache hit the Windows command length limit. Retrying without it.'
            $env:RUSTC_WRAPPER = ''
        }
    }
} finally {
    $env:CARGO_TARGET_DIR = $oldTarget
    $env:CARGO_BUILD_BUILD_DIR = $oldBuild
    $env:RUSTC_WRAPPER = $oldWrapper
    $env:GRASPACE_WORKTREE = $oldWorktree
    $env:CARGO_INCREMENTAL = $oldIncremental
    $env:SCCACHE_ALLOW_INCREMENTAL = $oldAllowIncremental
    Pop-Location
}
