Invoke-Window @(
    'wait PS >', 'click settings', 'settle', 'capture enabled', 'click notifications', 'key escape'
)
Invoke-Window @(
    'wait PS >', 'type pwsh -NoProfile -Command Start-Sleep 20', 'key enter', 'settle',
    'click settings', 'settle', 'capture disabled', 'key shift-tab', 'focused quit-all',
    'key enter', 'settle', 'capture confirm', 'focused cancel', 'key tab', 'focused ok', 'key escape', 'settle',
    'click settings', 'settle', 'click quit', 'settle', 'focused cancel', 'key enter', 'settle', 'capture canceled'
)
