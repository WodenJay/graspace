$src = (New-Item -ItemType Directory "$fixture/Graspace/src").FullName
1..200 | ForEach-Object { "// terminal line $_" } | Set-Content "$src/main.rs"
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
) -Size '1273x869'
if ((Get-Content "$src/main.rs")[149] -ne '// HEREterminal line 150') { throw 'Expected cursor at 150:4' }
