# Content sizes exclude the Windows title bar, as in the reference.
Set-Content "$fixture/sidebar-width" '240' -NoNewline
function Overview($size, $theme, [string[]]$steps) {
    Invoke-Window -Size $size -OverviewTheme $theme -Steps @(
        'reduce-motion'
        'settle 24'
        'hover sidebar-edge'
        'remember-header'
        $steps
    )
}
$graph = @(
    'click overview-worktrees'
    'hover sidebar-edge'
    'settle 22'
    'same-header'
    'above graph-row-0 graph-row-1'
)
$diff = @(
    'click graph-file-10'
    'hover sidebar-edge'
    'settle 20'
    'above diff-back diff-code'
)
Overview 1400x1060 Dark @(
    'capture 1-sessions'
    'tab-to past-filter'
    'key down'
    'settle'
    'focused past-1-Tell idle Windows shells from busy ones'
    'key end'
    'settle'
    'focused past-3-Group past conversations by date'
    'tab-to overview-worktrees'
    'key enter'
    'settle 25'
    'same-header'
    'above graph-file-0 graph-file-1'
    'tab-to graph-row-0'
    'key pagedown'
    'settle'
    'key home'
    'settle'
    'focused graph-row-0'
)
Overview 1400x1340 Dark @($graph; 'capture 2-dark')
Overview 1400x1340 Light @($graph; 'capture light-tall')
Overview 1400x1060 Light @('capture light-sessions')
Overview 1400x900 Light @($graph; 'capture 3-light'; $diff; 'capture light-diff')
Overview 1400x900 Dark @(
    $graph
    $diff
    'capture 4-diff'
    'diff-overscroll'
    'key end'
    'settle'
    'offscreen diff-back'
    'key home'
    'settle'
    'focused diff-back'
    'key escape'
    'settle'
    'focused graph-file-10'
    'same-header'
)
foreach ($theme in 'Dark','Light') {
    Overview 1400x2700 $theme @(
        $graph
        'click graph-row-1'
        'hover sidebar-edge'
        'settle 20'
        'same-header'
        'above graph-row-70 graph-row-71'
        if ($theme -eq 'Dark') { 'capture 5-history' } else { 'capture light-history' }
    )
    Overview 1400x820 $theme @(
        $graph
        'click graph-row-5'
        'hover sidebar-edge'
        'settle 22'
        'same-header'
        'above graph-file-0 graph-file-1'
        if ($theme -eq 'Dark') { 'capture 6-commit' } else { 'capture light-commit' }
    )
    Overview 900x700 $theme @(
        $graph
        if ($theme -eq 'Dark') { 'capture 7-narrow' } else { 'capture light-narrow' }
        'click graph-row-0'
        'hover sidebar-edge'
        'settle 20'
        'above graph-back graph-file-0'
        if ($theme -eq 'Dark') { 'capture 8-details' } else { 'capture light-details' }
        'tab-to graph-file-26'
        'settle'
        'focused graph-file-26'
        'shift-tab-to graph-file-10'
        'key enter'
        'settle 20'
        'focused diff-back'
        'key escape'
        'settle'
        'focused graph-file-10'
        'key escape'
        'settle'
        'focused graph-row-0'
        'same-header'
    )
}
