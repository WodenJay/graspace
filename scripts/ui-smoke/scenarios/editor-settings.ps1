Set-Content "$fixture/Graspace/menus.rs" @( ('// ' + ('long line ' * 25)), '// second', '// third')
Set-Content "$fixture/Graspace/keys.rs" '// keys'
Invoke-Window @(
    'wait PS >', 'click mode-editor', 'settle', 'click files-1', 'settle 36',
    'double-click entry-1-menus.rs', 'settle 24', 'click editor-text', 'key ctrl-home', 'type // mine',
    'click settings', 'click appearance', 'click theme-dark', 'click editor', 'settle', 'capture dark',
    'click editor-font', 'key down', 'key down', 'key enter', 'settle', 'click editor-larger', 'settle', 'click wrap-on', 'settle', 'click save-delay',
    'settle', 'capture dark-changed', 'key escape', 'settle 44', 'capture dark-wrapped', 'absent dirty-menus.rs',
    'click editor-text', 'key ctrl-end', 'type // delayed', 'shown dirty-menus.rs', 'settle 44', 'absent dirty-menus.rs',
    'click settings', 'click appearance', 'click theme-light', 'settle', 'click larger', 'settle', 'click editor', 'settle', 'click save-focus', 'settle', 'capture light',
    'key escape', 'settle', 'capture light-wrapped', 'click editor-text', 'key ctrl-a', 'type focused', 'settle 38', 'shown dirty-menus.rs',
    'click entry-1-keys.rs', 'settle 30', 'absent dirty-menus.rs', 'click mode-agent', 'settle',
    "type if ((Get-Content menus.rs) -eq 'focused') { 'saved'+42 }", 'key enter', 'wait saved42',
    'click settings', 'click editor', 'click save-off', 'settle', 'key escape', 'click mode-editor', 'settle',
    'click tab-menus.rs', 'click editor-text', 'key ctrl-a', 'type local', 'click mode-agent', 'settle',
    "type Set-Content menus.rs external; 'agent'+42", 'key enter', 'wait agent42',
    'click mode-editor', 'settle 48', 'shown conflict-menus.rs', 'click settings', 'click editor', 'click save-delay', 'settle', 'key escape',
    'settle 44', 'shown conflict-menus.rs', 'absent save-confirm', 'click mode-agent', 'settle',
    "type if ((Get-Content menus.rs) -eq 'external') { 'safe'+42 }", 'key enter', 'wait safe42'
) -Size '1273x869'
