$null = New-Item -ItemType File "$fixture/empty", "$fixture/claude.exe"
$root = New-Item -ItemType Directory "$fixture/pi/sessions" -Force
$project = New-Item -ItemType Directory "$fixture/claude/projects/opaque" -Force
$cwd = (New-Item -ItemType Directory "$fixture/code/Graspace" -Force).FullName
$time = [DateTime]::UtcNow.AddHours(-1).ToString('o')
function Session($id, $title, $task, $progress, $tool) {
    $parts = @(@{type='text'; text=$progress})
    if ($tool) { $parts += $tool }
    @(
        @{type='session'; id=$id; cwd=$cwd; timestamp=$time}
        @{type='message'; timestamp=$time; message=@{role='user'; content=$task}}
        @{type='session_info'; timestamp=$time; name=$title}
        @{type='message'; timestamp=$time; message=@{role='assistant'; content=$parts}}
    ) | ForEach-Object { ConvertTo-Json $_ -Depth 8 -Compress } | Set-Content "$root/test_$id.jsonl"
}
Session 'focus' 'Focus rings on click' '点击按钮后也会出现焦点框，只有用键盘时才应该显示' '焦点框现在只在键盘操作时出现，窗口测试已通过。CI 里的窗口测试还没有提交，要一起放进这个分支吗？'
Session 'updates' 'Keep user data across updates' '升级后不能丢用户数据，从 v0.3.0 开始每种格式都要能迁移' 'history-v6 和 settings 的迁移写完了，正在补从 v0.3.0 升级的回归测试。' @{type='toolCall'; id='1'; name='bash'; arguments=@{command='cargo test --test preservation'}}
Session 'usage' 'Codex usage pricing' '核对 Codex 的缓存计价' '缓存读取的单价没有问题，差异来自重复计算的 rollout。'
$id = '11fe322d-455f-4c60-9aba-864ae3831372'
@(
    @{type='user'; message=@{content='If the daemon cannot read its data, show why at startup instead of an empty window'}}
    @{type='custom-title'; customTitle='Startup failure message'}
    @{type='assistant'; message=@{content=@(
        @{type='text'; text='The daemon already returns the cause. I am moving the startup check ahead of the first window.'}
        @{type='tool_use'; id='2'; name='Edit'; input=@{file_path='crates/gsp-gui/src/startup.rs'}}
    )}}
) | ForEach-Object { $_.sessionId=$id; $_.timestamp=$time; $_.cwd=$cwd; ConvertTo-Json $_ -Depth 8 -Compress } | Set-Content "$project/$id.jsonl"

function Resume-Session($key, $app, $state) {
    "click past-$key"
    'wait PS >'
    if ($state) {
        'type ' + ('[Console]::Write("`e]7501;state={0}:app={1}`a")' -f $state, $app)
        'key enter'
    }
    'click workspace-1'
    'settle 30'
}
Invoke-Window -Size large -Steps @(
    'settle 40'
    'key enter'
    'settle 30'
    Resume-Session '0-usage' pi
    Resume-Session '0-focus' pi blocked
    Resume-Session "1-$id" claude working
    Resume-Session '0-updates' pi working
    'reduce-motion'
    foreach ($mode in 'dark','light') {
        'click settings'
        'click appearance'
        "click theme-$mode"
        'settle'
        'key escape'
        'settle'
        'hover sidebar-edge'
        'settle'
        "capture $mode"
    }
)
