Invoke-Window @('wait PS >', 'key ctrl-shift-n', 'wait PS >')
# Simulate losing the GUI, daemon and terminal server, retaining only fixture files.
$job.Dispose()
$job = [SmokeJob]::new()
try {
    Invoke-Window @(
        'wait No saved output', 'capture dormant',
        'key enter', 'wait PS >', 'capture agent',
        'key ctrl-tab', 'wait No saved output', 'key enter', 'wait PS >', 'capture shell'
    )
} finally { $job.Dispose() }
