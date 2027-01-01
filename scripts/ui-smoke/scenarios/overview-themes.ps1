Set-Content "$fixture/sidebar-width" '240' -NoNewline
foreach ($theme in 'CodeDark','CodeLight','OneDark','Dracula','TokyoNight','Catppuccin','Gruvbox','Nord','GithubDark','GithubLight') {
    Invoke-Window -Size 1400x900 -OverviewTheme $theme -Steps @(
        'reduce-motion'
        'settle 20'
        'click overview-worktrees'
        'hover sidebar-edge'
        'settle 20'
        'above graph-file-0 graph-file-1'
        "capture $theme-graph"
        'click graph-file-10'
        'hover sidebar-edge'
        'settle 20'
        'above diff-back diff-code'
        "capture $theme-diff"
    )
}
