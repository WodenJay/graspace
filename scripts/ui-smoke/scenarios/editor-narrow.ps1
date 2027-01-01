. "$PSScriptRoot/../editor-fixture.ps1"

$branch = 'refactor/deepen-modules-with-a-very-long-branch-name-for-the-narrowest-sidebar'
Invoke-FixtureGit -C $other branch -m $branch
$file = 'very-long-file-name-that-needs-truncation-in-the-tree-and-tab.rs'
Copy-Item $menus "$other/$file"
Set-Content "$other/.gitignore" 'ignored.txt'
Set-Content "$other/ignored.txt" "first`r`nsecond" -Encoding unicode -NoNewline
Invoke-Window -Size '850x720' -Steps @(
    'settle 36', 'drag-sidebar 50', 'sidebar-width 208', 'click mode-editor', 'settle',
    'click files-1', 'settle 24', 'click tree-1', 'settle', 'key down', 'key down', 'key enter', 'settle 24',
    'key ctrl-shift-p', 'type very-long-file', 'settle 24', 'key enter', 'settle 36', "shown tab-$file",
    "shown branch-$branch", 'hover brand', 'settle', 'capture narrow', 'click tree-1', 'settle', 'capture narrow-menu',
    'key escape', 'settle', 'shown entry-1-.gitignore', 'click entry-1-ignored.txt', 'settle 24',
    'shown tab-ignored.txt', 'click editor-text', 'key ctrl-f', 'type second', 'settle', 'capture find',
    'key escape', 'settle', 'absent dirty-ignored.txt', 'click editor-text', 'key ctrl-end', 'type !',
    'key ctrl-s', 'settle 36', 'absent dirty-ignored.txt'
)
$utf16 = [Text.Encoding]::Unicode
$expected = $utf16.GetPreamble() + $utf16.GetBytes("first`r`nsecond!")
if (Compare-Object $expected ([IO.File]::ReadAllBytes("$other/ignored.txt")) -SyncWindow 0) {
    throw 'Saving must preserve the BOM, UTF-16 encoding and CRLF'
}
