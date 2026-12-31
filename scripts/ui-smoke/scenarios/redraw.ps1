# More than the initial 256 KiB of attach credit, with only the last redraw visible.
Invoke-Window @(
    'wait PS >'
    'type [Console]::Write(("`r" + ("x" * 80)) * 5000); [Console]::WriteLine("`r`e[2K" + (9200+37))'
    'key enter'
    'wait 9237'
    'type 8100+74'
    'key enter'
    'wait 8174'
    'capture responsive'
)
