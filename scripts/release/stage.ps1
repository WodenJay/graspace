#Requires -Version 7
param([Parameter(Mandatory)][ValidatePattern('^v[0-9]+\.[0-9]+\.[0-9]+(-[a-zA-Z0-9.-]+)?$')][string]$Tag,
      [string]$Profile = 'release', [string]$Build = "target/$Profile/build")
$ErrorActionPreference = 'Stop'
$package = 'target/package'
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
        (Get-Content "$PSScriptRoot/Info.plist" -Raw).Replace('@VERSION@', $Tag.Substring(1)) | Set-Content "$bin/../Info.plist"
    } else {
        bash "$PSScriptRoot/linux-libs.sh" "$bin"
        if ($LASTEXITCODE) { throw 'Cannot bundle Linux dependencies' }
    }
    (Get-Content "$PSScriptRoot/install.sh" -Raw).Replace('@TAG@',$Tag) | Set-Content "$package/install.sh"
    chmod +x "$package/install.sh" "$bin/gsp-gui" "$bin/gsp-daemon" "$bin/herdr/herdr-core"
    if ($LASTEXITCODE) { throw 'Cannot set package permissions' }
}
& "$PSScriptRoot/check.ps1" $package
