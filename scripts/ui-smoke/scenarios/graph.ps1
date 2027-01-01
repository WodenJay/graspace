$repo = (New-Item -ItemType Directory "$fixture/Graspace/Notes").FullName
function Commit($path, $subject) {
    git -C $path -c user.email=test@example.org -c user.name=Test -c commit.gpgsign=false commit --quiet --allow-empty -m $subject
    if ($LASTEXITCODE) { throw 'Failed to create graph fixture' }
}
git -C $repo init -q -b main
1..20 | ForEach-Object { Commit $repo "docs: update release notes for build $_" }
Commit $repo 'Keep the keyboard focus on the active row'
git -C $repo tag v0.3.0
git -C $repo switch -q -c review
Commit $repo 'fix: restore the page on startup'
Commit $repo 'test: cover keyboard shortcuts'
git -C $repo switch -q main
Commit $repo 'refactor: separate page data from rendering'
git -C $repo -c user.email=test@example.org -c user.name=Test -c commit.gpgsign=false merge --quiet --no-ff review -m 'Merge review'
Commit $repo 'ci: run the GUI window tests'
git -C $repo worktree add -q -b fix/session-exit-resume "$fixture/resume"
Commit $repo 'fix(daemon): keep pi resumable on slow exit'
git -C $repo worktree add -q -b fix/frames73 "$fixture/frames"
Set-Content "$fixture/frames/Notes.md" "Initial notes"
New-Item -ItemType Directory "$fixture/frames/src" | Out-Null
foreach ($file in 'view','commands','keyboard','sidebar','navigation') {
    Set-Content "$fixture/frames/src/$file.rs" "fn $file() {}"
}
git -C "$fixture/frames" add .
$oldDate = $env:GIT_COMMITTER_DATE
try {
    $env:GIT_COMMITTER_DATE = '2030-01-01T00:00:00Z'
    Commit "$fixture/frames" 'fix(gui): reserve focus rings for keyboard use'
} finally {
    $env:GIT_COMMITTER_DATE = $oldDate
}
git -C $repo worktree add -q -b feat/overview-worktrees "$fixture/feature"
git -C $repo worktree add -q -b issue-76 "$fixture/issue"
Commit "$fixture/issue" 'fix(daemon): qualify Unix shell file lookup'
Commit $repo 'docs(glossary): give the Playground an Overview'
foreach ($folder in 'frames','feature','issue') {
    Set-Content "$fixture/$folder/Notes.md" "Updated notes"
    git -C "$fixture/$folder" add .
    Set-Content "$fixture/$folder/Notes.md" "Revised notes"
    New-Item -ItemType Directory "$fixture/$folder/src" -Force | Out-Null
    if ($folder -ne 'issue') { Set-Content "$fixture/$folder/src/actions.rs" "fn actions() {}" }
    if ($folder -ne 'feature') { Set-Content "$fixture/$folder/src/commands.rs" "fn commands() {}" }
    if ($folder -ne 'frames') {
        Set-Content "$fixture/$folder/src/view.rs" "fn render() {}"
        foreach ($file in 'graph','worktrees','history','settings','sidebar','colors','list','content','layout','tabs','actions','window','session','workspaces','keyboard','header','resize','footer','details','drag','rows','layout_tests','background','focus','status','tokens','usage','commands','shortcuts','startup') {
            Set-Content "$fixture/$folder/src/$folder-$file.rs" "fn $file() {}"
        }
    }
    Set-Content "$fixture/$folder/src/overview.rs" "fn overview() {}"
}
Invoke-Window -Size large -Steps @(
    'wait PS >'
    'click add-workspace'
    'settle 55'
    'reduce-motion'
    foreach ($mode in 'dark','light') {
        'click settings'
        'click appearance'
        "click theme-$mode"
        'settle'
        'key escape'
        'settle 40'
        'click overview-sessions'
        'remember-header'
        "capture $mode-sessions"
        'tab-to overview-worktrees'
        'key enter'
        'settle'
        'same-header'
        'hover sidebar-edge'
        'settle'
        'above graph-row-0 graph-row-1'
        'settle 50'
        'above graph-file-0 graph-file-1'
        "capture $mode-graph"
        'tab-to graph-row-0'
        'key down'
        'settle'
        'focused graph-row-1'
        'settle 50'
        'tab-to graph-file-0'
        'key enter'
        'focused graph-file-0'
        'click graph-row-3'
        'settle 70'
        'above overview-worktrees graph-file-0'
        'settle'
        "capture $mode-selected"
    }
)
Invoke-Window -Size narrow -Steps @(
    'settle 50'
    'click workspace-2'
    'settle 50'
    'click overview-worktrees'
    'settle'
    'above graph-row-0 graph-row-1'
    'capture narrow'
    foreach ($mode in 'light','dark') {
        'tab-to graph-row-0'
        'key down'
        'settle'
        'key enter'
        'settle 50'
        'above graph-back graph-file-0'
        'tab-to graph-file-0'
        'settle'
        "capture $mode-details"
        'shift-tab-to graph-back'
        'key enter'
        'settle'
        'focused graph-row-1'
        'key end'
        'settle'
        "capture $mode-end"
        'focused graph-row-32'
        'key enter'
        'settle'
        'focused graph-back'
        'key enter'
        'settle'
        "capture $mode-return"
        'focused graph-row-32'
        'click settings'
        'click appearance'
        'click theme-dark'
        'settle'
        'key escape'
        'settle 40'
        'click overview-sessions'
        'click overview-worktrees'
        'settle'
    }
)
