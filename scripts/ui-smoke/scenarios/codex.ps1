$null = New-Item -ItemType File "$fixture/codex.exe"
Invoke-Window @(
    'wait PS >', 'click kinds-1', 'settle', 'capture choices',
    'key end', 'key up', 'key enter', 'wait PS >', 'wait-agent Codex',
    'settle', 'capture rows',
    'type "ready"+42; $k=[console]::ReadKey($true); "$($k.Modifiers):$($k.Key)"',
    'key enter', 'wait ready42', 'paste-image', 'wait Control:V',
    'click quick-search', 'settle', 'capture quick'
)
