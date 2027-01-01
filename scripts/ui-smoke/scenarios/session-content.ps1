$null = New-Item -ItemType File "$fixture/empty", "$fixture/claude.exe", "$fixture/codex.exe", "$fixture/opencode.exe"
$root = New-Item -ItemType Directory "$fixture/pi/sessions" -Force
$project = New-Item -ItemType Directory "$fixture/claude/projects/opaque" -Force
$cwd = (New-Item -ItemType Directory "$fixture/code/Graspace" -Force).FullName
Invoke-FixtureGit -C $cwd init -q -b main
Invoke-FixtureGit -C $cwd commit -q --allow-empty -m 'ci: run the GUI window tests'
$issue = "$fixture/issue"
Invoke-FixtureGit -C $cwd worktree add -q -b issue-76 $issue
Invoke-FixtureGit -C $cwd worktree add -q -b fix/frames73 "$fixture/frames"
Invoke-FixtureGit -C $cwd worktree add -q -b feat/overview-worktrees "$fixture/feature"
Set-Content "$issue/CHANGELOG.md" 'Update notes'
Invoke-FixtureGit -C $issue add .
Set-Content "$issue/CHANGELOG.md" 'Revised notes'
Set-Content "$issue/settings.rs" 'fn settings() {}'
$time = [DateTime]::UtcNow.AddHours(-1).ToString('o')
function Session($id, $title, $task, $progress, $tool) {
    if ($id -eq 'updates') { $time = [DateTime]::UtcNow.AddMinutes(-45).ToString('o') }
    $parts = @(@{type='text'; text=$progress})
    if ($id -eq 'focus') {
        $parts += @{type='toolCall'; id='0'; name='edit'; arguments=@{path="$fixture/frames/view.rs"}}
    }
    if ($tool) { $parts += $tool }
    @(
        @{type='session'; id=$id; cwd=$cwd; timestamp=$time}
        @{type='message'; timestamp=$time; message=@{role='user'; content=$task}}
        @{type='session_info'; timestamp=$time; name=$title}
        @{type='message'; timestamp=$time; message=@{role='assistant'; content=$parts}}
    ) | ForEach-Object { ConvertTo-Json $_ -Depth 8 -Compress } | Set-Content "$root/test_$id.jsonl"
}
Session 'focus' 'Focus rings on click' '点击按钮后也会出现焦点框，只有用键盘时才应该显示' '焦点框现在只在键盘操作时出现，窗口测试已通过。CI 里的窗口测试还没有提交，要一起放进这个分支吗？'
Session 'updates' 'Keep user data across updates' '升级后不能丢用户数据，从 v0.3.0 开始每种格式都要能迁移' 'history-v6 和 settings 的迁移写完了，正在补从 v0.3.0 升级的回归测试。' @{type='toolCall'; id='1'; name='bash'; arguments=@{command='cargo test --test preservation'; workdir=$issue}}

. "$PSScriptRoot/../opencode-history.ps1"
$ms = [DateTimeOffset]::UtcNow.AddHours(-1).ToUnixTimeMilliseconds()
New-OpenCodeHistory @"
CREATE TABLE session_v2(id, directory, title, parent_id, time_created, time_updated);
INSERT INTO session_v2 VALUES ('ses_usage', '$($cwd.Replace("'", "''"))', 'Codex usage pricing', NULL, $ms, $ms);
CREATE TABLE session_message(id, session_id, seq, type, time_created, data);
INSERT INTO session_message VALUES
    ('msg_1', 'ses_usage', 1, 'user', $ms, '{"text":"核对 Codex 的缓存计价"}'),
    ('msg_2', 'ses_usage', 2, 'assistant', $ms, '{"content":[{"type":"text","text":"缓存读取的单价没有问题，差异来自重复计算的 rollout。"},{"type":"tool","name":"shell","id":"call_8","state":{"status":"running","input":{"command":"cargo test pricing"}}}]}');
"@

$thread = '01a2cfa8-21ff-76f0-b8a5-18b2aafaab5b'
$rollouts = New-Item -ItemType Directory "$fixture/codex/sessions/2026/05/02" -Force
@(
    @{type='session_meta'; payload=@{id=$thread; cwd=$cwd; source='cli'}}
    @{type='event_msg'; payload=@{type='user_message'; message='把页面选择收到一个地方，切换页面时不要闪'}}
    @{type='event_msg'; payload=@{type='agent_message'; message='页面选择已经合并到一处，还剩 Past conversations 的预加载。'}}
    @{type='response_item'; payload=@{type='custom_tool_call'; name='apply_patch'; input="*** Update File: $fixture/feature/page.rs"; call_id='patch'}}
    @{type='response_item'; payload=@{type='function_call'; name='read'; arguments='{"path":"crates/gsp-gui/src/sidebar/past.rs"}'; call_id='call_1'}}
) | ForEach-Object { $_.timestamp=$time; ConvertTo-Json $_ -Depth 6 -Compress } | Set-Content "$rollouts/rollout-2026-05-02T10-00-00-$thread.jsonl"
@{id=$thread; thread_name='Overview page choice'; updated_at=$time} | ConvertTo-Json -Compress | Set-Content "$fixture/codex/session_index.jsonl"

$id = '11fe322d-455f-4c60-9aba-864ae3831372'
@(
    @{type='user'; message=@{content='If the daemon cannot read its data, show why at startup instead of an empty window'}}
    @{type='custom-title'; customTitle='Startup failure message'}
    @{type='assistant'; message=@{content=@(
        @{type='text'; text='The daemon already returns the cause. I am moving the startup check ahead of the first window.'}
        @{type='tool_use'; id='2'; name='Edit'; input=@{file_path='crates/gsp-gui/src/startup.rs'}}
    )}}
) | ForEach-Object { $_.sessionId=$id; $_.timestamp=$time; $_.cwd=if ($_.type -eq 'assistant') { $issue } else { $cwd }; ConvertTo-Json $_ -Depth 8 -Compress } | Set-Content "$project/$id.jsonl"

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
    Resume-Session '3-ses_usage' opencode
    Resume-Session "2-$thread" codex working
    Resume-Session '0-focus' pi blocked
    Resume-Session "1-$id" claude working
    Resume-Session '0-updates' pi working
    'reduce-motion'
    foreach ($suffix in '', '-opencode') {
        if ($suffix) {
            'click overview-session-1'
            'wait PS >'
            'type [Console]::Write("`e]7501;state=working:app=opencode`a")'
            'key enter'
            'click workspace-1'
            'settle 30'
            'click overview-session-2'
            'wait PS >'
            'type [Console]::Write("`e]7501;state=blocked:app=codex`a")'
            'key enter'
            'click workspace-1'
            'settle 30'
        }
        foreach ($mode in 'dark','light') {
            'click settings'
            'click appearance'
            "click theme-$mode"
            'settle'
            'key escape'
            'settle'
            'hover sidebar-edge'
            'settle'
            if (!$suffix) {
                'above session-branch-3-fix/frames73 session-branch-5-issue-76'
                'above session-branch-4-issue-76 session-branch-1-main'
            }
            "capture $mode$suffix"
            if (!$suffix) {
                'click overview-worktrees'
                'settle 70'
                'above graph-session-5 graph-session-1'
                'above graph-session-4 graph-session-2'
                'above overview-session-5 graph-file-0'
                'above overview-session-4 graph-file-0'
                "capture $mode-worktrees"
                'click overview-session-5'
                'wait PS >'
                'click workspace-1'
                'settle 30'
                'click overview-sessions'
                'settle'
            }
        }
    }
)
