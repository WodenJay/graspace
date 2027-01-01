$src = (New-Item -ItemType Directory "$fixture/Graspace/src").FullName
$source = @(
    '// Build a short greeting.'
    'pub fn greeting(name: &str) -> String {'
    '    format!("Hello, {name}!")'
    '}'
    1..200 | ForEach-Object { "// line $_" }
)
Copy-Item "$PSScriptRoot/../../../icons/graspace.png" "$src/icon.png"
[IO.File]::WriteAllBytes("$src/other.bin", [byte[]]@(0,1))
$file = [IO.File]::Create("$src/oversize")
try { $file.SetLength(10MB + 1) } finally { $file.Dispose() }
foreach ($theme in 'dark','light') {
    Set-Content "$src/example.rs" $source
    Invoke-Window @(
        'wait PS >', 'click settings', 'click appearance', "click theme-$theme", 'settle', 'key escape',
        'pane-focused', 'key ctrl-shift-e', 'settle', 'absent browse', 'shown files-0', 'shown files-1',
        'absent entry-1-src', "capture $theme-first",
        'click files-1', 'settle 40', 'shown entry-1-src', 'click entry-1-src', 'settle 40',
        'shown entry-1-src/example.rs', 'key down', 'key enter', 'settle 40', 'shown editor-text', "capture $theme-open",
        'scroll editor-text -900', 'settle', 'editor-scrolled greeting', "capture $theme-scrolled",
        'click mode-agent', 'settle', 'shown browse', 'absent editor-text', 'pane-focused',
        "type (1..200 | % { '// $theme change ' + `$_ }) | Set-Content src/example.rs; Set-Content src/new-$theme ok; '$theme'+42", 'key enter', "wait ${theme}42", 'settle 16',
        'click mode-editor', 'settle', 'shown entry-1-src/example.rs', "shown entry-1-src/new-$theme", 'shown editor-text', "editor-scrolled $theme change", "capture $theme-reloaded",
        'click entry-1-src', 'settle 30', 'absent entry-1-src/example.rs', 'shown editor-text',
        'click editor-text', 'key ctrl-a', 'key delete', 'settle', 'shown dirty-example.rs', 'key ctrl-z', 'settle', 'absent dirty-example.rs', 'key ctrl-shift-e', 'settle', 'shown browse',
        'key ctrl-shift-e', 'settle', 'click entry-1-src', 'settle 16',
        'click entry-1-src/icon.png', 'settle 16', 'absent editor-text', 'shown editor-image', "capture $theme-image",
        'click entry-1-src/other.bin', 'settle 16', 'shown Binary file', "capture $theme-binary",
        'click entry-1-src/oversize', 'settle 16', 'shown File too large', "capture $theme-large",
        'key ctrl-w', 'settle', 'key ctrl-w', 'settle', 'absent editor-text'
    ) -Size '1273x869'
}

# Only the visible rows should be drawn, even at the end of a large list.
$many = (New-Item -ItemType Directory "$fixture/Graspace/many").FullName
$types = 'rs','js','ts','toml','md','json','py','png'
for ($i = 0; $i -lt 4096; $i++) {
    [IO.File]::Create(("$many/{0:D4}.{1}" -f $i, $types[$i % $types.Count])).Dispose()
}
Invoke-Window @(
    'wait PS >', 'click mode-editor', 'settle', 'click files-1', 'settle 16',
    'click entry-1-many', 'settle 48', 'shown entry-1-many/0000.rs',
    'scroll entry-1-many/0002.ts -1200', 'settle', 'absent entry-1-many/0000.rs',
    'key end', 'key up', 'settle', 'shown entry-1-many/4095.png', 'capture many'
)
