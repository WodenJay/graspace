Invoke-Window @(
    'wait PS >', 'hover more-1', 'capture hover', 'click more-1', 'capture menu', 'key r', 'type Research', 'capture rename', 'key enter', 'settle',
    'click new-project', 'type Notes', 'settle', 'capture project', 'key enter', 'settle',
    'type 3100+27', 'key enter', 'wait 3127', 'capture organized',
    'click more-1', 'key down', 'key down', 'key down', 'key right', 'capture destinations', 'key enter', 'settle',
    'type 4100+27', 'key enter', 'wait 4127', 'capture grouped',
    'click more-1', 'key p', 'settle', 'type 5100+27', 'key enter', 'wait 5127', 'capture pinned'
)
Invoke-Window @(
    'wait 5127', 'click pin-1', 'settle', 'type 6100+27', 'key enter', 'wait 6127', 'capture restored',
    'right-click group-1', 'key r', 'settle', 'type Papers', 'key enter', 'settle',
    'click group-1', 'settle', 'capture collapsed'
)
Invoke-Window @(
    'wait 6127', 'capture reopened', 'right-click group-1', 'settle', 'key down', 'key down', 'capture project-menu', 'key enter',
    'settle', 'capture remove', 'focused cancel', 'key tab', 'focused ok', 'key enter', 'settle',
    'type 7100+27', 'key enter', 'wait 7127', 'capture removed'
)
