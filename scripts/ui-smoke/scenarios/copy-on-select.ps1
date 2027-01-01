Invoke-Window @(
    'wait PS >', 'type [Console]::WriteLine("`e[2J`e[Halpha beta " + (1200+34) + "`r`nhttps://example.org")', 'key enter',
    'wait alpha beta 1234', 'settle', 'clipboard original',
    'press-cell 0 0', 'drag-cell 2 0', 'settle', 'selected 2 0', 'expect-clipboard original',
    'drag-cell 4 0', 'release', 'settle', 'expect-clipboard alpha', 'selected 4 0',

    'press-cell 7 0:double', 'settle', 'expect-clipboard alpha', 'release', 'settle',
    'expect-clipboard beta', 'selected 6 0',
    'press-cell 7 0:triple', 'release', 'settle', 'expect-clipboard alpha beta 1234', 'selected 0 0',
    'press-cell 0 0', 'drag-cell 4 0', 'release outside', 'settle', 'expect-clipboard alpha',
    'clipboard unchanged', 'press-cell 1 0:right', 'release', 'press-cell 1 0:middle', 'release',
    'press-cell 2 1:ctrl', 'release', 'settle', 'expect-clipboard unchanged',
    'press-cell 1 0', 'release', 'press-cell 22 0', 'drag-cell 27 0', 'release', 'settle', 'expect-clipboard unchanged',
    'key ctrl-shift-f', 'type beta', 'settle', 'expect-clipboard unchanged', 'key escape', 'settle',
    'press-cell 1 0', 'select-all', 'release', 'settle', 'selected 4 0', 'expect-clipboard unchanged',

    'click settings', 'key shift-tab', 'focused quit-all', 'key shift-tab', 'key shift-tab', 'key shift-tab',
    'key space', 'settle', 'capture disabled', 'key escape', 'settle',
    'press-cell 6 0', 'drag-cell 9 0', 'release', 'settle', 'selected 9 0', 'expect-clipboard unchanged',
    'key ctrl-c', 'settle', 'expect-clipboard beta',
    'click settings', 'click copy-on-select', 'settle', 'key escape', 'settle',

    'type [Console]::WriteLine("`e[2J`e[H`e[?1002h`e[?1006htracked " + (2300+45)); Start-Sleep 30', 'key enter',
    'wait tracked 2345', 'settle', 'press-cell 0 0', 'drag-cell 6 0', 'release', 'settle', 'expect-clipboard beta',
    'press-cell 0 0:shift', 'drag-cell 6 0', 'release', 'settle', 'expect-clipboard tracked', 'selected 6 0',

    'hover start-1', 'settle', 'click second-1', 'wait PS >',
    'type [Console]::WriteLine("`e[2J`e[Hfinished " + (3400+56)); exit', 'key enter',
    'wait Session ended', 'wait finished 3456', 'settle',
    'press-cell 1 0:double', 'release', 'settle', 'expect-clipboard finished'
)
