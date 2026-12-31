# The supervisor's pipe closes even if it is killed before its finally runs.
param([string]$Fixture)
if ((Split-Path $Fixture -Parent) -ne [IO.Path]::GetTempPath().TrimEnd('\') -or
    (Split-Path $Fixture -Leaf) -notmatch '^graspace-[0-9a-f-]{36}$') { throw 'Invalid fixture path' }
$null = [Console]::In.ReadToEnd()
for ($i = 0; $i -lt 100; $i++) {
    if (!(Test-Path -LiteralPath $Fixture)) { exit 0 }
    try {
        Remove-Item -LiteralPath $Fixture -Recurse -Force -ErrorAction Stop
        exit 0
    } catch { Start-Sleep -Milliseconds 100 }
}
exit 1
