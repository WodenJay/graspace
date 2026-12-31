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
    'click pin-3', 'settle', 'capture pinned'
)
