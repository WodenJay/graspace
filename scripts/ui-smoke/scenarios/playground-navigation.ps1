Invoke-Window @(
    'wait PS >', 'type 1200+34', 'key enter', 'wait 1234',
    'hover start-0', 'settle', 'click second-0', 'wait PS >', 'terminal', 'type exit', 'key enter', 'wait Session ended',
    'click pin-2', 'settle', 'click start-0', 'wait PS >',
    'click playground-arrow', 'settle', 'capture folded',
    'key ctrl-tab', 'wait 1234', 'key ctrl-shift-tab', 'wait Session ended',
    'capture pinned', 'key ctrl-tab', 'wait 1234', 'hover pin-1', 'capture skipped',
    'click browse', 'settle', 'capture sessions',
    'click start-0', 'wait PS >',
    'type [Console]::Write("`e]0;π - Pick a color - graspace-playground`a`e]7501;state=blocked:app=pi:msg=UmVkPw==`a")',
    'key enter', 'settle 70', 'capture waiting',
    'click playground-arrow', 'settle', 'capture dark',
    'click settings', 'click appearance', 'click theme-light', 'settle', 'key escape',
    'settle', 'capture light'
)
