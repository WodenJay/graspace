# An unrecognized Codex conversation stays resumable after exit.
Move-Item "$fixture/pi.exe" "$fixture/codex.exe"
Invoke-Window @(
    'wait PS >', 'key ctrl-shift-n', 'wait PS >', 'type 1600+23; exit', 'key enter',
    'wait Session ended', 'click more-2', 'settle', 'capture agent-menu', 'key d',
    'wait No session open', 'settle', 'capture undo', 'click undo-remove', 'settle',
    'click quick-search', 'type New session', 'settle', 'key enter', 'wait 1623', 'settle',
    'click more-2', 'settle', 'key end', 'capture remove-focused', 'key enter',
    'wait No session open', 'settle', 'click more-1', 'settle', 'key d',
    'settle', 'capture remove-terminal', 'key escape', 'settle',
    'right-click workspace-1', 'settle', 'capture workspace-menu', 'key a',
    'settle', 'capture archive-confirm', 'key escape', 'settle',
    'right-click workspace-1', 'settle', 'key end', 'key enter',
    'settle', 'capture remove-workspace', 'key tab', 'key enter',
    'wait No active sessions', 'settle', 'capture removed'
)
