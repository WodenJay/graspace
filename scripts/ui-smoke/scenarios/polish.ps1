Invoke-Window @(
    'wait PS >', 'capture terminal',
    'key ctrl-shift-f6', 'settle', 'capture focus', 'key tab', 'key tab', 'settle', 'capture newFocus', 'key enter', 'settle',
    'wait PS >', 'settle', 'capture created', 'type exit', 'key enter', 'settle', 'wait Session ended.', 'settle', 'capture ended',
    'key ctrl-tab', 'wait PS >', 'settle', 'capture main',
    'click choose-workspace', 'settle', 'capture new', 'key escape', 'settle',
    'key ctrl-shift-f6', 'key tab', 'key tab', 'key tab', 'settle', 'capture workspaceFocus',
    'key tab', 'key tab', 'key end', 'settle', 'capture rowFocus', 'key shift-f10', 'settle', 'capture menu',
    'key p', 'settle', 'capture pinned', 'click group-0', 'settle', 'capture folded', 'click group-0', 'settle', 'capture expanded',
    'click new-project', 'settle', 'capture project', 'key escape', 'settle',
    'key ctrl-shift-p', 'settle', 'capture search', 'key escape', 'settle',
    'click settings', 'settle', 'capture settings', 'click font', 'settle', 'capture font', 'key escape', 'settle',
    'click shell', 'settle', 'capture shell', 'key escape', 'settle', 'click theme-light', 'settle', 'capture preferences',
    'key escape', 'settle', 'capture light', 'click settings', 'settle', 'click theme-dark',
    'key escape', 'settle',
    'key ctrl-shift-b', 'settle', 'capture collapsed', 'key ctrl-shift-b', 'settle',
    'reduce-motion', 'key ctrl-shift-b', 'capture reduced', 'key ctrl-shift-b',
    'click browse', 'settle', 'capture active', 'type zzzyyy', 'settle', 'capture noResults',
    'click browse', 'settle', 'click archived', 'settle', 'capture emptyArchived',
    'click active', 'settle', 'click sort', 'settle', 'capture sort', 'key escape', 'settle',
    'click filter', 'settle', 'capture filter', 'key escape', 'settle',
    'click archive-2', 'settle', 'click archive-1', 'wait No active sessions',
    'settle', 'capture emptyActive', 'click archived', 'settle', 'capture archived'
)
Invoke-Window @(
    'wait No active sessions', 'key ctrl-shift-n', 'wait PS >',
    'type pwsh -NoProfile -Command Start-Sleep 20', 'key enter', 'settle',
    'click more-3', 'key a', 'settle', 'settle', 'capture archive', 'key enter', 'wait No active sessions', 'settle', 'capture empty'
)
