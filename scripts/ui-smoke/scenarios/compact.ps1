Invoke-Window -Size small -Steps @(
    'wait PS >', 'click browse', 'settle', 'capture browse',
    'key tab', 'focused sort', 'key tab', 'focused filter',
    'key enter', 'settle', 'capture filter', 'key escape', 'settle',
    'key tab', 'key tab', 'focused archive-1', 'key enter', 'settle', 'settle',
    'click archived', 'settle', 'capture archived'
)
