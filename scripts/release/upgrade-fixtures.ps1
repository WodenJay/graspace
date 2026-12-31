#Requires -Version 7
param([Parameter(Mandatory)][string]$Tag)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$null = New-Item -ItemType Directory -Force target/upgrade
$suffix = $IsWindows ? '.exe' : ''
# Send the existing background harness to the fresh runner, not a Rust toolchain.
$probe = cargo test --locked -p gsp-daemon --test background --no-run --message-format=json |
    ForEach-Object { $_ | ConvertFrom-Json } |
    Where-Object { $_.target.name -eq 'background' -and $_.executable }
Copy-Item $probe.executable "target/upgrade/background$suffix"

# App cases must never present a prerelease as a stable download.
$build = $env:CARGO_BUILD_BUILD_DIR ?? 'target/fixture/build'
$cases = @('same', 'failed', 'changed')
if ($Tag.Contains('-')) { $cases = @('stable') + $cases }
$null = New-Item -ItemType Directory target/fixture
try {
    Copy-Item Cargo.toml, Cargo.lock, crates target/fixture -Recurse
    $manifest = 'target/fixture/Cargo.toml'
    foreach ($case in $cases) {
        $version = $case -in 'stable', 'failed' ? '0.0.0' : '0.0.0-0'
        (Get-Content $manifest) -replace '^version = ".*"$', "version = `"$version`"" | Set-Content $manifest
        $daemon = 'target/fixture/crates/gsp-daemon/src/lib.rs'
        if ($case -eq 'failed') {
            # Fail only the disposable package, after adoption of the new pin, before answering any RPC.
            $fault = @'
    ready();
    gsp_herdr_client::Connection::connect(sessions.socket())?.pid()?;
    fs::write(home.join("adopted-core"), [])?;
    Err::<(), _>(io::Error::other("fixture failed after core handoff"))?;
'@
            (Get-Content $daemon) -replace '^    ready\(\);$', $fault | Set-Content $daemon
        } elseif ($case -eq 'changed') {
            Copy-Item crates/gsp-daemon/src/lib.rs $daemon -Force
            Remove-Item -Recurse -Force target/fixture/herdr
            & "$PSScriptRoot/../bundle-herdr.ps1" fixture -Previous
            '0.1.22' | Set-Content target/fixture/crates/gsp-herdr-client/version.txt
        } elseif (!(Test-Path target/fixture/herdr)) {
            Copy-Item target/debug/herdr target/fixture -Recurse
        }
        cargo build --manifest-path $manifest --target-dir target/fixture/build --workspace --offline
        Copy-Item "target/fixture/build/debug/gsp-daemon$suffix", "target/fixture/build/debug/gsp-gui$suffix" target/fixture -Force
        & "$PSScriptRoot/stage.ps1" "v$version" -Profile fixture -Build "$build/debug/build" -OutputDir "target/upgrade/$case"
    }
} finally {
    Remove-Item -Recurse -Force target/fixture
}
