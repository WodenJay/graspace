$null = New-Item -ItemType File "$fixture/opencode.exe"
. "$PSScriptRoot/../opencode-history.ps1"
$time = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
$cwd = "$fixture/Graspace".Replace("'", "''")
New-OpenCodeHistory @"
PRAGMA journal_mode=WAL;
CREATE TABLE session_v2(id, directory, title, parent_id, time_created, time_updated, fork_session_id);
INSERT INTO session_v2 VALUES ('ses_trace', '$cwd', 'Trace requests', NULL, $time, $time, NULL);
CREATE TABLE session_message(id, session_id, type, time_created, data);
INSERT INTO session_message VALUES ('msg_1', 'ses_trace', 'assistant', $time,
'{"model":{"id":"test-model"},"tokens":{"input":14321},"cost":0.75}');
"@
Invoke-Window @(
    'wait PS >', 'hover start-1', 'settle', 'capture choices',
    'click second-1', 'wait PS >', 'wait-agent OpenCode',
    'settle', 'capture rows',
    'type "ready"+42; $k=[console]::ReadKey($true); "$($k.Modifiers):$($k.Key)"',
    'key enter', 'wait ready42', 'paste-image', 'wait Control:V',
    'click quick-search', 'settle', 'capture quick', 'key escape', 'settle 15',
    'click workspace-1', 'settle 40', 'capture past', 'hover past-3-ses_trace',
    'click settings', 'click usage', 'settle 80', 'click OpenCode', 'settle', 'capture usage'
)
