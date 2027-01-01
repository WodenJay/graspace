$null = New-Item -ItemType File "$fixture/claude.exe"
Invoke-Window @(
    'wait PS >', 'click kinds-1', 'settle', 'capture choices',
    'key home', 'key down', 'key enter', 'wait PS >', 'wait-agent Claude Code',
    'settle', 'capture rows',
    'type "ready"+42; $k=[console]::ReadKey($true); "$($k.Modifiers):$($k.Key)"',
    'key enter', 'wait ready42', 'paste-image', 'wait Alt:V',
    'click quick-search', 'settle', 'capture quick'
)
