$shell = "$fixture/fish.exe" | ConvertTo-Json
Set-Content "$fixture/settings" "GSP-settings-5:{`"shell`":$shell}" -NoNewline
Invoke-Window @(
    'wait PS >', 'click settings', 'settle', 'capture missing',
    'click copy-selection', 'settle', 'setting copy_on_select false', "setting shell $shell", 'capture saved',
    'click shell', 'settle', 'key home', 'key enter', 'settle', 'setting shell null', 'capture default'
)
