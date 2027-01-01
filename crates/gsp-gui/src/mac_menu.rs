use gpui_kit::{
    base::input::{Copy, Cut, Paste, SelectAll},
    *,
};

actions!(graspace, [CloseWindow, Minimize, Hide, Quit]);

pub fn bindings() -> [KeyBinding; 7] {
    [
        KeyBinding::new("cmd-w", CloseWindow, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-c", Copy, Some("Terminal")),
        KeyBinding::new("cmd-v", Paste, Some("Terminal")),
        KeyBinding::new("cmd-a", SelectAll, Some("Terminal")),
    ]
}

pub fn init(cx: &mut App) {
    // Only exit the single-window client. Quit All also stops the daemon.
    cx.on_action(|_: &CloseWindow, cx| cx.quit());
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &Minimize, cx| {
        if let Some(window) = cx.active_window() {
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, _| window.minimize_window());
            });
        }
    });
    cx.set_menus(menus());
}

pub fn menus() -> [Menu; 3] {
    [
        Menu::new("Graspace").items([
            MenuItem::action("Hide Graspace", Hide),
            MenuItem::separator(),
            MenuItem::action("Quit Graspace", Quit),
        ]),
        Menu::new("Edit").items([
            MenuItem::os_action("Cut", Cut, OsAction::Cut),
            MenuItem::os_action("Copy", Copy, OsAction::Copy),
            MenuItem::os_action("Paste", Paste, OsAction::Paste),
            MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
        ]),
        Menu::new("Window").items([
            MenuItem::action("Minimize", Minimize),
            MenuItem::action("Close Window", CloseWindow),
        ]),
    ]
}
