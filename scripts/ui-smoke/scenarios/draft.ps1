# An interrupted line leaves nothing to submit, so its session keeps its place.
Invoke-Window @(
    'wait PS >', 'type 1200+34', 'key enter', 'wait 1234',
    'click kinds-1', 'key end', 'key enter', 'wait PS >', 'terminal', 'type 5600+78', 'key enter', 'wait 5678',
    'click kinds-1', 'key end', 'key enter', 'wait PS >', 'terminal',
    'key ctrl-tab', 'wait 5678', 'type ls', 'wait ls', 'key ctrl-c', 'wait-count 3 PS >',
    'key enter', 'wait-count 4 PS >', 'settle 40', 'capture interrupted',
    'key ctrl-tab', 'wait 1234'
)
