$open = @('wait PS >', 'click mode-editor', 'settle', 'click files-1', 'settle 36')
[IO.File]::WriteAllText("$fixture/Graspace/ime.rs", '')
Invoke-Window ($open + @(
    'click entry-1-ime.rs', 'settle 36', 'click editor-text', 'editor-risk ime', 'capture compose',
    'click mode-agent', 'settle', 'editor-risk check', 'click mode-editor', 'settle', 'shown dirty-ime.rs', 'editor-risk resume',
    'key ctrl-w', 'settle', 'click save-discard'
))
[IO.File]::WriteAllText("$fixture/Graspace/large.rs", ("fn example() { let greeting = `"Hello, world!`"; }`n" * 105000))
[IO.File]::WriteAllText("$fixture/Graspace/long.rs", ('x' * 1000000))
foreach ($case in 'large','long') {
    Invoke-Window ($open + @(
        "click entry-1-$case.rs", 'settle 60', 'click editor-text', "capture $case",
        'editor-risk edit', "capture $case-end", 'key ctrl-w', 'settle', 'click save-discard'
    ))
}
