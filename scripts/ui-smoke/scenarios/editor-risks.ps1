Invoke-Window @('editor-risk ime', 'capture compose', 'editor-risk blur', 'editor-risk check')
foreach ($case in 'large','long') {
    Invoke-Window @("editor-risk $case", "capture $case", 'editor-risk edit', "capture $case-end")
}
