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

function Invoke-Setup($file, $options = '') {
    $p = Start-Process $file -ArgumentList "/VERYSILENT /SP- /SUPPRESSMSGBOXES /NORESTART $options" -NoNewWindow -PassThru -Wait
    if ($p.ExitCode) { throw "$file exited with $($p.ExitCode)" }
}

function Test-Core($file) {
    $version = & $file --version
    if ($version -ne "hc $expected") { throw "Unexpected bundled core: $version" }
}

function Test-WindowsInstall($app, $options, [string[]]$shortcuts) {
    $setup = "dist/Graspace-$tag-windows-x64.exe"
    $bin = "$app\$($tag.Substring(1))"
    $locations = @($app)
    if ($app -ne $defaultDir) { $locations += $defaultDir }
    $shell = New-Object -ComObject WScript.Shell
    $links = @{
        Programs = Join-Path ([Environment]::GetFolderPath('Programs')) 'Graspace.lnk'
        Desktop = Join-Path ([Environment]::GetFolderPath('DesktopDirectory')) 'Graspace.lnk'
    }
    foreach ($path in $locations + $links.Values) {
        if (Test-Path -LiteralPath $path) { throw "Existing installation: $path" }
    }
    try {
        foreach ($pass in 1, 2) {
            if ($pass -eq 2) {
                # Stale files must not make a reinstall in the wrong directory look successful.
                Remove-Item -LiteralPath "$bin\gsp-gui.exe"
                foreach ($folder in $shortcuts) { Remove-Item -LiteralPath $links[$folder] }
                $options = ''
            }
            Invoke-Setup $setup $options
            & "$PSScriptRoot/check.ps1" $bin
            foreach ($folder in $links.Keys) {
                $path = $links[$folder]
                $exists = Test-Path -LiteralPath $path
                if ($exists -ne ($folder -in $shortcuts)) { throw "Unexpected shortcut state: $path" }
                if ($exists -and $shell.CreateShortcut($path).TargetPath -ne "$bin\gsp-gui.exe") {
                    throw "Incorrect shortcut target: $path"
                }
            }
        }
        Test-Core "$bin/herdr/herdr-core.exe"
    } finally {
        # A broken upgrade may have fallen back to the default directory.
        foreach ($location in $locations) {
            $uninstall = "$location\unins000.exe"
            if (Test-Path -LiteralPath $uninstall) { Invoke-Setup $uninstall }
        }
        foreach ($path in $locations + $links.Values) {
            if (Test-Path -LiteralPath $path) { throw "Uninstall incomplete: $path" }
        }
    }
}

try {
    if ($IsWindows) {
        $defaultDir = "$env:LOCALAPPDATA\Programs\Graspace"
        Test-WindowsInstall $defaultDir '' 'Programs'
        $custom = "$root\Custom Apps\Graspace"
        $dir = '/DIR="{0}"' -f $custom
        Test-WindowsInstall $custom "$dir /TASKS=desktopicon" 'Desktop'
        Test-WindowsInstall $custom "$dir /TASKS=startmenuicon,desktopicon" @('Programs', 'Desktop')
        Test-WindowsInstall $custom "$dir /MERGETASKS=!startmenuicon,!desktopicon" @()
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
        Test-Core "$bin/herdr/herdr-core"
    }
} finally {
    Remove-Item -Recurse -Force $root
}
