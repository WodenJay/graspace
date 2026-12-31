Invoke-Window @(
    'wait PS >', 'type Start-Sleep -Seconds 1; exit', 'key enter',
    'key ctrl-shift-p', 'settle', 'type Draft', 'remember-focus',
    'wait Session ended', 'settle', 'same-focus', 'capture search', 'key escape', 'settle', 'pane-focused', 'key enter', 'wait-count 2 PS >',
    'type Start-Sleep -Seconds 1; exit', 'key enter',
    'click more-1', 'key r', 'settle', 'type Draft', 'remember-focus',
    'wait Session ended', 'settle', 'same-focus', 'capture rename', 'key escape'
)
