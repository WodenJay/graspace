Invoke-Window @(
    'wait PS >', 'hover more-1', 'click more-1', 'key r', 'type Fix duplicate alert on session switch', 'key enter', 'settle',
    'sidebar-width 269', 'terminal-fits', 'capture default', 'check-caption', 'click brand',
    'key ctrl-shift-f6', 'key tab', 'focused toggle-sidebar', 'key right', 'settle', 'sidebar-width 285',
    'key left', 'settle', 'sidebar-width 269', 'key left', 'key home', 'settle', 'sidebar-width 269', 'capture resize-focus',
    'drag-sidebar 50', 'sidebar-width 208', 'settle', 'terminal-fits', 'capture narrow',
    'drag-sidebar 650', 'sidebar-width 460', 'settle', 'terminal-fits', 'capture wide',
    'click toggle-sidebar', 'settle', 'terminal-fits', 'capture collapsed',
    'click toggle-sidebar', 'settle', 'sidebar-width 460', 'click quick-search', 'key escape'
)
Invoke-Window @('wait PS >', 'sidebar-width 460', 'reset-sidebar', 'sidebar-width 269')
