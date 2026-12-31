#Requires -Version 7
param([Parameter(Mandatory)][string]$Package)
$ErrorActionPreference = 'Stop'
$bin = $IsMacOS ? "$Package/Graspace.app/Contents/MacOS" : $Package
$suffix = $IsWindows ? '.exe' : ''
$files = @(
    "gsp-gui$suffix", "gsp-daemon$suffix", "herdr/herdr-core$suffix",
    'herdr/LICENSE',
    'licenses/Geist-OFL.txt', 'licenses/JetBrainsMono-OFL.txt', 'licenses/LICENSE-nerd-fonts',
    'licenses/dependencies.txt', 'licenses/ghostty.txt'
)
if ($IsWindows) {
    $files += @('herdr/THIRD-PARTY-NOTICES/herdr-core.txt', 'vcruntime140.dll','herdr/conpty/conpty.dll','herdr/conpty/x64/OpenConsole.exe',
        'herdr/THIRD-PARTY-NOTICES/Microsoft.Windows.Console.ConPTY-LICENSE.txt',
        'herdr/THIRD-PARTY-NOTICES/Microsoft.Windows.Console.ConPTY-NOTICE.md')
} else {
    $files += 'herdr/THIRD-PARTY-NOTICES'
    if (!(Test-Path "$Package/install.sh")) { throw 'Missing installer' }
}
foreach ($file in $files) {
    if (!(Get-Item "$bin/$file").Length) { throw "Empty $file" }
}
foreach ($notice in 'gpui-kit', 'LICENSE-LUCIDE', 'libghostty-vt') {
    if (!(Select-String -SimpleMatch $notice -Quiet -Path "$bin/licenses/dependencies.txt")) { throw "Missing $notice" }
}
