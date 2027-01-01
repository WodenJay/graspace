#Requires -Version 7
param([Parameter(Mandatory)][ValidatePattern('^v[0-9]+\.[0-9]+\.[0-9]+(-[a-zA-Z0-9.-]+)?$')][string]$Tag,
      [string]$Profile = 'release', [string]$Build = "target/$Profile/build", [string]$OutputDir, [switch]$Legacy)
$ErrorActionPreference = 'Stop'
$package = "target/$Profile/package"
if (Test-Path $package) { Remove-Item -Recurse -Force $package }
$bin = $IsMacOS ? "$package/Graspace.app/Contents/MacOS" : $package
$null = New-Item -ItemType Directory $bin -Force
$suffix = $IsWindows ? '.exe' : ''
Copy-Item "target/$Profile/gsp-gui$suffix","target/$Profile/gsp-daemon$suffix" $bin
$pin = ''
if ($Legacy) {
    Copy-Item "target/$Profile/herdr" $bin -Recurse
} else {
    $version = & "target/$Profile/herdr/herdr-core$suffix" --version
    if ($version -notmatch '^hc (\d+\.\d+\.\d+)$') { throw "Unexpected core: $version" }
    $pin = $Matches[1]
    $pin | Set-Content "$bin/herdr-version.txt"
}
& "$PSScriptRoot/notices.ps1" "$bin/licenses" $Build
if ($IsWindows) {
    $crt = Get-Item 'C:/Program Files*/Microsoft Visual Studio/*/*/VC/Redist/MSVC/*/x64/Microsoft.VC*.CRT' |
        Sort-Object { [version]$_.Parent.Parent.Name } -Descending | Select-Object -First 1
    if (!$crt) { throw 'Missing MSVC runtime' }
    Copy-Item "$($crt.FullName)/*.dll" $bin
} else {
    if ($IsMacOS) {
        $null = New-Item -ItemType Directory "$bin/../Resources" -Force
        Copy-Item icons/graspace.icns "$bin/../Resources"
        (Get-Content "$PSScriptRoot/Info.plist" -Raw).Replace('@VERSION@', $Tag.Substring(1)) | Set-Content "$bin/../Info.plist"
    } else {
        Copy-Item icons/graspace.png,"$PSScriptRoot/dev.graspace.desktop" $bin
        bash "$PSScriptRoot/linux-libs.sh" "$bin"
        if ($LASTEXITCODE) { throw 'Cannot bundle Linux dependencies' }
    }
    (Get-Content "$PSScriptRoot/install.sh" -Raw).Replace('@TAG@',$Tag).Replace('@PIN@',$pin) | Set-Content "$package/install.sh"
    chmod +x "$package/install.sh" "$bin/gsp-gui" "$bin/gsp-daemon"
    if ($LASTEXITCODE) { throw 'Cannot set package permissions' }
}
# Use the package tag, which also determines the installed directory name.
$base = (Resolve-Path $package).Path
function Write-Manifest($dir, $header) {
    $files = Get-ChildItem $dir -Force -Recurse | ForEach-Object { [IO.Path]::GetRelativePath($dir, $_.FullName) }
    @($header) + $files | Set-Content "$dir/graspace-files.txt" -Encoding utf8NoBOM
}
Write-Manifest $base "Graspace $($Tag.Substring(1))"
if (!$Legacy) {
    Copy-Item "target/$Profile/herdr" $package -Recurse
    Write-Manifest "$base/herdr" "herdr-core $pin"
    if ($IsWindows) {
        Get-Content "$base/herdr/graspace-files.txt" | Select-Object -Skip 1 | ForEach-Object {
            $item = Get-Item -LiteralPath "$base/herdr/$_" -Force
            if ($item.PSIsContainer) { '-' } else { (Get-FileHash -LiteralPath $item.FullName).Hash }
        } | Set-Content "$base/../runtime-hashes.txt"
    } else {
        chmod +x "$base/herdr/herdr-core"
    }
}
& "$PSScriptRoot/check.ps1" $package

if (!$OutputDir) { return }
$PSNativeCommandUseErrorActionPreference = $true
$destination = New-Item -ItemType Directory $OutputDir -Force
if ($IsWindows) {
    if ($Legacy) { $pin = 'legacy' }
    & "${env:ProgramFiles(x86)}/Inno Setup 6/ISCC.exe" "/DPackage=$base" "/DPin=$pin" "/DVersion=$($Tag.Substring(1))" "/O$($destination.FullName)" "$PSScriptRoot/Graspace.iss"
    & "$PSScriptRoot/check-icon.ps1" "$($destination.FullName)/Graspace-$Tag-windows-x64.exe"
} else {
    $platform = $IsMacOS ? 'macos-arm64' : 'linux-x64'
    $name = "Graspace-$Tag-$platform"
    Move-Item $package "$OutputDir/$name"
    tar -czf "$OutputDir/$name.tar.gz" -C $OutputDir $name
    Remove-Item -Recurse -Force "$OutputDir/$name"
}
