$repo = "$fixture/Graspace"
$other = "$fixture/deepen"
$src = 'crates/gsp-gui/src'
$sidebar = "$src/sidebar"
$project = "$PSScriptRoot/../.."
$null = New-Item -ItemType Directory "$repo/Notes"
Set-Content "$fixture/sidebar-width" 269 -NoNewline
Invoke-FixtureGit -C $repo init -b main
foreach ($dir in '.cargo','.github','crates/gsp-agents','crates/gsp-core','crates/gsp-daemon','crates/gsp-gui/fonts',"$sidebar/settings") {
    $null = New-Item -ItemType Directory "$repo/$dir" -Force
    Set-Content "$repo/$dir/example" ''
}
foreach ($file in 'crates/gsp-core/src/settings.rs','scripts/ui-smoke/scenarios/settings.ps1','crates/gsp-daemon/tests/preservation/v0.3.0/settings') {
    $null = New-Item -ItemType Directory (Split-Path "$repo/$file") -Force
    Set-Content "$repo/$file" ''
}
$current = New-Item -ItemType Directory "$repo/crates/gsp-daemon/tests/preservation/current"
foreach ($name in 'settings','settings-2','settings-3','settings-4','settings-5','settings-3-unset') {
    Set-Content "$current/$name" ''
}
Copy-Item "$project/$sidebar/*.rs" "$repo/$sidebar" -Exclude launch_choices.rs
Copy-Item "$project/$src/keys.rs","$project/$src/tokens.rs" "$repo/$src"
# launch.rs at 1f9ca89, kept here so shallow checkouts also reproduce +9 −66.
Copy-Item "$PSScriptRoot/launch-before.rs.txt" "$repo/$sidebar/launch.rs"
Invoke-FixtureGit -C $repo add .
Invoke-FixtureGit -C $repo commit -qm initial
foreach ($pair in @('refactor/deepen-modules','deepen'),@('feat/copy-on-select','preview'),@('perf/worktree-checks','third')) {
    Invoke-FixtureGit -C $repo worktree add -b $pair[0] "$fixture/$($pair[1])"
}
Copy-Item "$project/$sidebar/launch*.rs" "$other/$sidebar"
Add-Content "$other/$sidebar/mod.rs" 'mod launch_choices;'
Add-Content "$other/$sidebar/settings/example" '// Editor preferences'
$menus = "$other/$sidebar/menus.rs"
Set-Content $menus @('// Menus shared by rows and pages.'; Get-Content "$repo/$sidebar/menus.rs" | Where-Object { $_ -ne '    File,' })

# At 150% DPI the invisible Windows frame adds 22 x 10 pixels.
$size = '1272.67x869'
$open = @(
    'click files-1', 'settle 24', 'click tree-1', 'settle', 'key down', 'key down', 'key enter', 'settle 24',
    'key ctrl-shift-p', 'type keys.rs', 'settle 20', 'key enter', 'settle 24', 'shown tab-keys.rs',
    'click entry-1-crates/gsp-gui/src/tokens.rs', 'settle 16',
    'shown tab-tokens.rs', 'key ctrl-shift-p', 'type menus.rs', 'settle 20', 'key enter', 'settle 24',
    'shown branch-refactor/deepen-modules', 'shown tab-keys.rs', 'shown tab-tokens.rs', 'shown tab-menus.rs',
    'hover brand', 'settle'
)
$close = @('click close-menus.rs', 'settle', 'click close-tokens.rs', 'settle', 'click close-keys.rs', 'settle', 'absent editor-text', 'key ctrl-shift-e', 'settle')
