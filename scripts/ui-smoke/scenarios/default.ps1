Remove-Item "$fixture/pi.exe"
Invoke-Window @(
    'wait PS >', 'absent second-1', 'absent kinds-1',
    ("type New-Item -ItemType File '{0}/claude.exe'; 'installed'+42" -f $fixture.Replace("'", "''")), 'key enter', 'wait installed42',
    'click start-1', 'wait PS >', 'terminal', 'shown second-1'
)
Invoke-Window @(
    'wait PS >', 'key ctrl-shift-n', 'wait PS >', 'wait-agent Claude Code',
    'hover start-1', 'settle', 'absent kinds-1', 'click second-1', 'wait PS >', 'terminal'
)
$null = New-Item -ItemType File "$fixture/pi.exe", "$fixture/codex.exe"
$null = New-Item -ItemType Directory "$fixture/Graspace/Notes"
Invoke-Window @(
    'wait PS >', 'click start-1', 'wait PS >', 'wait-agent pi',
    'hover start-1', 'settle', 'hover kinds-1', 'settle', 'shown list-menu', 'pane-focused', 'capture hover-menu',
    'hover list-menu', 'settle', 'capture inside', 'shown list-menu', 'hover sidebar-edge', 'settle 16', 'absent list-menu',
    'hover start-1', 'settle', 'click kinds-1', 'settle', 'capture clicked', 'shown list-menu',
    'key home', 'key enter', 'wait PS >', 'wait-agent Codex',
    'click add-workspace', 'settle', 'click overview-second', 'wait PS >', 'wait-agent Claude Code',
    'type Split-Path -Leaf $pwd', 'key enter', 'wait Notes',
    'hover start-1', 'settle', 'click second-1', 'wait PS >', 'wait-agent Claude Code',
    'type Split-Path -Leaf $pwd', 'key enter', 'wait Graspace',
    'click settings', 'settle', 'capture setting',
    'click second-session', 'key home', 'key down', 'key down', 'key enter', 'settle',
    'click default-session', 'key home', 'key down', 'key down', 'key enter', 'settle', 'capture swapped', 'key escape',
    'key ctrl-shift-n', 'wait PS >', 'wait-agent Codex',
    'click workspace-1', 'settle', 'click overview-second', 'wait PS >', 'wait-agent pi',
    ("type Remove-Item -LiteralPath '{0}/codex.exe'; 'removed'+42" -f $fixture.Replace("'", "''")), 'key enter', 'wait removed42',
    'key ctrl-shift-n', 'wait PS >', 'wait-agent Claude Code'
)
$null = New-Item -ItemType File "$fixture/codex.exe"
foreach ($mode in 'dark','light') {
    Invoke-Window @(
        'settle', 'click settings', 'click appearance', "click theme-$mode", 'settle', 'key escape',
        'click workspace-1', 'hover workspace-1', 'settle', "capture $mode-rest",
        'hover start-1', 'settle', "capture $mode-expanded",
        'hover kinds-1', 'settle', 'shown list-menu', 'hover overview-kinds', 'settle', 'shown list-menu',
        'hover sidebar-edge', 'settle 16', 'absent list-menu',
        'hover overview-kinds', 'settle', 'shown list-menu', 'click overview-kinds', 'settle', 'shown list-menu',
        'key escape', 'settle', 'absent list-menu', 'click overview-start', 'wait PS >', 'wait-agent Codex'
    )
    Invoke-Window -Size small -Steps @('wait PS >', 'click workspace-1', 'settle', "capture $mode-narrow")
}
