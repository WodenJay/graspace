#Requires -Version 7
param([string]$Profile = 'debug')
$ErrorActionPreference = 'Stop'
$version = (Get-Content "$PSScriptRoot/../crates/gsp-herdr-client/version.txt" -Raw).Trim()
$platform = if ($IsWindows) { 'windows' } elseif ($IsMacOS) { 'macos' } else { 'linux' }
$arch = switch ([Runtime.InteropServices.RuntimeInformation]::OSArchitecture) {
    'X64' { 'x86_64' }
    'Arm64' { 'aarch64' }
}
$target = "$platform-$arch"
$hash = @{
    'windows-x86_64' = '453e31fdb4827b087ae0e8e596e73882fe66be0d6c9e9d27afe4a90f8b31d723'
    'linux-x86_64' = 'c2779a183d8dae5183e08a3492b7fcb24e95d5da26386428365a884a9c02066d'
    'macos-aarch64' = '42627cb9328d181b80aaa82f64e4f404fd7df12f9f8c723269d7208d5ea76d09'
}[$target]
if (!$hash) { throw "Unsupported platform: $target" }
$ext = $IsWindows ? 'zip' : 'tar.gz'
$archive = Join-Path ([IO.Path]::GetTempPath()) "herdr-$([guid]::NewGuid()).$ext"
$path = Join-Path (Split-Path $PSScriptRoot) "target/$Profile/herdr"
try {
    Invoke-WebRequest "https://releases.herdr.dev/core/$version/herdr-core-$target.$ext" -OutFile $archive
    if ((Get-FileHash $archive).Hash -ne $hash) { throw 'herdr-core checksum mismatch' }
    $null = New-Item -ItemType Directory -Force -Path $path
    if ($IsWindows) {
        Expand-Archive $archive -DestinationPath $path -Force
    } else {
        tar -xzf $archive -C $path
        if ($LASTEXITCODE) { throw 'Cannot extract herdr-core' }
    }
} finally {
    Remove-Item $archive -ErrorAction SilentlyContinue
}
