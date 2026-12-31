# Adding the configured directory selects the Playground without opening a session.
$null = New-Item -ItemType Directory "$fixture/Graspace/Notes"
Invoke-Window @(
    'wait PS >', 'click settings', 'click change-playground', 'settle', 'key escape',
    'click add-workspace', 'settle', 'capture playground',
    'click overview-start', 'wait PS >', 'type Split-Path -Leaf $pwd', 'key enter', 'wait Notes'
)
