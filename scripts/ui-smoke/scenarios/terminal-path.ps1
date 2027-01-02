$src = (New-Item -ItemType Directory "$fixture/Graspace/src").FullName
1..200 | ForEach-Object { "// terminal line $_" } | Set-Content "$src/main.rs"
Set-Content "$fixture/outside.rs" '// outside'
Invoke-Window @(
    'wait PS >'
    'type [Console]::WriteLine("`e[2J`e[HUpdate(src/main.rs:150:4)`r`nmissing.rs " + (1200+34))'
    'key enter', 'wait missing.rs 1234', 'settle', 'capture terminal'
    'press-cell 3 1:ctrl', 'release', 'settle 20', 'absent editor-text', 'pane-focused'
    'press-cell 10 0:ctrl', 'release', 'settle 60', 'shown entry-1-src/main.rs'
    'shown tab-main.rs', 'editor-scrolled terminal line 150', 'capture opened'
    'type HERE', 'key ctrl-s', 'settle 36', 'absent dirty-main.rs'
    'key ctrl-w', 'settle', 'absent tab-main.rs', 'capture first-switch'
    'press-cell 10 0:ctrl', 'release', 'settle 60', 'editor-scrolled HEREterminal line 150'
    'click mode-agent', 'settle'
    'type [Console]::WriteLine("`e[2J`e[H(see ../outside.rs " + (1200+35) + ")")'
    'key enter', 'wait outside.rs 1235', 'settle', 'press-cell 6 0:ctrl', 'release', 'settle 48'
    'shown tab-outside.rs', 'key ctrl-a', 'type changed', 'shown dirty-outside.rs'
    'key ctrl-s', 'settle 36', 'absent dirty-outside.rs'
) -Size '1273x869'
if ((Get-Content "$src/main.rs")[149] -ne '// HEREterminal line 150') { throw 'Expected cursor at 150:4' }
if ((Get-Content "$fixture/outside.rs") -ne 'changed') { throw 'Expected saved file outside workspaces' }
