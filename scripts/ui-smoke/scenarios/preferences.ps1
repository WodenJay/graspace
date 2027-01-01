$null = New-Item -ItemType Directory "$fixture/Graspace/Notes"
$steps = @('wait PS >', 'reduce-motion', 'click add-workspace', 'settle')
foreach ($mode in 'dark', 'light') {
    $steps += 'click settings', 'click appearance', "click theme-$mode", 'settle', "capture appearance-$mode",
        "click $mode-palette", 'key home', "capture themes-$mode", 'key escape',
        'click font', 'key home', "capture fonts-$mode", 'key escape',
        'click general', "capture general-$mode", 'click shell', 'key home', "capture shells-$mode", 'key escape',
        'click updates', "capture updates-$mode",
        'tab-to check-updates', 'tab-to automatic-updates', 'tab-to release-notes', 'key escape',
        'click more-1', 'key down', 'key down', "capture session-$mode", 'key escape',
        'right-click workspace-2', 'key down', "capture workspace-$mode", 'key escape'
}
Invoke-Window $steps
