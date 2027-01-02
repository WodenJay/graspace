. "$PSScriptRoot/../editor-fixture.ps1"
@'
function prompt { '> ' }
[Console]::Write("`e[2J`e[H`e[90m~/Graspace  refactor/deepen-modules`e[0m`n`n")
Write-Host "`e[94m>`e[0m 把 settings 按名字保存,菜单动作只描述一次`n"
Write-Host "`e[38;2;73;206;141m●`e[0m 我先看 settings/mod.rs 和 menus.rs 现在怎么写。`n"
Write-Host "`e[38;2;73;206;141m●`e[0m Read(crates/gsp-daemon/src/settings/mod.rs)"
Write-Host "`e[38;2;73;206;141m●`e[0m Update(crates/gsp-gui/src/sidebar/menus.rs)"
Write-Host "`e[90m  └   Updated with 24 additions and 61 removals`e[0m`n"
Write-Host "`e[96m✻ Working… (2m 14s)`e[0m`n"
Write-Host "`e[90m───────────────────────────────────────────`e[0m"
'@ | Set-Content "$fixture/session.ps1"

Invoke-Window -Size $size -Steps @(
    'wait PS >', 'click more-1', 'key r', 'type Deepen settings module', 'key enter', 'settle',
    'click add-workspace', 'settle'
    foreach ($id in 1,2) { "hold workspace-$id"; 'move-held workspace-0'; 'release'; 'settle' }
    'click workspace-1', 'settle', 'click overview-session-1', 'wait PS >',
    'type . ../session.ps1', 'key enter', 'wait Updated with'
)

foreach ($mode in 'dark','light') {
    Invoke-Window -Size $size -Steps @(
        'wait Updated with', 'reduce-motion', 'click settings', 'click appearance', "click theme-$mode", 'settle',
        'click editor', 'hover brand', 'settle', "capture $mode-settings", 'key escape', 'settle',
        'key ctrl-shift-e', 'hover brand', 'settle', "capture $mode-first", 'pane-focused', 'above files-1 files-2', 'above files-2 files-0'
        $open
        "capture $mode-clean", 'key ctrl-shift-p', 'type settings', 'settle 20', 'shown file-hit-9', "capture $mode-search", 'key escape',
        'click editor-text', 'key ctrl-end', 'type // mine', 'key ctrl-home', 'hover brand', 'settle',
        'shown dirty-menus.rs', "capture $mode-dirty",
        'click tree-1', 'hover brand', 'settle', "capture $mode-menu", 'key escape', 'settle', 'key ctrl-shift-e', 'settle',
        "type Add-Content ../deepen/$sidebar/menus.rs '// $mode'; '$mode'+42", 'key enter', "wait ${mode}42",
        'key ctrl-shift-e', 'settle 36', 'shown conflict-menus.rs', 'key ctrl-s', 'settle 20', 'hover brand', "capture $mode-conflict",
        'click save-discard', 'settle 20', 'absent dirty-menus.rs'
        $close
        'type . ../session.ps1', 'key enter', 'wait Updated with', 'settle 36'
    )
}

Invoke-Window -Size $size -Steps @(
    'wait Updated with', 'click more-1', 'key r', 'type cargo run', 'key enter', 'settle'
    $id = 1
    foreach ($pair in @('1','Worktree checks'),@('1','Copy on select'),@('1','Deepen settings module'),@('2','Sort reading list')) {
        "click start-$($pair[0])", 'wait PS >', 'settle'
        $id++
        "click more-$id", 'key r', "type $($pair[1])", 'key enter', 'settle'
    }
    'click workspace-1', 'settle 24', 'click overview-worktrees', 'settle 36',
    'click graph-file-0', 'settle 24', 'shown diff-open', 'hover brand', 'capture light-diff',
    'click settings', 'click appearance', 'click theme-dark', 'key escape', 'settle 24', 'hover brand', 'capture dark-diff'
)
