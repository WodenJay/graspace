# The other checkout initially lacks the workspace subfolder.
Invoke-FixtureGit -C $fixture init -b main
Set-Content "$fixture/note.txt" 'original'
Invoke-FixtureGit -C $fixture add note.txt
Invoke-FixtureGit -C $fixture commit -m initial
$other = "$fixture/other"
Invoke-FixtureGit -C $fixture worktree add -b other $other
Invoke-Window @(
    'wait PS >', 'click mode-editor', 'settle', 'click files-1', 'settle 48',
    'click tree-1', 'settle', 'key down', 'key down', 'key enter', 'settle 48',
    'double-click entry-1-note.txt', 'settle 36', 'click editor-text', 'key ctrl-a', 'type mine'
)
$null = New-Item -ItemType Directory "$other/Graspace"
Set-Content "$other/Graspace/note.txt" 'original'
Invoke-Window @(
    'wait PS >', 'click mode-editor', 'settle 48', 'shown dirty-note.txt',
    'click editor-text', 'key ctrl-s', 'settle 48', 'absent dirty-note.txt'
)
if ((Get-Content "$other/note.txt") -ne 'mine' -or (Get-Content "$other/Graspace/note.txt") -ne 'original') {
    throw 'Save followed the new worktree subfolder'
}
