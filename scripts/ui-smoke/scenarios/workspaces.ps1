$null = New-Item -ItemType File "$fixture/claude.exe"
$null = New-Item -ItemType Directory "$fixture/Graspace/Notes"
Invoke-Window @(
    'wait PS >', 'click add-workspace', 'settle', 'capture selected',
    'click add-workspace', 'settle', 'hover workspace-2', 'settle', 'capture hover',
    'hover start-2', 'settle', 'click kinds-2', 'settle', 'capture kinds', 'key escape', 'settle',
    'click start-2', 'wait PS >', 'type Split-Path -Leaf $pwd', 'key enter', 'wait Notes',
    'key ctrl-shift-n', 'wait PS >', 'type Split-Path -Leaf $pwd', 'key enter', 'wait Notes',
    'click more-3', 'key r', 'type Research', 'key enter', 'settle',
    'click pin-3', 'settle', 'right-click workspace-2', 'settle', 'key r', 'settle',
    'type Papers', 'capture rename', 'key enter', 'settle', 'capture pinned'
)
Invoke-Window @('wait Notes', 'capture reopened', 'click pin-3', 'settle', 'capture restored')
