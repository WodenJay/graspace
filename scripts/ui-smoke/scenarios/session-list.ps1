$null = New-Item -ItemType File "$fixture/session-list"
Invoke-Window @(
    'settle', 'capture first', 'measure-switches',
    'key ctrl-shift-f6', 'key tab', 'key tab', 'key tab', 'key tab', 'key tab',
    'key end', 'key up', 'key tab', 'focused pin-2',
    'key ctrl-shift-tab', 'settle', 'capture last'
)
Write-Host ([IO.File]::ReadAllText("$fixture/Graspace/switch-times"))
Invoke-Window @(
    'settle', 'click more-1', 'key r',
    'type Collect release notes for the cross-platform rendering and accessibility review', 'key enter', 'settle'
)
foreach ($size in 'small','large') {
    Invoke-Window -Size $size -Steps @(
        'settle'
        foreach ($mode in 'dark','light') {
            'click settings'
            'click appearance'
            "click theme-$mode"
            'settle'
            'key escape'
            'settle'
            "capture $size-$mode-many"
            'key ctrl-shift-p'
            'settle'
            "capture $size-$mode-search"
            'key escape'
            'settle'
            'click browse'
            'settle'
            "capture $size-$mode-browse"
            'key ctrl-tab'
            'key ctrl-shift-tab'
            'settle'
        }
    )
}
