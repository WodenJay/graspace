# Stand in for the npm entry point, without a real package or profile.
$cli = New-Item -ItemType Directory "$fixture/pi-coding-agent/dist" -Force
'console.log("ready"); process.stdin.once("data", () => process.exit(0))' | Set-Content "$cli/cli.js"
$codex = New-Item -ItemType Directory "$fixture/codex/bin" -Force
Copy-Item "$cli/cli.js" "$codex/codex.js"
Copy-Item (Get-Command node.exe).Source "$fixture/node.exe"
$null = New-Item -ItemType File "$fixture/claude.exe"
$project = New-Item -ItemType Directory "$fixture/claude/projects/opaque" -Force
$id = '11fe322d-455f-4c60-9aba-864ae3831372'
@{ type = 'user'; sessionId = $id; cwd = (Get-Item "$fixture/Graspace").FullName
   timestamp = [DateTime]::UtcNow.ToString('o'); message = @{ content = 'Review gateway timeouts' }
} | ConvertTo-Json -Compress | Set-Content "$project/$id.jsonl"
Invoke-Window @(
    'wait PS >', 'terminal', 'settle', 'capture before',
    'type $original=$PID; node.exe "$env:GSP_DATA_DIR/pi-coding-agent/dist/cli.js"', 'key enter',
    'wait ready', 'wait-agent pi', 'settle', 'capture typed',
    'type exit', 'key enter', 'wait-count 2 PS >', 'settle 45', 'terminal',
    'type if ($PID -eq $original) { 3100+27 }', 'key enter', 'wait 3127', 'capture returned',
    'type node.exe "$env:GSP_DATA_DIR/codex/bin/codex.js" --version', 'key enter',
    'wait-count 2 ready', 'settle 60', 'terminal', 'type exit', 'key enter', 'wait-count 4 PS >',
    'type node.exe "$env:GSP_DATA_DIR/codex/bin/codex.js"', 'key enter',
    'wait-agent Codex', 'settle', 'capture unknown',
    'type exit', 'key enter', 'wait Session ended', 'wait 3127', 'settle', 'capture picker',
    'click kinds-1', 'key home', 'key enter', 'wait PS >', 'wait-agent pi', 'settle', 'capture open',
    'type 4100+27; exit', 'key enter', 'wait-count 2 PS >', 'wait 4127', 'settle', 'terminal',
    'type 5100+27', 'key enter', 'wait 5127', 'capture unused',
    'click workspace-1', 'settle 40', "click past-1-$id", 'wait PS >', 'wait-agent Claude Code',
    'settle', 'capture resumed', 'type 6100+27; exit', 'key enter',
    'wait Session ended', 'wait 6127', 'settle', 'capture used',
    'click resume', 'wait PS >', 'wait-agent Claude Code'
)
