# An unrecognized Codex conversation stays resumable after exit.
Move-Item "$fixture/pi.exe" "$fixture/codex.exe"
$null = New-Item -ItemType File "$fixture/opencode.exe"
Invoke-Window @(
    'wait PS >', 'type 1200+34', 'key enter', 'wait 1234',
    'key ctrl-shift-n', 'wait PS >', 'type 5600+78', 'key enter', 'wait 5678',
    'key ctrl-tab', 'wait 1234', 'capture switched',
    'key ctrl-shift-tab', 'wait 5678', 'key ctrl-shift-b', 'capture hidden',
    'key ctrl-shift-b', 'type exit', 'key enter', 'wait Session ended', 'capture closed',
    'key enter', 'wait PS >', 'capture reopened',
    'hover start-1', 'settle', 'click kinds-1', 'capture agents', 'key down', 'capture workspace-menu', 'key escape',
    'key ctrl-shift-n', 'wait PS >', 'type 8300+91', 'key enter', 'wait 8391',
    'key ctrl-tab', 'wait PS >', 'key enter', 'settle', 'settle',
    'key ctrl-tab', 'wait 1234', 'type 9600+27', 'key enter', 'wait 9627',
    'capture latest', 'settle'
)
Invoke-Window @('wait 9627', 'capture restored')
