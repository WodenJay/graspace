#Requires -Version 7
param([Parameter(Mandatory)][string]$Tag)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$null = New-Item -ItemType Directory -Force target/upgrade
$suffix = $IsWindows ? '.exe' : ''
# Match the earlier test selection: filtering to background changes Cargo's dependency
# features and rebuilds Ghostty. Releases that skipped tests need only the harness.
$tests = $env:WORKSPACE_TESTED -eq 'true' ? @('--workspace') : @('-p', 'gsp-daemon', '--test', 'background')
$probe = cargo test --locked @tests --no-run --message-format=json |
    ForEach-Object { $_ | ConvertFrom-Json } |
    Where-Object { $_.target.name -eq 'background' -and $_.executable }
Copy-Item $probe.executable "target/upgrade/background$suffix"

# App cases must never present a prerelease as a stable download.
$build = $env:CARGO_BUILD_BUILD_DIR ?? 'target/fixture/build'
$cases = @('same', 'failed', 'changed')
if ($Tag.Contains('-')) { $cases = @('stable') + $cases }
$null = New-Item -ItemType Directory target/fixture
try {
    Copy-Item Cargo.toml, Cargo.lock, crates, icons target/fixture -Recurse
    $manifest = 'target/fixture/Cargo.toml'
    foreach ($case in $cases) {
        $version = $case -in 'stable', 'failed' ? '0.0.0' : '0.0.0-0'
        (Get-Content $manifest) -replace '^version = ".*"$', "version = `"$version`"" | Set-Content $manifest
        if ($case -eq 'changed') {
            # Exercise an incompatible store without pinning the current format.
            $format = 'target/fixture/crates/gsp-daemon/src/records/format.rs'
            $source = Get-Content $format -Raw
            $old = $source -replace '"GSP\d+"', '"GSP0"'
            if ($old -eq $source) { throw 'Changed-core fixture retained current session format' }
            Set-Content $format $old -NoNewline
            Remove-Item -Recurse -Force target/fixture/herdr
            & "$PSScriptRoot/../bundle-herdr.ps1" fixture -Previous
            '0.1.22' | Set-Content target/fixture/crates/gsp-herdr-client/version.txt
        } elseif (!(Test-Path target/fixture/herdr)) {
            Copy-Item target/debug/herdr target/fixture -Recurse
        }
        $features = $case -eq 'failed' ? @('--features', 'gsp-daemon/upgrade-fixture') : @()
        cargo build --manifest-path $manifest --target-dir target/fixture/build --workspace --offline @features
        Copy-Item "target/fixture/build/debug/gsp-daemon$suffix", "target/fixture/build/debug/gsp-gui$suffix" target/fixture -Force
        & "$PSScriptRoot/stage.ps1" "v$version" -Profile fixture -Build "$build/debug/build" -OutputDir "target/upgrade/$case"
    }
} finally {
    Remove-Item -Recurse -Force target/fixture
}
