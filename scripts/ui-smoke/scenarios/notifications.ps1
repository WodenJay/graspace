Invoke-Window @(
    'wait PS >', 'click settings', 'settle', 'capture enabled', 'expect-notifications true true',
    'click Desktop notifications', 'settle', 'expect-notifications false true', 'capture sounds-only',
    'click Notification sounds', 'settle', 'expect-notifications false false',
    'click Desktop notifications', 'settle', 'expect-notifications true false', 'capture desktop-only',
    'click Desktop notifications', 'click appearance', 'click larger'
)
Invoke-Window @(
    # Closing the window right after a change still saves it.
    'wait PS >', 'expect-font 14 JetBrainsMono Nerd Font Mono', 'type pwsh -NoProfile -Command Start-Sleep 20', 'key enter', 'settle',
    'click settings', 'settle', 'capture disabled', 'expect-notifications false false', 'key shift-tab', 'focused quit-all',
    'key enter', 'settle', 'capture confirm', 'focused cancel', 'key tab', 'focused ok', 'key escape', 'settle',
    'click quit', 'settle', 'focused cancel', 'key enter', 'settle', 'capture canceled'
)
