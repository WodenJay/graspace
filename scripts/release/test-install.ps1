#Requires -Version 7
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
# The installer registers a per-user shortcut. Never run it on a developer's desktop.
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:INSTALL_RUNNER -ne 'github-hosted') {
    throw 'Installation tests require a disposable GitHub-hosted runner'
}
$tag = $env:PACKAGE_TAG
if (!$tag) { throw 'Missing package tag' }
$appTag = $tag.Contains('-') ? 'v0.0.0' : $tag
$appDist = $tag.Contains('-') ? 'upgrade/stable' : 'dist'
$oldTag = 'v0.0.0-0'
$failedTag = 'v0.0.0'
$expected = (Get-Content "$PSScriptRoot/../../crates/gsp-herdr-client/version.txt" -Raw).Trim()
$root = [IO.Directory]::CreateTempSubdirectory('graspace-').FullName
$env:GSP_DATA_DIR = "$root/data"
$env:PI_CODING_AGENT_DIR = "$root/pi"
Remove-Item Env:PI_CODING_AGENT_SESSION_DIR -ErrorAction SilentlyContinue

function Invoke-Setup($file, $options = '') {
    $p = Start-Process $file -ArgumentList "/VERYSILENT /SP- /SUPPRESSMSGBOXES /NORESTART $options" -NoNewWindow -PassThru -Wait
    if ($p.ExitCode) { throw "$file exited with $($p.ExitCode)" }
}

function Test-Core($file, $pin = $expected) {
    $version = & $file --version
    if ($version -ne "hc $pin") { throw "Unexpected bundled core: $version (expected $pin)" }
}

function Get-UpgradeCase([string]$name) {
    $app = $name.StartsWith('app-')
    $scenario = $name -replace '^app-', ''
    $failed = $scenario -eq 'failed'
    return @{
        Mode = $app ? 'app' : ($scenario -eq 'dormant' ? 'dormant' : 'manual')
        Fixture = $scenario -in 'same', 'legacy' ? $scenario : 'changed'
        Failed = $failed
        Pin = $failed ? '0.1.22' : $expected
        Active = $failed ? $oldTag : ($app ? $appTag : $tag)
        Dist = $failed ? 'upgrade/failed' : ($app ? $appDist : 'dist')
        Target = $failed ? $failedTag : ($app ? $appTag : $tag)
    }
}

function Invoke-Probe {
    if ($IsWindows) {
        $p = Start-Process ./upgrade/background.exe -NoNewWindow -Wait -PassThru
        if ($p.ExitCode) { throw "Installer probe failed: $($p.ExitCode)" }
    } else {
        chmod +x ./upgrade/background
        & ./upgrade/background
    }
}

function Test-Fresh($daemon) {
    $env:GSP_TEST_INSTALLER = $daemon
    $env:GSP_TEST_UPGRADE = 'fresh'
    Invoke-Probe
}

# Uninstalls while a session is running, after repairing what an earlier uninstall left behind.
function Test-Uninstall($setup, $options) {
    $app = "$root\Custom Apps\Graspace"
    $core = "$app\herdr-$expected\herdr-core.exe"
    $null = New-Item -ItemType Directory (Split-Path $core)
    Copy-Item upgrade/background.exe $core
    $leftover = (Get-FileHash $core).Hash
    try {
        $running = Start-Process $core '--wait-for-cleanup' -NoNewWindow -PassThru
        try {
            $blocked = $false
            try { Invoke-Setup $setup $options } catch { $blocked = $true }
            if (!$blocked -or (Get-ChildItem $app).Count -ne 1 -or (Get-FileHash $core).Hash -ne $leftover) {
                throw 'Setup changed a runtime in use'
            }
        } finally {
            $running.Kill()
            $running.WaitForExit()
        }
        Invoke-Setup $setup $options
        Test-Core $core
        & "$PSScriptRoot/check.ps1" "$app\$($tag.Substring(1))" -Installed
        $env:GSP_TEST_UNINSTALLER = "$app\unins000.exe"
        $daemon = "$app\$($tag.Substring(1))\gsp-daemon.exe"
        Move-Item $daemon "$daemon.bak"
        try {
            $blocked = $false
            try { Invoke-Setup $env:GSP_TEST_UNINSTALLER } catch { $blocked = $true }
            if (!$blocked -or !(Test-Path $core)) { throw 'Uninstalled without a working stop helper' }
        } finally {
            Move-Item "$daemon.bak" $daemon
        }
        Test-Fresh $daemon
    } finally {
        Remove-Item Env:GSP_TEST_UNINSTALLER -ErrorAction SilentlyContinue
        if (Test-Path "$app\unins000.exe") { Invoke-Setup "$app\unins000.exe" }
        if (Test-Path $app) { Remove-Item -LiteralPath $app -Recurse -Force }
    }
}

function Test-Upgrade($case, $oldBin, $newBin, $installer) {
    $suffix = $IsWindows ? '.exe' : ''
    $pin = $case.Fixture -eq 'changed' ? '0.1.22' : $expected
    if ($case.Fixture -eq 'changed' -and $pin -eq $expected) { throw 'Expected two different core versions' }
    Write-Host "Upgrading $oldTag via $installer (herdr-core $pin -> $expected)"
    $release = $IsMacOS ? (Get-Item $oldBin).Parent.Parent.Parent.FullName : $oldBin
    $base = Split-Path $release
    $runtime = $case.Fixture -eq 'legacy' ? "$oldBin/herdr" : "$base/herdr-$pin"
    Test-Core "$runtime/herdr-core$suffix" $pin
    if ($case.Fixture -eq 'same') {
        $stamp = [datetime]::new(2020, 1, 1, 0, 0, 0, [DateTimeKind]::Utc)
        (Get-Item "$runtime/LICENSE").LastWriteTimeUtc = $stamp
    }
    $env:GSP_TEST_OLD_DAEMON = "$oldBin/gsp-daemon$suffix"
    $env:GSP_TEST_NEW_DAEMON = "$newBin/gsp-daemon$suffix"
    $env:GSP_TEST_INSTALLER = (Resolve-Path $installer).Path
    $env:GSP_TEST_UPGRADE = $case.Mode
    $env:GSP_TEST_FIXTURE = $case.Fixture
    $env:GSP_TEST_FAIL_AFTER_HANDOFF = $case.Failed ? '1' : '0'
    if ($case.Mode -eq 'dormant') {
        $decoy = New-Item -ItemType Directory "$release.1"
        'personal' | Set-Content "$decoy/notes.txt"
        # Only following the link would make this look like its own installation.
        @('Graspace 0.0.0-0.2', 'notes.txt') | Set-Content "$decoy/.graspace-installed"
        $type = $IsWindows ? 'Junction' : 'SymbolicLink'
        $alias = New-Item -ItemType $type -Path "$release.2" -Target $decoy.FullName
        $outside = New-Item -ItemType Directory "$base/unrelated"
        'keep' | Set-Content "$outside/notes.txt"
        @('herdr-core 0.1.20', 'notes.txt') | Set-Content "$outside/.graspace-installed"
        $runtimeAlias = New-Item -ItemType $type -Path "$base/herdr-0.1.20" -Target $outside.FullName
    }
    Invoke-Probe
    if ($case.Fixture -eq 'same' -and (Get-Item "$runtime/LICENSE").LastWriteTimeUtc -ne $stamp) {
        throw 'Matching runtime was rewritten'
    }
    if (!$case.Failed -and (Test-Path "$newBin/herdr")) { throw 'Duplicate bundled runtime' }
    if ($case.Mode -eq 'dormant') {
        if (!(Test-Path $alias.FullName) -or (Get-Content "$decoy/notes.txt") -ne 'personal') {
            throw 'Cleanup changed an unrelated release directory or link'
        }
        if (!(Test-Path $runtimeAlias.FullName) -or (Get-Content "$outside/notes.txt") -ne 'keep') {
            throw 'Cleanup followed a runtime link'
        }
        Remove-Item -LiteralPath $runtimeAlias.FullName
        Remove-Item -LiteralPath $outside.FullName -Recurse -Force
        Remove-Item -LiteralPath $alias.FullName
        Remove-Item -LiteralPath $decoy.FullName -Recurse -Force
    }
}

function Test-WindowsInstall($app, $options, [string[]]$shortcuts, $name) {
    $case = Get-UpgradeCase $name
    $active = $case.Active
    $setup = "$($case.Dist)/Graspace-$($case.Target)-windows-x64.exe"
    $bin = "$app\$($active.Substring(1))"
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
            if ($name -and $pass -eq 1) {
                $bin = "$app\$($oldTag.Substring(1))"
                Invoke-Setup "upgrade/$($case.Fixture)/Graspace-$oldTag-windows-x64.exe" $options
            } elseif ($case.Failed) {
                Test-Upgrade $case $bin $bin $setup
                $key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Graspace_is1'
                if ((Get-ItemProperty $key).DisplayVersion -ne $oldTag.Substring(1)) { throw 'Wrong version after rollback' }
            } elseif ($name) {
                $oldBin = $bin
                $bin = "$app\$($active.Substring(1))"
                Test-Upgrade $case $oldBin $bin $setup
            } else {
                if ($pass -eq 2) {
                    # Stale files must not make a reinstall in the wrong directory look successful.
                    Remove-Item -LiteralPath "$bin\gsp-gui.exe"
                    foreach ($folder in $shortcuts) { Remove-Item -LiteralPath $links[$folder] }
                    $options = ''
                }
                Invoke-Setup $setup $options
                if ($pass -eq 1 -and $app -eq $defaultDir) { Test-Fresh "$bin/gsp-daemon.exe" }
            }
            & "$PSScriptRoot/check.ps1" $bin -Installed
            $uninstall = Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Graspace_is1'
            if (($uninstall.DisplayIcon -replace ',0$', '').Trim('"') -ne "$bin\gsp-gui.exe") { throw 'Wrong uninstall icon' }
            foreach ($folder in $links.Keys) {
                $path = $links[$folder]
                $exists = Test-Path -LiteralPath $path
                if ($exists -ne ($folder -in $shortcuts)) { throw "Unexpected shortcut state: $path" }
                if ($exists -and $shell.CreateShortcut($path).TargetPath -ne "$bin\gsp-gui.exe") {
                    throw "Incorrect shortcut target: $path"
                }
            }
        }
        Test-Core "$app/herdr-$($case.Pin)/herdr-core.exe" $case.Pin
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
        Test-Uninstall "dist/Graspace-$tag-windows-x64.exe" "$dir /MERGETASKS=!startmenuicon,!desktopicon"
        Test-WindowsInstall $custom "$dir /TASKS=desktopicon" 'Desktop' dormant
        Test-WindowsInstall $custom "$dir /TASKS=desktopicon" 'Desktop' legacy
        Test-WindowsInstall $custom "$dir /TASKS=desktopicon" 'Desktop' same
        Test-WindowsInstall $custom "$dir /MERGETASKS=!startmenuicon,!desktopicon" @() changed
        Test-WindowsInstall $custom "$dir /TASKS=startmenuicon,desktopicon" @('Programs', 'Desktop') failed
        Test-WindowsInstall $custom "$dir /TASKS=desktopicon" 'Desktop' app-same
        Test-WindowsInstall $custom "$dir /MERGETASKS=!startmenuicon,!desktopicon" @() app-changed
        Test-WindowsInstall $custom "$dir /TASKS=startmenuicon,desktopicon" @('Programs', 'Desktop') app-failed
    } else {
        $platform = $IsMacOS ? 'macos-arm64' : 'linux-x64'
        $name = "Graspace-$tag-$platform"
        tar -xzf "dist/$name.tar.gz" -C $root
        if ($IsLinux) {
            # Only a real older system shows what its loader accepts.
            $run = @('run', '--rm', '-e', 'HOME=/home', '-e', "TAG=$tag", '-v', "$root/${name}:/package:ro")
            docker @run ubuntu:22.04 sh -ec '/package/install.sh
                for app in gsp-gui gsp-daemon; do
                    linked=$(ldd -r "$HOME/.local/share/graspace/releases/$TAG/$app" 2>&1) || { echo "$linked"; exit 1; }
                    if echo "$linked" | grep -E "not found|undefined symbol"; then exit 1; fi
                done'
            docker @run debian:11-slim sh -ec 'if message=$(/package/install.sh 2>&1); then exit 1; fi
                echo "$message"
                echo "$message" | grep -q "needs x86-64 Linux with glibc"
                test -z "$(ls -A "$HOME")"'
        }
        foreach ($scenario in 'fresh', 'dormant', 'legacy', 'same', 'changed', 'failed', 'app-same', 'app-changed', 'app-failed') {
            $case = Get-UpgradeCase $scenario
            $active = $case.Active
            $env:HOME = (New-Item -ItemType Directory "$root/$scenario").FullName
            $env:XDG_DATA_HOME = "$env:HOME/.local/share"
            $link = $IsMacOS ? "$env:HOME/Applications/Graspace.app" : "$env:HOME/.local/bin/graspace"
            $releases = $IsMacOS ? "$env:HOME/Library/Application Support/Graspace/releases" : "$env:XDG_DATA_HOME/graspace/releases"
            $subdir = $IsMacOS ? '/Graspace.app/Contents/MacOS' : ''
            if ($scenario -eq 'fresh') {
                & "$root/$name/install.sh"
                Test-Fresh "$releases/$active$subdir/gsp-daemon"
            } else {
                $old = "Graspace-$oldTag-$platform"
                tar -xzf "upgrade/$($case.Fixture)/$old.tar.gz" -C $env:HOME
                & "$env:HOME/$old/install.sh"
                $installer = "$root/$name/install.sh"
                if ($case.Mode -eq 'app') {
                    $installer = "$($case.Dist)/Graspace-$($case.Target)-$platform.tar.gz"
                } elseif ($case.Failed) {
                    $failed = "Graspace-$failedTag-$platform"
                    tar -xzf "upgrade/failed/$failed.tar.gz" -C $env:HOME
                    $installer = "$env:HOME/$failed/install.sh"
                }
                Test-Upgrade $case "$releases/$oldTag$subdir" "$releases/$active$subdir" $installer
            }
            $target = (Get-Item $link -Force).ResolvedTarget
            $expectedTarget = $IsMacOS ? "$releases/$active/Graspace.app" : "$releases/$active/gsp-gui"
            if ($target -ne $expectedTarget -or !(Test-Path $target)) { throw "Broken install link: $link -> $target" }
            $bin = "$releases/$active$subdir"
            & "$PSScriptRoot/check.ps1" "$releases/$active" -Installed
            if ($IsLinux) {
                $entry = "$env:XDG_DATA_HOME/applications/dev.graspace.desktop"
                $icon = "$env:XDG_DATA_HOME/icons/hicolor/512x512/apps/dev.graspace.png"
                $lines = Get-Content -LiteralPath $entry
                if ($lines -cnotcontains 'Icon=dev.graspace' -or $lines -cnotcontains "Exec=`"$link`"" -or
                    (Get-Item $icon).ResolvedTarget -ne "$bin/graspace.png") { throw 'Broken desktop launcher' }
            }
            if ($IsLinux -and (ldd "$bin/gsp-gui" | Select-String 'not found')) { throw 'Missing GUI library' }
            Test-Core "$releases/herdr-$($case.Pin)/herdr-core" $case.Pin
        }
    }
} finally {
    Remove-Item -Recurse -Force $root
}
