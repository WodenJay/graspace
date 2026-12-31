$null = New-Item -ItemType Directory "$fixture/Graspace/Notes"
$null = New-Item -ItemType File "$fixture/empty"
Invoke-Window @(
    'settle', 'expect-workspace', 'capture empty',
    'click open-folder', 'settle', 'expect-workspace Notes', 'capture selected'
)
