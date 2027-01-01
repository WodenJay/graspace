$file = "$fixture/Graspace/note.txt"
Set-Content $file 'original'
Invoke-Window @(
    'wait PS >', 'click mode-editor', 'settle', 'click files-1', 'settle 36',
    'double-click entry-1-note.txt', 'settle 36', 'click mode-agent', 'settle',
    'right-click workspace-1', 'settle', 'key end', 'key enter', 'settle', 'key tab', 'key enter',
    'wait No active sessions', 'click mode-editor', 'settle 36', 'click editor-text', 'key ctrl-a', 'type mine', 'settle 48',
    'shown dirty-note.txt', 'click editor-text', 'key ctrl-s', 'settle 60', 'absent dirty-note.txt'
)
if ((Get-Content $file) -ne 'mine') { throw 'Save lost the removed workspace path' }
