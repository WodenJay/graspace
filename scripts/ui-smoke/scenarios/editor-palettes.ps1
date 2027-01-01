. "$PSScriptRoot/../editor-fixture.ps1"
$palettes = [ordered]@{
    dark = 'code-dark','one-dark','dracula','tokyo-night','catppuccin','gruvbox','nord','github-dark'
    light = 'code-light','github-light'
}
foreach ($mode in $palettes.Keys) {
    for ($first = 0; $first -lt $palettes[$mode].Count; $first += 4) {
        Invoke-Window -Size $size -Steps @(
            'settle 36', 'click workspace-1', 'settle 24', 'click overview-worktrees', 'settle 36',
            'click graph-file-0', 'settle 24', 'shown diff-open', 'click mode-editor', 'settle'
            $open
            $index = $first
            foreach ($name in ($palettes[$mode] | Select-Object -Skip $first -First 4)) {
                'click settings'; 'click appearance'; "click theme-$mode"; "click $mode-palette"; 'key home'
                @('key down') * (++$index)
                'key enter'; 'settle'; 'key escape'; 'hover brand'; 'settle'; 'shown editor-text'; "capture $name-code"
                'key ctrl-shift-e'; 'settle'; 'shown diff-open'; "capture $name-diff"; 'key ctrl-shift-e'; 'settle'
            }
            $close
        )
    }
}
