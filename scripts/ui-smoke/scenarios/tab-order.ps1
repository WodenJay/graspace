# Other scenarios use tab-to, which accepts any order. This one checks the order
# itself: name each new control here, on its own line.
# A second agent adds the menu of session types.
$null = New-Item -ItemType File "$fixture/claude.exe"
function Tab($Controls) {
    foreach ($id in $Controls) { 'key tab'; 'settle 2'; "focused $id" }
}
Invoke-Window @(
    'wait PS >'
    'key ctrl-shift-f6'
    Tab @(
        'toggle-sidebar'
        'title-workspace'
        'mode-agent'
        'mode-editor'
        'browse'
        'add-workspace'
        'workspace-arrow-0'
        'workspace-0'
        'kinds-0'
        'second-0'
        'start-0'
        'workspace-arrow-1'
        'workspace-1'
        'kinds-1'
        'second-1'
        'start-1'
    )
    # The session row has no id to check.
    'key tab'
    Tab @(
        'pin-1'
        'more-1'
        'settings'
    )
    'click workspace-1'
    'settle'
    'tab-to overview-start'
    Tab @(
        'overview-second'
        'overview-kinds'
        'overview-more'
    )
    'click browse'
    'settle'
    Tab @(
        'sort'
        'filter'
    )
    # The result row has no id to check.
    'key tab'
    Tab @(
        'archive-1'
    )
    'click settings'
    'settle'
    Tab @(
        'general'
        'appearance'
        'editor'
        'usage'
        'updates'
        'default-session'
        'second-session'
        'shell'
        'choose-folder'
        'copy-selection'
        'notify'
        'sounds'
        'quit-all'
    )
    # Back to app
    'key tab'
    Tab @(
        'general'
        'appearance'
    )
    'key enter'
    'settle'
    Tab @(
        'editor'
        'usage'
        'updates'
        'theme-system'
        'theme-light'
        'theme-dark'
        'dark-palette'
        'light-palette'
        'font'
        'smaller'
        'larger'
    )
    'click editor'
    'settle'
    Tab @(
        'usage'
        'updates'
        'editor-font'
        'editor-smaller'
        'editor-larger'
        'wrap-off'
        'wrap-on'
        'save-off'
        'save-focus'
        'save-delay'
    )
    'click updates'
    'settle'
    Tab @(
        'check-updates'
        'automatic-updates'
        'release-notes'
    )
)
