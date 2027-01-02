$repo = "$fixture/Graspace"
$playground = "$fixture/graspace-playground"
$null = New-Item -ItemType Directory "$repo/src", "$repo/Notes"
Set-Content "$repo/src/example.rs" '// example'
Invoke-Window @(
    'wait PS >', 'capture agent', 'remember-height workspace-0', 'click mode-editor', 'settle', 'same-height files-0',
    'click files-1', 'settle 32', 'click entry-1-src', 'settle 32', 'shown entry-1-src/example.rs',
    'capture expanded', 'same-height files-0', 'same-height files-1',
    'click files-1', 'settle', 'absent entry-1-src', 'same-height files-1',
    'click files-0', 'settle 32', 'capture empty', 'shown Empty-0', 'same-height files-0',
    'click files-0', 'settle', 'absent Empty-0', 'same-height files-1'
)
Set-Content "$playground/note.txt" 'default'
Set-Content "$repo/Notes/custom.txt" 'custom'
Invoke-Window @(
    'wait PS >', 'click mode-editor', 'settle', 'click files-0', 'settle 32',
    'shown entry-0-note.txt', 'absent Empty-0', 'capture playground',
    'click settings', 'click change-playground', 'settle 36', 'key escape', 'settle 32',
    'shown entry-0-custom.txt', 'absent entry-0-note.txt', 'capture custom'
)
Move-Item "$repo/Notes" "$repo/Moved"
Invoke-Window @(
    'wait PS >', 'click mode-editor', 'settle', 'click files-0', 'settle 32',
    'shown Unavailable-0', 'capture unavailable'
)
if (Test-Path "$repo/Notes") { throw 'Recreated a missing custom Playground' }
