Invoke-Window @(
    'wait PS >', 'click settings', 'settle', 'capture enabled', 'click notifications', 'click appearance', 'click larger'
)
Invoke-Window @(
    # Closing the window right after a change still saves it.
    'wait PS >', 'expect-font 14 JetBrainsMono Nerd Font Mono', 'type pwsh -NoProfile -Command Start-Sleep 20', 'key enter', 'settle',
    'click settings', 'settle', 'capture disabled', 'key shift-tab', 'focused quit-all',
    'key enter', 'settle', 'capture confirm', 'focused cancel', 'key tab', 'focused ok', 'key escape', 'settle',
    'click quit', 'settle', 'focused cancel', 'key enter', 'settle', 'capture canceled'
)
