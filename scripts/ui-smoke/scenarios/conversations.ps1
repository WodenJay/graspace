$null = New-Item -ItemType File "$fixture/empty"
$root = "$fixture/pi/sessions"
$null = New-Item -ItemType Directory $root -Force
$cwd = (New-Item -ItemType Directory "$fixture/code/api-gateway").FullName
$now = [DateTime]::UtcNow
foreach ($i in 1..1000) {
    $time = $now.AddHours(-4 * $i).ToString('o')
    $session = @{ type = 'session'; id = "trace-$i"; cwd = $cwd; timestamp = $time }
    $title = switch ($i) {
        1 { 'Trace key rotation' }
        2 { 'Explain the rate limiter' }
        3 { 'Test error replies' }
        999 { 'Fix retry policy' }
        default { "Review request $i" }
    }
    $name = @{ type = 'session_info'; name = $title; timestamp = $time }
    $session, $name | ForEach-Object { ConvertTo-Json $_ -Compress } | Set-Content "$root/test_trace-$i.jsonl"
}
Invoke-Window @(
    'settle 40', 'key enter', 'settle 30', 'expect-workspace api-gateway', 'capture past',
    'drag-scrollbar down', 'settle', 'capture dragged', 'hover past-0-trace-1000',
    'drag-scrollbar up', 'settle',
    'scroll past-0-trace-2 -1450', 'settle', 'capture scrolled', 'scroll past-0-trace-39 2000', 'settle',
    'click past-filter', 'key down', 'key end', 'settle', 'capture last', 'focused past-0-trace-1000',
    'key home', 'settle', 'focused past-0-trace-1', 'key up', 'settle', 'type RETRY', 'settle', 'capture filtered',
    'click past-0-trace-999', 'wait PS >', 'type Split-Path -Leaf $pwd', 'key enter', 'wait api-gateway',
    'click workspace-1', 'settle 20', 'capture quiet', 'click past-filter', 'type retry', 'settle',
    'click past-0-trace-999', 'wait api-gateway'
)
