Invoke-Window @(
    'wait PS >', 'click settings', 'settle', 'capture enabled', 'setting notifications true', 'setting notification_sounds true',
    'click Desktop notifications', 'settle', 'setting notifications false', 'setting notification_sounds true', 'capture sounds-only',
    'click Notification sounds', 'settle', 'setting notifications false', 'setting notification_sounds false',
    'click Desktop notifications', 'settle', 'setting notifications true', 'setting notification_sounds false', 'capture desktop-only',
    'click Desktop notifications', 'click appearance', 'click larger'
)
Invoke-Window @(
    # Closing the window right after a change still saves it.
    'wait PS >', 'expect-font 14 JetBrainsMono Nerd Font Mono', 'type pwsh -NoProfile -Command Start-Sleep 20', 'key enter', 'settle',
    'click settings', 'settle', 'capture disabled', 'setting notifications false', 'setting notification_sounds false', 'shift-tab-to quit-all',
    'key enter', 'settle', 'capture confirm', 'focused cancel', 'key tab', 'focused ok', 'key escape', 'settle',
    'click quit', 'settle', 'focused cancel', 'key enter', 'settle', 'capture canceled'
)
