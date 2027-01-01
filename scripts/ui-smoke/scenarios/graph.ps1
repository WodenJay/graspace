$repo = (New-Item -ItemType Directory "$fixture/Graspace/Notes").FullName
function Commit($path, $subject) {
    git -C $path -c user.email=test@example.org -c user.name=Test -c commit.gpgsign=false commit --quiet --allow-empty -m $subject
    if ($LASTEXITCODE) { throw 'Failed to create graph fixture' }
}
git -C $repo init -q -b main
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
Commit "$fixture/frames" 'fix(gui): reserve focus rings for keyboard use'
git -C $repo worktree add -q -b feat/overview-worktrees "$fixture/feature"
git -C $repo worktree add -q -b issue-76 "$fixture/issue"
Commit "$fixture/issue" 'fix(daemon): qualify Unix shell file lookup'
Commit $repo 'docs(glossary): give the Playground an Overview'
foreach ($folder in 'frames','feature','issue') {
    Set-Content "$fixture/$folder/Notes.md" "Updated notes"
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
        "capture $mode-graph"
        'tab-to graph-row-0'
        'key down'
        'settle'
        'focused graph-row-1'
        'click graph-row-3'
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
)
