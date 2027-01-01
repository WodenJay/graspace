# The first session replaces the folder list, which had keyboard focus.
$null = New-Item -ItemType File "$fixture/empty"
$root = (New-Item -ItemType Directory "$fixture/pi/sessions" -Force).FullName
$cwd = (New-Item -ItemType Directory "$fixture/code/demo").FullName
@{ type = 'session'; id = 'demo'; cwd = $cwd; timestamp = [DateTime]::UtcNow.ToString('o') } |
    ConvertTo-Json -Compress | Set-Content "$root/demo.jsonl"
Invoke-Window @(
    'settle', 'capture folders', 'click start-session', 'wait PS >', 'settle', 'pane-focused',
    'type 2300+45', 'key enter', 'wait 2345', 'capture started'
)
