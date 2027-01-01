$icons = "$PSScriptRoot/../../../crates/gsp-gui/file-icons"
$index = Get-Content "$icons/index.json" -Raw | ConvertFrom-Json -AsHashtable
$available = [Collections.Generic.HashSet[string]]::new([string[]](Get-ChildItem "$icons/svg" -Name -File))
foreach ($group in $index.Values) {
    foreach ($variants in $group.Values) {
        foreach ($asset in $variants) {
            if (!$available.Contains($asset)) { throw "Missing file icon: $asset" }
        }
    }
}

$root = "$fixture/Graspace"
$src = (New-Item -ItemType Directory "$root/crates/gsp-gui/src/sidebar").FullName
foreach ($folder in '.cargo','.github','crates/gsp-gui/fonts','crates/gsp-gui/src/sidebar/settings') {
    $null = New-Item -ItemType Directory "$root/$folder"
}
foreach ($file in 'keys.rs','menus.rs','tokens.rs','Cargo.toml','example.d.ts','example.js','report.docx') {
    Set-Content "$src/$file" '// Menus shared by rows and pages.'
}
Invoke-Window @(
    'wait PS >', 'click settings', 'click appearance', 'click theme-dark', 'settle', 'key escape',
    'click mode-editor', 'settle', 'click files-1', 'settle 24',
    'click entry-1-crates', 'settle 24',
    'shown folder_type_cargo.svg', 'shown folder_type_cargo_opened.svg', 'click entry-1-crates/gsp-gui', 'settle 24',
    'shown folder_type_src.svg', 'click entry-1-crates/gsp-gui/src', 'settle 24',
    'shown folder_type_src_opened.svg', 'click entry-1-crates/gsp-gui/src/sidebar', 'settle 24',
    'shown file_type_cargo.svg', 'shown file_type_typescriptdef.svg', 'shown default_file.svg',
    'shown file_type_js.svg', 'double-click entry-1-crates/gsp-gui/src/sidebar/keys.rs', 'settle 16',
    'double-click entry-1-crates/gsp-gui/src/sidebar/menus.rs', 'settle 16',
    'click tab-keys.rs', 'click entry-1-crates/gsp-gui/src/sidebar/tokens.rs', 'settle 16',
    'shown tab-tokens.rs', 'click tab-menus.rs', 'settle',
    'click editor-text', 'key ctrl-end', 'type use super::{Desktop, Page};', 'settle',
    'shown dirty-menus.rs', 'capture dark', 'key ctrl-s', 'settle 32', 'absent dirty-menus.rs',
    'click settings', 'click appearance', 'click theme-light', 'settle', 'key escape', 'settle',
    'shown file_type_light_js.svg', 'absent file_type_js.svg', 'capture light',
    'click entry-1-crates/gsp-gui/src/sidebar/example.js', 'settle 24',
    'click entry-1-crates', 'settle 24', 'absent entry-1-crates/gsp-gui', 'shown file_type_light_js.svg'
) -Size '1273x869'
