$null = New-Item -ItemType File "$fixture/claude.exe"
Invoke-Window @(
    'wait PS >', 'click kinds-1', 'settle', 'capture choices',
    'key end', 'key up', 'key enter', 'wait PS >', 'wait-agent Claude Code',
    'settle', 'capture rows', 'click quick-search', 'settle', 'capture quick'
)
