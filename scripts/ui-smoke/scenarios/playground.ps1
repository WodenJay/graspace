$null = New-Item -ItemType Directory "$fixture/Graspace/Notes"
$null = New-Item -ItemType File "$fixture/empty"
Invoke-Window @(
    'wait No active sessions', 'capture fresh', 'key ctrl-shift-n', 'wait PS >',
    'type Split-Path -Leaf $pwd', 'key enter', 'wait graspace-playground', 'capture shortcut', 'hover pin-1',
    'click workspace-arrow-0', 'settle', 'capture folded',
    'click settings', 'capture general', 'click change-playground', 'settle', 'capture changed', 'key escape'
)
Invoke-Window @(
    'wait graspace-playground', 'capture restored', 'key ctrl-shift-p', 'type Playground', 'settle', 'key enter', 'settle', 'capture unfolded', 'hover pin-1',
    'click kinds-0', 'settle', 'key end', 'key enter', 'wait PS >',
    'type Split-Path -Leaf $pwd', 'key enter', 'wait Notes', 'capture custom',
    'type exit', 'key enter', 'wait Session ended', 'capture terminal'
)
