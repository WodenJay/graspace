$src = (New-Item -ItemType Directory "$fixture/Graspace/crates/gsp-gui/src/sidebar").FullName
Set-Content "$src/../menus.rs" '// Parent menu'
foreach ($name in 'keys','tokens','menus') {
    Set-Content "$src/$name.rs" (1..200 | ForEach-Object { "// $name line $_" })
}
Invoke-Window @(
    'wait PS >', 'click settings', 'click appearance', 'click theme-dark', 'settle', 'key escape',
    'type 1200+34', 'key enter', 'wait 1234', 'key ctrl-shift-n', 'wait PS >',
    'type 5600+78', 'key enter', 'wait 5678',
    'key ctrl-shift-e', 'settle', 'key ctrl-tab', 'wait 1234', 'key ctrl-shift-tab', 'wait 5678',
    'click files-1', 'settle 24',
    'click entry-1-crates', 'settle 24', 'click entry-1-crates/gsp-gui', 'settle 24',
    'click entry-1-crates/gsp-gui/src', 'settle 24', 'click entry-1-crates/gsp-gui/src/sidebar', 'settle 24',
    'click entry-1-crates/gsp-gui/src/sidebar/menus.rs', 'settle 24', 'shown tab-menus.rs',
    'click entry-1-crates/gsp-gui/src/sidebar/keys.rs', 'settle 24', 'shown tab-keys.rs', 'absent tab-menus.rs',
    'capture dark-preview',
    'double-click tab-keys.rs', 'settle', 'scroll editor-text -900', 'settle', 'editor-scrolled keys',
    'double-click entry-1-crates/gsp-gui/src/sidebar/menus.rs', 'settle 24',
    'click tab-keys.rs', 'settle', 'click entry-1-crates/gsp-gui/src/sidebar/tokens.rs', 'settle 16',
    'click tab-menus.rs', 'hover editor-text', 'settle',
    'shown tab-keys.rs', 'shown tab-tokens.rs', 'shown tab-menus.rs', 'shown path-crates/gsp-gui/src/sidebar/menus.rs', 'capture dark-tabs',
    'click settings', 'click appearance', 'click theme-light', 'settle', 'key escape', 'settle', 'capture light-tabs',
    'key ctrl-tab', 'settle', 'editor-scrolled keys',
    'key ctrl-shift-tab', 'settle', 'scroll editor-text -900', 'settle', 'editor-scrolled menus',
    'key ctrl-shift-e', 'settle', 'pane-focused', 'key ctrl-tab', 'wait 1234',
    'key ctrl-w', 'wait ^W', 'key ctrl-shift-tab', 'wait 5678', 'key ctrl-shift-e', 'settle', 'editor-scrolled menus',
    'middle-down tab-tokens.rs', 'release', 'settle', 'absent tab-tokens.rs', 'editor-scrolled menus',
    'click close-menus.rs', 'settle', 'absent tab-menus.rs', 'editor-scrolled keys',
    'key ctrl-w', 'settle', 'absent tab-keys.rs', 'absent editor-text', 'pane-focused',
    'key ctrl-w', 'wait ^W', 'key ctrl-tab', 'wait 1234', 'shown files-1',
    'double-click entry-1-crates/gsp-gui/src/sidebar/menus.rs', 'settle 16',
    'click entry-1-crates/gsp-gui/src/menus.rs', 'settle 16',
    'shown tab-menus.rs — sidebar', 'shown tab-menus.rs — src', 'capture same-name',
    'key ctrl-w', 'settle', 'key ctrl-w', 'settle', 'absent editor-text'
) -Size '1273x869'

$files = 1..8 | ForEach-Object { "tab-example-$_.rs" }
foreach ($name in $files) { Set-Content "$fixture/Graspace/$name" "// $name" }
Invoke-Window @(
    'wait PS >', 'click mode-editor', 'settle', 'click files-1', 'settle 20'
    foreach ($name in $files) { "double-click entry-1-$name"; 'settle 8' }
    'shown path-tab-example-8.rs', 'capture overflow-last',
    'key ctrl-tab', 'settle', 'shown path-tab-example-1.rs', 'capture overflow-first',
    'click close-tab-example-1.rs', 'settle', 'absent tab-tab-example-1.rs'
) -Size '950x750'
