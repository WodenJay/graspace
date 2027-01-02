use super::{Client, upgrade};
use gsp_core::{Activation, Notification, Status};
use notify_rust::NotificationResponse;
use std::{io, path::Path, sync::mpsc, thread, time::Duration};
use tray_icon::{
    Icon, TrayIcon, TrayIconBuilder,
    menu::{Menu, MenuEvent, MenuItem},
};

fn install() -> Result<TrayIcon, Box<dyn std::error::Error>> {
    let menu = Menu::new();
    menu.append(&MenuItem::with_id("open", "Open Graspace", true, None))?;
    menu.append(&MenuItem::with_id("quit", "Quit All", true, None))?;
    let pixels = include_bytes!("../../../../icons/tray.rgba").to_vec();
    Ok(TrayIconBuilder::new()
        .with_tooltip("Graspace")
        .with_icon(Icon::from_rgba(pixels, 32, 32)?)
        .with_menu(Box::new(menu))
        .build()?)
}

fn notify(alert: Notification, actions: mpsc::Sender<Activation>) {
    thread::spawn(move || {
        let mut toast = notify_rust::Notification::new();
        toast
            .appname("Graspace")
            .summary(&alert.title)
            .body(if alert.status == Status::Done {
                "Finished"
            } else {
                "Needs your approval"
            });
        #[cfg(target_os = "linux")]
        toast.action("default", "Open Graspace");
        if let Ok(handle) = toast.show() {
            let _ = handle.wait_for_response(|response: &NotificationResponse| {
                if matches!(
                    response,
                    NotificationResponse::Default | NotificationResponse::Action(_)
                ) {
                    let _ = actions.send(Activation::Session(alert.session));
                }
            });
        }
    });
}

fn events(home: &Path) -> io::Result<()> {
    let client = Client::connect(home)?;
    let (actions, clicks) = mpsc::channel();
    loop {
        while let Some(alert) = client.take_notification()? {
            notify(alert, actions.clone());
        }
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            let target = if event.id == "quit" {
                if client.request_quit()? == 0 {
                    return Ok(());
                }
                Activation::Quit
            } else {
                Activation::Open
            };
            let _ = actions.send(target);
        }
        if let Ok(target) = clicks.recv_timeout(Duration::from_millis(250)) {
            client.activate(target)?;
            let _ = upgrade::show(home);
        }
    }
}

#[cfg(target_os = "macos")]
mod reopen;

pub(super) fn run(home: &Path, hidden: bool) -> io::Result<()> {
    let dir = home.to_owned();
    let (tx, ready) = mpsc::channel();
    let daemon = thread::spawn(move || -> io::Result<()> {
        let result = super::serve(
            &dir,
            || {
                let _ = tx.send(());
            },
            std::time::Instant::now,
            move |cue, tx| {
                if !hidden {
                    crate::sound::play(cue, tx);
                }
            },
        );
        #[cfg(target_os = "macos")]
        {
            // Exiting the Cocoa event loop bypasses main's error reporting.
            if let Err(error) = &result {
                eprintln!("Error: {error}");
            }
            std::process::exit(i32::from(result.is_err()));
        }
        #[cfg(not(target_os = "macos"))]
        result
    });
    if ready.recv().is_ok() {
        #[cfg(target_os = "macos")]
        let app = {
            use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
            let app = NSApplication::sharedApplication(objc2::MainThreadMarker::new().unwrap());
            app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
            app
        };
        // Desktops without a status area still receive notifications.
        let _tray = if hidden {
            None
        } else {
            let tray = install().ok();
            let dir = home.to_owned();
            thread::spawn(move || events(&dir));
            tray
        };
        #[cfg(target_os = "macos")]
        reopen::run(&app);
        #[cfg(windows)]
        while !daemon.is_finished() {
            use windows_sys::Win32::UI::WindowsAndMessaging::*;
            // SAFETY: Dispatch only messages removed from this tray thread's own queue.
            unsafe {
                let mut message = MSG::default();
                while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
            thread::sleep(Duration::from_millis(25));
        }
        #[cfg(target_os = "linux")]
        return daemon.join().unwrap();
    }
    daemon.join().unwrap()
}
