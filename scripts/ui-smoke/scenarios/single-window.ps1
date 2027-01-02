function Wait-Capture([string[]]$Names) {
    $deadline = [DateTime]::UtcNow.AddSeconds(40)
    while (!($found = @($Names | Where-Object { Test-Path "$screenshots/$_.png" }))) {
        if ([DateTime]::UtcNow -gt $deadline) { throw "Missing $($Names -join ' or ')" }
        Start-Sleep -Milliseconds 100
    }
    $found
}

Invoke-Window @('wait PS >', 'raises-on-start')

# Two starts race while the previous window closes.
Invoke-Window @('wait PS >', 'start settle 90;capture race-a', 'start settle 90;capture race-b')
$null = Wait-Capture 'race-a', 'race-b'
Start-Sleep -Seconds 5
if (@(Wait-Capture 'race-a', 'race-b').Count -ne 1) { throw 'Both starts opened a window' }

# A window that stops responding gives way without losing the draft.
Set-Content "$fixture/Graspace/notes.md" 'original'
Invoke-Window @(
    'wait PS >', 'click mode-editor', 'settle', 'click files-1', 'settle 36', 'click entry-1-notes.md', 'settle 24',
    'click editor-text', 'key ctrl-a', 'type draft', 'settle 36',
    'start wait PS >;click mode-editor;settle 36;shown dirty-notes.md;capture after-hang', 'hang'
)
$null = Wait-Capture 'after-hang'
