$steps = @('wait PS >', 'reduce-motion', 'click new-project', 'type Notes', 'key enter', 'settle')
foreach ($mode in 'dark', 'light') {
    $steps += 'click settings', 'click appearance', "click theme-$mode", 'settle', "capture appearance-$mode",
        "click $mode-palette", 'key home', "capture themes-$mode", 'key escape',
        'click font', 'key home', "capture fonts-$mode", 'key escape',
        'click general', "capture general-$mode", 'click shell', 'key home', "capture shells-$mode", 'key escape',
        'click updates', "capture updates-$mode",
        'key tab', 'focused check-updates', 'key tab', 'focused automatic-updates', 'key tab', 'focused release-notes', 'key escape',
        'click more-1', 'key down', 'key down', "capture session-$mode", 'key escape',
        'right-click group-1', 'key down', "capture project-$mode", 'key escape'
}
Invoke-Window $steps
