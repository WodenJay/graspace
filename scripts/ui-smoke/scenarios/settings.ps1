Invoke-Window @(
    'wait PS >', 'type 4100+52', 'key enter', 'wait 4152',
    'click settings', 'capture dark', 'click prefer-terminal', 'click appearance', 'click theme-light', 'click larger', 'key escape',
    'type 4100+53', 'key enter', 'wait 4153', 'capture applied'
)
Invoke-Window @(
    'wait 4153', 'click settings', 'click appearance', 'capture restored', 'click font', 'capture fonts',
    'key down', 'key down', 'key enter', 'click theme-dark', 'key escape',
    'type 4100+54', 'key enter', 'wait 4154', 'capture dark-applied',
    'click settings', 'click shell', 'capture shells', 'key escape', 'key escape',
    'click new-terminal', 'wait PS >', 'type exit', 'key enter', 'wait Shell closed.',
    'click settings', 'click prefer-agent', 'key escape', 'click new-session', 'wait PS >',
    'type exit', 'key enter', 'wait Session ended.', 'capture changed'
)
