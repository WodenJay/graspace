$repo = "$fixture/Graspace"
$other = "$fixture/other"
Invoke-FixtureGit -C $repo init -b main
$null = New-Item -ItemType Directory "$repo/src"
Set-Content "$repo/src/menus.rs" '// Main menu'
Invoke-FixtureGit -C $repo add .
Invoke-FixtureGit -C $repo commit -m initial
Invoke-FixtureGit -C $repo branch unused
foreach ($pair in @('refactor/deepen-modules','other'),@('feat/copy-on-select','preview'),@('perf/worktree-checks','third')) {
    Invoke-FixtureGit -C $repo worktree add -b $pair[0] "$fixture/$($pair[1])"
}
Set-Content "$other/src/menus.rs" '// Menus shared by rows and pages'
Set-Content "$other/src/menu_actions.rs" '// Actions'
$null = New-Item -ItemType Directory "$other/src/settings"
Set-Content "$other/src/settings/mod.rs" '// Settings'
Invoke-Window @(
    'wait PS >', 'click settings', 'click appearance', 'click theme-dark', 'settle', 'key escape',
    'click mode-editor', 'settle', 'absent tree-1', 'click files-1', 'settle 48',
    'click entry-1-src', 'settle 48', 'double-click entry-1-src/menus.rs', 'settle 48',
    'right-click entry-1-src/menus.rs', 'settle', 'key down', 'key down', 'key down', 'key down', 'key down', 'key down', 'key enter', 'settle', 'expect-clipboard src/menus.rs',
    'shown branch-main', 'click tree-1', 'settle', 'key down', 'key down', 'key enter', 'settle 48',
    'shown entry-1-src/menu_actions.rs', 'shown branch-main',
    'double-click entry-1-src/menus.rs', 'settle 48',
    'shown tab-menus.rs — main', 'shown tab-menus.rs — refactor/deepen-modules',
    'shown branch-refactor/deepen-modules', 'shown path-src/menus.rs',
    'right-click entry-1-src/menus.rs', 'settle', 'key down', 'key down', 'key down', 'key down', 'key down', 'key enter', 'settle',
    "expect-clipboard $((Get-Item "$other/src/menus.rs").FullName)",
    # Reveal is suppressed by the desktop effects boundary in smoke runs.
    'right-click entry-1-src/menus.rs', 'settle', 'key up', 'key enter', 'settle', 'absent list-menu', 'shown branch-refactor/deepen-modules',
    'clipboard reset', 'right-click entry-1-src/menus.rs', 'settle', 'key down', 'key down', 'key down', 'key down', 'key down', 'key down', 'key enter', 'settle', 'expect-clipboard src/menus.rs',
    'hover editor-text', 'settle', 'capture dark-files', 'click tree-1', 'settle', 'capture dark-menu', 'key escape', 'settle',
    'click settings', 'click appearance', 'click theme-light', 'settle', 'key escape',
    'hover editor-text', 'settle', 'capture light-files', 'click tree-1', 'settle', 'capture light-menu', 'key escape', 'settle',
    'click files-1', 'settle 48', 'absent tree-1', 'click files-1', 'settle 48',
    'shown entry-1-src/menu_actions.rs', 'click tab-menus.rs — main', 'settle 48',
    'shown branch-main', 'shown entry-1-src/menu_actions.rs',
    'click tab-menus.rs — refactor/deepen-modules', 'click editor-text', 'key ctrl-a', 'type // other only',
    'click tree-1', 'settle', 'key down', 'key enter', 'settle 48', 'absent entry-1-src/menu_actions.rs',
    'shown branch-refactor/deepen-modules', 'shown dirty-menus.rs — refactor/deepen-modules',
    'key ctrl-s', 'settle 48', 'absent dirty-menus.rs — refactor/deepen-modules'
) -Size '1273x869'
if ((Get-Content "$repo/src/menus.rs") -ne '// Main menu' -or (Get-Content "$other/src/menus.rs") -ne '// other only') {
    throw 'Changing the list must not redirect a save to another Worktree'
}
