Invoke-Window -Size small -Steps @(
    'wait PS >', 'click browse', 'settle', 'capture browse',
    'tab-to sort', 'tab-to filter',
    'key enter', 'settle', 'capture filter', 'key escape', 'settle',
    'tab-to archive-1', 'focused archive-1', 'key enter', 'settle', 'settle',
    'click archived', 'settle', 'capture archived'
)
