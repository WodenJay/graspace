Invoke-Window @(
    'wait PS >', 'settle', 'sidebar-width 269', 'capture default', 'check-caption', 'click brand',
    'drag-sidebar 50', 'sidebar-width 208', 'settle', 'capture narrow',
    'drag-sidebar 650', 'sidebar-width 460', 'settle', 'capture wide'
)
Invoke-Window @('wait PS >', 'sidebar-width 460', 'reset-sidebar', 'sidebar-width 269')
