[IO.File]::WriteAllText("$fixture/settings", 'damaged')
Invoke-Window @('error settings', 'error The file was not changed.', 'capture unreadable') small

Invoke-Window @('capture rollback') small -UpgradeReopen

Remove-Item "$fixture/gsp-daemon.exe"
Invoke-Window @('error Could not start', 'capture missing-daemon') small
