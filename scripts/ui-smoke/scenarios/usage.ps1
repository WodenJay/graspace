$null = New-Item -ItemType Directory "$fixture/Graspace/Notes"
$null = New-Item -ItemType File "$fixture/empty"
Invoke-Window @(
    'settle', 'click open-folder', 'settle', 'expect-workspace Notes',
    'click settings', 'click usage', 'capture scan', 'settle 75', 'capture empty'
)
$root = "$fixture/pi/sessions/work"
$null = New-Item -ItemType Directory $root -Force
$now = [DateTime]::Now
$project = "$fixture/claude/projects/opaque"
$null = New-Item -ItemType Directory $project -Force
$id = '8a50eeed-fadb-485a-9511-c62127e9f7ac'
@{
    type='assistant'; sessionId=$id; cwd="$fixture/Graspace/Notes"; timestamp=$now.ToUniversalTime().ToString('o')
    message=@{ id='msg_1'; model='claude-sonnet-4-6'; usage=@{input_tokens=100000; output_tokens=5000} }
} | ConvertTo-Json -Depth 5 -Compress | Set-Content "$project/$id.jsonl"
@{
    type='assistant'; sessionId=$id; cwd="$fixture/Graspace/Notes"; timestamp=$now.ToUniversalTime().ToString('o')
    message=@{ id='msg_2'; model='unknown-model'; usage=@{input_tokens=50000} }
} | ConvertTo-Json -Depth 5 -Compress | Add-Content "$project/$id.jsonl"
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
    'capture all-agents', 'click Claude Code', 'capture claude', 'key pagedown', 'capture claude-cost',
    'key pageup', 'click pi', 'capture pi', 'click All agents',
    'click previous-period', 'capture month', 'click Sessions', 'click Week', 'capture week',
    'click Turns', 'click Year', 'capture year', 'click appearance', 'click theme-light',
    'click usage', 'settle 75', 'click Tokens', 'capture light', 'click usage-calendar',
    'focused usage-bars', 'key right', 'key tab', 'focused usage-calendar',
    'key end', 'key left', 'key enter', 'focused usage-bars', 'capture day',
    'key pagedown', 'capture breakdown'
)
foreach ($mode in 'dark','light') {
    Invoke-Window @(
        'settle', 'reduce-motion', 'click settings', 'click appearance', "click theme-$mode",
        'click usage', 'settle 75', 'hold usage-bars', "capture $mode-held",
        'release', 'focused usage-bars', "capture $mode-selected",
        'key right', "capture $mode-arrow", 'key tab', 'focused usage-calendar',
        'key left', "capture $mode-calendar", 'key shift-tab', 'focused usage-bars',
        "capture $mode-bars", 'click usage-calendar', 'focused usage-bars', "capture $mode-open"
    )
}
Invoke-Window -Size small -Steps @(
    'settle', 'click settings', 'key tab', 'key tab', 'key tab', 'key enter', 'settle 40',
    'key tab', 'key tab', 'key tab', 'key tab', 'key tab', 'key tab', 'key tab', 'key tab',
    'key tab', 'key tab', 'key tab', 'key tab', 'key tab', 'settle', 'capture compact-bars', 'focused usage-bars',
    'key tab', 'settle', 'capture compact-calendar', 'focused usage-calendar',
    'key enter', 'settle', 'capture compact-day', 'focused usage-bars'
)
