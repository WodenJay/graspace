foreach ($theme in 'dark','light') {
    Set-Content "$fixture/Graspace/menus.rs" (1..200 | ForEach-Object { "// menus line $_" })
    Set-Content "$fixture/Graspace/keys.rs" '// keys'
    Set-Content "$fixture/Graspace/tokens.rs" '// tokens'
    [IO.File]::WriteAllText("$fixture/Graspace/latin.txt", '// für die Größe', [Text.Encoding]::Latin1)
    Invoke-Window @(
        'wait PS >', 'click settings', 'click appearance', "click theme-$theme", 'settle', 'key escape',
        'click mode-editor', 'settle', 'click files-1', 'settle 36',
        'click entry-1-latin.txt', 'settle 24', 'shown read-only', 'click editor-text', 'key ctrl-a', 'key delete', 'absent dirty-latin.txt', "capture $theme-read-only",
        'double-click entry-1-keys.rs', 'settle 24', 'click entry-1-menus.rs', 'settle 24', 'absent read-only',
        'click editor-text', 'key ctrl-home', 'type // 你好', 'settle', 'shown dirty-menus.rs',
        'click tab-keys.rs', 'click entry-1-tokens.rs', 'settle 24', 'shown tab-menus.rs', 'click tab-menus.rs',
        'hover editor-text', 'settle', "capture $theme-dirty", 'key ctrl-w', 'settle 16',
        "capture $theme-close", 'click save-cancel', 'settle', 'click mode-agent', 'settle',
        "type if ((Get-Content menus.rs)[0] -eq '// menus line 1') { Set-Content menus.rs agent; 'changed'+42 }", 'key enter', 'wait changed42',
        'click mode-editor', 'settle 48', 'shown conflict-menus.rs', 'key ctrl-s', 'settle 32', "capture $theme-conflict",
        'click save-cancel', 'settle', 'shown conflict-menus.rs', 'key ctrl-s', 'settle 32', 'click save-discard', 'settle 32', "capture $theme-discard", 'absent save-discard', 'absent conflict-menus.rs', 'shown editor-text',
        'click editor-text', 'key ctrl-a', 'type mine', 'key ctrl-w', 'settle', 'click save-confirm', 'settle 36', 'absent tab-menus.rs',
        'click entry-1-menus.rs', 'settle 24', 'click editor-text', 'key ctrl-a', 'type winner', 'click mode-agent', 'settle',
        "type if ((Get-Content menus.rs) -eq 'mine') { Set-Content menus.rs agent; 'again'+42 }", 'key enter', 'wait again42',
        'click mode-editor', 'settle 48', 'key ctrl-s', 'settle 32', 'click save-confirm', 'settle 32', "capture $theme-overwrite", 'absent save-confirm', 'absent conflict-menus.rs',
        'click mode-agent', 'settle', "type if ((Get-Content menus.rs) -eq 'winner') { Remove-Item menus.rs; 'deleted'+42 }", 'key enter', 'wait deleted42',
        'click mode-editor', 'settle 48', 'shown missing-menus.rs', "capture $theme-missing", 'key ctrl-s', 'settle 32', 'absent missing-menus.rs',
        'click editor-text', 'type later', 'key ctrl-w', 'settle', 'click save-discard', 'settle', 'absent tab-menus.rs',
        'click mode-agent', 'settle', "type if ((Get-Content menus.rs) -eq 'winner') { 'restored'+42 }", 'key enter', 'wait restored42'
    ) -Size '1273x869'
}
