Invoke-Window @(
    'wait PS >', 'check-fonts', 'click settings', 'click appearance', 'click font', 'settle', 'capture choices',
    'choose-font Consolas', 'settle', 'expect-font 13 Consolas', 'click larger', 'settle', 'expect-font 14 Consolas', 'key escape',
    'key ctrl-=', 'expect-font 15 Consolas', "expect-icon `u{f120}", "expect-icon `u{f0001}",
    'type "┌─────────────┐`n│ `u{f120} `u{f07b} `u{e0b0} `u{f126} `u{f0001}   │`n└─────────────┘"', 'key enter',
    'type 5100+56', 'key enter', 'wait 5156', 'settle', 'capture resized'
)
Invoke-Window @('wait 5156', 'expect-font 14 Consolas', 'save-font Graspace Uninstalled Mono')
Invoke-Window @(
    'wait 5156', 'expect-font 14 JetBrainsMono Nerd Font Mono',
    'click settings', 'click appearance',
    'click smaller', 'click smaller', 'click smaller', 'click smaller', 'click smaller', 'click smaller',
    'settle', 'expect-font 8 JetBrainsMono Nerd Font Mono', 'capture minimum', 'disabled smaller'
)
