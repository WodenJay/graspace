Invoke-Window @(
    'wait PS >', 'type 4100+52', 'key enter', 'wait 4152',
    'click settings', 'capture dark', 'click default-session', 'key end', 'key enter', 'click appearance', 'click theme-light', 'click larger', 'key escape',
    'type 4100+53', 'key enter', 'wait 4153', 'capture applied'
)
Invoke-Window @(
    'wait 4153', 'click settings', 'click appearance', 'capture restored', 'click font', 'capture fonts',
    'key down', 'key down', 'key enter', 'click theme-dark', 'key escape',
    'type 4100+54', 'key enter', 'wait 4154', 'capture dark-applied',
    'click settings', 'click shell', 'capture shells', 'key escape', 'key escape',
    'click start-1', 'wait PS >', 'type exit', 'key enter', 'wait Session ended',
    'click settings', 'click default-session', 'key home', 'key enter', 'key escape', 'click start-1', 'wait PS >',
    'wait-agent pi', 'type exit', 'key enter', 'wait-count 2 PS >', 'settle', 'terminal', 'capture changed'
)
