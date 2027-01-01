$null = New-Item -ItemType Directory "$fixture/trash"
Invoke-Window @(
    'wait PS >', 'click mode-editor', 'settle', 'pane-focused', 'key ctrl-n', 'key alt-n', 'wait ^Nn', 'absent file-name', 'key ctrl-c', 'settle',
    'key ctrl-shift-f6', 'tab-to file-tree', 'key home', 'key down', 'key shift-f10', 'settle', 'shown list-menu', 'capture workspace', 'key down', 'key enter', 'settle 30',
    'shown file-name', 'type cancelled', 'key escape', 'settle', 'absent file-name', 'absent entry-1-cancelled',
    'key alt-n', 'settle', 'type src', 'settle', 'capture folder', 'key enter', 'settle 36', 'shown entry-1-src',
    'key ctrl-n', 'settle', 'type main.rs', 'settle', 'capture file', 'key enter', 'settle 36', 'shown entry-1-src/main.rs', 'shown tab-main.rs',
    'click editor-text', 'type edits', 'key alt-n', 'settle', 'shown file-name', 'key escape', 'settle',
    'click editor-text', 'key ctrl-shift-b', 'settle', 'key ctrl-n', 'settle', 'shown file-name', 'type next.rs', 'key enter', 'settle 36', 'shown entry-1-src/next.rs', 'shown dirty-main.rs',
    'key ctrl-shift-f6', 'tab-to file-tree', 'key home', 'key down', 'key down', 'key shift-f10', 'settle', 'shown list-menu', 'capture menu', 'key down', 'key down', 'key down', 'key enter', 'settle',
    'type lib', 'settle', 'capture rename', 'key enter', 'key ctrl-s', 'settle 48', 'shown path-lib/next.rs', 'shown dirty-main.rs',
    'right-click entry-1-lib/main.rs', 'settle', 'key down', 'key down', 'key down', 'key enter', 'settle',
    'type app.rs', 'key enter', 'key ctrl-s', 'settle 36', 'shown dirty-app.rs'
) -Size '1273x869'
$path = [IO.Path]::GetFullPath("$fixture/Graspace/lib/app.rs")
Invoke-Window @(
    'wait PS >', 'click mode-editor', 'settle 36', 'shown path-lib/next.rs', 'shown dirty-app.rs',
    'click files-1', 'settle 36', 'click entry-1-lib', 'settle 36', 'click tab-app.rs', 'key ctrl-s', 'settle 36', 'absent dirty-app.rs',
    'right-click entry-1-lib/app.rs', 'settle', 'key up', 'key enter', 'settle', "expect-reveal $path",
    'right-click entry-1-lib/app.rs', 'settle', 'key up', 'key up', 'key enter', 'settle', 'expect-clipboard lib/app.rs',
    'right-click entry-1-lib/app.rs', 'settle', 'key up', 'key up', 'key up', 'key enter', 'settle', "expect-clipboard $path",
    'click mode-agent', 'settle', "type if ((Get-Content lib/app.rs) -eq 'edits' -and !(Test-Path src)) { 'renamed'+42 }", 'key enter', 'wait renamed42',
    'click mode-editor', 'settle', 'click editor-text', 'type later', 'settle',
    'right-click entry-1-lib/app.rs', 'settle', 'key down', 'key down', 'key down', 'key down', 'key enter', 'settle',
    'shown delete-warning', 'capture delete', 'key escape', 'settle', 'shown entry-1-lib/app.rs', 'shown dirty-app.rs',
    'right-click entry-1-lib/app.rs', 'settle', 'key down', 'key down', 'key down', 'key down', 'key enter', 'settle',
    'click ok', 'settle 48', 'absent entry-1-lib/app.rs', 'shown missing-app.rs', 'capture deleted', 'shown conflict-app.rs'
) -Size '1273x869'
if ((Get-Content "$fixture/trash/app.rs") -ne 'edits') { throw 'Expected the saved file in the fixture trash' }
