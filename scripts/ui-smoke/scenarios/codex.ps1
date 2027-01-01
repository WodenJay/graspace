$null = New-Item -ItemType File "$fixture/codex.exe"
$now = [DateTime]::UtcNow
$time = $now.ToString('o')
$id = '01a2cfa8-21ff-76f0-b8a5-18b2aafaab5b'
$cwd = (Get-Item "$fixture/Graspace").FullName
$root = New-Item -ItemType Directory "$fixture/codex/sessions/$($now.ToString('yyyy/MM/dd'))" -Force
@(
    @{type='session_meta'; timestamp=$time; payload=@{id=$id; cwd=$cwd; source='cli'}}
    @{type='event_msg'; timestamp=$time; payload=@{type='user_message'; message='Review gateway timeouts'}}
    @{type='turn_context'; timestamp=$time; payload=@{model='gpt-5.4'}}
    @{type='event_msg'; timestamp=$time; payload=@{type='token_count'; info=@{total_token_usage=@{input_tokens=100000; output_tokens=5000}}}}
) | ForEach-Object { ConvertTo-Json $_ -Depth 6 -Compress } | Set-Content "$root/rollout-$($now.ToString('yyyy-MM-ddTHH-mm-ss'))-$id.jsonl"
Invoke-Window @(
    'wait PS >', 'click kinds-1', 'settle', 'capture choices',
    'key end', 'key up', 'key enter', 'wait PS >', 'wait-agent Codex',
    'settle', 'capture rows',
    'type "ready"+42; $k=[console]::ReadKey($true); "$($k.Modifiers):$($k.Key)"',
    'key enter', 'wait ready42', 'paste-image', 'wait Control:V',
    'click quick-search', 'settle', 'capture quick', 'key escape',
    'settle', 'click workspace-1', 'settle 40', "hover past-2-$id", 'capture past',
    'click settings', 'click usage', 'settle 75', 'click Codex', 'capture usage',
    'key pagedown', 'capture cost'
)
