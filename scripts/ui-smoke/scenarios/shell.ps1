# The second result is released only once the first GUI process is gone.
Invoke-Window @(
    'wait PS >'
    'type Write-Host -ForegroundColor Green ("`u{f120} `u{754c} OK"); (3100+27); while (!(Test-Path resume)) { sleep -Milliseconds 50 }; (4100+27)'
    'key enter'
    'wait 3127'
    'capture first'
)
New-Item -ItemType File -Path "$fixture\Graspace\resume" | Out-Null
Invoke-Window @(
    'wait 3127'
    'wait 4127'
    'capture reopened'
)
