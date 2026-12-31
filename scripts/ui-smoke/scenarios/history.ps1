$null = New-Item -ItemType File "$fixture/empty"
$root = "$fixture/pi/sessions"
$null = New-Item -ItemType Directory $root -Force
$now = [DateTime]::UtcNow
$i = 0
foreach ($name in 'graspace','api-gateway','home-lab','blog-drafts','notes-site','invoice-parser','zig-raytracer') {
    $cwd = (New-Item -ItemType Directory "$fixture/code/$name").FullName
    foreach ($day in 0..(42 - 5 * $i)) {
        $time = $now.AddDays(-($i + [Math]::Floor($day * (0.53 + $i * 0.39)))).AddMinutes(-3)
        $row = @{ type = 'session'; id = "$name-$day"; cwd = $cwd; timestamp = $time.ToString('o') }
        $row | ConvertTo-Json -Compress | Set-Content "$root/$name-$day.jsonl"
    }
    $i++
}
Invoke-Window @(
    'settle', 'hover open-folder', 'capture folders', 'expect-workspace',
    'type a', 'key down', 'key down', 'key up', 'capture filtered',
    'key enter', 'settle', 'expect-workspace api-gateway', 'capture chosen'
)
