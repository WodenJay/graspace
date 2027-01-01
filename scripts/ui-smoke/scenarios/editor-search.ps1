$repo = "$fixture/Graspace"
Invoke-FixtureGit -C $repo init -b main
foreach ($file in 'crates/gsp-core/src/settings.rs','scripts/ui-smoke/scenarios/settings.ps1','crates/gsp-gui/src/sidebar/settings_controls.rs') {
    $null = New-Item -ItemType Directory (Split-Path "$repo/$file") -Force
    Set-Content "$repo/$file" '// Settings'
}
foreach ($version in 'v0.3.0','current') {
    $dir = New-Item -ItemType Directory "$repo/crates/gsp-daemon/tests/preservation/$version"
    foreach ($name in 'settings','settings-2','settings-3','settings-4') { Set-Content "$dir/$name" test }
}
Invoke-Window @(
    'wait PS >', 'click settings', 'click appearance', 'click theme-dark', 'settle', 'key escape',
    'click quick-search', 'type Graspace', 'key enter', 'settle', 'pane-focused',
    'key ctrl-shift-e', 'settle', 'key ctrl-p', 'wait ^P',
    'key ctrl-shift-p', 'type settings', 'settle 48', 'capture dark-search',
    'key enter', 'settle 48', 'shown tab-settings.rs', 'shown entry-1-crates/gsp-core/src/settings.rs',
    'click settings', 'click appearance', 'click theme-light', 'settle', 'key escape',
    'key ctrl-p', 'type settings', 'settle 48', 'capture light-search',
    'key down', 'key enter', 'settle 48', 'shown tab-settings.ps1', 'shown tab-settings.rs',
    'click quick-search', 'type sidebar/settings', 'settle 48', 'click file-hit-0', 'settle 48',
    'shown tab-settings_controls.rs', 'shown tab-settings.ps1', 'shown entry-1-crates/gsp-gui/src/sidebar/settings_controls.rs'
) -Size '1273x869'
