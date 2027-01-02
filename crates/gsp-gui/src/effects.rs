//! What reaches the desktop beyond our window. A smoke run must never disturb
//! the user, so every such effect belongs here.
use gpui_kit::{App, ClipboardItem, PathPromptOptions, Window};
use std::{future::Future, path::PathBuf};

#[cfg(all(debug_assertions, feature = "ui-smoke"))]
pub(crate) fn smoke() -> bool {
    std::env::var_os("GSP_SMOKE").is_some()
}
#[cfg(not(all(debug_assertions, feature = "ui-smoke")))]
pub(crate) const fn smoke() -> bool {
    false
}

pub fn read_clipboard(cx: &App) -> Option<ClipboardItem> {
    #[cfg(all(debug_assertions, feature = "ui-smoke"))]
    if smoke() {
        return cx
            .try_global::<crate::smoke::Clipboard>()
            .map(|item| item.0.clone());
    }
    cx.read_from_clipboard()
}

pub fn copy(text: String, cx: &mut App) {
    let item = ClipboardItem::new_string(text);
    #[cfg(all(debug_assertions, feature = "ui-smoke"))]
    if smoke() {
        cx.set_global(crate::smoke::Clipboard(item));
        return;
    }
    cx.write_to_clipboard(item);
}

pub fn reveal(path: &std::path::Path, cx: &mut App) {
    #[cfg(all(debug_assertions, feature = "ui-smoke"))]
    if smoke() {
        cx.set_global(crate::smoke::Revealed(path.to_owned()));
        return;
    }
    cx.reveal_path(path);
}

pub fn open_url(url: &str, cx: &App) {
    if !smoke() {
        cx.open_url(url);
    }
}

pub fn raise(window: &Window, cx: &mut App) {
    #[cfg(all(debug_assertions, feature = "ui-smoke"))]
    if smoke() {
        cx.default_global::<crate::smoke::Raised>().0 += 1;
        return;
    }
    cx.activate(true);
    window.activate_window();
}

/// A smoke run always picks the fixture's folder.
pub fn pick_folder(cx: &App) -> impl Future<Output = Option<PathBuf>> + use<> {
    let fixture = || std::env::current_dir().unwrap().join("Notes");
    pick(true, smoke().then(fixture), cx)
}

/// A smoke run always cancels.
pub fn pick_file(cx: &App) -> impl Future<Output = Option<PathBuf>> + use<> {
    pick(false, None, cx)
}

fn pick(
    directories: bool,
    answer: Option<PathBuf>,
    cx: &App,
) -> impl Future<Output = Option<PathBuf>> + use<> {
    let prompt = (!smoke()).then(|| {
        cx.prompt_for_paths(PathPromptOptions {
            files: !directories,
            directories,
            multiple: false,
            prompt: None,
        })
    });
    async move {
        match prompt {
            Some(paths) => paths.await.ok()?.ok()??.pop(),
            None => answer,
        }
    }
}
