Invoke-Window @(
    'wait PS >', 'type 4100+52', 'key enter', 'wait 4152',
    'click settings', 'capture dark', 'click theme-light', 'click larger', 'key escape',
    'type 4100+53', 'key enter', 'wait 4153', 'capture applied'
)
Invoke-Window @(
    'wait 4153', 'click settings', 'capture restored', 'click font', 'capture fonts',
    'key down', 'key down', 'key enter', 'click scheme-dark', 'key escape',
    'type 4100+54', 'key enter', 'wait 4154', 'capture override',
    'click settings', 'click shell', 'capture shells'
)
