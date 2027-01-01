# An unrecognized Codex conversation stays resumable after exit.
Move-Item "$fixture/pi.exe" "$fixture/codex.exe"
$null = New-Item -ItemType File "$fixture/opencode.exe"
Invoke-Window @(
    'wait PS >', 'capture terminal',
    'key ctrl-shift-f6', 'settle', 'capture focus', 'key tab', 'key tab', 'settle', 'capture browseFocus', 'key ctrl-shift-n', 'settle',
    'wait PS >', 'settle', 'capture created', 'type exit', 'key enter', 'settle', 'wait Session ended', 'settle', 'capture ended',
    'key ctrl-tab', 'wait PS >', 'settle', 'capture main',
    'hover start-1', 'settle', 'click kinds-1', 'settle', 'capture new', 'key escape', 'settle',
    'key ctrl-shift-f6', 'key tab', 'key tab', 'key tab', 'settle', 'capture workspaceFocus',
    'key tab', 'key down', 'key down', 'settle', 'capture rowFocus', 'key shift-f10', 'settle', 'capture menu',
    'key p', 'settle 2', 'capture pinning', 'settle', 'capture pinned',
    'right-click workspace-1', 'settle', 'key r', 'settle', 'capture workspace', 'key escape', 'settle',
    'key ctrl-shift-p', 'settle 1', 'capture opening', 'settle', 'capture search', 'key escape', 'settle 1', 'capture closing', 'settle',
    'click settings', 'settle', 'capture settings', 'click shell', 'settle', 'capture shell', 'key escape', 'settle',
    'click appearance', 'click font', 'settle', 'capture font', 'key escape', 'settle', 'click theme-light', 'settle', 'capture preferences',
    'key escape', 'settle', 'capture light', 'click settings', 'settle', 'click appearance', 'click theme-dark',
    'key escape', 'settle',
    'key ctrl-shift-b', 'settle 2', 'capture collapsing', 'settle', 'capture collapsed', 'key ctrl-shift-b', 'settle',
    'reduce-motion', 'key ctrl-shift-b', 'capture reduced', 'key ctrl-shift-b', 'capture restored',
    'key ctrl-shift-p', 'capture reducedOpen', 'key escape', 'capture reducedClose',
    'click browse', 'settle', 'capture active', 'type zzzyyy', 'settle', 'capture noResults',
    'click browse', 'settle', 'click archived', 'settle', 'capture emptyArchived',
    'click active', 'settle', 'click sort', 'settle', 'capture sort', 'key escape', 'settle',
    'click filter', 'settle', 'capture filter', 'key escape', 'settle',
    'click archive-2', 'settle', 'click archive-1', 'wait No active sessions',
    'settle', 'capture emptyActive', 'click archived', 'settle', 'capture archived'
)
Invoke-Window @(
    'wait No active sessions', 'click settings', 'settle', 'click default-session', 'key end', 'key enter', 'settle', 'key escape', 'settle',
    'key ctrl-shift-n', 'wait PS >',
    'type pwsh -NoProfile -Command Start-Sleep 20', 'key enter', 'wait-child',
    'click more-3', 'key a', 'settle', 'settle', 'capture archive', 'focused cancel',
    'key tab', 'focused ok', 'key enter', 'wait No active sessions', 'settle', 'capture empty'
)
