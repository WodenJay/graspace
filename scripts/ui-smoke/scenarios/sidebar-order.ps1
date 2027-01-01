Invoke-Window @(
    'wait PS >', 'type 1200+34', 'key enter', 'wait 1234',
    'key ctrl-shift-n', 'wait PS >', 'type 5600+78', 'key enter', 'wait 5678',
    'hover start-1', 'settle', 'click second-1', 'wait PS >', 'terminal', 'type 8300+91; exit', 'key enter',
    'wait Session ended', 'wait 8391', 'settle', 'capture exit',
    'key ctrl-tab', 'wait 5678', 'settle', 'capture forward',
    'key ctrl-shift-tab', 'wait 8391', 'settle', 'capture returned',
    'key ctrl-shift-tab', 'wait 1234', 'settle', 'capture backward',
    'click settings', 'click appearance', 'click theme-light', 'settle', 'key escape', 'settle', 'capture light'
)
