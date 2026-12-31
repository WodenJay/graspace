$null = New-Item -ItemType File "$fixture/session-list"
Invoke-Window @(
    'settle', 'capture first', 'measure-switches',
    'key ctrl-shift-f6', 'key tab', 'key tab', 'key tab', 'key tab', 'key tab',
    'key end', 'key up', 'key tab', 'focused pin-2',
    'key ctrl-shift-tab', 'settle', 'capture last'
)
Write-Host ([IO.File]::ReadAllText("$fixture/Graspace/switch-times"))
