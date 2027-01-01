$null = New-Item -ItemType File "$fixture/claude.exe"
$null = New-Item -ItemType Directory "$fixture/Graspace/Notes"
# The fixture launches only a profile-free shell. Exercise the pinned core's real status wire.
function Report($title, $state, $message) {
    $msg = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($message))
    $delay = $state -eq 'done' ? 'Start-Sleep 2; ' : ''
    'type ' + $delay + ('[Console]::Write("`e]0;π - {0} - Notes`a`e]7501;state={1}:app=pi:msg={2}`a")' -f $title, $state, $msg)
    'key enter'
}
Invoke-Window @(
    'wait PS >'
    'click add-workspace'
    'settle'
    'capture empty'
    'click overview-kinds'
    'settle'
    'capture kinds'
    'key escape'
    'settle'
    'click overview-start'
    'wait PS >'
    'type Split-Path -Leaf $pwd'
    'key enter'
    'wait Notes'
    'right-click workspace-2'
    'key home'
    'key enter'
    'settle'
    'capture quiet'
    'click overview-session-2'
    'wait Notes'
    'key ctrl-shift-n'
    'wait PS >'
    Report 'Write release notes' 'working' 'Writing docs/release-notes.md'
    'key ctrl-shift-n'
    'wait PS >'
    Report 'Measure cell width per font' 'blocked' 'There are two ways: measure once when the font changes and cache it, or measure on every layout. I suggest the first. Should I go ahead?'
    'key ctrl-shift-n'
    'wait PS >'
    Report 'Drag to resize the sidebar' 'done' 'The sidebar remembers its width after restart. All 12 tests pass.'
    'click workspace-2'
    'settle'
    'hover sidebar-edge'
    'settle'
    'capture working'
    'settle 100'
    'capture active'
    'click overview-session-2'
    'wait Notes'
    'hover start-2'
    'settle'
    'click kinds-2'
    'key end'
    'key enter'
    'wait PS >'
    'terminal'
    'type exit'
    'key enter'
    'wait Session ended'
    'reduce-motion'
    foreach ($mode in 'dark','light') {
        'click settings'
        'click appearance'
        "click theme-$mode"
        'settle'
        'key escape'
        'settle'
        "capture $mode-ended"
    }
    'click workspace-2'
    foreach ($mode in 'light','dark') {
        'click settings'
        'click appearance'
        "click theme-$mode"
        'settle'
        'key escape'
        'settle'
        'click browse'
        'settle'
        "capture $mode-sessions"
        'click workspace-2'
        'settle'
        "capture $mode-overview"
    }
    'click overview-session-2'
    'wait Notes'
)
Invoke-Window -Size small -Steps @(
    'wait Notes', 'click workspace-2', 'settle', 'key ctrl-shift-f6', 'key shift-tab',
    'settle', 'capture compact-focus', 'key enter', 'wait Notes'
)
