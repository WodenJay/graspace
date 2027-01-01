$steps = @('wait PS >', 'reduce-motion')
foreach ($mode in 'dark','light') {
    $steps += @(
        'click settings', 'click appearance', "click theme-$mode", 'key escape', 'settle',
        'hover sidebar-edge', "capture $mode-edge",
        'hold sidebar-edge', 'move-held 360', 'sidebar-width 360', "capture $mode-drag",
        'release', 'reset-sidebar', 'sidebar-width 269',
        'key ctrl-shift-f6', 'key tab', 'focused toggle-sidebar', "capture $mode-tab-button",
        'key tab', 'key tab', 'key tab', "capture $mode-tab-row",
        'hold workspace-1', "capture $mode-row", 'release',
        'click quick-search', 'settle', "capture $mode-quick", 'key escape', 'settle',
        'click browse', 'settle', 'click session-search', 'type xyz', "capture $mode-search",
        'key escape', 'settle', 'click settings', 'hold appearance', "capture $mode-button",
        'release', 'key escape', 'settle'
    )
}
Invoke-Window $steps
