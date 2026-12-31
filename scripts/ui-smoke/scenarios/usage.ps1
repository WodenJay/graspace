$null = New-Item -ItemType Directory "$fixture/Graspace/Notes"
$null = New-Item -ItemType File "$fixture/empty"
Invoke-Window @(
    'settle', 'click open-folder', 'settle', 'expect-workspace Notes',
    'click settings', 'click usage', 'capture scan', 'settle 75', 'capture empty'
)
$root = "$fixture/pi/sessions/work"
$null = New-Item -ItemType Directory $root -Force
$now = [DateTime]::Now
foreach ($i in 0..364) {
    if ($i % 5 -eq 3) { continue }
    $time = $now.AddDays(-$i).ToUniversalTime().ToString('o')
    $cwd = if ($i % 4) { "$fixture/Graspace/Notes" } else { $fixture }
    $model = if ($i % 3) { 'blue' } else { 'red' }
    @(
        @{ type='session'; id="s$i"; cwd=$cwd; timestamp=$time }
        @{ type='message'; id="q$i"; timestamp=$time; message=@{role='user'; content='Private'} }
        @{ type='message'; id="a$i"; timestamp=$time; message=@{role='assistant'; model=$model; usage=@{input=10000+($i*35713)%600000; output=500; cost=@{total=0.25}}} }
    ) | ForEach-Object { $_ | ConvertTo-Json -Depth 6 -Compress } | Set-Content "$root/$i.jsonl"
}
Invoke-Window @(
    'settle', 'click settings', 'click usage', 'settle 75',
    'click previous-period', 'capture month', 'click Sessions', 'click Week', 'capture week',
    'click Turns', 'click Year', 'capture year', 'click appearance', 'click theme-light',
    'click usage', 'settle 75', 'click Tokens', 'capture light', 'click usage-calendar',
    'focused usage-bars', 'key right', 'key tab', 'focused usage-calendar',
    'key end', 'key left', 'key enter', 'focused usage-bars', 'capture day',
    'key pagedown', 'capture breakdown'
)
Invoke-Window -Size small -Steps @(
    'settle', 'click settings', 'key tab', 'key tab', 'key tab', 'key enter', 'settle 40',
    'key tab', 'key tab', 'key tab', 'key tab', 'key tab', 'key tab', 'key tab', 'key tab',
    'key tab', 'key tab', 'settle', 'capture compact-bars', 'focused usage-bars',
    'key tab', 'settle', 'capture compact-calendar', 'focused usage-calendar',
    'key enter', 'settle', 'capture compact-day', 'focused usage-bars'
)
