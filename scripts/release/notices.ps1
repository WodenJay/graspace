#Requires -Version 7
param([string]$Destination, [string]$Build)
$ErrorActionPreference = 'Stop'
$null = New-Item -ItemType Directory $Destination
Copy-Item 'crates/gsp-daemon/sounds/herdr-sound.txt' $Destination
Copy-Item 'crates/gsp-gui/file-icons/vscode-icons.txt' $Destination
$fonts = 'crates/gsp-gui/fonts'
Copy-Item "$fonts/geist/OFL.txt" "$Destination/Geist-OFL.txt"
Copy-Item "$fonts/jetbrains/OFL.txt" "$Destination/JetBrainsMono-OFL.txt"
Copy-Item "$fonts/jetbrains/LICENSE-nerd-fonts" $Destination
$ghostty = Get-Item "$Build/libghostty-vt-sys*" | Get-ChildItem -Recurse -File -Filter LICENSE |
    Where-Object { $_.Directory.Name -like 'libghostty-vt-*' } | Select-Object -First 1
if (!$ghostty) { throw 'Missing vendored Ghostty sources' }
Copy-Item $ghostty.FullName "$Destination/ghostty.txt"
Copy-Item "$($ghostty.DirectoryName)/pkg/simdutf/vendor/LICENSE-*" $Destination
Copy-Item "$(Split-Path (Get-Command zig).Source)/LICENSE" "$Destination/zig.txt"

# Preserve the actual copyright and notice files, including bundled assets.
$packages = (Get-Content target/deps.json -Raw | ConvertFrom-Json).packages
$notices = "$Destination/dependencies.txt"
foreach ($crate in $packages | Where-Object source) {
    $root = Split-Path $crate.manifest_path
    "`n$($crate.name) $($crate.version) | $($crate.license) | $($crate.repository) | $($crate.authors -join ', ')" | Add-Content $notices
    $files = @(Get-ChildItem "$root/*" -Include 'LICENSE*','COPYING*','NOTICE*','UNLICENSE*' -File)
    if ($crate.license_file) { $files += Get-Item (Join-Path $root $crate.license_file) }
    if (!$files) {
        # Some workspace members omit their shared license from the .crate.
        if ($crate.license -match 'Apache-2.0') { 'See LICENSE-APACHE below or above.' | Add-Content $notices; continue }
        if ($crate.repository -eq 'https://github.com/pdeljanov/Symphonia' -and $crate.license -eq 'MPL-2.0') {
            'Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/' | Add-Content $notices
            "Unmodified source: https://crates.io/api/v1/crates/$($crate.name)/$($crate.version)/download" | Add-Content $notices
            continue
        }
        if ($crate.name -like 'rust-i18n-*') {
            $files = Get-Item "$(Split-Path ($packages | Where-Object name -eq 'rust-i18n')[0].manifest_path)/LICENSE"
        } elseif ($crate.name -eq 'harfrust' -and $crate.version -eq '0.5.2') {
            # harfbuzz/harfrust@efdae314/LICENSE
            $files = Get-Item "$PSScriptRoot/harfrust-MIT.txt"
        } elseif ($crate.repository -eq 'https://github.com/madsmtm/objc2' -and $crate.license -eq 'MIT') {
            # madsmtm/objc2@e282618b/LICENSE.txt
            $files = Get-Item "$PSScriptRoot/objc2-MIT.txt"
        } elseif ($crate.license -eq 'MIT' -and $crate.authors) {
            "Copyright (c) $($crate.authors -join ', ')`nSee the MIT License in ghostty.txt." | Add-Content $notices
            continue
        } else { throw "Missing notice for $($crate.name)" }
    }
    foreach ($file in $files) {
        "`n$($file.Name)`n$([IO.File]::ReadAllText($file.FullName))" | Add-Content $notices
    }
}
