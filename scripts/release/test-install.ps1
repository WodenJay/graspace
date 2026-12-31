#Requires -Version 7
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
# The installer registers a per-user shortcut. Never run it on a developer's desktop.
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:INSTALL_RUNNER -ne 'github-hosted') {
    throw 'Installation tests require a disposable GitHub-hosted runner'
}
$tag = $env:GITHUB_REF_TYPE -eq 'tag' ? $env:GITHUB_REF_NAME : 'v0.0.0'
$expected = (Get-Content "$PSScriptRoot/../../crates/gsp-herdr-client/version.txt" -Raw).Trim()
$root = [IO.Directory]::CreateTempSubdirectory('graspace-').FullName
$env:GSP_DATA_DIR = "$root/data"

function Invoke-Setup($file) {
    $p = Start-Process $file -ArgumentList '/VERYSILENT /SP- /SUPPRESSMSGBOXES /NORESTART' -NoNewWindow -PassThru -Wait
    if ($p.ExitCode) { throw "$file exited with $($p.ExitCode)" }
}

try {
    if ($IsWindows) {
        $app = "$env:LOCALAPPDATA\Programs\Graspace"
        $shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'Graspace.lnk'
        if ((Test-Path $app) -or (Test-Path $shortcut)) { throw 'Existing installation' }
        $uninstall = "$app\unins000.exe"
        Invoke-Setup "dist/Graspace-$tag-windows-x64.exe"
        $bin = "$app\$($tag.Substring(1))"
        $shell = New-Object -ComObject WScript.Shell
        if ($shell.CreateShortcut($shortcut).TargetPath -ne "$bin\gsp-gui.exe") { throw 'Incorrect Start menu shortcut' }
        & "$PSScriptRoot/check.ps1" $bin
        $version = & "$bin/herdr/herdr-core.exe" --version
    } else {
        $env:HOME = $root
        $env:XDG_DATA_HOME = "$root/.local/share"
        $platform = $IsMacOS ? 'macos-arm64' : 'linux-x64'
        $name = "Graspace-$tag-$platform"
        tar -xzf "dist/$name.tar.gz" -C $root
        & "$root/$name/install.sh"
        $link = $IsMacOS ? "$root/Applications/Graspace.app" : "$root/.local/bin/graspace"
        $target = (Get-Item $link -Force).ResolvedTarget
        if (!$target -or !(Test-Path $target)) { throw "Broken install link: $link" }
        $bin = $IsMacOS ? "$target/Contents/MacOS" : (Split-Path $target)
        $package = $IsMacOS ? (Split-Path $target) : $bin
        & "$PSScriptRoot/check.ps1" $package
        if ($IsLinux -and (ldd "$bin/gsp-gui" | Select-String 'not found')) { throw 'Missing GUI library' }
        $version = & "$bin/herdr/herdr-core" --version
    }
    if ($version -ne "hc $expected") { throw "Unexpected bundled core: $version" }
} finally {
    if ($uninstall -and (Test-Path $uninstall)) {
        Invoke-Setup $uninstall
        if ((Test-Path $shortcut) -or (Test-Path "$bin\gsp-gui.exe")) { throw 'Uninstall incomplete' }
    }
    Remove-Item -Recurse -Force $root
}
