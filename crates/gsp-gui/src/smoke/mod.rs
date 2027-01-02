use crate::sidebar::Desktop;
use anyhow::{Context as _, Result, bail, ensure};
use gpui_kit::{test::TestWindowExt, *};
use std::{
    io::{self, BufRead},
    path::PathBuf,
    time::{Duration, Instant},
};

mod editor;
pub struct Revealed(pub PathBuf);
impl Global for Revealed {}
pub struct Clipboard(pub ClipboardItem);
impl Global for Clipboard {}
#[derive(Default)]
pub struct Raised(pub usize);
impl Global for Raised {}

// Hidden GPUI windows defer their placement until first show, leaving a zero
// viewport. Size just this hidden HWND without activation or Z-order changes.
#[cfg(windows)]
pub fn initialize_size(window: &mut Window, cx: &mut App) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GCLP_HICON, GetClassLongPtrW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER,
        SWP_NOSENDCHANGING, SWP_NOZORDER, SetWindowPos,
    };
    let RawWindowHandle::Win32(handle) = window.window_handle().unwrap().as_raw() else {
        unreachable!()
    };
    // SAFETY: GPUI owns this live window and its registered class.
    let icon = unsafe { GetClassLongPtrW(handle.hwnd.get() as _, GCLP_HICON) };
    assert_ne!(icon, 0, "missing window/taskbar icon");
    let scale = window.scale_factor();
    let (width, height) = match std::env::var("GSP_SMOKE_SIZE").as_deref() {
        Ok("small") => (600., 400.),
        Ok("large") => (1280., 940.),
        Ok("narrow") => (900., 700.),
        Ok(size) if size.contains('x') => {
            let (width, height) = size.split_once('x').unwrap();
            (width.parse().unwrap(), height.parse().unwrap())
        }
        _ => (1280., 800.),
    };
    let reference = std::env::var_os("GSP_SMOKE_OVERVIEW").is_some();
    let height = if reference {
        height + crate::tokens::space::HEADER
    } else {
        height
    };
    let resize = |width, height| {
        // SAFETY: this window owns the HWND and we are on its GUI thread.
        let ok = unsafe {
            SetWindowPos(
                handle.hwnd.get() as _,
                std::ptr::null_mut(),
                0,
                0,
                width,
                height,
                SWP_NOACTIVATE
                    | SWP_NOMOVE
                    | SWP_NOZORDER
                    | SWP_NOOWNERZORDER
                    | if reference { SWP_NOSENDCHANGING } else { 0 },
            )
        };
        assert_ne!(ok, 0, "hidden window setup failed");
    };
    let width = (width * scale).round() as i32;
    let height = (height * scale).round() as i32;
    resize(width, height);
    window.bounds_changed(cx);
    if reference {
        // Account for the invisible resize frame, which varies with DPI.
        let size = window.viewport_size();
        resize(
            2 * width - (f32::from(size.width) * scale).round() as i32,
            2 * height - (f32::from(size.height) * scale).round() as i32,
        );
        window.bounds_changed(cx);
    }
}

// The supervisor assigns this process to its private job before writing stdin.
pub fn commands() -> Result<Vec<String>> {
    if let Ok(script) = std::env::var("GSP_SMOKE_REOPEN") {
        return Ok(script.lines().map(String::from).collect());
    }
    let commands = io::stdin().lock().lines().collect::<io::Result<Vec<_>>>()?;
    ensure!(!commands.is_empty(), "missing scenario");
    Ok(commands)
}

/// Opens Graspace again while this window runs. Steps are separated by `;`.
fn start_again(steps: &str) -> Result<std::process::Child> {
    let mut command = std::process::Command::new(std::env::current_exe()?);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
    Ok(command
        .env("GSP_SMOKE_REOPEN", steps.replace(';', "\n"))
        .stdin(std::process::Stdio::null())
        .spawn()?)
}

fn text_input(
    op: &str,
    value: &str,
    pane: Entity<crate::pane::Pane>,
    w: &mut Window,
    cx: &mut App,
) -> Result<()> {
    let origin = pane.read(cx).reading.origin.get();
    let mut input =
        crate::pane_input::PaneInput::new(Bounds::new(origin, w.viewport_size()), pane.clone(), cx);
    match op {
        "mark" => {
            input.replace_and_mark_text_in_range(None, value, None, w, cx);
            let pane = pane.read(cx);
            if !pane.focus.is_focused(w) {
                ensure!(
                    input.marked_text_range(w, cx).is_none(),
                    "late preedit after blur"
                );
                return Ok(());
            }
            let (x, y) = pane.frame.input_position.expect("terminal cursor");
            let cursor = origin
                + point(
                    px(x as f32 * pane.metrics.width),
                    px(y as f32 * pane.metrics.height),
                );
            let end = value.encode_utf16().count();
            ensure!(
                input.bounds_for_range(end..end, w, cx).unwrap().origin == cursor,
                "wrong candidate anchor"
            );
            ensure!(
                input.marked_text_range(w, cx) == Some(0..end),
                "missing preedit"
            );
            ensure!(
                input.selected_text_range(false, w, cx).unwrap().range == (end..end),
                "wrong preedit caret"
            );
        }
        "select-mark" => {
            let mut fields = value.splitn(3, ' ');
            let range = fields.next().unwrap().parse()?..fields.next().unwrap().parse()?;
            input.set_selected_text_range(range.clone(), w, cx);
            let selected = input.selected_text_range(false, w, cx).unwrap().range;
            ensure!(
                selected == range,
                "expected {range:?}, selected {selected:?}"
            );
            ensure!(
                input.text_for_range(selected, &mut None, w, cx).as_deref() == fields.next(),
                "wrong selected text"
            );
        }
        "unmarked" => {
            ensure!(
                input.marked_text_range(w, cx).is_none(),
                "stale preedit after {value}"
            );
            ensure!(
                input.selected_text_range(false, w, cx).unwrap().range == (0..0),
                "stale selection"
            );
        }
        "blur" => {
            // Inactive windows don't receive GPUI's on_blur notification.
            ensure!(!pane.read(cx).focus.is_focused(w), "terminal still focused");
            pane.update(cx, |pane, cx| pane.blur_input(w, cx));
        }
        "repeat" => {
            // GPUI macOS checks the input handler only after key-down propagates.
            let event = KeyDownEvent {
                keystroke: Keystroke {
                    key: value.into(),
                    key_char: Some(value.into()),
                    ..Default::default()
                },
                is_held: true,
                prefer_character_input: false,
            };
            ensure!(
                w.dispatch_event(event.to_platform_input(), cx).propagate,
                "held text was consumed"
            );
            ensure!(
                !input.apple_press_and_hold_enabled(),
                "terminal repeats go to the macOS accent menu"
            );
            input.replace_text_in_range(None, value, w, cx);
        }
        "altgr" => {
            // Windows delivers WM_CHAR only when the AltGr key-down propagates.
            let mut keystroke = Keystroke::parse("ctrl-alt-q")?;
            keystroke.key_char = Some("@".into());
            let event = KeyDownEvent {
                keystroke,
                is_held: false,
                prefer_character_input: true,
            };
            ensure!(
                w.dispatch_event(event.to_platform_input(), cx).propagate,
                "AltGr was consumed"
            );
            input.replace_text_in_range(None, "@", w, cx);
        }
        _ => input.replace_text_in_range(None, value, w, cx),
    }
    Ok(())
}

async fn measure_switches(
    handle: AnyWindowHandle,
    desktop: &Entity<Desktop>,
    cx: &mut AsyncApp,
) -> Result<()> {
    const SESSIONS: u64 = 500;
    let mut samples = Vec::new();
    // Wrap both ways and switch between neighbors at the bottom of the virtual list.
    for _ in 0..10 {
        for (key, id) in [
            ("ctrl-shift-tab", 1),
            ("ctrl-shift-tab", 2),
            ("ctrl-tab", 1),
            ("ctrl-tab", SESSIONS),
        ] {
            // Let daemon snapshots reach the GUI between inputs, outside the timing window.
            cx.background_executor()
                .timer(Duration::from_millis(16))
                .await;
            let start = Instant::now();
            handle.update(cx, |_, w, cx| w.press(key, cx))?;
            handle.update(cx, |_, w, cx| w.render_frame(cx))?;
            samples.push(start.elapsed());
            handle.update(cx, |_, w, cx| {
                let selection = desktop.read(cx).dormant_selection();
                ensure!(
                    selection == Some((id, SESSIONS as usize)),
                    "{key}: expected dormant session {id} of {SESSIONS}, got {selection:?}"
                );
                ensure!(
                    w.try_find(SharedString::from(format!("pin-{id}")))
                        .is_some_and(|el| el.visible()),
                    "{key}: session {id} not visible"
                );
                Ok(())
            })??;
        }
    }
    samples.sort_unstable();
    let percentile = |p: usize| samples[(samples.len() * p).div_ceil(100) - 1];
    // Bound perceived input lag, not refresh rate: this runs in a debug build.
    let limit = Duration::from_millis(100);
    let report = format!(
        "{SESSIONS} sessions, {} key-to-frame switches: p50 {:.2?}, p95 {:.2?}, max {:.2?} (p95 limit {limit:?})",
        samples.len(),
        percentile(50),
        percentile(95),
        percentile(100)
    );
    ensure!(percentile(95) <= limit, "{report}");
    std::fs::write("switch-times", report)?;
    Ok(())
}

// Only query the hidden HWND. Dispatch the pointer inside GPUI, never to the desktop.
#[cfg(windows)]
fn check_caption(handle: AnyWindowHandle, cx: &mut AsyncApp) -> Result<()> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    for (id, expected) in [
        ("minimize", HTMINBUTTON),
        ("maximize", HTMAXBUTTON),
        ("close", HTCLOSE),
        ("caption", HTCAPTION),
        ("quick-search", HTCLIENT),
        ("toggle-sidebar", HTCLIENT),
        ("title-workspace", HTCLIENT),
        ("brand", HTCLIENT),
        ("sidebar-edge", HTCLIENT),
        ("top-edge", HTTOP),
        ("left-edge", HTLEFT),
        ("right-edge", HTRIGHT),
        ("bottom-edge", HTBOTTOM),
    ] {
        let (hwnd, scale, pos) = handle.update(cx, |_, w, cx| {
            w.render_frame(cx);
            let id = SharedString::from(id);
            let position = if id.ends_with("-edge") && id != "sidebar-edge" {
                point(px(500.), px(300.))
            } else {
                let target = w
                    .try_find(id.clone())
                    .with_context(|| format!("missing {id}"))?;
                w.hover(id, cx);
                target.bounds().center()
            };
            let RawWindowHandle::Win32(raw) = w.window_handle().unwrap().as_raw() else {
                unreachable!()
            };
            anyhow::Ok((raw.hwnd.get() as _, w.scale_factor(), position))
        })??;
        // SAFETY: still on the GUI thread, with the window alive. Query outside
        // handle.update so the native hit test can re-enter GPUI.
        unsafe {
            ensure!(IsWindowVisible(hwnd) == 0, "smoke window became visible");
            let mut rect = std::mem::zeroed();
            ensure!(GetWindowRect(hwnd, &mut rect) != 0, "window bounds");
            let mut point = windows_sys::Win32::Foundation::POINT {
                x: (f32::from(pos.x) * scale) as i32,
                y: (f32::from(pos.y) * scale) as i32,
            };
            ensure!(
                windows_sys::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut point) != 0,
                "client origin"
            );
            let (x, y) = match id {
                "left-edge" => (rect.left + 1, point.y),
                "right-edge" => (rect.right - 2, point.y),
                "bottom-edge" => (point.x, rect.bottom - 2),
                "top-edge" => (point.x, rect.top + 1),
                _ => (point.x, point.y),
            };
            let coords = (y << 16) | (x & 0xffff);
            let hit = SendMessageW(hwnd, WM_NCHITTEST, 0, coords as isize);
            ensure!(
                hit == expected as isize,
                "{id}: got hit {hit}, expected {expected}"
            );
        }
    }
    Ok(())
}

fn capture(value: &str, handle: AnyWindowHandle, cx: &mut AsyncApp) -> Result<()> {
    ensure!(
        value.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'),
        "bad image name"
    );
    let path = PathBuf::from(std::env::var_os("GSP_SMOKE").unwrap()).join(format!("{value}.png"));
    let image = handle.update(cx, |_, w, cx| {
        w.render_frame(cx);
        let image = w.render_to_image()?;
        // The reference dimensions are the content area below the native caption.
        if std::env::var_os("GSP_SMOKE_OVERVIEW").is_some() {
            let top = (crate::tokens::space::HEADER * w.scale_factor()).round() as u32;
            return Ok::<_, anyhow::Error>(
                image::imageops::crop_imm(&image, 0, top, image.width(), image.height() - top)
                    .to_image(),
            );
        }
        Ok(image)
    })??;
    let tmp = path.with_extension("tmp.png");
    image.save(&tmp)?;
    std::fs::rename(tmp, path)?;
    Ok(())
}

pub fn startup_error(
    steps: Vec<String>,
    handle: AnyWindowHandle,
    message: &str,
    cx: &mut AsyncApp,
) -> Result<()> {
    for step in steps {
        if let Some(name) = step.strip_prefix("capture ") {
            capture(name, handle, cx)?;
        } else if let Some(text) = step.strip_prefix("error ") {
            ensure!(message.contains(text), "expected {text} in {message}");
        } else {
            bail!("unexpected startup failure: {message}");
        }
    }
    handle.update(cx, |_, window, _| window.remove_window())?;
    Ok(())
}

pub async fn drive(
    steps: Vec<String>,
    handle: AnyWindowHandle,
    desktop: Entity<Desktop>,
    cx: &mut AsyncApp,
) -> Result<()> {
    handle.update(cx, |_, window, cx| {
        if let Some(pane) = &desktop.read(cx).pane {
            pane.read(cx).focus.clone().focus(window, cx);
        }
        window.render_frame(cx);
    })?;
    let mut header = None;
    let mut height = None;
    let mut remembered = None;
    let mut held_button = MouseButton::Left;
    for step in steps {
        let (op, value) = step.split_once(' ').unwrap_or((&step, ""));
        match op {
            "editor-risk" => handle.update(cx, |_, w, cx| {
                let state = desktop
                    .read(cx)
                    .active_editor()
                    .context("no editor")?
                    .clone();
                editor::exercise(value, state, w, cx)
            })??,
            "click" | "hover" | "right-click" | "double-click" | "hold" | "middle-down" => {
                handle.update(cx, |_, w, cx| {
                    w.render_frame(cx);
                    let id = SharedString::from(value.to_owned());
                    match op {
                        "hover" => w.hover(id, cx),
                        "hold" | "middle-down" => {
                            held_button = if op == "hold" {
                                MouseButton::Left
                            } else {
                                MouseButton::Middle
                            };
                            w.hover(id, cx);
                            w.dispatch_event(
                                MouseDownEvent {
                                    position: w.mouse_position(),
                                    button: held_button,
                                    click_count: 1,
                                    ..Default::default()
                                }
                                .to_platform_input(),
                                cx,
                            );
                        }
                        "right-click" => w.right_click(id, cx),
                        "double-click" => w.double_click(id, cx),
                        _ => w.click(id, cx),
                    }
                })?
            }
            "press-cell" | "drag-cell" | "selected" => handle.update(cx, |_, w, cx| {
                w.render_frame(cx);
                let pane = desktop
                    .read(cx)
                    .pane
                    .as_ref()
                    .context("no terminal")?
                    .read(cx);
                let (coords, mode) = value.split_once(':').unwrap_or((value, ""));
                let (x, y) = coords.split_once(' ').context("expected column and row")?;
                let (x, y) = (x.parse::<usize>()?, y.parse::<usize>()?);
                let position = pane.reading.origin.get()
                    + point(
                        px((x as f32 + 0.5) * pane.metrics.width),
                        px((y as f32 + 0.5) * pane.metrics.height),
                    );
                match op {
                    "selected" => {
                        ensure!(pane.frame.rows[y][x].selected, "not selected at {x} {y}")
                    }
                    "press-cell" => {
                        let mut event = MouseDownEvent {
                            position,
                            button: MouseButton::Left,
                            click_count: 1,
                            ..Default::default()
                        };
                        match mode {
                            "" => (),
                            "double" => event.click_count = 2,
                            "triple" => event.click_count = 3,
                            "shift" => event.modifiers.shift = true,
                            "ctrl" => event.modifiers.control = true,
                            "right" => event.button = MouseButton::Right,
                            "middle" => event.button = MouseButton::Middle,
                            _ => bail!("unknown mouse gesture: {mode}"),
                        }
                        held_button = event.button;
                        w.dispatch_event(event.to_platform_input(), cx);
                    }
                    _ => {
                        w.dispatch_event(
                            MouseMoveEvent {
                                position,
                                pressed_button: Some(MouseButton::Left),
                                ..Default::default()
                            }
                            .to_platform_input(),
                            cx,
                        );
                    }
                }
                anyhow::Ok(())
            })??,
            "select-all" => cx.update(|cx| {
                let pane = desktop.read(cx).pane.clone().expect("terminal");
                pane.update(cx, |pane, _| pane.select_all());
            }),
            "release" => handle.update(cx, |_, w, cx| {
                w.dispatch_event(
                    MouseUpEvent {
                        position: if value == "outside" {
                            Point::default()
                        } else {
                            w.mouse_position()
                        },
                        button: held_button,
                        click_count: 1,
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
            })?,
            "remember-header" | "same-header" => handle.update(cx, |_, w, cx| {
                w.render_frame(cx);
                let bounds = [
                    "overview-title",
                    "overview-start",
                    "overview-sessions",
                    "overview-worktrees",
                ]
                .map(|id| w.find(id).bounds());
                if op == "remember-header" {
                    header = Some(bounds);
                } else {
                    ensure!(
                        header == Some(bounds),
                        "Overview moved: {header:?} to {bounds:?}"
                    );
                }
                Ok(())
            })??,
            "remember-height" | "same-height" => handle.update(cx, |_, w, cx| {
                w.render_frame(cx);
                let current = w
                    .find(SharedString::from(value.to_owned()))
                    .bounds()
                    .size
                    .height;
                if op == "remember-height" {
                    height = Some(current);
                } else {
                    ensure!(
                        height == Some(current),
                        "{value} height: {current:?}, expected {height:?}"
                    );
                }
                Ok(())
            })??,
            "above" => handle.update(cx, |_, w, cx| {
                w.render_frame(cx);
                let (a, b) = value.split_once(' ').context("expected two elements")?;
                let top = |id: &str| w.find(SharedString::from(id.to_owned())).bounds().top();
                ensure!(top(a) < top(b), "expected {a} above {b}");
                Ok(())
            })??,
            "move-held" => {
                handle.update(cx, |_, w, cx| {
                    let position = match value.parse() {
                        Ok(x) => point(px(x), w.mouse_position().y),
                        Err(_) => w
                            .find(SharedString::from(value.to_owned()))
                            .bounds()
                            .center(),
                    };
                    w.dispatch_event(
                        MouseMoveEvent {
                            position,
                            pressed_button: Some(MouseButton::Left),
                            ..Default::default()
                        }
                        .to_platform_input(),
                        cx,
                    );
                })?;
            }
            "diff-overscroll" => handle.update(cx, |_, w, cx| {
                let bounds = |w: &Window| ["diff-back", "diff-code"].map(|id| w.find(id).bounds());
                let before = bounds(w);
                w.scroll("diff-code", ScrollDelta::Pixels(point(px(0.), px(66.))), cx);
                // Another render would hide a one-frame jump at the top.
                let after = bounds(w);
                ensure!(
                    before == after,
                    "Diff moved on overscroll: {before:?} to {after:?}"
                );
                Ok(())
            })??,
            "scroll" => {
                let (target, delta) = value
                    .split_once(' ')
                    .context("expected target and pixels")?;
                let delta = ScrollDelta::Pixels(point(px(0.), px(delta.parse()?)));
                handle.update(cx, |_, w, cx| {
                    w.scroll(SharedString::from(target.to_owned()), delta, cx);
                })?;
            }
            "drag-scrollbar" => handle.update(cx, |_, w, cx| {
                let size = w.viewport_size();
                let x = size.width - px(6.);
                let top = point(x, px(crate::tokens::space::HEADER + 12.));
                let bottom = point(x, size.height - px(12.));
                match value {
                    "up" => w.drag(bottom, top, cx),
                    "down" => w.drag(top, bottom, cx),
                    _ => anyhow::bail!("expected up or down"),
                }
                Ok(())
            })??,
            "drag-sidebar" | "reset-sidebar" | "sidebar-width" => {
                handle.update(cx, |_, w, cx| {
                    w.render_frame(cx);
                    let edge = w
                        .try_find("sidebar-edge")
                        .context("missing sidebar edge")?
                        .bounds()
                        .center();
                    match op {
                        "reset-sidebar" => w.double_click("sidebar-edge", cx),
                        "drag-sidebar" => w.drag(edge, point(px(value.parse()?), edge.y), cx),
                        _ => ensure!(
                            f32::from(edge.x).round() == value.parse::<f32>()?,
                            "sidebar edge at {:?}, expected {value}",
                            edge.x
                        ),
                    }
                    Ok(())
                })??
            }
            "terminal-fits" => handle.update(cx, |_, w, cx| {
                w.render_frame(cx);
                let area = w.find("terminal-surface").bounds().size;
                let pane = desktop
                    .read(cx)
                    .pane
                    .as_ref()
                    .context("missing terminal")?
                    .read(cx);
                let rows = &pane.frame.rows;
                for (count, cell, available) in [
                    (rows.len(), pane.metrics.height, area.height),
                    (
                        rows.first().context("empty screen")?.len(),
                        pane.metrics.width,
                        area.width,
                    ),
                ] {
                    let gap = f32::from(available) - count as f32 * cell;
                    ensure!(
                        (0. ..cell).contains(&gap),
                        "{count} cells of {cell} do not fit {available:?}"
                    );
                }
                Ok(())
            })??,
            "expect-workspace" => {
                let home = PathBuf::from(std::env::var_os("GSP_DATA_DIR").unwrap());
                let sidebar = gsp_daemon::Client::connect(&home)?.sidebar()?;
                ensure!(sidebar.rows.is_empty() && sidebar.archived.is_empty());
                if value.is_empty() {
                    ensure!(sidebar.selected_workspace.is_none() && sidebar.workspaces.len() == 1);
                } else {
                    let id = sidebar
                        .selected_workspace
                        .context("no selected workspace")?;
                    ensure!(sidebar.workspaces.len() == 2 && sidebar.workspace(id).name == value);
                }
            }
            "offscreen" => handle.update(cx, |_, w, cx| {
                w.render_frame(cx);
                let bounds = w.find(SharedString::from(value.to_owned())).bounds();
                ensure!(
                    bounds.bottom() <= px(0.),
                    "expected {value} above viewport: {bounds:?}"
                );
                Ok(())
            })??,
            "shown" | "absent" => handle.update(cx, |_, w, cx| {
                w.render_frame(cx);
                let found = w.try_find(SharedString::from(value.to_owned())).is_some();
                ensure!(found == (op == "shown"), "expected {op}: {value}");
                Ok(())
            })??,
            "disabled" => handle.update(cx, |_, w, cx| {
                w.render_frame(cx);
                ensure!(
                    w.find(SharedString::from(value.to_owned())).disabled() == Some(true),
                    "expected disabled control: {value}"
                );
                Ok(())
            })??,
            "editor-scrolled" => handle.update(cx, |_, w, cx| {
                w.render_frame(cx);
                let editor = desktop
                    .read(cx)
                    .active_editor()
                    .context("no editor")?
                    .read(cx);
                let (text, y) = (editor.value(), editor.scroll_offset().y);
                ensure!(text.contains(value), "missing editor text: {value}");
                ensure!(y < px(-50.), "expected scrolled editor, got {y:?}");
                Ok(())
            })??,
            "pane-focused" => handle.update(cx, |_, w, cx| {
                let pane = desktop.read(cx).pane.as_ref().context("missing pane")?;
                ensure!(
                    pane.read(cx).focus.is_focused(w),
                    "focus not restored to current pane"
                );
                Ok(())
            })??,
            "remember-focus" => {
                remembered = Some(
                    handle
                        .update(cx, |_, w, cx| w.focused(cx))?
                        .context("missing focus")?,
                );
            }
            "same-focus" => handle.update(cx, |_, w, cx| {
                ensure!(
                    remembered.is_some() && w.focused(cx) == remembered,
                    "focus changed during refresh"
                );
                Ok(())
            })??,
            "focused" => handle.update(cx, |_, w, cx| {
                w.render_frame(cx);
                let element = w.try_find(SharedString::from(value.to_owned()));
                ensure!(
                    element.is_some_and(|el| {
                        // Revealing focus at a viewport edge can leave fractional layout noise.
                        let bounds = el.bounds().to_device_pixels(w.scale_factor());
                        let viewport = w.viewport_size().to_device_pixels(w.scale_factor());
                        el.visible()
                            && bounds.left() >= DevicePixels(0)
                            && bounds.right() <= viewport.width
                            && bounds.top() >= DevicePixels(0)
                            && bounds.bottom() <= viewport.height
                            && el.focused() == Some(true)
                    }),
                    "expected focus on {value}, bounds {:?}, viewport {:?}",
                    w.try_find(SharedString::from(value.to_owned()))
                        .map(|el| el.bounds()),
                    w.viewport_size()
                );
                Ok(())
            })??,
            #[cfg(windows)]
            "check-caption" => check_caption(handle, cx)?,
            "type" => handle.update(cx, |_, w, cx| w.input(value, cx))?,
            "key" => handle.update(cx, |_, w, cx| w.press(value, cx))?,
            // Scenarios name the control they want, so adding one elsewhere leaves them
            // alone. Only tab-order.ps1 checks the order itself.
            "tab-to" | "shift-tab-to" => handle.update(cx, |_, w, cx| {
                let key = op.trim_end_matches("-to");
                for _ in 0..100 {
                    w.press(key, cx);
                    w.render_frame(cx);
                    if let Some(el) = w.try_find(SharedString::from(value.to_owned()))
                        && el.try_focused().map_err(anyhow::Error::msg)? == Some(true)
                    {
                        return Ok(());
                    }
                }
                bail!("{key} never reached {value}")
            })??,
            "setting" => {
                let (name, expected) = value.split_once(' ').context("expected name and value")?;
                let home = PathBuf::from(std::env::var_os("GSP_DATA_DIR").unwrap());
                let settings = gsp_daemon::Client::connect(&home)?.settings()?;
                let settings = serde_json::to_value(settings)?;
                let actual = settings.get(name).context("unknown setting")?;
                ensure!(
                    *actual == serde_json::from_str::<serde_json::Value>(expected)?,
                    "expected {name} to be {expected}, got {actual}"
                );
            }
            "save-font" => {
                let home = PathBuf::from(std::env::var_os("GSP_DATA_DIR").unwrap());
                let client = gsp_daemon::Client::connect(&home)?;
                let mut settings = client.settings()?;
                settings.font = value.into();
                client.set_settings(&settings)?;
            }
            "check-fonts" => handle.update(cx, |_, window, cx| {
                let names = crate::fonts::families(window, cx);
                ensure!(names.iter().any(|s| s == "JetBrainsMono Nerd Font Mono"));
                ensure!(!names.iter().any(|s| s == "Geist"));
                if cx
                    .text_system()
                    .all_font_names()
                    .iter()
                    .any(|s| s == "Lucida Console")
                {
                    ensure!(names.iter().any(|s| s == "Lucida Console"));
                }
                anyhow::Ok(())
            })??,
            "expect-icon" => handle.update(cx, |_, w, cx| {
                let pane = desktop.read(cx).pane.as_ref().unwrap().read(cx);
                let run = TextRun {
                    len: value.len(),
                    font: font(pane.family.clone()),
                    ..Default::default()
                };
                let line = crate::fonts::shape_cell(
                    value.to_owned().into(),
                    px(pane.metrics.font),
                    run,
                    w,
                );
                let bundled = cx
                    .text_system()
                    .resolve_font(&font("JetBrainsMono Nerd Font Mono"));
                ensure!(line.runs.len() == 1 && line.runs[0].font_id == bundled);
                ensure!(line.runs[0].glyphs.iter().any(|glyph| glyph.id.0 != 0));
                anyhow::Ok(())
            })??,
            "choose-font" => handle.update(cx, |_, w, cx| {
                let names = crate::fonts::families(w, cx);
                let index = names
                    .iter()
                    .position(|s| s == value)
                    .expect("font not listed");
                // A tall popup can open under the pointer, highlighting a different row.
                w.press("home", cx);
                for _ in 0..index {
                    w.press("down", cx);
                }
                w.press("enter", cx);
            })?,
            "expect-font" => cx.update(|cx| {
                let (size, family) = value.split_once(' ').unwrap();
                let pane = desktop.read(cx).pane.as_ref().unwrap().read(cx);
                ensure!(pane.family.as_ref() == family, "got {}", pane.family);
                ensure!(pane.metrics.font == size.parse::<f32>()?);
                let system = cx.text_system();
                let id = system.resolve_font(&font(family.to_owned()));
                let width = system.ch_advance(id, px(pane.metrics.font))?;
                ensure!(
                    pane.metrics.width == f32::from(width).round(),
                    "cell {} vs {width:?}",
                    pane.metrics.width
                );
                anyhow::Ok(())
            })?,
            "measure-switches" => measure_switches(handle, &desktop, cx).await?,
            "mark" | "select-mark" | "unmarked" | "commit" | "blur" | "altgr" | "repeat" => handle
                .update(cx, |_, w, cx| {
                    let pane = desktop.read(cx).pane.clone().expect("live terminal");
                    text_input(op, value, pane, w, cx)
                })??,
            "clipboard" => {
                cx.update(|cx| cx.set_global(Clipboard(ClipboardItem::new_string(value.into()))))
            }
            "expect-reveal" => cx.update(|cx| {
                let actual = cx.try_global::<Revealed>().map(|item| item.0.as_path());
                ensure!(
                    actual == Some(std::path::Path::new(value)),
                    "expected reveal {value:?}, got {actual:?}"
                );
                anyhow::Ok(())
            })?,
            "expect-clipboard" => cx.update(|cx| {
                let actual = cx.try_global::<Clipboard>().and_then(|item| item.0.text());
                ensure!(
                    actual.as_deref() == Some(value),
                    "expected clipboard {value:?}, got {actual:?}"
                );
                anyhow::Ok(())
            })?,
            "paste" | "paste-image" => handle.update(cx, |_, w, cx| {
                let mut item = ClipboardItem { entries: vec![] };
                if !value.is_empty() {
                    item = ClipboardItem::new_string(value.into());
                }
                if op == "paste-image" {
                    let image =
                        Image::from_bytes(ImageFormat::Svg, gsp_agents::DEFAULT.logo().into());
                    item.entries.push(ClipboardEntry::Image(image));
                }
                cx.set_global(Clipboard(item));
                w.press("ctrl-v", cx);
            })?,
            "terminal" => ensure!(
                cx.update(|cx| desktop.read(cx).pane.as_ref().is_some_and(|pane| {
                    let pane = pane.read(cx);
                    pane.live && pane.running_agent.is_none()
                })),
                "expected a terminal session"
            ),
            "wait-child" | "wait-agent" => {
                let home = PathBuf::from(std::env::var_os("GSP_DATA_DIR").unwrap());
                let client = gsp_daemon::Client::connect(&home)?;
                let deadline = Instant::now() + Duration::from_secs(10);
                loop {
                    let ready = if op == "wait-child" {
                        client
                            .sidebar()?
                            .rows
                            .iter()
                            .any(|row| row.command.is_some())
                    } else {
                        cx.update(|cx| {
                            desktop
                                .read(cx)
                                .pane
                                .as_ref()
                                .and_then(|pane| pane.read(cx).running_agent)
                                .is_some_and(|kind| {
                                    value.is_empty()
                                        || gsp_agents::adapter(kind)
                                            .is_ok_and(|agent| agent.name() == value)
                                })
                        })
                    };
                    if ready {
                        break;
                    }
                    ensure!(Instant::now() < deadline, "{op} timed out");
                    cx.background_executor()
                        .timer(Duration::from_millis(40))
                        .await;
                }
            }
            "wait" | "wait-count" => {
                let (count, value) = if op == "wait-count" {
                    let (n, text) = value.split_once(' ').unwrap();
                    (n.parse::<usize>()?, text)
                } else {
                    (1, value)
                };
                let deadline = Instant::now() + Duration::from_secs(15);
                loop {
                    let (error, screen) = cx.update(|cx| {
                        let desktop = desktop.read(cx);
                        if desktop.pending() {
                            return (None, String::new());
                        }
                        let Some(pane) = &desktop.pane else {
                            return (desktop.error(), desktop.ended().to_owned());
                        };
                        let pane = pane.read(cx);
                        if !pane.live {
                            if pane.error.is_some() {
                                return (desktop.error(), "No saved output".to_owned());
                            }
                            if value == "Session ended" && !pane.frame.rows.is_empty() {
                                return (desktop.error(), desktop.ended().to_owned());
                            }
                        }
                        (
                            desktop.error().or_else(|| pane.error.clone()),
                            pane.frame
                                .rows
                                .iter()
                                .map(|row| {
                                    row.iter()
                                        .map(|cell| {
                                            if cell.text.is_empty() && cell.width > 0 {
                                                " "
                                            } else {
                                                cell.text.as_str()
                                            }
                                        })
                                        .collect::<String>()
                                })
                                .collect::<Vec<_>>()
                                .join("\n"),
                        )
                    });
                    if let Some(error) = error {
                        bail!("{error}");
                    }
                    if screen.matches(value).count() >= count {
                        break;
                    }
                    ensure!(
                        Instant::now() < deadline,
                        "missing {value:?}: {:?}",
                        (screen.len(), screen.trim())
                    );
                    cx.background_executor()
                        .timer(Duration::from_millis(40))
                        .await;
                }
            }
            "upgrade" => {
                let mut installer = std::process::Command::new(
                    std::env::current_exe()?
                        .with_file_name(format!("gsp-daemon{}", std::env::consts::EXE_SUFFIX)),
                );
                #[cfg(windows)]
                std::os::windows::process::CommandExt::creation_flags(&mut installer, 0x08000000);
                let mut child = installer
                    .arg("--upgrade")
                    .env(
                        "GSP_SMOKE_REOPEN",
                        "wait 3127\ncapture restarted\nwait 4127\ncapture continued",
                    )
                    .spawn()?;
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
                cx.background_executor()
                    .timer(Duration::from_secs(15))
                    .await;
                bail!("old GUI did not exit");
            }
            "start" => drop(start_again(value)?),
            "raises-on-start" => {
                let mut child = start_again("capture second-window")?;
                if value == "slow" {
                    // A slow UI must keep its draft and its claim.
                    std::thread::sleep(Duration::from_secs(12));
                }
                let deadline = Instant::now() + Duration::from_secs(20);
                let status = loop {
                    if let Some(status) = child.try_wait()? {
                        break status;
                    }
                    if Instant::now() > deadline {
                        child.kill()?;
                        bail!("second start did not exit");
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(50))
                        .await;
                };
                ensure!(status.success(), "second start: {status}");
                let image =
                    PathBuf::from(std::env::var_os("GSP_SMOKE").unwrap()).join("second-window.png");
                ensure!(!image.exists(), "a second window opened");
                let raised = cx.update(|cx| cx.try_global::<Raised>().map_or(0, |r| r.0));
                ensure!(raised == 1, "raised {raised} times");
            }
            "reduce-motion" => cx.update(|cx| cx.set_reduce_motion(true)),
            "settle" => {
                let frames = if value.is_empty() {
                    10
                } else {
                    value.parse::<u8>()?
                };
                for _ in 0..frames {
                    handle.update(cx, |_, w, cx| w.render_frame(cx))?;
                    cx.background_executor()
                        .timer(Duration::from_millis(32))
                        .await;
                }
            }
            "capture" => capture(value, handle, cx)?,
            _ => bail!("unknown command: {op}"),
        }
    }
    handle.update(cx, |_, window, _| window.remove_window())?;
    Ok(())
}
