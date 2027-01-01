Add-Type -Name OpenCodeFixture -Namespace Smoke -MemberDefinition @'
[DllImport("winsqlite3.dll", CharSet=CharSet.Unicode, ExactSpelling=true)]
public static extern int sqlite3_open16(string file, out IntPtr db);
[DllImport("winsqlite3.dll")]
public static extern int sqlite3_exec(IntPtr db, [MarshalAs(UnmanagedType.LPUTF8Str)] string sql,
                                     IntPtr callback, IntPtr context, IntPtr error);
[DllImport("winsqlite3.dll")]
public static extern int sqlite3_close(IntPtr db);
'@
function New-OpenCodeHistory([string]$sql) {
    $db = [IntPtr]::Zero
    try {
        if ([Smoke.OpenCodeFixture]::sqlite3_open16("$fixture/opencode.db", [ref]$db)) { throw 'Cannot create history' }
        if ([Smoke.OpenCodeFixture]::sqlite3_exec($db, $sql, 0, 0, 0)) { throw 'Cannot seed history' }
    } finally {
        [void][Smoke.OpenCodeFixture]::sqlite3_close($db)
    }
}
