$steps = @(
    'wait PS >',
    'type 4100+57', 'key enter', 'wait 4157',
    'type 0..15 | % { Write-Host -NoNewline "`e[48;5;$($_)m    `e[0m" }', 'key enter'
)
$themes = [ordered]@{
    dark = 'graspace-dark','code-dark','one-dark','dracula','tokyo-night','catppuccin','gruvbox','nord','github-dark'
    light = 'graspace-light','code-light','github-light'
}
foreach ($mode in $themes.Keys) {
    $index = 0
    foreach ($name in $themes[$mode]) {
        $steps += 'click settings','click appearance',"click theme-$mode","click $mode-palette",'key home'
        $steps += @('key down') * $index
        $steps += 'key enter','settle 6'
        if (!$index) { $steps += "capture appearance-$mode" }
        $steps += 'key escape','settle 3','wait 4157',"capture $name"
        $index++
    }
}
$steps += 'reduce-motion','click settings','click appearance','click theme-system','capture system'
Invoke-Window $steps
