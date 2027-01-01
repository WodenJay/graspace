$repo = "$fixture/Graspace"
Invoke-FixtureGit -C $repo init -b main
$src = New-Item -ItemType Directory "$repo/crates/gsp-gui/src/sidebar"
Set-Content "$src/menus.rs" (1..40 | ForEach-Object { "pub const MENU_$_`: usize = $_;" })
Invoke-FixtureGit -C $repo add .
Invoke-FixtureGit -C $repo commit -m initial
$repo = "$fixture/other"
Invoke-FixtureGit -C "$fixture/Graspace" worktree add -b refactor/deepen-modules $repo
foreach ($file in 'crates/gsp-core/src/settings.rs','scripts/ui-smoke/scenarios/settings.ps1','crates/gsp-gui/src/sidebar/settings_controls.rs') {
    $null = New-Item -ItemType Directory (Split-Path "$repo/$file") -Force
    Set-Content "$repo/$file" '// Settings'
}
foreach ($version in 'v0.3.0','current') {
    $dir = New-Item -ItemType Directory "$repo/crates/gsp-daemon/tests/preservation/$version"
    Set-Content "$dir/settings" test
}
foreach ($name in 'settings-2','settings-3','settings-4','settings-5','settings-3-unset') {
    Set-Content "$repo/crates/gsp-daemon/tests/preservation/current/$name" test
}
Invoke-Window @(
    'wait PS >', 'click settings', 'click appearance', 'click theme-dark', 'settle', 'key escape',
    'click quick-search', 'type Graspace', 'key enter', 'settle', 'pane-focused',
    'key ctrl-shift-e', 'settle', 'key ctrl-p', 'wait ^P',
    'click files-1', 'settle 48', 'shown tree-1', 'click tree-1', 'settle', 'key down', 'key down', 'key enter', 'settle 48',
    'key ctrl-shift-p', 'type menus.rs', 'settle 48', 'shown file_type_rust.svg', 'key enter', 'settle 48', 'shown branch-refactor/deepen-modules', 'shown editor-text',
    'click editor-text', 'key ctrl-p', 'type set', 'type tings', 'settle 48', 'shown file-hit-9', 'capture dark-search',
    'key escape', 'settle', 'click settings', 'click appearance', 'click theme-light', 'settle', 'key escape',
    'key ctrl-shift-p', 'type settings', 'settle 48', 'capture light-search',
    'key enter', 'settle 48', 'shown tab-settings.rs', 'shown entry-1-crates/gsp-core/src/settings.rs',
    'key ctrl-p', 'type settings', 'settle 48',
    'key down', 'key enter', 'settle 48', 'shown tab-settings.ps1', 'shown tab-settings.rs',
    'click quick-search', 'type sidebar/settings', 'settle 48', 'click file-hit-0', 'settle 48',
    'shown tab-settings_controls.rs', 'shown tab-settings.ps1', 'shown entry-1-crates/gsp-gui/src/sidebar/settings_controls.rs'
) -Size '1273x869'
