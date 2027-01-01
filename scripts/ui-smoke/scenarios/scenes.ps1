# Reopen the same private data at each shipped layout extreme. Never resize a visible window.
function Show-Matrix([scriptblock]$Steps) {
    foreach ($size in 'large','small') {
        Invoke-Window -Size $size -Steps @(
            'settle 16'
            foreach ($mode in 'dark','light') {
                $tag = "$size-$mode"
                'click settings'
                'click appearance'
                "click theme-$mode"
                'settle'
                'key escape'
                'settle'
                & $Steps
            }
        )
    }
}

$null = New-Item -ItemType File "$fixture/empty"
$null = New-Item -ItemType Directory "$fixture/Graspace/Notes"
Show-Matrix { "capture $tag-02" }

$root = New-Item -ItemType Directory "$fixture/pi/sessions" -Force
$now = [DateTime]::UtcNow
$long = 'api-gateway-for-internal-payments-and-monthly-accounting-reports'
foreach ($name in $long,'home-lab','blog-drafts','notes-site','invoice-parser','zig-raytracer') {
    $cwd = (New-Item -ItemType Directory "$fixture/code/$name").FullName
    foreach ($i in 1..40) {
        $time = $now.AddDays(-$i).ToString('o')
        @(
            @{type='session'; id="$name-$i"; cwd=$cwd; timestamp=$time}
            @{type='message'; id="q$i"; timestamp=$time; message=@{role='user'; content="Review retry and timeout policies for downstream service $i when receipts cannot be delivered"}}
            @{type='message'; id="a$i"; timestamp=$time; message=@{role='assistant'; model='test-model'; usage=@{input=1000*$i; output=500}}}
        ) | ForEach-Object { ConvertTo-Json $_ -Depth 6 -Compress } | Set-Content "$root/$name-$i.jsonl"
    }
    $now = $now.AddDays(-1)
}
Show-Matrix { 'settle 65'; 'hover history-0'; "capture $tag-01" }
Invoke-Window @('settle 30','key enter','settle',"expect-workspace $long",'click add-workspace','settle')
Show-Matrix { "capture $tag-06" }
Invoke-Window @('settle','click start-1','wait PS >','click more-1','key r','type Fix duplicate alert on session switch when the active directory changes','key enter','settle','click workspace-1','settle')
Show-Matrix { "capture $tag-05" }

function Report($title, $state, $message) {
    $msg = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($message))
    'key ctrl-shift-n'
    'wait PS >'
    'settle'
    'type ' + ('[Console]::Write("`e]0;π - {0} - Notes`a`e]7501;state={1}:app=pi:msg={2}`a")' -f $title, $state, $msg)
    'key enter'
}
Invoke-Window @(
    'settle'
    'click overview-session-1'
    'wait PS >'
    Report 'Write release notes' 'working' 'Writing docs/release-notes.md'
    Report 'Measure cell width per font and fallback across multiple displays with different scaling' 'blocked' 'There are two ways: measure once when the font changes and cache it, or measure on every layout. I suggest the first. Should I go ahead?'
    Report 'Drag to resize the sidebar' 'done' 'The sidebar remembers its width after restart. All 12 tests pass.'
    'hover start-1'
    'settle'
    'click second-1'
    'wait PS >'
    'settle'
    'click more-5'
    'key r'
    'type Split update probe from installer'
    'key enter'
    'settle'
    'key escape'
    'type 1..60 | % { Write-Host -ForegroundColor Green "Passed test $_" }; exit'
    'key enter'
    'wait Session ended'
    'wait Passed test 60'
    'click workspace-1'
    'settle'
)
Show-Matrix {
    "capture $tag-04"
    'key ctrl-shift-p'
    'type Fix duplicate'
    'key enter'
    'wait PS >'
    'settle'
    "capture $tag-03"
    'click more-1'
    'settle'
    "capture $tag-08"
    'key escape'
    'settle'
    'right-click workspace-1'
    'settle'
    "capture $tag-09"
    'key escape'
    'settle'
    'key ctrl-shift-p'
    'settle'
    "capture $tag-search"
    'key escape'
    'settle'
    'click browse'
    'settle'
    "capture $tag-browse"
    'click archived'
    "capture $tag-archived"
    'click workspace-1'
    'settle'
}
Invoke-Window @('settle','key ctrl-shift-p','type Split update','key enter','wait Passed test 60')
Show-Matrix {
    "capture $tag-07"
    'click settings'
    'settle'
    "capture $tag-general"
    'click appearance'
    'settle'
    "capture $tag-10"
    'click usage'
    'settle 40'
    "capture $tag-11"
    'click updates'
    'settle'
    "capture $tag-updates"
    'key escape'
    'settle'
}
