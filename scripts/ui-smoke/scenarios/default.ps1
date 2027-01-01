Remove-Item "$fixture/pi.exe"
Invoke-Window @(
    'wait PS >', 'type exit', 'key enter', 'wait Session ended',
    'click start-1', 'wait PS >', 'terminal'
)
$null = New-Item -ItemType File "$fixture/claude.exe"
Invoke-Window @(
    'wait PS >', 'key ctrl-shift-n', 'wait PS >', 'wait-agent Claude Code'
)
$null = New-Item -ItemType File "$fixture/pi.exe"
Invoke-Window @(
    'wait PS >', 'click start-1', 'key escape', 'click start-1', 'settle', 'capture first-choice',
    'key home', 'key down', 'key enter', 'wait PS >', 'wait-agent Claude Code',
    'click kinds-1', 'key home', 'key enter', 'wait PS >', 'wait-agent pi',
    'key ctrl-shift-n', 'wait PS >', 'wait-agent Claude Code', 'settle', 'capture saved',
    ("type Remove-Item -LiteralPath '{0}/claude.exe'; 'removed'+42" -f $fixture.Replace("'", "''")), 'key enter', 'wait removed42',
    'key ctrl-shift-n', 'wait PS >', 'terminal'
)
Invoke-Window @(
    'wait PS >', 'click workspace-1', 'settle', 'click overview-start', 'wait PS >', 'terminal'
)
$null = New-Item -ItemType File "$fixture/claude.exe"
Invoke-Window @(
    'wait PS >', 'key ctrl-shift-n', 'wait PS >', 'wait-agent Claude Code',
    'click settings', 'settle', 'capture setting',
    'click default-session', 'settle', 'capture options', 'key end', 'key enter', 'settle', 'key escape',
    'click start-1', 'wait PS >', 'terminal',
    'click settings', 'click default-session', 'key home', 'key enter', 'settle', 'key escape',
    'click start-1', 'wait PS >', 'wait-agent pi'
)
