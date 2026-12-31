Invoke-Window @(
    'wait PS >', 'click more-1', 'key r', 'type Research', 'key enter', 'settle',
    'click browse', 'settle', 'capture active', 'click archive-1', 'wait No active sessions',
    'click archived', 'settle', 'capture archived', 'click remove-1', 'settle',
    'capture remove-archived', 'key escape', 'settle', 'key ctrl-shift-p', 'settle',
    'type SEARCH', 'settle', 'capture quick', 'key enter', 'wait Session ended', 'key enter', 'wait PS >',
    'type 2100+26', 'key enter', 'wait 2126', 'click more-1', 'settle', 'capture menu', 'key a',
    'wait No active sessions'
)
Invoke-Window @(
    'wait No active sessions', 'click quick-search', 'key enter', 'wait Session ended', 'click resume', 'wait PS >'
)
