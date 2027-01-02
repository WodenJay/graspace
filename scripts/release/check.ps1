#Requires -Version 7
param([Parameter(Mandatory)][string]$Package, [switch]$Installed)
$ErrorActionPreference = 'Stop'
$bin = $IsMacOS ? "$Package/Graspace.app/Contents/MacOS" : $Package
$runtime = "$bin/herdr"
if (Test-Path "$bin/herdr-version.txt") {
    $pin = (Get-Content "$bin/herdr-version.txt" -Raw).Trim()
    $runtime = $Installed ? "$Package/../herdr-$pin" : "$Package/herdr"
}
$suffix = $IsWindows ? '.exe' : ''
$files = @(
    "gsp-gui$suffix", "gsp-daemon$suffix", "herdr/herdr-core$suffix",
    'herdr/LICENSE',
    'licenses/Geist-OFL.txt', 'licenses/JetBrainsMono-OFL.txt', 'licenses/LICENSE-nerd-fonts',
    'licenses/vscode-icons.txt', 'licenses/herdr-sound.txt', 'licenses/dependencies.txt', 'licenses/ghostty.txt'
)
if ($IsWindows) {
    foreach ($exe in 'gsp-gui.exe', 'gsp-daemon.exe') {
        & "$PSScriptRoot/check-icon.ps1" "$bin/$exe"
    }
    $files += @('herdr/THIRD-PARTY-NOTICES/herdr-core.txt', 'vcruntime140.dll','herdr/conpty/conpty.dll','herdr/conpty/x64/OpenConsole.exe',
        'herdr/THIRD-PARTY-NOTICES/Microsoft.Windows.Console.ConPTY-LICENSE.txt',
        'herdr/THIRD-PARTY-NOTICES/Microsoft.Windows.Console.ConPTY-NOTICE.md')
} else {
    $files += 'herdr/THIRD-PARTY-NOTICES'
    if ($IsMacOS) {
        $icon = '../Resources/graspace.icns'
        [xml]$plist = Get-Content "$bin/../Info.plist" -Raw
        if ($plist.SelectSingleNode("//key[.='CFBundleIconFile']/following-sibling::*[1]").InnerText -cne 'graspace.icns') {
            throw 'Missing app icon reference'
        }
    } else {
        $files += 'dev.graspace.desktop'
        $icon = 'graspace.png'
    }
    $expected = "$PSScriptRoot/../../icons/$(Split-Path $icon -Leaf)"
    if ((Get-FileHash "$bin/$icon").Hash -ne (Get-FileHash $expected).Hash) { throw "Wrong icon: $icon" }
    if (!(Test-Path "$Package/install.sh")) { throw 'Missing installer' }
}
foreach ($file in $files) {
    $path = $file.StartsWith('herdr/') ? "$runtime/$($file.Substring(6))" : "$bin/$file"
    if (!(Get-Item $path).Length) { throw "Empty $file" }
}
if ($IsLinux) {
    # Keep in sync with install.sh and the release notes.
    $supported = [version]'2.35'
    $binaries = @("$bin/gsp-gui", "$bin/gsp-daemon", "$runtime/herdr-core") + (Get-ChildItem "$bin/lib").FullName
    foreach ($file in $binaries) {
        $versions = readelf -VW $file
        if ($LASTEXITCODE) { throw "Cannot read $file" }
        foreach ($match in ($versions | Select-String '\bGLIBC_(ABI_\w+|[\d.]+)' -AllMatches).Matches) {
            $needed = $match.Groups[1].Value
            if ($needed.StartsWith('ABI_') -or [version]$needed -gt $supported) {
                throw "$file needs GLIBC_$needed, newer than the supported $supported"
            }
        }
    }
}
foreach ($notice in 'gpui-kit', 'LICENSE-LUCIDE', 'libghostty-vt') {
    if (!(Select-String -SimpleMatch $notice -Quiet -Path "$bin/licenses/dependencies.txt")) { throw "Missing $notice" }
}
