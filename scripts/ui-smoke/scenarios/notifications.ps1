Invoke-Window @(
    'wait PS >', 'click settings', 'capture enabled', 'click notifications', 'key escape'
)
Invoke-Window @(
    'wait PS >', 'type pwsh -NoProfile -Command Start-Sleep 20', 'key enter', 'settle',
    'click settings', 'capture disabled', 'click quit', 'settle', 'capture confirm', 'key escape'
)
