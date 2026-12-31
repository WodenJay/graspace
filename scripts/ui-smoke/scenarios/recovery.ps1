Invoke-Window @('wait PS >', 'key ctrl-shift-n', 'wait PS >')
# Simulate losing the GUI, daemon and terminal server, retaining only fixture files.
$job.Dispose()
$job = [SmokeJob]::new()
try {
    Invoke-Window @(
        'wait No session open', 'capture dormant',
        'key ctrl-tab', 'wait PS >', 'capture agent',
        'key ctrl-tab', 'wait PS >', 'capture shell'
    )
} finally { $job.Dispose() }
