$null = New-Item -ItemType File "$fixture/opencode.exe"
Add-Type -Name OpenCodeFixture -Namespace Smoke -MemberDefinition @'
[DllImport("winsqlite3.dll", CharSet=CharSet.Unicode, ExactSpelling=true)]
public static extern int sqlite3_open16(string file, out IntPtr db);
[DllImport("winsqlite3.dll")]
public static extern int sqlite3_exec(IntPtr db, [MarshalAs(UnmanagedType.LPUTF8Str)] string sql,
                                     IntPtr callback, IntPtr context, IntPtr error);
[DllImport("winsqlite3.dll")]
public static extern int sqlite3_close(IntPtr db);
'@
$db = [IntPtr]::Zero
try {
    if ([Smoke.OpenCodeFixture]::sqlite3_open16("$fixture/opencode.db", [ref]$db)) { throw 'Cannot create history' }
    $time = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
    $cwd = "$fixture/Graspace".Replace("'", "''")
    $sql = @"
PRAGMA journal_mode=WAL;
CREATE TABLE session_v2(id, directory, title, parent_id, time_created, time_updated, fork_session_id);
INSERT INTO session_v2 VALUES ('ses_trace', '$cwd', 'Trace requests', NULL, $time, $time, NULL);
CREATE TABLE session_message(id, session_id, type, time_created, data);
INSERT INTO session_message VALUES ('msg_1', 'ses_trace', 'assistant', $time,
    '{"model":{"id":"test-model"},"tokens":{"input":14321},"cost":0.75}');
"@
    if ([Smoke.OpenCodeFixture]::sqlite3_exec($db, $sql, 0, 0, 0)) { throw 'Cannot seed history' }
} finally {
    [void][Smoke.OpenCodeFixture]::sqlite3_close($db)
}
Invoke-Window @(
    'wait PS >', 'click kinds-1', 'settle', 'capture choices',
    'key end', 'key up', 'key enter', 'wait PS >', 'wait-agent OpenCode',
    'settle', 'capture rows',
    'type "ready"+42; $k=[console]::ReadKey($true); "$($k.Modifiers):$($k.Key)"',
    'key enter', 'wait ready42', 'paste-image', 'wait Control:V',
    'click quick-search', 'settle', 'capture quick', 'key escape', 'settle 15',
    'click workspace-1', 'settle 40', 'capture past', 'hover past-3-ses_trace',
    'click settings', 'click usage', 'settle 80', 'click OpenCode', 'settle', 'capture usage'
)
