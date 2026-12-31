#Requires -Version 7
param([Parameter(Mandatory)][ValidatePattern('^v[0-9]+\.[0-9]+\.[0-9]+(-[a-zA-Z0-9.-]+)?$')][string]$Tag,
      [string]$Profile = 'release', [string]$Build = "target/$Profile/build", [string]$OutputDir)
$ErrorActionPreference = 'Stop'
$package = "target/$Profile/package"
if (Test-Path $package) { Remove-Item -Recurse -Force $package }
$bin = $IsMacOS ? "$package/Graspace.app/Contents/MacOS" : $package
$null = New-Item -ItemType Directory $bin -Force
$suffix = $IsWindows ? '.exe' : ''
Copy-Item "target/$Profile/gsp-gui$suffix","target/$Profile/gsp-daemon$suffix" $bin
Copy-Item "target/$Profile/herdr" $bin -Recurse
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
    (Get-Content "$PSScriptRoot/install.sh" -Raw).Replace('@TAG@',$Tag) | Set-Content "$package/install.sh"
    chmod +x "$package/install.sh" "$bin/gsp-gui" "$bin/gsp-daemon" "$bin/herdr/herdr-core"
    if ($LASTEXITCODE) { throw 'Cannot set package permissions' }
}
# Use the package tag, which also determines the installed directory name.
$base = (Resolve-Path $package).Path
$files = Get-ChildItem $base -Force -Recurse | ForEach-Object { [IO.Path]::GetRelativePath($base, $_.FullName) }
@("Graspace $($Tag.Substring(1))") + $files | Set-Content "$package/graspace-files.txt" -Encoding utf8NoBOM
& "$PSScriptRoot/check.ps1" $package

if (!$OutputDir) { return }
$PSNativeCommandUseErrorActionPreference = $true
$destination = New-Item -ItemType Directory $OutputDir -Force
if ($IsWindows) {
    & "${env:ProgramFiles(x86)}/Inno Setup 6/ISCC.exe" "/DPackage=$base" "/DVersion=$($Tag.Substring(1))" "/O$($destination.FullName)" "$PSScriptRoot/Graspace.iss"
    & "$PSScriptRoot/check-icon.ps1" "$($destination.FullName)/Graspace-$Tag-windows-x64.exe"
} else {
    $platform = $IsMacOS ? 'macos-arm64' : 'linux-x64'
    $name = "Graspace-$Tag-$platform"
    Move-Item $package "$OutputDir/$name"
    tar -czf "$OutputDir/$name.tar.gz" -C $OutputDir $name
    Remove-Item -Recurse -Force "$OutputDir/$name"
}
