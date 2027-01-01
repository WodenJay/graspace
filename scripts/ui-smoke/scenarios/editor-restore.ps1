foreach ($theme in 'dark','light') {
    $dir = "$fixture/Graspace"
    Set-Content "$dir/menus.rs" '// menus'
    Set-Content "$dir/keys.rs" '// keys'
    Set-Content "$dir/tokens.rs" '// tokens'
    Set-Content "$dir/gone.rs" '// gone'
    Invoke-Window @(
        'wait PS >', 'click settings', 'click appearance', "click theme-$theme", 'settle', 'key escape',
        'click mode-editor', 'settle', 'click files-1', 'settle 36',
        'double-click entry-1-gone.rs', 'settle 24', 'click entry-1-keys.rs', 'settle 24',
        'click editor-text', 'key ctrl-a', 'type hidden', 'double-click entry-1-menus.rs', 'settle 24',
        'click tab-keys.rs', 'click entry-1-tokens.rs', 'settle 24', 'click tab-menus.rs',
        'click editor-text', 'key ctrl-a', 'type 你好'
    ) -Size '1273x869'
    Remove-Item "$dir/gone.rs", "$dir/keys.rs"
    Invoke-Window @(
        'wait PS >', 'absent tab-menus.rs', 'click mode-editor', 'settle 36',
        'shown missing-keys.rs', 'shown tab-tokens.rs', 'absent tab-gone.rs',
        'shown path-menus.rs', 'shown dirty-menus.rs', 'hover editor-text', 'settle', "capture $theme-restored"
    ) -Size '1273x869'
    Set-Content "$dir/menus.rs" 'agent'
    Invoke-Window @(
        'wait PS >', 'click mode-editor', 'settle 36', 'shown conflict-menus.rs', 'click editor-text',
        'key ctrl-s', 'settle 32', "capture $theme-conflict", 'click save-discard', 'settle 32',
        'absent dirty-menus.rs', 'click tab-keys.rs', 'click editor-text', 'key ctrl-s', 'settle 36',
        'absent missing-keys.rs', 'absent dirty-keys.rs'
    ) -Size '1273x869'
    if ((Get-Content "$dir/keys.rs") -ne 'hidden' -or (Get-Content "$dir/menus.rs") -ne 'agent') { throw 'Wrong edits restored' }
    Invoke-Window @(
        'wait PS >', 'click mode-editor', 'settle 36', 'shown path-keys.rs', 'absent dirty-keys.rs',
        'absent conflict-menus.rs', 'absent dirty-menus.rs', 'click close-keys.rs', 'settle', 'click close-tokens.rs', 'settle', 'click close-menus.rs'
    ) -Size '1273x869'
}

# A moved Playground must not redirect the draft to the same name in its new folder.
$old = New-Item -ItemType Directory "$fixture/graspace-playground" -Force
$new = New-Item -ItemType Directory "$fixture/Graspace/Notes" -Force
Set-Content "$old/note.txt" 'original'
Set-Content "$new/note.txt" 'original'
Invoke-Window @(
    'wait PS >', 'click mode-editor', 'settle', 'click files-0', 'settle 32',
    'click entry-0-note.txt', 'settle 24', 'click editor-text', 'key ctrl-a', 'type mine',
    'click settings', 'click change-playground', 'settle 36', 'key escape', 'settle', 'shown dirty-note.txt'
)
Invoke-Window @(
    'wait PS >', 'click mode-editor', 'settle 24', 'shown dirty-note.txt', 'click editor-text',
    'key ctrl-s', 'settle 36', 'absent dirty-note.txt'
)
if ((Get-Content "$old/note.txt") -ne 'mine' -or (Get-Content "$new/note.txt") -ne 'original') { throw 'Save followed the Playground' }
