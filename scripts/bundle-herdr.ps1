#Requires -Version 7
param([string]$Profile = 'debug', [switch]$Previous)
$ErrorActionPreference = 'Stop'
$version = (Get-Content "$PSScriptRoot/../crates/gsp-herdr-client/version.txt" -Raw).Trim()
$platform = if ($IsWindows) { 'windows' } elseif ($IsMacOS) { 'macos' } else { 'linux' }
$arch = switch ([Runtime.InteropServices.RuntimeInformation]::OSArchitecture) {
    'X64' { 'x86_64' }
    'Arm64' { 'aarch64' }
}
$target = "$platform-$arch"
if ($Previous) {
    # Paired with the daemon built for the older install-test package.
    $version = '0.1.22'
    $hash = @{
        'windows-x86_64' = '37cae9d6c522e205efcdb55a42d354285f41b8cbb4c6e60fb505b73b151966c9'
        'linux-x86_64' = '3054ec3992ce80c5715d721caa9dcefa6056721d15dc113f4750afce763ba5df'
        'macos-aarch64' = '90798daadefa8d126b90ef0bcdbe9c7dda9c6cfbf011a247065ab5da348f350e'
    }[$target]
} else {
    $hash = @{
        'windows-x86_64' = '453e31fdb4827b087ae0e8e596e73882fe66be0d6c9e9d27afe4a90f8b31d723'
        'linux-x86_64' = 'c2779a183d8dae5183e08a3492b7fcb24e95d5da26386428365a884a9c02066d'
        'macos-aarch64' = '42627cb9328d181b80aaa82f64e4f404fd7df12f9f8c723269d7208d5ea76d09'
    }[$target]
}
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
