# The command cannot finish until the new daemon and GUI are running.
Invoke-Window @(
    'wait PS >'
    'type (3100+27); while (!(Test-Path resume)) { sleep -Milliseconds 50 }; (4100+27)'
    'key enter'
    'wait 3127'
    'capture before'
    'upgrade'
)
$deadline = [DateTime]::UtcNow.AddSeconds(30)
foreach ($name in 'restarted','continued') {
    while (!(Test-Path "$screenshots/$name.png")) {
        if ([DateTime]::UtcNow -gt $deadline) { throw "Missing $name after upgrade" }
        Start-Sleep -Milliseconds 100
    }
    if ($name -eq 'restarted') { New-Item -ItemType File "$fixture/Graspace/resume" | Out-Null }
}
