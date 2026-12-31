$null = New-Item -ItemType File "$fixture/empty"
Invoke-Window @(
    'wait No active sessions', 'capture fresh', 'key ctrl-shift-n', 'wait PS >',
    'type Split-Path -Leaf $pwd', 'key enter', 'wait graspace-playground', 'capture shortcut',
    'click kinds-0', 'settle', 'key end', 'key enter', 'wait PS >',
    'type exit', 'key enter', 'wait Session ended', 'capture terminal'
)
