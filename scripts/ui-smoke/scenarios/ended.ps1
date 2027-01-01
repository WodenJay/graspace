Invoke-Window @(
    'wait PS >', 'hover start-1', 'settle', 'click second-1', 'wait PS >',
    'type 1..60 | % { Write-Host -ForegroundColor Green "Passed test $_" }; exit', 'key enter',
    'wait Session ended', 'wait Passed test 60', 'settle', 'capture ended'
)
Invoke-Window @(
    'wait Passed test 60', 'key ctrl-shift-f', 'type Passed', 'paste  test 12', 'wait Passed test 12', 'key escape',
    'click resume', 'wait PS >', 'settle', 'capture resumed',
    'type exit', 'key enter', 'wait Session ended'
)
Get-ChildItem "$fixture/output" -Filter '*.gz' | ForEach-Object {
    $acl = Get-Acl $_.FullName
    if (!$acl.AreAccessRulesProtected -or $acl.Access.Count -ne 1 -or $acl.Access[0].IdentityReference.Translate([Security.Principal.SecurityIdentifier]).Value -ne 'S-1-3-4') { throw 'Expected an owner-only ACL' }
    [IO.File]::WriteAllText($_.FullName, 'invalid')
}
Invoke-Window @(
    'wait No saved output', 'capture missing', 'key enter', 'wait PS >',
    'key ctrl-tab', 'wait PS >', 'type 6200+31; exit', 'key enter',
    'wait Session ended', 'wait 6231', 'capture shell', 'key enter', 'wait PS >',
    'wait 6231', 'wait-count 2 PS >', 'settle', 'terminal-fits', 'capture continued',
    'type 7300+89', 'key enter', 'wait 7389', 'wait 6231', 'capture command',
    'drag-sidebar 390', 'settle', 'terminal-fits', 'wait 7389', 'wait 6231',
    'key ctrl-tab', 'wait PS >', 'key ctrl-tab', 'wait 7389', 'wait 6231', 'settle', 'terminal-fits', 'capture returned',
    'type exit', 'key enter', 'wait Session ended', 'wait 7389', 'wait 6231', 'capture both',
    'click resume', 'wait-count 4 PS >', 'type 8500+17; exit', 'key enter',
    'wait Session ended', 'wait 8517', 'wait 7389', 'wait 6231', 'capture three',
    'key enter', 'wait-count 5 PS >', 'type 1..60 | % { "Result $_" }; exit', 'key enter',
    'wait Session ended', 'wait Result 60', 'key enter', 'wait PS >', 'wait Result 60', 'capture long',
    'key ctrl-shift-f', 'type 6231', 'wait 6231', 'capture first'
)
