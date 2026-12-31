Invoke-Window @(
    'wait PS >', 'key ctrl-shift-n', 'wait PS >',
    'type [Console]::Write("`e]7501;state=working`a")', 'key enter',
    'key ctrl-shift-n', 'wait PS >',
    'type [Console]::Write("`e]7501;state=blocked`a")', 'key enter',
    'key ctrl-shift-n', 'wait PS >',
    'type [Console]::Write("`e]7501;state=working`a`e]7501;state=done`a")', 'key enter',
    'settle', 'settle', 'settle', 'settle', 'capture activity'
)
Invoke-Window @(
    'wait PS >', 'settle', 'capture unread',
    'click new-project', 'type Review', 'settle', 'key enter', 'settle',
    'click more-3', 'key down', 'key down', 'key down', 'key right', 'key enter', 'settle',
    'click group-1', 'settle', 'capture collapsed'
)
