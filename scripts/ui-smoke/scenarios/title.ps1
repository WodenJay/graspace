Invoke-Window @(
    'wait PS >', 'click title-workspace', 'settle', 'click overview-session-1', 'wait PS >',
    'key ctrl-shift-f6', 'key tab', 'focused toggle-sidebar', 'key tab', 'focused title-workspace',
    'key enter', 'settle', 'click overview-session-1', 'wait PS >',
    'click toggle-sidebar', 'settle', 'click title-workspace', 'settle',
    'click overview-session-1', 'wait PS >', 'click toggle-sidebar', 'settle'
)
Invoke-Window -Size small -Steps @(
    'wait PS >'
    'right-click workspace-1'
    'key r'
    'settle'
    'type Accounting and monthly payment reports'
    'key enter'
    'settle'
    'click start-1'
    'wait PS >'
    'wait-agent pi'
    'settle'
    'click more-2'
    'key r'
    'type Review retry policy for failed receipts'
    'key enter'
    'settle'
    'key escape'
    'pane-focused'
    'type [Console]::Write("`e]7501;state=working`a"); Clear-Host'
    'key enter'
    'settle 60'
    foreach ($mode in 'dark','light') {
        'click settings'
        'click appearance'
        "click theme-$mode"
        'settle'
        'key escape'
        'settle'
        "capture $mode-long-title-ring"
        'click title-workspace'
        'settle'
        "capture $mode-overview-ring"
        'click overview-session-2'
        'wait PS >'
    }
)
