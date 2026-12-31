use crate::sidebar::Desktop;
use anyhow::{Result, bail, ensure};
use gpui_kit::{test::TestWindowExt, *};
use std::{
    io::{self, BufRead},
    path::PathBuf,
    time::{Duration, Instant},
};

// Hidden GPUI windows defer their placement until first show, leaving a zero
// viewport. Size just this hidden HWND without activation or Z-order changes.
#[cfg(windows)]
pub fn initialize_size(window: &mut Window, cx: &mut App) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOZORDER, SetWindowPos,
    };
    let RawWindowHandle::Win32(handle) = window.window_handle().unwrap().as_raw() else {
        unreachable!()
    };
    let scale = window.scale_factor();
    // SAFETY: this window owns the HWND and we are on its GUI thread.
    let ok = unsafe {
        SetWindowPos(
            handle.hwnd.get() as _,
            std::ptr::null_mut(),
            0,
            0,
            (1280. * scale) as i32,
            (800. * scale) as i32,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOZORDER | SWP_NOOWNERZORDER,
        )
    };
    assert_ne!(ok, 0, "hidden window setup failed");
    window.bounds_changed(cx);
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
    for step in steps {
        let (op, value) = step.split_once(' ').unwrap_or((&step, ""));
        match op {
            "click" | "hover" | "right-click" => handle.update(cx, |_, w, cx| {
                w.render_frame(cx);
                let id = SharedString::from(value.to_owned());
                match op {
                    "hover" => w.hover(id, cx),
                    "right-click" => w.right_click(id, cx),
                    _ => w.click(id, cx),
                }
            })?,
            "focused" => handle.update(cx, |_, w, cx| {
                w.render_frame(cx);
                let element = w.try_find(SharedString::from(value.to_owned()));
                ensure!(
                    element.is_some_and(|el| el.visible() && el.focused() == Some(true)),
                    "expected focus on {value}"
                );
                Ok(())
            })??,
            "type" => handle.update(cx, |_, w, cx| w.input(value, cx))?,
            "key" => handle.update(cx, |_, w, cx| w.press(value, cx))?,
            "mark" | "commit" | "paste" => handle.update(cx, |_, window, cx| {
                let pane = desktop.read(cx).pane.clone().expect("live terminal");
                pane.update(cx, |pane, cx| match op {
                    "mark" => pane.replace_and_mark_text_in_range(None, value, None, window, cx),
                    "commit" => pane.replace_text_in_range(None, value, window, cx),
                    _ => pane.paste(ClipboardItem::new_string(value.into()), window, cx),
                });
            })?,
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
                        if desktop.pending {
                            return (None, String::new());
                        }
                        let Some(pane) = &desktop.pane else {
                            return (desktop.error.clone(), desktop.ended().to_owned());
                        };
                        let pane = pane.read(cx);
                        (
                            desktop.error.clone().or_else(|| pane.error.clone()),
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
            "capture" => {
                ensure!(
                    value.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'),
                    "bad image name"
                );
                let path = PathBuf::from(std::env::var_os("GSP_SMOKE").unwrap())
                    .join(format!("{value}.png"));
                let image = handle.update(cx, |_, w, cx| {
                    w.render_frame(cx);
                    w.render_to_image()
                })??;
                let tmp = path.with_extension("tmp.png");
                image.save(&tmp)?;
                std::fs::rename(tmp, path)?;
            }
            _ => bail!("unknown command: {op}"),
        }
    }
    handle.update(cx, |_, window, _| window.remove_window())?;
    Ok(())
}
